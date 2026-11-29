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
| **Examples** | SMTP credentials, the public base URL | Which sequences are permitted, the Google client id and secret, allowed SSO domains, session lifetime |

**The OAuth client moved from plumbing to policy**, as a consequence of dropping
the broker. While we owned one shared application a hosted tenant could never
have reached that pane; now that each customer registers their own, they must.
So `Single sign-on` sits beside `Sign-in` in the Organisation panes, the same
drawing on both deployment shapes.

**Mail does not move.** We still operate the mail path in cloud, so it stays
operator-only and self-host-only. The asymmetry is the point rather than an
inconsistency: one is ours to run, the other is theirs to own.
| **Self-hosted** | The customer's own operator sets it | The customer's admin sets it |
| **Cloud** | **We** set it at spin-up | The tenant's admin sets it |
| **Surface** | `This Firetower` pane — operator only, **absent** for a hosted tenant | `Sign-in` and `Single sign-on` Organisation panes — **present on both shapes** |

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
password | password+code | google | open
```

**There is no standalone `code`.** The vocabulary names *sequences a person can
complete*, not credentials the server understands, and a code on its own is
not a way in on either deployment shape — that was the superseded reading.
`password+code` is one entry. Modelling it as two would re-admit the
misreading this whole correction exists to remove.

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

## 4. No broker

An earlier draft had a central broker: one Google application we own, a fixed
callback host, and a short-lived signed assertion handed to each tenant
instance. It existed to solve one problem — a single OAuth application cannot
list a redirect URI for every tenant hostname.

**Dropped at gate review, and the problem went with it.** Each customer
registers their own Google client, in the interface, exactly as a self-hoster
does. There is no shared application, so there is nothing to broker.

What that removes is the most intricate and highest-blast-radius component in
the design: assertion binding, audience confusion between tenants, key
rotation and overlap, replay windows, an emergency kill switch — and a service
that, if compromised, could mint any identity for every tenant trusting it.

What it costs is that a customer who wants Google spends ten minutes in the
Google Cloud Console. **They are never blocked by it**, because password and
code work from the first minute; Google is an upgrade rather than a
prerequisite.

**It is deferred, not dodged.** The day we offer a Google client of our own,
the redirect-URI problem returns and a broker is the answer to it. Worth
knowing before anybody promises one-click Google on a sales call.

---

## 5. What the sign-in sequence actually is

The requirement moved twice and the final reading is narrow enough to be worth
stating on its own line:

> **Cloud: username and password, then an emailed code. Or Google.**
> **Self-hosted: password alone, unchanged.**

The code is a **second step in one sequence**, not an alternative method. An
earlier draft read the requirement as *code or Google* and removed passwords
from cloud; that was wrong.

What was never asked for, and is not built: authenticator apps, TOTP,
recovery codes, WebAuthn. The security review recommended them and the
recommendation is recorded as declined, with reasoning, in the specification.

**What this buys and what it does not.** It defeats credential stuffing,
reused passwords and every breach-list attack — which is nearly all real
attack traffic. It does not defeat somebody who controls the mailbox, because
password recovery goes there too. The cheap mitigation ships: a reset changes
the password only, so an intercepted reset email still faces the code step.

**WebAuthn is the upgrade that closes the remaining gap**, and nothing here
makes it harder later: no factor model is being built, so adding one is
additive rather than a migration.
