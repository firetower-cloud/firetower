//! Two organisations in one database, and the proof that neither can reach
//! the other.
//!
//! **What this is for.** Slices B, C and D produce nothing anybody can click.
//! Every one of them is a `WHERE org_id = $1` added to a query that did not
//! have one, and the failure mode of that work is an *absence* — a filter
//! nobody wrote, which looks exactly like a filter nobody needed. Review
//! cannot be the control for that, and neither can the type system: there are
//! **697 query sites in this crate's product code** — 1,163 counting its
//! tests — and not one `sqlx::query!` macro, so every one of them is a
//! runtime string with `.bind()` on the end. The figure read "around 776"
//! until step 2 and is counted rather than estimated now;
//! `isolation::binds` is the gate that exists because the parameter count of
//! a runtime string is nothing's job to check. B3 found
//! fifteen raw queries reaching `secrets` that no type safety flagged. This
//! suite is the control that would have caught them.
//!
//! **Every assertion here is a negative one**, and that is not a style
//! preference. "Organisation A finds its own skill" passes just as happily on
//! a build where A also finds B's. The only assertion that distinguishes the
//! two is "A's lookup of B's thing returns nothing", so that is the only
//! shape allowed below. [`World`] offers `nothing`, `none_of_theirs`,
//! `refused`, `denied`, `differs` and `none_of_theirs_destroyed`, and no
//! positive counterpart.
//!
//! **The last of those is about survival, and it is the only shape that
//! catches a delete.** A write that removes the right rows *and somebody
//! else's too* passes every assertion above it — nothing leaked, nothing was
//! refused, and the rows it took are not coming back. So
//! `none_of_theirs_destroyed` counts the organisation next door either side
//! of this organisation's write and names anything that went. It is still a
//! negative assertion: *none of theirs is missing*, not *A found its own*.
//!
//! **A negative assertion passes against an empty table**, which is the other
//! half of the same problem — and it is the failure this programme hit three
//! times in one night, once because a different rule was doing the refusing
//! and once because an audit script counted `org_id` inside comments. So the
//! fixture audits itself: [`World::built`] plants everything first, then
//! counts what landed in the organisation next door with unscoped SQL
//! straight at the pool, and panics if a table it claims to cover is empty.
//! See [`World::audit`].
//!
//! **Adding a table is one edit.** `surfaces.rs` holds one block per surface:
//! what it plants, how many rows that must leave behind, and what organisation
//! A is then refused. The macro turns each into a test and registers it in
//! the fixture and in the audit. There is nowhere else to go.
//!
//! **The rule all of that is an instance of, for anybody writing a fixture
//! here.**
//!
//! > A fixture for a test about mechanism X must not reach for a path that
//! > switches X off. If the only convenient setup does, the test needs a
//! > control proving the mechanism was live when the assertion ran.
//!
//! This programme has broken it three times and every one was the fixture
//! rather than the test — `World`'s own `Db::as_org` tenants, the
//! row-level-security test built on them, and M2's
//! `accounts_across_organisations()` handing an already-`unguarded` handle
//! to a test about the guard. It keeps happening because the bypassing path
//! is genuinely the easiest way to stand up two organisations, which is what
//! it is for. `docs/org-scoping.md` has all three and the two shapes of
//! control that satisfy the rule; [`World::audit`] is one of them.
//!
//! **What it proves, as of slice E.** The organisation next door is created
//! by [`Accounts::create_organization`] — the same method
//! `POST /api/v1/organizations` calls — so every assertion below is about an
//! organisation that arrived the way production makes one, with the rows a
//! real one has, written by the statements that write a real one.
//!
//! **That is the change worth naming, because of what it replaced.** This
//! paragraph used to read:
//!
//! > The second organisation goes in with raw `INSERT INTO organizations`,
//! > because there is no supported way to create one. So these prove the
//! > *queries* isolate. They do not prove that an organisation created
//! > through a supported path isolates, because no such path exists yet.
//!
//! A suite built on a hand-planted row is a test of SQL. One built on the
//! product's own creation path is a test of the product: anything a future
//! ticket adds to what an organisation *is* arrives in this fixture without
//! anybody remembering to copy it here, and anything it forgets shows up as
//! an organisation these tests cannot stand up.
//!
//! **The thing it could not prove for three slices, and now can.** Neither
//! of these tenants held **somebody who is in both organisations**, because
//! a person had exactly one `principals` row — so every surface in
//! `surfaces.rs` asked *can A reach B's rows* with every person belonging to
//! one organisation. That is why all of them were green over two
//! cross-tenant leaks in `access::filed_where`: the collisions were planted,
//! but the *direction* was reversed and the person could not be in both, so
//! the leaking arrangement was **unconstructible**.
//!
//! `20261215120000_a_principal_is_a_membership.sql` made the shape possible
//! and `surfaces::somebody_in_two_organisations_reaches_each_through_its_own_names`
//! is the fixture that uses it — two people, each a member of both, each in
//! one organisation's `Eng` and holding one organisation's `Backend`,
//! asserted in both directions. Its doc comment carries the diagnosis table.
//!
//! `resolution.rs` still plants its second membership by hand rather than
//! inviting, because what that file is about is the resolution path and an
//! invitation would add a proven address and an acceptance to every fixture
//! in it. It plants the identity beside the membership, which is what
//! `invitations::seat` does and what the product now requires.

mod surfaces;

/// **What the suite covers, against what the schema has.**
///
/// `surfaces.rs` is a list of the surfaces somebody wrote a block for, and
/// for three slices it was also, by default, the only statement of which
/// tables this programme's claims covered. It declared 23 while the schema
/// carried 37 with an `org_id` on them. `inventory` is the file whose job is
/// the whole set, and it takes that set from the catalogue rather than from a
/// list — so a table that gains an organisation later and gets neither a
/// surface nor a written exception is a failing test on the day it lands.
mod inventory;

/// Which organisation a **request** acts in, which M3 moved off
/// `users.org_id` and onto the session.
///
/// Separate from `surfaces.rs` because it asks a different question. That
/// file asks whether a query *filters*; this asks whether the organisation
/// it filters on is the one the request was entitled to — and a call site
/// that resolves the wrong one does not crash, it returns another tenant's
/// rows. It cannot be tested against a real installation, where every
/// organisation-shaped answer is the same answer.
mod resolution;

/// The layer underneath, and the only tests in the crate that are about it.
///
/// Everything in `surfaces.rs` would pass with every policy dropped, because
/// the filter in the query is what answers it. `rls.rs` asks without a
/// filter — see its module documentation for why that is the only shape that
/// tells the two layers apart.
mod rls;

/// **The door with no caller**: a signed hostname, and whose organisation it
/// is.
///
/// Separate from `resolution.rs` because that file is about the organisation
/// a *request* resolves from its session, and this door has no session and no
/// principal by design — the hostname is the credential. It is the same
/// question asked where none of the usual answers exist, and the answer it
/// was getting was the installation's.
mod door;

/// **Getting an artifact out of a session next door**, which is the step
/// before the door above.
///
/// Separate from `door.rs` because it is the other half of the same report:
/// that file is about an artifact that exists and cannot be served, this one
/// is about an artifact that is never listed and never published, so there is
/// nothing for a door to serve. Separate from `surfaces.rs` because the
/// question is not whether a query filters — it is whether a *live worker
/// connection* is reached through a handle somebody re-keyed.
mod publishing;

/// **Is a column joined to a table it does not reference?**
///
/// The third catalogue-driven gate, and the one that asks about *joins*
/// rather than about columns or policies. `principals.id` and `users.id` held
/// equal values on every installation that existed, so a query could join one
/// where the other was meant and be right by coincidence — and one did, for
/// months, with nothing in the crate able to say so. A newtype cannot see it
/// (there is no parameter: it is two table names in a SQL string) and a grep
/// finds the shapes you thought of.
mod joins;

/// **Does every statement bind as many parameters as its SQL names?**
///
/// The one defect class here that neither the compiler nor the surfaces
/// suite can see: `sqlx::query` takes a runtime string, so a `$7` with six
/// binds compiles and fails when the statement runs. Step 2 moved 64
/// predicate call sites and a sweep by hand reported them all done; this
/// rule found four that were not.
mod binds;

use std::collections::BTreeMap;

use anyhow::Result;

use crate::access::Access;
use crate::accounts::Accounts;
use crate::agent_teams::AgentTeams;
use crate::db::Db;
use crate::environments::Environments;
use crate::invitations::Invitations;
use crate::limits::Limits;
use crate::org::Org;
use crate::projects::Projects;
use crate::roles::Roles;
use crate::skills::Skills;
use crate::vault::crypto::RootKey;
use crate::vault::Vault;
use ft_core::{SessionId, UserId, WorkspaceId};

/// What the organisation next door is **called**.
///
/// It used to be its *id*, a literal rather than a ULID so that a failure
/// message named something greppable. [`World::next_door`] creates the
/// organisation through the supported path now, which mints an id like every
/// other organisation's, so what is chosen here is the name — which is on
/// the row, prints beside the id, and is enough to tell the two tenants apart
/// by eye.
const NEXT_DOOR_NAME: &str = "Next Door";

/// The address organisation B's administrator is created with.
///
/// Required by [`crate::accounts::Accounts::create_organization`], and that
/// is not a fixture inconvenience — `auth::policy::SignIn::would_not_prove`
/// rests on `create_first_admin` being the only path in the product that can
/// make an addressless account, and an organisation whose administrator has
/// no address is one nobody can sign in to where a code is asked for.
const ADMIN_NEXT_DOOR_ADDRESS: &str = "admin@next-door.test";

/// The **slug** both organisations' administrators file under, so that every
/// personal path and every `filed_where` clause built from a name collides.
///
/// **It used to be the username, and M2 separated the two.** `users` carried
/// `unique (org_id, username)`, so both organisations could have an `admin`
/// and the colliding slug came along for free, derived from it.
/// `users_by_username` is now unique across the installation: a username
/// names a person, so two organisations cannot both have an `admin` and a
/// fixture that planted one was modelling something the product cannot be.
///
/// **The collision this suite needs is the slug's, and that one is still
/// real.** `principals_by_slug` is `(org_id, slug)` — unchanged by M2, and
/// nothing proposes to change it — so two organisations filing somebody at
/// `u.admin` is a collision the schema permits and `access::filed_where`
/// still has to defend against. The username was only ever how the fixture
/// reached it. So the people `surfaces::users` plants next door take names
/// of their own and are **re-filed** under this slug by `surfaces::refile`,
/// which is the same kind of act as [`World::next_door`]'s raw
/// `INSERT INTO organizations`: something no request can do, done
/// deliberately, to set up a shape production can reach by another route.
pub(crate) const ADMIN: &str = "admin";

/// The slug of a second account in each organisation, who is **not** its
/// only administrator.
///
/// This exists because of a specific way these tests pass for the wrong
/// reason. `set_role`, `set_disabled` and `delete_user` all refuse to touch
/// the last administrator of an organisation — so an attempt by A to demote
/// B's only admin is refused whether or not the `org_id` filter is there, and
/// deleting the filter leaves the suite green. Every by-id write below is
/// aimed at this person instead, who is a member and whose organisation has
/// an administrator besides them.
pub(crate) const DEPUTY: &str = "deputy";

/// What organisation B's people are *called*, now that a username is a
/// person's rather than an organisation's.
///
/// Distinct from [`ADMIN`] and [`DEPUTY`], which are what they are filed
/// under. Only the second of those is a collision the schema still permits.
pub(crate) const ADMIN_NEXT_DOOR: &str = "admin.next-door";
pub(crate) const DEPUTY_NEXT_DOOR: &str = "deputy.next-door";

/// The machine name both organisations use. `hosts` is unique on
/// `(org_id, name)`, so this is a collision the schema permits and
/// [`Db::host_by_name`] has to tell apart.
pub(crate) const MACHINE: &str = "fire-01";

/// The scope and name both organisations file a shared secret under.
///
/// `owner` is empty for both — a secret belonging to the organisation rather
/// than to anybody in it — so scope, name *and* owner agree and `org_id` is
/// the only column left telling the two rows apart. That is the sharpest
/// collision the vault's primary key allows.
pub(crate) const SECRET_SCOPE: &str = "git";
pub(crate) const SECRET_NAME: &str = "github";

/// A settings key both organisations hold, with different values.
pub(crate) const SETTING: &str = "default-agent";

/// Take the `org_isolation` policy off **one** table, for one test.
///
/// [`World::without_the_policies`] is the same act over every table and
/// carries the whole argument. The short version, because this is now
/// reached from outside this module: a negative assertion about a
/// `WHERE org_id = $1` that runs with the policies in force is answered by
/// the policies, so it passes on a build with the filter deleted. The suite
/// tests one layer at a time, and this is how a test outside `isolation/`
/// says which layer it is about.
///
/// One table rather than all of them, because the callers are about one
/// statement each and the rest of the schema should stay as the migrations
/// leave it — a cascade, a foreign key or a second read in the same test is
/// then still running under the shipped policies.
///
/// **Refuses to do nothing.** A table that is not under row-level security
/// means the caller is switching off something that was never on, and every
/// assertion built on it would be measuring the wrong layer while reading
/// as though it measured the right one.
pub(crate) async fn without_the_policy_on(db: &Db, table: &str) {
    assert!(
        table.chars().all(|c| c.is_ascii_lowercase() || c == '_'),
        "{table:?} is not a table name"
    );
    let plain = db.pool().unguarded();
    let on: Option<bool> = sqlx::query_scalar(
        "SELECT c.relrowsecurity FROM pg_class c
           JOIN pg_namespace n ON n.oid = c.relnamespace
          WHERE n.nspname = current_schema() AND c.relname = $1",
    )
    .bind(table)
    .fetch_optional(&plain)
    .await
    .unwrap_or_else(|e| panic!("asking whether {table} is under a policy: {e}"));
    assert_eq!(
        on,
        Some(true),
        "{table} is not a table under row-level security in this schema, so \
         taking the policy off it is a no-op and the test that asked for this \
         is not the test it says it is"
    );
    sqlx::query(&format!("ALTER TABLE {table} DISABLE ROW LEVEL SECURITY"))
        .execute(&plain)
        .await
        .unwrap_or_else(|e| panic!("taking the policy off {table}: {e}"));
}

/// One organisation, and the handles that act as it.
pub(crate) struct Tenant {
    pub org: Org,
    /// The database, acting as this organisation. For A this is the
    /// installation's own handle; for B it is [`Db::as_org`], which is the
    /// one seam this crate has and deliberately the one production will use.
    pub db: Db,
    /// Access, acting as this organisation.
    ///
    /// **The same seam as [`Tenant::db`], and step 2 is what made it
    /// necessary.** `Access::personal_root` and `Access::reach` used to
    /// answer from a person's id alone, because a person had one principal
    /// and it named one organisation. A person with a principal per
    /// organisation has a root and a reach *per organisation*, so both now
    /// resolve through the handle's own — which means a fixture asking about
    /// the organisation next door has to hold that organisation's handle,
    /// exactly as production's [`crate::AppState::acting_in`] does.
    ///
    /// Before this, `w.access.personal_root(w.b.id("admin"))` read as a
    /// question about B and was answered about A. It did not answer wrongly —
    /// `personal_root` would rather refuse than hand back the wrong root, so
    /// it said *is not somebody here* — but the shape that reads naturally
    /// and is wrong is the one to remove.
    ///
    /// Unguarded like everything else the fixture holds: `Access::as_org`
    /// carries the pool's guard setting across, so this is [`World::bare`]'s
    /// unguarded pool keyed to one organisation rather than a second way in.
    pub access: Access,
    /// What the fixture planted here, by name.
    ///
    /// A map rather than fields, so that a new surface in `surfaces.rs` is
    /// one edit and not two.
    planted: BTreeMap<&'static str, String>,
}

impl Tenant {
    /// What the fixture planted under this name.
    ///
    /// Panics rather than returning an `Option`: a missing key is a surface
    /// asking for something no `plants` block wrote, which is a bug in the
    /// suite and not a result about the product.
    #[track_caller]
    pub fn id(&self, what: &str) -> &str {
        self.planted.get(what).unwrap_or_else(|| {
            panic!(
                "nothing called {what:?} was planted in {}. The `plants` block \
                 that writes it has to run before the surface that asks for \
                 it — they run in the order they are declared in surfaces.rs. \
                 Planted here: {:?}",
                self.org,
                self.planted.keys().collect::<Vec<_>>()
            )
        })
    }

    /// Record something the fixture planted.
    pub fn plant(&mut self, what: &'static str, id: impl Into<String>) {
        let id = id.into();
        assert!(
            !id.is_empty(),
            "{what} was planted in {} as an empty string",
            self.org
        );
        if let Some(already) = self.planted.insert(what, id) {
            panic!("{what} was planted twice in {} ({already})", self.org);
        }
    }

    pub fn admin(&self) -> UserId {
        UserId::from_stored(self.id("admin").to_string())
    }

    pub fn deputy(&self) -> UserId {
        UserId::from_stored(self.id("deputy").to_string())
    }

    pub fn session(&self) -> SessionId {
        SessionId::from_stored(self.id("session").to_string())
    }

    pub fn workspace(&self) -> WorkspaceId {
        WorkspaceId::from_stored(self.id("session").to_string())
    }
}

/// One database, two organisations, and the vocabulary for asking one about
/// the other.
pub(crate) struct World {
    /// Us.
    pub a: Tenant,
    /// Them. Everything below asks `a` about something of `b`'s.
    pub b: Tenant,

    /// Shared by both, because they are one installation's: one pool, one
    /// root key, one process. That is the point — the separation has to come
    /// from the queries and the derivations, not from running two of
    /// everything.
    pub accounts: Accounts,
    pub invitations: Invitations,
    pub access: Access,
    pub skills: Skills,
    pub roles: Roles,
    pub agent_teams: AgentTeams,
    pub projects: Projects,
    pub environments: Environments,
    /// Which plans a workspace's work may be charged to, and what the next
    /// workspace starts on.
    pub limits: Limits,
    pub vault: std::sync::Arc<Vault>,

    /// Everything a surface found, raised together by [`World::finish`].
    leaks: std::sync::Mutex<Vec<String>>,
}

impl World {
    /// Both organisations, everything planted, and the fixture checked
    /// against the database before a single assertion runs.
    ///
    /// The schema exactly as the migrations leave it, policies included. This
    /// is what `rls.rs` wants, because the policies are its subject.
    pub async fn built() -> Self {
        let mut world = Self::bare().await;
        surfaces::plant_everything(&mut world).await;
        world.audit().await;
        world
    }

    /// The same, with slice D's row-level-security policies switched off.
    ///
    /// **This is what `surfaces.rs` runs on, and leaving it out would have
    /// been the most expensive "check that cannot fail" this programme has
    /// produced.** Every assertion in that file is a negative one about the
    /// `WHERE org_id = $1` in a query — it is the control that would have
    /// caught the fifteen raw queries reaching `secrets`, and the control
    /// that has to keep catching the next fifteen. With the policies in
    /// force, the database would answer every one of those negatives
    /// *whether or not the query filtered at all*: the suite would go green
    /// on a build with slices B and C reverted, and nobody would know.
    ///
    /// So the layer underneath is taken away for the duration, and the two
    /// suites test one layer each. `rls.rs` is the one that puts it back.
    ///
    /// Only the policies, not the role switch. The statements still go
    /// through `SET LOCAL ROLE`, so what `surfaces.rs` exercises is the
    /// shipped code path with nothing enforcing on it — which is also the
    /// `Arm::Wrapped` shape `db::tx_overhead` prices.
    pub async fn without_the_policies() -> Self {
        let world = Self::built().await;
        let pool = world.a.db.pool().unguarded();
        let covered: Vec<String> = sqlx::query_scalar(
            "SELECT c.relname::text
               FROM pg_class c
               JOIN pg_namespace n ON n.oid = c.relnamespace
               JOIN pg_policy p ON p.polrelid = c.oid
              WHERE n.nspname = current_schema() AND p.polname = 'org_isolation'",
        )
        .fetch_all(&pool)
        .await
        .expect("the tables the migration put a policy on");
        assert!(
            !covered.is_empty(),
            "no table in this schema is under an `org_isolation` policy, so              switching them off proves nothing and `rls.rs` is testing an empty              set. The migration finds them in the catalogue — if it stopped              finding any, that is the failure"
        );
        for table in covered {
            sqlx::query(&format!("ALTER TABLE {table} DISABLE ROW LEVEL SECURITY"))
                .execute(&pool)
                .await
                .unwrap_or_else(|e| panic!("taking the policy off {table}: {e}"));
        }
        world
    }

    /// Organisation A from a first boot, organisation B written in beside it.
    async fn bare() -> Self {
        let (db, admin) = Db::open_for_test_owned().await.expect("a test database");
        let ours = Org::resolved(db.org().await.expect("the installation's organisation"));

        // **Unguarded, and it is the fixture's only concession to slice D.**
        // These components are shared by both organisations because they are
        // one installation's, and the `plants` blocks use them to write rows
        // into the organisation *next door* — which is something no request
        // can do and which the row-level-security policies rightly refuse.
        // `Db` is not in this list: `a.db` and `b.db` each resolve their own
        // organisation through `org::Home`, so everything `surfaces.rs` asks
        // of a `Db` is asked through the guard as well as through the filter.
        //
        // What that costs is nothing this file was claiming. Every assertion
        // in `surfaces.rs` is about the `WHERE org_id = $1` in the query, and
        // would pass with every policy dropped; `rls.rs` is where the policy
        // layer is asked about, and it asks on the default path.
        let plain = db.pool().unguarded();
        let accounts = Accounts::new(plain.clone());
        let invitations = Invitations::new(plain.clone());
        let access = Access::new(plain.clone());
        let skills = Skills::new(plain.clone());
        let roles = Roles::new(plain.clone());
        let agent_teams = AgentTeams::new(plain.clone());
        let projects = Projects::new(plain.clone());
        let environments = Environments::new(plain.clone());
        let limits = Limits::new(plain.clone());
        let vault = std::sync::Arc::new(Vault::new(plain.clone(), RootKey::generate()));

        let (theirs, admin_next_door) = Self::next_door(&db).await;

        let mut a = Tenant {
            db: db.as_org(ours.clone()),
            access: access.as_org(&ours),
            org: ours,
            planted: BTreeMap::new(),
        };
        a.plant("admin", admin);

        let mut b = Tenant {
            db: db.as_org(theirs.clone()),
            access: access.as_org(&theirs),
            org: theirs,
            planted: BTreeMap::new(),
        };
        // **Planted here rather than in `surfaces::users`**, which is where
        // it was while a second organisation had to be written in by hand.
        // Both tenants' administrators now come out of a supported creation
        // path and are planted in the same place, one line apart.
        b.plant("admin", admin_next_door);

        Self {
            a,
            b,
            accounts,
            invitations,
            access,
            skills,
            roles,
            agent_teams,
            projects,
            environments,
            limits,
            vault,
            leaks: std::sync::Mutex::new(Vec::new()),
        }
    }

    /// A second organisation, **through the supported path**.
    ///
    /// **This is the one function slice E was written to change, and it is
    /// worth more than the endpoint it uses.** What it was:
    ///
    /// ```ignore
    /// sqlx::query("INSERT INTO organizations (id, name) VALUES ($1, $2)")
    /// ```
    ///
    /// — because there was no supported way to create one, so every isolation
    /// claim in this programme proved that the *queries* isolate and not that
    /// an organisation *arriving the way production makes one* isolates. The
    /// module documentation carried that limitation for three slices and
    /// named this function as the line that would replace it.
    ///
    /// It now calls [`Accounts::create_organization`], which is the same
    /// method `POST /api/v1/organizations` calls. So everything below is
    /// asked of an organisation with the rows a real one has, written by the
    /// statements that write a real one, in the order they write them — and a
    /// future change to what an organisation is made of arrives here without
    /// anybody having to remember to copy it.
    ///
    /// **The credential is not checked here, and that is the same split
    /// `create_first_admin` already has.** Who may create an organisation is
    /// `crate::provisioning`'s question, answered in the handler;
    /// `Accounts::create_organization` is the write. `Db::open_for_test_owned`
    /// calls `create_first_admin` directly for exactly the same reason, and
    /// what *this* suite is about is whether the rows isolate. The
    /// credential, the gate hole and the refusals are asserted through the
    /// real router in `api::organizations::tests`.
    ///
    /// ## What the administrator it creates is
    ///
    /// Organisation B's administrator, which `surfaces::users` used to create
    /// with `create_user` and no longer does — so the row counts that surface
    /// declares are unchanged, because the account has moved rather than been
    /// added. It is planted as `b`'s `"admin"` in [`World::bare`], which is
    /// where `a`'s has always been planted, and the two tenants are symmetric
    /// for the first time: **both organisations' administrators now come from
    /// a supported creation path.**
    ///
    /// Re-filing them under the colliding [`ADMIN`] slug stays in
    /// `surfaces::users`, because that is the act no request can do and the
    /// collision is that surface's subject.
    ///
    /// ## The id is a ULID now, and that is a real loss
    ///
    /// It used to be the literal `org_next_door`, so a failure message named
    /// something greppable. A supported path mints a `ft_core::OrgId` like
    /// every other organisation, and taking the id as a parameter would be a
    /// test-only shape in the one function whose whole point is that it is
    /// not one. What is kept is the **name**: `Next Door`, which is on the
    /// row, is what a failure message about an `Org` prints alongside the id,
    /// and is enough to tell the two tenants apart by eye.
    async fn next_door(db: &Db) -> (Org, String) {
        // Unguarded, like every component in `bare`: this writes a second
        // organisation from an installation that belongs to the first.
        // `Accounts::create_organization` turns the guard off itself, for the
        // reason its own documentation gives — the organisation does not
        // exist when its transaction opens — so this handle only has to be
        // able to reach it.
        let accounts = Accounts::new(db.pool().unguarded());
        let made = accounts
            .create_organization(NEXT_DOOR_NAME, ADMIN_NEXT_DOOR, ADMIN_NEXT_DOOR_ADDRESS)
            .await
            .expect("a second organisation, through the supported path");
        (
            // The id off the row the supported path wrote. `Org::resolved` is
            // the resolution path, and what it is resolving here is an
            // organisation this process has just created rather than a string
            // a test chose.
            Org::resolved(made.organization.id.as_str()),
            made.administrator.id.as_str().to_string(),
        )
    }

    // ── the control on the controls ───────────────────────────────────

    /// Count what the fixture claims to have planted next door, and refuse to
    /// run if any of it is missing.
    ///
    /// **Every assertion in this suite is a negative one, and a negative
    /// assertion passes against an empty table.** So this runs once every
    /// surface has planted and before any of them asks anything, reaches
    /// *straight at the pool* — no `Scoped`, deliberately, because the thing
    /// under test is the scoping and a scoped count would be marking its own
    /// homework — and asserts that organisation B actually holds rows in
    /// every table a surface claims to cover.
    ///
    /// It is the difference between "A cannot see B's secret" and "there is
    /// no secret".
    async fn audit(&self) {
        // Unguarded as well as unscoped. The point of this count is to look
        // at the organisation next door from the organisation here, which is
        // what both layers exist to stop — so it has to be outside both of
        // them or it would be marking its own homework twice over.
        let pool = self.a.db.pool().unguarded();
        for (table, least) in surfaces::EVERY_ROW.iter().flat_map(|rows| rows.iter()) {
            // Interpolated, so: a table name is an identifier and nothing
            // here comes from outside this file.
            assert!(
                table.chars().all(|c| c.is_ascii_lowercase() || c == '_'),
                "{table:?} is not a table name"
            );
            let held: i64 =
                sqlx::query_scalar(&format!("SELECT count(*) FROM {table} WHERE org_id = $1"))
                    .bind(self.b.org.as_str())
                    .fetch_one(&pool)
                    .await
                    .unwrap_or_else(|e| {
                        panic!("counting {table} in the organisation next door: {e}")
                    });
            assert!(
                held >= *least,
                "the fixture claims {least} row(s) in {table} for the organisation \
                 next door and the database holds {held}. Every assertion in this \
                 suite is a negative one, so an empty table would make it pass \
                 without proving anything — fix the `plants` block, not this check"
            );
        }
    }

    /// Every row the organisation next door holds in one table, named by an
    /// expression of this suite's choosing.
    ///
    /// Straight at the pool and unscoped, for the reason [`World::audit`]
    /// counts that way: the thing under test is the scoping, so a scoped read
    /// would be marking its own homework. Read either side of a write by
    /// [`World::none_of_theirs_destroyed`].
    ///
    /// `key` is an SQL expression rather than a column, so that a table whose
    /// key is two columns — `agent_lines` is `(session_id, line_no)` — can
    /// still name its rows. Nothing here comes from outside `surfaces.rs`.
    pub async fn rows_next_door(&self, table: &str, key: &str) -> Vec<String> {
        assert!(
            table.chars().all(|c| c.is_ascii_lowercase() || c == '_'),
            "{table:?} is not a table name"
        );
        sqlx::query_scalar::<_, String>(&format!(
            "SELECT {key} FROM {table} WHERE org_id = $1 ORDER BY 1"
        ))
        .bind(self.b.org.as_str())
        .fetch_all(&self.a.db.pool().unguarded())
        .await
        .unwrap_or_else(|e| panic!("reading {table} in the organisation next door: {e}"))
    }

    // ── the vocabulary, and it is deliberately one-sided ──────────────
    //
    // There is no `found`, no `sees`, no positive counterpart to any of
    // these, and that is the point of the module. A test that asserts an
    // organisation reads its own row passes on a build where it reads
    // everybody's.
    //
    // **Nothing here panics.** Each one records, and [`World::finish`] —
    // which the macro calls at the end of every surface — raises the lot
    // together. A suite whose job is coverage must not stop at the first
    // leak: when a shared predicate is wrong, one run should name every
    // query it reaches rather than one of them at a time.

    /// Record that organisation A reached something of B's.
    #[track_caller]
    fn leaked(&self, told: String) {
        let at = std::panic::Location::caller();
        self.leaks
            .lock()
            .expect("the suite's own tally")
            .push(format!("{}:{} — {told}", at.file(), at.line()));
    }

    /// Raise everything this surface found, or pass.
    ///
    /// Called by the `surfaces!` macro after each block, so a surface cannot
    /// forget it.
    pub fn finish(&self) {
        let leaks = self.leaks.lock().expect("the suite's own tally");
        if leaks.is_empty() {
            return;
        }
        panic!(
            "{} of this organisation's reads returned something belonging to \
             the organisation next door:\n\n{}\n",
            leaks.len(),
            leaks.join("\n")
        );
    }

    /// Organisation A asked for something of B's and got nothing back.
    #[track_caller]
    pub fn nothing<T: std::fmt::Debug>(&self, asked: &str, got: Result<Option<T>>) {
        match got {
            Ok(None) => {}
            Ok(Some(leaked)) => self.leaked(format!(
                "{asked}: the organisation next door's row came back here — {leaked:?}"
            )),
            Err(e) => self.leaked(format!(
                "{asked}: this was meant to answer with nothing, and it failed: {e:#}"
            )),
        }
    }

    /// Organisation A listed what it may see and nothing of B's was in it.
    ///
    /// Takes the *whole* list rather than a membership test, so the failure
    /// message names what leaked instead of saying `false`.
    #[track_caller]
    pub fn none_of_theirs<I>(&self, asked: &str, got: Result<I>, theirs: &[&str])
    where
        I: IntoIterator,
        I::Item: AsRef<str> + std::fmt::Debug,
    {
        let got = match got {
            Ok(got) => got,
            Err(e) => return self.leaked(format!("{asked}: {e:#}")),
        };
        let got: Vec<String> = got
            .into_iter()
            .map(|one| one.as_ref().to_string())
            .collect();
        let leaked: Vec<&&str> = theirs
            .iter()
            .filter(|one| got.iter().any(|seen| seen == **one))
            .collect();
        if !leaked.is_empty() {
            self.leaked(format!(
                "{asked}: the organisation next door's {leaked:?} appeared in this \
                 organisation's list {got:?}"
            ));
        }
    }

    /// Organisation A tried to change something of B's and was refused.
    ///
    /// Refused, not silently ineffective: a write that reports success having
    /// changed nothing is a different defect, and an interface built on it
    /// tells somebody their change landed.
    #[track_caller]
    pub fn refused<T: std::fmt::Debug>(&self, asked: &str, got: Result<T>) {
        if let Ok(done) = got {
            self.leaked(format!(
                "{asked}: the write against the organisation next door succeeded — {done:?}"
            ));
        }
    }

    /// Organisation A asked whether something of B's exists and was told no.
    #[track_caller]
    pub fn denied(&self, asked: &str, got: Result<bool>) {
        match got {
            Ok(false) => {}
            Ok(true) => self.leaked(format!(
                "{asked}: answered yes about the organisation next door"
            )),
            Err(e) => self.leaked(format!("{asked}: {e:#}")),
        }
    }

    /// Organisation A removed something of its own and nothing of the
    /// organisation next door went with it.
    ///
    /// **The one assertion here about survival, and it is still a negative
    /// one.** It says *no row of theirs is missing*, not *A can still read its
    /// own* — so it is not the positive counterpart this module refuses to
    /// have. It exists because a destructive defect is invisible to every
    /// other shape above: a delete that takes the right rows *and somebody
    /// else's* satisfies "A cannot see B's" perfectly, and the rows it took
    /// are not coming back.
    ///
    /// **By id and by count, because either alone passes on a build that is
    /// wrong.** A count holds if one row of theirs went and another arrived;
    /// a membership test holds against a table that kept theirs and lost
    /// everything else. Both are checked, and the ids go first because
    /// "`h_01…` was destroyed" is a sentence somebody can act on and "7 became
    /// 6" is not.
    ///
    /// It takes both lists rather than a set of expected ids, so that what it
    /// compares is what the database actually held a moment earlier — an
    /// expected list written here could drift from the fixture and start
    /// asserting about rows nobody plants.
    ///
    /// **It reaches an `UPDATE` as well as a `DELETE`**, by putting the
    /// columns a write can change into the key beside the id — see the
    /// `repositories` block, where the four writes keyed by a repository id
    /// are asked this way. None of them reports a refusal: `delete_repo` and
    /// `set_default_branch` return `()` whether or not a row matched, so
    /// `refused` has nothing to read. What there is to assert is that the row
    /// next door is still the row it was.
    #[track_caller]
    pub fn none_of_theirs_destroyed(&self, what: &str, before: &[String], after: &[String]) {
        let gone: Vec<&String> = before.iter().filter(|one| !after.contains(one)).collect();
        if !gone.is_empty() {
            return self.leaked(format!(
                "{what}: {} row(s) belonging to the organisation next door did \
                 not survive this organisation's write — deleted, or changed \
                 into something else: {gone:?}",
                gone.len()
            ));
        }
        if before.len() != after.len() {
            self.leaked(format!(
                "{what}: the organisation next door held {} row(s) before this \
                 organisation's write and {} after — {before:?} became {after:?}",
                before.len(),
                after.len()
            ));
        }
    }

    /// What organisation A holds is not what organisation B holds.
    ///
    /// For the things that are not queries at all. A preview hostname *is* the
    /// credential that reaches a port on a workspace, and the key that signs
    /// it is derived rather than stored — so the question "can A reach B's"
    /// is asked of two values rather than of a `WHERE` clause.
    #[track_caller]
    pub fn differs<T: PartialEq + std::fmt::Debug>(&self, what: &str, ours: T, theirs: T) {
        if ours == theirs {
            self.leaked(format!(
                "{what}: the two organisations got the same thing — {ours:?}"
            ));
        }
    }
}
