//! Who can sign in, and what being signed in consists of.
//!
//! One organisation and one administrator today. The shape is what matters:
//! every request resolves to a *user*, so the second of either is rows rather
//! than a redesign.
//!
//! **Passwords are argon2id.** Deliberately slow, with a random 16-byte salt
//! per password and the cost parameters encoded alongside it — which is what
//! lets those be raised later while every password already stored still
//! verifies under the parameters it was made with.
//!
//! **A signed-in browser is a row.** Not a self-contained token: signing out
//! has to actually end access, and "sign me out everywhere", which is what a
//! password change does, cannot be expressed by something the server does not
//! hold. What is stored is the hash of the token, never the token — anyone
//! with the value is the user, so the database keeps what lets it compare
//! rather than what lets it impersonate.

use anyhow::{bail, Context, Result};
use argon2::Argon2;
use ft_core::{OrgId, UserId};
use password_hash::{rand_core::OsRng, PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use serde::Serialize;
use sqlx::Row;
use utoipa::ToSchema;

/// How long a browser stays signed in without being used.
///
/// Long, because this is a tool someone leaves open for weeks, and short
/// enough that a laptop lost in a drawer eventually stops being a way in.
const SESSION_LIFETIME: chrono::Duration = chrono::Duration::days(30);

/// The minimum for a password somebody *chooses*.
///
/// Length only. Requiring a symbol and a digit produces `Passw0rd!` across a
/// whole company and nothing else.
///
/// Low on purpose. This is a tool people run for themselves, usually on a
/// machine only they can reach, and a rule that turns setting it up into an
/// argument is a rule that gets worked around. What actually keeps a Firetower
/// closed is that it is behind a proxy or on a private network, not the length
/// of this.
///
/// Deliberately not applied to the one seeded from the environment. That one is
/// temporary by construction, and enforcing it there meant a control plane that
/// would not start because of a short string in a file.
pub const MINIMUM_PASSWORD: usize = 5;

/// Someone who can sign in.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct User {
    pub id: UserId,
    /// The organisation this record was **read in** — the one the request was
    /// made in, not a property of the person.
    ///
    /// **Deprecated, and kept only because the API is additive-only.** It
    /// used to be `users.org_id`, the single organisation an account belonged
    /// to. A person can be in more than one, so "their organisation" is no
    /// longer a question with one answer, and this field answers a narrower
    /// one instead: a lookup that named an organisation answers with that
    /// one, and a lookup by id, by session or by password answers with the
    /// organisation the session is looking at.
    ///
    /// Read `Me.current` for which organisation a session is looking at, and
    /// `Me.organizations` for the ones a person belongs to.
    ///
    /// Deterministic. Where nothing named an organisation and no session is
    /// looking at one, it is the oldest of their memberships — the first
    /// entry of `Me.organizations`.
    #[serde(rename = "orgId")]
    pub viewed_in: OrgId,
    pub username: String,
    /// The label their own space is named with — the `kevin` in
    /// `u/kevin/ledger_rounding`.
    ///
    /// Sent because a client cannot otherwise tell whether a path it is looking
    /// at is *theirs*. "Is this mine" is the first half of "may I decide where
    /// this goes", and a client that has to guess gets it wrong in the generous
    /// direction: it offers a control that the server then refuses.
    ///
    /// Not the username. That is chosen by people and may yet become an email
    /// address; this is derived once and never changes, so renaming somebody
    /// never moves anything.
    pub slug: String,
    /// Where to write to them. Absent on accounts made before one was asked
    /// for, and never filled in with a guess: a placeholder address cannot be
    /// told apart from a real one that bounces.
    pub email: Option<String>,
    pub role: String,
    /// True while the password in use was chosen by somebody other than its
    /// owner: out of a file for the first administrator, and by an
    /// administrator for everybody invited or reset since.
    ///
    /// Until this clears the server refuses everything but replacing it,
    /// signing out, and the two reads the form for that is drawn from
    /// (`permitted_while_locked`, in `auth.rs`). The interface reads it to ask
    /// before anything else: in the desktop app and in a browser alike, `Gate`
    /// puts a "Choose your own password" form in front of every screen, which
    /// sends `POST /auth/password` with the temporary password and the new one.
    pub must_change_password: bool,
    /// Switched off by an administrator: cannot sign in, keeps what they made.
    #[serde(default)]
    pub disabled: bool,
    /// Whether this person has demonstrated that they can read mail sent to
    /// [`User::email`].
    ///
    /// False where there is no address at all, and false on every account on
    /// a deployment that has never sent a sign-in code — which is every
    /// deployment that has not configured one. It is not a quality of the
    /// account and nothing refuses anything on the strength of it today.
    ///
    /// **What it will be read for** is membership that follows an address:
    /// inviting `kevin@gmail.com` and having whoever signs in at that address
    /// see the organisation is only safe if the address was proven, because
    /// otherwise anybody could set theirs to somebody else's and inherit the
    /// invitation.
    ///
    /// Finishing `password+code` is what sets it — the code went to the
    /// address and came back — and **changing the address clears it**.
    /// `auth::policy::Way::proves_email` is the one place the list of ways
    /// that prove lives.
    #[serde(default)]
    pub email_proven: bool,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Organization {
    pub id: OrgId,
    pub name: String,
}

/// An organisation that has just been created, and how to get into it.
///
/// Returned by [`Accounts::create_organization`] and answered whole by
/// `POST /api/v1/organizations`. The password is in it because there is
/// nowhere else it can go: nothing emails a credential, for
/// `invitations`' reason, and this is the only moment it exists.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NewOrganization {
    pub organization: Organization,
    /// The only account in it, and an administrator of it.
    pub administrator: User,
    /// Their password, **said once**.
    ///
    /// Not stored anywhere readable and not repeated by any later request.
    /// Pass it on the way the one from `POST /api/v1/users` is passed on; the
    /// account has to replace it before it can do anything else, so whoever
    /// created the organisation is not left holding a working credential for
    /// it. `POST /api/v1/users/{id}/password` is how an account that has lost
    /// it gets another.
    pub password: String,
}

/// An organisation created for an account that **already existed**, and who
/// administers it.
///
/// Returned by [`Accounts::adopt_organization`] and answered whole by
/// `POST /api/v1/organizations/for-existing-account`.
///
/// ## Why this is a second type rather than an optional `password`
///
/// **Because the absence has to be in the type.** There is no password here
/// and there never can be: the account existed before the call and holds a
/// credential this deployment cannot read. A nullable field would say *there
/// may or may not be one*, which is false in both directions — it is never
/// present on this path and always present on the other.
///
/// It is also what `.github/scripts/additive-only.mjs` requires. Dropping
/// `password` from `NewOrganization`'s `required` list narrows a guarantee a
/// client is already reading, and that check exists because independent
/// release channels let a desktop copy and a control plane drift arbitrarily
/// far apart: there is no version window in which a client is known to have
/// caught up. So the promise is that nothing a client may already read is
/// taken away, and a new path with a new type keeps it.
///
/// ## What this type's absence of a password implies about the transaction
///
/// **Nothing is written to `users`.** Not the password, not
/// `must_change_password`, not `email`, not `disabled`. That is the security
/// property the shape is arranged around, and it is stronger than "role is
/// per-membership": the provisioning credential can create an organisation
/// and name its administrator, and it cannot alter the account's own row.
/// The transaction writes `organizations`, `principals` and `memberships`,
/// and the one column named below, which
/// `api::organizations::tests::adopting_writes_no_row_of_users` holds as
/// `before ⊆ after` over every row of every table.
///
/// **The one row it changes that already existed is a session of the
/// person's own, and only one that is looking at nothing.**
/// `user_sessions.current_org_id`, `WHERE user_id = $who AND current_org_id
/// IS NULL` — somebody who signed up, chose a password and belonged to
/// nothing is placed in the organisation this call has just given them,
/// rather than left holding a list of one organisation in which every read
/// is refused. It cannot move a session that is looking at something, and it
/// names no organisation but the one `OrgId::new()` minted here. Nothing
/// about `users` changes: the guarantee above is untouched by it, and the
/// test that pins the guarantee covers this statement too.
///
/// **The precise claim is about the row, not about the person, and an
/// independent review was right to make the distinction.** An earlier
/// version of this sentence said the credential *cannot reach into an account
/// that already exists*, which is true of the row and false of the account's
/// standing elsewhere: adoption leaves them in two organisations, and
/// [`Accounts::delete_user_in`] then refuses to remove them from **either**,
/// because it will not delete an account belonging to more than one. So an
/// adopted administrator cannot be offboarded until there is a way to leave
/// one organisation.
///
/// That lock is **not this endpoint's to own** — the same review established
/// it is already reachable on `main` by any organisation administrator
/// through `POST /api/v1/invitations` against any proven address, which is a
/// cheaper attacker than one holding the provisioning credential. This widens
/// an existing limitation rather than creating one, and the fix is the
/// *remove somebody from one organisation* ticket `docs/offboarding.md`
/// already names.
///
/// So every field of `administrator` below describes the account as it
/// already was, except `role` and `viewedIn`, which are about the new
/// membership. It is read back through [`Accounts::user_of`] rather than
/// constructed, so the response cannot claim a role that `memberships` does
/// not say.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AdoptedOrganization {
    pub organization: Organization,
    /// The account that now administers it, as it stands after the call.
    ///
    /// `role` is `admin` **in this organisation**, which is what
    /// `memberships` says and nothing more. Whatever they are in any other
    /// organisation is untouched — see
    /// `api::organizations::tests::adopting_somebody_changes_no_other_organisation`,
    /// which is the assertion that would catch a future change making role
    /// global again.
    pub administrator: User,
    /// Whether they had already proven they can read that address.
    ///
    /// **Repeated from `administrator.email_proven` on purpose**, because it
    /// is the one fact an operator automating this needs at the top level: an
    /// unproven address on a deployment configured for `password+code` is an
    /// administrator who cannot sign in yet. The other endpoint's answer is
    /// always `false` — it has just invented the address — so there was
    /// nothing to surface there.
    pub email_already_proven: bool,
}

/// What deleting an organisation destroyed that the schema could not, and
/// what it moved out of the way.
///
/// **Two numbers, and neither is a row count of the cascade.** Everything
/// that goes by cascade would be rows nobody asked about. These are the two
/// things this function does that a foreign key does not: the credentials no
/// key reaches, and the identities it writes into **another organisation** to
/// keep accounts alive. A write that reaches outside the organisation being
/// deleted and reports nothing is the shape this programme keeps finding, so
/// it is reported.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeletedOrganization {
    /// Secrets destroyed: git tokens, agent credentials, anything the vault
    /// held for this organisation.
    pub credentials: u64,
    /// Accounts whose identity this organisation held and which were moved to
    /// the installation's own organisation so that they survive it — each one
    /// a person who can still sign in and is now in no organisation.
    pub identities_kept: u64,
}

/// An organisation somebody belongs to, and what they are in it.
///
/// An [`Organization`] with the one fact that is about the *pair* rather than
/// about the organisation: the role. It is a separate type for that reason —
/// `Organization` is also the installation's and the one a session is looking
/// at, where "your role in it" is either unasked or a different question.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Membership {
    pub id: OrgId,
    pub name: String,
    /// `admin` or `member`, **in this organisation**.
    ///
    /// Read from `memberships.role` and not from `users.role`. The two are
    /// mirrored today by `20261208120100_memberships_mirrored.sql`'s trigger
    /// and they answer different questions: `users.role` is one scalar for a
    /// person, which has nowhere to put the second answer when somebody runs
    /// one organisation and is an ordinary member of another. M3b drops it.
    pub role: String,
}

/// Everything account-shaped, over the control plane's pool.
#[derive(Clone)]
pub struct Accounts {
    pool: crate::db::Pool,
}

impl Accounts {
    pub fn new(pool: crate::db::Pool) -> Self {
        Self { pool }
    }

    /// The same reads and writes, keyed to an organisation somebody has
    /// resolved.
    ///
    /// There is no [`crate::org::Home`] here — every org-bearing statement in
    /// this module either takes an organisation or decides by a path whose
    /// slugs are an organisation's. What moves is the **pool key**, which is
    /// what the row-level-security policies are set from: without it a
    /// statement with no filter in it, run for somebody acting in B, is held
    /// to the installation's A and hands back A's rows.
    ///
    /// Reached through [`crate::AppState::acting_in`]. Taking an
    /// [`crate::org::Org`] is the whole of the check: it has no public
    /// constructor.
    pub fn as_org(&self, org: &crate::org::Org) -> Self {
        Self {
            pool: self.pool.as_org(org.as_str()),
        }
    }

    /// The pool these statements run through, for the one test that has to
    /// ask what a careless statement would see.
    ///
    /// `isolation::resolution::an_unfiltered_read_through_a_handlers_state_sees_one_organisation`
    /// is the caller. It reaches the handle rather than a method here on
    /// purpose: what it is about is the **key** on the handle, which is what
    /// the row-level-security policies are set from, and every method here
    /// would answer it with its own `WHERE` clause instead.
    #[cfg(test)]
    pub(crate) fn pool(&self) -> &crate::db::Pool {
        &self.pool
    }

    /// The pool, **keyed to the organisation a request resolved**.
    ///
    /// **This is the half of M3 that is not a `WHERE` clause**, and slice D
    /// wrote down what happens without it: `db::pool::Key::Installation`
    /// decides which organisation the row-level-security policies are set to,
    /// so a statement filtered on organisation B running through a handle
    /// that resolved the installation's A gets the policy set to A. It does
    /// not leak — the filter and the policy intersect to nothing — but it
    /// does return an empty answer to a request that was entitled to rows,
    /// which is a switcher that reports a move no query honours.
    ///
    /// So every method here that is handed an organisation runs through this
    /// rather than through `self.pool`, and the filter and the policy follow
    /// the same resolved answer by construction. It is `crate::org::Scoped`,
    /// which is the convention `docs/org-scoping.md` asks for and which these
    /// methods were not using: they bound the id and reached for the pool.
    fn acting_in(&self, org: &crate::org::Org) -> crate::org::Scoped {
        crate::org::Scoped::new(&self.pool, org.clone())
    }

    // ── setting up ─────────────────────────────────────────────────────
    //
    // Two questions, which were one `SELECT EXISTS (SELECT 1 FROM users)`
    // while a deployment held one organisation. They stopped having the same
    // answer the moment it can hold two, so they are two calls with two
    // names — choosing wrongly is then visible on the line rather than in a
    // table nobody looked at.

    /// Whether *this organisation* has anybody who can sign in.
    ///
    /// Per organisation, because that is what "set up" means for one: a
    /// second organisation with no users of its own has not been set up,
    /// however many the first one has. Unfiltered, this answered "somebody,
    /// somewhere on this deployment" — which is a real question, and
    /// [`Self::deployment_claimed`] is where it went.
    ///
    /// Nothing in the control plane asks this yet. The one place that asks
    /// this family of question, `ensure_admin` at start-up, needs the
    /// deployment-wide answer and says why below. This is the half that
    /// becomes load-bearing the day a second organisation can be created,
    /// and it is separate now so that nobody reaches for the deployment-wide
    /// one by accident and gets "set up" for an organisation with nobody in
    /// it.
    pub async fn any_user(&self, org: &crate::org::Org) -> Result<bool> {
        // `memberships` rather than `users.org_id`: "who is in this
        // organisation" is the membership table's question after M3, and
        // `users` stops carrying an organisation at all.
        let row = sqlx::query(
            "SELECT EXISTS (SELECT 1 FROM memberships m WHERE m.org_id = $1) AS present",
        )
        .bind(org.as_str())
        .fetch_one(self.acting_in(org).pool())
        .await
        .context("looking for a user")?;
        Ok(row.get::<bool, _>("present"))
    }

    /// Whether this person is already in this organisation.
    ///
    /// Asked before an invitation is written, so that re-inviting somebody
    /// who is already here is a sentence rather than a second row that can
    /// never complete.
    ///
    /// On the guarded, scoped path, which is the ordinary one: `memberships`
    /// carries `org_id` and its policy, the handle is keyed to the
    /// organisation the request resolved, and the `WHERE` says the same
    /// thing. No opt-out, because this is not a question about a person
    /// across organisations — it is a question about *this* organisation,
    /// asked by somebody acting in it.
    pub async fn is_member(&self, org: &crate::org::Org, who: &UserId) -> Result<bool> {
        let row = sqlx::query(
            "SELECT EXISTS (SELECT 1 FROM memberships m \
               WHERE m.user_id = $1 AND m.org_id = $2) AS present",
        )
        .bind(who.as_str())
        .bind(org.as_str())
        .fetch_one(self.acting_in(org).pool())
        .await
        .context("looking for a membership")?;
        Ok(row.get::<bool, _>("present"))
    }

    /// Whether anybody at all has claimed this deployment.
    ///
    /// **Deliberately not per organisation**, and [`Self::create_first_admin`]
    /// is the reason: it refuses once a user exists *anywhere*, so whoever
    /// decides whether to call it has to ask the same question it asks. A
    /// caller asking the narrower one would find nobody in its organisation,
    /// go to create the first administrator, and be refused — a control plane
    /// that will not start, in the gap between two checks that disagreed.
    ///
    /// Its caller is `ensure_admin`, which seeds the first administrator from
    /// `ADMIN_USERNAME`/`ADMIN_INITIAL_PASSWORD` before the listener binds.
    /// There is nothing to scope it to in any case: the organisation does not
    /// exist until the call this is deciding about makes one.
    pub async fn deployment_claimed(&self) -> Result<bool> {
        // `unguarded`, for the reason above: the question is about the
        // deployment, and the whole point is that it must agree with what
        // `create_first_admin` asks. On the default path it would answer
        // "nobody in *this* organisation", the caller would go and create a
        // first administrator, and `create_first_admin` would refuse —
        // a control plane that will not start, in the gap between two checks
        // that disagreed.
        let row = sqlx::query("SELECT EXISTS (SELECT 1 FROM users) AS present")
            .fetch_one(&self.pool.unguarded())
            .await
            .context("looking for a user")?;
        Ok(row.get::<bool, _>("present"))
    }

    /// The organisation, if setting up has finished.
    pub async fn organization(&self) -> Result<Option<Organization>> {
        // `named_at`, not merely the row: the installation is bound to its
        // organization from the first boot, because a host coming up has to
        // know which one it belongs to. Being *named* is the separate event,
        // and it is what "set up" means.
        // `unguarded` for `Db::ping`'s reason: this is asked before setting
        // up has finished, when there is no organisation to hold it to and
        // the default path would refuse it. Neither table it reads carries an
        // `org_id`, so there is no policy for it to be outside of — what it
        // would be outside of is the resolution the guard needs first.
        let row = sqlx::query(
            "SELECT o.id, o.name FROM installation i JOIN organizations o ON o.id = i.org_id
             WHERE i.named_at IS NOT NULL",
        )
        .fetch_optional(&self.pool.unguarded())
        .await
        .context("reading the organisation")?;

        Ok(row.map(|r| Organization {
            id: OrgId::from_stored(r.get::<String, _>("id")),
            name: r.get("name"),
        }))
    }

    /// One organisation, by the [`Org`](crate::org::Org) a request resolved.
    ///
    /// **The request's, where [`Self::organization`] is the
    /// installation's**, and the two were the same answer until an
    /// organisation could be created. `/setup` is what needed telling apart:
    /// its `organization` is the name the client puts in *"<name> is set
    /// up"*, and answering with the installation's would show a second
    /// organisation's first administrator the name of the first one's — a
    /// wrong label, and a tenant's name where it has no business being.
    ///
    /// On the guarded, keyed path and with the id in the `WHERE`.
    /// `organizations` carries no `org_id` and therefore no policy — it is
    /// keyed by `id`, which `isolation::inventory` records — so what holds
    /// this to one organisation is the `Org`, which has no public
    /// constructor. There is nothing to filter and nothing a caller could
    /// name.
    pub async fn organization_of(&self, org: &crate::org::Org) -> Result<Option<Organization>> {
        let row = sqlx::query("SELECT id, name FROM organizations WHERE id = $1")
            .bind(org.as_str())
            .fetch_optional(self.acting_in(org).pool())
            .await
            .context("reading an organisation")?;
        Ok(row.map(|r| Organization {
            id: OrgId::from_stored(r.get::<String, _>("id")),
            name: r.get("name"),
        }))
    }

    /// Which Firetower this is, independent of any organisation it holds.
    ///
    /// The `installation` row's own id, minted once by
    /// `20261211120000_the_installation_has_an_identity.sql` and never
    /// derived from anything. It is what `/bootstrap` answers as
    /// `installationId`, and it is the identifier a client should file a
    /// token, a cache or a registry row under.
    ///
    /// **Not `org_id`.** That is what `/bootstrap` answers as `serverId`, and
    /// it is this installation's *organisation* — a value that answers
    /// "which Firetower is this" only while an installation has exactly one
    /// organisation to be confused with.
    ///
    /// `None` before `create_first_admin` has written the row, which is a
    /// first boot that has not finished.
    ///
    /// **`unguarded`, and it is on the list.** Three reasons, and the third
    /// is this query's alone:
    ///
    /// * `installation` is the one table the row-level-security policies
    ///   exclude by name — it is the row that *answers* which organisation
    ///   this is, so a policy requiring one to be resolved already would make
    ///   it unreadable and nothing could ever resolve one. There is no policy
    ///   here to be outside of; what this would be outside of is the
    ///   resolution the guard needs first. [`crate::org::of_installation`]
    ///   makes the argument in full, one row over.
    /// * Its only caller is `/bootstrap`, which is **unauthenticated**. No
    ///   principal, no session, and on a first boot no administrator either —
    ///   a guard that refuses what it cannot resolve would refuse every one
    ///   of those.
    /// * **No organisation could scope it.** The whole reason this column
    ///   exists is that a deployment's identity is not an organisation's, so
    ///   holding the read to an organisation would be the confusion it was
    ///   added to undo. That is the part `organization()` above cannot say
    ///   about itself.
    ///
    /// **A read, and only ever a read.** Nothing in this crate writes
    /// `installation_id`: it is minted by the column's own default when the
    /// row is inserted and backfilled once by the migration, so there is no
    /// endpoint through which one organisation could move what the deployment
    /// is called out from under another.
    pub async fn installation_id(&self) -> Result<Option<String>> {
        let row: Option<(String,)> = sqlx::query_as("SELECT installation_id FROM installation")
            .fetch_optional(&self.pool.unguarded())
            .await
            .context("reading which Firetower this is")?;
        Ok(row.map(|r| r.0))
    }

    /// Create the first administrator.
    ///
    /// The organisation comes with it, unnamed, because a user needs one to
    /// belong to and naming it is a question for whoever signs in. `installation`
    /// stays empty until they answer — that row is what "setting up is
    /// finished" means.
    ///
    /// Refuses if anyone already exists. Called once, at start-up, before the
    /// listener binds: there is deliberately no moment where this control plane
    /// is answering with no owner.
    pub async fn create_first_admin(&self, username: &str, password: &str) -> Result<User> {
        let username = username.trim();
        anyhow::ensure!(!username.is_empty(), "an administrator needs a username");
        anyhow::ensure!(!password.is_empty(), "an administrator needs a password");

        // No length required of this one, unlike a password somebody chooses.
        // It exists to be replaced — the account can do nothing else until it
        // is — and refusing to create it would mean refusing to start over a
        // value in a file, which helps nobody.

        // `unguarded`, and this is the one call where it is not a judgement
        // but an ordering fact: the organisation this transaction writes does
        // not exist until this transaction writes it, so there is nothing for
        // a policy to hold the inserts to and a `WITH CHECK` would refuse
        // every one of them. The pool's own answer is `unknown` here for the
        // same reason, so the guard would be off anyway — it is named rather
        // than relied on, because a window that closes by accident is not a
        // thing to build on.
        let pool = self.pool.unguarded();
        let mut tx = pool.begin().await?;

        // Inside the transaction, so two processes starting together cannot
        // both find nobody and both insert.
        //
        // **Deployment-wide, deliberately**, where everything else about a
        // user now filters by organisation. This is the gate that stops a
        // fresh install on a public address being claimed by whoever reaches
        // it first, and "first" is a property of the install, not of an
        // organisation — scoping it would make a second, unclaimed
        // organisation a second way in. It is also the question
        // [`Self::deployment_claimed`] asks on behalf of the caller, and the
        // two have to stay the same question or start-up fails between them.
        let taken: bool = sqlx::query("SELECT EXISTS (SELECT 1 FROM users) AS present")
            .fetch_one(&mut *tx)
            .await?
            .get("present");
        if taken {
            bail!("this Firetower already has a user");
        }

        let org_id = OrgId::new();
        sqlx::query("INSERT INTO organizations (id, name) VALUES ($1, $2)")
            .bind(org_id.as_str())
            // Replaced in the wizard. Not left empty, so an interface that
            // renders it before then has something to render.
            .bind("Firetower")
            .execute(&mut *tx)
            .await?;

        let id = UserId::new();

        // The identity first. `users.id` references `principals`, and the slug
        // every path of theirs begins with lives there — so it is written
        // before the account rather than patched onto it afterwards.
        let slug = crate::access::Access::provision_principal(
            tx.tx(),
            &org_id,
            crate::access::Whose::Person(&id),
            username,
        )
        .await?;

        sqlx::query(
            "INSERT INTO users (id, username, password_hash, must_change_password)
             VALUES ($1, $2, $3, TRUE)",
        )
        .bind(id.as_str())
        .bind(username)
        .bind(hash_password(password)?)
        .execute(&mut *tx)
        .await?;

        // **And the membership, which is what the account's organisation and
        // its role both are now.** Until M3b this row was written for us by
        // `ft_mirror_membership`, the trigger `20261208120100` put on `users`
        // so that the new shape was true of every row — including the raw
        // inserts the test suite is full of — while `users.org_id` was still
        // the truth. `20261213120000_the_mirror_comes_down.sql` takes it
        // away, so the two statements that make a person have to write it.
        //
        // `admin` is not a default here and must not become one: this is the
        // person who claimed the deployment, and the only account that gets
        // the role without anybody granting it.
        //
        // In the same transaction as the `users` row above, and that is the
        // trigger's own argument rather than a new one: a person who exists
        // with no membership is somebody who signs in successfully and can
        // see nothing, which is a support ticket that looks like a bug in the
        // product. A refused first boot is a clear failure that retries.
        sqlx::query("INSERT INTO memberships (user_id, org_id, role) VALUES ($1, $2, 'admin')")
            .bind(id.as_str())
            .bind(org_id.as_str())
            .execute(&mut *tx)
            .await?;

        // Bound to its organization now rather than at the end of the wizard.
        // A host registering itself at boot has to know which organization it
        // belongs to, and that happens long before anybody has named one.
        sqlx::query("INSERT INTO installation (org_id) VALUES ($1)")
            .bind(org_id.as_str())
            .execute(&mut *tx)
            .await?;

        // The team that is everybody and the directory they share, then this
        // person's own label. In the same transaction as the organisation
        // because an organisation without them cannot say "all of us" and has
        // nowhere to share anything — a first boot that got halfway would leave
        // a Firetower that looks set up and cannot share any work.
        crate::access::Access::provision_organization(tx.tx(), &org_id).await?;

        tx.commit().await?;

        Ok(User {
            id,
            viewed_in: org_id,
            username: username.to_string(),
            slug,
            // Made at first boot, before there is anybody to ask. They add one
            // on the People screen, where the prompt is waiting.
            email: None,
            role: "admin".into(),
            must_change_password: true,
            disabled: false,
            // No address, so nothing to have proven.
            email_proven: false,
        })
    }

    /// A **second** organisation, with its first administrator.
    ///
    /// [`Self::create_first_admin`] without the two things that are the
    /// *installation's* rather than an organisation's, and with one thing
    /// added. That is the whole of it, and reading the two side by side is
    /// the fastest way to see what an organisation is made of:
    ///
    /// | | `create_first_admin` | here |
    /// |---|---|---|
    /// | the gate | refuses once any user exists anywhere | refuses until one does |
    /// | `installation` | writes the row | **never touches it** |
    /// | the name | `"Firetower"`, replaced in the wizard | given, because there is no wizard to name it in |
    /// | an address | none, at first boot there is nobody to ask | **required** |
    ///
    /// **Who may call this is not decided here.** It is decided in
    /// [`crate::provisioning`], which holds the credential and the argument;
    /// this is the write, in the same place `create_first_admin` is, because
    /// `organizations` is this component's table. The split is
    /// `create_first_admin`'s own: that method checks nothing about its
    /// caller either, and `lib::ensure_admin` is what decides to call it.
    ///
    /// ## The gate is the mirror image of the one above, and that is not
    /// symmetry for its own sake
    ///
    /// `create_first_admin` refuses once anybody exists; this refuses until
    /// the `installation` row does. Leaving it out looks harmless and is the
    /// sharpest failure in this ticket: on a deployment whose first
    /// administrator has not been created yet, this would write an
    /// organisation and an account — and `deployment_claimed` would then
    /// answer `true` for ever, so `ensure_admin` would never create the first
    /// administrator and **`installation` would never be written at all**.
    /// `org::of_installation` fails without that row, which is every
    /// component's `org::Home`, so the product would come up and be unable to
    /// resolve an organisation for anything. One missing check, no error at
    /// the time, and a deployment that cannot be repaired through the
    /// product.
    ///
    /// It is unreachable through the server — `ensure_admin` claims the
    /// deployment before the listener binds — so it is a refusal with a
    /// sentence rather than an `expect`, for `delete_user_in`'s reason.
    ///
    /// ## One transaction, and what is deliberately outside it
    ///
    /// The organisation, the principal, the account, the membership, the
    /// everyone team and the shared directory are **one transaction**,
    /// because an organisation missing any of them is a shape production
    /// never has: `create_first_admin` writes all six together and
    /// `Access::provision_organization` says what the last two are for.
    ///
    /// The built-in skills and the default marketplace are *not* in it, and
    /// are the caller's — `api::organizations::create_organization` does them
    /// after the commit, best effort, exactly as `api::users::create_user`
    /// offers the built-ins after making somebody. They are reachable from
    /// GitHub and from a seeding sweep that runs at every boot, so a failure
    /// is a shelf that fills in a minute rather than an organisation that has
    /// to be created again.
    ///
    /// ## `unguarded`, and here it is load-bearing rather than argued
    ///
    /// Every statement below writes rows in an organisation that does not
    /// exist when the transaction opens. On the default path the handle
    /// resolves the *installation's* organisation, the `org_isolation`
    /// policies are set to it, and the `WITH CHECK` on `principals`,
    /// `memberships`, `teams`, `directories` and `grants` refuses every
    /// insert — not a narrower answer, a transaction that cannot commit. That
    /// is a stronger claim than `create_first_admin`'s, which runs when the
    /// pool can resolve nothing at all;
    /// `isolation::rls::creating_an_organisation_needs_the_guard_off` runs
    /// this through a guarded handle and holds it to failing, so the opt-out
    /// is pinned by something that breaks rather than only by the list.
    pub async fn create_organization(
        &self,
        name: &str,
        username: &str,
        email: &str,
    ) -> Result<NewOrganization> {
        use crate::provisioning::copy;

        let name = name.trim();
        anyhow::ensure!(!name.is_empty(), copy::NEEDS_A_NAME);
        anyhow::ensure!(name.chars().count() <= 80, copy::NAME_IS_TOO_LONG);

        let username = username.trim();
        anyhow::ensure!(!username.is_empty(), copy::NEEDS_A_USERNAME);
        anyhow::ensure!(username.chars().count() <= 64, "that username is too long");
        anyhow::ensure!(
            username
                .chars()
                .all(|c| c.is_alphanumeric() || matches!(c, '.' | '_' | '-' | '@')),
            "a username is letters, digits, and . _ - @"
        );

        // **Required**, unlike `create_first_admin`'s, and
        // `copy::NEEDS_AN_ADDRESS` carries the reason: an addressless account
        // cannot complete `password+code`, and `SignIn::would_not_prove`'s
        // documentation rests on `create_first_admin` being the only path
        // that can make one.
        anyhow::ensure!(!email.trim().is_empty(), copy::NEEDS_AN_ADDRESS);
        let email = check_address(email)?;

        let password = temporary_password();
        let id = UserId::new();
        let org_id = OrgId::new();

        // `unguarded` — see the doc comment, where it is the one thing about
        // this method that could not be anything else.
        let pool = self.pool.unguarded();
        let mut tx = pool.begin().await?;

        // Inside the transaction, so this cannot race the first boot that is
        // writing the row.
        let claimed: bool = sqlx::query("SELECT EXISTS (SELECT 1 FROM installation) AS present")
            .fetch_one(&mut *tx)
            .await?
            .get("present");
        if !claimed {
            bail!("{}", copy::NOT_SET_UP_YET);
        }

        sqlx::query("INSERT INTO organizations (id, name) VALUES ($1, $2)")
            .bind(org_id.as_str())
            .bind(name)
            .execute(&mut *tx)
            .await?;

        // The identity first, for `create_first_admin`'s reason: `users.id`
        // references `principals`, and the slug every path of theirs begins
        // with lives there.
        let slug = crate::access::Access::provision_principal(
            tx.tx(),
            &org_id,
            crate::access::Whose::Person(&id),
            username,
        )
        .await?;

        let done = sqlx::query(
            // `ON CONFLICT (username)` for `create_user`'s reason: a username
            // names a person on this installation, so the arbiter is the
            // global index and not a pair that no longer exists.
            "INSERT INTO users (id, username, email, password_hash, must_change_password)
             VALUES ($1, $2, $3, $4, TRUE)
             ON CONFLICT (username) DO NOTHING",
        )
        .bind(id.as_str())
        .bind(username)
        .bind(email)
        .bind(hash_password(&password)?)
        .execute(&mut *tx)
        .await;

        // **The address is the one that needs its own sentence** rather than
        // a translated database error. `users_by_email` is unique across the
        // installation, and this endpoint *mints* an administrator: it
        // creates an account and returns a temporary password said once, so
        // an address that is already somebody's has no account to make and no
        // password to say.
        //
        // **That is the reason, and it is not the one this used to give.**
        // Until step 2 of `docs/a-principal-per-membership.md` it said a
        // person holds exactly one `principals` row, so the first
        // administrator of a new organisation had to be a new person. A
        // person now holds one per organisation, and `api::invitations::invite`
        // took its matching refusal out — so the two paths no longer refuse
        // one limitation, and this one is about what the endpoint does.
        let done = match done {
            Err(e) if is_duplicate_email(&e) => bail!("{}", copy::ADDRESS_IS_TAKEN),
            other => other?,
        };
        if done.rows_affected() == 0 {
            bail!("there is already a user called {username}");
        }

        // `admin`, not a default and not a parameter. The only account in a
        // new organisation has to be able to administer it, or it is an
        // organisation nobody can add anybody to.
        sqlx::query("INSERT INTO memberships (user_id, org_id, role) VALUES ($1, $2, 'admin')")
            .bind(id.as_str())
            .bind(org_id.as_str())
            .execute(&mut *tx)
            .await?;

        // **Nothing writes `installation`.** That row is which organisation
        // *this Firetower* is, which `/bootstrap` answers as `serverId` and
        // which every component's `org::Home` resolves. A second organisation
        // moving it would repoint the whole deployment at a tenant that has
        // just been created.
        crate::access::Access::provision_organization(tx.tx(), &org_id).await?;

        tx.commit().await?;

        Ok(NewOrganization {
            organization: Organization {
                id: org_id.clone(),
                name: name.to_string(),
            },
            administrator: User {
                id,
                viewed_in: org_id,
                username: username.to_string(),
                slug,
                email: Some(email.to_string()),
                role: "admin".into(),
                // Said once, below, and replaced before this account can do
                // anything else — `create_user`'s terms. Whoever created the
                // organisation is not left holding a working credential for
                // it.
                must_change_password: true,
                disabled: false,
                // Somebody typed this address. Nobody at it has shown they
                // can read it.
                email_proven: false,
            },
            password,
        })
    }

    /// **Create an organisation for somebody who already has an account
    /// here**, and make them its administrator.
    ///
    /// The sibling of [`Self::create_organization`], which mints its
    /// administrator. That one refuses an address that already has an account
    /// because it has nothing to mint and no password to say; this one
    /// refuses an address that has *none*, so the two are exhaustive and
    /// unambiguous. Both are gated on the deployment's provisioning
    /// credential and neither is reachable without it.
    ///
    /// ## The security property, and why it is structural
    ///
    /// The requirement is that this must never become a way to gain or grant
    /// administration of an **existing** organisation. That is arranged
    /// rather than checked, and the arrangement is visible in the signature:
    ///
    /// **There is no organisation parameter.** `name` is a display name with
    /// no uniqueness constraint behind it, and `email` identifies a *person*.
    /// The organisation is [`OrgId::new`], minted below, so there is no input
    /// to this function that can name an organisation that already exists —
    /// not a slug, not an id, not a name that resolves to one. A caller who
    /// wants to escalate has nothing to put anywhere.
    ///
    /// **It writes no row of `users`.** The three statements are
    /// `organizations`, `principals` (through
    /// [`crate::access::Access::provision_principal`]) and `memberships`.
    /// Nothing updates the account's password, `must_change_password`,
    /// `email` or `disabled`. So the provisioning credential can create an
    /// organisation and name its administrator and cannot touch an account
    /// that exists — which is a stronger statement than "role is
    /// per-membership", and the one the response type's documentation rests
    /// on.
    ///
    /// **Role is per membership, and that is what makes the first two
    /// enough.** `20261213120200_users_carry_no_organisation.sql` dropped
    /// `users.role` and `users.org_id`; `memberships (user_id, org_id, role)`
    /// is where a role lives, so the `admin` written below is `admin` *in the
    /// organisation this call created* and says nothing about any other.
    /// `api::organizations::tests::adopting_somebody_changes_no_other_organisation`
    /// is the assertion that would go red if that stopped being true.
    ///
    /// ## Why `Whose::PersonAlsoIn`
    ///
    /// Their first principal already holds their account id as
    /// `principals.id`, which is a primary key, so a second one needs an id
    /// of its own. That variant mints it inside
    /// [`crate::access::Access::provision_principal_on`] so no caller picks
    /// it, and it is idempotent — a second call for an organisation they are
    /// already in answers with the slug they already have rather than
    /// writing a row `principals_person_per_org` would refuse. Here the
    /// organisation is always new, so the idempotence is a property rather
    /// than a path, and it is the reason this is `provision_principal` and
    /// not hand-written SQL.
    ///
    /// ## Whether they are told
    ///
    /// **They are not, in this release, and the place to do it is named.**
    /// Nothing is emailed: adding somebody to an organisation is not
    /// something the product notifies about anywhere else — an invitation is
    /// an offer the person accepts, and this is not an offer. Whether an
    /// adopted administrator should hear about it is a product question, and
    /// the shape here does not prejudge it: this method commits and returns,
    /// and the notification belongs beside
    /// `api::organizations::furnish` — after the commit, best effort, with
    /// the organisation and the person already in hand. Adding one is a call
    /// in that function and a `mail::copy` string, not a change to this
    /// transaction or to [`AdoptedOrganization`].
    ///
    /// `unguarded`, for [`Self::create_organization`]'s reason: the
    /// organisation does not exist when the transaction opens, so there is
    /// nothing to key a guarded handle to. The reads afterwards go through
    /// [`Self::user_of`], which keys itself to the organisation just written.
    pub async fn adopt_organization(&self, name: &str, email: &str) -> Result<AdoptedOrganization> {
        use crate::provisioning::copy;

        let name = name.trim();
        anyhow::ensure!(!name.is_empty(), copy::NEEDS_A_NAME);
        anyhow::ensure!(name.chars().count() <= 80, copy::NAME_IS_TOO_LONG);

        anyhow::ensure!(!email.trim().is_empty(), copy::NEEDS_AN_ADDRESS);
        // The same validator the other endpoint uses, so an address this one
        // accepts is one that one would have, and the pair cannot disagree
        // about what an address is.
        let email = check_address(email)?;

        let org_id = OrgId::new();

        // `unguarded` — see the doc comment.
        let pool = self.pool.unguarded();
        let mut tx = pool.begin().await?;

        // Inside the transaction, for `create_organization`'s reason: this
        // cannot race the first boot that is writing the row.
        let claimed: bool = sqlx::query("SELECT EXISTS (SELECT 1 FROM installation) AS present")
            .fetch_one(&mut *tx)
            .await?
            .get("present");
        if !claimed {
            bail!("{}", copy::NOT_SET_UP_YET);
        }

        // **The account, inside the transaction and under a row lock.**
        //
        // Inside the transaction was not enough and an independent review
        // proved it: `READ COMMITTED` lets a concurrent
        // `UPDATE users SET disabled = true` commit between this `SELECT`
        // and this transaction's own commit, so the review raced it and got
        // an organisation whose only administrator was switched off — the
        // dead tenant this check exists to prevent, created *by* the check
        // passing. A statement being in the transaction says when it runs,
        // not that what it read is still true.
        //
        // **`FOR SHARE`, not `FOR UPDATE`.** The lock has to block a writer
        // and nothing else: this call reads one `users` row and writes none,
        // which is the guarantee [`AdoptedOrganization`] documents, so
        // claiming an exclusive lock would assert an intent to write that
        // does not exist and would needlessly serialise two adoptions of
        // different people. A share lock is a read — it takes no row
        // version, so the whole-database diff that pins the no-write
        // guarantee is unaffected.
        //
        // The precedent is `Self::set_role` and `Self::delete_user_in`,
        // which take the row lock in the same transaction as the decision
        // that rests on it. Their mode is `FOR UPDATE OF u` because both go
        // on to write the row; this is the read-only half of the same idea.
        //
        // `lower(email)` matches `Self::account_at` and
        // `users_by_email`, so the address that identifies somebody here is
        // the same address that is unique there.
        let found = sqlx::query(
            "SELECT id, username, disabled FROM users WHERE lower(email) = lower($1) FOR SHARE",
        )
        .bind(email)
        .fetch_optional(&mut *tx)
        .await
        .context("looking for the account at that address")?;
        let Some(found) = found else {
            bail!("{}", copy::NO_ACCOUNT_AT_THAT_ADDRESS);
        };
        if found.get::<bool, _>("disabled") {
            bail!("{}", copy::ACCOUNT_IS_DISABLED);
        }
        let who = UserId::from_stored(found.get::<String, _>("id"));
        let username: String = found.get("username");

        sqlx::query("INSERT INTO organizations (id, name) VALUES ($1, $2)")
            .bind(org_id.as_str())
            .bind(name)
            .execute(&mut *tx)
            .await?;

        // The identity before the membership, which is `invitations::seat`'s
        // order and now the product's rule: a membership whose organisation
        // the person has no principal in resolves to no row in
        // `user_row_by_id`, so `auth::admit` would refuse them outright
        // rather than show them an empty organisation.
        //
        // The name is their existing username, read above. Nothing here
        // invents one, and nothing changes the one they have.
        crate::access::Access::provision_principal(
            tx.tx(),
            &org_id,
            crate::access::Whose::PersonAlsoIn(&who),
            &username,
        )
        .await
        .context("writing the identity the new organisation needs")?;

        // `admin`, not a default and not a parameter, for
        // `create_organization`'s reason: the only account in a new
        // organisation has to be able to administer it.
        //
        // **`ON CONFLICT` is deliberately absent.** `org_id` was minted in
        // this function, so a conflict on `(user_id, org_id)` is impossible —
        // and if one ever happened it would mean the id was not new, which is
        // the one thing this endpoint's safety rests on. Let it raise.
        sqlx::query("INSERT INTO memberships (user_id, org_id, role) VALUES ($1, $2, 'admin')")
            .bind(who.as_str())
            .bind(org_id.as_str())
            .execute(&mut *tx)
            .await?;

        // **A session that is looking at nothing now looks at this.**
        //
        // Without it this function stops one row short: `choose_first_password`
        // opens the session with no organisation, because at that moment the
        // person belongs to none — and this is the call that gives them one.
        // What they got instead was `organizations: [theirs]`, `current: null`,
        // which the client draws, because the list is not empty, and in which
        // every read is refused. A working-looking application that refuses
        // everything is a worse failure than an error screen.
        //
        // **In this transaction, not after it.** A crash between two of them
        // is the bug again, and the person would have to sign in a second
        // time to get out of it.
        //
        // **`current_org_id IS NULL` is the whole of what bounds this**, and
        // it is why a statement here is not the general-purpose session
        // writer that the three in this file are. Those three are `this
        // person signed in` and `this person moved`; nothing before this
        // wrote the column on somebody else's behalf. This one cannot move a
        // session that is looking at something — not to the organisation it
        // just made, not anywhere — so what it says is only *a session
        // looking at nothing, for somebody who has just been given their
        // first organisation, now looks at that one*. Delete the guard and
        // `api::organizations::tests::adopting_writes_no_row_of_users` goes
        // red, because its fixture is somebody whose session is already
        // somewhere.
        //
        // Keyed by `user_id` and not by a token: this call holds no session
        // and the person may have several, on as many devices as they left
        // signed in before they went to pay. Every one of them is looking at
        // nothing and every one of them is stuck.
        //
        // **After the `users` row lock, not before**, which is the order
        // [`Self::set_password`] and [`Self::set_disabled`] take: both write
        // `users` and then `user_sessions`. Two transactions that take the
        // same two tables in the same order cannot deadlock on them, and
        // taking the sessions first here would be the one caller that
        // inverted it.
        //
        // Rejected, and recorded so they are not re-proposed: the client
        // noticing and calling `switchTo`, which changes a shipped path for
        // self-hosters and cannot tell a session from a trusted proxy; and
        // `session_holder` falling back to a home organisation, which is one
        // line in the admit path of every request from everybody.
        sqlx::query(
            "UPDATE user_sessions SET current_org_id = $2
              WHERE user_id = $1 AND current_org_id IS NULL",
        )
        .bind(who.as_str())
        .bind(org_id.as_str())
        .execute(&mut *tx)
        .await
        .context("placing the account's open sessions in the new organisation")?;

        // **Nothing writes `installation`**, for `create_organization`'s
        // reason: that row is which organisation *this Firetower* is, and a
        // second organisation moving it would repoint the deployment at a
        // tenant that has just been created.
        crate::access::Access::provision_organization(tx.tx(), &org_id).await?;

        tx.commit().await?;

        // **Read back rather than constructed.** Every other field of this
        // response is a fact about an account this call did not write, so
        // building a `User` by hand here would be this function asserting
        // things it did not do. `user_of` joins `principals` on
        // `(user_id, org_id)` and resolves the role out of `memberships`, so
        // what comes back is what the database says.
        let org = crate::org::Org::resolved(org_id.as_str());
        let administrator = self
            .user_of(&org, &who)
            .await?
            .context("the organisation was created but its administrator does not read back")?;

        Ok(AdoptedOrganization {
            organization: Organization {
                id: org_id,
                name: name.to_string(),
            },
            email_already_proven: administrator.email_proven,
            administrator,
        })
    }

    // ── the organisation, and who is in it ─────────────────────────────

    /// Rename the organisation. Setting up is not involved: that was `finish_setup`, once.
    ///
    /// Takes an [`Org`](crate::org::Org) rather than an id: it is a write
    /// about one organisation, and the type is what says the request was
    /// entitled to act in it. M3.
    pub async fn rename_organization(
        &self,
        org: &crate::org::Org,
        name: &str,
    ) -> Result<Organization> {
        let name = name.trim();
        anyhow::ensure!(!name.is_empty(), "an organisation needs a name");
        anyhow::ensure!(name.chars().count() <= 80, "that name is too long");
        sqlx::query("UPDATE organizations SET name = $1 WHERE id = $2")
            .bind(name)
            .bind(org.as_str())
            .execute(self.acting_in(org).pool())
            .await?;
        Ok(Organization {
            id: OrgId::from_stored(org.as_str().to_string()),
            name: name.to_string(),
        })
    }

    /// Delete the organisation and everything filed under it.
    ///
    /// ## What goes, and it is almost all the schema's doing
    ///
    /// Thirty-eight tables reference `organizations(id)` with `on delete
    /// cascade`, and the transitive closure of that is fifty-five tables that
    /// lose rows — every workspace, session, transcript, agent, project,
    /// skill, repository, host, membership and invitation the organisation
    /// had. So the delete is mostly already written, in the schema, and this
    /// function exists for the two parts that are not.
    ///
    /// **The vault, which no foreign key reaches.** `secrets` and
    /// `secret_access` carry an `org_id` and nothing else: no foreign key to
    /// `organizations`, nothing tying their lifetime to that row.
    /// `20261202140000_vault_per_org.sql` says so in its own words, having
    /// been bitten by it. So deleting the organisation and stopping there
    /// leaves every git token and agent credential it held sitting in the
    /// table — readable by nothing, because every read of the vault is `where
    /// org_id = $1` and the organisation has gone, and removable by nothing,
    /// because no screen can name an organisation that does not exist. A
    /// credential nobody can reach is still a credential nobody can rotate.
    /// [`Self::delete_user_in`] makes the same argument one scope down and
    /// deletes the same two tables for it.
    ///
    /// **And a refusal.** The installation's own organisation is refused
    /// here, not only at the route: `installation.org_id` is itself `on
    /// delete cascade`, so deleting that organisation takes the
    /// `installation` row with it and the control plane comes back up with
    /// nothing to be. That is a refusal a route can be added around, so it is
    /// a refusal in the one function that does the deleting.
    ///
    /// ## What survives, deliberately
    ///
    /// **Accounts.** `users` carries no organisation and nothing cascades
    /// into it; a membership goes and the person stays. That is right for
    /// somebody in two organisations and it is right for somebody in one: an
    /// account with no organisation is a state this product already has a
    /// screen for, and destroying a colleague's login because an
    /// administrator deleted a workspace is not a thing an administrator
    /// asked for.
    ///
    /// **And the identity each account is referenced by**, which is the part
    /// that is not the schema's doing. `users.id references principals(id)`,
    /// and `principals` cascades, so an organisation holding somebody's first
    /// principal could not be deleted at all. That principal is **moved to
    /// the installation's own organisation** rather than deleted — the place
    /// a signup's identity already lives, and the only one an account with no
    /// membership can sign in from. The statement below has the whole of why.
    ///
    /// **Open sessions**, whose `current_org_id` is `on delete set null`
    /// rather than cascade. Somebody signed in stays signed in and is no
    /// longer anywhere, which is the same state a new account is in.
    ///
    /// **`blobs`.** Content-addressed and shared between organisations;
    /// `skill_files` references it with no cascade. Nothing here may remove a
    /// blob another organisation's skill is still pointing at.
    ///
    /// ## Unguarded, and the reason is the delete itself
    ///
    /// `secrets` carries a row-level-security policy, so a scoped connection
    /// deleting from it is filtered by the organisation the pool is keyed to.
    /// That is the right default everywhere else and it is actively dangerous
    /// here: a key that did not match would make `DELETE FROM secrets` remove
    /// **nothing**, report success, and leave the credentials behind — and
    /// there is no read that could detect it, because the verifying `SELECT`
    /// is filtered by the same policy. A destructive statement that can
    /// silently affect no rows is the shape this programme keeps finding.
    ///
    /// So this is the deployment's statement rather than a tenant's, in the
    /// second of the three shapes [`crate::db::Pool::unguarded`] admits. Every
    /// statement names the organisation explicitly, the organisation was
    /// proved by the caller before this was reached, and the count below is
    /// what makes a wrong id an error instead of a quiet success.
    pub async fn delete_organization(&self, org: &crate::org::Org) -> Result<DeletedOrganization> {
        let pool = self.pool.unguarded();
        let mut tx = pool.begin().await?;

        // **Read inside the transaction**, so that nothing can repoint the
        // installation between the check and the delete.
        let here: Option<String> = sqlx::query_scalar("SELECT org_id FROM installation FOR SHARE")
            .fetch_optional(&mut **tx.tx())
            .await
            .context("reading which organisation this Firetower is")?;
        if here.as_deref() == Some(org.as_str()) {
            bail!(
                "{} is the organisation this Firetower runs as, and deleting \
                 it would delete the installation",
                org.as_str()
            );
        }

        // Before the organisation, because afterwards there is no row to
        // name and `secrets.org_id` has no foreign key to tell anybody.
        let credentials = sqlx::query("DELETE FROM secrets WHERE org_id = $1")
            .bind(org.as_str())
            .execute(&mut **tx.tx())
            .await
            .context("removing the organisation's credentials")?
            .rows_affected();

        // The log of who opened which credential. It goes with the
        // credentials it is about: keeping it would be keeping a record of
        // reads against secrets that no longer exist, filed under an
        // organisation that no longer exists.
        sqlx::query("DELETE FROM secret_access WHERE org_id = $1")
            .bind(org.as_str())
            .execute(&mut **tx.tx())
            .await
            .context("removing the organisation's credential history")?;

        // **The access rules, which cascade in the wrong order to survive
        // this on their own.** `grants.directory_id` cascades from
        // `directories`, so the organisation's grants do go — but
        // `grants.subject_id` and `grants.granted_by` reference
        // `principals(id)` with **no** action, and `principals` cascades from
        // `organizations` too. Postgres has no obligation to empty
        // `directories` before `principals`, and when it does not, the delete
        // fails on `grants_subject_id_fkey` and the organisation cannot be
        // deleted at all. Found by
        // `api::selling::tests::an_organisation_still_renting_machines_is_not_deleted`,
        // which deletes one for real.
        //
        // `delete_user_in` has the same two foreign keys in view and says "a
        // principal is never deleted". That was true of deleting a *user* and
        // it is not true here: this is the one operation that removes a
        // principal, so the grants naming it have to go first.
        //
        // **By directory, which is the organisation a grant belongs to.** Not
        // by subject: a grant on another organisation's directory naming a
        // principal here would be a cross-organisation access rule, nothing
        // in this product creates one, and deleting somebody else's access
        // rule to make this statement succeed is a worse answer than failing
        // loudly.
        sqlx::query(
            "DELETE FROM grants WHERE directory_id IN \
               (SELECT id FROM directories WHERE org_id = $1)",
        )
        .bind(org.as_str())
        .execute(&mut **tx.tx())
        .await
        .context("removing the organisation's access rules")?;

        // **The team structure, which holds the only `on delete restrict` in
        // the schema.** `team_positions.role_id references roles(id) on
        // delete restrict`, written by
        // `20261121120000_agent_teams.sql` so that *"a profile a team uses
        // cannot be deleted out from under it without somebody reading a
        // sentence first"*. That is right about deleting a profile and it is
        // not a rule about deleting the organisation both of them are in:
        // `roles` cascades from `organizations`, `restrict` is checked at
        // once rather than at the end of the statement, and the cascade
        // reaches `roles` while the positions naming them are still here. So
        // an organisation that has put a profile in a team cannot be deleted
        // at all — measured, and it is the second thing this delete stopped
        // on after the first was fixed.
        //
        // **By team, which is the organisation a position belongs to**, for
        // the reason the `grants` statement above gives: a position in
        // another organisation's team naming a profile here would be a
        // cross-organisation structure, nothing in this product creates one,
        // and deleting somebody else's team to make this statement succeed is
        // a worse answer than failing loudly.
        sqlx::query(
            "DELETE FROM team_positions WHERE team_id IN \
               (SELECT id FROM agent_teams WHERE org_id = $1)",
        )
        .bind(org.as_str())
        .execute(&mut **tx.tx())
        .await
        .context("removing the organisation's team structure")?;

        // ── the identity that has to outlive the organisation ─────────────
        //
        // **`users.id references principals(id)`**, with no action, written
        // by `20260929120000_people_teams_and_paths.sql` when a person had
        // exactly one principal and deliberately kept by
        // `20261215120000_a_principal_is_a_membership.sql`. `principals.org_id`
        // cascades from `organizations`. So deleting an organisation that
        // holds somebody's **first** principal — the one whose id *is* their
        // account id, which `Whose::Person` writes and which
        // `create_organization` gives the administrator of every organisation
        // it mints — takes the row a `users` row references, and the delete
        // is refused:
        //
        //   update or delete on table "principals" violates foreign key
        //   constraint "users_are_principals" on table "users"
        //
        // That is what the first organisation deleted in production stopped
        // on, after its subscription had been ended and refunded.
        //
        // **The constraint is not the defect and nothing here touches it.**
        // It survived `20261213120200_users_carry_no_organisation.sql`
        // removing `users.org_id`, so what it now means is *the first
        // principal ever minted for this account still exists* — and the
        // owner's ruling is that the account survives: *"the user should
        // survive and then could create a new organization later"*. Making
        // it cascade, or deleting the organisation's `users` rows, would
        // delete a person because one of their organisations went, which is
        // the harm the rule exists to prevent. Deleting the organisation's
        // `principals` rows first does not work either — measured; the
        // constraint needs the row to *exist*, not to be unreferenced, so it
        // refuses identically.
        //
        // **So the identity moves rather than going.** It goes to the
        // installation's own organisation, which is not an invented state:
        // it is exactly where `create_signup_user` and `create_invited_user`
        // already file the identity of an account that is in no
        // organisation, and — the half that matters more than the constraint
        // — the only organisation `user_row_by_id` looks in for somebody with
        // no membership, which it reaches through `org::at_home` answering
        // `None`. An account whose identity were filed anywhere else would
        // keep its `users` row and be unable to sign in at all. After this
        // the account reads back exactly as a fresh signup does: a sign-in
        // that works, no membership, and `Gate`'s no-organisation door,
        // which is where a new organisation is created.
        //
        // **The slug carries the account id**, because the destination has
        // its own `(org_id, slug)` uniqueness and the name this principal
        // took in the organisation being deleted may be taken there.
        // `Access::register`'s own last candidate is `{base}_{id}`, free
        // *"unless the same id is written twice"*, and this is that
        // argument reused rather than a second numbering policy. The slug is
        // not read for an account with no membership — no People pane, no
        // grants, no team — so a placeholder name costs nothing.
        //
        // **A person with a further membership is unaffected.** Their
        // principal in *this* organisation has a minted id (`PersonAlsoIn`),
        // nothing references it, and it cascades away with everything else;
        // their principal in the other organisation, their membership and
        // their row are all untouched.
        //
        // **Nothing happens on an installation that has no organisation of
        // its own.** There is then nowhere to file an identity, this route
        // cannot be reached — `api::selling` resolves the installation
        // before it gets here — and an anchor would refuse loudly rather
        // than be moved somewhere invented.
        let identities_kept = if let Some(here) = here.as_deref() {
            sqlx::query(
                "UPDATE principals SET org_id = $2, slug = slug || '_' || id \
                  WHERE org_id = $1 \
                    AND EXISTS (SELECT 1 FROM users u WHERE u.id = principals.id)",
            )
            .bind(org.as_str())
            .bind(here)
            // **A unique violation here is the one shape this cannot
            // resolve**: the account already holds an identity in the
            // installation's own organisation, so
            // `principals_person_per_org` refuses a second one and there is
            // no other organisation to move to. It needs somebody to decide
            // which of the two identities is the person's, so it refuses
            // with nothing half-done rather than guessing.
            .execute(&mut **tx.tx())
            .await
            .context(
                "moving the identities this organisation holds to the \
                 installation's own organisation, so the accounts survive it",
            )?
            .rows_affected()
        } else {
            0
        };

        // And the row the other thirty-eight tables hang off.
        let gone = sqlx::query("DELETE FROM organizations WHERE id = $1")
            .bind(org.as_str())
            .execute(&mut **tx.tx())
            .await
            .context("deleting the organisation")?
            .rows_affected();

        // **A delete that removed no organisation is an error.** Without
        // this, an id that names nothing commits a transaction that did
        // nothing and answers success, and the caller reports an
        // organisation destroyed that never existed. `administered` has
        // already shown the caller is in this one, so reaching here with no
        // row means something removed it in between.
        anyhow::ensure!(
            gone == 1,
            "deleting {} removed {gone} organisations",
            org.as_str()
        );

        tx.commit().await?;
        Ok(DeletedOrganization {
            credentials,
            identities_kept,
        })
    }

    /// Everyone in the organisation, administrators first, then by name.
    pub async fn users_of(&self, org: &crate::org::Org) -> Result<Vec<User>> {
        let viewed_in = OrgId::from_stored(org.as_str().to_string());
        // `ORDER BY` repeats the subquery rather than naming the output
        // column: PostgreSQL resolves a bare output name in `ORDER BY`, but
        // `role` inside an expression is an *input* column, and after M3b
        // `users` has none — so `(role = 'admin')` would not be a weaker sort,
        // it would fail to plan.
        let rows = sqlx::query(&format!(
            "SELECT u.*, p.slug, {role} AS role \
               FROM users u JOIN principals p ON p.user_id = u.id AND p.org_id = $1 WHERE {member} \
              ORDER BY ({role} = 'admin') DESC, lower(u.username)",
            role = role_in(1),
            member = member_of(1),
        ))
        .bind(org.as_str())
        .fetch_all(self.acting_in(org).pool())
        .await?;
        Ok(rows
            .into_iter()
            .map(|r| user_from_row(r, &viewed_in))
            .collect())
    }

    /// How many administrators could still sign in **in this organisation**,
    /// for the checks below.
    ///
    /// `m.role`, not `u.role`, and M3b is where that stops being a spelling
    /// change. "The last administrator" was a question about the deployment
    /// while a role was one scalar on an account; it is a question about *an
    /// organisation* now that somebody can run one and be an ordinary member
    /// of another. An organisation nobody can administer is the locked room
    /// this count exists to prevent, and it is locked per organisation.
    ///
    /// `NOT u.disabled` stays on `users`: being switched off is a fact about
    /// the account, not about one membership, and it is what stops a dormant
    /// administrator counting as cover for the last live one.
    async fn active_admins(tx: &mut sqlx::PgConnection, org: &crate::org::Org) -> Result<i64> {
        Ok(sqlx::query(&format!(
            "SELECT count(*) AS n FROM users u WHERE {role} = 'admin' AND NOT u.disabled",
            role = role_in(1),
        ))
        .bind(org.as_str())
        .fetch_one(tx)
        .await?
        .get("n"))
    }

    /// A new member or administrator, with a password made here and said
    /// once. They have to replace it the first time they sign in, so the
    /// administrator who passed it on is not left holding a working one.
    pub async fn create_user(
        &self,
        org: &crate::org::Org,
        username: &str,
        email: &str,
        role: &str,
        allowance: crate::billing::seats::Allowance,
    ) -> Result<(User, String)> {
        let username = username.trim();
        anyhow::ensure!(!username.is_empty(), "a user needs a username");
        anyhow::ensure!(username.chars().count() <= 64, "that username is too long");
        anyhow::ensure!(
            username
                .chars()
                .all(|c| c.is_alphanumeric() || matches!(c, '.' | '_' | '-' | '@')),
            "a username is letters, digits, and . _ - @"
        );
        anyhow::ensure!(
            matches!(role, "admin" | "member"),
            "a role is admin or member"
        );

        let email = check_address(email)?;
        let password = temporary_password();
        let id = UserId::new();

        // One transaction for the account and the label its paths are built
        // from. Separately, a failure between them leaves somebody who can sign
        // in and whose own space is named after their id — and nothing would
        // ever retry it.
        let acting = self.acting_in(org);
        let mut tx = acting.pool().begin().await?;

        // ── The seat, taken before the membership that holds it ───────────
        //
        // **The same check and the same sentence as inviting**, because it is
        // the same act with the same cost: this door is how somebody is added
        // on a Firetower that cannot send email, and it ends in a membership
        // either way. `billing::seats::take` is the one definition of
        // `held` on this side, so the two doors cannot come to disagree about
        // what a full organisation is.
        //
        // Inside this transaction, like the invitation's, so the count and
        // the write are one unit rather than a read followed by a hope.
        // `Allowance::Unlimited` returns before the lock, so a self-hosted
        // installation pays nothing for this.
        crate::billing::seats::take(&mut tx, org, email, allowance).await?;

        let in_org = OrgId::from_stored(org.as_str().to_string());
        let slug = crate::access::Access::provision_principal(
            tx.tx(),
            &in_org,
            crate::access::Whose::Person(&id),
            username,
        )
        .await?;

        let done = sqlx::query(
            // `ON CONFLICT (username)`, not `(org_id, username)`: a username
            // names a person on this installation now rather than a person in
            // an organisation, and `20261209120600_a_username_is_a_persons.sql`
            // took the pair constraint away. The arbiter has to name a unique
            // index that exists — a stale `(org_id, username)` here would not
            // be a weaker check, it would raise
            // `there is no unique or exclusion constraint matching the ON
            // CONFLICT specification` on every account ever created.
            "INSERT INTO users (id, username, email, password_hash, must_change_password)
             VALUES ($1, $2, $3, $4, TRUE)
             ON CONFLICT (username) DO NOTHING",
        )
        .bind(id.as_str())
        .bind(username)
        .bind(email)
        .bind(hash_password(&password)?)
        .execute(&mut *tx)
        .await;

        // Two ways to already exist, and they are different sentences. The
        // username collision is the `DO NOTHING` above; the address is a unique
        // index, and a database error nobody translates reads as "that didn't
        // work" to the person who typed it.
        let done = match done {
            Err(e) if is_duplicate_email(&e) => {
                bail!("{email} is already somebody's")
            }
            other => other?,
        };
        if done.rows_affected() == 0 {
            bail!("there is already a user called {username}");
        }

        // **Which organisation they are in, and what they are in it.** Until
        // M3b both were columns on the row above and `ft_mirror_membership`
        // copied them here; `20261213120000_the_mirror_comes_down.sql` takes
        // the trigger away, so this is the statement that places them.
        //
        // In the same transaction, for the reason the trigger's own file
        // gives: a person with no membership signs in successfully and can
        // see nothing. It is also why this is after the `rows_affected`
        // check — a username collision must not leave a membership naming
        // somebody else's account.
        //
        // No `ON CONFLICT`. The `users` insert above has just proved this id
        // is new, so the pair cannot already exist, and an arm here would be
        // a branch no test could reach.
        sqlx::query("INSERT INTO memberships (user_id, org_id, role) VALUES ($1, $2, $3)")
            .bind(id.as_str())
            .bind(org.as_str())
            .bind(role)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;

        Ok((
            User {
                id,
                viewed_in: in_org,
                username: username.to_string(),
                slug,
                email: Some(email.to_string()),
                role: role.to_string(),
                must_change_password: true,
                disabled: false,
                // An administrator typed this address. Nobody at it has done
                // anything to show they can read it, which is the whole of
                // what proven means — and `email_proven_at` has no default,
                // so the row agrees.
                email_proven: false,
            },
            password,
        ))
    }

    /// Give somebody an address, or change the one they have.
    ///
    /// The same checks `create_user` makes, because an address added later is
    /// the same thing as one added at the start. The only difference is that
    /// nobody was asked for it at the time.
    ///
    /// Guarded by organisation like every other write here keyed by id — see
    /// [`Self::set_role`] for why an unguessable id is not on its own enough.
    pub async fn set_email(&self, org: &crate::org::Org, id: &UserId, email: &str) -> Result<User> {
        let email = check_address(email)?;

        let viewed_in = OrgId::from_stored(org.as_str().to_string());
        // **`email_proven_at = NULL` in the same statement, and this is the
        // load-bearing half of the whole proven-address idea.**
        //
        // A proof is about an address, not about an account. Without this
        // line somebody proves `a@example.com` with a sign-in code, changes
        // their address to `b@example.com`, and carries the proof to an
        // address nobody has ever checked — which is exactly the attack the
        // column exists to prevent, performed through the product's own
        // account screen. An administrator setting somebody else's address
        // comes through here too, so it clears there as well.
        //
        // Unconditional rather than `WHERE email IS DISTINCT FROM $2`: saving
        // the same address again is a no-op worth nothing, and a condition
        // here would be one more thing that has to stay correct.
        let row = sqlx::query(&format!(
            "UPDATE users u SET email = $2, email_proven_at = NULL FROM principals p
              WHERE p.id = u.id AND u.id = $1 AND {member}
          RETURNING u.*, p.slug, {role} AS role",
            member = member_of(3),
            role = role_in(3),
        ))
        .bind(id.as_str())
        .bind(email)
        .bind(org.as_str())
        .fetch_optional(self.acting_in(org).pool())
        .await;
        match row {
            Err(e) if is_duplicate_email(&e) => bail!("{email} is already somebody's"),
            other => other?
                .map(|r| user_from_row(r, &viewed_in))
                .context("there is nobody here with that id"),
        }
    }

    /// Record that this person has demonstrated they can read mail sent to
    /// the address on their account.
    ///
    /// **Only ever called in the same request that consumed a sign-in code.**
    /// The code went to `users.email` and came back, which is a
    /// demonstration of control over that mailbox and the only one this build
    /// can make. Google will be the second, with somebody else doing the
    /// asking — `auth::policy::Way::proves_email` is where that list lives.
    ///
    /// **The address is bound into the statement rather than taken off the
    /// row**, and that is not defensive tidiness. The code was sent to a
    /// particular address; between the sending and the answering somebody can
    /// change it, through `PUT /auth/email` on a session they already have or
    /// through an administrator's `PATCH /users/{id}`. Stamping `now()`
    /// against whatever the column holds at the moment the code comes back
    /// would file a proof of the *old* address against the *new* one, which
    /// is the exact carry-over `set_email` clearing the column exists to
    /// prevent, arriving through a race instead of an edit.
    ///
    /// So it proves the address it was given or it proves nothing, and
    /// nothing is the right answer: the code was for an address that is no
    /// longer this person's. `false` means the session still opens — they got
    /// the password right and read the code — and the new address is
    /// unproven, which it is.
    ///
    /// **Not filtered by organisation.** `users.id` is a ULID, so there is
    /// nothing to filter away, and the id here came from a challenge this
    /// process minted for a password it checked rather than from anything a
    /// caller sent. The sign-in path has no organisation yet in any case: it
    /// names a person, and `authenticate_person` is argued at length for the
    /// same reason.
    pub async fn prove_email(&self, id: &UserId, address: &str) -> Result<Proven> {
        // **Unguarded, and M4 is what made it so.** The statement below never
        // needed the guard — `users` left the perimeter in M3b and this is a
        // write keyed by a ULID — and what does need it off is
        // `invitations::complete_for` in the same transaction: an invitation
        // waiting next door is in an organisation this connection is not set
        // to, so the `org_isolation` policy on `invitations` would hide it
        // and the one on `memberships` would refuse the row that answers it.
        // That is the fourth shape in `docs/org-scoping.md` — a question
        // about a person, filtered here by an address a code has just
        // reached — and `complete_for`'s own documentation argues it in full.
        //
        // **One transaction, because the two halves cannot be allowed to
        // disagree.** An address proven with the invitations left outstanding
        // is somebody who has done everything asked of them and joined
        // nothing, and nothing would retry it: the proof is recorded, so the
        // moment that triggers completion has gone. The reverse — a
        // membership written against an address that did not prove — is the
        // safety property this whole module exists for.
        let plain = self.pool.unguarded();
        let mut tx = plain.begin().await?;
        let proven = prove_email_in(&mut tx, id, address).await?;
        tx.commit().await?;
        Ok(proven)
    }

    /// The first password an account has ever had, chosen by the person it
    /// belongs to — and the proof of their address in the same transaction.
    ///
    /// **The last step of [`crate::auth::policy::Way::CodeThenPassword`],
    /// and the only statement in the crate that writes a password without
    /// one being presented first.** What stands in its place is a code that
    /// reached the mailbox on the account and came back, which
    /// `api::auth::answer_first_code` has already consumed by the time this
    /// is called.
    ///
    /// ## What the `WHERE` clause is for, one term at a time
    ///
    /// ```text
    /// NOT has_had_a_password   the door. Never *has no password now*
    /// disabled IS NOT TRUE     offboarding that landed mid-walk
    /// lower(email) = lower($)  the address the code was sent to
    /// ```
    ///
    /// **The first term is the security property of the whole feature, and
    /// it is here as well as in the database because of *when* it is
    /// asked.** The trigger and the check constraint in
    /// `20261217120000_a_password_once_set_is_never_unset.sql` make it
    /// impossible for a row to hold a password with the door open; this
    /// makes it impossible for two things walking at once to both get
    /// through. An administrator resetting a password while somebody is
    /// reading their code, or the same code answered twice from two
    /// browsers, resolves here, in one statement, under the row lock —
    /// rather than in a read followed by a write with a gap in between.
    ///
    /// **The third term is `prove_email`'s argument, applied one step
    /// earlier.** The authority for writing this password is control of a
    /// mailbox at a particular address. If that is no longer the address on
    /// the account — an administrator changed it in the ten minutes since —
    /// then the proof is of somebody else's mailbox and nothing should
    /// happen. Answering [`FirstPassword::NotTheirs`] is the right answer to
    /// a question that has stopped making sense.
    ///
    /// ## One transaction, for `prove_email`'s reason
    ///
    /// The password, the proof and the memberships any invitation was
    /// waiting to give them are one act. Half of it is somebody who has done
    /// everything asked and joined nothing, with nothing left to retry it.
    ///
    /// **No session is opened here.** `api::auth::choose_first_password`
    /// does that after the commit, through `open_session` like every other
    /// way in, so that signing somebody in is one thing in one place. If the
    /// process dies in between, they have a password and they sign in with
    /// it.
    ///
    /// Unguarded, exactly as [`Self::prove_email`] is and for its reason:
    /// `complete_for` runs in this transaction and has to see invitations
    /// from organisations this connection is not set to.
    pub async fn set_first_password(
        &self,
        id: &UserId,
        address: &str,
        password: &str,
    ) -> Result<FirstPassword> {
        check_password(password)?;
        let hash = hash_password(password)?;

        let plain = self.pool.unguarded();
        let mut tx = plain.begin().await?;
        let done = sqlx::query(
            "UPDATE users
                SET password_hash = $1, must_change_password = FALSE
              WHERE id = $2
                AND NOT has_had_a_password
                AND disabled IS NOT TRUE
                AND lower(email) = lower($3)",
        )
        .bind(&hash)
        .bind(id.as_str())
        .bind(address.trim())
        .execute(&mut *tx)
        .await
        .context("writing a first password")?;

        if done.rows_affected() != 1 {
            // Nothing was written, so there is nothing to roll back; the
            // rollback is said out loud rather than left to the drop.
            tx.rollback().await?;
            return Ok(FirstPassword::NotTheirs);
        }

        // The same proof the code step of `password+code` records, in the
        // same transaction as the password rather than before it: an address
        // proven for an account that then failed to take a password is a
        // membership written for somebody who still cannot get in.
        let proven = prove_email_in(&mut tx, id, address).await?;
        tx.commit().await?;

        // `prove_email_in` matched the same address the `UPDATE` above
        // already matched, inside one transaction, so this cannot be false.
        // It is checked rather than assumed because the alternative is a
        // session that opens on an unproven address with nothing saying so.
        anyhow::ensure!(
            proven.proven,
            "a first password was written and the address it was proved \
             against did not match. Nothing is proven and nothing has joined."
        );

        Ok(FirstPassword::Chosen {
            joined: proven.joined,
        })
    }

    /// The account at this address, if there is one.
    ///
    /// **Not filtered by organisation, and there is none to filter by.**
    /// `users` carries no `org_id` after M3b and `users_by_email` is unique
    /// across the installation, so an address names at most one account on
    /// this deployment — the same claim `authenticate_person` rests on, asked
    /// of the other globally unique column.
    ///
    /// On the guarded path regardless: `users` has no policy for this to be
    /// outside of, and the organisation the handle resolved is not used.
    pub async fn account_at(&self, email: &str) -> Result<Option<crate::invitations::Account>> {
        let row = sqlx::query(
            "SELECT id, username, email_proven_at FROM users WHERE lower(email) = lower($1)",
        )
        .bind(email.trim())
        .fetch_optional(&self.pool)
        .await
        .context("looking for an account at that address")?;
        Ok(row.map(|r| crate::invitations::Account {
            id: r.get::<String, _>("id"),
            username: r.get("username"),
            email_proven: r
                .get::<Option<chrono::DateTime<chrono::Utc>>, _>("email_proven_at")
                .is_some(),
            made_now: false,
        }))
    }

    /// The account at this address that has **never had a password**, if
    /// there is one.
    ///
    /// **The one read that decides who may walk
    /// [`crate::auth::policy::Way::CodeThenPassword`].** Three terms, and
    /// each closes a different thing:
    ///
    /// ```text
    /// lower(email) = lower($1)   an address, matched the way every other
    ///                            statement here matches one
    /// NOT has_had_a_password     the door. `users_by_email` is unique
    ///                            across the installation, so this is one
    ///                            account or none
    /// disabled IS NOT TRUE       somebody switched off between being
    ///                            invited and finding the message
    /// ```
    ///
    /// **`NOT has_had_a_password` rather than `password_hash IS NULL`**, and
    /// the difference is the whole ticket. The second is *has no password
    /// right now*, which an administrator can put an account back into; the
    /// first is *has never had one*, which is a one-way fact with a trigger
    /// behind it. `20261217120000_a_password_once_set_is_never_unset.sql`
    /// argues it in full.
    ///
    /// **`None` is not a refusal the caller may describe.** An address with
    /// no account, an address on an account with a password, and an account
    /// that has been switched off are one answer here deliberately, and
    /// `api::auth::first_signin` answers all three the same way it answers
    /// an address it *did* find — otherwise this endpoint tells anybody who
    /// can reach the port which addresses have been invited.
    ///
    /// Not filtered by organisation, for [`Self::account_at`]'s reason:
    /// `users` carries none, the address is unique across the installation,
    /// and the sign-in path has no organisation resolved yet.
    pub async fn account_without_a_password_at(
        &self,
        email: &str,
    ) -> Result<Option<(UserId, String)>> {
        let row = sqlx::query(
            "SELECT id, email FROM users
              WHERE lower(email) = lower($1)
                AND NOT has_had_a_password
                AND disabled IS NOT TRUE",
        )
        .bind(email.trim())
        .fetch_optional(&self.pool)
        .await
        .context("looking for an account that has never had a password")?;
        Ok(row.map(|r| {
            (
                UserId::from_stored(r.get::<String, _>("id")),
                r.get::<String, _>("email"),
            )
        }))
    }

    /// The account at this address that an emailed code may sign in, if
    /// there is one.
    ///
    /// **[`Self::account_without_a_password_at`] with the password term
    /// taken out, and that one term is the whole difference between the two
    /// ways.** `code+password` is for an account that has never had a
    /// password; [`crate::auth::policy::Way::Code`] is for anybody. Two
    /// terms are left and each closes something:
    ///
    /// ```text
    /// lower(email) = lower($1)   an address, matched the way every other
    ///                            statement here matches one
    /// disabled IS NOT TRUE       an account somebody switched off is not
    ///                            one a code may open
    /// ```
    ///
    /// **A separate statement rather than a flag on the other one.** They
    /// are read by two doors with two different arguments behind them, and
    /// a boolean parameter is how `NOT has_had_a_password` comes to be
    /// dropped from the first door by somebody editing the second.
    ///
    /// **`None` is not a refusal the caller may describe**, which is this
    /// door's version of the rule on the statement above: an address with
    /// no account and an account that has been switched off are one answer,
    /// and `api::auth::code_signin` answers both exactly as it answers an
    /// address it did find.
    ///
    /// Not filtered by organisation, for [`Self::account_at`]'s reason.
    pub async fn account_a_code_may_sign_in(
        &self,
        email: &str,
    ) -> Result<Option<(UserId, String)>> {
        let row = sqlx::query(
            "SELECT id, email FROM users
              WHERE lower(email) = lower($1)
                AND disabled IS NOT TRUE",
        )
        .bind(email.trim())
        .fetch_optional(&self.pool)
        .await
        .context("looking for an account a code could sign in")?;
        Ok(row.map(|r| {
            (
                UserId::from_stored(r.get::<String, _>("id")),
                r.get::<String, _>("email"),
            )
        }))
    }

    /// An account for somebody who has been invited, with **no membership**.
    ///
    /// [`Self::create_user`] with one statement left out, and that statement
    /// is the whole point: an invitation may not grant membership until the
    /// address is proven, so the account exists and belongs to nothing until
    /// `invitations::complete_for` says otherwise. They can sign in; every
    /// request is then refused at `api::access::acting_in` for want of an
    /// organisation, which is the same state `api::auth::login` already logs
    /// and the right one to be in while an offer is outstanding.
    ///
    /// **The principal is provisioned in the inviting organisation**, because
    /// every path and access-control key in the product is built from
    /// `principals.slug` and a person with no principal can be filed nowhere.
    /// `20261208120000_memberships.sql` named this as the seam M4 has to
    /// close, and **step 2 closed it**:
    /// `20261215120000_a_principal_is_a_membership.sql` gave `principals` a
    /// `user_id` and a partial unique index on `(user_id, org_id)`, so a
    /// person holds one principal per organisation rather than one in total.
    /// `invitations::seat` mints the second, and `api::invitations::invite`'s
    /// refusal is gone.
    ///
    /// `Self::create_organization` still refuses an address that already has
    /// an account, and that is no longer the mirror image of anything: it
    /// refuses because it *mints* an administrator and says a password once,
    /// which is a fact about that endpoint rather than about what a person
    /// may be.
    ///
    /// **And no password at all, which is the change this release makes.**
    /// It used to mint a temporary one and hand it to the administrator who
    /// invited them, to be passed on by hand — a credential relayed through
    /// a chat message, and a password somebody else knew before its owner
    /// had changed it. The account is now created with a null
    /// `password_hash` and `has_had_a_password` false, which is the one
    /// state `Way::CodeThenPassword` will open for: they type their address,
    /// read a code out of their own mailbox and choose their own password.
    ///
    /// **Minting one anyway and merely not returning it would be worse than
    /// doing nothing**, and it is the mistake to watch for in review. The
    /// trigger on `users` sets `has_had_a_password` on any write of a hash,
    /// so a password nobody is ever told shuts the only door this account
    /// has — the feature would be inert, and inert in a way that looks like
    /// it works.
    /// `api::invitations::tests::an_invited_person_gets_in_with_no_credential_through_anybody_else`
    /// is the end-to-end claim that would fail.
    ///
    /// `must_change_password` is `FALSE` rather than `TRUE`: it is the lock
    /// on a credential *somebody else chose*, and nobody has chosen one.
    /// The first password this account has is its own.
    ///
    /// **An administrator still has a way to hand one over**, deliberately
    /// left alone: `POST /api/v1/users/{id}/password` resets it, which
    /// writes a hash, which sets `has_had_a_password`, which shuts the
    /// code-first door for that account for good. That is the right trade —
    /// it is the remedy for a relay that is not delivering, and taking it is
    /// a decision an administrator makes once and cannot make by accident.
    pub async fn create_invited_user(
        &self,
        org: &crate::org::Org,
        email: &str,
        role: &str,
    ) -> Result<crate::invitations::Account> {
        let email = check_address(email)?;
        anyhow::ensure!(
            matches!(role, "admin" | "member"),
            "a role is admin or member"
        );
        let id = UserId::new();
        let in_org = OrgId::from_stored(org.as_str().to_string());

        // One transaction per attempt, so a username collision rolls the
        // principal back with it rather than leaving an identity filed under
        // a slug no account uses. `provision_principal` numbers a colliding
        // *slug* and cannot help with a colliding *username*, which is a
        // different index on a different table.
        //
        // **[`usernames_for`] ends in a name that cannot be taken**, so an
        // administrator inviting somebody is never told "no" by a name
        // space either. `create_signup_user` has the argument for why that
        // matters more there than here.
        for username in usernames_for(email, &id) {
            let acting = self.acting_in(org);
            let mut tx = acting.pool().begin().await?;
            crate::access::Access::provision_principal(
                tx.tx(),
                &in_org,
                crate::access::Whose::Person(&id),
                &username,
            )
            .await?;
            // **No `password_hash`, and `has_had_a_password` said out loud
            // rather than left to the column default.** The default is
            // `true` — the direction that shuts the door — precisely so that
            // a row nobody thought about cannot be walked into. This is the
            // one statement in the product that means the other thing, so it
            // is the one statement that names the column.
            let done = sqlx::query(
                "INSERT INTO users (id, username, email, must_change_password,
                                    has_had_a_password)
                 VALUES ($1, $2, $3, FALSE, FALSE)
                 ON CONFLICT (username) DO NOTHING",
            )
            .bind(id.as_str())
            .bind(&username)
            .bind(email)
            .execute(&mut *tx)
            .await;
            let done = match done {
                Err(e) if is_duplicate_email(&e) => bail!("{email} is already somebody's"),
                other => other?,
            };
            if done.rows_affected() == 0 {
                // Somebody else holds this username. Roll the principal back
                // and try the next number.
                tx.rollback().await?;
                continue;
            }
            tx.commit().await?;
            return Ok(crate::invitations::Account {
                id: id.as_str().to_string(),
                username,
                // An administrator typed this address and nobody at it has
                // done anything to show they can read it. `email_proven_at`
                // has no default, so the row agrees.
                email_proven: false,
                made_now: true,
            });
        }
        bail!("could not find a free username, including the one carrying the account's own id")
    }

    /// An account for a stranger who signed up, with **no membership**.
    ///
    /// [`Self::create_invited_user`] with the invitation taken away, which is
    /// a smaller difference than it sounds and a bigger one in one place.
    ///
    /// ## The organisation this writes an identity in, and why there has to
    /// be one
    ///
    /// **The ticket and the approved drawing both say this account has no
    /// principal anywhere. The schema does not allow that**, and the
    /// correction is here rather than in a comment on the ticket because it
    /// is the kind of thing the next reader will re-derive from a failed
    /// insert. `users_are_principals` is `users.id references
    /// principals(id)` — written by
    /// `20260929120000_people_teams_and_paths.sql` and deliberately kept by
    /// `20261215120000_a_principal_is_a_membership.sql`, whose own header
    /// records that dropping it "is the contract half and buys only
    /// uniformity; it is deliberately not in this release". `principals.org_id`
    /// is `not null`. So an account with no principal, and a principal with
    /// no organisation, are both unrepresentable today.
    ///
    /// **And it is not only the constraint.** [`Self::session_holder`] and
    /// [`Self::user_by_id`] resolve a person with no membership through
    /// `of_installation` and join `principals` on that organisation, so an
    /// account whose identity is filed anywhere else — or nowhere — is one
    /// `auth::admit` refuses outright. A signup that skipped this would hand
    /// somebody a session and then 401 every request they made with it.
    ///
    /// So the identity goes in **the installation's own organisation**,
    /// which is the same place `create_invited_user` puts an invited
    /// person's on every installation that has one organisation.
    ///
    /// **It is an identity, not a membership and not an entitlement.**
    /// Nothing is written to `memberships`, so:
    ///
    /// * `principal.org` resolves to `None` on every request they make, and
    ///   `api::access::acting_in` refuses it;
    /// * they are in nobody's People pane — `users_of` and `list_colleagues`
    ///   join on membership, not on the principal;
    /// * they hold no grants, and are on no team.
    ///
    /// What the row does is take a slug in that organisation's namespace and
    /// give `users.id` something to reference. When billing creates their
    /// organisation, `adopt_organization` mints them a *second* principal
    /// there through `Whose::PersonAlsoIn`, which is the one that carries
    /// everything they can do.
    ///
    /// ## And the rest, which is `create_invited_user`'s
    ///
    /// No `password_hash` and `has_had_a_password` false, which is the one
    /// state [`crate::auth::policy::Way::CodeThenPassword`] opens for.
    /// `must_change_password` false, because nobody else has chosen them a
    /// password — the first one this account holds is its own.
    ///
    /// **It does not say whether it made an account**, and that is a
    /// security property rather than a convenience. [`SignedUp`] carries no
    /// username and no address, so a caller holding the answer knows only
    /// which of two words came back — and `api::auth::signup`, the only
    /// caller, answers the same body, status and elapsed time for both.
    ///
    /// **Nothing is written for an address that already has an account.**
    /// Not a password, not a username, not `disabled`, not the address.
    /// `users_by_email` is unique across the installation and the insert
    /// collides on it, so the existing row is untouched by construction
    /// rather than by a check — which matters, because this is reached from
    /// an unauthenticated endpoint and the row it would otherwise be able to
    /// reach is somebody else's account.
    pub async fn create_signup_user(&self, email: &str) -> Result<SignedUp> {
        let email = check_address(email)?;
        let id = UserId::new();
        let org = self.org().await?;
        let in_org = OrgId::from_stored(org.as_str().to_string());

        // One transaction per attempt, for `create_invited_user`'s reason: a
        // username collision has to roll the principal back with it rather
        // than leave an identity filed under a slug no account uses.
        //
        // **A list with no reachable end, which is the fix for an oracle.**
        // This used to number twenty names derived from the address and give
        // up, and giving up was an answer this endpoint is not allowed to
        // give. [`usernames_for`] has the whole of why, and the numbers are
        // still there — what changed is what comes after them.
        for username in usernames_for(email, &id) {
            let acting = self.acting_in(&org);
            let mut tx = acting.pool().begin().await?;
            crate::access::Access::provision_principal(
                tx.tx(),
                &in_org,
                crate::access::Whose::Person(&id),
                &username,
            )
            .await?;
            // **`has_had_a_password` said out loud rather than left to the
            // column default**, for `create_invited_user`'s reason: the
            // default is `true`, the direction that shuts the door, so that
            // a row nobody thought about cannot be walked into. This is the
            // second statement in the product that means the other thing.
            let done = sqlx::query(
                "INSERT INTO users (id, username, email, must_change_password,
                                    has_had_a_password)
                 VALUES ($1, $2, $3, FALSE, FALSE)
                 ON CONFLICT (username) DO NOTHING",
            )
            .bind(id.as_str())
            .bind(&username)
            .bind(email)
            .execute(&mut *tx)
            .await;
            let done = match done {
                // **The address is somebody's already.** Not an error and
                // not a refusal — one of the two answers, said with no
                // detail attached. The transaction is rolled back, so the
                // principal this attempt wrote goes with it.
                Err(e) if is_duplicate_email(&e) => {
                    tx.rollback().await?;
                    return Ok(SignedUp::AlreadyAnAccount);
                }
                // Anything else is a database that is not answering. The
                // transaction rolls back when it drops, so the principal
                // this attempt wrote goes with it either way.
                other => other?,
            };
            if done.rows_affected() == 0 {
                // Somebody else holds this username. Roll the principal back
                // and try the next number.
                tx.rollback().await?;
                continue;
            }
            // **`DO NOTHING` rather than `DO UPDATE`, and the reason is
            // sharper than taste.** `username_for` derives the username from
            // the address, and `create_invited_user` already gives an invited
            // person their address as their username — so somebody signing up
            // at a colleague's address collides here as well as on
            // `users_by_email`. A `DO UPDATE` written to make this
            // "idempotent" would be an unauthenticated statement against a
            // real account's row.
            //
            // Measured, because the measurement is the interesting part: with
            // `ON CONFLICT (username) DO UPDATE SET password_hash = NULL`, the
            // commit below **fails anyway** — `provision_principal` has
            // written a principal whose `user_id` is this attempt's new id,
            // no `users` row carries that id, and
            // `principals_person_is_a_user` is `DEFERRABLE INITIALLY
            // DEFERRED`, so the cycle is checked at commit and refuses. The
            // account is safe by the schema rather than by this line.
            //
            // It is still written this way, and the note is here rather than
            // left out, because that defence is a side effect of a foreign
            // key added for another reason: it would stop holding the day
            // `users_are_principals` is dropped, which
            // `20261215120000_a_principal_is_a_membership.sql` already names
            // as a later step.
            // `api::auth::tests::signing_up_at_a_taken_address_changes_
            // nothing_that_was_there` is what holds the property itself.
            tx.commit().await?;
            return Ok(SignedUp::Created(crate::invitations::Account {
                id: id.as_str().to_string(),
                username,
                // Nobody at the address has shown they can read it yet. The
                // code they are about to be sent is what does that.
                email_proven: false,
                made_now: true,
            }));
        }
        // **Not reachable by any sequence of requests**, and it is an error
        // rather than an outcome for that reason. Both names above were
        // taken, and the second one holds an id minted a moment ago for a
        // row nobody else has written — so this is a database doing
        // something other than what it was asked, which is exactly the
        // address-independent, transient class `api::auth::signup`
        // deliberately swallows into the same answer as everything else.
        //
        // It names nothing the caller supplied. An error on this path
        // reaches `tracing::error!` in a handler whose standing claim is
        // that the address is never logged.
        bail!("no username was free for a signup, including the one carrying the account's own id")
    }

    /// How many accounts here have no email address.
    ///
    /// Asked before a policy is stored that would send everybody a code: an
    /// account with nowhere to send one cannot complete that way, and an
    /// administrator should hear the number before they find out one person
    /// at a time.
    ///
    /// **A warning and not a refusal**, except for the administrator making
    /// the change — `api::auth::change_sign_in_policy` is where that split
    /// lives. Refusing on a dormant account's behalf would make the change
    /// impossible to make on any installation that has one.
    ///
    /// Switched-off accounts are not counted: they cannot sign in by any
    /// route, so an address would not help them.
    ///
    /// **Deployment-wide and deliberately not scoped.** The question is
    /// about the door, which is the installation's — one `auth_policy` row
    /// lets everybody in — so narrowing it to the asker's organisation would
    /// undercount the people a change is about to affect. It is a count and
    /// no row leaves it. It is on the guarded path regardless: `users`
    /// carries `org_id` and a policy, so what this answers is the count in
    /// the organisation the handle resolved, which on every installation
    /// that exists is all of them. The day that stops being true this becomes
    /// a per-organisation question and the policy becomes one too.
    pub async fn people_without_an_address(&self) -> Result<i64> {
        sqlx::query_scalar(
            "SELECT count(*) FROM users \
              WHERE disabled IS NOT TRUE AND coalesce(trim(email), '') = ''",
        )
        .fetch_one(&self.pool)
        .await
        .context("counting the accounts with no address")
    }

    /// Admin or member. The last administrator cannot be made a member —
    /// an organisation nobody can administer is a locked room.
    ///
    /// **Guarded by organisation, though the id is unguessable.** An id that
    /// leaks — in a log, a screenshot, a support ticket — must not by itself
    /// be enough to make somebody else's member an administrator. One bound
    /// parameter, and a user in another organisation reads as "no such user"
    /// rather than as a refusal: whether somebody exists over there is not
    /// something to be told either.
    pub async fn set_role(&self, org: &crate::org::Org, id: &UserId, role: &str) -> Result<User> {
        anyhow::ensure!(
            matches!(role, "admin" | "member"),
            "a role is admin or member"
        );
        let acting = self.acting_in(org);
        let mut tx = acting.pool().begin().await?;
        let viewed_in = OrgId::from_stored(org.as_str().to_string());
        let user = sqlx::query(&format!(
            "SELECT u.*, p.slug, {role} AS role FROM users u JOIN principals p ON p.user_id = u.id AND p.org_id = $2 \
             WHERE u.id = $1 AND {member} FOR UPDATE OF u",
            member = member_of(2),
            role = role_in(2),
        ))
        .bind(id.as_str())
        .bind(org.as_str())
        .fetch_optional(&mut *tx)
        .await?
        .map(|r| user_from_row(r, &viewed_in))
        .context("no such user")?;
        if user.role == "admin" && role != "admin" && Self::active_admins(&mut tx, org).await? <= 1
        {
            bail!("{} is the only administrator", user.username);
        }
        // **The membership, not the account.** `UPDATE users SET role` made
        // somebody an administrator everywhere at once, which was the same
        // thing as making them one here for exactly as long as an
        // installation had one organisation. This writes the pair, so
        // promoting somebody in this organisation leaves what they are next
        // door alone — which is the fact `users.role` had nowhere to put.
        //
        // No `member_of` beside it: the `WHERE` **is** the membership, so a
        // user who is not in `org` matches no row. The `SELECT ... FOR UPDATE
        // OF u` above already refused them by then, and this is the same
        // check rather than a weaker one.
        //
        // **`org_id = $3` is defence in depth and nothing pins it on its
        // own**, which is worth writing down rather than leaving somebody to
        // find. This runs through a handle keyed by `acting_in`, so the
        // `org_isolation` policy on `memberships` already holds it to one
        // organisation: a mutation run that widened this clause to every
        // organisation changed no test's answer. That is the backstop
        // working — `docs/org-scoping.md`'s "forgetting is safe" — and not a
        // clause with no purpose. It earns its place the day somebody
        // reaches for `unguarded()` here, which is exactly when the policy
        // stops answering.
        sqlx::query("UPDATE memberships SET role = $1 WHERE user_id = $2 AND org_id = $3")
            .bind(role)
            .bind(id.as_str())
            .bind(org.as_str())
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(User {
            role: role.to_string(),
            ..user
        })
    }

    /// Switch a user off or back on. Off ends their sessions at once; what
    /// they made stays theirs. The last administrator cannot be switched off.
    ///
    /// Guarded by organisation for the reason [`Self::set_role`] gives:
    /// switching somebody off is locking them out of their own company, and a
    /// leaked id must not be enough to do it from outside.
    pub async fn set_disabled(
        &self,
        org: &crate::org::Org,
        id: &UserId,
        disabled: bool,
    ) -> Result<User> {
        let acting = self.acting_in(org);
        let mut tx = acting.pool().begin().await?;
        let viewed_in = OrgId::from_stored(org.as_str().to_string());
        let user = sqlx::query(&format!(
            "SELECT u.*, p.slug, {role} AS role FROM users u JOIN principals p ON p.user_id = u.id AND p.org_id = $2 \
             WHERE u.id = $1 AND {member} FOR UPDATE OF u",
            member = member_of(2),
            role = role_in(2),
        ))
        .bind(id.as_str())
        .bind(org.as_str())
        .fetch_optional(&mut *tx)
        .await?
        .map(|r| user_from_row(r, &viewed_in))
        .context("no such user")?;
        if disabled
            && user.role == "admin"
            && !user.disabled
            && Self::active_admins(&mut tx, org).await? <= 1
        {
            bail!("{} is the only administrator", user.username);
        }
        sqlx::query(&format!(
            "UPDATE users u SET disabled = $1 WHERE u.id = $2 AND {}",
            member_of(3)
        ))
        .bind(disabled)
        .bind(id.as_str())
        .bind(org.as_str())
        .execute(&mut *tx)
        .await?;
        if disabled {
            // No organisation on this one, and it does not need one: a
            // session belongs to the user it was opened for, so this is
            // already as narrow as the user above — who was just proven to be
            // in `org`. `user_sessions` carries no `org_id`, and adding one
            // would be a second copy of a fact that could then disagree.
            sqlx::query("DELETE FROM user_sessions WHERE user_id = $1")
                .bind(id.as_str())
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        Ok(User { disabled, ..user })
    }

    /// A new temporary password, said once; every session of theirs ends and
    /// the next sign-in has to replace it.
    ///
    /// Guarded by organisation, and this is the write where it matters most:
    /// without it a leaked id is a way to issue yourself a working credential
    /// for somebody else's organisation. The `rows_affected` check below is
    /// what turns the filter into a refusal rather than a silent no-op that
    /// still hands back a password.
    pub async fn reset_password(&self, org: &crate::org::Org, id: &UserId) -> Result<String> {
        let password = temporary_password();
        let acting = self.acting_in(org);
        let mut tx = acting.pool().begin().await?;
        let done = sqlx::query(&format!(
            "UPDATE users u SET password_hash = $1, must_change_password = TRUE
              WHERE u.id = $2 AND {}",
            member_of(3)
        ))
        .bind(hash_password(&password)?)
        .bind(id.as_str())
        .bind(org.as_str())
        .execute(&mut *tx)
        .await?;
        if done.rows_affected() == 0 {
            bail!("no such user");
        }
        // Keyed by the user, who the update above just proved is in `org`.
        // See `set_disabled` for why `user_sessions` carries no organisation
        // of its own.
        sqlx::query("DELETE FROM user_sessions WHERE user_id = $1")
            .bind(id.as_str())
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(password)
    }

    /// Gone for good, with everything filed in their own space.
    ///
    /// Most of it the database cascades. What it cannot is dealt with below, and
    /// the reason is the one thing to know here: a slug is freed when its row
    /// goes, so anything left at `u/<their slug>` would be handed to the next
    /// person who slugs the same way.
    ///
    /// Refused for the last administrator.
    ///
    /// Guarded by organisation for the reason [`Self::set_role`] gives, and
    /// this is the one that cannot be undone.
    pub async fn delete_user(&self, org: &crate::org::Org, id: &UserId) -> Result<()> {
        let acting = self.acting_in(org);
        let mut tx = acting.pool().begin().await?;
        self.delete_user_in(tx.tx(), org, id).await?;
        tx.commit().await?;
        Ok(())
    }

    /// The same, inside somebody else's transaction.
    ///
    /// Offboarding hands things over first and removes the account second, and
    /// a failure between the two would leave somebody's work transferred to a
    /// colleague and the account still able to sign in — or, worse, the account
    /// gone and half its work still at a root nobody can reach.
    pub async fn delete_user_in(
        &self,
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        org: &crate::org::Org,
        id: &UserId,
    ) -> Result<()> {
        // The organisation is checked once, here, and everything below is
        // keyed by this row or by the slug on it. A user in another
        // organisation stops at this line, before anything has been deleted.
        let viewed_in = OrgId::from_stored(org.as_str().to_string());
        let user = sqlx::query(&format!(
            "SELECT u.*, p.slug, {role} AS role FROM users u JOIN principals p ON p.user_id = u.id AND p.org_id = $2 \
             WHERE u.id = $1 AND {member} FOR UPDATE OF u",
            member = member_of(2),
            role = role_in(2),
        ))
        .bind(id.as_str())
        .bind(org.as_str())
        .fetch_optional(&mut **tx)
        .await?
        .map(|r| user_from_row(r, &viewed_in))
        .context("no such user")?;
        if user.role == "admin" && !user.disabled && Self::active_admins(tx, org).await? <= 1 {
            bail!("{} is the only administrator", user.username);
        }

        // **Refused while they are in more than one organisation, because
        // the delete below cannot be narrowed to this one.** `users` is the
        // row sixteen tables hang off by `on delete cascade` —
        // `memberships`, `sessions`, `agent_accounts`, `artifacts`,
        // `schedules`, `team_members`, `repos` and the rest, read off
        // `pg_constraint` rather than counted by eye — and a foreign key has
        // no `WHERE`. So an administrator of one organisation removing
        // somebody who is also in another destroys that person's work in the
        // other one, silently, from a screen that says nothing about it.
        //
        // The `member_of` check above is doing its job and cannot help here:
        // it stops a stranger's id being enough, and the delete is still of
        // the row the other organisation's rows hang off.
        //
        // **M4 is what made this reachable** — before invitations nobody
        // could hold two memberships — so this fires on no installation that
        // exists. It is fail-closed and not a fix: removing somebody from
        // *one* organisation is deleting a `memberships` row, and that is a
        // decision about what the *Remove* button has always meant rather
        // than a branch here. `docs/offboarding.md` has the shape of it.
        //
        // **Unguarded, and it has to be.** This is the fourth shape in
        // `docs/org-scoping.md` — a question about a *person* across
        // organisations, filtered by an id the line above has just shown is
        // a member here. On the guarded path the `org_isolation` policy on
        // `memberships` would hold it to the acting organisation and the
        // answer would be 1 for everybody for ever: a check that cannot
        // fail, which is exactly what this programme keeps finding.
        //
        // Outside the caller's transaction for the same reason, so it is a
        // read taken a moment earlier rather than one inside the lock. The
        // race it leaves needs an invitation completing in that instant and
        // costs no more than the behaviour this release already had.
        let belongs_to: i64 =
            sqlx::query_scalar("SELECT count(*) FROM memberships WHERE user_id = $1")
                .bind(id.as_str())
                .fetch_one(&self.pool.unguarded())
                .await
                .context("counting which organisations somebody is in")?;
        if belongs_to > 1 {
            bail!(
                "{} is in more than one organisation, and removing the account would take \
                 them out of all of them. Nothing here removes somebody from one \
                 organisation yet.",
                user.username
            );
        }

        // Their grants go with them. `grants.subject_id` references
        // `principals(id)` rather than `users(id)`, and a principal is never
        // deleted — so nothing cascades here and a grant naming somebody who
        // had left used to stay. It resolved to no access, because
        // `directory_access` joins `users`, so nothing was reachable by it;
        // what it did do was appear on the list of who can see a directory, as
        // a row with no name.
        //
        // **No organisation filter, and `grants` has no `org_id` to filter
        // on.** It is reached by `directory_id` and `subject_id`, both ULIDs
        // and both foreign keys to org-bearing parents, so the organisation is
        // carried through those rather than copied onto the row. A second copy
        // could then disagree with the two parents it sits between.
        sqlx::query("DELETE FROM grants WHERE subject_kind = 'person' AND subject_id = $1")
            .bind(id.as_str())
            .execute(&mut **tx)
            .await?;

        // What is still filed at `u/<their slug>` has to leave with them, and
        // this is why.
        //
        // Their workspaces and subscriptions cascade — those rows carry
        // `user_id`. Two kinds do not: a **machine** belongs to the
        // organisation and a `created_by` that goes null does not move it, and a
        // **secret** is keyed by an owner with no foreign key on it (the
        // install's own owner is the empty string, which a null could not be).
        //
        // Left alone, both would sit at a root nobody can reach — and the slug
        // is freed the moment the row goes, so the next person called `ana`
        // would be given `u/ana` and inherit whatever was still under it. That
        // is the failure: not an orphan, but somebody else's machine and
        // somebody else's tokens quietly becoming a new colleague's.
        //
        // A machine goes to the shared directory, because compute is real and
        // the organisation is still running on it. A secret goes, because it was
        // that person's credential, nothing else can open it, and keeping it
        // would be keeping a token nobody can rotate.
        // Twice, and the second one is why this cannot fail: `hosts_path_unique`
        // would refuse `d.shared.fire_01` if something were already filed there,
        // and a delete that dies on a name collision is a person nobody can
        // remove. The first pass takes the readable path where it is free; the
        // second takes whatever is left and puts the machine's own id on the end,
        // which nothing can collide with.
        //
        // This becomes the fallback rather than the rule once offboarding lands:
        // an administrator reassigns what should survive, and whatever they
        // leave takes this route.
        // Deleted, not handed to the organisation.
        //
        // These used to be swept into `d/shared`, on the grounds that compute is
        // real and somebody is still running on it. That is an unconsented
        // transfer of something personal, and the rule is that what is at
        // `u/<them>/…` is theirs: an administrator may destroy it along with the
        // account, and may never pass it to anybody else. The machine itself is
        // untouched — this is a row, and whoever wants it back adds it again.
        //
        // **Except a retired machine, which was never theirs.** The control
        // plane used to register its own process as a host on every boot and
        // file it under whoever happened to be here first: `ensure_host` files
        // at `u.<slug of added_by>`, and the boot call passed the oldest
        // account there was — `Db::first_person`, removed along with it. So the
        // one row that is the organisation's record of what ran inside the
        // control plane's container sits at `u/<whoever was first>/localhost`,
        // and the reasoning above does not reach it: being filed there was not
        // a personal act an administrator may destroy with the account. It is
        // where the system put it because there was nobody to ask.
        //
        // And destroying it would not stop at the row. `workspaces.host_id`
        // cascades, `sessions.workspace_id` cascades, and `agent_lines` goes
        // with the sessions — so offboarding that account would delete every
        // transcript of what those agents did, in one transaction, for a reason
        // that has nothing to do with them. It used to be partly self-healing,
        // because start-up put the row back; nothing puts it back now.
        //
        // `crate::access::Access::filed_under` leaves it off the list this
        // administrator agrees to, and the two have to stay in step:
        // `offboard_user` refuses unless the list is named in full, so a row
        // offered there and spared here would be impossible to offboard past.
        //
        // **Scoped, for the reason the `secrets` delete below gives and with
        // more at stake.** `path <@ 'u.<slug>'` was the whole of this, and a
        // slug is unique only within an organisation — `principals_by_slug` is
        // `(org_id, slug)`. So offboarding one organisation's `kevin` deleted
        // the machines another organisation's `kevin` had filed in their own
        // root, and `workspaces.host_id`, `sessions.workspace_id` and
        // `agent_lines` cascaded behind it. Nothing short of a restore brings
        // that back.
        //
        // The organisation the caller is acting in, which the lookup at the
        // top of this function has just shown this person to be a member of —
        // the same value `users.org_id` held before M3 took it away.
        sqlx::query(&format!(
            "DELETE FROM hosts
              WHERE org_id = $2
                AND path <@ ('u.' || (SELECT slug FROM principals \
                                       WHERE id = $1 AND org_id = $2))::ltree
                AND {fleet}",
            fleet = crate::db::in_the_fleet("hosts")
        ))
        .bind(id.as_str())
        .bind(org.as_str())
        .execute(&mut **tx)
        .await
        .context("removing the machines that were theirs")?;

        // **Scoped, and the `path` half is why.** `owner = $1` is a user id
        // and unique everywhere, so that half could never have reached
        // another organisation. `path <@ 'u.<slug>'` could: a slug is unique
        // within an organisation (`principals_by_slug` is `(org_id, slug)`),
        // so removing `kevin` from one organisation would have deleted the
        // secrets another organisation's `kevin` had filed in their own root.
        //
        // The organisation the caller is acting in, which the lookup at the
        // top of this function has just shown this person to be a member of.
        // It used to come off `users.org_id` — the row being deleted — and
        // M3 takes that column away; what is left is the same value, proven
        // one line higher instead of read off the row.
        sqlx::query(
            "DELETE FROM secrets
              WHERE org_id = $2
                AND (owner = $1
                     OR path <@ ('u.' || (SELECT slug FROM principals \
                                           WHERE id = $1 AND org_id = $2))::ltree)",
        )
        .bind(id.as_str())
        .bind(org.as_str())
        .execute(&mut **tx)
        .await
        .context("removing their credentials")?;

        sqlx::query(&format!(
            "DELETE FROM users u WHERE u.id = $1 AND {}",
            member_of(2)
        ))
        .bind(id.as_str())
        .bind(org.as_str())
        .execute(&mut **tx)
        .await?;

        // The account goes; the identity stays, retired. That row is what keeps
        // `kevin` from ever being issued again — so an exception somebody wrote
        // on their own workspace, `{"u/kevin": "writer"}`, can never land on a
        // new colleague who happens to have the same name. Sweeping those
        // entries is hygiene; this is the guarantee.
        //
        // Scoped by the organisation the caller is acting in — the one this
        // person was just shown to be a member of — for the reason
        // `forget_exceptions` gives: `u/<slug>` means one person here and a
        // different person next door.
        crate::access::Access::forget_exceptions(
            tx,
            &OrgId::from_stored(org.as_str().to_string()),
            &format!("u/{}", user.slug),
        )
        .await?;
        // Keyed by a principal id, which is a ULID and unique across every
        // organisation, so there is nothing for an `org_id` to narrow. See
        // `retire_principal`.
        crate::access::Access::retire_principal(tx, id.as_str()).await?;

        Ok(())
    }

    /// Name the organisation and mark setting up as finished.
    ///
    /// The `installation` row is a table whose primary key can hold one value,
    /// so a second attempt fails in Postgres rather than in a check we wrote.
    pub async fn finish_setup(&self, org: &crate::org::Org, name: &str) -> Result<Organization> {
        let name = name.trim();
        anyhow::ensure!(!name.is_empty(), "an organisation needs a name");

        let acting = self.acting_in(org);
        let mut tx = acting.pool().begin().await?;

        sqlx::query("UPDATE organizations SET name = $1 WHERE id = $2")
            .bind(name)
            .bind(org.as_str())
            .execute(&mut *tx)
            .await?;

        // Exactly once, decided by the database rather than by a check we
        // wrote: two requests arriving together, only one updates a row.
        let claimed = sqlx::query(
            "UPDATE installation SET named_at = now() WHERE org_id = $1 AND named_at IS NULL",
        )
        .bind(org.as_str())
        .execute(&mut *tx)
        .await
        .context("finishing setup")?;

        if claimed.rows_affected() == 0 {
            bail!("this Firetower has already been set up")
        }

        tx.commit().await?;

        Ok(Organization {
            id: OrgId::from_stored(org.as_str().to_string()),
            name: name.to_string(),
        })
    }

    // ── what Firetower Cloud last said about the money ─────────────────
    //
    // Two statements against one nullable column, and both of them are a
    // *cache* rather than a fact. `crate::billing::paywall` is the only
    // caller of either and carries the whole of the argument: what sets the
    // column, what clears it, which deployments read it at all, and why a
    // timestamp rather than a boolean.
    //
    // Here, on `Accounts`, because `organizations` is this component's
    // table — the convention `org.rs` states and the reason there is no
    // god-object query surface in this crate.

    /// When Firetower Cloud last confirmed this organisation holds a
    /// subscription, or `None` if it never has.
    ///
    /// **On the guarded, scoped path**, and no opt-out is needed for a
    /// reason worth saying rather than assuming: `organizations` is keyed by
    /// `id` and carries no `org_id` column, so the sweep in
    /// `20261206120000_row_level_security.sql` — which asks the catalogue for
    /// tables with one — puts no `org_isolation` policy on it. There is
    /// nothing here for a policy to hide and nothing to opt out of.
    ///
    /// Read on the request path of every signed-in request on a deployment
    /// that sells organisations, which is why it is a primary-key read of one
    /// column and nothing else. A self-hosted installation never calls it.
    pub async fn subscription_seen(
        &self,
        org: &crate::org::Org,
    ) -> Result<Option<chrono::DateTime<chrono::Utc>>> {
        let row: Option<(Option<chrono::DateTime<chrono::Utc>>,)> =
            sqlx::query_as("SELECT subscription_seen_at FROM organizations WHERE id = $1")
                .bind(org.as_str())
                .fetch_optional(self.acting_in(org).pool())
                .await
                .context("reading when an organisation's subscription was last confirmed")?;
        // An organisation that is not there and one that has never been
        // confirmed are the same answer on purpose. Neither is paid for, and
        // the gate above has nothing different to do about them.
        Ok(row.and_then(|(seen,)| seen))
    }

    /// Write down that Firetower Cloud has just confirmed a subscription, or
    /// that it has just said there is none.
    ///
    /// **One statement for both directions**, because they are one fact
    /// being replaced rather than two events. `Some(_)` is the answer being
    /// refreshed; `None` is a subscription that has definitively ended, and
    /// writing null is what re-closes the gate on it.
    ///
    /// `now()` is the database's clock rather than this process's: the
    /// column is compared against `now()` by nothing else, but two control
    /// planes against one database would otherwise disagree about how stale
    /// an answer is by however far their clocks have drifted.
    pub async fn set_subscription_seen(&self, org: &crate::org::Org, seen: bool) -> Result<()> {
        sqlx::query(
            "UPDATE organizations SET subscription_seen_at = \
             CASE WHEN $2 THEN now() ELSE NULL END WHERE id = $1",
        )
        .bind(org.as_str())
        .bind(seen)
        .execute(self.acting_in(org).pool())
        .await
        .context("recording what Firetower Cloud said about a subscription")?;
        Ok(())
    }

    /// The organisation with this id, if this installation has one.
    ///
    /// **Not a membership check and not an entitlement**, which is why it is
    /// named after what it asks rather than after an `Org`. The one caller
    /// is `api::selling::subscription_is_stale`, reached with the
    /// deployment's provisioning credential and no account at all, and the
    /// one thing it does with the answer is drop a cached subscription
    /// confirmation. `org::registered_here` carries the whole of that
    /// argument, including why this one may read `organizations` where
    /// `of_membership` may not.
    ///
    /// Here, on `Accounts`, for `subscription_seen`'s reason three screens
    /// up: `organizations` is this component's table.
    pub async fn organization_registered_here(&self, id: &str) -> Result<Option<crate::org::Org>> {
        crate::org::registered_here(&self.pool, id).await
    }

    // ── signing in ─────────────────────────────────────────────────────

    /// Which organisation this installation was seeded with.
    ///
    /// Here rather than only on [`crate::db::Db`] because the authentication
    /// gate holds an `Accounts` and nothing else — it has to resolve the
    /// organisation before it can build a [`crate::auth::Principal`] carrying
    /// one.
    pub async fn org(&self) -> Result<crate::org::Org> {
        crate::org::of_installation(&self.pool).await
    }

    /// The organisation somebody named, if they are in it.
    ///
    /// The pool-holding half of [`crate::org::of_membership`], which is
    /// where the whole of the reasoning lives: why it produces an `Org` and
    /// not a boolean, and why an organisation this person is not in and one
    /// that does not exist cannot be told apart from the outside.
    pub async fn membership(&self, user: &UserId, org_id: &str) -> Result<Option<crate::org::Org>> {
        crate::org::of_membership(&self.pool, user.as_str(), org_id).await
    }

    /// Look a user up by name, within an organisation.
    ///
    /// **The organisation is not optional, and that is the point.** This is
    /// the query the trusted-proxy sign-in path calls: without a filter, a
    /// header naming `admin` resolves to whichever `admin` Postgres happens
    /// to return first. With two organisations that is cross-tenant
    /// authentication — somebody signs in to a tenant they have no account
    /// in, as a user who exists somewhere else entirely.
    ///
    /// **Where the organisation comes from changed in M3 and the claim did
    /// not.** `users_by_username` is unique across the installation, so the
    /// name alone already matches at most one row; what the organisation
    /// decides is whether that person is somebody *here*. It used to be
    /// `u.org_id = $1`, a column saying which single organisation an account
    /// belonged to. It is now a membership, which is the same set of rows
    /// today and the right question when somebody is in two.
    ///
    /// **It does not filter `disabled`, and whoever is signing somebody in
    /// has to.** Being switched off is not a fact about which rows exist, it
    /// is a decision about who may come in, and this is a lookup — the
    /// distinction [`Self::user_by_id`] draws. Both callers outside the tests
    /// were checked rather than assumed:
    ///
    /// - `auth::admit`'s trusted-proxy branch, which is a sign-in and does
    ///   filter, beside the `password_opens` check both password paths share
    ///   and the one in [`Self::session_holder`]. It did not until the
    ///   disabled-through-a-proxy fix, and an account an administrator had
    ///   switched off went on being admitted behind `forward_auth`;
    /// - `ft set-password`, run from a shell on the control plane's own
    ///   machine, which **wants** the switched-off row. "There is no user
    ///   called dana" to an operator holding a shell, about an account that
    ///   exists, is a worse answer than the password change they asked for.
    ///
    /// A third caller that signs somebody in belongs with the first, and
    /// filtering here instead would have made the second one lie.
    pub async fn user_by_name(
        &self,
        org: &crate::org::Org,
        username: &str,
    ) -> Result<Option<User>> {
        let viewed_in = OrgId::from_stored(org.as_str().to_string());
        let row = sqlx::query(&format!(
            "SELECT u.*, p.slug, {role} AS role FROM users u JOIN principals p ON p.user_id = u.id AND p.org_id = $1 \
             WHERE {member} AND u.username = $2",
            member = member_of(1),
            role = role_in(1),
        ))
        .bind(org.as_str())
        .bind(username.trim())
        .fetch_optional(self.acting_in(org).pool())
        .await
        .context("looking up a user")?;
        Ok(row.map(|r| user_from_row(r, &viewed_in)))
    }

    /// Who this id is, whoever they are.
    ///
    /// **Not filtered by organisation, and that is the right answer here.**
    /// `users.id` is a ULID: globally unique, so there is nothing to filter
    /// away — the row this returns is the row that id names, in whichever
    /// organisation that is. What it is *not* is an authorisation, so the
    /// claim worth making is about its callers, and it was checked rather
    /// than assumed. Every one of them, today:
    ///
    /// - [`Self::session_user`], the one that wants no filter at all. A token
    ///   proves identity, and identity is not org-shaped — see the comment
    ///   there.
    /// - `api::users::one_of_ours`, which is the only caller handed an id by
    ///   a request. It compares `org_id` with the administrator's own and
    ///   answers "no such user" otherwise, so every administrative read of
    ///   somebody else passes through one org check.
    /// - Six that resolve an owner id already held on a row — a session's,
    ///   a schedule's, a delegated lead's — to put a username in a message or
    ///   to check that the account still exists: `delegate`,
    ///   `schedules::launch` (twice), `schedules::settle`, `api::sessions`
    ///   and `api::schedules`. None takes its id from a URL, and none of them
    ///   decides anything about access with what comes back.
    ///
    /// Writes do not rely on any of that. Each one keyed by an id — role,
    /// disabled, email, both password paths, delete — carries its own
    /// `AND org_id = $n`, rather than trusting a check that happened earlier
    /// somewhere else.
    /// Somebody in this organisation, by id.
    ///
    /// **The administrative read, and the one with a filter.** It is what
    /// `api::users::one_of_ours` calls: an administrator naming an id that
    /// belongs to another organisation is told "no such user", because
    /// whether somebody exists over there is not a thing to be told either.
    ///
    /// It used to be [`Self::user_by_id`] followed by comparing
    /// `u.org_id == me.org_id` in Rust. M3 takes that column away, and the
    /// comparison would have become two copies of the request's own
    /// organisation agreeing with each other — a check that cannot fail,
    /// written where the only check was. So the filter moved into the
    /// statement, where it is one membership lookup and cannot be optimised
    /// into a tautology.
    pub async fn user_of(&self, org: &crate::org::Org, id: &UserId) -> Result<Option<User>> {
        let viewed_in = OrgId::from_stored(org.as_str().to_string());
        let row = sqlx::query(&format!(
            "SELECT u.*, p.slug, {role} AS role FROM users u JOIN principals p ON p.user_id = u.id AND p.org_id = $2 \
             WHERE u.id = $1 AND {member}",
            member = member_of(2),
            role = role_in(2),
        ))
        .bind(id.as_str())
        .bind(org.as_str())
        .fetch_optional(self.acting_in(org).pool())
        .await?;
        Ok(row.map(|r| user_from_row(r, &viewed_in)))
    }

    /// **What organisation it answers with**, now that the row no longer
    /// carries one: the person's home organisation, which is the oldest of
    /// their memberships and is what `users.org_id` held. See
    /// [`User::viewed_in`] and [`crate::org::at_home`]. It is one extra
    /// statement, on the six cold call sites above; the authenticated
    /// request path goes through [`Self::session_holder`], which already
    /// knows the organisation and does not pay for it.
    /// **The organisation is resolved before the row, not after it**, which
    /// is M3b's one change to this function. The role on a `User` is now a
    /// fact about the person *in an organisation*, so the statement that
    /// reads the row has to know which one — see [`role_in`]. The two
    /// statements and their order are otherwise what they were.
    pub async fn user_by_id(&self, id: &UserId) -> Result<Option<User>> {
        // An `Org` rather than an `OrgId`, because `user_row_by_id` keys its
        // handle to it as well as binding it — see that function, where slice
        // E found a row the database was removing through a join nobody had
        // read as a filter. Both arms here already resolve one.
        let viewed_in = match self.home_org(id).await? {
            Some(org) => org,
            None => crate::org::of_installation(&self.pool).await?,
        };
        let Some(row) = self.user_row_by_id(id, &viewed_in).await? else {
            return Ok(None);
        };
        let stamp = OrgId::from_stored(viewed_in.as_str().to_string());
        Ok(Some(user_from_row(row, &stamp)))
    }

    /// The row behind [`Self::user_by_id`], read **in** an organisation.
    ///
    /// Split out for [`Self::session_holder`], which has already resolved one
    /// and would otherwise pay for a second lookup on every authenticated
    /// request.
    ///
    /// **`viewed_in` decides which organisation this row is read in**, and
    /// both halves follow it: the `WHERE` the role is projected with, and the
    /// pool the statement runs through.
    ///
    /// The `users` row is found by id alone and is not filtered by
    /// organisation — a `users.id` is a ULID, so there is nothing to filter
    /// away, and [`Self::user_by_id`] carries that argument for every caller.
    /// `viewed_in` is for [`role_in`]: somebody can administer one
    /// organisation and be an ordinary member of another, so "their role" is
    /// only a question once you say where. A person with no membership of
    /// `viewed_in` still comes back — they exist — with [`NO_ROLE`].
    ///
    /// ## `unguarded`, and slice E is what made it have to be
    ///
    /// **This ran through `self.pool` and the sentence above it read *the row
    /// is still not filtered by organisation*.** That was true of the query
    /// and false of the statement, and it is `docs/org-scoping.md`'s own
    /// warning about `Key::Installation` turning up in the place nobody had
    /// looked: **the row was filtered by the database, through the join.**
    /// `users` left the perimeter in M3b, `principals` did not, and M3b is
    /// also what added the `principals` join here for the slug.
    /// So the handle's organisation decided whether a person's identity row
    /// was visible at all, and each of the three callers had a symptom:
    ///
    /// | | what it looked like |
    /// |---|---|
    /// | [`Self::authenticate_person`] | the right password refused, in the words a stranger gets |
    /// | [`Self::session_holder`] | every request refused, on a session that had just opened |
    /// | [`Self::user_by_id`] | the account not existing |
    ///
    /// None of it was reachable while an installation held one organisation,
    /// because then the handle's organisation and the person's were the same
    /// one. All three became reachable the day an organisation could be
    /// created, and the first one is a new organisation's administrator
    /// unable to sign in to it.
    ///
    /// **Keying the handle to `viewed_in` was the first fix and it is the
    /// wrong one**, which is worth recording because it looks right: it makes
    /// the administrator of a new organisation work and breaks the person
    /// acting in an organisation their *identity* is not filed in. That
    /// person exists — `auth` argues at length that a session which resolves
    /// an organisation it should not still has to reach `/auth/me` and
    /// `/auth/logout` — and `isolation::resolution` is built on exactly that
    /// shape, because it is what a revoked membership leaves behind. A fix
    /// that turns "admitted and can read nothing" into "not admitted" is a
    /// sign-out dressed as a 401.
    ///
    /// **So it is the fourth shape**, and it fits it exactly:
    /// `docs/org-scoping.md` says a question about a *person* is filtered by
    /// something **that request proved**, and the id bound here came off a
    /// session token or out of a password check. Nothing crosses: the only
    /// row that leaves is the person's own, found by a ULID; the slug beside
    /// it is their own; and the one thing that *is* organisation-shaped —
    /// the role — has `viewed_in` bound into [`role_in`]'s subquery, where
    /// `viewed_in` is an [`Org`](crate::org::Org) and has no public
    /// constructor. The filter is in the query, on a value the caller was
    /// entitled to.
    ///
    /// It also fixes the role, and that half is the quietest of the four:
    /// bound to B through a handle keyed to A, `role_in`'s subquery against
    /// `memberships` intersected to nothing, and a row with no membership in
    /// the organisation it is read in reads as [`NO_ROLE`] — which is
    /// `member`. So an administrator came back as an ordinary member, with no
    /// error anywhere, and the dozen `me.role == "admin"` checks in `api/`
    /// all said no.
    ///
    /// `isolation::resolution::\
    /// an_administrator_of_a_created_organisation_can_sign_in_and_administer_it`
    /// is the assertion. It fails against `self.pool`, and
    /// `a_session_with_no_organisation_is_admitted_and_can_read_nothing`
    /// fails against the keyed handle — the two together are why this is
    /// neither of those.
    async fn user_row_by_id(
        &self,
        id: &UserId,
        viewed_in: &crate::org::Org,
    ) -> Result<Option<sqlx::postgres::PgRow>> {
        Ok(sqlx::query(&format!(
            "SELECT u.*, p.slug, {role} AS role \
               FROM users u JOIN principals p ON p.user_id = u.id AND p.org_id = $2 WHERE u.id = $1",
            role = role_in(2),
        ))
        .bind(id.as_str())
        .bind(viewed_in.as_str())
        .fetch_optional(&self.pool.unguarded())
        .await?)
    }

    /// The password, checked.
    ///
    /// Returns the user or nothing — never *why* not. "No such user" and "wrong
    /// password" are the same answer to whoever is asking, because the
    /// difference is how you learn which usernames exist.
    /// Scoped for the same reason [`Self::user_by_name`] is: this is the
    /// other way in. A username is unique within an organisation, not across
    /// the deployment, so without the filter two tenants' `admin` accounts
    /// are one row apart and which one answers is whatever the planner chose.
    pub async fn authenticate(
        &self,
        org: &crate::org::Org,
        username: &str,
        password: &str,
    ) -> Result<Option<User>> {
        let viewed_in = OrgId::from_stored(org.as_str().to_string());
        let row = sqlx::query(&format!(
            "SELECT u.*, p.slug, {role} AS role FROM users u JOIN principals p ON p.user_id = u.id AND p.org_id = $1 \
             WHERE {member} AND u.username = $2",
            member = member_of(1),
            role = role_in(1),
        ))
        .bind(org.as_str())
        .bind(username.trim())
        .fetch_optional(self.acting_in(org).pool())
        .await?;

        password_opens(row, password, &viewed_in)
    }

    /// The password, checked — against a **person**, naming no organisation.
    ///
    /// This is what `POST /auth/login` calls, and the difference from
    /// [`Self::authenticate`] is the whole of ticket M2's first sentence:
    /// signing in and choosing an organisation are two acts. You sign in as
    /// yourself; which organisation you are looking at is a property of the
    /// session that sign-in opens, and you can move it.
    ///
    /// **What makes the missing filter safe is that the column is now
    /// unique.** `users_by_username` is `unique (username)` across the
    /// installation
    /// (`20261210120200_users_by_username.sql`), so this matches at most one
    /// row — where the organisation-scoped form existed precisely because it
    /// could match several and "whichever the planner returned first" is
    /// cross-tenant authentication. The filter was never the control; the
    /// index is, and it is a stronger one.
    ///
    /// **It is still on the guarded path, and that is deliberate rather than
    /// an oversight.** `users` carries an `org_isolation` policy, so the
    /// database holds this statement to the installation's organisation
    /// whatever the query says — which on every installation that exists
    /// means every account, because there is exactly one organisation. M3 is
    /// where that stops being a tautology: it drops `users.org_id`, and the
    /// policy goes with the column. Reaching for `unguarded()` here to
    /// anticipate that would open the perimeter on the one endpoint that is
    /// reachable without a credential, for a case no installation can be in.
    ///
    /// Never says *why* not, like the one above: "no such user" and "wrong
    /// password" are one answer, because the difference is how somebody
    /// learns which usernames exist.
    pub async fn authenticate_person(
        &self,
        username: &str,
        password: &str,
    ) -> Result<Option<(User, Option<crate::org::Org>)>> {
        // **The name answers who, and nothing else.** It used to answer the
        // whole row in one statement; M3b splits it, because the role on a
        // `User` is now a fact about the person *in an organisation* and the
        // organisation is not known until the id is. `users_by_username` is
        // unique across the installation, so this still matches at most one
        // row — which is the claim the paragraphs above make, unchanged.
        let who: Option<String> =
            sqlx::query_scalar("SELECT u.id FROM users u WHERE u.username = $1")
                .bind(username.trim())
                .fetch_optional(&self.pool)
                .await?;

        // The organisation this sign-in opens a session in, resolved before
        // the `User` is built because it is also what stamps it. It used to
        // be `users.org_id` read straight off the row; M3 takes that column
        // away and [`Self::home_org`] is the same answer from `memberships`.
        let Some(who) = who else {
            // Hash anyway, in `password_opens`: answering a missing username
            // faster than a wrong password is how an unauthenticated caller
            // enumerates accounts with a stopwatch. The organisation lookup
            // below is skipped because there is no id to look one up for, and
            // that is not a timing channel — it happens after the password
            // has already matched.
            return Ok(
                password_opens(None, password, &OrgId::from_stored(String::new()))?
                    .map(|user| (user, None)),
            );
        };
        let who = UserId::from_stored(who);
        let home = self.home_org(&who).await?;
        // An `Org`, for `user_row_by_id`'s reason: it keys its handle to this
        // answer, and somebody whose identity is filed in a second
        // organisation is refused by the `principals` policy without it.
        let acting = match &home {
            Some(org) => org.clone(),
            // Nobody's organisation. The trigger in
            // `20261208120100_memberships_mirrored.sql` makes this
            // unreachable through the product, and the installation's own
            // organisation is what `Me::organization` already answers with —
            // so it is the least misleading thing to stamp a row with when
            // there is genuinely nothing else. The session still opens
            // looking at nothing, and every handler refuses.
            None => crate::org::of_installation(&self.pool).await?,
        };
        let stamp = OrgId::from_stored(acting.as_str().to_string());

        // **The row, read in the organisation that was just resolved.** The
        // password hash is on it, so this is the row the check below runs
        // against — there is no second copy to disagree with. A `None` here
        // is the account having gone between the two statements, and it falls
        // into `password_opens`'s equal-time arm like a username that never
        // existed.
        let row = self.user_row_by_id(&who, &acting).await?;

        Ok(password_opens(row, password, &stamp)?.map(|user| (user, home)))
    }

    /// The organisation an account is **at home** in: the oldest of their
    /// memberships.
    ///
    /// **Deterministic, and that is not a detail.** `memberships` is
    /// one-to-many, so "this person's organisation" has no single answer any
    /// more — a `LIMIT 1` with no `ORDER BY` would be a value that can change
    /// between two identical requests. The order is `created_at` then
    /// `org_id`, the same order [`Self::memberships_of`] lists them in, so
    /// this is always the first entry of the list a switcher draws.
    ///
    /// On every installation that exists it is exactly `users.org_id`: that
    /// is what `20261208120200_memberships_backfill.sql` wrote, and the
    /// mirror trigger has kept it true since.
    ///
    /// **`unguarded`, and it is [`Self::memberships_of`]'s reason** — the
    /// fourth shape in `docs/org-scoping.md`. It is a question about a
    /// *person*, filtered by the user id their session proved, and it is
    /// asked at sign-in, before anybody has chosen an organisation to be
    /// held to. On the default path it could only ever answer "the
    /// organisation the connection is already set to", which for somebody
    /// whose only membership is elsewhere is not a narrower answer but a
    /// wrong one.
    pub(crate) async fn home_org(&self, user: &UserId) -> Result<Option<crate::org::Org>> {
        crate::org::at_home(&self.pool, user.as_str()).await
    }

    /// Which organisations this person belongs to, and what they are called.
    ///
    /// **`unguarded`, and it is the fourth shape** — `docs/org-scoping.md`
    /// put the question to M2 and this is the answer. The three shapes that
    /// qualify today are a sweep that is the clock's, a question about the
    /// deployment, and a deliberate look next door. This is none of them. It
    /// is a question about a **person**: *which organisations is this one
    /// in*, asked on behalf of the person themselves, filtered by the one
    /// thing the request has actually proved — their user id, which came off
    /// a session token, not off anything a caller typed.
    ///
    /// It has to be outside the policy because the policy is
    /// `org_id = current_setting('firetower.org_id')` and the whole content
    /// of the answer is the organisations that are *not* the one the
    /// connection is set to. On the default path this would return at most
    /// one row — the installation's — which is not a narrower answer, it is
    /// a wrong one, and it would make the switcher silently offer a list of
    /// exactly one organisation for ever.
    ///
    /// The alternative considered and rejected was asking one organisation
    /// at a time through a handle keyed to each. It is circular: to key a
    /// handle to an organisation you need an `Org`, and the list is what
    /// says which ones this person may have. Enumerating `organizations`
    /// first would be a genuine question about the deployment asked in order
    /// to answer a question about a person, which is the broader read, not
    /// the narrower one.
    ///
    /// `organizations` carries no `org_id` and no policy — it is keyed by
    /// `id`, as `isolation::inventory` records — so the join needs nothing
    /// of its own.
    ///
    /// Ordered by when the membership was created, so the list a switcher
    /// draws does not reshuffle between requests.
    pub async fn memberships_of(&self, user: &UserId) -> Result<Vec<Membership>> {
        let rows = sqlx::query(
            "SELECT o.id, o.name, m.role FROM memberships m JOIN organizations o ON o.id = m.org_id
              WHERE m.user_id = $1
              ORDER BY m.created_at, o.id",
        )
        .bind(user.as_str())
        .fetch_all(&self.pool.unguarded())
        .await
        .context("reading which organisations somebody belongs to")?;

        Ok(rows
            .into_iter()
            .map(|r| Membership {
                id: OrgId::from_stored(r.get::<String, _>("id")),
                name: r.get("name"),
                // `m.role`, the membership's. See `Membership::role`: a switcher
                // draws a role per row because somebody can be an administrator
                // of one organisation and a member of another, which is exactly
                // the fact `users.role` cannot hold.
                role: r.get("role"),
            })
            .collect())
    }

    /// Replace a password, and sign every *other* browser out.
    ///
    /// A password is changed because the old one may be known, so the sessions
    /// it opened have to go. Every one of them, including the caller's — and
    /// then a fresh session is issued for whoever asked, and returned.
    ///
    /// Which is not the same as sparing theirs. The old token dies too, so a
    /// stolen one is no more use after this than a stolen password. What the
    /// caller gets back is new.
    ///
    /// Doing it any other way meant the first step of setting up threw you out
    /// halfway through it, which is how this was found.
    ///
    /// Guarded by organisation like [`Self::reset_password`], and for a
    /// sharper reason: this one *mints a session* at the end. Without the
    /// filter and the `rows_affected` check, a leaked id would change nothing
    /// and still return a working token for the user it named — a sign-in to
    /// another organisation, handed over by the password-change path.
    pub async fn set_password(
        &self,
        org: &crate::org::Org,
        id: &UserId,
        password: &str,
    ) -> Result<String> {
        check_password(password)?;

        let mut tx = self.pool.begin().await?;

        let done = sqlx::query(&format!(
            "UPDATE users u SET password_hash = $1, must_change_password = FALSE
              WHERE u.id = $2 AND {}",
            member_of(3)
        ))
        .bind(hash_password(password)?)
        .bind(id.as_str())
        .bind(org.as_str())
        .execute(&mut *tx)
        .await?;
        if done.rows_affected() == 0 {
            bail!("no such user");
        }

        // Keyed by the user, who the update above just proved is in `org`.
        // See `set_disabled` for why `user_sessions` carries no organisation
        // of its own.
        sqlx::query("DELETE FROM user_sessions WHERE user_id = $1")
            .bind(id.as_str())
            .execute(&mut *tx)
            .await?;

        // In the same transaction: a password that changed without leaving the
        // person who changed it a way back in is the failure this replaced.
        //
        // And for the same user as above — the one the filter and the
        // `rows_affected` check just established is in `org`. This row is the
        // reason both of those are here: a session minted for somebody in
        // another organisation would be a sign-in, not a no-op.
        let token = mint_token();
        sqlx::query(
            "INSERT INTO user_sessions (token_hash, user_id, expires_at, current_org_id)
             VALUES ($1,$2,$3,$4)",
        )
        .bind(fingerprint(&token))
        .bind(id.as_str())
        .bind(chrono::Utc::now() + SESSION_LIFETIME)
        // The organisation the `UPDATE` above just proved this person is in,
        // for [`Self::open_session`]'s reason: a session that replaces every
        // other is a sign-in, and a sign-in records where it is looking.
        .bind(org.as_str())
        .execute(&mut *tx)
        .await?;

        tx.commit().await?;
        Ok(token)
    }

    // ── being signed in ────────────────────────────────────────────────

    /// Start a session and hand back the token. Said once; only its hash is
    /// kept.
    ///
    /// **The session records which organisation it was opened in**, and
    /// `in_org` is where that comes from: the organisation the caller has
    /// already established belongs to this person. For sign-in that is
    /// `users.org_id`, which `20261208120100_memberships_mirrored.sql`
    /// guarantees is a membership — the trigger writes one for every row
    /// that table takes.
    ///
    /// It is a column rather than a claim on the token, for the reasons
    /// `20261210120000_user_sessions_current_org.sql` sets out: it survives
    /// a reload, two browsers can sit in different organisations at once,
    /// and the client never gets to name one.
    ///
    /// **Every request resolves from it.** `auth::admit` reads it through
    /// [`Self::session_holder`] and checks it against `memberships`, so what
    /// is written here decides what every query on this session returns.
    /// M2 wrote the column and M3 moved the readers onto it, which is why
    /// that landed as a change of readers rather than a change of shape.
    ///
    /// `in_org` is an [`crate::org::Org`] rather than a string for the usual
    /// reason: it has no public constructor, so a session cannot be opened
    /// in an organisation nobody resolved.
    ///
    /// **It is `Option` for exactly one reason**, the way
    /// [`crate::auth::Principal::org`] is: a person with no membership at
    /// all. `20261208120100_memberships_mirrored.sql` writes one for every
    /// row `users` takes and the backfill covered everybody already here, so
    /// that is a database somebody has edited by hand rather than a state
    /// the product can reach. The session opens anyway, with no recorded
    /// organisation, because being locked out of a working installation is
    /// the worse of the two outcomes and `/auth/me` already has an answer
    /// for a session that is looking at nothing — every session opened
    /// before this release is one. `login` logs it at `error`.
    ///
    /// **M3 kept that answer rather than changing it.** A person with no
    /// membership now signs in and can see nothing: every request resolves
    /// no organisation and `api::access::acting_in` refuses it. Refusing the
    /// sign-in itself may well be kinder, and it is still a decision about
    /// who may sign in rather than about where a query reads — so it stays
    /// where M2 left it, for whoever owns invitations.
    pub async fn open_session(
        &self,
        user: &UserId,
        in_org: Option<&crate::org::Org>,
    ) -> Result<String> {
        let token = mint_token();

        sqlx::query(
            "INSERT INTO user_sessions (token_hash, user_id, expires_at, current_org_id)
             VALUES ($1,$2,$3,$4)",
        )
        .bind(fingerprint(&token))
        .bind(user.as_str())
        .bind(chrono::Utc::now() + SESSION_LIFETIME)
        .bind(in_org.map(|o| o.as_str()))
        .execute(&self.pool)
        .await
        .context("opening a session")?;

        Ok(token)
    }

    /// Who this token belongs to, discarding which organisation they are
    /// looking at.
    ///
    /// For the tests that are about identity — a token that expired, a
    /// person switched off, an expiry sliding forward — and that existed
    /// before a session recorded an organisation. It runs the shipped path
    /// and throws half the answer away; it does not stand in for it. The
    /// tests that are about *which organisation* ask
    /// [`Self::session_holder`] directly, and `auth::admit` is the only
    /// production caller of either.
    #[cfg(test)]
    pub async fn session_user(&self, token: &str) -> Result<Option<User>> {
        Ok(self.session_holder(token).await?.map(|(user, _)| user))
    }

    /// [`Self::open_session`], in the installation's own organisation.
    ///
    /// For the tests that existed before a session recorded one, and want
    /// the answer those tests have always had. Production callers pass an
    /// organisation they resolved, because which one a session opens in is
    /// a decision that stopped always having the same answer in M3.
    #[cfg(test)]
    pub async fn open_session_for_test(&self, user: &UserId) -> Result<String> {
        let org = self.org().await?;
        self.open_session(user, Some(&org)).await
    }

    /// Which organisation this session is looking at, if it has recorded
    /// one.
    ///
    /// `None` for a token that has expired or been signed out, and for a
    /// session with no recorded organisation. Sessions that predate this
    /// release are **not** in that second group:
    /// `20261210120030_sessions_remember_where_they_were.sql` fills every
    /// one of them in from `users.org_id`, because a session that reaches
    /// M3 with no organisation is one that can read nothing. What is left
    /// is a person with no membership at all, and an organisation deleted
    /// out from under a live session.
    ///
    /// Keyed by the token hash, which is 32 bytes of OS randomness and
    /// therefore globally unique: nothing for an organisation to filter, and
    /// the only token anybody can present is one they were given. The same
    /// reasoning as [`Self::close_session`], which this sits beside.
    pub async fn current_org_of_session(&self, token: &str) -> Result<Option<Organization>> {
        let row = sqlx::query(
            "SELECT o.id, o.name
               FROM user_sessions s JOIN organizations o ON o.id = s.current_org_id
              WHERE s.token_hash = $1 AND s.expires_at > now()",
        )
        .bind(fingerprint(token))
        .fetch_optional(&self.pool)
        .await
        .context("reading which organisation a session is looking at")?;

        Ok(row.map(|r| Organization {
            id: OrgId::from_stored(r.get::<String, _>("id")),
            name: r.get("name"),
        }))
    }

    /// Move this session to another organisation.
    ///
    /// Takes an [`crate::org::Org`], which is the whole of the authorisation:
    /// it has no public constructor, so the only way to hold one here is to
    /// have resolved it — and the one resolution path that can produce the
    /// organisation a *request* named is
    /// [`crate::org::of_membership`], which produces nothing for an
    /// organisation this person is not in.
    ///
    /// Answers whether a session was moved. `false` means the token names no
    /// live session, which is a caller signed in some way other than a
    /// password — a trusted proxy, or `FIRETOWER_AUTH=none` — and has no row
    /// to move.
    ///
    /// **This is the whole of what a switch does, and after M3 that is a
    /// lot.** Every request resolves its organisation from this column —
    /// `auth::admit` through [`crate::org::of_membership`] — so moving it
    /// moves what every query returns from the next request onward. What it
    /// must still not move is the installation's own organisation:
    /// `/auth/me`'s `organization` and `/bootstrap`'s `serverId` are read
    /// from the `installation` row and a client may be keying its stored
    /// token on the second.
    pub async fn switch_session_org(&self, token: &str, to: &crate::org::Org) -> Result<bool> {
        let done = sqlx::query(
            "UPDATE user_sessions SET current_org_id = $2
              WHERE token_hash = $1 AND expires_at > now()",
        )
        .bind(fingerprint(token))
        .bind(to.as_str())
        .execute(&self.pool)
        .await
        .context("moving a session to another organisation")?;

        Ok(done.rows_affected() > 0)
    }

    /// Who this token belongs to, if it is still good.
    ///
    /// Slides the expiry forward: a tool someone uses every day should not sign
    /// them out on a schedule that started the first time they signed in.
    ///
    /// **Not scoped by organisation, and it must stay that way.** This is the
    /// one query here that looks unfinished and is not. A token is 32 bytes
    /// of OS randomness, so `token_hash` cannot collide across organisations
    /// and there is nothing for a filter to remove — but the reason is not
    /// only that it would be redundant. The token answers **who**, and
    /// nothing else.
    ///
    /// Which organisation the person is *looking at* is on the row rather
    /// than in the token — `current_org_id`, added by M2 and read by
    /// [`Self::current_org_of_session`] — so the client never names one and
    /// switching is a server-side `UPDATE`. A claim bound into the token
    /// would be one its holder could edit, and re-checking it against
    /// membership on every request would make the claim decorative.
    ///
    /// The same reasoning, from the other end, is in `auth::admit`, which is
    /// where the organisation a request acts in is actually decided.
    ///
    /// **M3 answers with the organisation as well as the person**, because
    /// the two come off the same row and splitting them would be a second
    /// read of `user_sessions` on every authenticated request. See
    /// [`Self::session_holder`].
    pub async fn session_holder(
        &self,
        token: &str,
    ) -> Result<Option<(User, Option<crate::org::Org>)>> {
        let hash = fingerprint(token);

        let row = sqlx::query(
            "UPDATE user_sessions
                SET last_seen_at = now(), expires_at = $2
              WHERE token_hash = $1 AND expires_at > now()
          RETURNING user_id, current_org_id",
        )
        .bind(&hash)
        .bind(chrono::Utc::now() + SESSION_LIFETIME)
        .fetch_optional(&self.pool)
        .await
        .context("checking a session")?;

        let Some(row) = row else {
            return Ok(None);
        };
        let who = UserId::from_stored(row.get::<String, _>("user_id"));

        // **The organisation this session is looking at, checked against
        // membership — on this request, not on the one that opened it.**
        //
        // `current_org_id` is a column somebody could have been removed from
        // since it was written, so it is a *claim about the past* until it is
        // checked. `org::of_membership` is what turns it into an `Org`, and
        // produces nothing when the membership has gone. That is why this is
        // done per request rather than cached on the session: a membership
        // revoked while somebody is signed in has to stop working on their
        // next request, not at their next sign-in.
        //
        // **A null `current_org_id` is the same branch**, deliberately, and
        // `20261210120030_sessions_remember_where_they_were.sql` is where
        // that was decided: it is one more way to reach a state this already
        // has to handle, not a new one. Every session that existed before
        // that migration was filled in from `users.org_id`, so after an
        // upgrade a null here means a person with no membership at all, or
        // an organisation deleted out from under a live session.
        let looking_at = match row.get::<Option<String>, _>("current_org_id") {
            Some(wanted) => crate::org::of_membership(&self.pool, who.as_str(), &wanted).await?,
            None => None,
        };

        // The organisation to stamp the row with. The one they are looking
        // at when there is one; their home organisation when there is not,
        // so a `User` always carries a well-formed id — see
        // [`User::viewed_in`], and `home_org` for why a person with no
        // membership at all is unreachable through the product.
        // An `Org` rather than an `OrgId`, for `user_row_by_id`'s reason:
        // that statement joins `principals`, which carries a policy, so the
        // handle has to be keyed to the same answer the `WHERE` is bound to
        // or a person filed next door has no row and every request on a
        // perfectly good session is refused. All three arms resolve one.
        let acting = match &looking_at {
            Some(org) => org.clone(),
            None => match self.home_org(&who).await? {
                Some(org) => org,
                None => crate::org::of_installation(&self.pool).await?,
            },
        };
        let stamp = OrgId::from_stored(acting.as_str().to_string());

        // **Not held to the organisation**, and that is deliberate: a token
        // proves identity, identity is not org-shaped, and somebody whose
        // membership was revoked a moment ago still has to be able to reach
        // `/auth/me` and `/auth/logout` to find out and get out. What they
        // cannot do is read anything — `org` on the principal is `None` and
        // `access::acting_in` refuses.
        //
        // Switched off since this token was last checked: the sessions went
        // then, but belt and braces.
        // `stamp` decides the role as well as the organisation, and the two
        // have to be the same answer: somebody acting in an organisation they
        // are an ordinary member of must not be handed the `admin` they have
        // next door, which every `me.role == "admin"` in `api/` would read.
        Ok(self
            .user_row_by_id(&who, &acting)
            .await?
            .map(|row| user_from_row(row, &stamp))
            .filter(|u| !u.disabled)
            .map(|user| (user, looking_at)))
    }

    /// End one session.
    ///
    /// Keyed by the token hash, which is globally unique, so there is nothing
    /// an organisation would filter — and the only token anyone can present
    /// is one they were given. See [`Self::session_user`].
    pub async fn close_session(&self, token: &str) -> Result<()> {
        sqlx::query("DELETE FROM user_sessions WHERE token_hash = $1")
            .bind(fingerprint(token))
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Clear out what has expired. Nothing depends on this being prompt — an
    /// expired row is already refused — so it is housekeeping, not a deadline.
    ///
    /// **Across every organisation, deliberately.** This is the deployment's
    /// own tidying, not a tenant's: it is run on a timer with no request in
    /// front of it, it reads no row out and returns none to anybody, and an
    /// expired session is already refused everywhere. Scoping it would leave
    /// another organisation's dead rows accumulating with nothing left to
    /// remove them — the same shape as the start-up sweep in `lib.rs`, and
    /// the same reasoning.
    pub async fn sweep_sessions(&self) -> Result<u64> {
        let done = sqlx::query("DELETE FROM user_sessions WHERE expires_at < now()")
            .execute(&self.pool)
            .await?;
        Ok(done.rows_affected())
    }

    // ── settings ───────────────────────────────────────────────────────

    /// Whether somebody has been through onboarding.
    ///
    /// Separate from `installation`, which is written when the organisation is
    /// named — that happens partway through, and the steps after it are
    /// skippable. This records reaching the end, however much was skipped on
    /// the way, so a finished onboarding stays finished.
    pub const ONBOARDED: &'static str = "setup.completed";

    /// Whether *this organisation* has finished setting up.
    ///
    /// Per organisation, not per deployment: the second organisation on an
    /// installation has its own wizard to go through, and inheriting the
    /// first one's "done" would skip it.
    pub async fn onboarded(&self, org: &crate::org::Org) -> Result<bool> {
        Ok(self.org_setting(org, Self::ONBOARDED).await?.is_some())
    }

    pub async fn mark_onboarded(&self, org: &crate::org::Org) -> Result<()> {
        self.set_org_setting(org, Self::ONBOARDED, &chrono::Utc::now().to_rfc3339())
            .await
    }

    /// Which kind of machine this organisation's onboarding is set up around.
    ///
    /// **A setting rather than a column, because `org_settings` is already
    /// the per-organisation onboarding record** — `setup.completed` lives
    /// beside it — and nothing else in the product branches on this. A
    /// migration for one boolean read by one screen would be a table shape to
    /// maintain for ever in exchange for nothing.
    pub const OWN_MACHINE: &'static str = "onboarding.own_machine";

    /// Whether *a computer of their own* was chosen at the onboarding's first
    /// step.
    ///
    /// **False where it was never recorded**, which is every organisation
    /// made before this was written and every one made outside the signup
    /// flow. That is the honest default: renting is what the flow does unless
    /// somebody says otherwise, and it is the path a recorded subscription
    /// has actually taken.
    pub async fn chose_own_machine(&self, org: &crate::org::Org) -> Result<bool> {
        Ok(self.org_setting(org, Self::OWN_MACHINE).await?.as_deref() == Some("true"))
    }

    /// Record which of the two the flow is on, at the moment it is decided.
    ///
    /// Written before the browser leaves for the payment provider, where the
    /// same answer rides in a `sessionStorage` blob that is **single-use**:
    /// `recordAndRent` clears it once the subscription is recorded, which
    /// must stay, because a stale held purchase is how somebody gets charged
    /// twice. Somebody who reloads the return address after that has no blob,
    /// and this is what is left to ask. See `desktop/src/ui/onboarding/
    /// resume.ts`, where a guess in its place sent everybody who had chosen
    /// their own computer to the step after the one they needed.
    ///
    /// Idempotent, and overwritable: the flow can go back to its first step
    /// and change the answer, so this is the answer as of the last hand-off
    /// rather than the first.
    pub async fn record_machine_choice(&self, org: &crate::org::Org, own: bool) -> Result<()> {
        self.set_org_setting(org, Self::OWN_MACHINE, if own { "true" } else { "false" })
            .await
    }

    // ── two kinds of setting, and which you want is a different call ───
    //
    // `settings` belongs to the **deployment**; `org_settings` belongs to an
    // **organisation**. The names differ so that choosing wrongly is visible
    // on the line rather than in a table nobody looked at — see the comment
    // on `20261201130000_settings_per_org.sql` for the inventory and the
    // reasoning.

    /// A setting belonging to this organisation.
    pub async fn org_setting(&self, org: &crate::org::Org, key: &str) -> Result<Option<String>> {
        let row = sqlx::query("SELECT value FROM org_settings WHERE org_id = $1 AND key = $2")
            .bind(org.as_str())
            .bind(key)
            .fetch_optional(self.acting_in(org).pool())
            .await?;
        Ok(row.map(|r| r.get::<String, _>("value")))
    }

    pub async fn set_org_setting(
        &self,
        org: &crate::org::Org,
        key: &str,
        value: &str,
    ) -> Result<()> {
        sqlx::query(
            "INSERT INTO org_settings (org_id, key, value) VALUES ($1, $2, $3)
             ON CONFLICT (org_id, key) DO UPDATE SET value = $3, updated_at = now()",
        )
        .bind(org.as_str())
        .bind(key)
        .bind(value.trim())
        .execute(self.acting_in(org).pool())
        .await?;
        Ok(())
    }

    /// A setting belonging to the whole deployment.
    ///
    /// **Not per organisation, deliberately.** These are the operator's,
    /// not a tenant's: whether telemetry is on, the salt that anonymises it,
    /// which desktop version last delivered it. A tenant that could change
    /// one would be changing a property of somebody else's installation.
    ///
    /// If you are adding a key here, ask whether a second organisation on
    /// this installation would want its own answer. If it would, it belongs
    /// in [`Self::set_org_setting`].
    ///
    /// `unguarded` on both halves, for the reason above made concrete: these
    /// are read and written before there is an organisation to hold them to —
    /// the OAuth client ids a fresh install needs to show its setup screen,
    /// and the telemetry flag. `settings` carries no `org_id` and no policy,
    /// so the guard was never filtering them; what it would do is refuse them
    /// while the installation is still unclaimed.
    pub async fn deployment_setting(&self, key: &str) -> Result<Option<String>> {
        let row = sqlx::query("SELECT value FROM settings WHERE key = $1")
            .bind(key)
            .fetch_optional(&self.pool.unguarded())
            .await?;
        Ok(row.map(|r| r.get::<String, _>("value")))
    }

    /// The other half, and unguarded for the same reason.
    pub async fn set_deployment_setting(&self, key: &str, value: &str) -> Result<()> {
        sqlx::query(
            "INSERT INTO settings (key, value) VALUES ($1, $2)
             ON CONFLICT (key) DO UPDATE SET value = $2, updated_at = now()",
        )
        .bind(key)
        .bind(value.trim())
        .execute(&self.pool.unguarded())
        .await?;
        Ok(())
    }
}

/// Does this password open that row, whichever query found it.
///
/// One copy, reached by both [`Accounts::authenticate`] and
/// [`Accounts::authenticate_person`], because the two differ only in what
/// they look the row up by and everything *after* the lookup is the part
/// that has to be identical. Two copies would be two places for the
/// equal-time hash below to be left out of.
fn password_opens(
    row: Option<sqlx::postgres::PgRow>,
    password: &str,
    viewed_in: &OrgId,
) -> Result<Option<User>> {
    let Some(row) = row else {
        // Hash anyway. Answering a missing username faster than a wrong
        // password is how an unauthenticated caller enumerates accounts
        // with a stopwatch.
        let _ = hash_password("a password that is not anybody's");
        return Ok(None);
    };

    // **`Option`, and a null is not a password that happens to be empty.**
    // `users.password_hash` lost its `not null` in
    // `20261217120000_a_password_once_set_is_never_unset.sql`, because an
    // invited account now has no password until it chooses one. A `get` of
    // `String` would have panicked on the first such row to reach here,
    // which is a 500 on a sign-in attempt rather than a refusal.
    //
    // It falls into the same equal-time arm a username that does not exist
    // lands in, for that arm's reason: *this account has no password yet* is
    // worth knowing to somebody enumerating who has been invited, and the
    // way in that such an account does have is `Way::CodeThenPassword`,
    // which is asked for by address and answers everybody the same.
    let Some(stored) = row.get::<Option<String>, _>("password_hash") else {
        let _ = hash_password("a password that is not anybody's");
        return Ok(None);
    };
    if !verify_password(password, &stored)? {
        return Ok(None);
    }
    let user = user_from_row(row, viewed_in);
    // Switched off reads as a wrong password from outside, for the same
    // reason a missing username does: nothing to enumerate.
    if user.disabled {
        return Ok(None);
    }
    Ok(Some(user))
}

/// A row, read in an organisation.
///
/// **The organisation comes in rather than off the row**, and that is the
/// whole of M3 in one function. `users.org_id` was the single organisation an
/// account belonged to; M3 takes it away because a person can be in several.
/// What a caller actually wants back on the row is the organisation *they
/// asked in*, which only they know. See [`User::viewed_in`].
///
/// **The role comes off the row, and every statement has to put it there.**
/// M3b takes `users.role` away too, so `u.*` no longer carries one and
/// [`role_in`] is what each query projects in its place — bound to the same
/// organisation the caller is stamping the row with, so the two halves of
/// "read in this organisation" cannot disagree.
///
/// `get::<Option<String>, _>` rather than `try_get`, and the difference is
/// the point: a statement that **forgot** the projection panics here, loudly,
/// in the test that runs it; a row whose person genuinely has no membership
/// in that organisation reads as [`NO_ROLE`]. The `try_get(…).ok()` used for
/// `email` and `disabled` above would have turned a forgotten projection into
/// a silent `member` on every row — a mistake no test could fail on, which is
/// the shape this programme keeps finding.
fn user_from_row(r: sqlx::postgres::PgRow, viewed_in: &OrgId) -> User {
    User {
        id: UserId::from_stored(r.get::<String, _>("id")),
        viewed_in: viewed_in.clone(),
        username: r.get("username"),
        slug: r.get("slug"),
        email: r.try_get("email").ok().flatten(),
        role: r
            .get::<Option<String>, _>("role")
            .unwrap_or_else(|| NO_ROLE.to_string()),
        must_change_password: r.get("must_change_password"),
        disabled: r.try_get("disabled").unwrap_or(false),
        // `try_get`, like `disabled` above: not every statement in the crate
        // selects `u.*`, and a row built from a narrower projection should
        // read as "not proven" rather than panic. A row that genuinely has
        // the column and a null in it is the same answer.
        email_proven: r
            .try_get::<Option<chrono::DateTime<chrono::Utc>>, _>("email_proven_at")
            .ok()
            .flatten()
            .is_some(),
    }
}

/// `this account is in the organisation bound to $n`, as a `WHERE` fragment.
///
/// **The replacement for `u.org_id = $n`**, which M3 takes away. "Which
/// organisation is this person in" stops being a column on `users` and
/// becomes `memberships` — one row per person per organisation, which is the
/// only shape that can hold more than one answer.
///
/// **It is the same set of rows on every installation that exists.**
/// `20261208120100_memberships_mirrored.sql` keeps a membership in step with
/// `users.org_id` for every account written through any path, raw inserts
/// included, and `20261208120200_memberships_backfill.sql` filled in the ones
/// that predate it — so `exists(membership)` and `u.org_id = $n` select
/// exactly the same rows today. `upgrade::every_existing_user_gets_the_
/// membership_they_already_had` is that asserted rather than assumed.
///
/// It expects the `users` row to be aliased `u`, which every query here does.
///
/// **Not a second filter on top of the policy.** `memberships` carries the
/// `org_isolation` policy every org-bearing table does, so on the default
/// path this subquery can only ever see the organisation the connection is
/// already set to — which, after M3, is the organisation the request
/// resolved. The two agree by construction.
fn member_of(n: usize) -> String {
    format!("EXISTS (SELECT 1 FROM memberships m WHERE m.user_id = u.id AND m.org_id = ${n})")
}

/// `this account's role in the organisation bound to $n`, as a scalar
/// subquery.
///
/// **The replacement for `u.role`**, which M3b takes away, and the companion
/// to [`member_of`] — the same table, the same pair, the other column. It is
/// aliased `AS role` at every call site so that [`user_from_row`] reads the
/// same column name it always did.
///
/// **A fact about the pair, not about the person.** `users.role` was one
/// scalar for an account, with nowhere to put the second answer when somebody
/// administers one organisation and is an ordinary member of another. That is
/// not a shape the old column could hold, which is why this is the ticket's
/// one behaviour change rather than a mechanical substitution: the role a
/// `User` comes back with is now the role **in the organisation it was read
/// in**. See [`User::role`] and [`User::viewed_in`], which are now the same
/// kind of field.
///
/// **It cannot fan out.** `memberships` is `primary key (user_id, org_id)`
/// and this pins both, so it selects at most one row however many
/// organisations somebody belongs to — which is what makes it safe as a
/// scalar subquery in a projection, and what stops a second membership
/// turning one `User` into two.
///
/// Null when there is no membership, which `user_from_row` reads as the
/// least-privilege role. That is unreachable through any statement here that
/// also carries [`member_of`] — the two select the same pair — and the
/// handful that do not are the ones where the organisation was resolved in
/// Rust first.
fn role_in(n: usize) -> String {
    format!("(SELECT m.role FROM memberships m WHERE m.user_id = u.id AND m.org_id = ${n})")
}

/// What a `User` carries when no membership says otherwise.
///
/// Least privilege, and a value the wire already has a meaning for: `role` is
/// `admin` or `member`, both clients branch on `admin`, and an empty string
/// would be a third value appearing on an API that has only ever sent two.
const NO_ROLE: &str = "member";

/// What proving an address did: whether it took, and what it completed.
///
/// Two answers rather than one because they are two facts, and the caller
/// says something different about each. `proven` is false when the address on
/// the account is no longer the one the code went to, which costs nobody
/// their session; `joined` is the organisations an outstanding invitation
/// has just made them a member of, which is the only moment in the product
/// where a membership appears without an administrator pressing anything.
#[derive(Debug, Default)]
pub struct Proven {
    pub proven: bool,
    pub joined: Vec<crate::invitations::Joined>,
}

/// What [`Accounts::set_first_password`] did.
///
/// **Two outcomes and not a `bool`**, because the second is not a failure of
/// the write — it is the door having shut between the code and the password,
/// and the person in front of it needs a different sentence from the one a
/// too-short password gets.
#[derive(Debug)]
pub enum FirstPassword {
    /// Written. The address is proven and anything waiting on it joined.
    Chosen {
        joined: Vec<crate::invitations::Joined>,
    },
    /// This account is not one a first password can be set on any more: it
    /// has had one since the code went out, it has been switched off, its
    /// address has changed, or it has gone.
    NotTheirs,
}

/// What [`Accounts::create_signup_user`] did.
///
/// **Two outcomes and not a `Result`**, because the second is not a failure:
/// an address that already has an account is an ordinary thing for a stranger
/// to type, and on this path it is answered exactly as a new one is.
///
/// **Nothing hangs off [`Self::AlreadyAnAccount`]** — no username, no
/// account, no hint about whether it has a password. That is what keeps the
/// caller honest: a variant carrying a value is a variant somebody can be
/// tempted to put in a response, and the one guarantee this endpoint rests on
/// is that its answer does not depend on what was found.
///
/// **Two and not three.** A `NoUsernameFree` lived here for one commit,
/// carrying "this address can have no account" to a 409 — and a third
/// outcome on this endpoint is a third *answer*, which is a channel for
/// telling one address from another whatever the sentence attached to it
/// says. It is gone because the condition behind it is gone:
/// `username_with_own_id` cannot be taken, so there is no address a username
/// cannot be found for.
///
/// `FirstPassword` above is the shape and the precedent.
#[derive(Debug)]
pub enum SignedUp {
    /// A new account, with no password and no membership.
    Created(crate::invitations::Account),
    /// The address already has an account here. Nothing was written.
    AlreadyAnAccount,
}

/// Stamp the proof, and complete whatever was waiting on it.
///
/// **Two callers, one transaction each, and they must not drift.**
/// [`Accounts::prove_email`] reaches it when a `password+code` challenge
/// comes back, and [`Accounts::set_first_password`] reaches it when the
/// first sign-in of a brand-new account completes. Both have to leave the
/// same rows in the same state, and a second copy of these two statements
/// would be a second chance for one of them to forget `complete_for`.
///
/// `conn` rather than a pool, so the caller decides what else is in the
/// transaction. Both of them put something else in it.
async fn prove_email_in(
    conn: &mut sqlx::PgConnection,
    id: &UserId,
    address: &str,
) -> Result<Proven> {
    let done = sqlx::query(
        "UPDATE users SET email_proven_at = now() \
          WHERE id = $1 AND lower(email) = lower($2)",
    )
    .bind(id.as_str())
    .bind(address.trim())
    .execute(&mut *conn)
    .await
    .context("recording a proven address")?;

    // **Only when the address was actually proven.** `rows_affected` is
    // zero when the address on the row is no longer the one the code went
    // to, and an invitation must never complete on the strength of a
    // proof that did not happen.
    let joined = if done.rows_affected() == 1 {
        crate::invitations::complete_for(&mut *conn, id, address).await?
    } else {
        Vec::new()
    };

    Ok(Proven {
        proven: done.rows_affected() == 1,
        joined,
    })
}

/// What `create_user` allows a username to be, in characters.
const USERNAME_LIMIT: usize = 64;

/// The readable part of a username: the address, cleaned of what a username
/// may not hold and cut to what the column will take.
///
/// **Lossy, and that is the whole of why [`username_with_own_id`] exists.**
/// It drops `+` and everything else outside the set below, and it truncates
/// — so `ana+@acme.com` and `ana++@acme.com` reduce to one string, and so do
/// two addresses that differ only after the sixty-fourth character. It is a
/// readable label derived from the address, not an identity: nothing may
/// depend on two addresses reducing to two names, because they do not.
fn readable_part_of(address: &str, room: usize) -> String {
    let cleaned: String = address
        .trim()
        .to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric() || matches!(c, '.' | '_' | '-' | '@'))
        .collect();
    // Every address that reaches here has passed `check_address`, so it has
    // a local part. `member` is for the one that filtered down to nothing —
    // an address made entirely of characters a username may not hold.
    let base = if cleaned.is_empty() {
        "member"
    } else {
        &cleaned
    };
    base.chars().take(room).collect()
}

/// A username for somebody known by address: **the address itself, where it
/// fits.**
///
/// `users.username` allows `@` and `.` — `20260929120000_people_teams_and_paths.sql`
/// says in as many words that usernames "may yet become email addresses" —
/// and `users_by_username` and `users_by_email` are both unique across the
/// installation, so using the address makes the two constraints coincide and
/// there is normally no collision at all.
///
/// **It is a first choice and not the only one.** It can be taken: the two
/// indexes disagree when somebody holds `kevin@example.com` as a username
/// with a different address on their account, and
/// [`readable_part_of`] is lossy besides. [`username_with_own_id`] is where
/// a caller goes when it is, and it is the one that cannot be.
pub(crate) fn username_for(address: &str) -> String {
    readable_part_of(address, USERNAME_LIMIT)
}

/// How many **numbered** usernames come before the one that cannot be taken.
///
/// Numbering is what makes a second person at a taken username
/// `ana@acme.com_2` rather than `ana@acme.com_u_01k…`, and it is worth
/// keeping for the ordinary collision — somebody holding `kevin@example.com`
/// as a username with a different address on their account, which is why
/// numbering was written in the first place. What it may not be is the *end*
/// of the list: see [`usernames_for`].
const MOST_NUMBERED: u32 = 20;

/// The names an account may be filed under, in the order they are tried.
///
/// **The readable ones, and then one that cannot be taken.** This is the
/// whole of the fix for an oracle, so it is worth being exact about which
/// part does the work. The first twenty-one are derived from the address and
/// a caller can fill every one of them: `readable_part_of` drops `+` and
/// truncates, so as many addresses as anybody likes reduce to one name. The
/// loops that used to run on them answered differently once they ran out,
/// and "ran out" is a fact about **rows the caller did not write** — fill
/// nineteen of the twenty and somebody else's row decides the twentieth,
/// which reads back as *an address beginning with these characters is
/// registered here*.
///
/// The last name carries `id`, which is minted for the row about to be
/// written and held by nothing else. So there is no sequence of requests
/// that reaches the end of this list, and no exhaustion for a status to
/// disclose. `api::auth::tests::no_row_the_caller_did_not_write_changes_what_signup_answers`
/// is what holds it.
///
/// `Access::provision_principal_on` does the same thing to the *slug* for
/// the same reason, and the two have to be fixed together: `ft_core::slug`
/// is lossier than this, so fixing one would leave the other reachable on a
/// cheaper class of address.
pub(crate) fn usernames_for<'a>(
    address: &'a str,
    id: &'a UserId,
) -> impl Iterator<Item = String> + 'a {
    let numbered = (1..MOST_NUMBERED).map(move |attempt| {
        let suffix = format!("_{}", attempt + 1);
        let room = USERNAME_LIMIT.saturating_sub(suffix.chars().count());
        format!("{}{suffix}", readable_part_of(address, room))
    });
    std::iter::once(username_for(address))
        .chain(numbered)
        // Lazily: the ordinary signup never reaches it, and the point of it
        // is the id rather than the string.
        .chain(std::iter::once_with(move || {
            username_with_own_id(address, id)
        }))
}

/// The same label with **this account's own id** where a number used to be.
///
/// **A username no second request can be asking for, which is the property
/// the numbered loop this replaces did not have.** `id` is minted by the
/// caller for the row it is about to write and nothing else in the
/// installation holds it, so this name is free unless the same id is
/// written twice — and the alternative, a counter, gives up after a fixed
/// number of tries at names a caller *can* fill, which is an outcome a
/// caller can reach by choosing addresses.
///
/// What it costs is the readable half: a person who lands here is known by
/// `ana@acme.com_u_01k…` rather than by their address. That is the price of
/// a name that is always available, and it is paid only by the addresses
/// that previously had no name at all.
pub(crate) fn username_with_own_id(address: &str, id: &UserId) -> String {
    let id = id.as_str();
    // The id, whole, is what carries the guarantee — so the readable part
    // takes what is left rather than the other way round.
    let room = USERNAME_LIMIT.saturating_sub(id.chars().count() + 1);
    format!("{}_{}", readable_part_of(address, room), id)
}

/// An address, trimmed, or the sentence saying what is wrong with it.
///
/// **One copy of three sentences.** `create_user`, `set_email` and
/// `invitations::Invitations::invite` all ask the same question of the same
/// value, and three copies of a refusal is three places for the product's
/// voice to drift. Customer-facing strings belong in one place per feature;
/// these are the account path's, and they are here because this is where the
/// column lives.
///
/// **Shaped, not validated.** Anything stricter rejects addresses that work
/// — plus signs, dots, new top-level domains — and the only test that settles
/// it is sending a message, which this installation may not yet be able to
/// do.
pub(crate) fn check_address(email: &str) -> Result<&str> {
    let email = email.trim();
    anyhow::ensure!(!email.is_empty(), "a person needs an email address");
    anyhow::ensure!(email.chars().count() <= 254, "that address is too long");
    anyhow::ensure!(
        email.split_once('@').is_some_and(|(before, after)| {
            !before.is_empty() && after.contains('.') && !after.starts_with('.')
        }),
        "that does not look like an email address"
    );
    Ok(email)
}

/// Whether a database error is the email index refusing a second copy.
fn is_duplicate_email(e: &sqlx::Error) -> bool {
    e.as_database_error()
        .and_then(|d| d.constraint())
        .is_some_and(|c| c == "users_by_email")
}

/// A password for somebody else to replace: long, from the same alphabet as a
/// token, readable enough to be passed on by hand.
fn temporary_password() -> String {
    mint_token().chars().take(20).collect()
}

/// Long enough to be worth having, with nothing else asked of it.
///
/// For passwords a person picks: the wizard, and `firetower passwd`. What the
/// environment seeds is exempt — see [`MINIMUM_PASSWORD`].
pub fn check_password(password: &str) -> Result<()> {
    anyhow::ensure!(
        password.chars().count() >= MINIMUM_PASSWORD,
        "a password needs at least {MINIMUM_PASSWORD} characters"
    );
    Ok(())
}

/// argon2id, with a random salt this generates and stores in the result.
pub fn hash_password(password: &str) -> Result<String> {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|e| anyhow::anyhow!("hashing a password: {e}"))
}

pub fn verify_password(password: &str, stored: &str) -> Result<bool> {
    let parsed =
        PasswordHash::new(stored).map_err(|e| anyhow::anyhow!("reading a stored password: {e}"))?;
    Ok(Argon2::default()
        .verify_password(password.as_bytes(), &parsed)
        .is_ok())
}

/// 32 bytes of OS randomness, in the alphabet that survives a URL.
fn mint_token() -> String {
    use password_hash::rand_core::RngCore;

    let mut bytes = [0u8; 32];
    OsRng.fill_bytes(&mut bytes);

    const ALPHABET: &[u8] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
    bytes
        .iter()
        .map(|b| ALPHABET[*b as usize % ALPHABET.len()] as char)
        .collect()
}

/// SHA-256, hex. What is stored for a session token.
///
/// No salt and no work factor: this is 32 bytes of randomness rather than
/// something a person chose, so there is no dictionary to run and nothing a
/// slow hash would buy.
/// What a session row stores instead of the token.
///
/// `pub(crate)` so that `upgrade` can plant a session the way an installation
/// already holds one — before the migrations run, which is the only shape of
/// upgrade test that can fail.
pub(crate) fn fingerprint(token: &str) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(token.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Db;

    async fn accounts() -> Accounts {
        let db = Db::open_for_test().await.unwrap();
        Accounts::new(db.pool().clone())
    }

    /// The same, for a test that stands up a **second** organisation.
    ///
    /// **Why the guard comes off, and why only here.** Slice D holds every
    /// statement to the organisation its handle belongs to, and these methods
    /// take the organisation as an *argument* while running on the
    /// installation's handle — so a call that writes `org_second` through an
    /// installation that is `org_first` is refused by the policy. In
    /// production the two cannot disagree: an installation has exactly one
    /// organisation, so the argument is always the handle's own. In a test
    /// that plants a neighbour they disagree by construction.
    ///
    /// It does not weaken what these tests check. Every one of them is a
    /// negative about the `WHERE org_id = $1` in the query, the same layer
    /// `isolation::surfaces` covers and for the same reason — with the policy
    /// in force the database would answer them whether or not the filter was
    /// there. `isolation::rls` is where the policy is the subject.
    ///
    /// When slice E makes a second organisation reachable by a request, these
    /// methods take a `Scoped` instead of an `Org` and this helper goes.
    async fn accounts_across_organisations() -> Accounts {
        let db = Db::open_for_test().await.unwrap();
        Accounts::new(db.pool().unguarded())
    }

    /// The organisation this installation was seeded with — what a request on
    /// it would be acting in, resolved the way `auth::admit` resolves it.
    async fn home(accounts: &Accounts) -> crate::org::Org {
        accounts.org().await.unwrap()
    }

    /// An installation that has been claimed, with its organisation.
    ///
    /// `open_for_test_owned` rather than `open_for_test`: the first
    /// administrator is what writes the `installation` row, and without it
    /// there is no organisation for these to act in.
    async fn claimed() -> (Accounts, crate::org::Org) {
        let (db, _admin) = Db::open_for_test_owned().await.unwrap();
        let accounts = Accounts::new(db.pool().clone());
        let org = crate::org::Org::resolved(db.org().await.unwrap());
        (accounts, org)
    }

    /* ── The door the first sign-in opens, and what keeps it shut ───── */

    /// **The single assertion the whole code-first first sign-in rests on.**
    ///
    /// The way in is open to an account whose `has_had_a_password` is false.
    /// If an administrator can put an account back into that state, then
    /// mailbox access is account takeover for anybody they can reach — which
    /// is strictly worse than the credential hand-over the feature replaces.
    ///
    /// So the transition is one-way, and this drives all four ways somebody
    /// could try to reverse it. Three of them are the paths a product has:
    /// setting a password, resetting one, and a password being replaced by
    /// its owner. The fourth is the one no handler guards — raw SQL, which is
    /// what an administrator in `psql` and a migration written later both
    /// are — and the database refuses it.
    #[tokio::test]
    async fn a_password_once_had_can_never_be_unhad() {
        let (accounts, org) = claimed().await;
        let (sam, _) = accounts
            .create_user(
                &org,
                "sam",
                "sam@westlabs.com",
                "member",
                crate::billing::seats::Allowance::Unlimited,
            )
            .await
            .expect("somebody with a password");

        let open = |accounts: Accounts| async move {
            accounts
                .account_without_a_password_at("sam@westlabs.com")
                .await
                .expect("asking whether the door is open")
                .is_some()
        };

        assert!(
            !open(accounts.clone()).await,
            "the door is shut for an account that was made with a password"
        );

        // An administrator resetting it. This is the documented way to
        // rescue somebody whose relay is not delivering, so it is the
        // reversal most likely to be attempted.
        accounts
            .reset_password(&org, &sam.id)
            .await
            .expect("an administrator resets it");
        assert!(
            !open(accounts.clone()).await,
            "a reset leaves them with a password they did not choose, which \
             is the state this way in must never be opened for"
        );

        // The password being replaced by its owner.
        accounts
            .set_password(&org, &sam.id, "a-password-of-his-own")
            .await
            .expect("he chooses his own");
        assert!(!open(accounts.clone()).await);

        // **The hash taken away entirely**, which is the difference between
        // *has no password now* and *has never had one*. No handler does
        // this today; the point is that the column does not follow the hash.
        sqlx::query("UPDATE users SET password_hash = NULL WHERE id = $1")
            .bind(sam.id.as_str())
            .execute(&accounts.pool.unguarded())
            .await
            .expect("the database allows a password to be taken away");
        assert!(
            !open(accounts.clone()).await,
            "clearing the password must not reopen the door. This is the \
             whole difference between `has no password` and `has never had one`"
        );

        // And the column itself, which is the only thing left to try.
        let refused = sqlx::query("UPDATE users SET has_had_a_password = FALSE WHERE id = $1")
            .bind(sam.id.as_str())
            .execute(&accounts.pool.unguarded())
            .await
            .expect_err("the database refuses to unset it");
        assert!(
            format!("{refused}").contains("cannot be unset"),
            "the refusal should say what it is protecting: {refused}"
        );
        assert!(!open(accounts).await);
    }

    /// **The check constraint, which is what the trigger is checked by.**
    ///
    /// The trigger sets `has_had_a_password` on any write of a hash, and the
    /// constraint says a row cannot hold one with the door open. The second
    /// is not a restatement of the first: it is what turns *the trigger was
    /// dropped, or was never reached* from a silent wrong answer into a
    /// refused write.
    ///
    /// Driven by writing the one row the trigger cannot prevent — an
    /// `INSERT` that names both columns and contradicts itself. With the
    /// trigger in place the hash wins and the row is corrected; this asserts
    /// the correction, and then drops the trigger and asserts the refusal,
    /// which is the state the constraint is actually for.
    #[tokio::test]
    async fn a_row_cannot_hold_a_password_with_the_door_open() {
        let (accounts, org) = claimed().await;
        let pool = accounts.pool.unguarded();

        // Two accounts to write over, and they are **invited** ones. An
        // account that already has a password cannot be written this way at
        // all — the trigger's other branch refuses `true` back to `false`
        // before the constraint is reached, which
        // `a_password_once_had_can_never_be_unhad` is about. What is left to
        // guard is the row that starts with the door open and is given a
        // hash while something insists the door stays open.
        //
        // `users.id` references `principals`, so these are real people
        // rather than ids invented here.
        let corrected = accounts
            .create_invited_user(&org, "corrected@westlabs.com", "member")
            .await
            .expect("somebody invited");
        let refused_on = accounts
            .create_invited_user(&org, "refused@westlabs.com", "member")
            .await
            .expect("somebody else invited");

        // With the trigger: the contradiction is corrected rather than
        // stored, because a hash is the thing that decides. The `UPDATE`
        // names both columns and disagrees with itself.
        sqlx::query(
            "UPDATE users SET password_hash = 'x', has_had_a_password = FALSE WHERE id = $1",
        )
        .bind(&corrected.id)
        .execute(&pool)
        .await
        .expect("the trigger corrects it rather than refusing");
        let open: bool =
            sqlx::query_scalar("SELECT NOT has_had_a_password FROM users WHERE id = $1")
                .bind(&corrected.id)
                .fetch_one(&pool)
                .await
                .expect("the row");
        assert!(
            !open,
            "a row written with a hash must come out with the door shut, \
             whatever the writer said about the column"
        );

        // Without it: refused, which is what stops the trigger going away
        // quietly. The drop is local to this test's own schema.
        sqlx::query("DROP TRIGGER users_a_password_is_remembered ON users")
            .execute(&pool)
            .await
            .expect("dropping it here");
        let refused = sqlx::query(
            "UPDATE users SET password_hash = 'x', has_had_a_password = FALSE WHERE id = $1",
        )
        .bind(&refused_on.id)
        .execute(&pool)
        .await
        .expect_err("the constraint refuses what the trigger would have fixed");
        assert!(
            format!("{refused}").contains("users_with_a_password_have_had_one"),
            "and names the constraint, so whoever hits it can find it: {refused}"
        );
    }

    /// **The other half: the door is genuinely open for the account the
    /// feature is for.**
    ///
    /// Without this, every assertion above would pass on a build where
    /// `account_without_a_password_at` answered `None` to everything — which
    /// is a feature that does not work rather than a door that is shut.
    ///
    /// Three more things are pinned here because each is a way the account
    /// could be made wrong: it has **no hash at all** (so no password was
    /// minted and quietly withheld), it is **not** asked to change a password
    /// it never had, and **it cannot sign in with one**.
    #[tokio::test]
    async fn an_invited_account_has_no_password_and_the_door_is_open_for_it() {
        let (accounts, org) = claimed().await;
        let made = accounts
            .create_invited_user(&org, "sam@westlabs.com", "member")
            .await
            .expect("an account for somebody invited");

        let found = accounts
            .account_without_a_password_at("sam@westlabs.com")
            .await
            .expect("asking")
            .expect("the door is open for an invited account");
        assert_eq!(found.0.as_str(), made.id);
        assert_eq!(found.1, "sam@westlabs.com");

        let (hash, must_change, had): (Option<String>, bool, bool) = sqlx::query_as(
            "SELECT password_hash, must_change_password, has_had_a_password \
               FROM users WHERE id = $1",
        )
        .bind(&made.id)
        .fetch_one(&accounts.pool.unguarded())
        .await
        .expect("the row");
        assert_eq!(
            hash, None,
            "no password was minted. One that is generated and never returned \
             still shuts this door, and the feature would be inert in a way \
             that looks like it works"
        );
        assert!(
            !had,
            "and the column says so, which is what the way in reads"
        );
        assert!(
            !must_change,
            "there is no password somebody else chose, so there is nothing to \
             make them replace"
        );

        // And no password opens it, including the empty one.
        for tried in ["", "password", "sam@westlabs.com"] {
            assert!(
                accounts
                    .authenticate_person(&made.username, tried)
                    .await
                    .expect("asking")
                    .is_none(),
                "an account with no hash must not be signed into with {tried:?}"
            );
        }
    }

    /// **Choosing a first password does three things in one transaction**,
    /// and the third is the one a test of the write alone would miss.
    #[tokio::test]
    async fn a_first_password_proves_the_address_it_was_sent_to() {
        let (accounts, org) = claimed().await;
        let made = accounts
            .create_invited_user(&org, "sam@westlabs.com", "member")
            .await
            .expect("an invited account");
        let sam = UserId::from_stored(made.id.clone());

        let out = accounts
            .set_first_password(&sam, "sam@westlabs.com", "his-own-password")
            .await
            .expect("the first password this account has had");
        assert!(matches!(out, FirstPassword::Chosen { .. }));

        let user = accounts
            .user_by_id(&sam)
            .await
            .unwrap()
            .expect("he is still here");
        assert!(
            user.email_proven,
            "proving the address is the point of the way, and it is what \
             `require_proven_email` reads"
        );
        assert!(!user.must_change_password);

        // The password is his, and it works.
        assert!(accounts
            .authenticate_person(&made.username, "his-own-password")
            .await
            .expect("asking")
            .is_some());

        // And the door has shut behind him.
        assert!(accounts
            .account_without_a_password_at("sam@westlabs.com")
            .await
            .unwrap()
            .is_none());
    }

    /// **The race, resolved in the database rather than in a handler.**
    ///
    /// An administrator resetting a password while somebody is reading their
    /// code, or one code answered twice from two browsers, both arrive here:
    /// a second `set_first_password` on an account that now has one. It is
    /// refused by the `WHERE NOT has_had_a_password` in the statement itself,
    /// so there is no read-then-write window for either to slip through.
    #[tokio::test]
    async fn a_first_password_is_refused_once_the_account_has_one() {
        let (accounts, org) = claimed().await;
        let made = accounts
            .create_invited_user(&org, "sam@westlabs.com", "member")
            .await
            .expect("an invited account");
        let sam = UserId::from_stored(made.id.clone());

        accounts
            .set_first_password(&sam, "sam@westlabs.com", "his-own-password")
            .await
            .expect("the first one");

        let again = accounts
            .set_first_password(&sam, "sam@westlabs.com", "somebody-elses-idea")
            .await
            .expect("asking is not an error");
        assert!(
            matches!(again, FirstPassword::NotTheirs),
            "a second first password is not a thing"
        );

        // And nothing moved: the password he chose is still the one that works.
        assert!(accounts
            .authenticate_person(&made.username, "his-own-password")
            .await
            .expect("asking")
            .is_some());
        assert!(accounts
            .authenticate_person(&made.username, "somebody-elses-idea")
            .await
            .expect("asking")
            .is_none());
    }

    /// **A code proves the address it was sent to and no other**, which is
    /// `prove_email`'s rule applied one step earlier.
    ///
    /// If the address changes between the code going out and the password
    /// coming back, the proof is of somebody else's mailbox — so nothing
    /// happens, and that includes the password, because the authority for
    /// writing it *is* that proof.
    ///
    /// ## The state is written directly, and that is the finding
    ///
    /// `set_email` filters by membership, and **an invited account has
    /// none** until the address is proven. So there is no path through the
    /// product today by which an administrator can move the address of an
    /// account that is part-way through its first sign-in, and this test
    /// could not reach its own premise through a handler.
    ///
    /// Written with `UPDATE` rather than deleted as unreachable, because
    /// what it guards is one scoping change away: the day `set_email` stops
    /// needing a membership — which is what a per-organisation principal
    /// would do — this becomes reachable, and the check that refuses it is
    /// already here and already driven.
    #[tokio::test]
    async fn a_first_password_is_refused_if_the_address_moved_under_it() {
        let (accounts, org) = claimed().await;
        let made = accounts
            .create_invited_user(&org, "sam@westlabs.com", "member")
            .await
            .expect("an invited account");
        let sam = UserId::from_stored(made.id.clone());

        // The premise, through a handler, is refused — see above.
        assert!(accounts
            .set_email(&org, &sam, "someone-else@westlabs.com")
            .await
            .is_err());
        sqlx::query("UPDATE users SET email = $2 WHERE id = $1")
            .bind(sam.as_str())
            .bind("someone-else@westlabs.com")
            .execute(&accounts.pool.unguarded())
            .await
            .expect("the address moves under them");

        let out = accounts
            .set_first_password(&sam, "sam@westlabs.com", "his-own-password")
            .await
            .expect("asking is not an error");
        assert!(
            matches!(out, FirstPassword::NotTheirs),
            "the code reached a mailbox that is not this account's any more"
        );

        // Nothing was written, so the door is still open for whoever can
        // read the address the account actually holds.
        assert!(accounts
            .account_without_a_password_at("someone-else@westlabs.com")
            .await
            .unwrap()
            .is_some());
    }

    /// An account switched off between the code and the password.
    ///
    /// `answer_challenge` makes the same check at the other end of the same
    /// gap, and for the same reason: offboarding that completes while a code
    /// is in flight must not be undone by the code.
    ///
    /// **Written directly, for the reason the address test above gives in
    /// full**: `set_disabled` filters by membership and an invited account
    /// has none, so the product cannot reach this state today either. The
    /// check is what makes that stay safe when it can.
    #[tokio::test]
    async fn a_first_password_is_refused_for_an_account_switched_off() {
        let (accounts, org) = claimed().await;
        let made = accounts
            .create_invited_user(&org, "sam@westlabs.com", "member")
            .await
            .expect("an invited account");
        let sam = UserId::from_stored(made.id.clone());

        assert!(accounts.set_disabled(&org, &sam, true).await.is_err());
        sqlx::query("UPDATE users SET disabled = TRUE WHERE id = $1")
            .bind(sam.as_str())
            .execute(&accounts.pool.unguarded())
            .await
            .expect("they are switched off");

        assert!(
            matches!(
                accounts
                    .set_first_password(&sam, "sam@westlabs.com", "his-own-password")
                    .await
                    .expect("asking is not an error"),
                FirstPassword::NotTheirs
            ),
            "somebody switched off has no way in, and this is not an exception"
        );
        assert!(
            accounts
                .account_without_a_password_at("sam@westlabs.com")
                .await
                .unwrap()
                .is_none(),
            "nor are they offered a code in the first place"
        );
    }

    /// **`POST /api/v1/users` is deliberately unchanged, and this says so.**
    ///
    /// Adding somebody directly mints a password and hands it over: that is
    /// what it is for, and it is the answer on a deployment that cannot send
    /// email at all. The consequence is that the code-first door is shut for
    /// anybody added that way, for ever — which is correct, and is here as a
    /// decision rather than as something nobody noticed.
    ///
    /// The two acts now differ in a way an administrator can see, and this
    /// is that difference driven.
    #[tokio::test]
    async fn adding_somebody_directly_hands_over_a_password_and_shuts_the_door() {
        let (accounts, org) = claimed().await;

        let (added, password) = accounts
            .create_user(
                &org,
                "sam",
                "sam@westlabs.com",
                "member",
                crate::billing::seats::Allowance::Unlimited,
            )
            .await
            .expect("somebody added in People");
        assert!(
            !password.is_empty(),
            "the password is the whole point of this path, and is handed over"
        );
        assert!(added.must_change_password, "because somebody else chose it");
        assert!(
            accounts
                .account_without_a_password_at("sam@westlabs.com")
                .await
                .unwrap()
                .is_none(),
            "so the first sign-in is not available to them, now or ever"
        );

        // The control, so this is a statement about the *path* rather than
        // about the fixture: the other way of making an account leaves the
        // door open.
        let invited = accounts
            .create_invited_user(&org, "ana@westlabs.com", "member")
            .await
            .expect("somebody invited");
        assert!(invited.made_now);
        assert!(accounts
            .account_without_a_password_at("ana@westlabs.com")
            .await
            .unwrap()
            .is_some());
    }

    /// The invariant `principals` exists for.
    ///
    /// An exception written on somebody else's workspace — `{"u/ana": "writer"}`
    /// — outlives Ana entirely, because nothing in the database can reach into a
    /// JSON blob to clean it up. If her slug were reissued, the next Ana would
    /// inherit a stranger's access silently, and the workspace's owner would see
    /// nothing change. The retired principal is what makes that impossible.
    /// One mailbox, one account, whatever the capitalisation.
    ///
    /// `Kevin@westlabs.com` and `kevin@westlabs.com` are the same inbox, and
    /// somebody signing up twice by shifting a key is a support ticket nobody
    /// should have to answer.
    #[tokio::test]
    async fn an_address_belongs_to_one_person() {
        let (db, _admin) = Db::open_for_test_owned().await.unwrap();
        let accounts = Accounts::new(db.pool().clone());
        let org = crate::org::Org::resolved(db.org().await.unwrap());

        accounts
            .create_user(
                &org,
                "ana",
                "ana@westlabs.com",
                "member",
                crate::billing::seats::Allowance::Unlimited,
            )
            .await
            .unwrap();

        let refused = accounts
            .create_user(
                &org,
                "ana2",
                "Ana@Westlabs.com",
                "member",
                crate::billing::seats::Allowance::Unlimited,
            )
            .await
            .expect_err("the same mailbox, shouted");
        assert!(
            refused.to_string().contains("already somebody's"),
            "{refused}"
        );

        // And an address is still optional for whoever was here first.
        let first = accounts
            .user_by_name(&accounts.org().await.unwrap(), "admin")
            .await
            .unwrap()
            .unwrap();
        assert!(first.email.is_none(), "nothing was invented for them");

        let now = accounts
            .set_email(&home(&accounts).await, &first.id, "  kevin@westlabs.com ")
            .await
            .unwrap();
        assert_eq!(now.email.as_deref(), Some("kevin@westlabs.com"), "trimmed");

        let refused = accounts
            .set_email(&home(&accounts).await, &first.id, "not-an-address")
            .await
            .expect_err("shaped like nothing");
        assert!(refused.to_string().contains("email address"), "{refused}");
    }

    #[tokio::test]
    async fn a_slug_is_never_issued_twice() {
        let (db, _admin) = Db::open_for_test_owned().await.unwrap();
        let accounts = Accounts::new(db.pool().clone());
        let org = crate::org::Org::resolved(db.org().await.unwrap());

        let first = accounts
            .create_user(
                &org,
                "ana",
                "ana@example.test",
                "member",
                crate::billing::seats::Allowance::Unlimited,
            )
            .await
            .unwrap()
            .0;
        assert_eq!(first.slug, "ana");

        accounts
            .delete_user(&home(&accounts).await, &first.id)
            .await
            .unwrap();

        // The account is gone; the identity is not.
        assert!(accounts
            .user_by_name(&accounts.org().await.unwrap(), "ana")
            .await
            .unwrap()
            .is_none());
        let retired: (String, Option<chrono::DateTime<chrono::Utc>>) =
            sqlx::query_as("SELECT slug, retired_at FROM principals WHERE id = $1")
                .bind(first.id.as_str())
                .fetch_one(db.pool())
                .await
                .unwrap();
        assert_eq!(retired.0, "ana");
        assert!(retired.1.is_some(), "retired, not deleted");

        // So the next Ana is a different person, and is named like one.
        let second = accounts
            .create_user(
                &org,
                "ana",
                "ana@example.test",
                "member",
                crate::billing::seats::Allowance::Unlimited,
            )
            .await
            .unwrap()
            .0;
        assert_eq!(second.slug, "ana_2");
        assert_ne!(second.id.as_str(), first.id.as_str());
    }

    /// A grant naming somebody who has left resolves to nothing rather than to
    /// access — the row survives, because it references a principal, but they
    /// have no `users` row for `directory_access` to join.
    #[tokio::test]
    async fn a_grant_to_somebody_who_left_reaches_nothing() {
        let (db, admin) = Db::open_for_test_owned().await.unwrap();
        let accounts = Accounts::new(db.pool().clone());
        let access = crate::access::Access::new(db.pool().clone());
        let org = crate::org::Org::resolved(db.org().await.unwrap());
        let admin = UserId::from_stored(admin);

        let ana = accounts
            .create_user(
                &org,
                "ana",
                "ana@example.test",
                "member",
                crate::billing::seats::Allowance::Unlimited,
            )
            .await
            .unwrap()
            .0;
        let shelf = access
            .create_directory(&org, "Shelf", &admin, &[])
            .await
            .unwrap();
        access
            .set_grant(
                shelf.id.as_str(),
                crate::access::SubjectKind::Person,
                ana.id.as_str(),
                crate::access::Level::Writer,
                &admin,
            )
            .await
            .unwrap();
        assert!(access
            .level_on(ana.id.as_str(), shelf.id.as_str())
            .await
            .unwrap()
            .is_some());

        accounts
            .delete_user(&home(&accounts).await, &ana.id)
            .await
            .unwrap();

        assert_eq!(
            access
                .level_on(ana.id.as_str(), shelf.id.as_str())
                .await
                .unwrap(),
            None,
            "the identity survives; the access does not"
        );
    }

    /// A slug is freed when its row goes, so anything still filed at
    /// `u/<their slug>` would be handed to the next person who slugs the same
    /// way. This is the test for the sweep that stops that.
    #[tokio::test]
    async fn nothing_is_left_behind_at_a_deleted_persons_root() {
        let (db, admin) = Db::open_for_test_owned().await.unwrap();
        let accounts = Accounts::new(db.pool().clone());
        let org = crate::org::Org::resolved(db.org().await.unwrap());
        let ana = accounts
            .create_user(
                &org,
                "ana",
                "ana@example.test",
                "member",
                crate::billing::seats::Allowance::Unlimited,
            )
            .await
            .unwrap()
            .0
            .id;

        // A machine she added, and a credential she authorized.
        let host = db.ensure_test_host("fire-01", ana.as_str()).await.unwrap();
        assert_eq!(host.path.as_str(), "u/ana/fire_01");
        let vault =
            crate::vault::Vault::new(db.pool().clone(), crate::vault::crypto::RootKey::generate());
        vault
            .put(
                crate::vault::Key::of(
                    &crate::org::Org::resolved(org.as_str()),
                    crate::vault::GIT,
                    "github",
                    ana.as_str(),
                ),
                "a-token",
                "test setup",
            )
            .await
            .unwrap();

        accounts
            .delete_user(&home(&accounts).await, &ana)
            .await
            .unwrap();

        // The machine was at her own root, so it goes with her. It used to be
        // swept into `d/shared` on the grounds that compute is real — but that
        // is handing something personal to the organisation without asking,
        // and what is at `u/<them>/…` is theirs. The server itself is
        // untouched; this is a row, and whoever wants it back adds it again.
        assert!(db.host_by_name("fire-01").await.unwrap().is_none());

        // Her token goes. Nothing else can open it, and a credential nobody can
        // rotate is worse than no credential.
        assert!(!vault
            .holds(crate::vault::Key::of(
                &crate::org::Org::resolved(org.as_str()),
                crate::vault::GIT,
                "github",
                ana.as_str()
            ))
            .await
            .unwrap());

        // And the next `ana` inherits nothing, which is the whole point.
        let again = accounts
            .create_user(
                &org,
                "ana",
                "ana@example.test",
                "member",
                crate::billing::seats::Allowance::Unlimited,
            )
            .await
            .unwrap()
            .0
            .id;
        assert!(db
            .hosts_for(again.as_str(), crate::access::Level::Viewer)
            .await
            .unwrap()
            .iter()
            .all(|h| h.path.as_str() != "u/ana/fire_01"));
        drop(admin);
    }

    /// Offboarding the founding administrator must not take the machine that
    /// was the control plane's own container, nor what ran on it.
    ///
    /// The row is filed at `u/<them>/localhost` because the control plane used
    /// to register its own process at boot and had nobody else to file it
    /// under. The sweep above deletes the machines at somebody's own root, and
    /// `workspaces.host_id` cascades into `sessions` and `sessions` into
    /// `agent_lines` — so without the guard, removing that one account deletes
    /// every transcript from that container, whoever ran them. It used to be
    /// partly survivable, because start-up put the row back; nothing does now.
    ///
    /// **A second path is left open and is not this change's to close.**
    /// `sessions.user_id` still references `users(id) on delete cascade`, so the
    /// sessions the departing person ran themselves go when their account does,
    /// on any machine — the assertion for it is at the bottom of this test.
    /// Closing that means repointing the key at `principals` the way
    /// `workspaces.created_by` was, and deciding what a departed person's work
    /// reads as afterwards. Reported rather than done here.
    #[tokio::test]
    async fn offboarding_the_founder_leaves_the_retired_machine_and_its_record() {
        let (db, founder) = Db::open_for_test_owned().await.unwrap();
        let accounts = Accounts::new(db.pool().clone());
        let access = crate::access::Access::new(db.pool().clone());
        let org = crate::org::Org::resolved(db.org().await.unwrap());

        // Written the way a version that still had the feature wrote it, under
        // whoever happened to be here first.
        let retired = db
            .ensure_host("localhost", ft_core::Compute::Local, &founder)
            .await
            .unwrap();
        assert_eq!(retired.path.as_str(), "u/admin/localhost");

        // Somebody has to be left to administer the place — and they ran
        // something in that container too, which is the record at risk.
        let mel = accounts
            .create_user(
                &org,
                "mel",
                "mel@example.test",
                "admin",
                crate::billing::seats::Allowance::Unlimited,
            )
            .await
            .unwrap()
            .0
            .id;
        let theirs = ran_on(&db, &retired.id, mel.as_str(), "What mel's agent did").await;
        let founders = ran_on(&db, &retired.id, &founder, "What the founder's agent did").await;

        // And a machine the founder added themselves, which is theirs and goes.
        let own_machine = db.ensure_test_host("fire-01", &founder).await.unwrap();

        // What the administrator doing this is asked to agree to. The retired
        // row must not be on it: `offboard_user` refuses unless every item is
        // named, so a row offered here and spared below could never be
        // offboarded past.
        let reach = access.reach(&founder).await.unwrap();
        assert!(
            reach.owns.iter().any(|f| f.id == own_machine.id.as_str()),
            "a machine they added is theirs to lose"
        );
        assert!(
            reach.owns.iter().all(|f| f.id != retired.id.as_str()),
            "the retired machine is the organisation's record, not their property"
        );

        accounts
            .delete_user(
                &home(&accounts).await,
                &UserId::from_stored(founder.clone()),
            )
            .await
            .unwrap();

        assert!(
            db.host_by_name("fire-01").await.unwrap().is_none(),
            "what was at their own root went with them"
        );
        let still = db
            .host_by_id(&retired.id)
            .await
            .unwrap()
            .expect("the retired machine stays");
        assert_eq!(still.compute, ft_core::Compute::Local);

        // The point of the guard: somebody else's session in that container,
        // and its log, are untouched by a decision about the founder.
        assert_eq!(
            db.session(&theirs).await.unwrap().map(|s| s.title),
            Some("What mel's agent did".to_string()),
        );
        assert_eq!(lines_on(&db, &theirs).await, 1, "and what the agent said");

        // The path this change does not close, asserted so that whoever closes
        // it finds this test rather than a silence: the founder's own session
        // went with their account, through `sessions.user_id`.
        assert!(db.session(&founders).await.unwrap().is_none());
    }

    /// A session on a machine, with one line of the agent's log under it.
    async fn ran_on(
        db: &Db,
        host: &ft_core::HostId,
        owner: &str,
        title: &str,
    ) -> ft_core::SessionId {
        let id = ft_core::SessionId::new();
        db.insert_session(
            &id,
            host,
            owner,
            Some("acme/backend"),
            title,
            "do a thing",
            Some("agent/x"),
            Some("main"),
            "ClaudeCode",
            ft_core::WorkspaceSize::Medium,
            ft_core::Share::Equal,
            &ft_core::Step::plan(true, false),
            None,
        )
        .await
        .unwrap();
        db.record_agent_line(&id, 1, r#"{"type":"assistant"}"#)
            .await
            .unwrap();
        id
    }

    async fn lines_on(db: &Db, id: &ft_core::SessionId) -> i64 {
        sqlx::query_scalar("SELECT count(*) FROM agent_lines WHERE session_id = $1")
            .bind(id.as_str())
            .fetch_one(db.pool())
            .await
            .unwrap()
    }

    #[test]
    fn a_password_is_salted_so_the_same_one_hashes_differently() {
        let once = hash_password("correct horse battery").unwrap();
        let twice = hash_password("correct horse battery").unwrap();

        assert_ne!(once, twice, "two identical passwords must not collide");
        assert!(once.starts_with("$argon2id$"), "{once}");
        assert!(verify_password("correct horse battery", &once).unwrap());
        assert!(verify_password("correct horse battery", &twice).unwrap());
        assert!(!verify_password("something else entirely", &once).unwrap());
    }

    #[test]
    fn short_passwords_are_refused() {
        assert!(check_password("four").is_err());
        assert!(check_password("short").is_ok(), "five is the minimum");
    }

    #[tokio::test]
    async fn the_first_administrator_can_only_be_created_once() {
        let accounts = accounts().await;
        // The deployment-wide question, which is the one this gate asks: there
        // is no organisation to ask the narrower one of until the call below
        // makes one.
        assert!(!accounts.deployment_claimed().await.unwrap());

        let admin = accounts
            .create_first_admin("kevin", "a long enough password")
            .await
            .unwrap();
        assert!(
            admin.must_change_password,
            "it came from a file, not a person"
        );
        assert!(accounts.deployment_claimed().await.unwrap());

        assert!(
            accounts
                .create_first_admin("someone-else", "another long password")
                .await
                .is_err(),
            "a second one would be a way in nobody asked for"
        );
    }

    /// **The mirror image of that gate, and the one it is easiest to leave
    /// out.**
    ///
    /// `create_first_admin` refuses once anybody exists;
    /// [`Accounts::create_organization`] refuses until the `installation` row
    /// does. Without that second gate, creating an organisation on an
    /// unclaimed deployment would write a user — and `deployment_claimed`
    /// would answer `true` for ever, so `ensure_admin` would never create the
    /// first administrator and `installation` would never be written at all.
    /// `org::of_installation` fails without that row, which is every
    /// component's `org::Home`, so the product would come up unable to
    /// resolve an organisation for anything, with no error at the moment the
    /// damage was done.
    ///
    /// The control is that the same call *works* once the deployment has been
    /// claimed, so this is the gate rather than `create_organization` being
    /// broken.
    #[tokio::test]
    async fn an_organisation_cannot_be_created_before_this_firetower_has_one() {
        let accounts = accounts().await;
        assert!(!accounts.deployment_claimed().await.unwrap());

        let refused = accounts
            .create_organization("Acme", "acme-admin", "admin@acme.test")
            .await
            .expect_err("a second organisation before there is a first");
        assert!(
            format!("{refused:#}").contains("no organisation of its own"),
            "the refusal has to say what is missing: {refused:#}"
        );

        // Nothing was left behind — not a row in `organizations`, and not an
        // account that would make `deployment_claimed` answer `true`.
        assert!(!accounts.deployment_claimed().await.unwrap());
        let organisations: i64 = sqlx::query_scalar("SELECT count(*) FROM organizations")
            .fetch_one(&accounts.pool.unguarded())
            .await
            .unwrap();
        assert_eq!(
            organisations, 0,
            "a refused creation left an organisation behind, which is the \
             state that cannot be repaired through the product"
        );

        // The control.
        accounts
            .create_first_admin("kevin", "a long enough password")
            .await
            .expect("the first administrator, as `ensure_admin` creates one");
        accounts
            .create_organization("Acme", "acme-admin", "admin@acme.test")
            .await
            .expect("and now a second organisation is allowed");
    }

    /// A short one from the environment is allowed, because it is temporary by
    /// construction — and a control plane that will not start because of a
    /// string in a file is a worse failure than the weak password itself.
    #[tokio::test]
    async fn a_seeded_password_may_be_short_but_a_chosen_one_may_not() {
        let accounts = accounts().await;

        let admin = accounts.create_first_admin("admin", "admin").await.unwrap();
        assert!(admin.must_change_password, "it still has to be replaced");
        assert!(accounts
            .authenticate(&accounts.org().await.unwrap(), "admin", "admin")
            .await
            .unwrap()
            .is_some());

        // What replaces it is held to the real minimum.
        let home = home(&accounts).await;
        assert!(accounts
            .set_password(&home, &admin.id, "four")
            .await
            .is_err());
        assert!(accounts
            .set_password(&home, &admin.id, "a long enough password")
            .await
            .is_ok());
    }

    #[tokio::test]
    async fn signing_in_needs_the_right_password() {
        let accounts = accounts().await;
        accounts
            .create_first_admin("kevin", "a long enough password")
            .await
            .unwrap();

        assert!(accounts
            .authenticate(
                &accounts.org().await.unwrap(),
                "kevin",
                "a long enough password"
            )
            .await
            .unwrap()
            .is_some());
        assert!(accounts
            .authenticate(
                &accounts.org().await.unwrap(),
                "kevin",
                "a long enough passworD"
            )
            .await
            .unwrap()
            .is_none());
        assert!(
            accounts
                .authenticate(
                    &accounts.org().await.unwrap(),
                    "nobody",
                    "a long enough password"
                )
                .await
                .unwrap()
                .is_none(),
            "an unknown username is the same answer as a wrong password"
        );
    }

    #[tokio::test]
    async fn a_session_identifies_its_user_and_can_be_ended() {
        let accounts = accounts().await;
        let admin = accounts
            .create_first_admin("kevin", "a long enough password")
            .await
            .unwrap();

        let token = accounts.open_session_for_test(&admin.id).await.unwrap();
        let who = accounts
            .session_user(&token)
            .await
            .unwrap()
            .expect("signed in");
        assert_eq!(who.id, admin.id);

        accounts.close_session(&token).await.unwrap();
        assert!(
            accounts.session_user(&token).await.unwrap().is_none(),
            "signing out has to actually end it"
        );
    }

    #[tokio::test]
    async fn a_token_is_never_stored_as_itself() {
        let accounts = accounts().await;
        let admin = accounts
            .create_first_admin("kevin", "a long enough password")
            .await
            .unwrap();
        let token = accounts.open_session_for_test(&admin.id).await.unwrap();

        let found: Option<String> =
            sqlx::query("SELECT token_hash FROM user_sessions WHERE user_id = $1")
                .bind(admin.id.as_str())
                .fetch_one(&accounts.pool)
                .await
                .unwrap()
                .get("token_hash");

        let stored = found.unwrap();
        assert_ne!(stored, token, "the database must not hold a usable session");
        assert_eq!(stored, fingerprint(&token));
    }

    #[tokio::test]
    async fn changing_a_password_signs_every_other_browser_out() {
        let accounts = accounts().await;
        let admin = accounts
            .create_first_admin("kevin", "a long enough password")
            .await
            .unwrap();

        let laptop = accounts.open_session_for_test(&admin.id).await.unwrap();
        let phone = accounts.open_session_for_test(&admin.id).await.unwrap();

        let fresh = accounts
            .set_password(
                &home(&accounts).await,
                &admin.id,
                "a different long password",
            )
            .await
            .unwrap();

        assert!(accounts.session_user(&laptop).await.unwrap().is_none());
        assert!(accounts.session_user(&phone).await.unwrap().is_none());
        assert!(
            accounts.session_user(&fresh).await.unwrap().is_some(),
            "whoever changed it gets a way back in, or the first step of \
             setting up throws you out halfway through"
        );

        let after = accounts.user_by_id(&admin.id).await.unwrap().unwrap();
        assert!(!after.must_change_password, "that was the change it wanted");
        assert!(accounts
            .authenticate(
                &accounts.org().await.unwrap(),
                "kevin",
                "a different long password"
            )
            .await
            .unwrap()
            .is_some());
    }

    /// The sequence that was broken: sign in with what the environment seeded,
    /// replace it, name the organisation, finish. Nothing in the middle may
    /// sign anybody out, and afterwards setting up has to stay finished.
    ///
    /// There was no test walking this, which is why a first step that hung up
    /// on itself was committed.
    #[tokio::test]
    async fn the_whole_of_setting_up_can_be_done_in_one_sitting() {
        let accounts = accounts().await;

        // Seeded from the environment, so it must be replaced before anything.
        let admin = accounts.create_first_admin("admin", "admin").await.unwrap();
        let signed_in = accounts.open_session_for_test(&admin.id).await.unwrap();
        assert!(
            accounts
                .session_user(&signed_in)
                .await
                .unwrap()
                .unwrap()
                .must_change_password
        );

        // Step one. The session it hands back is what the rest of the wizard
        // carries on with.
        let carried_on = accounts
            .set_password(&home(&accounts).await, &admin.id, "something they chose")
            .await
            .unwrap();
        let who = accounts
            .session_user(&carried_on)
            .await
            .unwrap()
            .expect("still signed in");
        assert!(!who.must_change_password);

        // Step two.
        assert!(accounts.organization().await.unwrap().is_none());
        accounts
            .finish_setup(&accounts.org().await.unwrap(), "Westlabs")
            .await
            .unwrap();
        assert_eq!(
            accounts.organization().await.unwrap().unwrap().name,
            "Westlabs"
        );

        // And the end, which has to stick.
        let org = accounts.org().await.unwrap();
        assert!(!accounts.onboarded(&org).await.unwrap());
        accounts.mark_onboarded(&org).await.unwrap();
        assert!(accounts.onboarded(&org).await.unwrap());
    }

    #[tokio::test]
    async fn setting_up_finishes_exactly_once() {
        let accounts = accounts().await;
        accounts
            .create_first_admin("kevin", "a long enough password")
            .await
            .unwrap();

        assert!(
            accounts.organization().await.unwrap().is_none(),
            "an admin exists, but nobody has finished setting up"
        );

        let org = accounts
            .finish_setup(&accounts.org().await.unwrap(), "Westlabs")
            .await
            .unwrap();
        assert_eq!(org.name, "Westlabs");
        assert_eq!(
            accounts.organization().await.unwrap().unwrap().name,
            "Westlabs"
        );

        assert!(
            accounts
                .finish_setup(&accounts.org().await.unwrap(), "Someone Else")
                .await
                .is_err(),
            "the second attempt is refused by the database, not by us"
        );
    }

    #[tokio::test]
    async fn an_expired_session_is_refused_and_swept() {
        let accounts = accounts().await;
        let admin = accounts
            .create_first_admin("kevin", "a long enough password")
            .await
            .unwrap();
        let token = accounts.open_session_for_test(&admin.id).await.unwrap();

        sqlx::query("UPDATE user_sessions SET expires_at = now() - interval '1 hour'")
            .execute(&accounts.pool)
            .await
            .unwrap();

        assert!(accounts.session_user(&token).await.unwrap().is_none());
        assert_eq!(accounts.sweep_sessions().await.unwrap(), 1);
    }

    #[tokio::test]
    async fn a_setting_survives_being_written_twice() {
        let accounts = accounts_across_organisations().await;
        assert!(accounts
            .deployment_setting("github.client_id")
            .await
            .unwrap()
            .is_none());

        accounts
            .set_deployment_setting("github.client_id", "Ov23li")
            .await
            .unwrap();
        accounts
            .set_deployment_setting("github.client_id", "Ov23liTWO")
            .await
            .unwrap();

        assert_eq!(
            accounts
                .deployment_setting("github.client_id")
                .await
                .unwrap()
                .as_deref(),
            Some("Ov23liTWO")
        );
    }

    // ── one person's id, two organisations ─────────────────────────────

    /// Put a second organisation in the same database and give it somebody.
    ///
    /// **This used to give them a name the first organisation already
    /// used**, and the collision was the point: `users` carried
    /// `unique (org_id, username)`, so two organisations could each have an
    /// `admin` and every lookup by name had to tell them apart.
    ///
    /// M2 takes that away. `users_by_username` is unique across the
    /// installation, so a username names a person rather than a
    /// person-in-an-organisation, and the same person in two organisations
    /// is one row with two memberships. There is no longer any such thing
    /// as two people who happen to share a name here, so a fixture that
    /// planted one was modelling something the product cannot be.
    ///
    /// What the tests below are actually about survives untouched, and it
    /// is the sharper half: **a leaked user id must not be a way into
    /// another organisation's rows.** That never depended on the names
    /// colliding — it is about an id, which is a ULID and unique either
    /// way — so they take a distinct name next door and go on asserting
    /// exactly what they asserted.
    ///
    /// Two tests did depend on the collision and are gone rather than
    /// rewritten; the commit that landed M2 says which and why.
    async fn a_second_organisation_with(accounts: &Accounts, username: &str) -> User {
        sqlx::query("INSERT INTO organizations (id, name) VALUES ($1, $2)")
            .bind("org_second")
            .bind("Second")
            .execute(&accounts.pool)
            .await
            .unwrap();
        let (user, _) = accounts
            .create_user(
                &crate::org::Org::resolved("org_second"),
                username,
                "admin@second.test",
                "admin",
                crate::billing::seats::Allowance::Unlimited,
            )
            .await
            .unwrap();
        user
    }

    /// A second organisation with nobody in it: a row in `organizations` and
    /// nothing else.
    ///
    /// Inserted raw, like the one above, because nothing can create a second
    /// organisation through a supported path — `create_first_admin` refuses
    /// once any user exists, which is exactly the property the tests below
    /// are about.
    async fn an_organisation_with_nobody_in_it(accounts: &Accounts) -> crate::org::Org {
        sqlx::query("INSERT INTO organizations (id, name) VALUES ($1, $2)")
            .bind("org_empty")
            .bind("Empty")
            .execute(&accounts.pool)
            .await
            .unwrap();
        crate::org::Org::resolved("org_empty")
    }

    /// An installation with an administrator, and a second organisation with
    /// an administrator of its own.
    ///
    /// Hands back the organisation a request on this installation acts in,
    /// and the other organisation's user — whose id the tests below hold in
    /// full, which is the point of them. They are not guessing it, and it is
    /// not meant to be enough.
    async fn next_door() -> (Accounts, crate::org::Org, User) {
        let accounts = accounts_across_organisations().await;
        accounts
            .create_first_admin("admin", "a long enough password")
            .await
            .unwrap();
        let home = accounts.org().await.unwrap();
        let theirs = a_second_organisation_with(&accounts, "ana").await;

        // A **second** administrator over there, and it is not decoration.
        //
        // Every write below also refuses to take the last administrator of an
        // organisation — and that check reads `user.org_id`, so it was
        // already scoped and already said no. With one administrator next
        // door, the role, disable and delete tests passed with the
        // organisation filter removed: they were asserting the
        // last-administrator rule, not this one. Two administrators takes
        // that answer away, and leaves the filter as the only thing standing
        // between the id and the write.
        accounts
            .create_user(
                &crate::org::Org::resolved("org_second"),
                "dana",
                "dana@second.test",
                "admin",
                crate::billing::seats::Allowance::Unlimited,
            )
            .await
            .unwrap();

        (accounts, home, theirs)
    }

    /// What the other organisation's user looks like right now.
    async fn as_stored(accounts: &Accounts, who: &UserId) -> User {
        accounts
            .user_by_id(who)
            .await
            .unwrap()
            .expect("they are still there")
    }

    // ── a leaked id is not a way into somebody else's organisation ──────
    //
    // Six writes keyed by a user id, one test each. Every one of them holds
    // the other organisation's exact id — these are not tests that an
    // attacker cannot guess an id, they are tests that guessing one would not
    // help.
    //
    // Each asserts **the write did not happen**, not merely that the call
    // returned an error. A guard that refuses and writes anyway is the defect
    // this is for, and only the state says which happened.

    #[tokio::test]
    async fn a_role_cannot_be_changed_from_another_organisation() {
        let (accounts, home, theirs) = next_door().await;
        assert_eq!(theirs.role, "admin");

        let refused = accounts.set_role(&home, &theirs.id, "member").await;

        assert_eq!(
            as_stored(&accounts, &theirs.id).await.role,
            "admin",
            "the other organisation's administrator is still one"
        );
        assert!(refused.is_err(), "and it was refused rather than ignored");
    }

    #[tokio::test]
    async fn a_user_cannot_be_switched_off_from_another_organisation() {
        let (accounts, home, theirs) = next_door().await;
        let signed_in = accounts.open_session_for_test(&theirs.id).await.unwrap();

        let refused = accounts.set_disabled(&home, &theirs.id, true).await;

        assert!(
            !as_stored(&accounts, &theirs.id).await.disabled,
            "they can still sign in to their own organisation"
        );
        assert!(
            accounts.session_user(&signed_in).await.unwrap().is_some(),
            "and were not signed out of the browser they already had open"
        );
        assert!(refused.is_err());
    }

    #[tokio::test]
    async fn an_address_cannot_be_changed_from_another_organisation() {
        let (accounts, home, theirs) = next_door().await;
        assert_eq!(theirs.email.as_deref(), Some("admin@second.test"));

        let refused = accounts
            .set_email(&home, &theirs.id, "somewhere@else.test")
            .await;

        assert_eq!(
            as_stored(&accounts, &theirs.id).await.email.as_deref(),
            Some("admin@second.test"),
            "where a password reset would be sent is still theirs to decide"
        );
        assert!(refused.is_err());
    }

    #[tokio::test]
    async fn a_password_cannot_be_reset_from_another_organisation() {
        let (accounts, home, theirs) = next_door().await;
        let next_door = crate::org::Org::resolved("org_second");
        accounts
            .set_password(&next_door, &theirs.id, "a password they chose")
            .await
            .unwrap();
        let signed_in = accounts.open_session_for_test(&theirs.id).await.unwrap();

        let refused = accounts.reset_password(&home, &theirs.id).await;

        // The reset is the sharp one: it replaces a password with one the
        // caller is handed back. So what it must not have done is replace it.
        assert!(
            accounts
                .authenticate(&next_door, "ana", "a password they chose")
                .await
                .unwrap()
                .is_some(),
            "their own password still opens their own organisation"
        );
        assert!(
            !as_stored(&accounts, &theirs.id).await.must_change_password,
            "and they were not told to replace a password nobody reset"
        );
        assert!(
            accounts.session_user(&signed_in).await.unwrap().is_some(),
            "nor signed out"
        );
        assert!(refused.is_err());
    }

    #[tokio::test]
    async fn a_password_cannot_be_replaced_from_another_organisation() {
        let (accounts, home, theirs) = next_door().await;
        let next_door = crate::org::Org::resolved("org_second");
        accounts
            .set_password(&next_door, &theirs.id, "a password they chose")
            .await
            .unwrap();
        let signed_in = accounts.open_session_for_test(&theirs.id).await.unwrap();

        let refused = accounts
            .set_password(&home, &theirs.id, "one somebody else chose")
            .await;

        // This path *mints a session* for whoever it changed. Returning a
        // token here would be a sign-in to another organisation, handed over
        // by the password-change path — so the error itself is load-bearing,
        // and so is the row being untouched.
        assert!(refused.is_err(), "no token for somebody else's account");
        assert!(
            accounts
                .authenticate(&next_door, "ana", "a password they chose")
                .await
                .unwrap()
                .is_some(),
            "the password they chose is still the one that works"
        );
        assert!(
            accounts
                .authenticate(&next_door, "ana", "one somebody else chose")
                .await
                .unwrap()
                .is_none(),
            "and the one written from outside opens nothing"
        );
        assert!(
            accounts.session_user(&signed_in).await.unwrap().is_some(),
            "their browser stayed signed in"
        );
    }

    #[tokio::test]
    async fn a_user_cannot_be_deleted_from_another_organisation() {
        let (accounts, home, theirs) = next_door().await;

        // `delete_user` is a one-transaction wrapper around `delete_user_in`,
        // which is where the guard is and which offboarding calls directly.
        let refused = accounts.delete_user(&home, &theirs.id).await;

        assert!(
            accounts.user_by_id(&theirs.id).await.unwrap().is_some(),
            "the other organisation still has its administrator"
        );
        let next_door = crate::org::Org::resolved("org_second");
        assert!(
            accounts
                .user_by_name(&next_door, "ana")
                .await
                .unwrap()
                .is_some(),
            "and can still find them by name, which `delete_user` retires"
        );
        assert!(refused.is_err());
    }

    // ── what "set up" means, and for whom ───────────────────────────────

    /// **Two questions that used to be one `SELECT EXISTS`.**
    ///
    /// "Has anybody claimed this deployment" and "has this organisation got
    /// anybody in it" have the same answer for exactly as long as there is
    /// one organisation. This is the test for the moment they stop.
    #[tokio::test]
    async fn a_second_organisation_with_nobody_in_it_is_not_set_up() {
        let accounts = accounts().await;
        accounts
            .create_first_admin("admin", "a long enough password")
            .await
            .unwrap();
        let home = accounts.org().await.unwrap();
        let empty = an_organisation_with_nobody_in_it(&accounts).await;

        assert!(
            accounts.any_user(&home).await.unwrap(),
            "the installation's own organisation has an administrator"
        );
        assert!(
            !accounts.any_user(&empty).await.unwrap(),
            "a second organisation does not inherit the first one's users"
        );

        // And the deployment-wide answer is still yes — which is the whole
        // reason these are two calls. `ensure_admin` reads this one, and an
        // empty organisation appearing must not make it seed a second
        // administrator out of the environment.
        assert!(accounts.deployment_claimed().await.unwrap());
    }

    /// `create_first_admin`'s own check stays deployment-wide, deliberately.
    ///
    /// It is the gate that stops a fresh install on a public address being
    /// claimed by whoever reaches it first, and "first" is a property of the
    /// install rather than of an organisation. Scoped, an empty organisation
    /// would be a second way in — so this asserts the negative that keeps it
    /// unscoped.
    #[tokio::test]
    async fn an_empty_second_organisation_is_not_a_second_way_to_claim_the_install() {
        let accounts = accounts().await;
        accounts
            .create_first_admin("admin", "a long enough password")
            .await
            .unwrap();
        let empty = an_organisation_with_nobody_in_it(&accounts).await;
        assert!(!accounts.any_user(&empty).await.unwrap());

        assert!(
            accounts
                .create_first_admin("someone-else", "another long password")
                .await
                .is_err(),
            "an organisation with nobody in it is not an unclaimed install"
        );
    }

    /// **Two organisations hold independent answers for the same key.**
    ///
    /// The negative is the half that matters: writing org A's value must not
    /// be readable as org B's. A test that only checked "A reads back what A
    /// wrote" passes happily while both share one row.
    #[tokio::test]
    async fn two_organisations_hold_their_own_settings_for_one_key() {
        let accounts = accounts_across_organisations().await;
        accounts
            .create_first_admin("admin", "a long enough password")
            .await
            .unwrap();
        let mine = accounts.org().await.unwrap();
        a_second_organisation_with(&accounts, "ana").await;
        let theirs = crate::org::Org::resolved("org_second");

        accounts
            .set_org_setting(&mine, "setup.completed", "mine")
            .await
            .unwrap();
        accounts
            .set_org_setting(&theirs, "setup.completed", "theirs")
            .await
            .unwrap();

        assert_eq!(
            accounts
                .org_setting(&mine, "setup.completed")
                .await
                .unwrap(),
            Some("mine".to_string())
        );
        assert_eq!(
            accounts
                .org_setting(&theirs, "setup.completed")
                .await
                .unwrap(),
            Some("theirs".to_string()),
            "the second organisation's value must not have overwritten the first's"
        );

        // And onboarding is per organisation, which is the behaviour the
        // split exists for: finishing setup in one does not finish it in the
        // other.
        assert!(accounts.onboarded(&mine).await.unwrap());
        let fresh = crate::org::Org::resolved("org_third");
        assert!(
            !accounts.onboarded(&fresh).await.unwrap(),
            "an organisation that has never been set up is not onboarded"
        );
    }

    /// A deployment setting is deliberately *not* per organisation.
    ///
    /// Telemetry being on is the operator's decision about their own
    /// installation. A tenant that could change it would be changing a
    /// property of somebody else's deployment.
    #[tokio::test]
    async fn a_deployment_setting_is_one_answer_for_the_whole_install() {
        // `accounts_across_organisations`, because it names an organisation
        // the installation does not have — which is the shape that helper is
        // for.
        let accounts = accounts_across_organisations().await;
        accounts
            .set_deployment_setting("telemetry.enabled", "false")
            .await
            .unwrap();
        assert_eq!(
            accounts
                .deployment_setting("telemetry.enabled")
                .await
                .unwrap(),
            Some("false".to_string())
        );
        // It is not reachable through the per-organisation surface at all,
        // which is the point of them being two tables.
        let org = crate::org::Org::resolved("org_anything");
        assert_eq!(
            accounts
                .org_setting(&org, "telemetry.enabled")
                .await
                .unwrap(),
            None
        );
    }
    // ── M2: signing in as a person, and which organisation you are in ──
    //
    // Every test here is about something M2 added. The suite's rule holds:
    // each asserts the thing it names in a way that fails if that thing is
    // broken, which was checked by breaking it — the arms are in the pull
    // request.

    /// Somebody who belongs to two organisations, with the installation's
    /// own as the one their account was created in.
    ///
    /// **The membership next door is a row, not a second account**, which is
    /// the shape M1 established and M2 is the first to read: one person, one
    /// `users` row, two `memberships`. A second `users` row would be a
    /// second person who happens to share a name, which global usernames no
    /// longer permit and which was never what being in two organisations
    /// meant.
    ///
    /// Written straight at the table rather than through
    /// `invitations::seat`, which does create one now: that path wants an
    /// invitation, an address proven and a transaction, and every test below
    /// is about what a *request* does once the membership is there.
    /// `invitations::tests::an_organisation_you_can_use` is the one that
    /// walks the supported path end to end.
    ///
    /// **Both statements `seat` runs, in its order**, and the identity is not
    /// optional. Before step 2 this fixture planted the membership alone and
    /// every test here passed, because `user_row_by_id` joined
    /// `principals ON p.id = u.id` and found the one principal a person had
    /// whichever organisation was asked about. It now joins on
    /// `(user_id, org_id)`, so a membership with no identity beside it
    /// resolves to no row — `session_holder` answers `None` and the person is
    /// refused everywhere, not merely in that organisation.
    ///
    /// **That state is unreachable on a real installation and the fixture
    /// should not be the only thing asserting it.**
    /// `20261208120000_memberships.sql` backfilled one membership per person
    /// from `users.org_id`, and `20261215120000_a_principal_is_a_membership.sql`
    /// backfilled `user_id = id` on every principal that existed — so after
    /// the upgrade every membership has its principal. Afterwards
    /// `invitations::seat`, `create_organization` and `create_user` are the
    /// only three paths that write a membership and all three write the
    /// identity first. Nothing in the product deletes a membership; leaving
    /// an organisation is `delete_user_in`, which takes the account with it.
    /// **`Accounts` here is guarded**, unlike `accounts_across_organisations`,
    /// and that is load-bearing rather than tidy. `memberships` carries the
    /// `org_isolation` policy, so the only thing that lets
    /// `memberships_of` see the second organisation at all is the
    /// `unguarded()` inside it. On a handle with the guard already off,
    /// deleting that `unguarded()` changes nothing and the test below passes
    /// against the broken build — which is the shape of failure this
    /// programme has shipped more than ten of, and which the mutation run
    /// for this branch caught in the first version of this fixture.
    ///
    /// Only the *planting* is unguarded, because writing a second
    /// organisation's rows from an installation that belongs to the first is
    /// the one thing a policy is there to refuse. The reads under test go
    /// through the guard, like a request.
    async fn in_two_organisations() -> (Accounts, User, crate::org::Org, crate::org::Org) {
        let db = Db::open_for_test().await.unwrap();
        let accounts = Accounts::new(db.pool().clone());
        let user = accounts
            .create_first_admin("kevin", "a long enough password")
            .await
            .unwrap();
        let here = accounts.org().await.unwrap();
        // Named, so that `organization()` answers — which is what
        // `/bootstrap` returns as `serverId` and what the switch test below
        // holds still.
        accounts.finish_setup(&here, "Here").await.unwrap();

        let planting = db.pool().unguarded();
        sqlx::query("INSERT INTO organizations (id, name) VALUES ('org_second', 'Second')")
            .execute(&planting)
            .await
            .unwrap();
        // The identity first, then the membership — `invitations::seat`'s
        // order, and for its reason.
        crate::access::Access::provision_principal_on(
            &mut planting.acquire().await.unwrap(),
            &ft_core::OrgId::from_stored("org_second".to_string()),
            crate::access::Whose::PersonAlsoIn(&user.id),
            "kevin",
        )
        .await
        .expect("their identity in the second organisation");
        let done = sqlx::query(
            "INSERT INTO memberships (user_id, org_id, role) VALUES ($1, 'org_second', 'member')",
        )
        .bind(user.id.as_str())
        .execute(&planting)
        .await
        .unwrap();
        assert_eq!(
            done.rows_affected(),
            1,
            "the second membership is the premise of every test below"
        );
        // **The premise asserted, because the fixture is now two statements
        // and either could silently stop working.** Two principals, with
        // different ids: the second organisation's is minted rather than
        // reused, which is the whole of what step 1 made possible.
        let identities: Vec<(String, String)> =
            sqlx::query_as("SELECT org_id, id FROM principals WHERE user_id = $1 ORDER BY org_id")
                .bind(user.id.as_str())
                .fetch_all(&planting)
                .await
                .unwrap();
        assert_eq!(
            identities.len(),
            2,
            "one principal per membership is the premise of every test \
             below: {identities:?}"
        );
        assert_ne!(
            identities[0].1, identities[1].1,
            "the two principals have to be different rows, or this is one \
             identity being read twice: {identities:?}"
        );
        // The control on the control: the row really is invisible to a
        // guarded read that does not opt out, so `memberships_of` seeing it
        // is evidence of the `unguarded()` and not of the policy being
        // absent.
        let through_the_guard: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM memberships WHERE user_id = $1 AND org_id = 'org_second'",
        )
        .bind(user.id.as_str())
        .fetch_one(&accounts.pool)
        .await
        .unwrap();
        assert_eq!(
            through_the_guard, 0,
            "the policy on `memberships` has to be hiding the second \
             organisation from a guarded read, or nothing below is testing \
             what it says"
        );

        (
            accounts,
            user,
            here,
            crate::org::Org::resolved("org_second"),
        )
    }

    /// **A session records the organisation it was opened in.**
    ///
    /// The whole of what M2 adds to sign-in. A session that recorded nothing
    /// would make the switcher unable to say where you are, and M3 unable to
    /// resolve a query from anywhere but `users.org_id`.
    #[tokio::test]
    async fn a_session_records_the_organisation_it_was_opened_in() {
        let accounts = accounts().await;
        let user = accounts
            .create_first_admin("kevin", "a long enough password")
            .await
            .unwrap();
        let here = accounts.org().await.unwrap();

        let token = accounts.open_session(&user.id, Some(&here)).await.unwrap();

        let looking_at = accounts
            .current_org_of_session(&token)
            .await
            .unwrap()
            .expect("the session says which organisation it is looking at");
        assert_eq!(looking_at.id.as_str(), here.as_str());
    }

    /// **A session with no recorded organisation says so**, rather than
    /// guessing one, and is still a perfectly good session.
    ///
    /// Not the upgrade case — `20261210120030` fills every pre-existing
    /// session in, and
    /// `upgrade::an_upgrade_leaves_every_session_in_the_organisation_it_was_already_in`
    /// is where that is proved against a seeded installation. This is the
    /// two states that survive it: a person with no membership at all, and
    /// an organisation deleted out from under a live session. M3 handles
    /// both by resolving no organisation and refusing at
    /// `api::access::acting_in` — see
    /// `isolation::resolution::a_session_with_no_organisation_is_admitted_and_can_read_nothing`,
    /// which asserts the same thing one layer up.
    #[tokio::test]
    async fn a_session_with_no_organisation_says_so_and_still_works() {
        let accounts = accounts().await;
        let user = accounts
            .create_first_admin("kevin", "a long enough password")
            .await
            .unwrap();
        let token = accounts.open_session_for_test(&user.id).await.unwrap();
        sqlx::query("UPDATE user_sessions SET current_org_id = NULL")
            .execute(&accounts.pool)
            .await
            .unwrap();

        assert!(
            accounts
                .current_org_of_session(&token)
                .await
                .unwrap()
                .is_none(),
            "a session with no recorded organisation must say so"
        );
        assert!(
            accounts.session_user(&token).await.unwrap().is_some(),
            "and must still be a perfectly good session"
        );
    }

    /// **Both memberships are reachable, and the second one is not the
    /// installation's.**
    ///
    /// The control is the second assertion. `memberships` carries the same
    /// `org_isolation` policy every org-bearing table does, so a read on the
    /// default path returns only the organisation the connection is set to —
    /// which is the installation's, which is the one you are already in. A
    /// test that only checked "the list contains the installation's
    /// organisation" would pass against exactly that broken answer.
    #[tokio::test]
    async fn a_second_membership_for_the_same_person_is_reachable() {
        let (accounts, user, here, next_door) = in_two_organisations().await;

        let mine: Vec<String> = accounts
            .memberships_of(&user.id)
            .await
            .unwrap()
            .into_iter()
            .map(|o| o.id.as_str().to_string())
            .collect();

        assert!(
            mine.contains(&here.as_str().to_string()),
            "the organisation their account was created in is one of theirs: {mine:?}"
        );
        assert!(
            mine.contains(&next_door.as_str().to_string()),
            "and so is the one they were only given a membership of. Reading \
             this through a handle held to the installation's organisation \
             answers with the first alone: {mine:?}"
        );
        assert_eq!(mine.len(), 2, "and nobody else's: {mine:?}");
    }

    /// **Somebody else's membership is not yours.**
    ///
    /// `memberships_of` is `unguarded`, so the `WHERE user_id = $1` is the
    /// only thing holding it to one person. This is that filter asserted:
    /// delete it and this test is what notices.
    #[tokio::test]
    async fn one_persons_organisations_are_not_anothers() {
        let (accounts, kevin, here, next_door) = in_two_organisations().await;
        let (ana, _) = accounts
            .create_user(
                &here,
                "ana",
                "ana@here.test",
                "member",
                crate::billing::seats::Allowance::Unlimited,
            )
            .await
            .unwrap();

        let hers: Vec<String> = accounts
            .memberships_of(&ana.id)
            .await
            .unwrap()
            .into_iter()
            .map(|o| o.id.as_str().to_string())
            .collect();

        assert_eq!(
            hers,
            vec![here.as_str().to_string()],
            "Ana is in this organisation and no other"
        );
        assert!(
            !hers.contains(&next_door.as_str().to_string()),
            "Kevin's second organisation is not hers"
        );
        assert_ne!(kevin.id, ana.id);
    }

    /// **Switching moves the session, and only the session.**
    #[tokio::test]
    async fn switching_changes_which_organisation_the_session_is_looking_at() {
        let (accounts, user, here, next_door) = in_two_organisations().await;
        let token = accounts.open_session(&user.id, Some(&here)).await.unwrap();

        let proven = accounts
            .membership(&user.id, next_door.as_str())
            .await
            .unwrap()
            .expect("they are in it");
        assert!(accounts.switch_session_org(&token, &proven).await.unwrap());

        assert_eq!(
            accounts
                .current_org_of_session(&token)
                .await
                .unwrap()
                .expect("still looking at something")
                .id
                .as_str(),
            next_door.as_str(),
            "the session moved"
        );

        // The two things a switch must not touch. The first was
        // `users.org_id` until M3b dropped it; the question it answered —
        // which organisation is this person's, where nothing names one — is
        // their **home** organisation, the oldest of their memberships, and
        // `org::at_home` is what reads it. A switch moves what a *session* is
        // looking at and must not move where the person lives, or signing in
        // again would land them somewhere they never chose.
        //
        // Ordered the way `at_home` orders, so this is that answer and not a
        // second opinion about it.
        let still: String = sqlx::query_scalar(
            "SELECT org_id FROM memberships WHERE user_id = $1
              ORDER BY created_at, org_id LIMIT 1",
        )
        .bind(user.id.as_str())
        .fetch_one(&accounts.pool.unguarded())
        .await
        .unwrap();
        assert_eq!(
            still,
            here.as_str(),
            "a switch moved where this person is at home, which is not its to move"
        );
        assert_eq!(
            accounts
                .organization()
                .await
                .unwrap()
                .expect("the installation is named")
                .id
                .as_str(),
            here.as_str(),
            "and the installation's own organisation — which is what \
             /bootstrap answers with as serverId — must not have moved \
             either. The server has not changed"
        );
    }

    /// **Two browsers can sit in different organisations at once.**
    ///
    /// The reason this is a column on the session and not a fact about the
    /// account. A test that used one session would pass against an
    /// implementation that stored it on `users`.
    #[tokio::test]
    async fn two_sessions_for_one_person_hold_different_organisations() {
        let (accounts, user, here, next_door) = in_two_organisations().await;
        let laptop = accounts.open_session(&user.id, Some(&here)).await.unwrap();
        let phone = accounts.open_session(&user.id, Some(&here)).await.unwrap();

        let proven = accounts
            .membership(&user.id, next_door.as_str())
            .await
            .unwrap()
            .unwrap();
        assert!(accounts.switch_session_org(&phone, &proven).await.unwrap());

        assert_eq!(
            accounts
                .current_org_of_session(&laptop)
                .await
                .unwrap()
                .unwrap()
                .id
                .as_str(),
            here.as_str(),
            "the laptop stayed where it was"
        );
        assert_eq!(
            accounts
                .current_org_of_session(&phone)
                .await
                .unwrap()
                .unwrap()
                .id
                .as_str(),
            next_door.as_str(),
            "and only the phone moved"
        );
    }

    /// **An organisation you are not in cannot be resolved**, and neither
    /// can one that does not exist.
    ///
    /// Both are `None` from the same statement, which is what makes the
    /// endpoint above them unable to tell them apart. The third assertion is
    /// the control: an organisation that *does* exist and that somebody else
    /// is in still answers nothing, so this is not passing merely because
    /// every lookup fails.
    #[tokio::test]
    async fn an_organisation_you_are_not_in_resolves_to_nothing() {
        let (accounts, kevin, _here, next_door) = in_two_organisations().await;
        let (ana, _) = accounts
            .create_user(
                &accounts.org().await.unwrap(),
                "ana",
                "ana@here.test",
                "member",
                crate::billing::seats::Allowance::Unlimited,
            )
            .await
            .unwrap();

        assert!(
            accounts
                .membership(&ana.id, next_door.as_str())
                .await
                .unwrap()
                .is_none(),
            "Ana is not in the organisation next door"
        );
        assert!(
            accounts
                .membership(&ana.id, "org_that_was_never_created")
                .await
                .unwrap()
                .is_none(),
            "and an organisation nobody made is the same answer"
        );
        assert!(
            accounts
                .membership(&kevin.id, next_door.as_str())
                .await
                .unwrap()
                .is_some(),
            "while Kevin, who is in it, resolves — so the two above are not \
             passing because nothing ever resolves"
        );
    }

    /// **A username names one person on this installation.**
    ///
    /// `unique (org_id, username)` is gone and `users_by_username` replaces
    /// it, so a second organisation cannot have its own `kevin`. The control
    /// is the second half: a *different* name in that same organisation is
    /// accepted, so the refusal is about the name and not about the
    /// organisation being unwritable.
    #[tokio::test]
    async fn a_username_is_refused_a_second_time_anywhere() {
        let accounts = accounts_across_organisations().await;
        accounts
            .create_first_admin("kevin", "a long enough password")
            .await
            .unwrap();
        sqlx::query("INSERT INTO organizations (id, name) VALUES ('org_second', 'Second')")
            .execute(&accounts.pool)
            .await
            .unwrap();
        let second = crate::org::Org::resolved("org_second");

        let refused = accounts
            .create_user(
                &second,
                "kevin",
                "kevin@second.test",
                "member",
                crate::billing::seats::Allowance::Unlimited,
            )
            .await;
        assert!(
            refused.is_err(),
            "a username already in use here cannot be taken in another \
             organisation: {refused:?}"
        );

        accounts
            .create_user(
                &second,
                "ana",
                "ana@second.test",
                "member",
                crate::billing::seats::Allowance::Unlimited,
            )
            .await
            .expect("a name nobody has is still free in that organisation");
    }

    /// **An email address reaches one person on this installation.**
    ///
    /// The same claim for `users_by_email`, which went from
    /// `(org_id, lower(email))` to `lower(email)`. Case-folded, which the
    /// index it replaced already was, so the second half of this is the
    /// property that did *not* change.
    #[tokio::test]
    async fn an_email_address_is_refused_a_second_time_anywhere() {
        let accounts = accounts_across_organisations().await;
        accounts
            .create_first_admin("kevin", "a long enough password")
            .await
            .unwrap();
        let here = accounts.org().await.unwrap();
        accounts
            .create_user(
                &here,
                "ana",
                "ana@acme.test",
                "member",
                crate::billing::seats::Allowance::Unlimited,
            )
            .await
            .unwrap();
        sqlx::query("INSERT INTO organizations (id, name) VALUES ('org_second', 'Second')")
            .execute(&accounts.pool)
            .await
            .unwrap();
        let second = crate::org::Org::resolved("org_second");

        let refused = accounts
            .create_user(
                &second,
                "ana2",
                "ana@acme.test",
                "member",
                crate::billing::seats::Allowance::Unlimited,
            )
            .await;
        assert!(
            refused.is_err(),
            "an address already somebody's cannot be taken in another \
             organisation: {refused:?}"
        );

        let folded = accounts
            .create_user(
                &second,
                "ana3",
                "ANA@ACME.TEST",
                "member",
                crate::billing::seats::Allowance::Unlimited,
            )
            .await;
        assert!(
            folded.is_err(),
            "and nor can the same address in different case: {folded:?}"
        );

        accounts
            .create_user(
                &second,
                "ana4",
                "someone-else@acme.test",
                "member",
                crate::billing::seats::Allowance::Unlimited,
            )
            .await
            .expect("an address nobody has is still free in that organisation");
    }

    /// **Signing in names a person, and finds them.**
    ///
    /// `authenticate_person` has no organisation in it. The control is that
    /// a wrong password still answers nothing, so this is not passing
    /// because the lookup matches anybody.
    #[tokio::test]
    async fn signing_in_names_a_person_and_no_organisation() {
        let accounts = accounts().await;
        let user = accounts
            .create_first_admin("kevin", "a long enough password")
            .await
            .unwrap();

        let (found, _) = accounts
            .authenticate_person("kevin", "a long enough password")
            .await
            .unwrap()
            .expect("the right password signs them in");
        assert_eq!(found.id, user.id);

        assert!(
            accounts
                .authenticate_person("kevin", "not the password")
                .await
                .unwrap()
                .is_none(),
            "and the wrong one does not"
        );
        assert!(
            accounts
                .authenticate_person("nobody-called-this", "a long enough password")
                .await
                .unwrap()
                .is_none(),
            "nor does a name nobody has"
        );
    }

    // ── a switched-off account does not sign in, on any path ────────────
    //
    // Three paths reach a `Principal`, and all three refuse a switched-off
    // account in the same place: `password_opens` for a password,
    // [`Accounts::session_holder`] for a token, and `auth::admit` for a
    // trusted proxy header. The third of those was a hole, fixed in the
    // change that added these two tests. The first two were *correct and
    // unpinned* — measured, by deleting both checks and running the whole
    // `--lib` suite, which stayed green.
    //
    // That is the same defect as the hole, one step earlier: a behaviour
    // nothing holds is a behaviour anybody can delete, and nobody would see
    // anything go red. So each of the two below exists to fail, and each has
    // been watched failing against its check removed. `tools/mutation/
    // disabled_proxy.py` is where that is kept.

    /// **The right password does not open a session for a switched-off
    /// account, and does not say that is why.**
    ///
    /// `password_opens` is the check, shared by [`Accounts::authenticate`]
    /// and [`Accounts::authenticate_person`], and asserted here through both
    /// because the point of it being shared is that neither caller can be
    /// the one that forgets.
    ///
    /// **The fixture is one where a switched-off account and a switched-on
    /// one are treated differently**, which is what makes it able to fail:
    /// `dana` signs in on both methods first, with the same password from the
    /// same call, and is then switched off and refused by both. Asserted the
    /// obvious way round — a switched-off account is refused, with nothing
    /// showing it was ever admitted — this would pass against a build with
    /// the check deleted, because a name nothing has is refused too.
    #[tokio::test]
    async fn a_switched_off_account_is_refused_by_both_password_paths() {
        let accounts = accounts().await;
        accounts
            .create_first_admin("kevin", "a long enough password")
            .await
            .unwrap();
        let org = home(&accounts).await;
        // A member, not a second administrator: `set_disabled` refuses to
        // switch off the last one, and a fixture that cannot be switched off
        // is a fixture that proves nothing.
        let (dana, _) = accounts
            .create_user(
                &org,
                "dana",
                "dana@example.com",
                "member",
                crate::billing::seats::Allowance::Unlimited,
            )
            .await
            .unwrap();
        const HERS: &str = "a password of her own";
        accounts.set_password(&org, &dana.id, HERS).await.unwrap();

        // The control, on both methods. Everything that could refuse the
        // assertions below for some other reason — a wrong password, a name
        // nothing has, a membership that is not there — is ruled out by these
        // two passing first.
        assert_eq!(
            accounts
                .authenticate_person("dana", HERS)
                .await
                .unwrap()
                .expect("her password is right and she is switched on")
                .0
                .id,
            dana.id
        );
        assert_eq!(
            accounts
                .authenticate(&org, "dana", HERS)
                .await
                .unwrap()
                .expect("and the organisation-scoped method agrees")
                .id,
            dana.id
        );

        accounts.set_disabled(&org, &dana.id, true).await.unwrap();

        // And she is still the row both statements find. Neither filters
        // `disabled` — which is why the check is in `password_opens` and why
        // deleting it changes no query — so without this the refusals below
        // could be "no such user" and would hold against a tree where
        // nothing works.
        assert!(
            accounts
                .user_by_name(&org, "dana")
                .await
                .unwrap()
                .is_some_and(|u| u.disabled),
            "the lookup still answers with her; what changed is who may come in"
        );

        assert!(
            accounts
                .authenticate_person("dana", HERS)
                .await
                .unwrap()
                .is_none(),
            "the right password must not open a session for a switched-off account"
        );
        assert!(
            accounts
                .authenticate(&org, "dana", HERS)
                .await
                .unwrap()
                .is_none(),
            "nor through the organisation-scoped method, which shares the check"
        );

        // The same answer as a wrong password and as a name nobody has, which
        // is what `api::auth::login` turns into its one message. `Option` is
        // the whole of that: there is no variant for *why*, so nothing
        // downstream can tell the three apart even if it wanted to.
        assert!(accounts
            .authenticate_person("dana", "not her password")
            .await
            .unwrap()
            .is_none());
        assert!(accounts
            .authenticate_person("nobody-called-this", HERS)
            .await
            .unwrap()
            .is_none());

        // And switching her back on is a way back in, so what is refused is
        // the state rather than the account.
        accounts.set_disabled(&org, &dana.id, false).await.unwrap();
        assert!(
            accounts
                .authenticate_person("dana", HERS)
                .await
                .unwrap()
                .is_some(),
            "switched back on, her password works again"
        );
    }

    /// **A token minted for a switched-off account opens nothing.**
    ///
    /// [`Accounts::session_holder`] calls this belt and braces, because
    /// `set_disabled` deletes every `user_sessions` row in the same
    /// transaction as the column — so the obvious route to a live token for a
    /// switched-off account does not exist, and nothing held the filter.
    ///
    /// **There is a route, and it is two public methods in sequence.**
    /// [`Accounts::set_password`] deletes the sessions and then *mints one*,
    /// and it does not look at `disabled`. So `ft set-password dana` on an
    /// account an administrator has switched off hands back a live token, and
    /// this filter is the only thing between that token and a signed-in
    /// request. Which is a real sequence rather than a contrived state: an
    /// operator with a shell resetting a password for somebody who has been
    /// offboarded.
    ///
    /// The fixture is the same shape as the one above. The token is minted
    /// twice — once while she is switched on, which is the control, and once
    /// while she is switched off — because the first proves the mechanism
    /// works at all, and reusing it would not, since `set_disabled` deletes
    /// the row underneath it.
    #[tokio::test]
    async fn a_token_minted_for_a_switched_off_account_opens_nothing() {
        let accounts = accounts().await;
        accounts
            .create_first_admin("kevin", "a long enough password")
            .await
            .unwrap();
        let org = home(&accounts).await;
        let (dana, _) = accounts
            .create_user(
                &org,
                "dana",
                "dana@example.com",
                "member",
                crate::billing::seats::Allowance::Unlimited,
            )
            .await
            .unwrap();

        // The control: the same call, on the same account, while she is
        // switched on. Without it every assertion below would hold against a
        // `session_holder` that refused every token there is.
        let while_on = accounts
            .set_password(&org, &dana.id, "a password of her own")
            .await
            .unwrap();
        assert_eq!(
            accounts
                .session_holder(&while_on)
                .await
                .unwrap()
                .expect("a password change hands back a working session")
                .0
                .id,
            dana.id
        );

        accounts.set_disabled(&org, &dana.id, true).await.unwrap();

        // `set_password` again, now that she is switched off. It deletes the
        // session the control used and inserts a fresh one.
        let while_off = accounts
            .set_password(&org, &dana.id, "a different password")
            .await
            .unwrap();

        // **The row really is there**, which is the whole of why this can
        // fail. `session_holder` refuses a token with no row, so without this
        // the assertion below would pass against a build with the filter
        // deleted — the session having been swept would look exactly like the
        // account having been switched off.
        let rows: i64 = sqlx::query("SELECT count(*) AS n FROM user_sessions WHERE user_id = $1")
            .bind(dana.id.as_str())
            .fetch_one(&accounts.pool)
            .await
            .unwrap()
            .get("n");
        assert_eq!(
            rows, 1,
            "set_password mints a session without looking at `disabled`, and \
             that live row is what this test is about"
        );

        assert!(
            accounts.session_holder(&while_off).await.unwrap().is_none(),
            "a token minted for a switched-off account must not identify anybody"
        );

        // The same answer as a token nothing issued, so nothing learns from
        // the refusal that the account exists and has been switched off.
        assert!(accounts
            .session_holder("not-a-token-anybody-minted")
            .await
            .unwrap()
            .is_none());

        // And switched back on, that same token works — so what was refused
        // is the state and not the token, and the row was never the problem.
        accounts.set_disabled(&org, &dana.id, false).await.unwrap();
        assert_eq!(
            accounts
                .session_holder(&while_off)
                .await
                .unwrap()
                .expect("switched back on, the session she already had is hers")
                .0
                .id,
            dana.id
        );
    }
    /// **The role a request acts with follows the organisation its session is
    /// looking at.**
    ///
    /// The product decision M3b exists for, and the thing `users.role` could
    /// not express: one scalar on an account has nowhere to put the second
    /// answer when somebody administers one organisation and is an ordinary
    /// member of another. [`role_in`] is what replaced it.
    ///
    /// **Asked through `session_holder`, which is the path that matters.**
    /// That is what `auth::admit` calls on every authenticated request, and
    /// what puts the `role` that every `me.role == "admin"` in `api/` reads
    /// onto the `Principal`. A test that compared two `memberships` rows
    /// would be asserting about the table; this asserts about the request.
    ///
    /// **The fixture is one where the two candidate behaviours disagree.**
    /// The *same person*, the *same session token*, read twice, with only
    /// the organisation the session is looking at moved between them — and
    /// two different answers expected. A build that kept one role per
    /// account answers the same thing twice and fails whichever half is not
    /// its constant. The control below is that the two planted roles really
    /// do differ.
    #[tokio::test]
    async fn a_role_is_per_organisation_and_follows_the_session() {
        let (accounts, user, here, next_door) = in_two_organisations().await;

        // The control. `create_first_admin` made them an administrator here;
        // the fixture plants `member` next door.
        let planted: Vec<(String, String)> = sqlx::query_as(
            "SELECT org_id, role FROM memberships WHERE user_id = $1 ORDER BY org_id",
        )
        .bind(user.id.as_str())
        .fetch_all(&accounts.pool.unguarded())
        .await
        .unwrap();
        assert_eq!(planted.len(), 2, "two memberships is the premise");
        assert_ne!(
            planted[0].1, planted[1].1,
            "the two roles have to differ, or 'the role follows the \
             organisation' holds against a build that ignores the \
             organisation: {planted:?}"
        );

        let token = accounts
            .open_session(&user.id, Some(&here))
            .await
            .expect("a browser, signed in");

        let (as_admin, looking_at) = accounts
            .session_holder(&token)
            .await
            .unwrap()
            .expect("the session admits them");
        assert_eq!(looking_at.as_ref().map(|o| o.as_str()), Some(here.as_str()));
        assert_eq!(
            as_admin.role, "admin",
            "looking at the organisation they run, they are its administrator"
        );

        // The same token, moved. Nothing about the account changed.
        assert!(
            accounts
                .switch_session_org(&token, &next_door)
                .await
                .expect("switching"),
            "the switch did not take"
        );
        let (as_member, looking_at) = accounts
            .session_holder(&token)
            .await
            .unwrap()
            .expect("still admitted");
        assert_eq!(looking_at.as_ref().map(|o| o.as_str()), Some("org_second"));
        assert_eq!(
            as_member.role, "member",
            "looking at the organisation they are an ordinary member of, \
             they are an ordinary member. An `admin` here is somebody \
             carrying the administrative interface of one company into \
             another"
        );

        // One account, not two. The role is the only thing that moved.
        assert_eq!(as_admin.id, as_member.id);
        assert_eq!(as_admin.username, as_member.username);
    }

    /// **A promotion is written on the membership, so it is in one
    /// organisation and not the other.**
    ///
    /// `set_role` was `UPDATE users SET role`, which was the same statement
    /// whichever organisation asked it — one row, one answer, everywhere.
    /// It writes `memberships` now.
    ///
    /// The second membership is planted as `admin` and this demotes them
    /// **here**, so the control is sharp: a build still writing `users.role`
    /// would leave one row holding one value and the assertion that the
    /// organisation next door is untouched could not hold.
    #[tokio::test]
    async fn a_promotion_is_in_one_organisation_and_not_the_other() {
        let (accounts, user, here, _next_door) = in_two_organisations().await;
        let planting = accounts.pool.unguarded();
        // `org_first` is minted, so the expectation below is built from the
        // value rather than from a literal that happens to read well.
        assert!(
            here.as_str() < "org_second",
            "the ORDER BY below assumes it"
        );

        // Give them `admin` next door as well, so that both rows hold the
        // same value before the write and the assertion afterwards is about
        // the write having been narrow.
        sqlx::query("UPDATE memberships SET role = 'admin' WHERE user_id = $1")
            .bind(user.id.as_str())
            .execute(&planting)
            .await
            .unwrap();

        // Somebody else to be this organisation's other administrator, so
        // the demotion below is not refused as the last one.
        accounts
            .create_user(
                &here,
                "ana",
                "ana@example.test",
                "admin",
                crate::billing::seats::Allowance::Unlimited,
            )
            .await
            .expect("a second administrator here");

        accounts
            .set_role(&here, &user.id, "member")
            .await
            .expect("demoting them in the organisation they are read in");

        let after: Vec<(String, String)> = sqlx::query_as(
            "SELECT org_id, role FROM memberships WHERE user_id = $1 ORDER BY org_id",
        )
        .bind(user.id.as_str())
        .fetch_all(&planting)
        .await
        .unwrap();
        assert_eq!(
            after,
            vec![
                (here.as_str().to_string(), "member".to_string()),
                ("org_second".to_string(), "admin".to_string()),
            ],
            "a role change reached into the organisation next door. That is \
             the failure `users.role` had by construction and the reason the \
             column is gone"
        );
    }

    /// **The last administrator of an organisation is counted in that
    /// organisation.**
    ///
    /// `active_admins` asked `users.role = 'admin'` with a membership filter
    /// beside it, which on an installation with one organisation was the same
    /// question. It asks `memberships.role` now.
    ///
    /// **The fixture had to be rebuilt once, and the reason is worth
    /// keeping.** It first planted one person — the only administrator here,
    /// and an administrator next door too — on the theory that a count which
    /// forgot to pin the organisation would see two. A mutation run said
    /// MISSED. With one account there is one row to count either way, and
    /// the organisation next door is invisible to this statement regardless:
    /// `active_admins` runs through a handle keyed by `acting_in`, so the
    /// `org_isolation` policy on `memberships` answers before any `WHERE`
    /// clause does. **Counting across organisations is not something this
    /// statement can do**, so a test claiming to prevent it was asserting
    /// about a build that cannot exist.
    ///
    /// What is reachable, and what this pins, is the other half: **an
    /// ordinary member is not an administrator**. Ana is a member here, so a
    /// count asking "has a membership" rather than "has an administrator's
    /// membership" sees two and lets the last administrator step down —
    /// which leaves an organisation nobody can administer, and a locked room
    /// is what this check exists to prevent.
    #[tokio::test]
    async fn the_last_administrator_is_the_last_one_here() {
        let (accounts, user, here, _next_door) = in_two_organisations().await;
        let planting = accounts.pool.unguarded();

        sqlx::query(
            "UPDATE memberships SET role = 'admin' WHERE user_id = $1 AND org_id = 'org_second'",
        )
        .bind(user.id.as_str())
        .execute(&planting)
        .await
        .unwrap();

        // **Somebody else here, and an ordinary member.** Without her there
        // is one row to count however the count is written, and every
        // candidate behaviour agrees — which is what a mutation run said
        // about the first version of this test.
        let (ana, _password) = accounts
            .create_user(
                &here,
                "ana",
                "ana@example.test",
                "member",
                crate::billing::seats::Allowance::Unlimited,
            )
            .await
            .expect("an ordinary member of this organisation");
        let hers: String =
            sqlx::query_scalar("SELECT role FROM memberships WHERE user_id = $1 AND org_id = $2")
                .bind(ana.id.as_str())
                .bind(here.as_str())
                .fetch_one(&planting)
                .await
                .unwrap();
        assert_eq!(
            hers, "member",
            "the second person has to be an ordinary member, or this counts \
             two administrators for the right reason and proves nothing"
        );

        let refused = accounts
            .set_role(&here, &user.id, "member")
            .await
            .expect_err(
                "the only administrator of this organisation cannot be made a \
                 member while everybody else here is an ordinary member",
            );
        assert!(
            refused.to_string().contains("only administrator"),
            "refused by the wrong thing: {refused}"
        );

        // And the positive control: promote Ana, and the same call goes
        // through. Without this the test would pass against a build that
        // refused every demotion.
        accounts
            .set_role(&here, &ana.id, "admin")
            .await
            .expect("promoting the other member here");
        accounts
            .set_role(&here, &user.id, "member")
            .await
            .expect("with somebody else to administer it, they may step down");
    }

    /// **Nothing in the schema can refuse to let an organisation be
    /// deleted**, asked of the catalogue rather than of a list.
    ///
    /// Three faults in this one function have had the same shape: a foreign
    /// key pointing *into* the set of tables the organisation cascades
    /// through, from a row the cascade had not reached yet, refusing the
    /// whole `DELETE`. `grants_subject_id_fkey` was the first and was found
    /// by a test that deleted an organisation for real;
    /// `users_are_principals` was the second and was found by a **customer**,
    /// after his subscription had been ended and refunded;
    /// `team_positions_role_id_fkey` was the third and is the only `on delete
    /// restrict` in the schema. Each was invisible until the one before it
    /// was fixed.
    ///
    /// A behavioural test can only find the next one by having a row in the
    /// table it is in, which is why three were missed: the fixtures those
    /// tests use build an organisation with almost nothing in it. **So the
    /// set comes from the catalogue** — `isolation::inventory`'s shape, and
    /// for its reason: a hand-written list checked against itself passes for
    /// ever, and nobody has to remember to add the next table.
    ///
    /// ## What is asserted, and what it is honestly worth
    ///
    /// Every foreign key whose *referenced* table is reached by cascade from
    /// `organizations` is either:
    ///
    ///  * `cascade` or `set null` — the delete resolves it, whatever the
    ///    order;
    ///  * or in [`CANNOT_BLOCK_A_DELETE`] below, which is a list of
    ///    judgements and not a list of names: each entry says why that one
    ///    does not strand a customer.
    ///
    /// **It does not prove the delete succeeds.** Postgres fires the cascade
    /// and the `no action` checks from one statement in an order this test
    /// does not model, and the four measured below are safe *because they
    /// were measured*, not because of a rule. What this does is make a new
    /// migration that adds a `restrict`, or a reference into this set from a
    /// table that survives the delete, **red** — with the name of the
    /// constraint and the reason it matters — instead of shipping and being
    /// found by whoever presses the button next.
    #[tokio::test]
    async fn nothing_in_the_schema_can_refuse_to_delete_an_organisation() {
        /// The ones that point into the cascade set and are known not to
        /// strand a delete. Adding a line here is a claim, and the claim
        /// belongs in the pull request that adds it.
        const CANNOT_BLOCK_A_DELETE: &[(&str, &str)] = &[
            (
                "users_are_principals",
                "the one reference from a table that deliberately survives \
                 the delete. `delete_organization` moves the principal a \
                 `users` row names to the installation's own organisation \
                 rather than letting it go, so the row is still there when \
                 the cascade runs",
            ),
            (
                "team_positions_role_id_fkey",
                "`restrict`, so it refuses before the cascade can empty the \
                 positions. `delete_organization` deletes the organisation's \
                 team positions first",
            ),
            (
                "grants_subject_id_fkey",
                "reached only through `directories`, so the cascade has not \
                 emptied it when `principals` goes. `delete_organization` \
                 deletes the organisation's grants first",
            ),
            (
                "grants_granted_by_fkey",
                "the other half of the same row, deleted by the same statement",
            ),
            (
                "secrets_created_by_fkey",
                "`secrets` has no foreign key to `organizations` at all and \
                 is deleted by `delete_organization` before anything else",
            ),
            (
                "consumption_events_ran_as_fkey",
                "measured: deleted by its own `org_id` cascade in time",
            ),
            (
                "directories_created_by_fkey",
                "measured: deleted by its own `org_id` cascade in time, and \
                 exercised by every delete test here — `provision_organization` \
                 writes a directory with an author",
            ),
            (
                "environments_created_by_fkey",
                "measured: deleted by its own `org_id` cascade in time",
            ),
            (
                "projects_created_by_fkey",
                "measured: deleted by its own `org_id` cascade in time",
            ),
            (
                "workspaces_created_by_fkey",
                "measured: deleted by its own `org_id` cascade in time",
            ),
            (
                "hosts_created_by_fkey",
                "measured: `hosts` cascades before `principals`, and \
                 `an_organisation_renting_machines_is_deleted_and_nothing_here_releases_them` \
                 deletes one with three of them",
            ),
            (
                "teams_created_by_fkey",
                "measured: deleted by its own `org_id` cascade in time",
            ),
            (
                "teams_id_fkey",
                "a team's own principal, in the organisation being deleted; \
                 both sides cascade from it",
            ),
            ("teams_id_org_id_fkey", "the same row by the same argument"),
            (
                "agent_account_switches_from_account_id_fkey",
                "measured: deleted by its own `org_id` cascade in time",
            ),
            (
                "agent_account_switches_to_account_id_fkey",
                "measured: deleted by its own `org_id` cascade in time",
            ),
            (
                "sessions_agent_account_id_fkey",
                "measured: deleted by its own `org_id` cascade in time",
            ),
            (
                "skill_pins_version_id_fkey",
                "measured: deleted by its own `org_id` cascade in time",
            ),
        ];

        let db = Db::open_for_test().await.unwrap();
        let found: Vec<(String, String, String, String)> = sqlx::query_as(
            // The cascade closure from `organizations`, and then every
            // foreign key that points into it and is neither `cascade` nor
            // `set null`. `confdeltype` is `a` for no action, `r` for
            // restrict, `c` for cascade, `n` for set null.
            "WITH RECURSIVE reached(rel) AS (\
                 SELECT 'organizations'::regclass \
                 UNION \
                 SELECT c.conrelid FROM pg_constraint c JOIN reached r ON c.confrelid = r.rel \
                  WHERE c.contype = 'f' AND c.confdeltype = 'c') \
             SELECT c.conname::text, src.relname::text, tgt.relname::text, c.confdeltype::text \
               FROM pg_constraint c \
               JOIN pg_class src ON src.oid = c.conrelid \
               JOIN pg_class tgt ON tgt.oid = c.confrelid \
              WHERE c.contype = 'f' AND c.confdeltype NOT IN ('c', 'n') \
                AND c.confrelid IN (SELECT rel FROM reached) \
              ORDER BY c.conname",
        )
        .fetch_all(&db.pool().unguarded())
        .await
        .expect("asking the catalogue what could refuse a delete");

        // **The control, first.** Without it this assertion holds just as
        // well against a query that returned nothing — a typo in the
        // recursive term, a renamed catalogue column — which is the same
        // green for the opposite reason.
        assert!(
            found.len() >= CANNOT_BLOCK_A_DELETE.len(),
            "the catalogue answered {} references into the organisation \
             cascade and this test knows of {}. The query has stopped \
             finding them, so it is no longer guarding anything",
            found.len(),
            CANNOT_BLOCK_A_DELETE.len()
        );

        let unjudged: Vec<String> = found
            .iter()
            .filter(|(name, ..)| !CANNOT_BLOCK_A_DELETE.iter().any(|(known, _)| known == name))
            .map(|(name, from, to, action)| {
                let how = if action == "r" {
                    "restrict"
                } else {
                    "no action"
                };
                format!("{name}: {from} -> {to}, on delete {how}")
            })
            .collect();
        assert!(
            unjudged.is_empty(),
            "a foreign key points into the set of tables an organisation \
             cascades through, and nothing says it cannot stop the delete:\n  \
             {}\n\n\
             That is the shape of the three faults this function has already \
             had, the second of which was found by a customer whose \
             subscription had been ended and refunded before the delete \
             refused. Delete the organisation of a fixture that has a row in \
             the referencing table and see what happens; then either make \
             `delete_organization` clear it, or add it to \
             `CANNOT_BLOCK_A_DELETE` with what you measured.",
            unjudged.join("\n  ")
        );

        // And the other direction: a judgement left behind for a constraint
        // that no longer exists is a line nobody will read again, and it
        // hides the day a renamed constraint stops being covered.
        let stale: Vec<&str> = CANNOT_BLOCK_A_DELETE
            .iter()
            .map(|(name, _)| *name)
            .filter(|name| !found.iter().any(|(found, ..)| found == name))
            .collect();
        assert!(
            stale.is_empty(),
            "these are excused and no longer in the schema, so the excuse is \
             covering nothing: {stale:?}"
        );
    }

    /// **The installation's own organisation is refused by the function that
    /// deletes, not only by the route in front of it.**
    ///
    /// `installation.org_id` references `organizations(id)` with `on delete
    /// cascade`, so that delete takes the `installation` row with it and the
    /// control plane comes back up with nothing to be. `api::selling` refuses
    /// it too and that refusal is the one a person reads — this is the half
    /// that survives a second route onto this function, which is one
    /// registration away and has no reason to remember.
    ///
    /// The `installation` row is counted afterwards, because that row is what
    /// the deployment loses and a test that only counted organisations would
    /// be about a branch rather than about the consequence.
    #[tokio::test]
    async fn the_installations_own_organisation_cannot_be_deleted() {
        let (db, _admin) = Db::open_for_test_owned().await.unwrap();
        let accounts = Accounts::new(db.pool().clone());
        let here = home(&accounts).await;

        let refused = accounts
            .delete_organization(&here)
            .await
            .expect_err("the organisation this Firetower runs as was deleted");
        assert!(
            refused.to_string().contains("runs as"),
            "refused by the wrong thing, so this would stop refusing the \
             moment that other thing went away: {refused}"
        );

        let installation: i64 = sqlx::query_scalar("SELECT count(*) FROM installation")
            .fetch_one(&db.pool().unguarded())
            .await
            .expect("counting the installation row");
        assert_eq!(
            installation, 1,
            "the installation row is gone, so this deployment no longer \
             knows which organisation it is"
        );

        // **The control.** A second organisation on the same installation
        // deletes, so the refusal above is about *which* organisation and
        // not about `delete_organization` refusing everything.
        accounts
            .create_signup_user("owner@beech.example")
            .await
            .expect("an account with no organisation");
        let made = accounts
            .adopt_organization("Beech", "owner@beech.example")
            .await
            .expect("a second organisation");
        let theirs = crate::org::Org::resolved(made.organization.id.as_str());
        accounts
            .delete_organization(&theirs)
            .await
            .expect("an organisation that is not the installation's own");
        let left: i64 = sqlx::query_scalar("SELECT count(*) FROM organizations WHERE id = $1")
            .bind(theirs.as_str())
            .fetch_one(&db.pool().unguarded())
            .await
            .expect("counting");
        assert_eq!(left, 0);
    }

    /// **The identity each account is referenced by, told apart from the one
    /// it is not.**
    ///
    /// The route tests in `api::selling` assert the consequence — the
    /// organisation goes, the account still reads back. This asserts the
    /// mechanism, because the two kinds of principal in a deleted
    /// organisation have to be told apart and a delete that moved *both*
    /// would leave somebody an identity in the installation's organisation
    /// for every organisation they ever left, each one holding a slug.
    ///
    /// Three people in one organisation, and the first two are the kind that
    /// moves:
    ///
    ///  * its administrator, minted with it by `create_organization`, whose
    ///    `principals.id` **is** their `users.id` — the row
    ///    `users_are_principals` names;
    ///  * a colleague the administrator added with `create_user`, which is
    ///    `Whose::Person` **in this organisation** too. **So this is not one
    ///    row but one per account created inside the organisation**, which is
    ///    the real reach of the fault: an organisation whose People pane had
    ///    ever been used was undeletable once for every person in it;
    ///  * and somebody who signed up first and was given a second identity
    ///    here by `adopt_organization`, whose principal id was minted.
    ///    Nothing references it, so it goes with the rest.
    ///
    /// `identities_kept` is the count the delete reports, and it is two.
    #[tokio::test]
    async fn only_the_identity_an_account_is_referenced_by_outlives_the_organisation() {
        let (db, _admin) = Db::open_for_test_owned().await.unwrap();
        let accounts = Accounts::new(db.pool().clone());
        let here = home(&accounts).await;

        let made = accounts
            .create_organization("Acme", "owner", "owner@acme.example")
            .await
            .expect("an organisation and its administrator");
        let mine = crate::org::Org::resolved(made.organization.id.as_str());
        let owner = made.administrator.id.as_str().to_string();

        // The colleague, added the way the People pane adds one: a new
        // account whose own identity is minted **here**.
        let (colleague, _password) = accounts
            .create_user(
                &mine,
                "colleague",
                "colleague@acme.example",
                "member",
                crate::billing::seats::Allowance::Unlimited,
            )
            .await
            .expect("a colleague");
        let colleague = colleague.id.as_str().to_string();

        // The other kind: an account that already existed, given an identity
        // in this organisation with an id of its own.
        accounts
            .create_signup_user("joiner@acme.example")
            .await
            .expect("an account with no organisation");
        let joiner: String = sqlx::query_scalar("SELECT id FROM users WHERE email = $1")
            .bind("joiner@acme.example")
            .fetch_one(&db.pool().unguarded())
            .await
            .expect("the account");
        let plain = db.pool().unguarded();
        crate::access::Access::provision_principal_on(
            &mut plain.acquire().await.unwrap(),
            &OrgId::from_stored(mine.as_str().to_string()),
            crate::access::Whose::PersonAlsoIn(&ft_core::UserId::from_stored(joiner.clone())),
            "joiner",
        )
        .await
        .expect("their identity in this organisation");
        sqlx::query("INSERT INTO memberships (user_id, org_id, role) VALUES ($1, $2, 'member')")
            .bind(&joiner)
            .bind(mine.as_str())
            .execute(&plain)
            .await
            .expect("a second person in the organisation");

        let filed_in = |id: String| {
            let pool = db.pool().unguarded();
            async move {
                sqlx::query_scalar::<_, String>(
                    "SELECT org_id FROM principals WHERE user_id = $1 ORDER BY created_at, org_id",
                )
                .bind(id)
                .fetch_all(&pool)
                .await
                .expect("where this person's identities are")
            }
        };
        assert_eq!(
            filed_in(owner.clone()).await,
            vec![mine.as_str().to_string()],
            "the premise: the administrator's only identity is in the \
             organisation about to be deleted"
        );

        let destroyed = accounts
            .delete_organization(&mine)
            .await
            .expect("the organisation");
        assert_eq!(
            destroyed.identities_kept, 2,
            "the delete moved {} identities. Two accounts in this \
             organisation are referenced by a `users` row and one is not, so \
             moving all three — or one, or none — is the wrong answer however \
             the delete ends",
            destroyed.identities_kept
        );

        assert_eq!(
            filed_in(owner).await,
            vec![here.as_str().to_string()],
            "the administrator's identity is not in the installation's own \
             organisation, which is the only one `user_row_by_id` looks in \
             for somebody with no membership"
        );
        assert_eq!(
            filed_in(colleague).await,
            vec![here.as_str().to_string()],
            "a colleague added inside the organisation lost the identity \
             their account is referenced by, so the delete refuses for every \
             person the People pane ever added"
        );
        assert_eq!(
            filed_in(joiner).await,
            vec![here.as_str().to_string()],
            "the joiner should be left with exactly the identity they had \
             before this organisation existed — their own, in the \
             installation's organisation. A second one here would be a slug \
             taken for every organisation they ever left"
        );
    }

    /// **Deleting an organisation that is not there is an error, not a quiet
    /// success.**
    ///
    /// The caller has already shown the person administers this organisation,
    /// so reaching here with no row means something removed it in between.
    /// Without the `rows_affected` check the transaction commits having done
    /// nothing and the caller reports an organisation destroyed that never
    /// existed — and on the route above, that is a 204 to somebody who is
    /// then told their data is gone.
    #[tokio::test]
    async fn deleting_an_organisation_that_is_not_there_is_an_error() {
        let (db, _admin) = Db::open_for_test_owned().await.unwrap();
        let accounts = Accounts::new(db.pool().clone());
        let invented = crate::org::Org::resolved("o_01jf8s7k3n9q2wz4y6b0t5mxdc");

        let refused = accounts
            .delete_organization(&invented)
            .await
            .expect_err("deleting nothing answered success");
        assert!(
            refused.to_string().contains("removed 0 organisations"),
            "refused by the wrong thing: {refused}"
        );
    }
}
