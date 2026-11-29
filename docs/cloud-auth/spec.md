# Cloud authentication — specification

Derived from `scope-contract.md` and `architecture.md`, written against the
codebase map. Each capability below is self-contained and carries its own
acceptance criteria, so decomposition into tickets is extraction rather than
reinterpretation.

---

## 0. Two blockers found in reconnaissance

Both are small to fix and both stop the feature dead if they are found during
implementation instead of now.

### 0.1 An SSO user cannot exist

`users.password_hash` is `NOT NULL`, and `must_change_password` can only be
cleared by `set_password`. A user provisioned from Google has no password and
never will have one, so creating them the ordinary way produces an account
that is **permanently locked out**: the gate demands a password change, and
the only exit requires knowing a password.

**And this is now bigger than SSO.** A cloud organisation has no passwords at
all, so *every* cloud user is an account with no password — not an edge case
but the normal shape.

Required: `password_hash` becomes nullable, and the must-change gate is
satisfied by *having any usable credential* rather than by having set a
password. A user with a verified external identity and no password is a valid,
fully-functioning account — that is the normal shape of an SSO user, not an
edge case.

### 0.2 `Policy` is immutable and loads before the database

`Policy` is read from the environment once at start-up (`lib.rs:153`), before
the database is open, and `/bootstrap`'s `authModes` is a deliberate immutable
copy of it (`lib.rs:94-99`). Every method configured in the database —
which is all of them except `password`, `proxy` and `open` — is therefore
invisible to the door.

Required: `Policy` becomes swappable, following the in-house precedent of
`providers::Connections` — **replace the whole cached value, never mutate it**
— and is refreshed when sign-in configuration is written. `modes()` then
answers from the current policy rather than from a start-up snapshot.

This is the single most structural change in the feature. Nothing else works
until it does.

---

## 1. Data model

New tables, in the style of `migrations/server/`.

**`auth_identity`** — an external account bound to a user.
`user_id`, `provider` (`google` | `microsoft`), `subject` (the IdP's stable
`sub`, never the email), `email_at_link`, `linked_at`, `last_seen_at`.
`UNIQUE (provider, subject)`.

> The subject is the identity, not the address. Email addresses are reassigned
> inside companies; `sub` is not. Keying on the address is how a departing
> employee's replacement inherits their account.

**`auth_challenge`** — one table for every single-use emailed credential:
magic links, sign-in codes, verification links, invitations.
`id`, `kind`, `user_id`, `email`, `created_at`, `consumed_at`, `attempts`,
`sent_to_ip`, plus the transaction bindings the review requires — tenant,
purpose, intended address and authentication generation.

> One table rather than four because the lifecycle is identical — issue, send,
> expire, consume once — and four tables would be four places to get
> single-use enforcement subtly different.

**A sign-in challenge carries one credential** — the eight-digit code. Magic
links are no longer a way in, so there is no second credential to keep in step
and no cross-browser handoff to support. Verification and invitation links
remain, and neither creates a session, so either may be completed from any
browser.

**`auth_policy`** — a singleton row. Permitted methods, whether verified email
is required, minimum factors, allowed SSO domains, session lifetime,
`updated_by`, `updated_at`.

**`mail_settings`** and **`idp_client`** — plumbing, following
`api/connectors.rs:946-1027` exactly: secret in the vault, row exposes only
`has_secret: bool`.

**`auth_throttle`** — durable attempt counters, keyed by account **and** by
source address. Replaces the in-process map at `api/auth.rs:238-274`.

**Changes to `users`:** `password_hash` nullable (§0.1); `email_proven_at` and
`email_proven_by` — *how* an address was proven, not merely that it was, so a
later question about whether to trust it has something to read.

---

## 2. Capability A — the mail path

See `mail.md` for the reasoning. One SMTP transport (`lettre`), configured by
environment or by the `This Firetower` pane, with
`FIRETOWER_PUBLIC_URL` mandatory once mail is on — **every link is built from
it and never from a request's `Host` header**, because a link built from an
attacker-chosen header is a link delivered to an attacker's server.

**Acceptance criteria**
- A1. With SMTP configured, a test send from the pane delivers, and reports the
  transport error verbatim when it does not.
- A2. **Mail is available only once a test send has succeeded**, not merely
  once settings are present. On a deployment where the code step is required,
  a single wrong character in a host or password would otherwise mean nobody
  can sign in at all — silently, with no way back in. The gate is at
  enablement rather than an ongoing health claim, and **changing any mail
  setting clears it**. With mail unavailable, `auth_modes` omits
  `password+code`, the pane
  says mail is not configured, and password sign-in is unaffected.
- A3. A deployment whose only permitted sequence requires mail, with no mail
  available, **fails to start** rather than booting into a locked door.
  **Owned by T3**, not T1 — it has to read the auth policy, so it belongs with
  the ticket that owns the relationship between a permitted sequence and the
  mail it depends on.
- A4. Secrets are never read back. The row answers `has_secret: true`.
- A5. Links in delivered mail use `FIRETOWER_PUBLIC_URL`. A forged `Host`
  header changes nothing.

**Transport decisions taken during implementation, all kept:**

- `smtp://` means STARTTLS **required**, not opportunistic. A relay that stops
  offering it must fail rather than silently sending credentials in the clear.
  `?tls=none` is the explicit opt-out.
- A test send goes to **the caller's own account address**, never one supplied
  in the request. A route that mails anywhere is an open relay with a password
  on it.
- `mail::Origin` has no constructor that can see a request, a `HeaderMap`, a
  `Host` or a `Uri`. The guarantee that links are not built from attacker-chosen
  headers is the type, not a convention.
- `Relay` has no `Debug` and the SMTP URL is hand-parsed, because `from_url`'s
  error can carry the password.

**Demo line:** configure SMTP in `This Firetower → Mail`, press *Send a test*,
receive it.

---

## 3. Capability B — the throttle, and how an address gets proven

### Verification is not a step

Dropped at gate review, on reasoning better than the design it replaced:

> If a code is sent to an address and comes back, the address is proven. That
> is what the code *is*. If Google signs somebody in, Google proved it.

Verification was ever a separate ceremony only because **password sign-in
proves nothing about an address**. Every other method proves it as a side
effect of working. So there is no verification screen, no unverified-account
state, no pending badge, and no expired-verification dead end.

`email_proven_at` and `email_proven_by` are written by whichever method proved
it. An address on a self-hosted password-only account is simply unproven, and
that is not an error — it only means nothing should be sent to it that matters.

**One verification journey survives: changing your address.** A new address
must be proven before it starts receiving codes, or an account could be
pointed at somebody else's mailbox, or at one its owner cannot read. The old
address stays authoritative until the new one is proven, and both are notified
when it completes.

An invitation needs no verification either. The invited person receives a code
at the address they were invited at; redeeming it *is* the proof.

### The throttle

The existing lockout is held **in memory** (`api/auth.rs:238-274`), keyed per
username, 10 attempts, 15 minutes. Behind a VPN that is adequate. On the
internet it is two defects: it resets on every restart — and in cloud we
restart for deploys — and it lets anyone lock out any user they can name, for
free, indefinitely.

It matters more now than when it was written, because **the emailed code is
the only credential a cloud account has.** There is no second thing standing
behind it.

**Acceptance criteria**
- B1. The throttle survives a restart.
- B2. It is keyed on account **and** source address. Brute force against a
  named account from one address does not lock the real owner out from
  elsewhere.
- B3. There is **no anonymous, unconditional, account-wide lockout** — which
  is what ships today.
- B4. Limits are enforced **before** Argon2 runs, not after.
- B5. Sign-in and code-request responses are **identical in body and in
  timing** whether or not the address is known here, using a fixed dummy hash
  at current parameters.
- B6. Changing an address proves the new one first, keeps the old one
  authoritative until it completes, and notifies both.

**Demo line:** restart the container in the middle of a brute-force run and
watch the throttle hold; then sign in normally from another address while that
run is still going.

## 4. Capability C — password, then a code

**The cloud sign-in sequence is username and password, *then* an emailed
code.** Both, in order. Google is the alternative single-step path.

Corrected at gate review: an earlier draft read the requirement as *code or
Google* and removed passwords from cloud entirely. The requirement is
*(password + code)* or *(Google)*. The code is a **second step in one
sequence**, not a sign-in method of its own.

| | |
|---|---|
| **Cloud** | Password, then code. Or Google |
| **Self-hosted** | Password alone, unchanged. The code is available once SMTP is configured and the administrator turns it on |

> **No link ever signs anybody in.** A link accepts an invitation or confirms
> an address change. Signing in is always password-and-code, or Google.

| | |
|---|---|
| Code | **8 decimal digits**, **5 minutes**, **5 guesses**, stored under a **server-keyed HMAC** so a database dump cannot be walked offline |
| Resend | 1/minute and 5/hour per account, 20/hour per source address |
| Reissue | A new code invalidates the previous one for that purpose |

**The reset path must not skip the code.** Password recovery also reaches the
mailbox, so if a reset let somebody straight in, the second step would buy
nothing. A reset changes the password; signing in afterwards still requires a
code.

**Acceptance criteria**
- C1. A correct password alone does not sign in on a deployment requiring the
  code. It advances to the code step and nothing more.
- C2. A code signs in once; reusing it is refused and says why.
- C3. A wrong code counts an attempt; the fifth destroys the challenge and
  asks for another. The password step is not re-run.
- C4. A wrong password and an unknown username produce the same response, the
  same body and the same timing.
- C5. Issuing a second code invalidates the first.
- C6. A password reset changes the password only. The next sign-in still
  requires a code.
- C7. Abandoning the sequence at the code step leaves no usable session —
  tested by calling an ordinary endpoint with whatever the first step returned.

**Demo line:** sign in with username and password, read the mail, type eight
digits, be signed in; use the same code again and be refused.

## 5. Capability D — sign-in policy and the floor

The `Sign-in` Organisation pane, the `auth_policy` row, the swappable `Policy`
from §0.2, and the two additions to `Bootstrap`: the extended `auth_modes`,
and `deployment` — which is the product decision `organisation.ts:666-688`
records as outstanding, read in `deploymentMode()` **and nowhere else**.

**The floor is an allowlist, not a count.** `FIRETOWER_AUTH_METHODS` names
what the operator permits; the administrator chooses within it and cannot
step outside it. In cloud we set `password+code,google` — the pair is one
entry, because what is permitted is a *sequence* rather than a set of
interchangeable methods. Effective policy is the intersection, computed
server-side on every evaluation and never folded into the stored row — so
removing the allowlist from the environment removes it from behaviour.

**Acceptance criteria**
- D1. Changing permitted methods changes what the door draws, with no restart.
- D2. With `FIRETOWER_AUTH_METHODS=password+code,google`, password-on-its-own
  is **absent** from the pane and an API call permitting it is refused.
- D3. The refusal is enforced in the handler. A crafted request bypassing the
  UI is refused identically.
- D4. With `deployment=hosted`, `This Firetower` is absent — not greyed.
- D5. A self-hoster with no floor may permit password-only, and today's
  behaviour is unchanged.
- D6. The policy cannot be set to a state with no usable method.
- D7. `panesFor` grows a **third tier**. It knows everybody's panes and the
  operator's; it needs the administrator's, which is where `Sign-in` belongs.
  The server already works this way — `rename_organization` and
  `set_telemetry_settings` are `admin` — so this closes a gap between the two
  rather than inventing a rule.

**Prerequisites in `styles.css`, all found by prototyping and all
pre-existing.** Four, and none of them is this feature's fault:

- **`.steps` collides.** `:3110` `.first .steps` is a row setting no axis,
  `:5654` `.steps` is `Updates.tsx`'s column, and the later wins — so the
  door's progress rules compute to 3px by 0px.
- **`.first .card`'s `max-width: 100%` is inert.** `.first` is a grid whose
  implicit column is `minmax(auto, max-content)`, and the card's `420px` *is*
  its max-content — so the track grows to 420, the max-width resolves to 420,
  and at a 390 viewport the card lays out 420 wide inside a 354 box and is
  silently clipped. One line: `.first { grid-template-columns: minmax(0, auto) }`.
- **A control on a lifted surface needs `--color-overlay`.** The step-up's
  code cells are `--color-raise` and so is `.dlg`, so they are exactly the
  colour of the sheet they sit on and disappear. `.lift .pk` and `.pop .pk`
  already solve this; the code field needs the same rule.
- **`.lsec > .note` is a direct-child selector**, and notes inside a
  `[data-of]` switching wrapper lose the 72ch cap and run the full width.
  `.lsec .note` is the better rule.

The first of these blocks the door's progress indicator. (Original note:)
`styles.css` has a collision that breaks the door's progress
rules: `:3110` `.first .steps` is a row setting no axis, `:5654` `.steps` is
`Updates.tsx`'s column, and the later wins — so the rules compute to 3px by
0px. Found while prototyping. It is a pre-existing defect rather than part of
this feature, and it has to be fixed before the door's progress indicator can
be built on it.

**Demo line:** set `FIRETOWER_AUTH_METHODS=password+code,google`, restart,
open `Sign-in`, see password-alone gone; `curl` the endpoint to permit it and
be refused.

---

## 6. Capability E — SSO with Google

**Microsoft is out of v1.** It stays in the prototype as a drawn-but-not-shipped
provider. Dropping it also drops Microsoft's issuer quirks — the `common`
endpoint is an authorization entry point and not an issuer wildcard — which
would have been a tenant-validation problem of its own.

**Far less new than it looks.** `crates/ft-server/src/connectors.rs` is already
a spec-compliant OAuth 2.1 client: PKCE S256 (`:453-481`), RFC 9728/8414
discovery including the `openid-configuration` leaf (`:102-230`), RFC 7591
dynamic registration (`:279`), `authorize_url` (`:489`), `exchange` (`:577`),
`refresh` (`:613`), single-use `state` in a database row with the verifier
never leaving the server, a gate-exempt browser callback that renders HTML
(`api/connectors.rs:232-323`) — and it **already special-cases Google**
(`:525-528`).

Genuinely new, and all of it security-critical:

- **ID token validation.** JWKS fetch and cache, signature verification,
  `iss`, `aud`, `exp`, and `nonce`. **None of this exists anywhere in the
  codebase.** An OAuth client that does not validate the ID token is not
  authentication; it is a confused deputy.
- **Account linking.** Match on `(provider, subject)`. Never on email alone —
  an IdP that lets a user set an unverified address would otherwise be an
  account-takeover path.
- **JIT provisioning**, gated on the allowed-domain list, and requiring §0.1.
- **The browser round trip on native clients.** `Connect.tsx:483` currently
  says *"the app cannot do it yet."* Desktop and mobile both need to send
  somebody to a browser and get them back. This is client work on two
  surfaces, not a server change.
- **No broker.** Dropped at gate review: each customer registers their own
  Google client, so there is no shared application whose redirect URIs would
  need to cover every tenant hostname. Cloud and self-hosted configure Google
  identically, in the interface.

**Acceptance criteria**
- E1. An ID token with a bad signature, wrong `aud`, wrong `iss`, expired, or
  a mismatched `nonce` is refused. Each case separately tested.
- E2. A returning user matches on `(provider, subject)`, not on email. Changing
  the address at the IdP still signs the same person in.
- E3. A user whose domain is not allowed is refused and told so, and **no
  account is created**.
- E4. A JIT-provisioned user with no password can sign in again, reach every
  surface, and is not trapped by the must-change gate.
- E5. Desktop and mobile complete the round trip. Abandoning it mid-way leaves
  nothing behind; returning after expiry says so and offers to start again.
- E6. Linking a second provider to one account does not create a second user.

**Demo line:** from the desktop app, press *Continue with Google*, complete it
in the browser, land back in the app signed in.

---

## 7. Capability F — invitations, as a code

**An invitation is eight digits, not a link.** Confirmed at gate review: the
rule *no link ever signs anybody in* applies here too, and an invitation that
creates an account is as much a way in as a sign-in.

So the invitation email carries a code and a plain, untokenised address of the
instance. The invited person goes to the ordinary door, types the address they
were invited at and the code, and **that is the acceptance** — there is no
separate accept screen, no tokenised link to forward, and redeeming the code
*is* the proof of the address.

The `auth_challenge` of kind `invite` binds tenant, inviter, intended address
and the role chosen at invitation.

**Acceptance criteria**
- F1. The invitation delivers, and redeeming it at the door creates the user
  with the role chosen and the address already proven.
- F2. Expired and withdrawn invitations say which, and create no user. Both
  are states on the ordinary door rather than a screen of their own.
- F3. An invitation cannot be redeemed twice, nor against a different address.
- F4. Changing the role or withdrawing the invitation invalidates the code.
- F5. On a deployment with no mail, the temporary-password handoff is still
  offered and still works.

**Demo line:** invite a colleague in People, read the code from the mail, type
their address and the code at the door, and watch the account exist with the
role you chose.

## 7a. Provisioning — the cloud instance must not ask the setup questions

A gap in the first draft, closed here because it changes a screen.

`Setup.tsx` is the first-boot wizard: it names the organisation, creates the
first administrator from the temporary password in a file, and is what makes
`server_id` stop being `None`. It is correct for a self-hoster, who has just
started a container and is the only person who could answer.

**A cloud tenant must never see it.** By the time their instance exists they
have already proven an email address and named their organisation on the
sign-up surface, and asking again — in a different interface, with a password
from a file they have no shell to read — is the worst first thirty seconds the
product could offer.

So provisioning seeds what setup would have asked:

| | Self-hosted | Cloud |
|---|---|---|
| Organisation name | Typed in `Setup` | Seeded at spin-up |
| First administrator | Temporary password in a file | Seeded from the proven sign-up address, **already verified** |
| First credential | The file, then `ReplacePassword` | A password carried from sign-up, or set at first entry. Then the code, as every later sign-in does |
| `server_id` | Set when setup completes | Set at spin-up |

The consequence for the door: a hosted instance boots **already set up**, so
the first human request lands on sign-in rather than on a wizard. `Setup` is
reachable only when `server_id` is `None`, which on a hosted instance is never
true — meaning no new gate is needed, only the seeding.

**The sign-up surface itself is out of scope.** It lives outside this
repository. The contract between it and an instance is the whole of what this
specification needs:

> Provisioning is handed a verified email address, an organisation name, and a
> deployment mode. It returns an instance that is set up, has one administrator
> with that address marked verified, and has the operator floor applied.

**Acceptance criteria**
- G1. A hosted instance with seeded provisioning never renders `Setup`.
- G2. Its first administrator's address is verified without a verification
  mail — the sign-up surface already proved it, and asking twice is asking
  twice.
- G3. The administrator arrives with a usable password and is not asked the
  setup questions again. A user with **no** password remains valid, for
  Google-only accounts (§0.1).
- G4. A self-hosted instance is unchanged: the wizard, the file, and
  `ReplacePassword`, exactly as today.
- G5. Seeding is idempotent. Re-running it against a provisioned instance
  changes nothing and does not create a second administrator.

**Demo line:** start a container with the provisioning environment set, open
it, and land on the door signed out rather than on the setup wizard.

## 7c. Two traps found while building

Both found by implementation rather than by specification, and both recorded
so they are not rediscovered the hard way.

**A way is advertised only if it can actually be completed.** `auth_modes` must
never name a sequence a person cannot finish — a door that draws a Google
button with no client behind it, or a code step with no working relay, is worse
than one that draws neither. The predicate lives on `Way` and every provider
answers it: `password+code` against mail availability, `google` against a
configured client. Writing it as three ad-hoc checks in three tickets is how
`auth_modes` ends up honest about one method and lying about another.

**Session lifetime cannot be honoured at `open_session` alone.** `session_user`
slides expiry forward on every request, so setting a 12-hour absolute lifetime
when a session opens would produce a session that silently slid back to the
default on its first request. Whoever builds session lifetime has to change
the sliding behaviour at the same time, or the setting is decorative. The
columns exist in `auth_policy`; the control was deliberately not built until
this is decided.

## 7d. A third state for a control: not absent, not locked — not ready yet

Decided at integration, after T2 found the gap.

On a deployment with no mail, an administrator can pick *Then a code* in the
`Sign-in` pane and receive a refusal under the control. The write path is
right to refuse it. The pane is wrong to have offered it without warning.

This product already has two settled answers and needed a third:

| Situation | How it draws |
|---|---|
| A capability **this person may not have** | **Absent.** *"A disabled pane invites a support question; an absent one does not."* |
| A field **they own but set elsewhere** | **Locked**, naming the variable that took it |
| A capability **they may have but have not set up** | **Offered, with what it needs** |

The third is not greying and must not look like it. The option stays
selectable and the row carries a prerequisite line naming what is missing and
where to go — the same shape as the Mail pane's own empty state, which
already says a thing is unavailable and where it is configured.

Greying it would be wrong for the reason the convention exists: it would read
as *you may not have this*, when the truth is *you may, and here is the one
step*. Hiding it would be worse — a self-hoster would have no way to discover
that the sequence exists.

**Correction, from QA.** There is currently **no refusal at all** — because
`Reachable::of` still hardcodes `mail: true` pending the T1 merge, the API
accepts `password+code` on a deployment with no mail *and advertises it*. So
the gap is not "the pane fails to pre-empt an honest refusal"; it is that a
deployment can be put into the lockout state the gate exists to prevent. The
merge connects the wire. Until it does, this is a defect rather than polish.

**Once the wire is connected**, the refusal is honest and says what to do, and
the prerequisite line above becomes the polish that makes it unnecessary.
## 7e. A client that cannot see the whole value must not send the whole value

Found by QA in the `Sign-in` pane, and general enough to be worth keeping.

The server computes effective policy as the intersection of the operator
allowlist and the stored row, on every read, **never folding the allowlist
into storage** — §5, tested and green. The pane then defeated it: shown the
*effective* list, it wrote that back as the new *stored* row, so toggling one
option on a narrowed deployment silently deleted every entry the allowlist was
hiding. Removing the allowlist afterwards did not bring them back.

The server-side test passed throughout, which is the lesson: **a test that
proves the handler right says nothing about what the client sends it.** The
regression test has to drive the write the pane actually makes.

The durable fix is to make it unrepresentable — a delta on the wire, or a
`GET` that returns stored and effective separately so the pane edits the one
and displays the other. Correcting the pane alone leaves the next filtered
pane free to do it again.

## 8. Testing strategy

- **Unit** — policy evaluation including the floor, challenge lifecycle,
  throttle keying, ID-token validation (table-driven over the E1 cases).
- **Integration against a real database** — every acceptance criterion above.
  Mail is captured by an in-process SMTP sink, not mocked at the call site, so
  the message that would actually be delivered is the thing asserted on.
- **Client** — door rendering driven by every `auth_modes` combination,
  including combinations the server cannot currently produce.
- **Adversarial, written from the security report** — replay, cross-tenant
  assertion, enumeration by timing, scanner prefetch, revoked-session reuse.
  These are regression tests for findings, so each one cites its finding id.

## 9. The security posture, decided

The review ruled that cloud must not rely on email alone and recommended TOTP,
with WebAuthn preferred. **The product owner declined it at gate review**, and
the requirement was clarified rather than overruled: what was asked for was
never two factors, but a **trusted channel** — an emailed code or Google —
instead of a password that can be guessed, reused or found in a breach list.

That is a coherent and honest position. It is **not** two-factor authentication
and this specification does not call it that anywhere. Recorded as an accepted
risk, with what is accepted stated plainly:

> **In cloud, the mailbox is the account.** Anyone who controls a user's email
> can sign in as them. There is no second factor to stop it, and Firetower
> holds model-provider credentials and terminal access into developer
> machines.

What offsets it, and what must therefore ship rather than being optional:

- **Step-up re-authentication** — a fresh code — before revealing or exporting
  a secret and before privileged administration. Not a second factor; a second
  *moment*. It ships because a confirmed High finding has session tokens
  leaking into stream URLs and debug traces, so a stolen session must not hand
  over the vault.
- **The durable throttle** (§3), which is what stops the one remaining
  credential being brute-forced.
- **Enumeration-safe responses**, since the address is now the whole username.
- **Google SSO as the better path**, recommended in the interface rather than
  merely offered — a customer whose Google accounts already carry MFA inherits
  it, and that is the cheapest real improvement available.

**WebAuthn remains the upgrade that would close this**, and the groundwork does
not have to be laid now: no factor model is being built, so adding one later is
additive rather than a migration.

### Trusted proxy is removed

Not deprecated — removed, along with `FIRETOWER_TRUSTED_PROXY_HEADER` and
`FIRETOWER_TRUSTED_PROXY`. It was never a feature in its own right: it was the
reason a password was safe, and the reason was the network rather than the
header.

**Removing it removes two confirmed vulnerabilities**, both reproduced against
a live container by the audit: a disabled user is still admitted through the
header, so offboarding is incomplete; and `FIRETOWER_AUTH=none` with a proxy
configured admits requests carrying no identity header at all.

Anyone relying on it today has a better path than they had before, because
Firetower now speaks to Google itself rather than believing something that
does. That migration note belongs in the release, not in a footnote.

`auth_modes` is therefore `password · password+code · google · open`, and
**there is no standalone `code`** — the vocabulary names sequences a person
can complete, not credentials the server understands. `open` survives
as a development affordance and must be enforced as loopback-only.

### Password is not an equal choice

Absent in cloud. Present in self-hosted, and presented as the **weaker
option** — a line of guidance toward the code or Google, not a warning. It was
safe behind a VPN; it is the weakest thing on the list once an instance can be
reached from anywhere.

Remaining requirements from the review that are unaffected by this decision —
session lifetimes, Argon2 parameters for self-hosted passwords, cookie
transport, rate-limit dimensions, revocation closing live streams and PTYs —
are unchanged and listed in `docs/security/platform-audit.md`.

## 10. The ticket plan

**Shipping first: three tickets.** The smallest thing that puts a trusted
second step in front of every cloud sign-in.

| | Ticket | Blocked by |
|---|---|---|
| **T1** | Mail transport, public URL, SMTP configuration | — |
| **T2** | Swappable `Policy`, bootstrap extension, `Sign-in` pane, `panesFor` third tier, method allowlist, removal of trusted proxy | — |
| **T3** | The password-then-code sequence, the durable throttle, enumeration-safe responses | T1, T2 |

T1 and T2 are independent and run together. Nothing demonstrates until T1
lands.

**Deferred, and additive when they come.** None requires a migration or
rework of the above.

| | Ticket |
|---|---|
| **T4** | Google SSO: ID-token validation, linking, JIT provisioning, nullable `password_hash` |
| **T5** | The browser round trip on desktop and mobile |
| **T6** | Invitations — the temporary-password handoff still works until then |

**Four stylesheet prerequisites**, all pre-existing and found by prototyping:
`.steps` collides so the door's progress rules compute to 3px by 0px;
`.first .card`'s `max-width: 100%` is inert against a `max-content` grid
track, so the card is clipped at 390; a control on a lifted surface needs
`--color-overlay`; and `.lsec > .note` loses its width cap inside a switching
wrapper. The first blocks T3.

**Security remediation is a separate track.** Nine platform findings and a
confirmed cross-user event leak on `/api/v1/events/stream`. Public exposure is
blocked pending abuse controls, outbound network restrictions, session
transport and revocation fixes, and enforced worker isolation.
