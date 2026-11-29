# Cloud authentication — scope contract

Agreed at touchpoint ①. This is the shared source of truth for the
specification and the prototype. Where either disagrees with this, this wins
until it is amended here.

## The problem

Firetower is self-hosted and deployed behind a corporate VPN. Username and
password is adequate because the network is the real boundary, and
`crates/ft-server/src/auth.rs` says so in its opening doc comment. A cloud
product is being built where each customer organisation gets **its own isolated
container and database**, operated by us, on its own public hostname. The VPN
disappears. The container is the only boundary.

Two things follow, and the second is this contract's subject:

1. Everything the API only got away with behind a VPN has to be found and
   fixed. Audited separately — see `docs/security/`.
2. Username and password is no longer a sufficient front door. Firetower needs
   verified email, passwordless sign-in, and SSO — on **both** deployment
   shapes, from **one** codebase.

## Decisions taken

| | Decision |
|---|---|
| **Tenancy** | Isolated instance per organisation. Not a shared multi-tenant database. |
| **OIDC** | Firetower becomes a native OAuth2/OIDC relying party, on both deployment shapes. The trusted-proxy-header mode is **removed**. *(Corrected at gate review — I had kept it as a legacy path; it was the reason a password was safe, not a feature.)* |
| **v1 methods** | Verified email on every account · sign-in by emailed code · SSO with Google. *(Narrowed at gate review from: magic links as well, and Microsoft.)* |
| **Out of v1** | Bring-your-own OIDC, SAML, SCIM provisioning. The relying-party architecture must make these configuration rather than a rewrite. |
| **Self-host policy** | Username + password remains acceptable as a single factor. Most self-hosters will never configure SMTP, and locking them out is not on the table. |
| **Cloud policy** | Sign-in must use a **trusted channel** — an emailed code or Google. No passwords at all. *(Clarified at gate review: this was never a request for two factors.)* |

## The central question, and the answer

> Is identity-provider configuration an environment variable at container
> launch, or an admin setting in the UI?

**Both, because they are two different things that were being called one.**
The split follows `docs/which-surface.md`, which already settled it:

- **Plumbing** — SMTP credentials, OAuth client IDs and secrets, the public
  base URL, trusted-proxy settings. Operator-owned. Environment variables,
  which in cloud *we* set at spin-up, and which a self-hoster sets in `.env`.
  Surfaced in the existing operator-only **This Firetower** pane, which
  `mayOperateDeployment` already hides from a hosted tenant.
- **Policy** — which methods are allowed, whether email must be verified, the
  minimum factor count, which email domains may join by SSO, session lifetime.
  Administrator-owned. Database-backed, edited in the UI, present on **both**
  deployment shapes.

Plus a **floor**: the operator sets a minimum the administrator may raise and
may not lower. That is the one mechanism that lets one binary serve a
password-only self-host and a mandatory-two-factor cloud tenant.

### Seams that already exist

This work was anticipated. Three of them are waiting:

- `Bootstrap.auth_modes` (`crates/ft-server/src/api.rs:235`) already tells an
  unauthenticated client how to knock — `password`, `proxy`, `open`. Its doc
  comment already names the failure this prevents: *"a password form shown to
  an SSO deployment is a dead end."* New methods extend this list.
- `deploymentMode()` (`desktop/src/ui/config/organisation.ts:691`) returns a
  hardcoded `"self-hosted"`, documented as *"a placeholder with a reason rather
  than an oversight"* because *"how a deployment declares itself hosted is a
  product decision nobody has taken."* This contract takes it: a field on the
  bootstrap payload, read there and nowhere else.
- `crates/ft-server/src/oauth/` already does OAuth2 token exchange for GitHub,
  GitLab and Gitea. Prior art, for git forges rather than sign-in.

## Surfaces

Settled by `docs/which-surface.md`; not re-derived here.

| | Where |
|---|---|
| Signing in, first boot, replacing a password | **The door** — `Connect`, `Setup`, `ReplacePassword`, before either side of the app |
| Sign-in policy, SSO, password policy | **Organisation panes** |
| SMTP, OAuth client credentials, base URL | **This Firetower** pane — operator only, absent for a hosted tenant |
| A forgotten password | **The CLI** — `firetower passwd` |
| Mobile | Signs in. Writes no access of any kind. |

One app bundle in two shells: the desktop window, and the browser tab the
control plane serves at `/`. Mobile is iOS — including the **iPhone Duo's three
poses at 466, 669 and 951** — and Android.

## Journeys in scope

**Self-hosted.** First boot and the temporary-password file · an administrator
adding a person · configuring SMTP and unlocking the email methods · signing in
with each available method · recovery with no mail path.

**Cloud.** Signing up and proving the email · the instance being provisioned
and first entry · inviting a colleague · signing in under a mandatory
two-factor policy · SSO through the broker · recovery.

**Both.** What an administrator sees in the sign-in policy pane on each
deployment shape, and what is simply absent rather than greyed.

## Constraints that bind

- **One binary, one bundle.** No cloud-only fork of the door or the panes.
- **Absent, never disabled, never greyed.** The repo's argued convention: *"a
  disabled pane invites a support question; an absent one does not."*
- **Mobile writes no access.** A phone may sign in and may not configure.
- **The magic link must survive a phone.** A link that opens in the system
  browser rather than the app is why OTP exists alongside it, not instead.
- **The door is unauthenticated.** Everything it reveals is readable by anyone
  who can reach the port. It must not become a user-enumeration oracle.
- **The CLI stays the floor.** Every lockout must have a way back that does not
  depend on email.

## Assumptions — not yet confirmed

1. **"Password + emailed OTP" is being treated as two factors.** If recovery
   reaches the same mailbox, both factors collapse into control of one inbox.
   Carried as a v1 compromise with TOTP named as the fast-follow; the Security
   Advisor has been asked to rule on it.
2. **A central SSO broker.** One Google app cannot list every tenant's redirect
   URI, so a fixed callback host completes the exchange and hands the instance a
   short-lived signed assertion. Under threat-model review.
3. **Google/Microsoft SSO counts toward the two-factor requirement**, on the
   strength of the `amr`/`acr` claim. Reliability of that claim is under review.
4. **Cloud sign-up happens on a marketing surface**, outside this repository,
   and hands a verified email to provisioning.

## Definition of done — for this run

A reviewable package at touchpoint ②: one artifact carrying the specification
and the interactive prototype, with the assumptions above listed as assumptions
and the decisions made on the user's behalf called out. Plus a ticket plan sized
for the team that builds it.

**This run does not implement.** The build is six to ten tickets — past what a
single feature lane may run — and that was flagged before anything was spent.
