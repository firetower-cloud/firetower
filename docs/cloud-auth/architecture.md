# Cloud authentication — the architecture

Derived from `scope-contract.md`. This part answers the configuration
question. The capability specifications, data model and endpoints follow in
`spec.md`, once the codebase map is in.

---

## 1. The question was two questions

> Should a Google client ID live in an environment variable at container
> launch, or in a setting an administrator edits in the UI?

Neither answer is wrong, which is the clue that the question is conflating two
different kinds of setting that happen to both be called configuration.

**Plumbing** is what wires this installation to the outside world. An SMTP
host and password. An OAuth client ID and secret. The public base URL that
redirect URIs are built from. These are *the operator's*: whoever runs the
container, pays for the mail provider, and registered the application with
Google. They change when the deployment changes, not when the business does.

**Policy** is what this organisation requires of its people. Which methods are
permitted. Whether email must be verified. How many factors. Which email
domains may join by SSO. How long a session lasts. These are *the
administrator's*: they change when the company's security posture changes, and
the person who changes them has no shell and should not need one.

Once separated, each has an obvious home, and the two deployment shapes stop
fighting:

| | Plumbing | Policy |
|---|---|---|
| **Owner** | Operator | Administrator |
| **Examples** | SMTP credentials, OAuth client id and secret, the public base URL | Which methods are permitted, must email be verified, minimum factors, allowed SSO domains, session lifetime |
| **Self-hosted** | The customer's own operator sets it | The customer's admin sets it |
| **Cloud** | **We** set it at spin-up | The tenant's admin sets it |
| **Surface** | `This Firetower` pane — operator only, **absent** for a hosted tenant | A new `Sign-in` Organisation pane — **present on both shapes** |

This is not a new rule. `docs/which-surface.md:51` already lists *"SSO,
password policy, trusted proxy, deployment settings"* as organisation-owned,
and `mayOperateDeployment` (`organisation.ts:735`) already hides the deployment
pane from a hosted tenant on the grounds that *"a hosted tenant is not the
operator at all: the proxy is the operator's, the deployment is the
operator's."* The split above is that rule applied to one more pane.

### Plumbing does not mean environment-only

An earlier draft of this document said plumbing lives in environment variables.
That was too rigid, and reconnaissance found the repository already shipping a
better pattern — at `crates/ft-server/src/api/connectors.rs:946-1027`, for an
install-owned OAuth client id and secret, which is very nearly this exact
problem:

> A typed database table behind an admin-gated `PUT`. The secret half goes to
> the vault. The row exposes only `has_secret: bool` — the secret is never
> read back, by anyone, ever.

Follow it. So there are **three layers**, with a precedence rule rather than a
choice:

| Layer | Holds | Changed by |
|---|---|---|
| **1. Environment** | What must exist before the first request is answered: root key, database URL, bind address, first administrator, and the policy **floor** | Restarting the container |
| **2. Database + vault** | SMTP settings, OAuth client credentials, sign-in policy | An administrator, in the UI, with no restart |
| **3. Defaults** | Everything unset | Us |

**Precedence: an environment value wins and locks the field.** In cloud we set
the plumbing at spin-up and the tenant cannot contradict it. A self-hoster who
prefers `.env` keeps working exactly as today. A self-hoster who prefers the UI
no longer has to restart a container to change an SMTP password.

A locked field is shown **locked, with the reason** — *"set in this
deployment's environment"* — and this is a deliberate exception to the
absent-never-greyed convention, on a distinction worth stating because it is
easy to get backwards:

- **A capability somebody may not have is absent.** A hosted tenant never sees
  the `This Firetower` pane. There is no reduced version, and a greyed one
  would invite a support question with no answer.
- **A field they own but cannot edit *here* is shown locked and says why.**
  They are the operator. They set it themselves, in the other place. Hiding
  their own value from them, or silently discarding an edit, is the confusing
  outcome.

### Why a cloud tenant needs no client ID at all

The v1 providers are Google and Microsoft, through OAuth applications **we
own**. A cloud tenant never sees a client secret because there is nothing for
them to supply — they turn SSO on and choose which email domains may use it.
A self-hoster may use our applications too, or register their own in the
`This Firetower` pane when their security team requires it.

Bring-your-own OIDC, when it arrives, is the case where a *tenant* genuinely
needs to supply an issuer URL and a client secret. That is the one setting
that will have to be policy-shaped and secret-bearing at once, and the schema
below leaves room for it rather than pretending it will never come.

---

## 2. The floor

One binary serves a self-hoster who may run password-only and a cloud tenant
who may not. The mechanism is a **floor**: a minimum the operator sets in the
environment, which the administrator may raise and may not lower.

```
FIRETOWER_AUTH_MIN_FACTORS=2        # cloud sets this; self-host leaves it unset
FIRETOWER_AUTH_REQUIRE_VERIFIED=1   # cloud sets this
FIRETOWER_AUTH_METHODS_ALLOWED=…    # optional operator allowlist
```

The effective policy is `max(floor, administrator's choice)`, computed server
side on every evaluation — never computed in the client, never cached into the
policy row at write time. A floor that was folded into the stored policy would
survive a container restart that removed it, which is the failure this ordering
exists to prevent.

Three consequences, and the third is the one that shapes the UI:

1. A self-hoster sets no floor, so the administrator has the full range and
   password-only remains available.
2. A cloud tenant's administrator opens the same pane and finds the
   single-factor options **absent** — not greyed, not disabled. The repo's
   convention is argued at `organisation.ts:742`: *"a disabled pane invites a
   support question; an absent one does not."* One sentence says the operator
   requires two factors, and that is the whole explanation.
3. **The server is the enforcement, not the pane.** `which-surface.md` is
   explicit that the surface rule *"is not a security boundary"* — a screen
   that does not draw a control does not stop anybody calling the endpoint. The
   floor is checked in the handler on every sign-in, every policy write, and
   every method enrolment.

---

## 3. How the door learns what to draw

`Bootstrap` (`crates/ft-server/src/api.rs:199`) is already the unauthenticated
"how do I knock" endpoint, and `auth_modes` already carries `password`,
`proxy`, `open`. Its doc comment already states the failure this prevents:

> *"A native client cannot see the deployment's configuration and must not
> guess: a password form shown to an SSO deployment is a dead end, and a
> browser round trip demanded of a laptop install is rude."*

New methods extend that list rather than inventing a parallel channel:

```
password | proxy | open | link | code | google | microsoft
```

And one field is added, which is the product decision
`organisation.ts:666-688` records as outstanding — *"how a deployment declares
itself hosted is a product decision nobody has taken"*:

```rust
/// Who operates this installation. `hosted` means somebody else does, and
/// the deployment panes are not this organisation's to open.
pub deployment: &'static str,   // "self-hosted" | "hosted"
```

`deploymentMode()` reads it there **and nowhere else**, which is what that
function's doc comment asks for: *"the day there is something real to read … it
is read here and nowhere else."* Switching the hosted branch on stays a
one-function change.

### What bootstrap must not become

It is unauthenticated and reachable by anyone who can find the port. It may say
*which methods exist*; it may never say *whether a given address has an
account*. Every door response that varies by whether an email is known is a
user-enumeration oracle, and on a VPN that was survivable. The rule for v1:
submitting an identifier returns the same response, with the same timing, known
or not.

---

## 4. The cloud SSO broker

One Google OAuth application cannot enumerate a redirect URI per tenant —
Google does not accept wildcard subdomains and the per-application redirect
list is finite. Registering an application per tenant is not operable.

So in cloud, one fixed callback host completes the IdP exchange and hands the
tenant instance a **short-lived signed assertion**, which the instance verifies
against the broker's public key. Self-hosters are unaffected: they point their
instance straight at Google with their own client, and the broker is not in the
path.

Both routes end at the same place — a verified external identity bound to a
Firetower user — so the instance has one code path with two front ends:

| | Self-hosted | Cloud |
|---|---|---|
| OAuth client | The customer's own, or ours | Ours, held by the broker |
| Redirect URI | The instance's own address | The broker's fixed callback |
| The instance verifies | The IdP's ID token | The broker's assertion |

This is under threat-model review, and the questions put to the reviewer are
the ones that decide whether it is safe: assertion replay, **audience
confusion** — an assertion minted for tenant A being accepted by tenant B —
key rotation, blast radius if the broker is compromised, and open redirect in
the handoff. The design is not settled until that comes back, and it is listed
as an assumption rather than a decision.

---

## 5. The weak point, stated plainly

The cloud policy is "no sign-in without two factors", and the second factor
available on every account is a code sent to the registered email address.

**If password recovery reaches the same mailbox as the second factor, both
factors collapse into control of one inbox.** Calling that two-factor is
precise about the mechanism and misleading about the protection.

It is what most of the industry shipped as a v1 and it is materially better
than a password alone — it defeats credential stuffing, reused passwords, and
every breach-list attack, which is the bulk of the real traffic. It does not
defeat a compromised mailbox, and Firetower holds model-provider credentials
and PTY access into developer machines, so the thing behind the door is worth
more than the average SaaS account.

The position taken here, pending the security ruling:

- Email-based second factor ships in v1, because shipping nothing is worse.
- **TOTP is a named fast-follow, in the same quarter**, not a someday.
- The artifact and this document call it *email-based two-step*, not
  *two-factor authentication*, because the stronger claim is not true yet.
- A password reset does not satisfy the second factor in the same journey — a
  mailbox that just reset the password must still produce a code, so a single
  intercepted reset email does not walk straight in.

If the reviewer refuses it, TOTP moves into v1 and the ticket plan grows by
one. That is the cheaper discovery to make now than after launch.
