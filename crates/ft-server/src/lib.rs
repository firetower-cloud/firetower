//! The Firetower control plane.
//!
//! Owns what *should* happen — the fleet, repositories, credentials, scheduling.
//! What actually happened belongs to the workers; everything here is a cache of
//! their event logs and can be rebuilt by reconnecting and replaying.

use anyhow::{Context, Result};
use std::path::PathBuf;
use std::sync::Arc;

pub mod access;
pub mod accounts;
/// Agent teams: delegation, as a thing you can see rather than a column on a
/// profile.
pub mod agent_teams;
pub mod api;
pub mod artifact;
pub mod auth;
pub mod backfill;
pub mod billing;
pub mod connectors;
pub mod db;
pub mod delegate;
pub mod diagnose;
/// What a session starts *with*: variables, a setup script and the
/// repositories it brings, named once and pointed at by a project.
pub mod environments;
pub mod fleet;
pub mod forward;
pub mod install;
pub mod invitations;
pub mod library;
pub mod limits;
/// Renting a machine from Firetower Cloud instead of being given one.
///
/// **Almost every installation has no supplier**, which is the ordinary case
/// and not a degraded one — see [`AppState::machines`].
pub mod machines;
/// Sending email: one SMTP transport, three layers of configuration, and the
/// one address every link is built from.
pub mod mail;
pub mod marketplace;
pub mod notify;
pub mod oauth;
pub mod org;
pub mod preview;
pub mod projects;
pub mod providers;
/// Who may create an organisation on this deployment, and the credential that
/// does.
pub mod provisioning;
/// Who reached what, and when: the access record, at the level this product
/// ships at.
pub mod reached;
pub mod reclaim;
pub mod roles;
pub mod schedules;
pub mod skills;
pub mod sshkey;
pub mod tasks;
pub mod telemetry;
pub mod trackers;
pub mod transport;
pub mod updates;
pub mod vault;

/// Two organisations in one database, and the proof that neither reaches the
/// other. Tests only — see the module for why it is a module rather than a
/// file in `tests/`.
#[cfg(test)]
mod isolation;
/// The migration set applied to a database that has history, rather than to
/// the empty one every other test starts from. Tests only.
#[cfg(test)]
mod upgrade;
mod web;

pub use api::ApiDoc;
use db::Db;
use fleet::Fleet;
use vault::Vault;

#[derive(Clone)]
pub struct AppState {
    pub db: Db,
    pub fleet: Fleet,
    /// Every credential Firetower holds, encrypted, with a log of every read.
    ///
    /// Shared rather than cloned: it holds the root key, and one copy of that
    /// in memory is enough.
    pub vault: Arc<Vault>,
    /// Which of the two places the root key came from, in words. Where it is,
    /// not what it is — someone has to be able to answer "what do I back up?".
    pub key_source: Arc<str>,
    /// Where this machine's own worker keeps its state. Only the local kind
    /// needs it; the others keep theirs on the far side.
    pub home: PathBuf,
    /// Authorizations waiting for someone to approve a code in a browser.
    ///
    /// In memory on purpose: an authorization nobody finished should not
    /// survive a restart, and there is nothing here worth persisting.
    pub pending: Arc<tokio::sync::RwLock<std::collections::HashMap<String, api::Pending>>>,
    /// Organisations, users, sessions and settings.
    pub accounts: accounts::Accounts,
    /// Standing offers of membership, waiting on a proven address.
    ///
    /// Its own component rather than four more methods on [`AppState::accounts`]
    /// because it owns a table, which is this crate's unit of ownership. The
    /// one statement that turns an offer into a membership is reached from
    /// `accounts::prove_email` as a free function, inside that transaction —
    /// see `invitations::complete_for`.
    pub invitations: invitations::Invitations,
    /// Every git host this Firetower can authorize against.
    ///
    /// Cached, because the answer is wanted per repository and per push and it
    /// changes only when somebody adds a host. See
    /// [`providers::Connections`] for why the whole list is replaced rather
    /// than mutated.
    pub connections: providers::Connections,
    /// One token renewal at a time, per person per host.
    ///
    /// In memory like `pending`, and for a sharper reason: a refresh token is
    /// single-use, so two requests that both renew leave one holding a token
    /// the host revoked. This is the queue that stops that — see
    /// [`oauth::grant::Renewals`].
    pub renewals: oauth::Renewals,
    /// Teams, directories and grants — who may see what.
    pub access: access::Access,
    /// The skill library, and what each session is reading from it.
    pub skills: skills::Skills,
    pub roles: roles::Roles,
    /// The teams between those profiles: who may hand work to whom, and what
    /// is said to a profile only here.
    pub agent_teams: agent_teams::AgentTeams,
    /// What a workspace belongs *with*, as against who can reach it. Orthogonal
    /// to `access` by design, and Placed so that it reuses the same predicate.
    pub projects: projects::Projects,
    /// What a session started in a project begins *with*. Placed like a
    /// project, and gated at `admin` throughout because everything in one is
    /// executed in somebody else's session — see [`environments`].
    pub environments: environments::Environments,
    /// Which plans work in a workspace may run on, and who orders them.
    ///
    /// The one place limit policy is set. A session resolves it from its
    /// workspace and a child from its lead's, with nothing copied onto either
    /// — see [`limits`] for why that is a rule rather than a convenience.
    pub limits: limits::Limits,
    /// What this deployment will accept, so `/bootstrap` can say so.
    ///
    /// A copy rather than a reference to the gate's: the gate enforces it and
    /// this only reports it, and a client that has to guess how to sign in
    /// guesses wrong on exactly the deployments that are hardest to debug.
    ///
    /// **The environment's half only** — the proxy header, the trusted
    /// blocks, whether authentication is off, and the operator's allowlist of
    /// ways. The administrator's half is [`AppState::sign_in`], which is read
    /// from the database and changes without a restart.
    pub policy: auth::Policy,
    /// Which ways in this organisation permits, and whether an address has to
    /// be proven.
    ///
    /// The `auth_policy` row, cached and replaced whole when it is written —
    /// [`providers::Connections`]'s shape, so a reader holding the old value
    /// is never looking at a half-written policy.
    ///
    /// **Only the door consults it.** `auth::Gate` does not: by the time a
    /// token reaches it, somebody has already satisfied whatever this
    /// deployment required, so changing the policy cannot change what an open
    /// session is worth.
    ///
    /// Carries a clone of [`AppState::policy`], because the answer is the
    /// intersection of the two and computing it anywhere else would be a
    /// second place for the ordering to go wrong.
    pub sign_in: auth::SignIn,
    /// Whether this deployment creates organisations, and the credential that
    /// does.
    ///
    /// Beside `policy` and `mail` because it is the same kind of thing:
    /// configuration read once at start-up, so a variable cannot change
    /// meaning between two requests, and carried rather than read at the
    /// point of use so a test can hand over an environment without setting
    /// one.
    ///
    /// **Empty by default**, which is what makes this slice land quietly: a
    /// deployment that sets no variable refuses every call to
    /// `POST /api/v1/organizations` and is the Firetower it was before the
    /// endpoint existed. See [`provisioning`] for who may and why.
    pub provisioning: provisioning::Provisioning,
    /// Whether this deployment sells organisations, and where somebody pays
    /// for one.
    ///
    /// Beside `provisioning` because it is the same kind of thing and the
    /// pair is one story: this is where a *customer* is sent to pay, and the
    /// credential above is what the thing they paid comes back with. Nothing
    /// here calls that address — see [`billing`].
    ///
    /// **Empty by default**, which is what keeps a self-hosted Firetower
    /// exactly as it was: no signup line under the password form, no door
    /// that offers to sell anything, and `/bootstrap` answering
    /// `billingUrl: null`.
    pub billing: billing::Billing,
    /// What this deployment's environment says about sending email.
    ///
    /// Beside `policy` because it is the same kind of thing: configuration
    /// read once at start-up, so a variable cannot change meaning between two
    /// requests. Carried rather than read at the point of use so that a test
    /// can hand over an environment without setting one — see [`mail::Env`].
    ///
    /// It is only the environment's half. The rest is the `mail_settings` row
    /// and the vault, which are read per send, so saving in the pane takes
    /// effect at once and without a restart.
    ///
    /// **Nothing depends on this yet**, which is what makes the mail layer
    /// shippable on its own: a deployment that never sets any of the three
    /// variables carries an empty `Env` and behaves exactly as it did before
    /// it existed.
    pub mail: mail::Env,
    /// Signs and checks the hostnames a preview is reached at.
    ///
    /// Derived from the vault's root key, so a name survives a restart and an
    /// open preview does not need reopening.
    ///
    /// **One organisation's key, and it is the installation's.** The
    /// derivation takes an `Org` (see [`preview::Names::from_vault`]), and
    /// start-up hands it the one [`installation_org`](AppState::installation_org)
    /// answers — the same `org::Home` every component here resolves through,
    /// not a second path. It is the right answer for exactly as long as an
    /// installation holds one organisation; when a request can act in another,
    /// this field is one of the sites that has to learn whose preview it is
    /// signing, and the key it would need already exists per organisation.
    ///
    /// **It is not [`fleet::Fleet::as_org`]'s vault, and the follow-up to
    /// 0.97.4 looked.** That comment used to say moving the vault was "the
    /// same open question `AppState::names` already carries"; the vault's
    /// half turned out to be one line, and this half is not, because the two
    /// ends of a signed hostname are reached from different states:
    ///
    ///   * **Minting** happens in a handler, on an [`AppState::acting_in`]
    ///     copy — `api::forwards` for a preview URL, `api::artifacts` for an
    ///     artifact URL and a poster path.
    ///   * **Verifying** happens at the door, on the **process's** state:
    ///     `preview_first` is middleware outside the authentication gate and
    ///     `posters` is a route outside it, and all either has is a hostname
    ///     or a path. There is no organisation to resolve one by, which is
    ///     the circularity — the name is what *says* whose preview it is, and
    ///     reading it needs the key.
    ///
    /// So keying this here and not there would sign every tenant's address
    /// with that tenant's key and check it against the installation's, and
    /// `preview::tests::a_preview_hostname_does_not_verify_for_another_organisation`
    /// is what that resolves to: nothing. Every preview and every artifact
    /// address outside the installation's own organisation would 404 — a
    /// regression, not a narrowing. Moving it needs the door to answer
    /// *whose name is this* first, which is a design slice E owns and not a
    /// line in `acting_in`.
    ///
    /// **It is not what decides whose rows a signed name reaches**, and that
    /// distinction is what the artifact-door ticket turned out to be. The
    /// paragraph above is right that the door cannot pick a *key* per tenant
    /// — and it does not have to, because the organisation it needs is not
    /// the one that signed the name but the one that owns the row the name
    /// points at. [`org::of_artifact`] and [`org::of_session`] read it off
    /// that row, after the signature has been checked, and the handlers key
    /// the state to it before anything else is read. So the two halves come
    /// apart cleanly: this field stays the installation's and the rows stop
    /// being. [`preview::Names::from_vault`] carries what moving the key as
    /// well would still cost.
    pub names: preview::Names,
    /// Public UI address used to connect annotations from directly opened previews.
    pub public_url: Arc<str>,
    /// Where **this process** answers, which is not always where a person
    /// opens Firetower.
    ///
    /// `public_url` is the interface's address, and in development the
    /// interface is a separate dev server on another port — so a redirect
    /// built from it lands on something that does not serve the API. An OAuth
    /// callback has to come back to the route that handles it, and that route
    /// is here. In production the two are one origin and these agree.
    pub api_url: Arc<str>,
    /// Ports this machine is holding open on behalf of a session.
    ///
    /// In memory on purpose, like `pending`: a forwarded port is a view
    /// somebody left open, not state. Rebinding them at start-up would mean
    /// opening ports for sessions that may be long gone.
    pub forwards: Arc<forward::Forwards>,
    /// Connections to sessions' ports, kept between requests.
    ///
    /// In memory, like the two above, and for the same reason: these are open
    /// sockets on another machine, and nothing about them outlives the process
    /// that opened them.
    pub previews: Arc<preview::pool::Pool>,
    /// Upgrading Firetower from Firetower: the last check of the releases,
    /// the runs, and the updater beside the control plane if there is one.
    pub updates: updates::Updates,
    /// Where a rented machine comes from, when machines are rented.
    ///
    /// **`None` is the ordinary case**, not a degraded one. A self-hosted
    /// Firetower has no supplier and never will: there is no configuration
    /// field for one, no environment variable, nothing logged at start-up,
    /// and nothing that fails. [`api::router_for`] simply does not mount the
    /// rented-machine routes, and
    /// `api::tests::the_machines_routes_are_absent_without_a_supplier` is
    /// that asserted.
    ///
    /// An `Option` rather than an always-present driver with a refusing
    /// implementation, which is how `billing` is drawn on the hosted side —
    /// and the difference is the point. A Firetower Cloud that cannot take a
    /// payment is broken and has to say so. A Firetower with nothing to rent
    /// is the product.
    pub machines: Option<Arc<dyn machines::MachineSupplier>>,
    /// Firetower Cloud, for selling an organisation. `None` on every
    /// self-hosted installation, which is almost all of them.
    ///
    /// `machines` is the precedent and the arrangement is deliberately the
    /// same: no configuration field, no default to override, nothing logged
    /// at start-up and no route mounted. See `billing::cloud`.
    pub selling: Option<Arc<billing::cloud::Selling>>,
    /// The Google application this installation signs people in with.
    ///
    /// **`None` on every installation that has not set the two environment
    /// variables**, which is every self-hosted one. `selling` and `machines`
    /// above are the precedent and the arrangement is the same: no
    /// configuration field, no default to override, and nothing that fails.
    /// What reads it is `auth::policy::Reachable`, which answers `google:
    /// false` without one — so `Way::Google` is never completable, never in
    /// `/bootstrap`'s `authModes`, and the button is never drawn.
    ///
    /// An `Option` rather than a `Client` with an empty id, because an empty
    /// client id is a value every call site has to remember to check.
    ///
    /// See `oauth::google` for why this is the environment rather than a
    /// registered-client table.
    pub google: Option<Arc<oauth::google::Client>>,
    /// Whether an organisation has been paid for, and what to do if not.
    ///
    /// Built from [`Self::selling`] and therefore **off on every self-hosted
    /// installation**, which is the hardest standing constraint on this
    /// seam. [`billing::paywall`]'s header is where that rule is written
    /// down; the short version is that `Default` is a deployment that sells
    /// nothing and refuses nobody, so no fixture and no construction site
    /// can gate a path by forgetting this field.
    ///
    /// **One per process**, which is why it is here rather than built inside
    /// `auth::Gate`: it carries the budget that stops an unpaid organisation
    /// turning every refused request into a call to Firetower Cloud, and two
    /// of them would be two budgets.
    pub paywall: billing::paywall::Paywall,
    /// How many people this organisation is paying to have.
    ///
    /// Built from [`Self::selling`] like the paywall beside it, and **off on
    /// every self-hosted installation** for the same reason and by the same
    /// construction: `Default` is a deployment that sells nothing and
    /// refuses nobody. [`billing::seats`]'s header is where the rule a seat
    /// is held from the moment an invitation is sent is written down.
    pub seats: billing::seats::Seats,
}

impl AppState {
    /// The same application state, keyed to the organisation this request
    /// resolved.
    ///
    /// **This is the door.** [`api::Acting`] is the extractor that calls it,
    /// and a handler written `Acting(state): Acting<AppState>` is handed the
    /// result rather than having to ask for it — so `state.db.…`, the
    /// obvious thing to reach for, is already the right organisation's. The
    /// alternative was an `&Org` threaded through about a hundred and fifty
    /// call sites, which closes a hundred and fifty holes and leaves the one
    /// written next year.
    ///
    /// **Why it is not only a `WHERE` clause.** `db::pool::Key` is what the
    /// row-level-security policies are set from. A component keyed to the
    /// installation's organisation A, serving a request acting in B, answers
    /// a *filtered* statement with nothing — safe, and it reads as the
    /// switcher being broken — and answers an *unfiltered* one with **A's
    /// rows**. The second does not crash and does not log. So both halves
    /// move together in every `as_org` below, and
    /// `isolation::resolution::an_unfiltered_read_through_a_handlers_state_sees_one_organisation`
    /// is that asserted the only way that can fail.
    ///
    /// **Every field is named on purpose.** There is no `..self.clone()`
    /// here: a component added to [`AppState`] later is a compile error in
    /// this function until somebody decides whether a request's organisation
    /// reaches it. That is the control that makes forgetting safe, and it is
    /// free. The three that deliberately do not move say why on the line.
    pub fn acting_in(&self, org: &org::Org) -> Self {
        Self {
            db: self.db.as_org(org.clone()),
            fleet: self.fleet.as_org(org),
            accounts: self.accounts.as_org(org),
            invitations: self.invitations.as_org(org),
            access: self.access.as_org(org),
            skills: self.skills.as_org(org),
            roles: self.roles.as_org(org),
            agent_teams: self.agent_teams.as_org(org),
            projects: self.projects.as_org(org),
            environments: self.environments.as_org(org),
            limits: self.limits.as_org(org),

            // **The vault's organisation is on the key, not on the handle**,
            // and as of the vault-keying ticket the database enforces that
            // rather than the convention asking for it. Every call names one
            // — `vault::Key::of(org, …)` and [`Self::vault_in`] — and
            // `Vault::keyed` opens each statement from the organisation on
            // the key it was handed, so what this field holds is a pool whose
            // own key no statement consults.
            //
            // **The reason for not keying it has changed, which is worth
            // being exact about.** It used to be that keying this pool to the
            // caller would hold `mail`'s write to the wrong organisation and
            // the database would refuse it — true while `Vault` ran every
            // statement on its own handle, and no longer true of anything:
            // `mail::where_the_secret_is_filed` names the installation's
            // organisation *on the key*, so a statement built from it is
            // keyed to the installation whatever this handle says. Keying it
            // would now be harmless and pointless, which is a better reason
            // to leave it alone than a hazard that no longer exists.
            //
            // What the handle's key still decides is the connection-limit
            // bucket for the two statements that have no organisation —
            // `Vault::names` and `Vault::verify`, which are
            // `Pool::unguarded` and on `isolation::rls::DELIBERATELY_UNGUARDED`.
            // Both are the installation's work, so the installation's bucket
            // is the right one.
            vault: self.vault.clone(),

            // Derived from the root key for **one** organisation, at
            // start-up, and the installation's is the only answer there is
            // until a preview knows whose it is.
            //
            // **Still cloned after the vault stopped being**, which the
            // field's own documentation now gives the reason for rather than
            // leaving as an open question: the door that verifies a signed
            // hostname runs on the process's state and has no organisation
            // to key by, so keying only this side would sign tenant
            // addresses nothing can read back.
            //
            // **And cloning it is what makes minting and verification
            // agree**, which is worth saying as a property rather than only
            // as a consequence: `isolation::door`'s
            // `the_address_a_handler_mints_is_the_address_this_door_verifies`
            // holds the pair together, so half of a per-organisation key
            // cannot land quietly.
            names: self.names.clone(),

            // `git_connections` carries no `org_id` — a registered OAuth
            // application is the deployment's, which is why it is one of the
            // nine tables in `isolation::inventory` that reach no
            // organisation at all.
            connections: self.connections.clone(),

            // **One door lets everybody into one installation.**
            // `auth_policy` is a singleton with no `org_id`, so the policy
            // loop skipped it and there is nothing here for a key to set —
            // `auth::policy::SignIn`'s two statements are on
            // `isolation::rls::DELIBERATELY_UNGUARDED` for that reason. The
            // handlers that read and write it take the keyed state anyway,
            // because they reach `accounts` beside it.
            sign_in: self.sign_in.clone(),

            // **Creating an organisation is not a thing done *in* an
            // organisation**, which is the whole of why this does not move.
            // It holds a credential read from the environment and no database
            // handle at all, so there is no filter and no pool key for a
            // request's organisation to set — and the one handler that reads
            // it takes `State<AppState>` precisely because it has no
            // organisation yet. A copy keyed to the caller would be the same
            // credential wearing a tenant's name.
            provisioning: self.provisioning.clone(),

            // **Where a stranger pays is the deployment's**, for the reason
            // above and one more: this is read before anybody has an
            // organisation at all — by `/bootstrap`, which is
            // unauthenticated, and by the no-organisation door, whose whole
            // subject is a session with nothing to key to. It holds an
            // address read from the environment and no database handle, so
            // there is no filter and no pool key for a request's organisation
            // to set.
            billing: self.billing.clone(),

            // Upgrading Firetower is the deployment's act and there is one
            // control plane. `update_checks`, `update_runs` and
            // `update_steps` carry no `org_id`, so there is no policy for a
            // key to set and nothing here to hold to an organisation —
            // `isolation::inventory` records all three with that reason.
            updates: self.updates.clone(),

            // Nothing to key. A supplier is this deployment's account with
            // Firetower Cloud, not an organisation's — one installation is
            // one tenant over there, which is what `CreateMachine::tenant_id`
            // carries. When an installation can hold more than one
            // organisation's billing, this is one of the sites that has to
            // learn whose machine it is renting.
            machines: self.machines.clone(),

            // Nothing to key either, and for the same reason one line up: a
            // Firetower Cloud to sell through is this deployment's
            // relationship, not an organisation's. Which organisation is
            // being paid for is the `orgId` on the request, checked against
            // the caller's memberships in `api::selling::administered`.
            selling: self.selling.clone(),

            // **Cloned and deliberately not re-keyed, which is the one
            // field here where moving it would break the thing it does.**
            //
            // `auth::require` holds the only copy that decides anything, and
            // by the time `acting_in` runs, the organisation it was asked
            // about has already been admitted. What it holds is the
            // installation's `Db`, used for one question — *which
            // organisation is this Firetower* — because that organisation is
            // exempt from the paywall: nobody bought it, and gating it locks
            // the operator out of their own deployment. A copy keyed to the
            // caller would answer that question with the caller's own
            // organisation, every comparison would hold, and every
            // organisation would be exempt. The paywall would still be
            // there and would refuse nobody.
            //
            // Its other statement — reading `organizations` by primary key —
            // is keyed by the `Org` it is handed, through
            // `Accounts::acting_in`, which is the discipline `vault` several
            // fields up is keyed by. So nothing here needs this handle to
            // move, and one thing needs it not to.
            paywall: self.paywall.clone(),

            // **Cloned and deliberately not re-keyed**, for the field above
            // it and for the same hazard: the `Db` it holds answers *which
            // organisation is this Firetower*, which is one side of a
            // comparison whose other side is the caller's. A handle keyed to
            // the caller would make that comparison hold for everybody and
            // every organisation would have no seat ceiling at all.
            seats: self.seats.clone(),

            // The rest hold no database handle.
            key_source: self.key_source.clone(),
            home: self.home.clone(),
            pending: self.pending.clone(),
            renewals: self.renewals.clone(),
            policy: self.policy.clone(),
            mail: self.mail.clone(),
            public_url: self.public_url.clone(),
            api_url: self.api_url.clone(),
            forwards: self.forwards.clone(),
            previews: self.previews.clone(),
            google: self.google.clone(),
        }
    }

    /// Every database handle in here, by the field it belongs to.
    ///
    /// **For the one assertion this ticket exists for.**
    /// `isolation::resolution::an_unfiltered_read_through_a_handlers_state_sees_one_organisation`
    /// runs a statement with no `WHERE` in it through each of these and
    /// requires one organisation back. A filtered statement would answer that
    /// question with its own filter; only an unfiltered one is answered by
    /// the key, which is what [`Self::acting_in`] moves.
    ///
    /// **Keep it in step with [`Self::acting_in`] by hand** — there is no
    /// way to enumerate a struct's fields in Rust, so this is a list and a
    /// list can go stale. What catches that is the other half: `acting_in`
    /// names every field explicitly, so a component added to [`AppState`]
    /// stops the build there, and whoever answers it is one screen away from
    /// this.
    #[cfg(test)]
    pub(crate) fn handles(&self) -> Vec<(&'static str, &db::Pool)> {
        vec![
            ("db", self.db.pool()),
            ("fleet", self.fleet.db().pool()),
            ("accounts", self.accounts.pool()),
            ("invitations", self.invitations.pool()),
            ("access", self.access.pool()),
            ("skills", self.skills.pool()),
            ("roles", self.roles.pool()),
            ("agent_teams", self.agent_teams.pool()),
            ("projects", self.projects.pool()),
            ("environments", self.environments.pool()),
            ("limits", self.limits.pool()),
        ]
    }

    /// The vault as one organisation, for the long-lived things that hold it
    /// past the end of a request: a supervised host, an ssh connection being
    /// made. See [`vault::OrgVault`].
    pub fn vault_in(&self, org: &org::Org) -> vault::OrgVault {
        vault::OrgVault::new(self.vault.clone(), org.clone())
    }

    /// The organisation for work with no request behind it.
    ///
    /// Background work — an upgrade run, a scheduled launch, a host coming
    /// back — has no principal to read an organisation off, so it asks the
    /// same [`org::Home`] every component owning an org-bearing table asks.
    /// **Not a second resolution path**: it is `Db`'s own `Home`, so a
    /// background write sealed against this organisation and a scoped read
    /// filtered on one cannot disagree, and [`db::Db::as_org`] moves both.
    ///
    /// **It answers the installation's only on the state the *process*
    /// holds.** On a state [`Self::acting_in`] produced — which is what
    /// every `Acting<AppState>` handler is given — `self.db` has been moved
    /// to the request's organisation and this answers that instead. That is
    /// the right answer there too, and it is the wrong *name* for it, which
    /// is why a handler should read `api::access::acting_in(&principal)` and
    /// say so on the line. Every caller here is background work holding the
    /// process's state: `schedules::settle`, `schedules::launch` and an
    /// upgrade run.
    ///
    /// **`delegate` used to be on that list and no longer is**, which is the
    /// correction worth reading. A session's agent calling a Firetower tool
    /// is not background work: it is a request, made by somebody, in an
    /// organisation. It had no principal to read one off, so it took the
    /// installation's — right on every installation holding one organisation
    /// and wrong for every tenant on one holding two.
    /// `delegate::acting_for` resolves it from the machine the call arrived
    /// on and moves the state, and `delegate::org_here` is this method under
    /// a name that says what it answers there.
    ///
    /// One named method rather than a lookup scattered through the
    /// background paths, so that the day a background job has to learn whose
    /// work it is doing, there is one place to change.
    pub async fn installation_org(&self) -> anyhow::Result<org::Org> {
        Ok(self.db.scoped().await?.org().clone())
    }
}

pub struct Config {
    pub home: PathBuf,
    /// Where the control plane's database lives.
    pub database_url: String,
    /// What to listen on. Loopback unless someone says otherwise — a default
    /// that is wrong in a container is better than one that is wrong on a
    /// laptop, because the container is configured deliberately and the laptop
    /// is not.
    pub bind: std::net::IpAddr,
    pub port: u16,
    /// In development the web application is served by its own dev server, so
    /// this process serves the API and permits its origin.
    pub dev: bool,
}

/// Start the control plane: open the cache, register `localhost` as a host,
/// connect its worker, and serve.
pub async fn run(config: Config) -> Result<()> {
    // Before the database, because this is the check that can refuse to start
    // and it should refuse before it has done anything.
    let policy = auth::load()?;
    // The same, and for the same reason: a provisioning credential too short
    // to be one should stop the process rather than stand in front of the
    // endpoint that creates organisations.
    let provisioning = provisioning::Provisioning::load()?;
    // **After `auth::load`, because the refusal inside it is about the two
    // together.** A deployment that offers to sell organisations and whose
    // allowlist cannot finish a first sign-in is a signup that dead-ends at
    // the password step, and it has shipped once. See [`billing`].
    // **Read before `Billing`**, because the refusal inside that one is
    // about the pair: a deployment that offers to sell organisations with no
    // Firetower Cloud to sell them through is a button that 404s.
    let selling = billing::cloud::from_env();
    let billing = billing::Billing::load(policy.allowed(), selling.is_some())?;

    // **Absent is the ordinary case and never stops a boot**, which is
    // every self-hosted installation. Half of it is warned about and
    // answers `None`, so the way is simply not advertised and no button is
    // drawn. `oauth::google::Client::from_env` argues the line it takes
    // against `Billing::load` above, which does refuse.
    let google = oauth::google::Client::from_env().map(Arc::new);

    if !config.bind.is_loopback() && policy.is_open() {
        anyhow::bail!(
            "refusing to listen on {} with authentication turned off. Anything that can reach \
             that address could read every credential in the vault.\n\n\
             Unset {}, or put a proxy in front that authenticates and name its header in {}.",
            config.bind,
            auth::MODE_ENV,
            auth::HEADER_ENV,
        );
    }

    // **The retention window is told to the handle, not read by it.** What a
    // plan keeps is only a question on a deployment that sells one, so it
    // arrives from `billing` rather than from the database URL — and a
    // deployment that sells nothing is never told, keeps everything, and runs
    // the same statements it ran before this existed. See
    // `billing::RETENTION_DAYS` for the three places that have to agree.
    let db = Db::open(&config.database_url)
        .await?
        .keeping(billing.retention_days());
    let fleet = Fleet::new(db.clone());

    // Before anything that might need a credential. A control plane that came
    // up without its key would look healthy and then fail at the first clone.
    let (root, source) = vault::root::load(&config.home).await?;
    if let vault::root::Source::NewFile(path) = &source {
        tracing::info!(
            "wrote a new root key to {}. Every credential is sealed with it: back it up \
             separately from the database, and losing it means adding them again",
            path.display()
        );
    } else {
        tracing::info!(source = %source, "root key");
    }

    let accounts = accounts::Accounts::new(db.pool().clone());

    // Before the listener binds. A control plane that answered before it had an
    // owner would be claimable by whoever reached it first, which is how
    // self-hosted software gets taken over on its first boot.
    let admin = ensure_admin(&accounts).await?;

    let vault = Arc::new(Vault::new(db.pool().clone(), root));

    // Which organisation start-up acts in. Through `Db`'s own
    // [`org::Home`] — the one resolution path in this crate — rather than
    // reading the `installation` row a second way, so start-up and every
    // scoped query below agree about which organisation this process is. The
    // row exists by now: `ensure_admin` above has just guaranteed it.
    //
    // It is the installation's own until a request can act in another, at
    // which point everything that reads an organisation off a principal is
    // already right and this stays the answer for the things that have no
    // principal.
    let org = db.scoped().await?.org().clone();
    let org_vault = vault::OrgVault::new(vault.clone(), org.clone());

    // Before a single host is supervised. What a fleet opens the vault for is
    // the credential a describing run authenticates with, and that run is
    // started the moment the first session hands back.
    let fleet = fleet.holding(vault.clone(), org.clone());

    // Made now rather than when the first server is added, so that start-up can
    // print it: the next thing anyone does after installing is add a machine,
    // and the key has to exist before it can be put on one.
    let ssh_identity = sshkey::ensure(&vault, &org).await?;
    let key_source: Arc<str> = match source {
        vault::root::Source::Environment => "the FIRETOWER_ROOT_KEY variable".into(),
        vault::root::Source::File(_) | vault::root::Source::NewFile(_) => {
            "a file on this machine, outside the database".into()
        }
    };

    // No machine is registered here. Firetower used to put its own process in
    // the fleet so that a fresh install had somewhere to run; an agent started
    // there ran inside this container, with its filesystem, its environment and
    // its database credentials. A fresh install now has an empty fleet, and the
    // first thing to do is add a machine over ssh.
    //
    // Every host, every time, in every organisation. See
    // [`supervise_every_machine`], which is a function rather than a loop
    // here so that a test can drive the thing start-up actually does.
    supervise_every_machine(&db, &fleet, &vault, &config.home).await?;

    // Before `vault` is moved into the state below.
    //
    // `org` is the one resolved above, through `Db`'s own `org::Home` — so
    // the key that signs a preview hostname and the scoped reads that resolve
    // the session behind it agree about whose Firetower this is.
    let names = preview::Names::from_vault(&vault, &org);
    let db_pool = db.pool().clone();

    // Read once at start-up rather than per request. The migration guarantees
    // at least the built-in GitHub is there, so a failure here is a database
    // that cannot be read at all — which is worth refusing to start over.
    let connections = providers::Connections::opened(db_pool.clone()).await?;

    // The stored half, read once here. A failure is a database that cannot be
    // read at all, which start-up would rather hear about now than the door
    // would at the first knock.
    let sign_in = auth::SignIn::opened(policy.clone(), db_pool.clone()).await?;

    // **`None` unless this deployment was told otherwise**, and almost none
    // are. Renting is this deployment's own relationship with Firetower
    // Cloud; a Firetower whose machines are its operator's own has none and
    // needs none, so there is no configuration field, no default to override
    // and nothing said at start-up.
    //
    // `FIRETOWER_MACHINES` is what says otherwise, and it exists for two
    // installations: `fake`, for looking at the rent flow locally with
    // nothing behind it, and `cloud`, for a deployment that has been told
    // where its Firetower Cloud is and holds a credential for it. Unset is
    // every other installation and is indistinguishable from the build that
    // had no renting in it — `machines::switch` is where that is written down
    // and asserted.
    //
    // The vault goes in because the credential lives there rather than in a
    // variable: see `machines::credential`. It is the **installation's**
    // vault — one control plane rents for every organisation on it, and the
    // credential it presents is the deployment's.
    let machines = machines::from_env(Some(&org_vault)).await;

    let state = AppState {
        db: db.clone(),
        fleet,
        vault,
        policy: policy.clone(),
        sign_in: sign_in.clone(),
        provisioning: provisioning.clone(),
        billing: billing.clone(),
        key_source,
        home: config.home.clone(),
        pending: Default::default(),
        renewals: Default::default(),
        accounts: accounts.clone(),
        invitations: invitations::Invitations::new(db_pool.clone()),
        connections,
        access: access::Access::new(db_pool.clone()),
        skills: skills::Skills::new(db_pool.clone()),
        roles: roles::Roles::new(db_pool.clone()),
        agent_teams: agent_teams::AgentTeams::new(db_pool.clone()),
        projects: projects::Projects::new(db_pool.clone()),
        environments: environments::Environments::new(db_pool.clone()),
        limits: limits::Limits::new(db_pool.clone()),
        forwards: Default::default(),
        previews: Default::default(),
        names,
        mail: mail::Env::from_process(),
        public_url: public_url(&config).into(),
        api_url: api_url(&config).into(),
        updates: updates::Updates::new(db_pool.clone()),
        // Read above, where the vault it needs is in scope. Unset is every
        // self-hosted installation and is silent.
        machines,

        // And the same again for selling one. `FIRETOWER_CLOUD_URL` plus
        // `FIRETOWER_TO_CLOUD_TOKEN` is what says otherwise; unset is every
        // self-hosted installation and is indistinguishable from the build
        // that had no selling in it — `billing::cloud` is where that is
        // written down and asserted.
        selling: selling.clone(),

        // **Built from `selling`, so it is off wherever that is.** A
        // Firetower with no Firetower Cloud to ask has a paywall that
        // refuses nobody and reads nothing — see `billing::paywall`.
        paywall: billing::paywall::Paywall::selling(selling.clone(), accounts.clone(), db.clone()),

        // And the seat ceiling, from the same `Option`, so a deployment with
        // nothing to ask counts nobody — `billing::seats`.
        seats: billing::seats::Seats::selling(selling, db.clone()),
        google,
    };
    // In the background: it fetches a few hundred megabytes, and nothing else
    // start-up does should wait on somebody's connection to npm.
    // **Deliberately not filtered by organisation**, and the only query in
    // this crate against an org-bearing table that is not. The process has
    // just restarted, so every switch that was in flight died with it — in
    // every organisation on this deployment, not only the one the
    // `installation` row names. Leaving another tenant's row saying
    // `switching` would leave their task stuck behind `ensure_not_switching`
    // with nothing left to finish it.
    //
    // Nothing crosses a tenant boundary here: it reads no row out, returns no
    // row to anybody, and writes one state that was already untrue.
    // `unguarded`, for the reason three lines up: every organisation's
    // switches died with the process, and on the default path the policy
    // would leave the others saying `switching` with nothing left to finish
    // them — the very wedge this sweep exists to clear.
    sqlx::query("UPDATE agent_account_switches SET state='failed',detail='The server restarted during the switch. Check the selected account and retry.' WHERE state='switching'")
        .execute(&state.db.pool().unguarded()).await?;
    // A session asking for a child reaches the fleet's connection loop, which
    // has no business starting sessions and nothing to start them with. It
    // hands the request here, where everything starting one takes is to hand.
    let (delegations, requests) = tokio::sync::mpsc::channel(64);
    state.fleet.serve_delegations(delegations).await;
    tokio::spawn(delegate::serve(state.clone(), requests));
    tokio::spawn(crate::api::accounts::watch_fallbacks(state.clone()));
    // Firetower's own skills, into every organisation. Idempotent and cheap:
    // a bundle whose bytes are unchanged costs one digest comparison. Spawned
    // rather than awaited because a control plane that will not start over a
    // missing skill has traded a product for a paragraph.
    tokio::spawn(seed_builtin_skills(state.clone()));
    // Whether a release is out, every few hours; and whatever upgrade was in
    // progress when this process was last replaced — which, for the run that
    // recreates the control plane, is the ordinary way it ends.
    tokio::spawn(updates::status::watch(state.clone()));
    // How full the pool is, every half minute. Quiet at `debug` until it is
    // actually full, and then a warning with the counts — see `db::pool` for
    // the field names, which are what these become when there is somewhere to
    // send metrics.
    tokio::spawn(db::pool::watch(state.db.pool().clone()));
    // Filling in `org_id` on the two tables that were too big to do it in a
    // migration. Deliberately slow and nothing waits on it — see `backfill`.
    tokio::spawn(backfill::run(state.db.pool().clone()));
    // What finished workspaces were holding. Also the first thing that clears
    // whatever built up before there was anything to clear it.
    tokio::spawn(reclaim::watch(state.clone()));
    // The clock. An eighth of these, and the only one that starts work rather
    // than tidying up after it — which is why its first pass waits longer
    // than `reclaim`'s: a host coming back is noticed within `RETRY_CAP`, and
    // a scheduled run started before then fails as `HostUnreachable` and
    // counts against the schedule. A sweep must not move a schedule toward
    // pausing because this process had just restarted.
    tokio::spawn(schedules::watch(state.clone()));
    tokio::spawn(updates::runs::resume(state.clone()));
    // One digest per completed day, into the outbox a client collects from.
    // Hourly rather than at midnight: a control plane is restarted and
    // occasionally off overnight, and "run at midnight" is a schedule that
    // quietly skips days.
    //
    // **Not in development.** The endpoint always defaults to production —
    // that is deliberate, so a real installation reports without being
    // configured — which means a checkout on somebody's laptop would otherwise
    // courier its test data to the real collector and count itself as another
    // organisation. The headline number this exists to produce is "how many
    // organisations use Firetower", and seeding it with every developer's
    // scratch database is the one way to make it worthless.
    //
    // Only the automatic sweep is skipped. `/telemetry/preview` still answers,
    // because it computes on demand, and turning telemetry on through the API
    // still sweeps — so the whole path is exercisable on a laptop by somebody
    // who means to, and never by somebody who merely ran the server.
    if config.dev {
        tracing::info!("telemetry: no automatic sweep in development");
    } else {
        tokio::spawn(telemetry::watch(state.clone()));
    }

    // **Said at boot, where an operator reads it while deploying.** A
    // deployment where nothing the operator permits can be finished — only
    // Google on a build with no Google client, only a code with no relay — is
    // a locked door, and the first person to find out should not be whoever
    // tries to sign in.
    //
    // A warning rather than a refusal to start. The write path refuses to
    // *create* this, so reaching it means a variable changed or a relay
    // stopped answering, and a container that will not come up is one nobody
    // can get into to fix it. `SignIn::modes` falls back to a way that works
    // where there is one.
    let there = auth::policy::Reachable::of(&state).await;
    if let Some(blocked) = sign_in.locked_out(&there).await {
        for (way, step) in &blocked {
            tracing::error!(
                way = way.name(),
                needs = step.needs().unwrap_or("nothing"),
                "this way in cannot be completed on this deployment"
            );
        }
        tracing::error!(
            "nobody can sign in to this Firetower. Every way in needs something \
             that is not configured here."
        );
    }

    // **Said at start-up and nowhere else.** An operator who sets the
    // variable should see on the boot output that it took effect, rather
    // than finding out by calling the endpoint; and a deployment that has
    // one should be able to tell from its own log. It is deliberately not on
    // `/bootstrap`, which is unauthenticated — see `Provisioning::is_on`.
    //
    // **Two doors now**, and the second is worth its own clause rather than
    // being folded into the first: a deployment that sells organisations and
    // has not set this still works, it is only six hours slower to notice a
    // cancellation, and that is exactly the kind of fault nothing else would
    // ever report. The line says which doors are open so that *"is
    // invalidation on here"* is answerable from the boot output rather than
    // by reading Terraform.
    if provisioning.is_on() {
        tracing::info!(
            "organisations: {} is set, so a request carrying it can create one \
             and can tell this Firetower that a subscription confirmation is \
             out of date",
            provisioning::TOKEN_ENV
        );
    } else {
        // `debug` and not `warn`. Unset is the correct and overwhelmingly
        // common state — it is every self-hosted installation — and a warning
        // telling somebody they are missing a feature they do not want is the
        // thing `api::router_for` refuses to do for machines, one door along.
        tracing::debug!(
            "organisations: {} is unset, so this Firetower creates none and \
             cannot be told that a subscription confirmation is out of date",
            provisioning::TOKEN_ENV
        );
    }

    // The same, one door along. An operator who set this should see on the
    // boot output that signing up is offered here — this is the only line
    // that says so, because the variable that turns it on is also the
    // address and there is nothing else to report.
    //
    // **Nobody is sent anywhere any more**, which is what this line used to
    // say. The control on the no-organisation door routed a browser to the
    // address; it now routes to a flow on this surface, and what takes the
    // money is Firetower Cloud over the two variables named below. So the
    // line reports what the operator can act on — that organisations are
    // sold here, and where the money goes — rather than an address nothing
    // opens.
    if billing.is_on() {
        tracing::info!(
            "signing up: {} is set, so a stranger can make an account here and buy an \
             organisation. The payment is taken by Firetower Cloud at {}",
            billing::URL_ENV,
            std::env::var(billing::cloud::URL_ENV).unwrap_or_else(|_| "(unset)".into()),
        );
    }

    announce(
        &sign_in.describe().await,
        admin.as_ref(),
        &ssh_identity,
        &config,
    );

    let app = build_router(state, config.dev, policy, accounts);

    let addr = std::net::SocketAddr::new(config.bind, config.port);
    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .with_context(|| format!("binding {addr} — is Firetower already running?"))?;

    tracing::info!("listening on http://{addr}");

    // `into_make_service_with_connect_info` rather than the plain router: the
    // trusted-proxy header is only believed from certain addresses, and without
    // this there is no address to check it against.
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
    )
    .await
    .context("serving")?;
    Ok(())
}

/// Reconnect to every machine this control plane is responsible for.
///
/// **Every host, every time.** A control plane that only reconnected to the
/// machines added since the last restart would silently lose the rest, and
/// restarting is meant to cost nothing.
///
/// **And in every organisation**, which is the same sentence one axis over
/// and is the one this had wrong. It read [`Db::hosts`] — a guarded read, so
/// the `org_isolation` policy on `hosts` held it to the pool's organisation,
/// which at start-up is the installation's because that is the only
/// organisation a process with no request in front of it can resolve. On an
/// installation holding one organisation that is the right answer by
/// coincidence; on one holding two it returned the installation's machines
/// and nobody else's, and every tenant's fleet went dark at the restart.
///
/// **Nothing brings one back on its own**, which is what makes the narrow
/// read cost what it costs rather than merely delay something. The control
/// plane dials out and the worker does not dial in — it is a child process
/// started over ssh, so between connections it is not running and has
/// nothing to re-register with. `POST /api/v1/hosts/{id}/connect` answers
/// *nothing is keeping that host connected* for a host no supervisor holds,
/// `POST /api/v1/hosts/{id}/install-worker` installs and then nudges nobody,
/// and `POST /api/v1/hosts` refuses a machine that is already added. The
/// only other way to [`Fleet::supervise`] an existing machine is to remove
/// it and add it again, and removing it takes its sessions with it.
///
/// **Which organisation each machine is dialled as** comes from that
/// machine's own row, through [`org::of_host`] — the same function a tool
/// call arriving off the machine's socket resolves its organisation with.
///
/// That is the vault half, and it is only half. The other half is
/// [`Fleet::supervise`], which resolves the same row through the same
/// function and keys the supervisor's whole fleet — database handle and
/// vault — to the answer, so the writes the connection makes land in the
/// machine's organisation rather than in whichever one the caller's fleet
/// happened to carry. **Both halves had to move**; an earlier revision of
/// this function moved only the vault and claimed the agreement below on
/// the strength of it, which was not true and is written up on `supervise`.
///
/// With both of them keyed from the same row through the same function, the
/// thing that connects a machine and the thing that serves its agent now do
/// agree about whose machine it is, rather than agreeing by coincidence on
/// an installation that holds one organisation.
///
/// **Self-hosters see no change.** With one organisation every machine is in
/// it, so the unguarded read returns what the guarded one did and `of_host`
/// resolves what [`org::Home`] resolved — the same values, not a parallel
/// path. `with_one_organisation_start_up_supervises_its_machine_as_before`
/// is the control.
async fn supervise_every_machine(
    db: &Db,
    fleet: &Fleet,
    vault: &Arc<Vault>,
    home: &std::path::Path,
) -> Result<()> {
    for host in db.hosts_in_every_organisation().await? {
        // One extra single-row read by primary key, per machine, once per
        // boot — against an ssh dial each that this loop already waits for.
        // Carrying the column out of the enumeration instead would mean
        // minting an `Org` outside `org`'s resolution paths, which is the one
        // thing that type exists to stop.
        let Some(org) = org::of_host(db.pool(), host.id.as_str()).await? else {
            // Removed between the enumeration and here. Nothing to dial, and
            // nothing to say: whoever removed it is not waiting on start-up.
            continue;
        };

        // **The organisation's own vault, not the installation's.** A
        // machine added with the managed key authenticates with the pair
        // `sshkey` holds for the organisation that machine is in — one pair
        // per organisation, so dialling a tenant's machine with the
        // installation's key offers a key its worker has never been told
        // about. Supervising a machine we then cannot authenticate to would
        // be this bug fixed in the list and not on the wire.
        let org_vault = vault::OrgVault::new(vault.clone(), org);

        let transport = match Fleet::transport_for(&host, home, Some(&org_vault)) {
            Ok(t) => t,
            Err(e) => {
                tracing::error!(host = %host.name, "no transport: {e:#}");
                continue;
            }
        };

        // A host we can't reach isn't fatal: its sessions stay visible, marked
        // unreachable, and the interface still works. The supervisor keeps
        // trying in the background, so start-up waits for one attempt and no
        // more.
        fleet.supervise(host.id.clone(), transport).await;
        tracing::info!(host = %host.name, kind = host.compute.label(), "supervised");
    }
    Ok(())
}

/// Put the skills this binary ships into every organisation.
///
/// On every boot, not once: the point is that upgrading Firetower upgrades
/// what its agents know. A running session is unaffected because it pins the
/// version it started with.
async fn seed_builtin_skills(state: AppState) {
    match state.skills.seed_builtins().await {
        Ok(0) => {}
        Ok(n) => tracing::info!("seeded or updated {n} built-in skill(s)"),
        Err(e) => tracing::warn!("seeding built-in skills: {e:#}"),
    }
    // And turn each on for everybody the first time it ships — once, so that
    // somebody who turns it off does not find it back on after a restart.
    //
    // **In every organisation**, which this asked of the installation's alone
    // until slice E. That was every organisation there was, so the two read
    // the same; with two it is the defect `offer_builtins_once` records
    // having already fixed one layer in. Its marker is per organisation now,
    // so the flag was right — and the only caller still asked
    // `accounts.org()`. A built-in shipping in a later release would be
    // turned on for the first organisation's people and silently not for
    // anybody else's, with the skill sitting in their library because
    // `seed_builtins` does sweep.
    //
    // **A new organisation is still furnished where it is made** —
    // `api::organizations::create_organization` — and this is the other
    // question: the organisations already exist and the *release* is new, so
    // boot is the only moment that sees both.
    match state
        .skills
        .offer_builtins_everywhere(&state.accounts)
        .await
    {
        Ok(0) => {}
        Ok(n) => tracing::debug!("offered the built-in skills in {n} organisation(s)"),
        // First boot, before there are any organisations at all. There is
        // nobody to offer anything to yet.
        Err(e) => tracing::debug!("not offering built-in skills yet: {e:#}"),
    }

    // **The source is added; the catalogue is not read here.** Booting must
    // not depend on reaching GitHub — an installation behind a firewall comes
    // up with an empty shelf that says why, rather than not coming up.
    match crate::marketplace::ensure_default(state.skills.pool()).await {
        Ok(0) => {}
        Ok(n) => tracing::info!("added the Firetower marketplace to {n} organisation(s)"),
        Err(e) => tracing::warn!("adding the default marketplace: {e:#}"),
    }
}

/// Where to open a browser, as far as this process can tell.
///
/// Behind a proxy, it cannot tell: the control plane listens on 4400 inside a
/// container while the address people type is a domain on 443. So the answer is
/// configuration when there is any, and a guess only when there is not —
/// printing `localhost:4400` to someone whose Firetower is behind Caddy sends
/// them to a port nothing is published on.
pub const PUBLIC_URL_ENV: &str = "FIRETOWER_PUBLIC_URL";

fn public_url(config: &Config) -> String {
    if let Ok(url) = std::env::var(PUBLIC_URL_ENV) {
        let url = url.trim().trim_end_matches('/');
        if !url.is_empty() {
            return url.to_string();
        }
    }

    // In development the interface is the renderer's Vite dev server
    // (`desktop/vite.config.ts`, `server.port`), so the URL that works is that
    // one rather than this one's.
    let port = if config.dev { 5273 } else { config.port };
    format!("http://localhost:{port}")
}

/// Where this process answers, for a URL somebody else has to call back on.
///
/// The same configured address as [`public_url`] when there is one, because
/// behind a proxy the API and the interface are one origin — and this port
/// otherwise, never the interface's.
fn api_url(config: &Config) -> String {
    if let Ok(url) = std::env::var(PUBLIC_URL_ENV) {
        let url = url.trim().trim_end_matches('/');
        if !url.is_empty() {
            return url.to_string();
        }
    }
    format!("http://localhost:{}", config.port)
}

/// The variables that seed the first administrator.
pub const ADMIN_USERNAME_ENV: &str = "ADMIN_USERNAME";
pub const ADMIN_PASSWORD_ENV: &str = "ADMIN_INITIAL_PASSWORD";

/// What was created just now, so start-up can say it out loud once.
struct FirstAdmin {
    username: String,
    /// Only when we invented it. A password somebody supplied is theirs to
    /// know, and repeating it into the log would put it wherever the logs go.
    password: Option<String>,
}

/// Make sure somebody can sign in, before anything is listening.
///
/// From the environment when it says so, and otherwise invented and printed
/// once. Refusing to start would be the safer-looking answer and the wrong one:
/// `cargo run` and a bare `docker run` both have to work with no configuration
/// at all, and an operator who reads one line of output is better served than
/// one who has to go and find out what to set.
///
/// Either way the account is marked as needing a new password, so a credential
/// that came out of a file cannot quietly become the permanent one.
async fn ensure_admin(accounts: &accounts::Accounts) -> Result<Option<FirstAdmin>> {
    // The deployment-wide question, not the per-organisation one, and the two
    // are no longer the same call. `create_first_admin` refuses once a user
    // exists anywhere, so asking anything narrower here would mean going on to
    // create an administrator and being refused — a control plane that will
    // not start, in the gap between two checks that disagreed.
    if accounts.deployment_claimed().await? {
        // Once somebody has signed in and chosen a password, the variables are
        // ignored — never re-applied, never compared. Editing an unrelated line
        // of a `.env` must not silently reset the administrator's password to
        // whatever is still written above it.
        return Ok(None);
    }

    let username = std::env::var(ADMIN_USERNAME_ENV)
        .ok()
        .map(|u| u.trim().to_string())
        .filter(|u| !u.is_empty())
        .unwrap_or_else(|| "admin".to_string());

    let supplied = std::env::var(ADMIN_PASSWORD_ENV)
        .ok()
        .map(|p| p.trim().to_string())
        .filter(|p| !p.is_empty());

    // Whatever they wrote is used, however short. This one is temporary by
    // construction — the account can do nothing but replace it — and refusing
    // to start over a value in a file is a worse failure than the weak password
    // it would be guarding against.
    //
    // Said once, at the only moment it can be acted on, and only when it is
    // going to be reachable by more than this machine.
    if let Some(password) = &supplied {
        if password.chars().count() < accounts::MINIMUM_PASSWORD {
            tracing::warn!(
                "{ADMIN_PASSWORD_ENV} is short. It is a working credential until somebody \
                 signs in and replaces it, so on anything reachable from outside this machine, \
                 make it a real one."
            );
        }
    }

    let password = supplied.clone().unwrap_or_else(invent_password);
    accounts.create_first_admin(&username, &password).await?;

    Ok(Some(FirstAdmin {
        username,
        password: supplied.is_none().then_some(password),
    }))
}

/// Three words and a number: long enough to be a real password, and shaped to
/// survive being read off a terminal and typed into a browser once.
fn invent_password() -> String {
    use chacha20poly1305::aead::{AeadCore, OsRng};
    use chacha20poly1305::XChaCha20Poly1305;

    const WORDS: &[&str] = &[
        "amber", "anchor", "beacon", "cedar", "cobalt", "copper", "ember", "harbor", "hollow",
        "ivory", "kestrel", "lantern", "meadow", "onyx", "quarry", "quiet", "ridge", "river",
        "saffron", "silver", "summit", "thicket", "timber", "velvet", "walnut", "willow",
    ];

    let noise = XChaCha20Poly1305::generate_nonce(&mut OsRng);
    let pick = |i: usize| WORDS[noise[i] as usize % WORDS.len()];

    format!(
        "{}-{}-{}-{}",
        pick(0),
        pick(1),
        pick(2),
        100 + (u16::from(noise[3]) % 900)
    )
}

/// Say where it is and, on the very first start, how to get in.
fn announce(
    said: &str,
    admin: Option<&FirstAdmin>,
    ssh_identity: &sshkey::PublicIdentity,
    config: &Config,
) {
    tracing::info!("authentication: {said}");

    eprintln!();
    eprintln!("  Firetower");
    // What someone can actually type. A bound address of 0.0.0.0 is not a URL,
    // and printing it as one sends people to a page that never loads.
    if config.bind.is_loopback() {
        eprintln!("  http://localhost:{}", config.port);
    } else {
        eprintln!("  listening on {}:{}", config.bind, config.port);
    }
    if config.dev {
        eprintln!("  api only — the web application is on its own port");
    }
    eprintln!();

    let Some(admin) = admin else {
        return;
    };

    match &admin.password {
        // We invented it, so this is the only time anybody will see it.
        Some(password) => {
            eprintln!("  There was no administrator, so one was made:");
            eprintln!();
            eprintln!("    username  {}", admin.username);
            eprintln!("    password  {password}");
            eprintln!();
            eprintln!("  It is not written down anywhere you can read it back, and Firetower");
            eprintln!("  will ask you to replace it as soon as you sign in.");
        }
        // It came from a file. Saying it again would only spread it.
        None => {
            eprintln!(
                "  The administrator `{}` was created from {ADMIN_PASSWORD_ENV}.",
                admin.username
            );
            eprintln!("  Sign in and replace that password — then remove it from the file.");
        }
    }
    // The next thing anyone does is add a machine, and that machine has to be
    // given this before it will let Firetower in. Printed here so the first
    // server can be prepared without opening the interface at all.
    eprintln!();
    eprintln!("  To let Firetower onto a machine, give it this public key:");
    eprintln!();
    eprintln!("    {}", ssh_identity.public_key);
    eprintln!();
    eprintln!("  It is public — safe to paste into a provider's web form, a");
    eprintln!("  cloud-init file, or authorized_keys on a machine you own.");

    eprintln!();
    eprintln!("  {}", public_url(config));
    eprintln!();
}

fn build_router(
    state: AppState,
    dev: bool,
    policy: auth::Policy,
    accounts: accounts::Accounts,
) -> axum::Router {
    let state_for_preview = state.clone();
    // `router_for`, not `router`: the rented-machine routes are mounted only
    // when this installation has a supplier, which almost none do.
    let (router, _api) = api::router_for(state.machines.as_ref(), state.selling.as_ref())
        .with_state(state.clone())
        .split_for_parts();

    // Only the API. Whether the machine is up is not a secret, and a health
    // check that needs a credential is a health check that stops working the
    // day the credential is rotated.
    // **The paywall is built from `state.selling`**, so a deployment with no
    // Firetower Cloud to ask gets one that refuses nobody — which is every
    // self-hosted installation. See `billing::paywall`, whose header carries
    // the rule.
    let gate = auth::Gate {
        // Cloned rather than moved: `reached::probe` on the fallback below
        // needs the same one, so that a request the gate never sees has its
        // address resolved by the rule the gate uses. See
        // `auth::Caller::resolved`.
        policy: policy.clone(),
        accounts,
        paywall: state.paywall.clone(),
    };
    let api = router
        .layer(axum::middleware::from_fn_with_state(gate, auth::require))
        // **Outside the gate**, so a request the gate *refuses* is recorded
        // as surely as one it admits — those are the ones an incident is
        // about, and the gate answers them without calling the stack below.
        // Inside the router, because the matched route template only exists
        // once routing has happened. `reached` carries the whole argument,
        // including why this is a log line rather than a table and why it is
        // not the `TraceLayer` below.
        .layer(axum::middleware::from_fn(reached::record));

    let mut app = axum::Router::new()
        .merge(api)
        .merge(posters(state.clone()))
        .merge(operational(state))
        // Axum's `Json` refuses a body over 2 MB unless told otherwise, which
        // is the right default for an API of small JSON and the wrong one for
        // this API: an attachment travels as base64 inside the body. Nothing
        // said so, so a file over about 1.5 MB was refused by the server while
        // the composer was still promising 25 — a 413 where the interface had
        // already said yes.
        //
        // The number is taken from what the client can actually produce, so
        // the limit that stops you is always the one with something to say:
        //
        //   one attachment   25 MB  -> 34 MB of base64
        //   ten 5 MB images  50 MB  -> 67 MB of base64, all in one turn
        //
        // 128 MiB clears both with room. It is a ceiling against a runaway
        // body rather than a budget — the caps that produce a readable message
        // live in `attachments::BIGGEST` and in the composer.
        .layer(axum::extract::DefaultBodyLimit::max(BIGGEST_BODY))
        .layer(tower_http::trace::TraceLayer::new_for_http());

    if !dev {
        // The interface, from inside the binary. Deliberately outside the gate
        // above: the shell has to load before it can present the token, and
        // there is nothing in it worth protecting — every byte it shows comes
        // from an API call that is protected.
        //
        // **Wrapped, so that probing for routes this deployment does not have
        // leaves a record.** Everything unmatched arrives here rather than at
        // the API router, so `/api/v1/admin/secrets` produced nothing at all
        // until this — and that is the request an incident most wants to
        // count. `reached::probe` records `/api/` and leaves the web
        // application alone; it changes no response. See its header for why
        // it names an address and not a person.
        app = app.fallback_service(axum::routing::any(web::serve).layer(
            axum::middleware::from_fn_with_state(policy.clone(), reached::probe),
        ));
    }

    app = app.layer(cors(dev));

    // Outermost, so it is asked before the authentication gate and before any
    // route matching. A preview is a whole hostname rather than a path: it
    // carries its own credential in its name, it must not be answered with the
    // interface's own 404 page, and every path under it belongs to somebody
    // else's application rather than to us.
    let app = app.layer(axum::middleware::from_fn_with_state(
        state_for_preview,
        preview_first,
    ));

    // Outside the preview door on purpose, so it is the *last* thing to touch a
    // response and therefore sees the finished bytes.
    //
    // An artifact is rewritten on the way out by `annotations::instrument`,
    // which both needs an identity body to parse and produces one. Compressing
    // inside that would hand the rewriter gzip to look for a `<head>` in;
    // compressing outside it means the page is parsed as text and squeezed
    // once, afterwards. Measured on a real artifact: 74,622 bytes to 22,000.
    //
    // Nothing here was compressed before — the feature was not even enabled on
    // `tower-http` — so this is every JSON response in the product as well as
    // the documents this was reached for.
    //
    // The default predicate already declines images, which is what keeps it off
    // the posters below. A zip is added to that: `download_artifact` deflates
    // its own entries, so a second pass is pure cost for a few bytes back.
    use tower_http::compression::predicate::Predicate as _;
    app.layer(
        tower_http::compression::CompressionLayer::new().compress_when(
            tower_http::compression::predicate::DefaultPredicate::new().and(
                tower_http::compression::predicate::NotForContentType::const_new("application/zip"),
            ),
        ),
    )
}

/// The most one request body may be.
///
/// Taken from what the client can actually produce, so the limit that stops you
/// is always the one with something to say:
///
///   one attachment   25 MB  -> 34 MB of base64
///   ten 5 MB images  50 MB  -> 67 MB of base64, all in one turn
///
/// A ceiling against a runaway body rather than a budget. The caps that produce
/// a readable message live in `attachments::BIGGEST` and in the composer.
const BIGGEST_BODY: usize = 128 * 1024 * 1024;

/// Which origins may call the API from a browser engine.
///
/// The web interface never needs this: the control plane serves it from its
/// own origin. The desktop app does. It is a webview, its pages have the
/// origin `tauri://localhost` (`http://tauri.localhost` on Windows), and
/// every request it makes is cross-origin — so without these headers the
/// engine hides the answer from it and the app reports a server it did reach
/// as unreachable. The three origins below are every one a Firetower client
/// can have.
///
/// An allowlist rather than `Any`: the API is bearer-token, so nothing is
/// exposed either way, but there is no reason to answer a page somebody
/// happens to have open while on the VPN. In development the interface runs
/// on a port of its own and the list would be wrong, so there it is `Any`.
///
/// Wrapping the whole router, this answers preflights itself, before the
/// authentication gate — a preflight carries no token and must not be
/// refused for lacking one.
fn cors(dev: bool) -> tower_http::cors::CorsLayer {
    use tower_http::cors::{AllowOrigin, Any, CorsLayer};

    let origin = if dev {
        AllowOrigin::any()
    } else {
        AllowOrigin::list(
            CLIENT_ORIGINS
                .iter()
                .map(|o| o.parse().expect("a client origin is a valid header value")),
        )
    };
    CorsLayer::new()
        .allow_origin(origin)
        .allow_methods(Any)
        .allow_headers(Any)
}

/// The origins the native clients run under, on every platform they ship on.
pub const CLIENT_ORIGINS: &[&str] = &[
    "tauri://localhost",
    "http://tauri.localhost",
    "https://tauri.localhost",
];

/// Anything addressed to a signed hostname belongs to what that name says.
///
/// Two kinds come through here and they are served by different code: a
/// preview is proxied over a tunnel to a port somebody is running, an artifact
/// is read out of storage. Sharing the door is deliberate — one wildcard
/// certificate, one parser, one place that decides what a `Host` means — and
/// sharing anything below it is not.
///
/// **The state here is the process's, and it stays that way.** This is
/// middleware: there is no principal to extract and no caller to resolve an
/// organisation from, which is the design — the name *is* the credential. So
/// what `State<AppState>` hands over is keyed to the installation, and both
/// handlers below re-key it themselves from the row the verified name points
/// at ([`org::of_artifact`], [`org::of_session`]).
///
/// **It is done down there rather than up here, and the order is why.** Each
/// handler has work that must happen before any row is read — the annotation
/// runtime answers on `artifact::serve`'s first line, for a path the artifact
/// may have no file for — and resolving an organisation at this level would
/// put a database read in front of it. What must not move is the other
/// direction: the resolution has to stay *after*
/// `preview::proxy::addressed_to`, which is where the signature is checked.
/// `org::of_artifact` holds that argument, and `isolation::door` holds the
/// tests.
async fn preview_first(
    axum::extract::State(state): axum::extract::State<AppState>,
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    match preview::proxy::addressed_to(&state.names, &request) {
        Some(preview::Addressed::Preview(preview)) => {
            preview::proxy::serve(state, preview, request).await
        }
        Some(preview::Addressed::Artifact(artifact)) => {
            artifact::serve(state, artifact, request).await
        }
        None => next.run(request).await,
    }
}

/// An artifact's picture, outside the authentication gate.
///
/// Outside it for the same reason the artifact itself is: this is read by an
/// `<img>`, which cannot be given an `Authorization` header, so the capability
/// travels in the signed name instead — see [`preview::Names::poster_path`].
/// Nothing here is reachable without that signature, and the signature is a
/// keyed digest of the artifact id, so it cannot be guessed from one you have.
///
/// Not in the generated contract on purpose, like `operational`: the clients
/// build this address from the artifact row rather than calling an operation.
fn posters(state: AppState) -> axum::Router {
    use axum::response::IntoResponse as _;
    use axum::routing::get;

    axum::Router::new()
        .route(
            &format!("{}{{name}}", preview::POSTER_PREFIX),
            get(
                |axum::extract::State(state): axum::extract::State<AppState>,
                 axum::extract::Path(name): axum::extract::Path<String>,
                 request: axum::extract::Request| async move {
                    let path = format!("{}{name}", preview::POSTER_PREFIX);
                    match state.names.poster_of(&path) {
                        Some(artifact) => artifact::serve_poster(state, artifact, request).await,
                        None => axum::http::StatusCode::NOT_FOUND.into_response(),
                    }
                },
            ),
        )
        .with_state(state)
}

/// The signed-hostname door, with nothing behind it, for a test to knock on.
///
/// `preview_first` is middleware, so it cannot be called directly —
/// `axum::middleware::Next` has no public constructor. This is the smallest
/// router that layers it: a fallback that answers 404 stands in for the rest
/// of the application, so what a test sees is either what the door served or
/// the fact that it declined to.
///
/// **The real middleware, not a copy of it.** A test that reimplemented the
/// `match` would pass against a build where `preview_first` had been changed
/// underneath it, which is the whole of what `isolation::door` is for.
#[cfg(test)]
pub(crate) async fn door_for_test(
    state: AppState,
    request: axum::extract::Request,
) -> axum::response::Response {
    use tower::ServiceExt as _;

    axum::Router::new()
        .fallback(|| async { axum::http::StatusCode::NOT_FOUND })
        .layer(axum::middleware::from_fn_with_state(state, preview_first))
        .oneshot(request)
        .await
        .expect("a router is infallible")
}

/// The poster route, built the way the product builds it, for a test to ask.
///
/// **It exists because the first version of that test did not have it.** The
/// poster test called `artifact::serve_poster` after resolving the path with
/// `names.poster_of` itself — which is a copy of the route's three lines, and
/// a copy cannot fail when the original changes. QA measured it: deleting the
/// signature check from [`posters`] entirely, making any organisation's
/// poster fetchable by id with no credential, left all four suites green.
///
/// That matters more since the door started resolving organisations.
/// `artifact::serve_poster` now re-keys the state to whoever owns the id, so
/// an unsigned fetch would re-key to the victim's organisation and serve
/// their picture. The signature is the only thing in front of it.
///
/// So this hands over [`posters`]' own router. The fallback stands in for the
/// rest of the application, which is what a path this does not match would
/// otherwise reach.
#[cfg(test)]
pub(crate) async fn poster_door_for_test(
    state: AppState,
    request: axum::extract::Request,
) -> axum::response::Response {
    use tower::ServiceExt as _;

    posters(state)
        .fallback(|| async { axum::http::StatusCode::NOT_FOUND })
        .oneshot(request)
        .await
        .expect("a router is infallible")
}

/// Liveness and readiness, deliberately outside the API contract.
///
/// They are for whatever restarts containers, not for the interface, and
/// putting them in the generated document would hand the web application two
/// operations it has no use for.
fn operational(state: AppState) -> axum::Router {
    use axum::routing::get;

    axum::Router::new()
        // Up. Says nothing about whether it can work — that is the other one.
        .route("/healthz", get(|| async { "ok" }))
        // Up *and* able to answer. The distinction matters to a load balancer:
        // a control plane whose database has gone should stop being sent
        // requests without being killed and restarted into the same failure.
        .route(
            "/readyz",
            get(
                |axum::extract::State(state): axum::extract::State<AppState>| async move {
                    match state.db.ping().await {
                        Ok(()) => (axum::http::StatusCode::OK, "ready"),
                        Err(e) => {
                            tracing::warn!("not ready: {e:#}");
                            (axum::http::StatusCode::SERVICE_UNAVAILABLE, "database")
                        }
                    }
                },
            ),
        )
        .with_state(state)
}

#[cfg(test)]
mod tests {
    use super::*;
    use utoipa::OpenApi as _;

    #[tokio::test]
    async fn the_contract_is_generated_from_the_handlers() {
        let doc = serde_json::to_string(&ApiDoc::openapi()).unwrap();
        assert!(doc.contains("Firetower"));
    }

    /// One route that reads its whole body, under `limit`; returns the status
    /// a body of `bytes` gets. `None` is axum's own default.
    async fn body_of(limit: Option<usize>, bytes: usize) -> axum::http::StatusCode {
        use tower::ServiceExt as _;

        let mut app = axum::Router::new().route(
            "/attach",
            axum::routing::post(|_: axum::body::Bytes| async { "ok" }),
        );
        if let Some(n) = limit {
            app = app.layer(axum::extract::DefaultBodyLimit::max(n));
        }
        let request = axum::http::Request::builder()
            .method("POST")
            .uri("/attach")
            .header("content-type", "application/json")
            .body(axum::body::Body::from(vec![b'A'; bytes]))
            .unwrap();
        app.oneshot(request).await.unwrap().status()
    }

    /// An attachment-sized body is accepted, and by default would not be.
    ///
    /// `Bytes` — and so `Json`, which uses it — refuses anything over 2 MB
    /// unless told otherwise. Nothing told it otherwise, so a file over about
    /// 1.5 MB came back 413 from a composer that had already said yes. Both
    /// halves are pinned here: the ceiling we set, and the default we are
    /// overriding, because a test of only the first would still pass if the
    /// layer were dropped and axum's default happened to be raised.
    #[tokio::test]
    async fn an_attachment_sized_body_is_accepted() {
        use axum::http::StatusCode;

        // 25 MB of file is about 34 MB once base64 has had its extra third.
        assert_eq!(
            body_of(Some(BIGGEST_BODY), 34 * 1024 * 1024).await,
            StatusCode::OK
        );
        // And the default this layer exists to override.
        assert_eq!(
            body_of(None, 3 * 1024 * 1024).await,
            StatusCode::PAYLOAD_TOO_LARGE
        );
    }

    /// A router of one route under the production CORS layer, asked a
    /// preflight from `origin`; returns what it would let that origin see.
    async fn allowed_for(dev: bool, origin: &str) -> Option<String> {
        use tower::ServiceExt as _;

        let app = axum::Router::new()
            .route("/api/v1/bootstrap", axum::routing::get(|| async { "{}" }))
            .layer(cors(dev));
        let request = axum::http::Request::builder()
            .method("OPTIONS")
            .uri("/api/v1/bootstrap")
            .header("origin", origin)
            .header("access-control-request-method", "GET")
            .header("access-control-request-headers", "authorization")
            .body(axum::body::Body::empty())
            .unwrap();
        let response = app.oneshot(request).await.unwrap();
        response
            .headers()
            .get("access-control-allow-origin")
            .map(|v| v.to_str().unwrap().to_string())
    }

    #[tokio::test]
    async fn the_desktop_app_is_answered_in_production() {
        assert_eq!(
            allowed_for(false, "tauri://localhost").await.as_deref(),
            Some("tauri://localhost")
        );
        assert_eq!(
            allowed_for(false, "http://tauri.localhost")
                .await
                .as_deref(),
            Some("http://tauri.localhost")
        );
    }

    #[tokio::test]
    async fn a_stranger_is_not() {
        assert_eq!(allowed_for(false, "https://example.com").await, None);
    }

    /// The renderer's Vite dev server, which is the interface in development
    /// and an origin of its own.
    #[tokio::test]
    async fn development_answers_everybody() {
        assert_eq!(
            allowed_for(true, "http://localhost:5273").await.as_deref(),
            Some("*")
        );
    }

    /// Firetower used to register its own process as a host on every boot, so
    /// that a fresh install had somewhere to run. An agent started there ran
    /// inside this container with its filesystem, its environment and its
    /// database credentials, so nothing is registered now: a fresh install has
    /// an empty fleet and the first thing to do is add a machine over ssh.
    #[tokio::test]
    async fn a_fresh_control_plane_registers_no_machine() {
        let (db, _owner) = Db::open_for_test_owned().await.unwrap();
        assert!(
            db.hosts().await.unwrap().is_empty(),
            "nothing is in the fleet until somebody adds a machine"
        );
        assert!(
            db.host_by_name("localhost").await.unwrap().is_none(),
            "and nothing is written under the old name either"
        );
    }

    // ── two organisations, one installation ──────────────────────────────
    //
    // **Why a one-organisation test cannot ask this.** On an installation
    // holding one organisation, the installation's organisation and every
    // machine's organisation are the same value, so a start-up that resolves
    // the wrong one gets the right answer. Every test above this line is in
    // that state, and all of them stayed green while start-up reconnected to
    // exactly one organisation's machines on an installation holding two.
    //
    // **And the assertion has to be a positive one.** The defect is not a
    // leak: nothing read a row it should not have. It is a machine that was
    // *not* picked up, so the only shape that catches it is "this machine is
    // supervised" — which is the opposite of what `isolation/` is allowed to
    // assert, and why this lives here beside the code it is about.

    /// A second organisation with a machine in it, planted the way
    /// production makes one.
    ///
    /// `Accounts::create_organization` is the method
    /// `POST /api/v1/organizations` calls, so what sits beside the
    /// installation's own has the rows a real one has. The host goes in
    /// through `Db::as_org`, which is `isolation::World`'s shape: planting
    /// data, not bypassing the thing under test — the assertion below drives
    /// the start-up function on the **process's** handle, which is all
    /// start-up has.
    async fn a_machine_next_door(db: &Db, key: ft_core::SshKey) -> (org::Org, ft_core::HostId) {
        let made = accounts::Accounts::new(db.pool().unguarded())
            .create_organization("Next Door", "admin.next-door", "admin@next-door.test")
            .await
            .expect("a second organisation, through the supported path");
        let org = org::Org::resolved(made.organization.id.as_str());
        // The organisation is in the address for `Db::ensure_test_host`'s
        // reason: two organisations reaching the same box is what
        // `machine_held_elsewhere` refuses, and this fixture wants neither
        // that refusal nor a name collision.
        let compute = ft_core::Compute::Server {
            host: format!("{}.fire-next-door", org.as_str()),
            user: Some("deploy".to_string()),
            port: None,
            key,
            host_key: None,
        };
        let host = db
            .as_org(org.clone())
            .ensure_host("fire-next-door", compute, made.administrator.id.as_str())
            .await
            .expect("a machine next door");

        // **Audited outside both the filter and the guard**, before anything
        // is asserted. A test that planted the machine in the installation's
        // own organisation by accident would pass against the build this
        // exists to fail — which is precisely the arrangement the defect
        // makes work.
        let plain = db.pool().unguarded();
        let filed: String = sqlx::query_scalar("SELECT org_id FROM hosts WHERE id = $1")
            .bind(host.id.as_str())
            .fetch_one(&plain)
            .await
            .expect("the machine that was just planted");
        assert_eq!(
            filed,
            org.as_str(),
            "the machine is not next door, so nothing below is about two organisations"
        );
        assert_ne!(
            db.org().await.expect("the installation's organisation"),
            org.as_str(),
            "both tenants are the same organisation, which is the state every \
             single-organisation installation is in and the one this test cannot run in"
        );

        (org, host.id)
    }

    /// What start-up holds when it reconnects: a fleet and a vault on the
    /// **installation's** organisation, because there is no request to take
    /// one from.
    fn as_start_up_holds_it(db: &Db, org: &org::Org) -> (Fleet, Arc<Vault>) {
        let vault = Arc::new(Vault::new(
            db.pool().clone(),
            vault::crypto::RootKey::generate(),
        ));
        let fleet = Fleet::new(db.clone()).holding(vault.clone(), org.clone());
        (fleet, vault)
    }

    /// **A restart reconnects to every organisation's machines, not only the
    /// installation's own.**
    ///
    /// The control plane dials out and the worker does not, so a machine no
    /// supervisor holds has nothing coming for it: `POST
    /// /api/v1/hosts/{id}/connect` answers *nothing is keeping that host
    /// connected*, and `POST /api/v1/hosts` refuses a machine that is
    /// already added. On a build where this fails, every tenant's fleet is
    /// dark from the restart until somebody restarts the process again.
    #[tokio::test]
    async fn start_up_supervises_a_machine_next_door_as_well_as_one_here() {
        let (db, owner) = Db::open_for_test_owned().await.unwrap();
        let here = db.ensure_test_host("fire-here", &owner).await.unwrap();
        let (_their_org, next_door) = a_machine_next_door(&db, ft_core::SshKey::Default).await;

        let home = tempfile::tempdir().unwrap();
        let installation = db.scoped().await.unwrap().org().clone();
        let (fleet, vault) = as_start_up_holds_it(&db, &installation);

        supervise_every_machine(&db, &fleet, &vault, home.path())
            .await
            .unwrap();

        // The control, and it is not decoration: it is what tells "start-up
        // supervised the wrong set" apart from "start-up supervised nothing",
        // which a fixture that never planted a reachable row would also show.
        assert!(
            fleet.is_supervised(&here.id).await,
            "the installation's own machine is not supervised, so this test is \
             measuring a broken fixture rather than the organisation boundary"
        );
        assert!(
            fleet.is_supervised(&next_door).await,
            "start-up left the machine next door with nothing dialling it. \
             Nothing re-attaches one by itself, so that fleet is dark until a \
             person restarts the control plane"
        );
    }

    /// **And it dials that machine with that organisation's own key.**
    ///
    /// `sshkey` holds one pair per organisation — its module documentation
    /// says why, and says what the per-installation shape it replaced would
    /// have meant — so a tenant's worker has never been told the
    /// installation's public half. A start-up that supervised a tenant's
    /// machine and then offered it the installation's key would be this bug
    /// fixed in the list and not on the wire: the host would come up
    /// `Unreachable` with an authentication failure and stay there.
    ///
    /// **Measured where the key is actually read**, not where it is chosen.
    /// `SshTransport::command` resolves `-i` through `sshkey::materialise`
    /// while it assembles the ssh invocation, which happens on the first
    /// attempt `supervise` waits for, and every read of a vault row is
    /// recorded against the organisation that row belongs to. So the audit
    /// log is the end of the wire, and asking it is asking what start-up
    /// actually opened rather than what this test built.
    #[tokio::test]
    async fn a_machine_next_door_is_dialled_with_its_own_organisations_key() {
        let (db, _owner) = Db::open_for_test_owned().await.unwrap();
        let (their_org, _next_door) = a_machine_next_door(&db, ft_core::SshKey::Managed).await;

        let home = tempfile::tempdir().unwrap();
        let installation = db.scoped().await.unwrap().org().clone();
        let (fleet, vault) = as_start_up_holds_it(&db, &installation);

        // A pair each: start-up makes the installation's, and the
        // add-a-machine sheet makes a tenant's the first time it is asked for
        // the key to put on a machine.
        let ours = sshkey::ensure(&vault, &installation).await.unwrap();
        let theirs = sshkey::ensure(&vault, &their_org).await.unwrap();
        assert_ne!(
            ours.fingerprint, theirs.fingerprint,
            "one pair per organisation is the premise, and without it nothing \
             below distinguishes anything"
        );

        supervise_every_machine(&db, &fleet, &vault, home.path())
            .await
            .unwrap();

        let dialling = |entries: Vec<vault::Access>| {
            entries
                .iter()
                .any(|e| e.name == "ssh-identity" && e.reason.contains("connecting to"))
        };
        assert!(
            dialling(vault.access(&their_org, 50).await.unwrap()),
            "start-up never opened the vault next door, so whatever it offered \
             that machine was not the key its worker was told about"
        );
        assert!(
            !dialling(vault.access(&installation, 50).await.unwrap()),
            "start-up read the installation's own ssh key to dial a machine \
             next door, which is the key that machine will refuse"
        );
    }

    /// **The machine next door answers, and the control plane believes
    /// it.**
    ///
    /// This is the assertion the two above stop one step short of. They ask
    /// whether start-up *started* a supervisor, and a supervisor that starts,
    /// dials, completes the handshake and then throws the connection away
    /// passes both of them while the machine is as unusable as it was before.
    ///
    /// **What that looked like.** `Fleet::as_org` moves only `db`
    /// (`..self.clone()`), and nothing keyed the supervisor's handle to the
    /// machine's organisation at all — so every write the connection makes
    /// ran on the installation's. `mark_host_online` is an `UPDATE … WHERE id
    /// = $6`: the `org_isolation` policy hid the row, it matched nothing,
    /// and it reported success. The next statement, `last_seq`, is a
    /// `fetch_one` against the same hidden row, so it errored, the connection
    /// was torn down, and the machine was left `Unreachable` with no
    /// diagnosis — because `record_diagnosis` is the same shape and was
    /// swallowed too.
    ///
    /// So the assertion has to be the state of the row, read from outside
    /// the policy that was hiding it. A real worker over an in-memory pipe —
    /// `forward::testing::worker` runs the actual `ft_worker` tunnel — so the
    /// handshake it completes is the one production completes.
    #[tokio::test]
    async fn a_machine_next_door_that_answers_comes_up_online() {
        let (db, _owner) = Db::open_for_test_owned().await.unwrap();
        let (their_org, next_door) = a_machine_next_door(&db, ft_core::SshKey::Default).await;

        let installation = db.scoped().await.unwrap().org().clone();
        let (fleet, _vault) = as_start_up_holds_it(&db, &installation);

        fleet
            .supervise(next_door.clone(), forward::testing::worker())
            .await;

        // **Read outside the guard**, because the guard is what hid it: a
        // `Db::host_by_id` on the process's handle answers `None` here
        // whether the machine came up or not, so it cannot tell the two
        // apart.
        let plain = db.pool().unguarded();
        let state = poll_until(|| async {
            sqlx::query_scalar::<_, String>("SELECT state FROM hosts WHERE id = $1")
                .bind(next_door.as_str())
                .fetch_one(&plain)
                .await
                .ok()
                .filter(|s| s != "Unreachable")
        })
        .await;

        assert_eq!(
            state.as_deref(),
            Some("Online"),
            "the worker next door answered and the control plane did not record \
             it. Its writes ran in the installation's organisation, where the \
             policy hides that row, so the machine stays unusable however many \
             times it is dialled"
        );

        // And the organisation is untouched by the fix: the row is still
        // filed next door, not moved to the installation's.
        let filed: String = sqlx::query_scalar("SELECT org_id FROM hosts WHERE id = $1")
            .bind(next_door.as_str())
            .fetch_one(&plain)
            .await
            .unwrap();
        assert_eq!(filed, their_org.as_str());
    }

    /// The same machine, here rather than next door, and the control for
    /// the test above.
    ///
    /// Without it, a fixture whose in-memory worker never completed a
    /// handshake at all would look exactly like the organisation bug —
    /// `None` either way — and the assertion next door would be measuring a
    /// broken harness. This one is green before the fix as well as after,
    /// which is the whole point of it: the only thing that differs between
    /// the two tests is which organisation the machine is filed in.
    #[tokio::test]
    async fn a_machine_here_that_answers_comes_up_online() {
        let (db, owner) = Db::open_for_test_owned().await.unwrap();
        let here = db.ensure_test_host("fire-here", &owner).await.unwrap();

        let installation = db.scoped().await.unwrap().org().clone();
        let (fleet, _vault) = as_start_up_holds_it(&db, &installation);

        fleet
            .supervise(here.id.clone(), forward::testing::worker())
            .await;

        let plain = db.pool().unguarded();
        let state = poll_until(|| async {
            sqlx::query_scalar::<_, String>("SELECT state FROM hosts WHERE id = $1")
                .bind(here.id.as_str())
                .fetch_one(&plain)
                .await
                .ok()
                .filter(|s| s != "Unreachable")
        })
        .await;

        assert_eq!(
            state.as_deref(),
            Some("Online"),
            "a machine in the installation's own organisation did not come up, \
             so the harness is what is broken and nothing next door is being \
             measured"
        );
    }

    /// **A host write the policy swallows says so.**
    ///
    /// The failure mode was as bad as the bug and is why it went unnoticed
    /// for a release: `mark_host_online` is `UPDATE hosts SET … WHERE id =
    /// $6`, so a handle keyed to the wrong organisation does not get an
    /// error — the policy hides the row, nothing matches, and `execute`
    /// reports success. The machine was dialled, answered, `worker online`
    /// went in the log, and the row stayed `Unreachable` with no diagnosis,
    /// because `record_diagnosis` was swallowed the same way. There was
    /// nothing anywhere to find it by.
    ///
    /// The message has to name the organisation the statement acted in.
    /// Without it, "changed no rows" reads as a machine somebody removed and
    /// sends an operator to look at the wrong thing.
    #[tokio::test]
    async fn a_host_write_that_the_policy_swallows_is_not_silent() {
        let (db, _owner) = Db::open_for_test_owned().await.unwrap();
        let (their_org, next_door) = a_machine_next_door(&db, ft_core::SshKey::Default).await;
        let installation = db.org().await.unwrap();

        // `db` is the process's handle, which is the installation's — which
        // is exactly what a supervisor used to run on.
        let refused = db
            .mark_host_online(
                &next_door,
                "0.97.2",
                4,
                8192,
                &ft_core::DockerState::absent(),
            )
            .await
            .expect_err("a write the policy hid reported success");

        let said = format!("{refused:#}");
        assert!(
            said.contains(next_door.as_str()),
            "the message does not name the machine: {said}"
        );
        assert!(
            said.contains(&installation),
            "the message does not name the organisation it acted in, which is \
             the one fact that tells a hidden row from a removed machine: {said}"
        );

        // And the same handle keyed to where the machine actually is writes
        // it, so what is being asserted is the organisation and not some
        // other reason the row would not take an update.
        db.as_org(their_org)
            .mark_host_online(
                &next_door,
                "0.97.2",
                4,
                8192,
                &ft_core::DockerState::absent(),
            )
            .await
            .expect("the machine's own organisation can write its own machine");
    }

    // ── the rest of the connection path ──────────────────────────────────
    //
    // **`host_write_landed` covers three writes, and the connection makes
    // more than three.** The shape it exists for is not specific to
    // `hosts`: every write a supervisor makes is keyed by an id with no
    // `org_id` in the predicate, because the policy is what holds it to
    // one — so a handle keyed elsewhere matches nothing and `execute`
    // reports success. `record_event`, `record_agent_line`, `mark_cleaned`
    // and `record_presence` are the four the review named.
    //
    // **They do not all want a guard, and that is the whole of the work
    // here.** Two of them are *expected* to match no rows on an ordinary
    // day: a replayed event and a replayed line are both nothing-written,
    // and a teardown collected after the workspace was reclaimed has no
    // workspace left to mark. A guard that fires on a normal reconnect is
    // one somebody deletes, and then the loud case goes with it.
    //
    // So each one is asked two questions, and both are asserted below:
    // *does it stay quiet when it is right to?* and *is it loud when the
    // row was hidden from it?* What is guarded, and what is deliberately
    // not, is written on the methods themselves in `db.rs`.

    /// The administrator `a_machine_next_door` planted.
    ///
    /// Read outside the guard, because a handle keyed here cannot see a
    /// membership next door — which is the thing these tests are about.
    async fn the_administrator_next_door(db: &Db, org: &org::Org) -> String {
        sqlx::query_scalar::<_, String>(
            "SELECT user_id FROM memberships WHERE org_id = $1 ORDER BY created_at LIMIT 1",
        )
        .bind(org.as_str())
        .fetch_one(&db.pool().unguarded())
        .await
        .expect("the organisation next door has an administrator")
    }

    /// A session on a machine next door, planted through `Db::as_org` the
    /// way the machine itself is — data, not the thing under test.
    ///
    /// Audited outside both the filter and the guard before it is returned,
    /// for `a_machine_next_door`'s reason: a session that landed in the
    /// installation's own organisation by accident would make every
    /// assertion below pass against the build they exist to fail.
    async fn a_session_next_door(
        db: &Db,
        org: &org::Org,
        host: &ft_core::HostId,
    ) -> ft_core::SessionId {
        let owner = the_administrator_next_door(db, org).await;
        let id = ft_core::SessionId::new();
        db.as_org(org.clone())
            .insert_session(
                &id,
                host,
                &owner,
                None,
                "Next door's work",
                "next door's work",
                None,
                None,
                "ClaudeCode",
                ft_core::session::WorkspaceSize::Medium,
                ft_core::Share::Equal,
                &[],
                None,
            )
            .await
            .expect("a session next door");

        let filed: String = sqlx::query_scalar("SELECT org_id FROM sessions WHERE id = $1")
            .bind(id.as_str())
            .fetch_one(&db.pool().unguarded())
            .await
            .expect("the session that was just planted");
        assert_eq!(
            filed,
            org.as_str(),
            "the session is not next door, so nothing below is about two \
             organisations"
        );
        id
    }

    /// One agent, reported.
    fn an_agent_was_found() -> Vec<ft_core::AgentPresence> {
        vec![ft_core::AgentPresence {
            kind: ft_core::Agent::ClaudeCode,
            installed: true,
            version: Some("2.0.0".to_string()),
            logged_in: Some(true),
            account: None,
        }]
    }

    /// **What a machine reports it has is not recorded in silence.**
    ///
    /// `record_presence` is the first thing a connection does after the
    /// handshake — `connect` spawns `probe_agents` and writes the answer —
    /// so on the supervisor's own path it runs in exactly the state
    /// `mark_host_online` ran in. The statement is an upsert keyed by the
    /// host, `ON CONFLICT … DO UPDATE`, so it affects a row whenever the
    /// host row is visible and none at all when the policy hides it. There
    /// is no third case and nothing legitimate in the zero: this is
    /// `host_write_landed`'s shape exactly, which is why it is that
    /// function and not a second one.
    ///
    /// Silently, the machine's agents page stays empty for ever and reads
    /// as "nothing is installed on this box".
    #[tokio::test]
    async fn the_agents_a_machine_reports_are_not_recorded_in_silence() {
        let (db, _owner) = Db::open_for_test_owned().await.unwrap();
        let (_their_org, next_door) = a_machine_next_door(&db, ft_core::SshKey::Default).await;
        let installation = db.org().await.unwrap();

        let refused = db
            .record_presence(&next_door, &an_agent_was_found())
            .await
            .expect_err("a report the policy hid reported success");

        let said = format!("{refused:#}");
        assert!(
            said.contains(next_door.as_str()),
            "the message does not name the machine: {said}"
        );
        assert!(
            said.contains(&installation),
            "the message does not name the organisation it acted in, which is \
             the one fact that tells a hidden row from a removed machine: {said}"
        );

        // And nothing landed next door either, which is the half a message
        // cannot tell you.
        let rows: i64 =
            sqlx::query_scalar("SELECT count(*) FROM agent_presence WHERE host_id = $1")
                .bind(next_door.as_str())
                .fetch_one(&db.pool().unguarded())
                .await
                .unwrap();
        assert_eq!(rows, 0, "the report was refused and written anyway");
    }

    /// The control: the same report, in the organisation the machine is in.
    ///
    /// Without it, a guard that errored on every call would pass the test
    /// above, and the thing being measured would be `record_presence`
    /// rather than the organisation.
    #[tokio::test]
    async fn the_agents_a_machine_here_reports_are_recorded_without_complaint() {
        let (db, owner) = Db::open_for_test_owned().await.unwrap();
        let here = db.ensure_test_host("fire-here", &owner).await.unwrap();

        db.record_presence(&here.id, &an_agent_was_found())
            .await
            .expect("a machine's own organisation records what it reports");

        // Twice, because the second time is the `DO UPDATE` arm and a guard
        // reading `rows_affected` wrongly would see nothing on it.
        db.record_presence(&here.id, &an_agent_was_found())
            .await
            .expect("reporting again is an update, not a write that matched nothing");

        // And a machine that reports nothing at all reports nothing at all:
        // a fresh box with no agents on it is an empty slice, and a guard
        // that fired on it would fire on every first connection.
        db.record_presence(&here.id, &[])
            .await
            .expect("a machine with no agents installed is not an error");
    }

    /// **A line written into the organisation next door is not mistaken
    /// for a replay.**
    ///
    /// This is the one with a legitimate zero in it, and the reason it
    /// needed more than `rows_affected() == 0`. `record_agent_line` answers
    /// `false` for a line we already had — a worker replays from its cursor
    /// after every reconnect, so that is ordinary and must stay quiet. The
    /// production caller reads exactly that `false` and `continue`s.
    ///
    /// So a session the policy hides came back as `false` too, and the
    /// frame loop logged `a line arrived twice` at debug and dropped it.
    /// Every word an agent said, for the life of the connection, filed
    /// under "we already had this". The distinction the statement now
    /// draws is between *the session is not this organisation's* and
    /// *the line is already in it*, which are two different answers that
    /// used to be one.
    #[tokio::test]
    async fn a_line_written_into_the_organisation_next_door_is_not_mistaken_for_a_replay() {
        let (db, _owner) = Db::open_for_test_owned().await.unwrap();
        let (their_org, next_door) = a_machine_next_door(&db, ft_core::SshKey::Default).await;
        let theirs = a_session_next_door(&db, &their_org, &next_door).await;
        let installation = db.org().await.unwrap();

        let refused = db
            .record_agent_line(&theirs, 1, "the agent said something")
            .await
            .expect_err("a line the policy hid was reported as one we already had");

        let said = format!("{refused:#}");
        assert!(
            said.contains(theirs.as_str()),
            "the message does not name the session: {said}"
        );
        assert!(
            said.contains(&installation),
            "the message does not name the organisation it acted in: {said}"
        );

        let rows: i64 =
            sqlx::query_scalar("SELECT count(*) FROM agent_lines WHERE session_id = $1")
                .bind(theirs.as_str())
                .fetch_one(&db.pool().unguarded())
                .await
                .unwrap();
        assert_eq!(
            rows, 0,
            "refused is not the same as nothing landed, and something landed"
        );
    }

    /// The control, and the half that stops the guard above crying wolf:
    /// **a line this organisation already has is still a quiet `false`.**
    ///
    /// If this went red, the guard would fire on every reconnect of every
    /// worker in the product — which is the state in which somebody deletes
    /// it, and the loud case goes with it.
    #[tokio::test]
    async fn a_line_the_organisation_already_has_is_still_a_quiet_replay() {
        let (db, owner) = Db::open_for_test_owned().await.unwrap();
        let here = db.ensure_test_host("fire-here", &owner).await.unwrap();
        let mine = ft_core::SessionId::new();
        db.insert_session(
            &mine,
            &here.id,
            &owner,
            None,
            "My work",
            "my work",
            None,
            None,
            "ClaudeCode",
            ft_core::session::WorkspaceSize::Medium,
            ft_core::Share::Equal,
            &[],
            None,
        )
        .await
        .unwrap();

        assert!(
            db.record_agent_line(&mine, 1, "the agent said something")
                .await
                .expect("a session's own organisation can write its own transcript"),
            "the first write of a line is a new line"
        );
        assert!(
            !db.record_agent_line(&mine, 1, "the agent said something")
                .await
                .expect("a replayed line is ordinary and must not be an error"),
            "the same line again is a replay, which the caller reads as \
             'do not announce this twice' and not as a failure"
        );
    }

    /// **An event in the wrong organisation already cannot be written, and
    /// that is why `record_event` is not guarded.**
    ///
    /// It is the one of the four that needs nothing added, and asserting
    /// that is the point: a guard here would have to live beside a
    /// legitimate zero — `None` is a replay, which every reconnect produces
    /// — and it would never fire, because the statement cannot get that
    /// far. `write_event` derives `org_id` with a `COALESCE` over the host
    /// and the session, both read through the policy, so a handle keyed
    /// elsewhere resolves null; `org_isolation` declares no separate
    /// `WITH CHECK`, so Postgres applies its `USING` clause to the new row
    /// and refuses it outright.
    ///
    /// **Measured, because the first version of this test asserted the
    /// wrong mechanism.** It expected the `NOT NULL` on `events.org_id` to
    /// be what refused the row, which is what `write_event`'s own comment
    /// describes. The policy gets there first:
    ///
    ///   new row violates row-level security policy for table "events"
    ///
    /// Either would be loud, so the decision is unchanged — but the
    /// assertion names what actually happens, so that a build which drops
    /// the policy and keeps the column fails here rather than passing on a
    /// sentence that was never exercised.
    ///
    /// This test is what holds that claim. If somebody passes the
    /// organisation in rather than deriving it, this goes red and the
    /// "no guard needed" note on `record_event` stops being true.
    #[tokio::test]
    async fn an_event_recorded_in_the_wrong_organisation_cannot_be_written_at_all() {
        let (db, _owner) = Db::open_for_test_owned().await.unwrap();
        let (their_org, next_door) = a_machine_next_door(&db, ft_core::SshKey::Default).await;
        let theirs = a_session_next_door(&db, &their_org, &next_door).await;

        let refused = db
            .record_event(
                &next_door,
                1,
                &theirs,
                &ft_core::EventKind::StatusChanged {
                    status: ft_core::SessionStatus::Working,
                    note: None,
                },
                chrono::Utc::now(),
            )
            .await
            .expect_err(
                "an event for a session next door was accepted by a handle \
                 keyed to the installation",
            );

        // Named so a reader can tell this from a guard of ours: it is the
        // database refusing the row, not a `rows_affected` check.
        let said = format!("{refused:#}");
        assert!(
            said.contains("row-level security") && said.contains("events"),
            "the insert failed for some reason other than the organisation it \
             could not derive, so this test is no longer about that: {said}"
        );

        let rows: i64 = sqlx::query_scalar("SELECT count(*) FROM events WHERE session_id = $1")
            .bind(theirs.as_str())
            .fetch_one(&db.pool().unguarded())
            .await
            .unwrap();
        assert_eq!(rows, 0, "the event was refused and written anyway");
    }

    /// The control, and the legitimate zero: **a replayed event is `None`
    /// and is not an error.**
    ///
    /// A worker resends anything we might have missed, so this is the
    /// ordinary case on every reconnect in the product. It is the reason
    /// `record_event` could not simply be wrapped the way the host writes
    /// were.
    #[tokio::test]
    async fn an_event_the_organisation_already_has_is_a_quiet_replay() {
        let (db, owner) = Db::open_for_test_owned().await.unwrap();
        let here = db.ensure_test_host("fire-here", &owner).await.unwrap();
        let mine = ft_core::SessionId::new();
        db.insert_session(
            &mine,
            &here.id,
            &owner,
            None,
            "My work",
            "my work",
            None,
            None,
            "ClaudeCode",
            ft_core::session::WorkspaceSize::Medium,
            ft_core::Share::Equal,
            &[],
            None,
        )
        .await
        .unwrap();

        let kind = ft_core::EventKind::StatusChanged {
            status: ft_core::SessionStatus::Working,
            note: None,
        };
        let at = chrono::Utc::now();

        assert!(
            db.record_event(&here.id, 7, &mine, &kind, at)
                .await
                .expect("a session's own organisation can record its events")
                .is_some(),
            "the first event is a new row"
        );
        assert_eq!(
            db.record_event(&here.id, 7, &mine, &kind, at)
                .await
                .expect("a replayed event is ordinary and must not be an error"),
            None,
            "the same (host, seq) again is a replay, which the caller reads as \
             'do not announce this twice'"
        );
    }

    /// **A teardown owed next door is never handed to `mark_cleaned`
    /// here, which is why `mark_cleaned` is not guarded.**
    ///
    /// Its one caller in the product is the cleanup task `connect` spawns,
    /// and the list it walks comes from `Db::owed_cleanup_on` — a read on
    /// the same handle, with `org_id = $2` in it. A handle keyed to the
    /// wrong organisation gets an empty list and the loop body never runs,
    /// so a guard inside `mark_cleaned` would be a check on a path the
    /// failure cannot take: the recurring defect in this repository, added
    /// deliberately.
    ///
    /// Asserted rather than read off the source, because "the only caller"
    /// is a claim that goes stale.
    #[tokio::test]
    async fn a_teardown_owed_next_door_is_never_handed_to_mark_cleaned_here() {
        let (db, _owner) = Db::open_for_test_owned().await.unwrap();
        let (their_org, next_door) = a_machine_next_door(&db, ft_core::SshKey::Default).await;
        let theirs = a_session_next_door(&db, &their_org, &next_door).await;

        // A real debt, planted the way production makes one: removed here
        // while the machine was away.
        db.as_org(their_org.clone())
            .forget_session(&theirs)
            .await
            .expect("removing a session next door");
        assert_eq!(
            db.as_org(their_org)
                .owed_cleanup_on(&next_door)
                .await
                .expect("the debt next door"),
            vec![theirs.clone()],
            "there is no debt next door, so the assertion below is about an \
             empty table rather than about the organisation"
        );

        assert!(
            db.owed_cleanup_on(&next_door)
                .await
                .expect("asking is not an error")
                .is_empty(),
            "the installation's handle was handed a session next door to tear \
             down. `mark_cleaned` is reached only through this list, so if it \
             is ever non-empty across the boundary the guard this test excuses \
             has to be written"
        );
    }

    /// **And the legitimate zero that would make a guard there cry wolf:
    /// a teardown collected after the workspace is gone matches no row.**
    ///
    /// `reclaim` takes a workspace within the minute of its last session
    /// ending and takes the sessions with it; the debt in `owed_teardowns`
    /// outlives both on purpose, because a machine that was away may not
    /// answer again for days. So by the time the debt is collected the
    /// `UPDATE workspaces … WHERE id = (SELECT workspace_id FROM sessions
    /// …)` has nothing to find, and that is the designed path rather than
    /// an accident.
    #[tokio::test]
    async fn a_teardown_collected_after_the_workspace_is_gone_is_not_an_error() {
        let (db, owner) = Db::open_for_test_owned().await.unwrap();
        let here = db.ensure_test_host("fire-here", &owner).await.unwrap();
        let mine = ft_core::SessionId::new();
        db.insert_session(
            &mine,
            &here.id,
            &owner,
            None,
            "My work",
            "my work",
            None,
            None,
            "ClaudeCode",
            ft_core::session::WorkspaceSize::Medium,
            ft_core::Share::Equal,
            &[],
            None,
        )
        .await
        .unwrap();
        db.forget_session(&mine).await.unwrap();
        assert_eq!(
            db.owed_cleanup_on(&here.id).await.unwrap(),
            vec![mine.clone()],
            "nothing is owed, so what follows is not the case this describes"
        );

        // What `reclaim` does to a workspace whose work is over, and it
        // takes the session row with it.
        sqlx::query(
            "DELETE FROM workspaces WHERE id IN (SELECT workspace_id FROM sessions WHERE id = $1)",
        )
        .bind(mine.as_str())
        .execute(&db.pool().unguarded())
        .await
        .expect("reclaiming the workspace");
        let left: i64 = sqlx::query_scalar("SELECT count(*) FROM sessions WHERE id = $1")
            .bind(mine.as_str())
            .fetch_one(&db.pool().unguarded())
            .await
            .unwrap();
        assert_eq!(
            left, 0,
            "the session outlived its workspace, so this test is \
             not about a debt collected after a reclaim"
        );

        db.mark_cleaned(&mine).await.expect(
            "collecting a debt whose workspace has been reclaimed is \
                     the ordinary case and must not be an error",
        );
        assert!(
            db.owed_cleanup_on(&here.id).await.unwrap().is_empty(),
            "the debt was not cleared, so the machine will be told to tear the \
             same session down again"
        );
    }

    /// **And a self-hoster sees exactly what they saw before.**
    ///
    /// The standing constraint, asserted against every write above rather
    /// than argued. One organisation, one machine, one session: the
    /// installation's organisation and the machine's are the same value, so
    /// every guard added here has to come out a no-op — and the only way to
    /// know that is to drive all four on an installation that has never had
    /// a second organisation in it.
    #[tokio::test]
    async fn with_one_organisation_the_connection_path_writes_are_all_quiet() {
        let (db, owner) = Db::open_for_test_owned().await.unwrap();
        let only = db.ensure_test_host("fire-01", &owner).await.unwrap();
        let session = ft_core::SessionId::new();
        db.insert_session(
            &session,
            &only.id,
            &owner,
            None,
            "The only work",
            "the only work",
            None,
            None,
            "ClaudeCode",
            ft_core::session::WorkspaceSize::Medium,
            ft_core::Share::Equal,
            &[],
            None,
        )
        .await
        .unwrap();

        let orgs: i64 = sqlx::query_scalar("SELECT count(*) FROM organizations")
            .fetch_one(&db.pool().unguarded())
            .await
            .unwrap();
        assert_eq!(
            orgs, 1,
            "this installation has more than one organisation, which is the \
             state a self-hoster is never in and the one this test cannot run in"
        );

        db.record_presence(&only.id, &an_agent_was_found())
            .await
            .expect("recording what the machine reports");
        assert!(db
            .record_agent_line(&session, 1, "the agent said something")
            .await
            .expect("recording a line"));
        assert!(db
            .record_event(
                &only.id,
                1,
                &session,
                &ft_core::EventKind::StatusChanged {
                    status: ft_core::SessionStatus::Working,
                    note: None,
                },
                chrono::Utc::now(),
            )
            .await
            .expect("recording an event")
            .is_some());
        db.forget_session(&session).await.unwrap();
        db.mark_cleaned(&session)
            .await
            .expect("recording a teardown");
    }

    /// Ask until it answers or the patience runs out.
    ///
    /// A connection crosses two tasks — `supervise` returns when the first
    /// attempt has *reported*, and the handshake's writes land on the
    /// supervisor's own task — so the row is a moment behind the call.
    /// Bounded so a build where it never lands fails rather than hangs.
    async fn poll_until<T, F, Fut>(mut ask: F) -> Option<T>
    where
        F: FnMut() -> Fut,
        Fut: std::future::Future<Output = Option<T>>,
    {
        for _ in 0..100 {
            if let Some(got) = ask().await {
                return Some(got);
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        None
    }

    /// **And a self-hoster sees exactly what they saw before.**
    ///
    /// The standing constraint on this programme. One organisation, one
    /// machine, supervised — asserted rather than assumed, because the fix
    /// above changes which read start-up uses and which organisation's key
    /// it dials with, and both of those have to come out at the same value
    /// when there is only one organisation to come out at.
    #[tokio::test]
    async fn with_one_organisation_start_up_supervises_its_machine_as_before() {
        let (db, owner) = Db::open_for_test_owned().await.unwrap();
        let only = db.ensure_test_host("fire-01", &owner).await.unwrap();

        let home = tempfile::tempdir().unwrap();
        let installation = db.scoped().await.unwrap().org().clone();
        let (fleet, vault) = as_start_up_holds_it(&db, &installation);

        supervise_every_machine(&db, &fleet, &vault, home.path())
            .await
            .unwrap();

        assert!(fleet.is_supervised(&only.id).await);
        // And the organisation start-up would dial it as is the one it is
        // filed in, which on this installation is the installation's own.
        assert_eq!(
            org::of_host(db.pool(), only.id.as_str()).await.unwrap(),
            Some(installation)
        );
    }

    /// A machine is personal until it is shared, including the first one.
    #[tokio::test]
    async fn a_machine_is_filed_where_whoever_added_it_can_see_it() {
        let (db, owner) = Db::open_for_test_owned().await.unwrap();
        let host = db.ensure_test_host("build-box", &owner).await.unwrap();
        // An ltree label, so the name is slugged on the way in.
        assert_eq!(host.path.as_str(), "u/admin/build_box");
        assert_eq!(host.name, "build-box");
    }
}
