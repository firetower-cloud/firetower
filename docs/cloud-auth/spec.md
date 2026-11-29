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
`id`, `kind`, `user_id`, `email`, `token_hash`, `created_at`, `expires_at`,
`consumed_at`, `attempts`, `sent_to_ip`. Only the hash is stored, the same way
session tokens already are.

> One table rather than four because the lifecycle is identical — issue, send,
> expire, consume once — and four tables would be four places to get
> single-use enforcement subtly different.

**`auth_policy`** — a singleton row. Permitted methods, whether verified email
is required, minimum factors, allowed SSO domains, session lifetime,
`updated_by`, `updated_at`.

**`mail_settings`** and **`idp_client`** — plumbing, following
`api/connectors.rs:946-1027` exactly: secret in the vault, row exposes only
`has_secret: bool`.

**`auth_throttle`** — durable attempt counters, keyed by account **and** by
source address. Replaces the in-process map at `api/auth.rs:238-274`.

**Changes to `users`:** `password_hash` nullable (§0.1); `email_verified_at`
nullable timestamp.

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
- A2. With no SMTP configured, `auth_modes` omits `link` and `code`, the pane
  says mail is not configured, and password sign-in is unaffected.
- A3. A deployment whose only permitted method requires mail, with no mail
  configured, **fails to start** rather than booting into a locked door.
- A4. Secrets are never read back. The row answers `has_secret: true`.
- A5. Links in delivered mail use `FIRETOWER_PUBLIC_URL`. A forged `Host`
  header changes nothing.

**Demo line:** configure SMTP in `This Firetower → Mail`, press *Send a test*,
receive it.

---

## 3. Capability B — verified email and a throttle that holds

Email verification is meaningless without a throttle, and the existing
throttle does not survive a restart or cover any of the new methods, so they
ship together.

Verification is a `auth_challenge` of kind `verify`. An unverified user may
sign in and may read; what they may not do is anything that depends on being
reachable — and on a deployment where verification is required, they may not
act at all until they are verified.

**Acceptance criteria**
- B1. A new account receives a verification mail; following the link once
  verifies; following it a second time says so and does not error.
- B2. An expired link offers to send another without asking anything again.
- B3. Changing an email address verifies the new one **and notifies the old**.
  The change does not take effect until the new address is proven.
- B4. The throttle survives a restart.
- B5. The throttle is keyed on account **and** source address. Brute force
  against a named account from one address does not lock the real owner out
  from elsewhere.
- B6. Sign-in, verification and reset responses are **identical in body and in
  timing** whether or not the address is known here.

**Demo line:** create a user, receive the mail, follow the link, see verified
in People; restart the container mid-brute-force and watch the throttle hold.

---

## 4. Capability C — passwordless sign-in

One credential, two deliveries. A magic link and a six-digit code are the same
`auth_challenge` row reached two ways, which is what keeps single-use
enforcement in one place.

Lifetimes and limits (confirm against the security ruling before building):
link and code valid **10 minutes**, single use, **5** code attempts before the
challenge is destroyed rather than locked, resend on a **60-second** cooldown,
and issuing a new challenge invalidates the previous one for that address.

**Link prefetching is a correctness problem, not a curiosity.** Mail clients
and corporate security scanners follow links before a human does, and a naive
single-use link is consumed by the scanner and dead on arrival. The link lands
on a page that requires a deliberate action to complete; a `GET` never
consumes the challenge.

**Mobile leads with the code**, because a link opens in the system browser
rather than in the app. The code is not a lesser fallback — on a phone it is
the primary path.

**Acceptance criteria**
- C1. A link signs in once; the second use is refused and says why.
- C2. A code signs in once; a wrong code counts an attempt; the fifth wrong
  code destroys the challenge and says to request another.
- C3. A `GET` from a scanner does not consume the challenge. A human following
  the same link afterwards still signs in.
- C4. Requesting a link for an address that is not registered produces the
  same screen, the same body and the same timing as one that is.
- C5. Issuing a second challenge invalidates the first.
- C6. On mobile, the code is the primary control.

**Demo line:** on the door, ask for a code, read the mail, type six digits, be
signed in; use the same code again and be refused.

---

## 5. Capability D — sign-in policy and the floor

The `Sign-in` Organisation pane, the `auth_policy` row, the swappable `Policy`
from §0.2, and the two additions to `Bootstrap`: the extended `auth_modes`,
and `deployment` — which is the product decision `organisation.ts:666-688`
records as outstanding, read in `deploymentMode()` **and nowhere else**.

Effective policy is `max(floor, stored)`, computed server-side on every
evaluation and never folded into the stored row, so removing the floor from
the environment removes it from behaviour.

**Acceptance criteria**
- D1. Changing permitted methods changes what the door draws, with no restart.
- D2. With `FIRETOWER_AUTH_MIN_FACTORS=2`, single-factor options are **absent**
  from the pane and an API call that sets one is refused.
- D3. The refusal is enforced in the handler. A crafted request bypassing the
  UI is refused identically.
- D4. With `deployment=hosted`, `This Firetower` is absent — not greyed.
- D5. A self-hoster with no floor may permit password-only, and today's
  behaviour is unchanged.
- D6. The policy cannot be set to a state with no usable method.

**Demo line:** set `FIRETOWER_AUTH_MIN_FACTORS=2`, restart, open `Sign-in`,
see the single-factor options gone; `curl` the endpoint to set one and be
refused.

---

## 6. Capability E — SSO with Google and Microsoft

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
- **The cloud broker** — see `architecture.md` §4. Under threat-model review;
  unresolved until it returns.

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

## 7. Capability F — invitations

Replaces the temporary-password handoff with an emailed invitation, on
deployments that have mail. An `auth_challenge` of kind `invite`, carrying the
role chosen at invitation. Where there is no mail, today's behaviour stays.

**Acceptance criteria**
- F1. An invitation delivers, and accepting it creates the user with the role
  chosen, email already verified.
- F2. Expired and revoked invitations say which, and do not create a user.
- F3. An invitation cannot be redeemed twice, nor by a different address.
- F4. On a deployment with no mail, the temporary-password handoff is still
  offered and still works.

**Demo line:** invite a colleague in People, accept from the mail, see them in
the list with the role you chose.

---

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
| First credential | The file, then `ReplacePassword` | None. They arrive at the door and sign in by the method policy permits |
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
- G3. That administrator has no password, and that is not an error state
  (§0.1).
- G4. A self-hosted instance is unchanged: the wizard, the file, and
  `ReplacePassword`, exactly as today.
- G5. Seeding is idempotent. Re-running it against a provisioned instance
  changes nothing and does not create a second administrator.

**Demo line:** start a container with the provisioning environment set, open
it, and land on the door signed out rather than on the setup wizard.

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

## 9. Open, pending the security review

1. Whether emailed OTP is accepted as a second factor, or TOTP enters v1.
2. Whether the `amr`/`acr` claim is reliable enough to count SSO as two
   factors with Google and Microsoft specifically.
3. The broker's assertion contents, and what the instance must verify.
4. Confirmation of the lifetimes and limits in §4.
