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
password | open | code | google
```

Note what left: `proxy` is **removed**, not deprecated. It was never a feature
in its own right — it was the reason a password was safe, and the reason was
the network. Removing it also removes two vulnerabilities the audit confirmed
against a live container.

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

## 4. The cloud SSO broker — accepted, with a changed handoff

One Google OAuth application cannot enumerate a redirect URI per tenant, and
registering an application per tenant is not operable. A central broker at one
fixed callback host is therefore the design, and the security review
**accepted it** — with one substantive change to how the handoff works.

**The assertion does not travel through the browser.** An earlier draft had the
broker hand the instance a signed assertion by redirect. Instead:

1. The tenant instance opens a **five-minute login transaction** — a 256-bit
   nonce, browser binding, a PKCE-like redemption challenge, the expected
   provider, its own immutable tenant and instance identity, and its registered
   callback — and registers it at the broker with a tenant-specific credential.
2. The broker completes the IdP exchange and returns, through the browser, a
   **256-bit single-use opaque code** and nothing else.
3. The instance redeems that code **back-channel, over authenticated TLS**,
   presenting its own credential and the redemption verifier. Only then does
   the assertion exist, and only on that channel.

The browser carries a reference, never a credential. Short expiry is not
replay protection on its own.

**The assertion binds** a dedicated type (`ft-sso-login+jwt`) and version, a
fixed broker issuer, **exactly one tenant-specific audience**, the immutable
tenant and instance ids, the provider issuer and stable subject, the
transaction id and nonce, the exact registered callback, the redemption
challenge, `iat`/`nbf`/`exp`, a unique `jti`, and the assurance actually
established. Email is an attribute, never an instruction to link or grant.

**The instance verifies** signature against its configured key source with an
explicit algorithm allowlist — rejecting `none`, algorithm confusion and
token-supplied `jku`/`x5u` — then the exact issuer, a **single exact local
audience**, and its own tenant and instance ids compared against *local
configuration rather than anything the caller supplied*. The property that
matters: **an assertion minted for tenant A must fail at tenant B even though
both trust the same broker key and the email matches.** Then timing, the
pending local transaction, and atomic single consumption of code, transaction
and `jti` in durable storage.

Lifetimes: **assertion and code 60 seconds**, pending transaction **five
minutes**, clock skew **30 seconds maximum**.

**And the part worth saying plainly:** a compromised broker can mint any
identity for every tenant that trusts it. Audience checks prevent confusion and
replay; they do not prevent malicious signing by the issuer. That is the price
of a fixed callback, it is accepted deliberately, and what bounds it is that an
assertion produces only a *preliminary* session — local MFA still has to
complete, and an assertion can never reset, recover or link a factor.

Self-hosters are unaffected. They point their instance straight at Google with
their own client and the broker is not in the path.

---

## 5. Two factors, asked for and then not

The scope contract carried this as assumption 1: cloud mandates two factors,
with a code to the registered mailbox as the second. The security review
**refused it** — if password recovery reaches the same mailbox as the code,
inbox control hands an attacker both, and *two email challenges are one
compromised channel*. It recommended TOTP, preferring WebAuthn.

**At gate review the requirement turned out to be something else.** What was
asked for was never MFA. It was a **trusted channel**: cloud sign-in should go
through an emailed code or Google, rather than a password that can be guessed,
reused, or found in a breach list. Single factor — but a verified one, and not
one the user chooses badly.

So the design lands somewhere neither draft expected, and simpler than both:

| | |
|---|---|
| **Cloud** | An emailed code, or Google. **No passwords at all** — so no password reset, and no replace-password screen |
| **Self-hosted** | Unchanged. Password works; a code once SMTP is configured; Google once a client is configured |
| **Magic links** | **Not a way in.** A link verifies an address or accepts an invitation; it never creates a session |
| **TOTP, recovery codes, restricted sessions** | Not built |
| **Microsoft** | Not in v1 |

**What dropping the magic link bought.** A link creates a session, so it had to
be completed by the browser that asked for it — which meant a landing page
with two states, a cross-browser code handoff, and a defence against mail
scanners that render pages and submit forms. All of that was the single most
intricate part of the design and none of it is needed now. A code is typed
into the window that is already waiting.

**What is being accepted, stated plainly:** in cloud, *the mailbox is the
account*. Anyone controlling a user's email can sign in as them, and Firetower
holds model-provider credentials and terminal access. This is a decision taken
with the review's recommendation in hand, not an oversight — and it is
recorded in the specification as an accepted risk rather than buried.

What offsets it ships rather than being optional: step-up re-authentication
before a secret is revealed or exported, the durable throttle, enumeration-safe
responses, and recommending Google in the interface rather than merely
offering it, since a customer whose Google accounts already carry MFA inherits
it for free.

**WebAuthn is the upgrade that closes this**, and nothing here makes it harder
later: no factor model is being built, so adding one is additive rather than a
migration.

---

## 6. Two features called "Google sign-in", and only one is in v1

Raised at gate review: should a cloud tenant ever supply a Google client id and
secret? **No — and the confusion is worth naming, because two different
features share a name and they have opposite answers.**

**(1) Sign in with Google, as an identity convenience.** Somebody has a Google
account; we use it to prove who they are. The consent screen says *Firetower*.
Zero configuration — a tenant clicks a button that was always there. This is
v1.

**(2) Bind my company's Google Workspace as the identity provider.** An
enterprise control: Acme wants every Firetower access governed by Acme's own
tenant, their own app registration, their own conditional-access policy, their
own audit trail. This **requires** per-tenant configuration, because the whole
point is that it is their registration and not ours. This is the same feature
as bring-your-own-OIDC, and it is out of v1.

Conflating them is what makes the question look hard. Firetower wants (1).

### What comparable products do, and why they differ

| | Hosted | Self-hosted |
|---|---|---|
| **Windmill** | Sign up with Google, GitHub, GitLab or Microsoft. No configuration | Instance settings → Authentication → SSO: toggle Google, enter client id and secret |
| **Supabase** | **Bring your own** client id and secret, even hosted | Same |
| **Grafana** | Org settings hold a client id and secret | `grafana.ini`, `[auth.google]` |

**Windmill is the precedent, and it is the same split proposed here.**

**Supabase looks like a counterexample and is not.** Its sign-in is for *your
application's end users*, so the Google consent screen has to say *Acme Todo
App* and not *Supabase*. Bring-your-own is forced by whose brand is on the
door — nothing to do with hosting. Firetower's position is the opposite: the
people signing in are the customer's employees signing into **Firetower**, so
a consent screen saying Firetower is correct rather than a compromise.

**Grafana Cloud also looks like one, and is feature (2).** Its org-level OAuth
settings bind *the customer's* identity provider. Grafana's own
`grafana.com` account sign-in offers Google directly, with nothing to
configure — which is feature (1), and matches this.

### Three operational consequences, none of them engineering

Worth knowing now rather than from the first customer who hits one.

1. **A Google Workspace administrator can block third-party apps.** If Acme
   allowlists OAuth applications, *Sign in with Google* against our client is
   refused for every Acme user. **The fix is not bring-your-own** — it is
   publishing our client id so their administrator can allowlist it. A
   documentation and support answer, not a feature.
2. **One shared client secret is a fleet-wide blast radius.** If it leaks,
   every tenant's Google sign-in is affected at once. This is the same risk
   the broker already carries and is bounded the same way.
3. **The consent screen needs verifying before launch.** Scopes are only
   `openid email profile`, so no sensitive-scope review — but an unverified
   application shows a warning screen to external users, and clearing it is a
   form and a wait rather than code. **A launch dependency with a lead time**,
   and the kind of thing that is discovered two days before a date.
