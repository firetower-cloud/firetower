# Cloud authentication, slice one — independent verification

First independent pass over T1 (mail) and T2 (policy, bootstrap, panes, proxy
removal). Both engineers had verified only their own ticket; neither had been
reviewed. Driven against a real stack rather than read as a diff.

Verified 2026-11-29 against `docs/cloud-auth/spec.md` and
`docs/prototypes/cloud-auth/index.html` on
`agent/okay-so-there-is-a-team-that-is-working`.

| | |
|---|---|
| T1 | `agent/okay-so-there-is-a-team-that-is-working-eng-mail` @ `da50ed88` |
| T2 | `agent/okay-so-there-is-a-team-that-is-working-eng-policy` @ `7b98a88f` |
| Merge under test | `ea67b68e` (T2 merged into T1) |
| Stack | own Postgres 17 + Mailpit, ports 45411–45420, server built from source at each branch HEAD |

**The prebuilt binary in T1's `target/` was four commits stale** — built 18:40,
branch HEAD 19:00, and `provenBy` postdates it. Everything below was run
against binaries rebuilt at the exact branch HEADs. A stale artifact is how a
verification pass certifies code that was never run.

---

## The three demo lines

| | Demo line | Verdict |
|---|---|---|
| **T1** | Configure SMTP in `This Firetower → Mail`, press *Send a test*, receive the message | **PASS** |
| **T2** | Set `FIRETOWER_AUTH_METHODS=password+code,google`, restart, open `Sign-in`, see password-alone gone; `curl` the endpoint to permit it and be refused | **PASS** |
| **Integration** | The two branches merged and working together | **FAIL** — the merged tree's test code does not compile, and two wires are unconnected |

### T1, as driven

Through the pane, not the API: filled Server / Port / Username / From, chose
*None*, pressed **Save**, then *Send a test to admin@westlabs.test*. The pane
answered `Sent. Check that it arrived — a message that leaves here can still be
refused further along.` Mailpit held one message,
`ui@westlabs.test → admin@westlabs.test`, subject
`Test message from Westlabs on Firetower`. `GET /mail/settings` then reported
`available: true, provenBy: "test"`.

### T2, as driven

`FIRETOWER_AUTH_METHODS=password+code,google` gave `authModes: ["password+code"]`
— password-alone absent, and `google` correctly omitted because no client is
registered. The pane drew `pane-signin-floor` with the `Not on its own` tag.
`PUT /auth/policy {"ways":["password"]}` answered
`400 password is not permitted here. FIRETOWER_AUTH_METHODS permits password+code, google.`

---

## Findings, worst first

### 1. The merged tree's test code does not compile, so the integration is unverified

**Not "verified with defects" — unverified.** No Rust assertion from either
branch has ever been run against the integrated code, including the engineers'
own mail and policy tests.

`cargo build --workspace` **succeeds**. `cargo test --workspace --no-run` fails
with three errors, every one at the T1/T2 seam, every one in code git merged
*without* reporting a conflict:

- `crates/ft-server/src/api/auth.rs:603` — T2's `AppState` literal is missing
  T1's `mail` field.
- `crates/ft-server/src/api/mail/tests.rs:47` — T1's `AppState` literal is
  missing T2's `deployment` field.
- `crates/ft-server/src/api/mail/tests.rs:52` — T1 calls `Policy::open()`; T2
  changed the signature to `Policy::open(pool: sqlx::PgPool)`
  (`crates/ft-server/src/auth/policy.rs:459`).

The two conflicts git *did* report were trivial adjacent-import collisions. The
breakage that matters is invisible to `cargo build` and was invisible to both
engineers working alone.

**Consequence:** the branch cannot be marked ready. Fix these three, then run the
suite before anything else here is trusted.

### 2. The Sign-in pane folds the operator floor into the stored row, permanently

`desktop/src/ui/config/SignIn.tsx:275` — `save()` builds its array from
`policy.ways`, the **narrowed effective** list. `policy.chosen`, the stored row,
is read nowhere in the write path. `waysForPassword` at `:164` filters the same
narrowed list.

Reproduced in Chrome against the real stack:

1. Store all three ways with no allowlist — row is `{password,password+code,google}`.
2. Restart with `FIRETOWER_AUTH_METHODS=password+code,google`.
3. Open `#/configuration/sign-in`, click the Google row's `Permitted` → `Not permitted`.
4. Captured request body: `{"ways":["password+code"],"requireProvenEmail":false,"googleDomains":[]}`
   — **`password` dropped by a toggle on Google.**
5. Stored row is now `{password+code}`.
6. Remove `FIRETOWER_AUTH_METHODS` and restart → `authModes: ["password+code"]`.

**Consequence:** password sign-in never comes back, and the pane can never show
the operator that it was lost. The server-side ordering property is correct —
the intersection is computed on read and never folded into storage — and the
client defeats it anyway. This is exactly the failure the ordering test exists
to catch.

### 3. `password+code` is advertised and accepted on a deployment with no mail

`crates/ft-server/src/auth/policy.rs:156-162` — `Reachable::of()` returns
`mail: true` hardcoded, with T1's one-line call sitting in a comment at `:157`.

Proven on the merged tree that the value is **never read**, not merely wrong by
default:

| state | `mail.available` | `authModes` |
|---|---|---|
| nothing configured | `false` | `["password+code"]` |
| configured and proved by a test send | `true` | `["password+code"]` |

Identical. And `PUT /auth/policy {"ways":["password+code"]}` is **accepted**
while `mail.available` is `false`.

Note the asymmetry inside the same function: `{"ways":["google"]}` *is* refused
— `google needs a registered Google client. Permit a way that works, or set
that up first.` One arm checks completability; the other does not.

**Consequence:** the door asks for a password and then a code that can never be
sent, with no `password` fallback in `authModes`. Every account locked out at
once — the precise harm spec §2 A2 and §7c exist to prevent. (Spec §7d has since
been corrected: its accepted-polish ruling rested on an API refusal that does
not exist.)

### 4. On every default `docker compose` stack the Mail pane misdescribes the deployment, and two named states are unreachable

`desktop/src/ui/config/Mail.tsx:202` — `anyLocked = settings.locked.length > 0`
drives both the env banner (`:289`) and the `data-testid` (`:304`).
`compose.yaml:91` sets `FIRETOWER_PUBLIC_URL` on every stack it brings up, so a
brand-new deployment with no mail configured at all reports
`data-testid="pane-mail-env"` and renders:

- *"This deployment sets its mail path in the environment. The values below are
  what the container was started with. Change them where they are set and
  restart."*
- *"Testing still works. Only editing is somewhere else."*

All of it false: nothing is set, the values below are empty, and editing works
right there — I typed into Server, Port, Username and From, pressed Save, and
confirmed the row was written.

`pane-mail-empty` and `pane-mail-set` are reachable **only with zero
environment variables**, which no default deployment has. The prototype names
four distinct mail states and draws its env state with only the env-taken
fields; this collapses three into one wrong one.

`da50ed88` fixed the **CSS class** for this case — fields are genuinely
editable (`readOnly: false`, placeholders live, values persist) and
`Public address` correctly reads `From FIRETOWER_PUBLIC_URL.` The prose and the
state name were left on `anyLocked`.

**Consequence, compounding:** an administrator who fills the form in and presses
Save sees no availability indicator anywhere, `Takes effect at once. No restart.`
under the button asserting it is live, and a banner saying the container
supplied the path and editing is elsewhere. Somebody can walk away believing
mail works when `available` is `false`. On a clean pane the missing
configured-but-never-tested state would be defensible polish; on top of this
banner it is not.

### 5. `deploy/.env.example` still documents both removed variables

```
# FIRETOWER_TRUSTED_PROXY_HEADER=X-Forwarded-Email
# FIRETOWER_TRUSTED_PROXY=172.16.0.0/12
```

Lines 284-285 on the merged tree (248-249 on T2 alone, which never touched the
file; T1 edited it for the mail variables and left these). The server now ignores them **silently** — confirmed, no warning on
start-up. Spec §9 says removed, not deprecated.

**Consequence:** an operator following shipped documentation believes they have
configured proxy authentication and has configured nothing.

### 6. `desktop/scripts/mock-server.mjs:1165` still emits `["password", "proxy"]`

Pre-existing on base `6a1330a5`; T2 did not update it. The criterion is that
`auth_modes` must never contain `proxy` across server *and* clients, and the
vocabulary no longer has the value. A development mock, but it feeds the
desktop's own state tooling.

### 7. Six customer-facing strings ship with no prototype entry

The prototype claims to be the contract "including into API error messages",
and its copy table has no rows for any of these, so nobody has approved them.
All are in-voice and none is padded.

T2: four refusals — `password is not permitted here. FIRETOWER_AUTH_METHODS
permits …`, `permit at least one way to sign in`, `google needs a registered
Google client. Permit a way that works, or set that up first.`, `only an
administrator can change how people sign in` — plus the variable description
`Which ways in this organisation may choose from. Unset permits all of them.`
and one menu sub-line `Nobody signs in with a password here.` The other two
sub-lines and `PASSWORD_LABEL` correctly reuse approved strings.

T1's four mail refusals are the same category.

---

## What passed

### T1 — spec §2

| Criterion | Result |
|---|---|
| A1 — delivers, and reports the transport error verbatim | **Pass.** `nonexistent.invalid refused it.` + `The server's own answer` + `Connection error: failed to lookup address information…` |
| A2 — available only once a test has succeeded; any change clears it | **Pass.** All seven field changes (host, port, security, username, from, replace-password, remove-password) cleared the proof; a byte-identical no-op save preserved it. |
| A4 — secrets never read back | **Pass.** `pg_dump \| grep` of the whole database: 0 hits. Log: 0. Malformed `FIRETOWER_SMTP_URL` carrying a password: 0 in the response body, the `trouble` string, or the log. |
| A5 — links use `FIRETOWER_PUBLIC_URL`; a forged `Host` changes nothing | **Pass.** Nine header variants — `Host`, `X-Forwarded-Host`, `X-Forwarded-Proto`, `X-Original-URL`, `Forwarded`, `X-Forwarded-Server`, `X-Host`, `Origin`, `Referer`. All answered 200 and every delivered body carried `http://127.0.0.1:45414`. The message prints its origin, so a leak would be visible in the mail itself. |

Also confirmed:

- **The environment path is deliberately ungated.** `FIRETOWER_SMTP_URL` gives
  `available: true, provenBy: "environment"` even when the relay then fails
  STARTTLS. `provenBy` reports `test` and `environment` correctly.
- **`9bf1095e`'s asymmetry holds.** Environment relay plus
  `host=nonexistent.invalid` in the stored row: `available: true,
  provenBy: "environment"`, the test send delivered through the environment's
  relay, and the stored row's `proven_at` **stayed NULL**. Removing the variable
  closed the gate (`available: false, provenBy: null`) rather than inheriting a
  proof it never earned.
- **No open relay.** `POST /api/v1/mail/test` declares no request body at all.
  Five injection shapes (`to`, `email`, `address`, `recipient`, and an array)
  all delivered only to the caller's own account address.
- **Authorisation.** All three mail routes answer 403 to a member, in the
  handler.

### T2 — spec §5

| Criterion | Result |
|---|---|
| D1 — changes the door with no restart | **Pass.** Three policy writes moved `authModes` under the same pid. |
| D2 — password-alone absent from the pane, refused by the API | **Pass.** |
| D3 — enforced in the handler | **Pass.** Member 403, anonymous 401, on every write; crafted bodies refused identically. |
| D4 — `deployment=hosted` makes `This Firetower` absent, not greyed | **Pass.** The whole `This deployment / This Firetower` nav group is gone. `FIRETOWER_DEPLOYMENT=hostd` refuses to start. |
| D5 — a self-hoster with no floor may permit password-only | **Pass.** `authModes: ["password"]`, `pane-signin-self`. |
| D6 — cannot be set to a state with no usable method | **Pass.** `permit at least one way to sign in`. |
| D7 — `panesFor` grows an administrator tier | **Pass.** `Sign-in` is the administrator's on both shapes. |
| D8 — nothing reads a trusted-proxy header | **Pass**, with findings 5 and 6 as residue. |

Also confirmed:

- **No `Way::Code`.** The deserializer rejects `code`, `proxy`, `open`, `none`
  and `PASSWORD+CODE`, enumerating exactly `password`, `password+code`,
  `google`.
- **Both confirmed vulnerabilities are unreachable because the code is gone.**
  Eight identity headers (`X-Forwarded-Email`, `X-Forwarded-User`,
  `X-Remote-User`, `X-Auth-Request-Email`, `X-Auth-Request-User`,
  `X-Forwarded-Preferred-Username`, and the same for an enabled account) all
  answered 401, for a disabled user and an administrator alike.
  `FIRETOWER_AUTH=none` **with both proxy variables set** gives
  `authModes: ["open"]` with the variables inert and no header path — and
  binding `0.0.0.0` with authentication off refuses to start. The T2 binary
  contains zero `TRUSTED_PROXY` strings; T1's contains two.
- **The ordering property holds server-side.** Stored
  `{password,password+code,google}` → narrowed allowlist → row untouched and
  `ways` intersected on read → allowlist removed → **`password` came back**,
  `authModes: ["password", "password+code"]`. No floor in storage. Defeated by
  the client only; see finding 2.
- **`auth_modes` is never empty.** Allowlist `google` with nothing completable
  still answers `["google"]` rather than `[]`.
- **Proxy residue swept and cleared.** The `x-forwarded-proto` / `-port` reads
  in `api/artifacts.rs`, `api/forwards.rs` and `preview/proxy.rs` are
  byte-identical to base and construct preview and forward URLs — not identity.
  The `"proxy"` hits in `auth/policy.rs:869-880` are regression tests asserting
  it is *absent*.
- **Both prototype-mandated string deletions** are gone from desktop and
  mobile.

### Integration — what joined and what did not

- **The merged tree compiles and runs** (library and binaries). The server boots
  with both migrations applied and `/bootstrap` carries both `authModes` and
  `deployment`.
- **The contract is clean.** Regenerating `api/openapi.json` on the merged tree
  produces a **zero-byte diff** against the merged file.
- **Desktop suite: 124 files, 2025 tests, all pass.** `tsc --noEmit` clean.
- **The `This Firetower` sub-nav seam does not join.**
  `desktop/src/ui/config/server-panes.ts` still carries
  `{ at: "mail", label: "Mail", filled: false }`, so `FILLED.length` is 1 and
  `ServerIndex.tsx:34` (`if (FILLED.length < 2) return null`) means **the
  sub-nav does not render at all**. `insideAt("mail")` falls back to `""`, and
  the `case "mail": return <Mail />` is inside a block comment in T2's source.
  **Mail appears once, not twice** — but at the bottom of the Deployment pane,
  T1's placeholder position, and `#/configuration/server/mail` renders a page
  identical to `#/configuration/server`. Three one-line edits outstanding: flip
  `filled` to `true`, uncomment the case, delete T1's trailing `<Mail />` at
  `Deployment.tsx:226`.
- **The predicate does not meet its subject.** Finding 3.

### Copy and test ids

Every string in T1's and T2's `SAYS` blocks matches the prototype's copy table
character for character, including the long deliberately-kept sentences.
`The server's own answer` and `Send a test to {address}` **are** in the
prototype's drawing and are not inventions. Finding 7 covers the six strings
with no table entry.

All seven slice-one `data-testid`s exist and were driven by name:
`pane-mail-empty`, `pane-mail-set`, `pane-mail-test-failed`, `pane-mail-env`,
`pane-signin-self`, `pane-signin-floor`, `pane-signin-hosted` — with finding 4's
caveat on which of the mail four are reachable on a default stack.

---

## What could not be checked, and why

This section is the boundary of what this verification covers. Read "QA passed"
as covering only what is above it.

- **`cargo test --workspace` never executed.** It does not compile (finding 1).
  **No Rust assertion in either branch has been run by anybody against the
  merged code**, including both engineers' own mail and policy tests. I also
  could not reach `ft-worker tmux::tests::the_environment_reaches_the_agent`,
  so this pass neither confirms nor contradicts its known pre-existing failure.
- **The client half of `just gen-check`.** `orval` would not run against a
  symlinked `node_modules` and there was no disk for a second dependency tree.
  The OpenAPI half is a verified zero diff and `tsc --noEmit` passes against the
  committed generated clients — partial evidence, not the check.
- **Spec §2 A3** — "a deployment whose only permitted sequence requires mail,
  with no mail available, fails to start". Owned by T3 per the spec. It does not
  hold today; it is the start-up half of finding 3 and is not raised separately.
- **The door itself.** `door-who-password`, `door-who-code`, `door-who-google`,
  `door-who-cloud`, the code step, `.otp`, and every `door-awaiting-*` state are
  T3's and are not built. T2's `Connect.tsx` change was exercised only as far as
  self-hosted password sign-in.
- **Everything below the React app.** Chrome against Vite proves no native path:
  `bridge.ts`, the updater, titlebar drag, the tray, the keychain, the native
  save sheet. `--dev` reaches `AllowOrigin::any()`, so this was never a
  production-shaped server. Nothing here exercises tenant separation.
- **Mobile.** No mobile tests were run and no mobile surface was driven, though
  both prototype string deletions were confirmed present in `mobile/`.
- **Slice-2 screens** were out of scope by design, as were the two deliberately
  unbuilt pane sections (*Who may join by Google*, *Sessions*).

### Two merge conflicts were resolved by QA and are unreviewed

To obtain a testable tree I resolved both conflicts myself, keeping both sides
in each case. **This resolution has not been reviewed and should not be owned by
the person who verified it:**

- `crates/ft-server/src/lib.rs` — T1's `mail: mail::Env::from_process()` and
  T2's `deployment: deployment()?` in the same `AppState` initialiser.
- `desktop/src/ui/config/Deployment.tsx` — T1's `import { Mail }` and T2's
  `import { insideAt }` on adjacent lines.

Both are mechanical. Neither is a judgement call I was entitled to make on the
engineers' behalf, and no other change was made to either branch.

### The disk ceiling

Measured on the verification host: a plain `cargo build --workspace` plus
partially-compiled test dependencies occupies **7.3 GB** of `target/`. Free
space fell from 6.3 GB to 2.7 GB over this pass, which is why the Rust suite was
never attempted beyond `--no-run`.

With 9.7 GB free:

- **Incremental, reusing the existing 7.3 GB `target/`: fits.** The outstanding
  work is the test binaries, roughly 2–3 GB. This is the cheap path.
- **Cold, from an empty `target/`: does not fit.** Budget around 10 GB for the
  full tree plus test binaries, so a cold run wants **12 GB or more** to be
  comfortable.

Nothing was pruned during this pass. Only the verification run's own Compose
project (`ft-qa-slice1`) was torn down; the other 26 containers on the host
belong to other sessions and were left alone.
