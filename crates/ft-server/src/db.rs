//! The control plane's cache.
//!
//! Nothing here is authoritative. Hosts, repositories and credentials are ours;
//! sessions and events are a projection of what workers reported, rebuildable by
//! reconnecting and replaying from sequence zero.

use crate::access::{filed_where, filed_within, reachable, Level};
use anyhow::{Context, Result};
use ft_core::{
    path::ResourcePath, session::Checkout, Agent, AgentMode, AgentPresence, Compute, Event,
    EventKind, Host, HostId, HostState, Repo, RepoId, ScheduleId, ScheduleRunId, Session,
    SessionId, SessionStatus, TriggerId, WorkspaceId, WorkspaceSize,
};
use sqlx::Row;

pub mod pool;
pub use pool::Pool;

/// What a transaction wrapper and a row-level-security policy cost, measured.
///
/// Benchmarks rather than assertions, so every one of them is `#[ignore]`d and
/// run deliberately. Ticket D0, the gate on slice D.
#[cfg(test)]
mod tx_overhead;

/// What every read of a host selects.
///
/// Written once, and a `const` rather than a literal repeated in four queries —
/// which is not only tidiness. Postgres spells an empty array `'{}'`, and `{}`
/// inside a `format!` is a placeholder: the one of these that was built with
/// `format!` silently had the access predicate substituted *into the array
/// literal*, and the query came back "malformed array literal" with the whole
/// `EXISTS (...)` clause quoted in the message. Substituting a const is not
/// re-parsed, so the braces can only be braces.
const HOST_COLUMNS: &str = "h.*, h.path::text AS path";
/// What counts as being in the fleet: anything but a retired machine.
///
/// A `Local` host is the control plane's own process, which no longer runs
/// anything — see [`ft_core::Compute::Local`]. Its row stays where it is, and
/// [`Db::host_by_id`] still reads it, so every session, workspace and event
/// that points at one still opens. It is kept out of the lists instead, which
/// is the whole of "retired": nothing offers it, nothing schedules onto it,
/// and nothing tries to connect to it.
///
/// One predicate here rather than an exclusion at each of the dozen places
/// that enumerate machines — three pickers, the profile screen, the update
/// targets, the phone. Any one of those being missed makes it selectable
/// again.
///
/// Takes the alias because two queries outside this module need the same
/// answer and do not spell `hosts` the same way: the sweep that removes the
/// machines filed under somebody's own root when they are offboarded
/// ([`crate::accounts`]), and the list that tells an administrator what that
/// sweep would take ([`crate::access::Access::filed_under`]). Both of those
/// want the machines that are *in* the fleet, which is this; a retired row is
/// neither theirs to lose nor anybody's to destroy.
///
/// Fails closed. A row whose `compute` has no `type` at all answers `NULL`
/// rather than true, so it is left out of every list and out of both of those
/// deletes — which is the safe direction for a row this build cannot read.
pub(crate) fn in_the_fleet(alias: &str) -> String {
    format!("{alias}.compute->>'type' <> 'Local'")
}
/// The same trick for repositories: `ltree` does not decode as a `String`
/// without being told to be one.
const REPO_COLUMNS: &str = "r.*, r.path::text AS path";

/// What one host last said about one agent, and when.
pub struct StoredPresence {
    pub host: HostId,
    pub found: AgentPresence,
    pub checked_at: chrono::DateTime<chrono::Utc>,
}

#[derive(Clone)]
pub struct Db {
    pool: Pool,
    /// How far back a read of `consumption_events` may see, in days.
    ///
    /// **`None` is every installation that sells nothing**, which is almost
    /// all of them, and it means exactly what it has always meant: the
    /// ledger is as long as it has been kept. A self-hosted Firetower has no
    /// plan, so it has no retention window, and this change must not quietly
    /// shorten anybody's analytics on the way past.
    ///
    /// `Some(days)` is Firetower Cloud, where the plan says six months and
    /// the signup card now promises it. See [`crate::billing::RETENTION_DAYS`]
    /// for the three places that have to agree, and [`Self::keeping`] for
    /// where this is set.
    ///
    /// **A read filter and never a delete.** Every row is kept; a window is
    /// what is shown. It is true from the first day it ships and reversible
    /// in both directions — lengthen the window and the data is still there.
    retention: Option<i64>,
    /// Which organisation the queries run through this handle belong to.
    ///
    /// Resolved from the `installation` row and kept — see [`crate::org::Home`]
    /// for why that is the only answer today and where the second one will
    /// arrive. Every method here that touches a table carrying `org_id` asks
    /// it, rather than each one inventing a way to find out.
    home: crate::org::Home,
}

impl Db {
    /// Connect and bring the schema up to date.
    ///
    /// The message on failure names the URL, because "connection refused" with
    /// no address is the least useful thing a program can say at start-up.
    pub async fn open(url: &str) -> Result<Self> {
        // Sized from the machine rather than hardcoded, and no organisation
        // may hold all of it — see [`pool`] for both numbers and why they are
        // those numbers.
        let settings = pool::Settings::chosen();
        let pool = Pool::open(url, settings).await?;
        pool.announce();

        Self::migrated(pool).await
    }

    /// Bound every read of `consumption_events` to a window.
    ///
    /// Called once at start-up, after [`crate::billing::Billing`] is loaded,
    /// because what a plan keeps is only a question on a deployment that
    /// sells one. A handle that is never told keeps everything, which is what
    /// every self-hosted installation does today and must go on doing.
    ///
    /// A builder rather than a parameter to [`Self::open`]: the address of
    /// the database and the length of a retention window arrive from
    /// different places and at different times, and `open` is called by every
    /// test fixture in this crate.
    pub fn keeping(mut self, days: Option<i64>) -> Self {
        self.retention = days;
        self
    }

    /// The window, or `None` where nothing bounds it.
    pub fn retention_days(&self) -> Option<i64> {
        self.retention
    }

    /// Whether the database will answer, for `/readyz`.
    ///
    /// A real query rather than inspecting the pool: a pool can hold a
    /// connection that Postgres closed on its side, and reporting ready on the
    /// strength of a handle is how a container passes its health check while
    /// failing every request.
    pub async fn ping(&self) -> Result<()> {
        // `unguarded`, and this one is load-bearing on a brand-new
        // installation. The question is "will the database answer", which is
        // the deployment's and not a tenant's — and on the default path it
        // would be *refused* before the first administrator exists, because
        // there is no organisation to hold it to yet. `/readyz` would then
        // never go green, the container would never become healthy, and
        // nobody could reach the screen that creates the administrator.
        sqlx::query("SELECT 1")
            .execute(&self.pool.unguarded())
            .await
            .context("the database did not answer")?;
        Ok(())
    }

    /// For the vault, which owns its own tables but not its own connection —
    /// one pool, so a secret written while a session starts is in the same
    /// transaction discipline as everything else.
    pub fn pool(&self) -> &Pool {
        &self.pool
    }

    /// The pool, scoped to the organisation these queries belong to.
    ///
    /// **This is how a query in this module gets its `org_id`.** Reaching for
    /// [`Db::pool`] to run one against a table that carries the column is a
    /// review failure — see `docs/org-scoping.md`, and the module
    /// documentation on [`crate::org::Scoped`] for why it is a type rather
    /// than a convention.
    ///
    /// Fails on first boot, between the migrations running and the first
    /// administrator being created, because there is genuinely no
    /// organisation to act in. Nothing that reaches these tables can run then.
    pub async fn scoped(&self) -> Result<crate::org::Scoped> {
        self.home.scoped(&self.pool).await
    }

    /// The same database, read and written as a different organisation.
    ///
    /// The seam, and deliberately the same one [`Pool::as_org`] already is
    /// for the connection limit: when the organisation starts coming from the
    /// URL and being checked against membership, this is where the checked
    /// answer is handed in, and no call site below changes.
    ///
    /// It is also what a test uses to be two tenants against one database —
    /// on purpose. A cross-tenant test that went around the production
    /// resolution path would be proving something about itself.
    /// Public rather than crate-visible, and that gives nothing away: it
    /// takes an [`crate::org::Org`], which has no public constructor, so a
    /// caller outside this crate has no way to name an organisation it was
    /// not handed.
    pub fn as_org(&self, org: crate::org::Org) -> Self {
        Self {
            // **The pool moves too, and that was always the intent.** This
            // seam is described as the same one `Pool::as_org` is for the
            // connection limit, and it was not: a handle made here kept the
            // installation's key, so a second organisation's queries were
            // rationed against the first's share. Slice D made it matter for
            // a second reason — the pool is also what decides which
            // organisation a statement is held to, so a `Db` acting as one
            // organisation and reading through a pool keyed to another would
            // be filtered to the wrong one.
            pool: self.pool.as_org(org.as_str()),
            retention: self.retention,
            home: crate::org::Home::fixed(org),
        }
    }

    async fn migrated(pool: Pool) -> Result<Self> {
        // Straight at the connections underneath. A migration is not a
        // tenant's query, and the organisation it would be charged to is in a
        // table these statements are in the middle of creating.
        sqlx::migrate!("../../migrations/server")
            .run(pool.raw())
            .await
            .context("applying control-plane migrations")?;
        Ok(Self {
            pool,
            retention: None,
            home: crate::org::Home::default(),
        })
    }

    /// A machine for a test to point at, reached over ssh like every real one.
    ///
    /// Nearly every fixture in this crate wants a *row* rather than a machine:
    /// [`Db::ensure_host`] writes jsonb and dials nothing, and the tests that
    /// need a host that answers inject a transport of their own —
    /// [`crate::forward::testing::worker`], or one of the fakes in
    /// `fleet.rs` — rather than connecting to anything. So one helper, and the
    /// address is the name, which keeps two fixtures in the same test distinct.
    ///
    /// **The organisation is in the address**, because two organisations each
    /// having a machine called `fire-01` is a collision the schema permits —
    /// `unique (org_id, name)` — while two organisations reaching the same
    /// *box* is the thing [`Db::machine_held_elsewhere`] refuses. A fixture
    /// that planted one address in two organisations would be asking for the
    /// refusal rather than for the name collision it means to set up.
    #[cfg(test)]
    pub async fn ensure_test_host(&self, name: &str, added_by: &str) -> Result<Host> {
        let address = format!("{}.{name}", self.org().await?);
        self.ensure_host(name, test_compute(&address), added_by)
            .await
    }

    /// A test database with an organization and an administrator in it.
    ///
    /// Almost everything is owned now — a host belongs to an organization, a
    /// session to a person — and the foreign keys say so, so a test that
    /// inserts one needs the same rows a first boot creates. Returns the
    /// owner's id, which is what those inserts want.
    #[cfg(test)]
    pub async fn open_for_test_owned() -> Result<(Self, String)> {
        let db = Self::open_for_test().await?;
        let accounts = crate::accounts::Accounts::new(db.pool().clone());
        let user = accounts
            .create_first_admin("admin", "first-password")
            .await?;
        let id = user.id.as_str().to_string();
        Ok((db, id))
    }

    /// A `Db` over a schema somebody else has already migrated.
    ///
    /// For `upgrade`, which brings a pre-programme installation up to date
    /// through the real migrator and then has to ask the product questions
    /// about it.
    ///
    /// **It deliberately does not migrate**, and that is not a tidiness
    /// point. The first version of this called `migrated`, on the grounds
    /// that re-running the set is a no-op — and it is, unless the test is
    /// about a migration being *absent*. A mutation run that removed
    /// `20261210120030` from the upgrade and expected
    /// `a_session_open_before_the_upgrade_still_works_after_it` to notice
    /// found this putting it straight back, so the test passed against a
    /// build with the backfill deleted. The schema this adopts is the schema
    /// the upgrade left, and nothing here is allowed to improve it.
    #[cfg(test)]
    pub fn adopt(raw: sqlx::PgPool) -> Self {
        let connections = raw.options().get_max_connections() as usize;
        Self {
            pool: Pool::over(
                raw,
                pool::Settings::of(connections, connections, std::time::Duration::from_secs(10)),
            ),
            /* A fixture keeps everything, which is a self-hosted
            installation and is also what makes a test about a row from
            last year a test about that row. `keeping` is how one asks
            for a window. */
            retention: None,
            home: crate::org::Home::default(),
        }
    }

    /// A database of its own, for one test.
    ///
    /// A schema rather than a container: tests then run in parallel against one
    /// server without seeing each other's rows, and cleaning up is a `DROP`.
    #[cfg(test)]
    pub async fn open_for_test() -> Result<Self> {
        Self::open_for_test_sized(2).await
    }

    /// The same, with room for more than one query at a time.
    ///
    /// Two connections is right for the suite: a test that does one thing
    /// after another needs no more, and a hundred tests each holding ten
    /// would be the thing that makes `cargo test` slow.
    ///
    /// A test about **contention** needs more, and the reason is that the
    /// limit is real. With two connections, eight concurrent session
    /// creations are two concurrent session creations and six queued ones —
    /// so the window a counter row has and a sequence does not never opens,
    /// and the test passes against an implementation that cannot survive its
    /// own premise. See
    /// `claiming_a_number_under_load_hands_out_each_one_once`.
    #[cfg(test)]
    pub async fn open_for_test_sized(connections: usize) -> Result<Self> {
        let url = pool::test_url();

        let schema = format!("test_{}", ulid::Ulid::new().to_string().to_lowercase());

        let pool = sqlx::postgres::PgPoolOptions::new()
            .max_connections(connections as u32)
            // Every connection in this pool works inside the test's own schema.
            .after_connect({
                let schema = schema.clone();
                move |conn, _| {
                    let schema = schema.clone();
                    Box::pin(async move {
                        sqlx::query(&format!("CREATE SCHEMA IF NOT EXISTS {schema}"))
                            .execute(&mut *conn)
                            .await?;
                        // `public` stays on the path: the test's own schema
                        // holds its tables, and `ltree` is installed once, in
                        // `public`, where every schema can reach the type.
                        sqlx::query(&format!("SET search_path TO {schema}, public"))
                            .execute(&mut *conn)
                            .await?;
                        Ok(())
                    })
                }
            })
            .connect(&url)
            .await
            .with_context(|| {
                format!(
                    "these tests need Postgres. Start it with `just db`, or set \
                     DATABASE_URL. Tried {}",
                    redacted(&url)
                )
            })?;

        // Before this run adds one of its own.
        sweep_test_schemas(&pool).await;

        // The per-organisation limit is the whole pool: the point of this
        // pool is that a test gets a schema of its own, and rationing it
        // would only make the suite slower. The limit is still the same
        // mechanism, so a test that wants to see it bite builds its own pool
        // — see `pool::tests`.
        let pool = Pool::over(
            pool,
            pool::Settings::of(connections, connections, std::time::Duration::from_secs(10)),
        );

        Self::migrated(pool).await
    }

    // ── hosts ──────────────────────────────────────────────────────────

    /// Which organization this Firetower belongs to.
    ///
    /// One row, so one answer. It exists as a lookup rather than a constant
    /// because the things that ask — a host coming up, a repository being
    /// connected — happen where there may be nobody signed in to ask instead.
    ///
    /// Through the same [`crate::org::Home`] [`Db::scoped`] uses, so the
    /// writes that read an organisation out of here and the reads that filter
    /// on one cannot disagree about which organisation this handle is — and
    /// so that [`Db::as_org`] moves both.
    pub async fn org(&self) -> Result<String> {
        Ok(self.home.org(&self.pool).await?.as_str().to_string())
    }

    /// Register a host, or leave the existing one alone.
    ///
    /// **A machine is personal until somebody shares it.** It lands at
    /// `u/<whoever added it>/<its name>`, which is the same default every other
    /// kind gets, and moving it into a directory is a deliberate act with a
    /// screen behind it. The alternative — every machine shared on arrival —
    /// means a server somebody added with their own key is reachable by the
    /// whole organisation before they have decided that, and there is no way to
    /// undo a default nobody chose.
    ///
    /// `added_by` is a person's id. Every machine is added by somebody signed
    /// in — nothing registers one at boot any more.
    ///
    /// **A machine belongs to exactly one organisation, and this is where that
    /// is enforced.** See [`Db::machine_held_elsewhere`] for what it costs to
    /// let two have the same one.
    pub async fn ensure_host(&self, name: &str, compute: Compute, added_by: &str) -> Result<Host> {
        if let Some(existing) = self.host_by_name(name).await? {
            return Ok(existing);
        }
        if let Some(address) = self.machine_held_elsewhere(&compute).await? {
            anyhow::bail!(
                "adding {name}: {address} is already a machine in another organisation here. \
                 A machine belongs to exactly one organisation."
            );
        }
        let id = HostId::new();
        let scoped = self.scoped().await?;
        let path = format!(
            "u.{}.{}",
            self.slug_of(added_by).await?,
            ft_core::slug(name)
        );
        sqlx::query(
            "INSERT INTO hosts (id, org_id, name, compute, state, created_at, path, created_by)
             VALUES ($1, $2, $3, $4, $5, $6, $7::ltree, $8)",
        )
        .bind(id.as_str())
        .bind(scoped.org_id())
        .bind(name)
        .bind(serde_json::to_value(&compute)?)
        .bind("Unreachable")
        .bind(chrono::Utc::now())
        .bind(&path)
        .bind(added_by)
        .execute(scoped.pool())
        .await
        .map_err(|e| anyhow::anyhow!("adding {name}: {e}"))?;

        self.host_by_name(name)
            .await?
            .context("host vanished immediately after insert")
    }

    /// The label somebody's paths are built from.
    ///
    /// Here as well as on [`crate::access::Access`] because the two reach the
    /// same column and this crate's tables are written from both: a path is
    /// built wherever a row is created, and a second round trip through another
    /// type to read one text column is not worth the coupling.
    pub async fn slug_of(&self, person: &str) -> Result<String> {
        let scoped = self.scoped().await?;
        sqlx::query_scalar("SELECT slug FROM principals WHERE user_id = $1 AND org_id = $2")
            .bind(person)
            .bind(scoped.org_id())
            .fetch_optional(scoped.pool())
            .await
            .context("looking up a person's slug")?
            .with_context(|| format!("{person} is not somebody here"))
    }

    /// Call a session something else.
    ///
    /// Only the name. The number it was given cannot change — it is what a
    /// renamed session can still be traced back to, and what nothing else is
    /// allowed to take.
    /// Change what a repository does before an agent starts, and where its
    /// variables are written.
    ///
    /// Both are optional and both are answered: `Some(None)` clears one,
    /// `None` leaves it as it was. A form that only edits the setup command
    /// must not silently drop the file path.
    ///
    /// Both scoped for the reason [`Db::delete_repo`] gives, and a setup
    /// command is the sharpest of the writes by id: it is a shell command run
    /// on a machine before an agent starts.
    pub async fn update_repo(
        &self,
        id: &RepoId,
        setup: Option<Option<&str>>,
        env_file: Option<Option<&str>>,
    ) -> Result<()> {
        let scoped = self.scoped().await?;
        if let Some(setup) = setup {
            sqlx::query("UPDATE repos SET setup = $1 WHERE id = $2 AND org_id = $3")
                .bind(setup)
                .bind(id.as_str())
                .bind(scoped.org_id())
                .execute(scoped.pool())
                .await
                .context("saving a setup command")?;
        }

        if let Some(env_file) = env_file {
            sqlx::query("UPDATE repos SET env_file = $1 WHERE id = $2 AND org_id = $3")
                .bind(env_file)
                .bind(id.as_str())
                .bind(scoped.org_id())
                .execute(scoped.pool())
                .await
                .context("saving an environment file path")?;
        }

        Ok(())
    }

    /// Call the workspace this session is in something else, and record who
    /// chose it.
    ///
    /// **One write path with a setter, rather than two that have to agree.**
    /// A person renaming through the endpoint and an agent naming itself on
    /// its first turn are the same statement with a different `by`, and the
    /// difference between them is one predicate: a person may rename as often
    /// as they like and is never refused, while the agent writes only into a
    /// workspace nobody has deliberately named yet.
    ///
    /// `Ok(None)` means the name was written. `Ok(Some(who))` means it was
    /// not, because `who` had already named this place — which only an agent's
    /// write can ever get back, and which is **not an error**: see the tool in
    /// `delegate.rs` for why the agent is told this in plain words instead.
    ///
    /// The guard is in the `WHERE` clause rather than in a read followed by a
    /// write, so two calls arriving at once cannot both find the column null.
    /// The read below only happens once the write has already been refused,
    /// and is there to name the setter in the answer.
    pub async fn rename_session(
        &self,
        id: &SessionId,
        name: &str,
        by: ft_core::NamedBy,
    ) -> Result<Option<ft_core::NamedBy>> {
        let scoped = self.scoped().await?;
        let wrote = sqlx::query(
            "UPDATE workspaces
                SET name = $1, updated_at = $2, name_set_at = $2, name_set_by = $3
              WHERE id = (SELECT workspace_id FROM sessions WHERE id = $4 AND org_id = $6)
                AND org_id = $6
                AND ($5 OR name_set_by IS NULL)",
        )
        .bind(name.trim())
        .bind(chrono::Utc::now())
        .bind(by.as_str())
        .bind(id.as_str())
        // A person always wins, so their write carries no condition at all.
        .bind(by == ft_core::NamedBy::Human)
        .bind(scoped.org_id())
        .execute(scoped.pool())
        .await
        .context("renaming a session")?
        .rows_affected();

        if wrote > 0 {
            return Ok(None);
        }

        // Nothing was written, and there are two reasons it could not have
        // been. Told apart here rather than guessed at by the caller: a
        // workspace somebody has already named is the ordinary case this
        // feature is built around, and a session that has gone is an error.
        //
        // Nothing read back means the row is gone, not that the column is
        // null — a null column is precisely the case the write above does not
        // refuse.
        match self.workspace_named_by(id).await? {
            Some(who) => Ok(Some(who)),
            None => anyhow::bail!("that workspace is no longer here to rename"),
        }
    }

    /// Who deliberately named this session's workspace, if anybody has.
    ///
    /// Read rather than carried on [`ft_core::Session`] because nothing a
    /// person looks at needs it — the rail shows the name, not its
    /// provenance — and one more column on the session list would be one more
    /// thing three clients regenerate for nobody's benefit.
    pub async fn workspace_named_by(&self, id: &SessionId) -> Result<Option<ft_core::NamedBy>> {
        let scoped = self.scoped().await?;
        let row: Option<Option<String>> = sqlx::query_scalar(
            "SELECT name_set_by FROM workspaces \
              WHERE id = (SELECT workspace_id FROM sessions WHERE id = $1 AND org_id = $2) \
                AND org_id = $2",
        )
        .bind(id.as_str())
        .bind(scoped.org_id())
        .fetch_optional(scoped.pool())
        .await
        .context("reading who named a workspace")?;
        Ok(row
            .flatten()
            .as_deref()
            .and_then(ft_core::NamedBy::from_stored))
    }

    /// Record that the name this workspace was *created* with was chosen by
    /// somebody, rather than derived from the prompt.
    ///
    /// Its own statement rather than a fourteenth argument on
    /// [`Db::insert_session`], which the comment inside that function already
    /// explains. The failure is the safe one in the other direction from most
    /// of them: a stamp that does not land leaves the workspace claimable, so
    /// the agent renames once over a name somebody typed — which is why the
    /// caller treats a failure here as worth a line rather than as nothing.
    pub async fn stamp_created_name(&self, id: &SessionId, by: ft_core::NamedBy) -> Result<()> {
        let scoped = self.scoped().await?;
        sqlx::query(
            "UPDATE workspaces SET name_set_at = $1, name_set_by = $2
              WHERE id = (SELECT workspace_id FROM sessions WHERE id = $3 AND org_id = $4)
                AND org_id = $4",
        )
        .bind(chrono::Utc::now())
        .bind(by.as_str())
        .bind(id.as_str())
        .bind(scoped.org_id())
        .execute(scoped.pool())
        .await
        .context("recording who named a workspace")?;
        Ok(())
    }

    /// Take a host out of service, or put it back.
    ///
    /// Draining is deliberately not a `HostState`: a draining host is still
    /// online and still finishing work, and conflating the two would make its
    /// sessions look unreachable.
    pub async fn set_drained(&self, id: &HostId, drained: bool) -> Result<()> {
        sqlx::query("UPDATE hosts SET drained = $1 WHERE id = $2")
            .bind(drained)
            .bind(id.as_str())
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn is_drained(&self, id: &HostId) -> Result<bool> {
        let row = sqlx::query("SELECT drained FROM hosts WHERE id = $1")
            .bind(id.as_str())
            .fetch_optional(&self.pool)
            .await?;
        Ok(row.map(|r| r.get::<bool, _>("drained")).unwrap_or(false))
    }

    /// What a machine is being rented under, or nothing.
    ///
    /// **The only writer of `hosts.lease`.** A machine somebody added
    /// themselves never goes through here, which is why every row in every
    /// self-hosted installation stays `lease is null` — the column is not
    /// defaulted, not backfilled, and not written by any other statement.
    ///
    /// Written whole, read whole. The lease is five facts about one purchase
    /// and there is no operation that changes one of them in isolation; the
    /// shape is `ft_core::lease::Lease` and `host_from_row` fails the row
    /// rather than discarding a lease it cannot read, because this column
    /// holds the only copy of the reference that can release the machine.
    pub async fn set_host_lease(
        &self,
        id: &HostId,
        lease: Option<&ft_core::lease::Lease>,
    ) -> Result<()> {
        sqlx::query("UPDATE hosts SET lease = $1 WHERE id = $2")
            .bind(lease.map(serde_json::to_value).transpose()?)
            .bind(id.as_str())
            .execute(&self.pool)
            .await
            .context("recording what a machine is rented under")?;
        Ok(())
    }

    /// Every machine in this organisation that is rented, with its lease.
    ///
    /// `lease is not null` rather than a filter in Rust, because on a
    /// self-hosted installation this is a query that reads no rows at all and
    /// should cost accordingly.
    pub async fn leased_hosts(&self) -> Result<Vec<Host>> {
        let scoped = self.scoped().await?;
        let rows = sqlx::query(&format!(
            "SELECT {HOST_COLUMNS} FROM hosts h WHERE h.org_id = $1 AND h.lease IS NOT NULL"
        ))
        .bind(scoped.org_id())
        .fetch_all(scoped.pool())
        .await
        .context("reading the rented machines")?;
        rows.into_iter().map(host_from_row).collect()
    }

    /// Give a host a different name.
    ///
    /// Only the name: what a host *is* was decided when it was added, and
    /// changing where it points is removing it and adding another. Names are
    /// unique, so this can fail — and the caller has to say so in words rather
    /// than showing a constraint violation.
    pub async fn rename_host(&self, id: &HostId, name: &str) -> Result<()> {
        sqlx::query("UPDATE hosts SET name = $1 WHERE id = $2")
            .bind(name.trim())
            .bind(id.as_str())
            .execute(&self.pool)
            .await
            .context("renaming a host")?;
        Ok(())
    }

    /// Forget a host. Its sessions must be dealt with first.
    ///
    /// **The widest-reaching statement in this module, and until this ticket
    /// the only thing holding it to one organisation was somewhere else.**
    /// It was `DELETE FROM hosts WHERE id = $1` on [`Db::pool`], with no
    /// organisation in it at all. Two other things made that safe and both
    /// of them are a layer this statement does not own: the `org_isolation`
    /// policy, which hides the row from a handle keyed elsewhere, and the
    /// two callers, which resolve the machine through a scoped read first
    /// and answer `404` before arriving here. Neither was wrong. What is
    /// wrong is a statement with this blast radius resting on them.
    ///
    /// **What goes with the row.** `hosts` cascades to `workspaces`,
    /// `agent_presence`, `owed_teardowns` and the host's `events`;
    /// `workspaces` cascades to `sessions`, `workspace_repos` and both
    /// limit tables; `sessions` cascades to `agent_lines`, `events`,
    /// `deliveries`, `session_acts`, `session_controls`, `skill_pins` and
    /// `preview_annotations`. One `DELETE` is therefore the whole recorded
    /// history of everything that ever ran on a machine. Reached with
    /// another organisation's id and nothing refusing it, it is a remote
    /// wipe of that tenant.
    ///
    /// **Why the predicate and not only the scoped pool**, because the two
    /// are not alternatives and only one of them is a second layer. Moving
    /// this to `scoped.pool()` on its own would change nothing an attacker
    /// could notice: [`crate::org::Scoped::new`] keys the pool with
    /// [`Pool::as_org`], and the organisation it keys it to comes from
    /// [`crate::org::Home`] — the same resolution [`Db::pool`] already uses
    /// for the policy, deliberately so, so that the filter and the policy
    /// cannot be set to two different organisations. The scoped pool is how
    /// the organisation gets into the caller's hand; `AND org_id = $2` is
    /// what makes the statement answer for itself with the policy taken
    /// away. `a_machine_next_door_cannot_be_deleted_from_here` runs with
    /// the policy off for exactly that reason.
    ///
    /// **And it is guarded by [`Db::host_write_landed`].** The two host
    /// writes that deliberately have no such guard
    /// ([`Db::mark_cleaned`], [`Db::record_event`]) are excused on two
    /// grounds: zero rows is ordinary on their designed path, and the wrong
    /// organisation cannot reach them. Neither holds here. Both callers
    /// resolve the machine first, so a delete that matches nothing is
    /// already an anomaly — and the quiet version of it is the worse
    /// failure in both directions: the handler answers `204 removed` while
    /// the row is still there, still supervised, still carrying sessions.
    pub async fn delete_host(&self, id: &HostId) -> Result<()> {
        let scoped = self.scoped().await?;
        let done = sqlx::query("DELETE FROM hosts WHERE id = $1 AND org_id = $2")
            .bind(id.as_str())
            .bind(scoped.org_id())
            .execute(scoped.pool())
            .await
            .context("removing a machine")?;
        self.host_write_landed(done.rows_affected(), id, "removing a host")
            .await
    }

    /// Sessions still running on a host, for refusing to remove it.
    /// End a session here without the machine being told.
    ///
    /// For a host that is not answering, where the usual ending — ask the
    /// worker, let its event come back — has nobody to ask. `forgotten_at` is
    /// what keeps a later replay from undoing this.
    pub async fn forget_session(&self, id: &SessionId) -> Result<()> {
        let now = chrono::Utc::now();
        // The transaction is opened on the scoped pool so that every statement
        // in it is rationed against this organisation's share, the same as a
        // single query would be. All three filter now: `sessions` and
        // `owed_teardowns` gained `org_id` with this ticket, and the comment
        // here used to say they had not.
        let scoped = self.scoped().await?;
        let mut tx = scoped.pool().begin().await?;
        sqlx::query(
            "UPDATE sessions SET status = 'Ended', updated_at = $1
              WHERE id = $2 AND org_id = $3",
        )
        .bind(now)
        .bind(id.as_str())
        .bind(scoped.org_id())
        .execute(&mut *tx)
        .await
        .context("forgetting a session")?;

        // `forgotten_at` is a fact about the directory on the host, not about
        // the conversation — it is what keeps a later replay from putting the
        // workspace back.
        sqlx::query(
            "UPDATE workspaces SET forgotten_at = $1, updated_at = $1
              WHERE id = (SELECT workspace_id FROM sessions WHERE id = $2 AND org_id = $3)
                AND org_id = $3",
        )
        .bind(now)
        .bind(id.as_str())
        .bind(scoped.org_id())
        .execute(&mut *tx)
        .await
        .context("forgetting a workspace")?;

        // The agent is still running over there, in a worktree that still
        // exists, and this row is what makes sure it is told when the machine
        // comes back. In the same transaction as the forgetting, because a
        // removal recorded without its debt is the leak this prevents.
        sqlx::query(
            "INSERT INTO owed_teardowns (host_id, session_id, org_id, forgotten_at)
             SELECT w.host_id, s.id, w.org_id, $1
               FROM sessions s JOIN workspaces w ON w.id = s.workspace_id
              WHERE s.id = $2 AND s.org_id = $3 AND w.org_id = $3
             ON CONFLICT DO NOTHING",
        )
        .bind(now)
        .bind(id.as_str())
        .bind(scoped.org_id())
        .execute(&mut *tx)
        .await
        .context("recording the teardown this host still owes")?;

        tx.commit().await?;
        Ok(())
    }

    /// Sessions removed here while this host was away, that it has not been
    /// told about yet.
    ///
    /// Removing one does not stop the agent — it cannot, with nothing
    /// listening. This is the debt: when the machine comes back, it still gets
    /// torn down.
    pub async fn owed_cleanup_on(&self, host: &HostId) -> Result<Vec<SessionId>> {
        // Read from `owed_teardowns` rather than from the workspace, because
        // the workspace is about to stop existing: its data is reclaimed once
        // the work in it has ended, and a debt that lives on the row being
        // deleted is one that gets forgotten exactly when it matters.
        let scoped = self.scoped().await?;
        let rows = sqlx::query_scalar::<_, String>(
            "SELECT session_id FROM owed_teardowns
              WHERE host_id = $1 AND org_id = $2 ORDER BY forgotten_at",
        )
        .bind(host.as_str())
        .bind(scoped.org_id())
        .fetch_all(scoped.pool())
        .await
        .context("listing sessions still owed a teardown")?;

        Ok(rows.into_iter().map(SessionId::from_stored).collect())
    }

    /* ── Reclaiming what a torn-down workspace held ───────────────────── */

    /// Workspaces whose work is over, and whose rows are now dead weight.
    ///
    /// Every session in one of these has ended: the worktree is gone or going,
    /// the agent is not coming back, and nothing here will be read again.
    ///
    /// A workspace with *no* sessions at all is deliberately not one of them.
    /// That is a workspace being brought up which has not made its first
    /// session yet, and `NOT EXISTS` over an empty set is true — so without
    /// this, the sweep would delete every workspace in the seconds between
    /// creating it and starting anything in it.
    ///
    /// Oldest first, so a backlog is worked through in the order it built up
    /// rather than starving on whatever sorts lowest.
    /// Write down what a finished turn cost.
    ///
    /// One row per model the turn used, because a turn is rarely one model:
    /// something small names things and summarises alongside the one doing the
    /// work, and it is on the bill. Where the agent gives no breakdown — Codex
    /// reports one set of totals and nothing else — a single row is written
    /// against whatever the session was last told to run, falling back to the
    /// agent's own name rather than inventing a model.
    ///
    /// Everything the row needs is copied in here, from the session that is
    /// still alive at this moment. Minutes later it may not be: `reclaim.rs`
    /// takes a workspace within the minute of its last session ending, and
    /// takes the sessions with it. That is why this is one statement — if the
    /// session has already gone, it writes nothing and says so, rather than
    /// failing.
    ///
    /// `ON CONFLICT DO NOTHING` against `(session_id, turn_id, model)`: a line
    /// replayed after a reconnect reports a turn that was already billed, and
    /// billing it twice would be worse than missing it.
    /// Total tokens each of these sessions has spent — input, output and cache,
    /// the sum `record_consumption` itself counts. Scoped to the org, so a
    /// session id from another is simply absent. For the Overview tab's budget.
    ///
    /// **Bounded by the retention window like every other read of this
    /// table.** It cannot bite today — a session is reclaimed within a minute
    /// of ending, so the ids handed to this are live ones and their rows are
    /// minutes old — and it is here anyway, because what the card promises is
    /// that the product does not show analytics data older than the window.
    /// A read that is exempt because of what it happens to be asked about is
    /// one that stops being exempt the day somebody asks it something else.
    /// `$3` is null on every deployment that keeps everything.
    pub async fn token_usage(&self, org: &str, ids: &[String]) -> Result<Vec<(String, i64)>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let rows: Vec<(String, i64)> = sqlx::query_as(
            "SELECT session_id, \
                    sum(input_tokens + output_tokens + cache_read_tokens + cache_write_tokens)::bigint \
               FROM consumption_events \
              WHERE org_id = $1 AND session_id = ANY($2) \
                AND ($3::int IS NULL OR occurred_at > now() - make_interval(days => $3)) \
              GROUP BY session_id",
        )
        .bind(org)
        .bind(ids)
        .bind(self.retention.map(|days| days as i32))
        .fetch_all(&self.pool)
        .await
        .context("reading token usage")?;
        Ok(rows)
    }

    pub async fn record_consumption(
        &self,
        session_id: &SessionId,
        turn_id: &str,
        usage: &ft_core::turn::Usage,
        fallback_model: Option<&str>,
    ) -> Result<u64> {
        use ft_core::turn::ModelUsage;

        let scoped = self.scoped().await?;

        // The agent's breakdown where there is one, otherwise the whole turn
        // as a single line against the session's model.
        let single;
        let rows: &[ModelUsage] = if usage.models.is_empty() {
            single = [ModelUsage {
                model: String::new(), // filled by COALESCE below
                input_tokens: usage.input_tokens,
                output_tokens: usage.output_tokens,
                cache_read_tokens: usage.cache_read_tokens.unwrap_or_default(),
                cache_write_tokens: usage.cache_write_tokens.unwrap_or_default(),
                context_window: usage.context_window,
                cost_usd: usage.cost_usd,
            }];
            &single
        } else {
            &usage.models
        };

        // Whether the agent said anything at all about tokens. The columns are
        // `not null default 0` so a turn that reported nothing lands as zeros,
        // and a zero is a claim that it was free. This is the row saying which
        // it is — see the migration for why it is a boolean and not a NULL.
        let known = rows.iter().any(|m| {
            m.input_tokens + m.output_tokens + m.cache_read_tokens + m.cache_write_tokens > 0
        });

        // The TTL split is reported per turn and the rows are per model, so
        // each model takes the share of it that matches its share of the
        // write. Exact when one model did all the writing, which is the
        // ordinary case; a stated apportionment when several did.
        let wrote: u64 = rows.iter().map(|m| m.cache_write_tokens).sum();
        let share = |of: Option<u64>, mine: u64| -> Option<i64> {
            let total = of?;
            if wrote == 0 {
                return Some(0);
            }
            Some((total as u128 * mine as u128 / wrote as u128) as i64)
        };

        let at = chrono::Utc::now();
        let mut written = 0;
        for row in rows {
            // An empty name means the breakdown was absent, so the model is
            // whatever the session is set to — and `s.agent` when even that is
            // unknown, which is a true statement rather than a guess.
            let named = (!row.model.is_empty())
                .then_some(row.model.as_str())
                .or(fallback_model);

            let done = sqlx::query(
                "INSERT INTO consumption_events (
                     org_id, occurred_at, path, extra_perms, ran_as,
                     workspace_id, workspace_name, session_id, session_title, turn_id,
                     task_key, task_provider, repo_remote, branch,
                     agent, account_id, account_name, model,
                     input_tokens, output_tokens, cache_read_tokens, cache_write_tokens,
                     cache_write_1h_tokens, cache_write_5m_tokens,
                     thinking_tokens, cost_usd, duration_ms, tokens_known)
                 SELECT h.org_id, $2, w.path, w.extra_perms, s.user_id,
                        w.id, w.name, s.id, s.title, $3,
                        w.task_key, w.task_provider, w.repo, w.branch,
                        s.agent, s.agent_account_id, a.name, COALESCE($4, s.agent),
                        $5, $6, $7, $8,
                        $9, $10,
                        $11, $12::float8::numeric, $13, $14
                   FROM sessions s
                   JOIN workspaces w ON w.id = s.workspace_id
                   JOIN hosts h ON h.id = w.host_id
                   LEFT JOIN agent_accounts a
                          ON a.id = s.agent_account_id AND a.org_id = $15
                  WHERE s.id = $1 AND s.org_id = $15 AND w.org_id = $15
                 ON CONFLICT DO NOTHING",
            )
            .bind(session_id.as_str())
            .bind(at)
            .bind(turn_id)
            .bind(named)
            .bind(row.input_tokens as i64)
            .bind(row.output_tokens as i64)
            .bind(row.cache_read_tokens as i64)
            .bind(row.cache_write_tokens as i64)
            .bind(share(usage.cache_write_1h_tokens, row.cache_write_tokens))
            .bind(share(usage.cache_write_5m_tokens, row.cache_write_tokens))
            .bind(usage.thinking_tokens.map(|t| t as i64))
            .bind(row.cost_usd)
            .bind(usage.duration_ms.map(|d| d as i64))
            .bind(known)
            .bind(scoped.org_id())
            .execute(scoped.pool())
            .await
            .context("recording what a turn cost")?;
            written += done.rows_affected();
        }
        Ok(written)
    }

    /// Keep what a tracker calls a task, the one time we manage to read it.
    ///
    /// The title is nobody's but the tracker's, and `workspaces` deliberately
    /// stores only the key and the URL for that reason. But a key on its own is
    /// a poor row on a page about spend, and the day somebody asks is often
    /// long after the token was revoked or the issue deleted. So every view
    /// that does succeed in reading one leaves it here, where it outlives all
    /// of them.
    ///
    /// Overwrites, rather than keeping the first: an issue that was renamed is
    /// best shown under the name it has now.
    /// Named by the session that was looking at it, because that is who knows
    /// which organisation is asking. A session already gone writes nothing.
    pub async fn remember_task(
        &self,
        session_id: &SessionId,
        task_key: &str,
        url: Option<&str>,
        title: Option<&str>,
    ) -> Result<()> {
        let scoped = self.scoped().await?;
        sqlx::query(
            "INSERT INTO consumption_tasks (org_id, task_key, url, title, title_at)
             SELECT h.org_id, $2, $3, $4,
                    CASE WHEN $4 IS NULL THEN NULL ELSE now() END
               FROM sessions s
               JOIN workspaces w ON w.id = s.workspace_id
               JOIN hosts h ON h.id = w.host_id
              WHERE s.id = $1 AND s.org_id = $5 AND w.org_id = $5
             ON CONFLICT (org_id, task_key) DO UPDATE
                SET url      = COALESCE(EXCLUDED.url, consumption_tasks.url),
                    title    = COALESCE(EXCLUDED.title, consumption_tasks.title),
                    title_at = COALESCE(EXCLUDED.title_at, consumption_tasks.title_at)",
        )
        .bind(session_id.as_str())
        .bind(task_key)
        .bind(url)
        .bind(title)
        .bind(scoped.org_id())
        .execute(scoped.pool())
        .await
        .context("remembering what a task is called")?;
        Ok(())
    }

    /// Workspaces with no work left in them, oldest first.
    ///
    /// **A workspace with no sessions at all is one of them.** This used to
    /// require `EXISTS (SELECT 1 FROM sessions …)` first, to keep the sweep
    /// off a workspace in the seconds between making it and starting anything
    /// in it — `NOT EXISTS` over an empty set being true. That window does not
    /// exist: `Db::insert_session` writes the workspace and its first session
    /// in one transaction, and nothing else in the control plane creates a
    /// workspace, so no committed row is ever legitimately session-less. What
    /// the guard bought instead was a row that nothing could ever collect once
    /// its sessions had gone some other way — immortal, and with the handler
    /// refusing to end it, unremovable by any route at all.
    ///
    /// No age guard either, for the same reason: there is nothing to wait for.
    /// If a path is ever added that makes a workspace *before* its first
    /// session, it has to do both in one transaction — or this sweep will take
    /// it within the minute, and that is the thing to remember here.
    pub async fn workspaces_to_purge(&self, limit: i64) -> Result<Vec<WorkspaceId>> {
        let scoped = self.scoped().await?;
        let rows = sqlx::query_scalar::<_, String>(
            "SELECT w.id FROM workspaces w
              WHERE w.org_id = $2
                AND NOT EXISTS (
                      SELECT 1 FROM sessions s
                       WHERE s.workspace_id = w.id AND s.org_id = $2
                         AND s.status <> 'Ended')
              ORDER BY w.updated_at
              LIMIT $1",
        )
        .bind(limit)
        .bind(scoped.org_id())
        .fetch_all(scoped.pool())
        .await
        .context("listing workspaces whose data can go")?;

        Ok(rows.into_iter().map(WorkspaceId::from_stored).collect())
    }

    /// Everything this workspace held, gone.
    ///
    /// One statement, because the cascades already describe what belongs to a
    /// workspace: its sessions, and through them the agent's whole raw log,
    /// its checkouts, its controls, its annotations, its presence and its
    /// account switches. Anything added later that belongs to a session wants
    /// `on delete cascade` and then it is covered here too, which is the point
    /// of doing it this way rather than listing tables.
    ///
    /// **Nothing in the control plane calls this any more, and it should stay
    /// that way.** Deleting a workspace by id alone trusts whatever decided it
    /// was finished, however long ago that was — and a run started in the
    /// meantime goes with the row. The sweep used to call it and does not;
    /// `purge_finished_workspace` is the one that holds the row still and asks
    /// again. This is kept because the cascade is worth testing on its own, and
    /// that is all it is for.
    pub async fn purge_workspace(&self, workspace_id: &WorkspaceId) -> Result<u64> {
        let scoped = self.scoped().await?;
        let done = sqlx::query("DELETE FROM workspaces WHERE id = $1 AND org_id = $2")
            .bind(workspace_id.as_str())
            .bind(scoped.org_id())
            .execute(scoped.pool())
            .await
            .context("purging a workspace")?;
        Ok(done.rows_affected())
    }

    /// The same, but only if there is no work left in it — and it says whether
    /// it went.
    ///
    /// Everything that lets go of a workspace goes through here: the sweep, and
    /// `destroy_session` with `workspace=true` for the one case it can answer
    /// on the spot. "Finished" is therefore one predicate in one place, which is
    /// the point — a handler and a sweep with their own ideas of when a place is
    /// over would eventually disagree, and the one that was wrong would be
    /// deleting somebody's work.
    ///
    /// **The lock comes first, and a single guarded `DELETE` is not a
    /// substitute for it.** That is what this was, and a security review broke
    /// it on this schema. Under READ COMMITTED the `NOT EXISTS` is answered from
    /// the snapshot the statement started with, so a session inserted by another
    /// transaction and not yet committed is invisible to it. The predicate
    /// holds; the delete then blocks on the `FOR KEY SHARE` lock that child
    /// insert takes on this row; and when that transaction commits, the delete
    /// proceeds on the answer it got before any of it happened — taking a run
    /// that has just started, and its transcript, with no teardown asked of any
    /// worker and no debt written down. `EvalPlanQual` does not catch it: it
    /// re-checks the qual against a newer version of the *target* row, and this
    /// row was never updated, only locked.
    ///
    /// So: `FOR UPDATE` on the workspace, then the guarded delete as a second
    /// statement, which gets a snapshot of its own and sees what the first
    /// statement waited for. `FOR UPDATE` specifically — a child insert holds
    /// `FOR KEY SHARE` on its parent and `FOR NO KEY UPDATE` does not conflict
    /// with that, so the weaker lock would not wait and would change nothing.
    /// A run that starts *after* the lock is held waits for us instead, and then
    /// either finds the place gone — a foreign key violation, which is the
    /// truth: there is nowhere to start — or finds it still there because its
    /// own arrival is what kept it.
    ///
    /// `false` is the ordinary answer — something is still running, so it is
    /// being torn down the usual way and the sweep collects the row when the
    /// last report arrives — and also what a workspace that is already gone
    /// gives, which is the same nothing to do.
    pub async fn purge_finished_workspace(&self, workspace_id: &WorkspaceId) -> Result<bool> {
        let scoped = self.scoped().await?;
        let mut tx = scoped.pool().begin().await?;

        // Nothing to hold still, so nothing to decide. Also the second caller's
        // ordinary case: the sweep listed this row and somebody else got to it
        // first.
        let held: Option<String> = sqlx::query_scalar(
            "SELECT id FROM workspaces WHERE id = $1 AND org_id = $2 FOR UPDATE",
        )
        .bind(workspace_id.as_str())
        .bind(scoped.org_id())
        .fetch_optional(&mut *tx)
        .await
        .context("holding a workspace still to see whether its work has finished")?;
        if held.is_none() {
            // There was no row to lock, so there is nothing to hold open: the
            // transaction goes back now rather than when the handle drops.
            tx.rollback().await.ok();
            return Ok(false);
        }

        let done = sqlx::query(
            "DELETE FROM workspaces w
              WHERE w.id = $1
                AND w.org_id = $2
                AND NOT EXISTS (
                      SELECT 1 FROM sessions s
                       WHERE s.workspace_id = w.id AND s.org_id = $2
                         AND s.status <> 'Ended')",
        )
        .bind(workspace_id.as_str())
        .bind(scoped.org_id())
        .execute(&mut *tx)
        .await
        .context("purging a workspace whose work has finished")?;

        tx.commit().await?;
        Ok(done.rows_affected() > 0)
    }

    /// How much this workspace is holding, before deciding to let go of it.
    ///
    /// Only the log, because only the log is ever large enough to be worth
    /// saying out loud. Reported by the sweep so the reclaim is visible in a
    /// log file rather than only in a disk graph.
    pub async fn workspace_weight(&self, workspace_id: &WorkspaceId) -> Result<i64> {
        let scoped = self.scoped().await?;
        // **Both, now.** This used to filter on `sessions` alone and say so:
        // `agent_lines.org_id` was C2 release 1's column, still being
        // backfilled, so a row of it could legitimately be null and filtering
        // on it would have under-reported a workspace's weight for as long as
        // that took. C2 release 2 made the column `not null`, so the
        // tolerance is gone and `agent_lines` is filterable in its own right.
        //
        // The two cannot disagree: `agent_lines.org_id` is its session's, and
        // `sessions.org_id` is the same value — both were filled in through
        // `users.org_id` by the same join. Asking for both is defence in
        // depth rather than arithmetic, and it costs one bound parameter
        // already in scope.
        sqlx::query_scalar::<_, Option<i64>>(
            "SELECT sum(pg_column_size(al.line))::bigint
               FROM agent_lines al
               JOIN sessions s ON s.id = al.session_id
              WHERE s.workspace_id = $1 AND s.org_id = $2 AND al.org_id = $2",
        )
        .bind(workspace_id.as_str())
        .bind(scoped.org_id())
        .fetch_one(scoped.pool())
        .await
        .map(|bytes| bytes.unwrap_or(0))
        .context("weighing a workspace")
    }

    /* ── Teardown owed to a machine that is not answering ─────────────── */

    /// Remember that this session still has to be torn down over there.
    ///
    /// Recorded in the terms the worker is told in — a session id, which is
    /// what `Destroy` takes — and kept apart from `sessions` on purpose:
    /// outliving that row is the whole reason it exists. Without it, purging a
    /// workspace that was removed here while its host was away would lose the
    /// debt, and that machine would keep a live agent and its directory for
    /// good.
    pub async fn owe_teardown(&self, host: &HostId, session_id: &SessionId) -> Result<()> {
        let scoped = self.scoped().await?;
        // The organisation is read out of the host rather than bound, and the
        // `WHERE` refuses a host outside this scope outright — the same shape
        // `insert_session` uses for the workspace it writes, and for the same
        // reason: a debt filed under the wrong organisation would be
        // collected by the wrong fleet.
        sqlx::query(
            "INSERT INTO owed_teardowns (host_id, session_id, org_id)
             SELECT h.id, $2, h.org_id FROM hosts h WHERE h.id = $1 AND h.org_id = $3
             ON CONFLICT DO NOTHING",
        )
        .bind(host.as_str())
        .bind(session_id.as_str())
        .bind(scoped.org_id())
        .execute(scoped.pool())
        .await
        .context("recording a teardown still owed")?;
        Ok(())
    }

    /// The machine has been told to tear this one down, so stop asking.
    ///
    /// **Deliberately not given a [`Db::host_write_landed`] guard**, and the
    /// two statements below have two different reasons, both of which would
    /// have to be wrong before one is worth adding:
    ///
    ///   * *The `UPDATE` is expected to match nothing.* `reclaim` takes a
    ///     workspace within the minute of its last session ending and takes
    ///     the `sessions` row with it, while the debt in `owed_teardowns`
    ///     outlives both on purpose — a machine that was away may not answer
    ///     for days. So by the time a debt is collected the subselect
    ///     usually finds no session, and the statement marks nothing. That
    ///     is the designed path, not a hidden row, and a guard on it would
    ///     fire on the ordinary case.
    ///   * *The wrong organisation cannot reach either statement.* The one
    ///     caller in the product is the cleanup task `connect` spawns, and
    ///     the list it walks comes from [`Db::owed_cleanup_on`] — a read on
    ///     this same handle with `org_id` in it. A handle keyed elsewhere
    ///     gets an empty list and the loop body never runs. A guard here
    ///     would be a check on a path the failure cannot take.
    ///
    /// `a_teardown_collected_after_the_workspace_is_gone_is_not_an_error`
    /// holds the first and
    /// `a_teardown_owed_next_door_is_never_handed_to_mark_cleaned_here` the
    /// second. The second is the one that goes stale: give this a caller
    /// that does not read `owed_cleanup_on` first, and the reasoning above
    /// is gone and the guard has to be written.
    pub async fn mark_cleaned(&self, id: &SessionId) -> Result<()> {
        let scoped = self.scoped().await?;
        sqlx::query(
            "UPDATE workspaces SET cleaned_at = $1
              WHERE id = (SELECT workspace_id FROM sessions WHERE id = $2 AND org_id = $3)
                AND org_id = $3",
        )
        .bind(chrono::Utc::now())
        .bind(id.as_str())
        .bind(scoped.org_id())
        .execute(scoped.pool())
        .await
        .context("recording a teardown")?;

        // Told, so stop asking — asking twice would kill a session somebody
        // started since. Keyed on the session rather than reached through the
        // workspace, which by now may already have been purged.
        sqlx::query("DELETE FROM owed_teardowns WHERE session_id = $1 AND org_id = $2")
            .bind(id.as_str())
            .bind(scoped.org_id())
            .execute(scoped.pool())
            .await
            .context("clearing a teardown that has been told")?;
        Ok(())
    }

    pub async fn live_sessions_on(&self, id: &HostId) -> Result<Vec<String>> {
        // A failed session holds nothing — no workspace, no agent, no claim on
        // the host. Counting it would block removing a host forever.
        let scoped = self.scoped().await?;
        let rows = sqlx::query(
            "SELECT s.title FROM sessions s
                   JOIN workspaces w ON w.id = s.workspace_id
                  WHERE w.host_id = $1 AND s.org_id = $4 AND w.org_id = $4
                    AND s.status NOT IN ($2, $3)",
        )
        .bind(id.as_str())
        .bind(format!("{:?}", SessionStatus::Ended))
        .bind(format!("{:?}", SessionStatus::Failed))
        .bind(scoped.org_id())
        .fetch_all(scoped.pool())
        .await?;
        Ok(rows.iter().map(|r| r.get::<String, _>("title")).collect())
    }

    /// The same sessions, by id — for telling a worker to end them rather than
    /// for telling a person which they are.
    pub async fn live_session_ids_on(&self, id: &HostId) -> Result<Vec<SessionId>> {
        let scoped = self.scoped().await?;
        let rows = sqlx::query(
            "SELECT s.id FROM sessions s
                   JOIN workspaces w ON w.id = s.workspace_id
                  WHERE w.host_id = $1 AND s.org_id = $4 AND w.org_id = $4
                    AND s.status NOT IN ($2, $3)",
        )
        .bind(id.as_str())
        .bind(format!("{:?}", SessionStatus::Ended))
        .bind(format!("{:?}", SessionStatus::Failed))
        .bind(scoped.org_id())
        .fetch_all(scoped.pool())
        .await?;
        Ok(rows
            .iter()
            .map(|r| SessionId::from_stored(r.get::<String, _>("id")))
            .collect())
    }

    /// One machine by the name it is called, in this organisation.
    ///
    /// **This used to be `WHERE h.name = $1` alone**, against a table whose
    /// uniqueness claim is `unique (org_id, name)` — so two organisations may
    /// each legitimately have a `build-server`, and whichever row Postgres
    /// returned first was the answer for both. That is the shape of the
    /// cross-tenant authentication hole B1 closed, and it was load bearing
    /// rather than cosmetic: [`Db::ensure_host`] returns the existing row
    /// when one is found, so adding `build-server` in the second organisation
    /// handed back the *first* organisation's machine, and every workspace
    /// created on it afterwards was filed on somebody else's hardware. The
    /// name check in `api::hosts::create_host` had the same answer from the
    /// other direction: "there is already a host called build-server", about
    /// a host the person could not see.
    ///
    /// Found by ticket C3 and reported rather than fixed, so it was unowned;
    /// it is fixed here because the fix is one bound parameter and the
    /// failure is a tenant boundary.
    pub async fn host_by_name(&self, name: &str) -> Result<Option<Host>> {
        let scoped = self.scoped().await?;
        let row = sqlx::query(&format!(
            "SELECT {HOST_COLUMNS} FROM hosts h WHERE h.name = $1 AND h.org_id = $2"
        ))
        .bind(name)
        .bind(scoped.org_id())
        .fetch_optional(scoped.pool())
        .await?;
        row.map(host_from_row).transpose()
    }

    /// Where this machine is reached, if another organisation already reaches
    /// it.
    ///
    /// **A machine belongs to exactly one organisation.** That is a decision
    /// rather than a consequence of the schema, and until now it was enforced
    /// nowhere: `hosts` is `unique (org_id, name)`, which says two
    /// organisations may each have a machine *called* `build-server` — and
    /// they may, because a name is a label. It says nothing about two
    /// organisations pointing at the same box.
    ///
    /// What that costs is in `20260825000001_init.sql`, on the table itself:
    /// *sessions on one host share a worker container, so an agent can read
    /// another session's worktree.* One worker, one state directory, one set
    /// of workspaces, shared by everything that runs there. Two organisations
    /// on one machine is therefore one organisation's agent with a path to
    /// the other's checkouts, and no `WHERE org_id` in the control plane
    /// reaches it — the leak is on the far side of the ssh connection.
    ///
    /// It is also what makes `crates/ft-worker` right to have no organisation
    /// in it at all. The worker is told a session, not a tenant, and that is
    /// correct for exactly as long as this holds.
    ///
    /// **The address and the port, not the whole [`Compute`].** The account
    /// work runs as and the key it is reached with are how you get in, not
    /// which box you arrive at, so a second organisation adding the same
    /// server as a different user is the case this is most needed for. The
    /// port is in, because two ssh daemons on one address are two containers
    /// with two filesystems, which is two machines by the only measure that
    /// matters here.
    ///
    /// **What it does not catch**, said rather than implied: `fire-01`,
    /// `fire-01.internal` and `10.0.0.5` are one box under three names, and
    /// this compares strings. Resolving names would mean a DNS lookup inside
    /// a write path, and an answer that changes under you. This catches the
    /// case that happens — the same destination typed twice — and claims
    /// nothing more.
    ///
    /// Deliberately **unscoped**, which is the one query in this file that
    /// looks across organisations on purpose: the question *is* "does anybody
    /// else have this", and it cannot be asked from inside one organisation.
    /// Nothing crosses the boundary. It returns the address the caller
    /// already handed in, so the only thing a caller learns is the answer to
    /// the question the invariant exists to ask.
    ///
    /// **Run through [`Db::pool`] rather than through the `Scoped`, and slice
    /// D is why.** The organisation is still resolved and still bound — the
    /// filter here is `<>`, so it needs one — but a statement on the scoped
    /// path now runs as `firetower_tenant` with a row-level-security policy
    /// saying `org_id = <this organisation>`. The policy and this `WHERE`
    /// clause are exact opposites, so together they match nothing: the check
    /// would have answered "nobody else has it" every single time, and
    /// [`Db::ensure_host`] would have silently stopped refusing a machine two
    /// organisations both claim. That is the one place in the crate where the
    /// backstop and a deliberate cross-organisation read collide, and it is
    /// resolved by taking the read off the tenant path rather than by
    /// weakening the policy.
    pub async fn machine_held_elsewhere(&self, compute: &Compute) -> Result<Option<String>> {
        let Some((address, port)) = machine_address(compute) else {
            return Ok(None);
        };
        let scoped = self.scoped().await?;
        let taken: Option<String> = sqlx::query_scalar(
            "SELECT h.id FROM hosts h
              WHERE h.org_id <> $1
                AND h.compute->>'type' = 'Server'
                AND lower(btrim(h.compute->>'host')) = $2
                AND coalesce((h.compute->>'port')::int, 22) = $3
              LIMIT 1",
        )
        .bind(scoped.org_id())
        .bind(&address)
        .bind(i32::from(port))
        .fetch_optional(&self.pool.unguarded())
        .await
        .context("checking whether a machine is already somebody else's")?;

        Ok(taken.map(|_| match port {
            22 => address,
            other => format!("{address}:{other}"),
        }))
    }

    pub async fn host_by_id(&self, id: &HostId) -> Result<Option<Host>> {
        let row = sqlx::query(&format!(
            "SELECT {HOST_COLUMNS} FROM hosts h WHERE h.id = $1"
        ))
        .bind(id.as_str())
        .fetch_optional(&self.pool)
        .await?;
        row.map(host_from_row).transpose()
    }

    /// Every machine this person may run on, retired ones aside — see
    /// [`in_the_fleet`].
    ///
    /// **The difference from [`Db::hosts`] is the person, not the
    /// organisation.** Both are held to one organisation — by the
    /// `org_isolation` policy on the guarded handle, not by a `WHERE` either
    /// of them writes. What this adds is `filed_where`: of that
    /// organisation's machines, the ones this person may run on.
    ///
    /// This used to say `Db::hosts` "is unfiltered and has to be", which was
    /// the same false sentence that sat on `hosts` itself and is corrected
    /// there at length. The read that genuinely is unfiltered by
    /// organisation is [`Db::hosts_in_every_organisation`], which says so in
    /// its name and is the deployment's rather than anybody's.
    pub async fn hosts_for(&self, person: &str, at_least: Level) -> Result<Vec<Host>> {
        let scoped = self.scoped().await?;
        Ok(sqlx::query(&format!(
            "SELECT {HOST_COLUMNS} FROM hosts h
              WHERE {visible} AND {fleet} ORDER BY h.created_at",
            visible = filed_where("h", 1, 2, at_least),
            fleet = in_the_fleet("h")
        ))
        .bind(person)
        .bind(scoped.org_id())
        .fetch_all(scoped.pool())
        .await?
        .into_iter()
        .filter_map(skip_unreadable_host)
        .collect())
    }

    /// What one machine is called, for somebody who may be told it exists.
    ///
    /// **Viewer, and deliberately not [`in_the_fleet`]** — which is the whole
    /// reason this is not [`Db::hosts_for`]. The retired local host is filtered
    /// out of every list of machines to run on, and the migration that retired
    /// it says in as many words that `roles.host_id` pointing at it "is left
    /// exactly as it is", because nulling them "would silently repin somebody's
    /// profile". So a profile really can name a machine no list offers, and
    /// asking a list of machines-to-run-on what it is called gets "you cannot
    /// see it" for a machine that is simply retired.
    ///
    /// Only `api::roles::export_role` asks, and a name is all it wants: the
    /// file says what the profile says, and a reimport that cannot resolve the
    /// machine blocks at plan time with a sentence naming it. That is the right
    /// place for that conversation, and it is the same reason the migration left
    /// the pin alone.
    pub async fn host_named(&self, person: &str, id: &str) -> Result<Option<Host>> {
        let scoped = self.scoped().await?;
        Ok(sqlx::query(&format!(
            "SELECT {HOST_COLUMNS} FROM hosts h WHERE h.id = $2 AND {visible}",
            visible = filed_where("h", 1, 3, Level::Viewer),
        ))
        .bind(person)
        .bind(id)
        .bind(scoped.org_id())
        .fetch_optional(scoped.pool())
        .await?
        .and_then(skip_unreadable_host))
    }

    /// Every host in the fleet **of the organisation this handle is acting
    /// in**, whoever may run on it: skipping the retired ([`in_the_fleet`])
    /// and any row this build cannot understand ([`skip_unreadable_host`]).
    ///
    /// **Unfiltered by *person*. Filtered by *organisation*.** There is no
    /// `WHERE org_id` in the statement and it does not need one: it runs on
    /// `self.pool`, which is guarded, so the `org_isolation` policy on
    /// `hosts` holds it to the organisation that handle is keyed to.
    /// `AppState::acting_in` keys the handle a request handler is given to
    /// the request's own organisation, so for a handler this answers *every
    /// machine in the organisation acting*, which is what each of them
    /// wants. [`Db::hosts_for`] is the narrower one that also asks who may
    /// see it.
    ///
    /// **This comment used to open "Unfiltered on purpose", and that was
    /// false.** `hosts` has carried `org_id` since the first migration
    /// (`20260825000001_init.sql`), so the sentence was never quite right;
    /// what made it actively wrong was slice D
    /// (`20261206120000_row_level_security.sql`) putting the `org_isolation`
    /// policy on the table, which is what turned "no `WHERE org_id` in this
    /// query" into "held to one organisation anyway".
    ///
    /// The thing it misled was start-up: `crate::run` read this for the
    /// machines to reconnect to, got back the installation's own and nobody
    /// else's, and left every other organisation's machines with nothing
    /// dialling them from the restart onwards.
    /// [`Db::hosts_in_every_organisation`] is what start-up asks now, and its
    /// name is the promise this one could not keep.
    pub async fn hosts(&self) -> Result<Vec<Host>> {
        Ok(sqlx::query(&format!(
            "SELECT {HOST_COLUMNS} FROM hosts h WHERE {fleet} ORDER BY h.created_at",
            fleet = in_the_fleet("h")
        ))
        .fetch_all(&self.pool)
        .await?
        .into_iter()
        .filter_map(skip_unreadable_host)
        .collect())
    }

    /// The same list, **across every organisation on this installation**.
    ///
    /// **One caller, and it is start-up.** `crate::supervise_every_machine`
    /// has to reconnect to the machines this control plane is responsible
    /// for, and it is responsible for all of them. The question is the
    /// deployment's, not a tenant's: there is no request in front of it and
    /// no organisation it *could* be held to that would be the right one.
    ///
    /// **What narrowing it costs, which is why this is not a style
    /// preference.** Nothing re-attaches a machine by itself. The control
    /// plane opens the connection and the worker does not dial in;
    /// `POST /api/v1/hosts/{id}/connect` answers *nothing is keeping that
    /// host connected* for a host no supervisor holds, because `try_now`
    /// has nobody to tell; and `POST /api/v1/hosts` refuses a machine that
    /// is already added. So a machine this read skips is a machine that
    /// stays dark until the process is restarted again — which on a build
    /// where this read is the narrow one is not a fix either.
    ///
    /// **Unguarded, for [`crate::org::of_host`]'s reason, one row at a
    /// time rather than one row.** `hosts` carries `org_id` and therefore an
    /// `org_isolation` policy, the policy is set from the pool key, and at
    /// start-up that key is the installation's because that is the only
    /// organisation a process with no request can resolve. A guarded read
    /// could only ever return the installation's own machines, which is the
    /// defect. Listed and counted in
    /// `isolation::rls::DELIBERATELY_UNGUARDED`.
    ///
    /// **A row from here entitles nothing.** It is not on any handler's
    /// path — no request can reach it — and start-up does not treat the rows
    /// as permission: the organisation each machine is then dialled as is
    /// resolved from that machine's own row through
    /// [`crate::org::of_host`], the same function a tool call arriving off
    /// the machine's socket goes through.
    pub async fn hosts_in_every_organisation(&self) -> Result<Vec<Host>> {
        Ok(sqlx::query(&format!(
            "SELECT {HOST_COLUMNS} FROM hosts h WHERE {fleet} ORDER BY h.created_at",
            fleet = in_the_fleet("h")
        ))
        .fetch_all(&self.pool.unguarded())
        .await?
        .into_iter()
        .filter_map(skip_unreadable_host)
        .collect())
    }

    /// The machines that were removed, out of the ones this person may see.
    ///
    /// The other side of [`in_the_fleet`]. A retired row is in no picker and
    /// takes no work, and the sessions that ran on it are still the record of
    /// what happened there — so there has to be one place that says it existed
    /// and offers the way in. That is a line at the foot of the Compute screen,
    /// and this is what it reads.
    pub async fn retired_hosts(&self, person: &str, at_least: Level) -> Result<Vec<Host>> {
        let scoped = self.scoped().await?;
        Ok(sqlx::query(&format!(
            "SELECT {HOST_COLUMNS} FROM hosts h
              WHERE {visible} AND NOT ({fleet}) ORDER BY h.created_at",
            visible = filed_where("h", 1, 2, at_least),
            fleet = in_the_fleet("h")
        ))
        .bind(person)
        .bind(scoped.org_id())
        .fetch_all(scoped.pool())
        .await?
        .into_iter()
        .filter_map(skip_unreadable_host)
        .collect())
    }

    pub async fn mark_host_online(
        &self,
        id: &HostId,
        version: &str,
        cpus: u32,
        memory_mb: u64,
        docker: &ft_core::DockerState,
    ) -> Result<()> {
        // The diagnosis goes with it: it described a machine that is now
        // answering, and a stale one sends someone to fix what works.
        //
        // Docker is written on every handshake for the same reason it is asked
        // on every handshake — an operator who installed Docker on this
        // machine, or a daemon that died since last time, changes the answer
        // without changing anything the control plane would otherwise notice.
        let done = sqlx::query(
            "UPDATE hosts SET state = 'Online', worker_version = $1, cpus = $2, memory_mb = $3,
                              last_seen_at = $4, diagnosis = NULL, docker = $5 WHERE id = $6",
        )
        .bind(version)
        .bind(cpus as i64)
        .bind(memory_mb as i64)
        .bind(chrono::Utc::now())
        .bind(serde_json::to_value(docker)?)
        .bind(id.as_str())
        .execute(&self.pool)
        .await?;
        self.host_write_landed(done.rows_affected(), id, "marking a host online")
            .await
    }

    /// What a write to `hosts` that matched no row means, said out loud.
    ///
    /// **The shape this exists for.** Every host-*state* write is
    /// `UPDATE hosts SET … WHERE id = $1`, with no `org_id` in it because the
    /// `org_isolation` policy is what holds it to one. So a handle keyed to
    /// the wrong organisation does not fail: the policy hides the row, the
    /// statement matches nothing, and `execute` reports success.
    ///
    /// **One caller is no longer that shape, and the difference is worth
    /// reading.** [`Db::delete_host`] carries `AND org_id = $2` of its own,
    /// so for it a zero means one of *three* things rather than two: the
    /// machine is gone, the policy hid it, or the predicate refused it. All
    /// three want the same loud answer, and it wants this guard more than
    /// the state writes do — a quiet zero there leaves a row saying the
    /// wrong thing, and a quiet zero here tells somebody a machine and
    /// every session that ever ran on it have been removed when nothing
    /// has.
    ///
    /// That is how a machine next door was dialled, answered, had
    /// `worker online` written in the log, and was then thrown away — the
    /// supervisor ran on the installation's handle, [`Db::mark_host_online`]
    /// silently did nothing, and the next read against the same hidden row
    /// errored and tore the connection down. The row kept saying
    /// `Unreachable` with no diagnosis on it, because
    /// [`Db::record_diagnosis`] had been swallowed the same way. Nothing
    /// anywhere said so.
    ///
    /// **So zero rows is an error, and it names the organisation the
    /// statement ran in** — that is the one fact that tells a policy hiding
    /// the row from a machine somebody removed, and without it the message
    /// would send an operator to look at the wrong thing.
    ///
    /// **It can reach an interface, and this sentence used to say it could
    /// not.** That was true of the three host-state writes, whose only
    /// callers are the connection path. [`Db::record_presence`] joined them
    /// and is also called from `api::agents` and `api::hosts` behind `?`, so
    /// the text can come back as an `ErrorCode::Internal` body.
    ///
    /// Left as an operator's line anyway, and the narrow case is why. Those
    /// handlers resolve the machine through [`Db::host_by_id`] on the
    /// request's own scoped handle, so a machine in another organisation is
    /// `None` and they answer `404` before reaching this — the
    /// cross-organisation case, the one this exists for, cannot get here
    /// from HTTP at all. What can is a machine removed between that read and
    /// this write, where the organisation named is the caller's own and is
    /// an opaque id. Rewording it for a browser would cost the organisation
    /// and the policy, which are what the outage went a release without.
    ///
    /// [`Db::delete_host`] reaches a browser the same way and through the
    /// same narrow case. `api::hosts::delete_host` finds the machine in
    /// [`Db::hosts`] and `api::machines::release_machine` finds it in
    /// [`Db::leased_hosts`]; both are scoped reads that answer `404` for a
    /// machine next door, so what is left is the same race on the caller's
    /// own machine.
    async fn host_write_landed(&self, rows: u64, id: &HostId, what: &str) -> Result<()> {
        if rows > 0 {
            return Ok(());
        }
        let acting = self
            .org()
            .await
            .unwrap_or_else(|_| "an organisation it could not resolve".to_string());
        anyhow::bail!(
            "{what} changed no rows for host {id}, acting in {acting}. Either the \
             machine has been removed, or this handle is keyed to an organisation \
             the machine is not in and row-level security is hiding its row"
        )
    }

    /// A host we can't reach keeps its sessions visible — hiding them would make
    /// running work look as though it had disappeared.
    pub async fn mark_host_unreachable(&self, id: &HostId) -> Result<()> {
        let done = sqlx::query("UPDATE hosts SET state = 'Unreachable' WHERE id = $1")
            .bind(id.as_str())
            .execute(&self.pool)
            .await?;
        self.host_write_landed(done.rows_affected(), id, "marking a host unreachable")
            .await
    }

    /// Record why a host isn't answering, and mark it as not answering.
    ///
    /// Stored rather than returned once, so a host that failed unattended can
    /// still say why later.
    pub async fn record_diagnosis(&self, id: &HostId, told: &ft_core::Diagnosis) -> Result<()> {
        let done =
            sqlx::query("UPDATE hosts SET state = 'Unreachable', diagnosis = $1 WHERE id = $2")
                .bind(serde_json::to_value(told)?)
                .bind(id.as_str())
                .execute(&self.pool)
                .await?;
        // See [`Db::host_write_landed`]: a diagnosis that lands nowhere is
        // the reason this defect left no trace to find it by.
        self.host_write_landed(done.rows_affected(), id, "recording a host diagnosis")
            .await
    }

    /// How far we have consumed this worker's log.
    pub async fn last_seq(&self, id: &HostId) -> Result<i64> {
        let row = sqlx::query("SELECT last_seq FROM hosts WHERE id = $1")
            .bind(id.as_str())
            .fetch_one(&self.pool)
            .await?;
        Ok(row.get("last_seq"))
    }

    // ── repositories ───────────────────────────────────────────────────

    /// Keyed on the remote rather than the slug: two hosts can both have an
    /// `acme/backend`, and the URL is the thing that is actually unique.
    ///
    /// Unique *per person*. Connecting a remote somebody else has connected
    /// makes a second row, because the two are opened by two different tokens
    /// and carry two different setup scripts. Returning the other person's row
    /// is what the old `(org_id, remote)` constraint forced, and is the whole
    /// of how repositories became everybody's.
    /// `connection` is which git host it came from, and `None` is a real
    /// answer rather than a missing one: a remote somebody pasted has no host
    /// row behind it, and matching it by hostname at the moment it is used is
    /// both what happened before this column existed and the right thing to
    /// keep doing.
    #[allow(clippy::too_many_arguments)]
    pub async fn ensure_repo(
        &self,
        slug: &str,
        remote: &str,
        default_branch: Option<&str>,
        setup: Option<&str>,
        added_by: &str,
        connection: Option<&str>,
    ) -> Result<Repo> {
        if let Some(existing) = self.repo_of_remote(remote, added_by).await? {
            return Ok(existing);
        }
        let scoped = self.scoped().await?;
        sqlx::query(
            "INSERT INTO repos (id, org_id, added_by, path, slug, remote, default_branch, setup, created_at, connection_id)
             VALUES ($1, $2, $3,
                     ('u.' || (SELECT slug FROM principals WHERE user_id = $3 AND org_id = $2))::ltree,
                     $4, $5, $6, $7, $8, $9)",
        )
        .bind(RepoId::new().as_str())
        // Theirs, and filed under their own name. The path is built from the
        // same id that is recorded beside it, in one statement, so the two can
        // never disagree about whose this is.
        //
        // Through the same `Scoped` every read of this table now goes through,
        // rather than `Db::org` beside it: one resolver means a row cannot be
        // written under one organisation and read back under another.
        .bind(scoped.org_id())
        .bind(added_by)
        .bind(slug)
        .bind(remote)
        .bind(default_branch)
        .bind(setup)
        .bind(chrono::Utc::now())
        .bind(connection)
        .execute(scoped.pool())
        .await?;

        self.repo_of_remote(remote, added_by)
            .await?
            .context("repo vanished after insert")
    }

    // ── agents ─────────────────────────────────────────────────────────

    /// How each configured agent authenticates. Kinds nobody has touched are
    /// absent rather than present-and-empty.
    ///
    /// No secret here, not even a flag for one: the vault owns those, and
    /// asking it is one query — see [`crate::vault::Vault::holds`].
    pub async fn agent_modes(&self, owner: &str) -> Result<Vec<(Agent, AgentMode, bool)>> {
        let scoped = self.scoped().await?;
        let rows = sqlx::query(
            "SELECT kind, mode, enabled FROM agents WHERE user_id = $1 AND org_id = $2",
        )
        .bind(owner)
        .bind(scoped.org_id())
        .fetch_all(scoped.pool())
        .await?;

        Ok(rows
            .iter()
            .filter_map(|r| {
                let kind = Agent::from_name(&r.get::<String, _>("kind"))?;
                let mode = match r.get::<String, _>("mode").as_str() {
                    "Subscription" => AgentMode::Subscription,
                    "ApiKey" => AgentMode::ApiKey,
                    _ => AgentMode::NotNeeded,
                };
                Some((kind, mode, r.get::<bool, _>("enabled")))
            })
            .collect())
    }

    /// What a person's commits are signed with on one git host.
    ///
    /// Per person and per host, because somebody with three addresses has one
    /// of them on their GitHub and a different one at work — and the branch
    /// has to carry the one the host expects.
    pub async fn git_identity(
        &self,
        owner: &str,
        provider: &str,
    ) -> Result<Option<ft_proto::Author>> {
        let row = sqlx::query(
            "SELECT name, email FROM git_identities WHERE user_id = $1 AND provider = $2",
        )
        .bind(owner)
        .bind(provider)
        .fetch_optional(&self.pool)
        .await?;

        Ok(row.map(|r| ft_proto::Author {
            name: r.get("name"),
            email: r.get("email"),
        }))
    }

    /// Where the stored one came from — `host` or `set`.
    pub async fn git_identity_source(&self, owner: &str, provider: &str) -> Result<Option<String>> {
        let row =
            sqlx::query("SELECT source FROM git_identities WHERE user_id = $1 AND provider = $2")
                .bind(owner)
                .bind(provider)
                .fetch_optional(&self.pool)
                .await?;
        Ok(row.map(|r| r.get("source")))
    }

    /// Forget one, so the host's answer is used again.
    pub async fn forget_git_identity(&self, owner: &str, provider: &str) -> Result<()> {
        sqlx::query("DELETE FROM git_identities WHERE user_id = $1 AND provider = $2")
            .bind(owner)
            .bind(provider)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Keep one.
    ///
    /// `source` is `host` for what a token said and `set` for what somebody
    /// typed. A typed one is never overwritten by the host's answer: the whole
    /// reason to type one is that the derived answer was wrong.
    pub async fn remember_git_identity(
        &self,
        owner: &str,
        provider: &str,
        author: &ft_proto::Author,
        source: &str,
    ) -> Result<()> {
        sqlx::query(
            "INSERT INTO git_identities (user_id, provider, name, email, source, updated_at)
             VALUES ($1, $2, $3, $4, $5, now())
             ON CONFLICT (user_id, provider) DO UPDATE
                SET name       = excluded.name,
                    email      = excluded.email,
                    source     = excluded.source,
                    updated_at = excluded.updated_at
              WHERE git_identities.source <> 'set' OR excluded.source = 'set'",
        )
        .bind(owner)
        .bind(provider)
        .bind(&author.name)
        .bind(&author.email)
        .bind(source)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Configure an agent. The value it authenticates with is the vault's.
    pub async fn set_agent_mode(
        &self,
        owner: &str,
        kind: Agent,
        mode: AgentMode,
        enabled: bool,
    ) -> Result<()> {
        // The organisation is this handle's, and the `WHERE` is what makes
        // that safe: the insert selects no row at all unless the owner is a
        // member of it, so a caller cannot file one person's agent under
        // another organisation. It used to read `u.org_id` out of the row
        // for the same purpose; M3 takes that column away and `memberships`
        // answers the same question with the same rows.
        let scoped = self.scoped().await?;
        sqlx::query(
            "INSERT INTO agents (user_id, org_id, kind, mode, enabled, updated_at)
             SELECT u.id, $6, $2, $3, $4, $5 FROM users u
              WHERE u.id = $1
                AND EXISTS (SELECT 1 FROM memberships m
                             WHERE m.user_id = u.id AND m.org_id = $6)
             ON CONFLICT(user_id, kind) DO UPDATE SET mode = excluded.mode,
                                                      enabled = excluded.enabled,
                                                      updated_at = excluded.updated_at",
        )
        .bind(owner)
        .bind(format!("{kind:?}"))
        .bind(format!("{mode:?}"))
        .bind(enabled)
        .bind(chrono::Utc::now())
        .bind(scoped.org_id())
        .execute(scoped.pool())
        .await?;
        Ok(())
    }

    /// Back to unconfigured. The stored value is the caller's to forget.
    pub async fn forget_agent(&self, owner: &str, kind: Agent) -> Result<()> {
        let scoped = self.scoped().await?;
        sqlx::query("DELETE FROM agents WHERE user_id = $1 AND kind = $2 AND org_id = $3")
            .bind(owner)
            .bind(format!("{kind:?}"))
            .bind(scoped.org_id())
            .execute(scoped.pool())
            .await?;
        Ok(())
    }

    /// Remember what a host said, so the screen renders before we can ask again.
    ///
    /// **Guarded by [`Db::host_write_landed`], and it is the same write in a
    /// different table.** `connect` spawns `probe_agents` immediately after
    /// the handshake and writes the answer here, so this runs in exactly the
    /// state `mark_host_online` ran in when a supervisor was keyed to the
    /// installation — and the statement below is keyed by the host with no
    /// `org_id` of the caller's in the predicate, because the `WHERE` reads
    /// one off the row the policy is already hiding.
    ///
    /// There is no legitimate zero to weigh against it. The insert is an
    /// upsert: a host row this handle can see affects a row on the `DO
    /// UPDATE` arm just as it does on the first write, so the only way to
    /// match nothing is for the host row not to be here. A machine with no
    /// agents on it reports an empty slice, the loop never runs, and nothing
    /// is asserted about it — which is the first connection of every fresh
    /// install.
    pub async fn record_presence(&self, host: &HostId, found: &[AgentPresence]) -> Result<()> {
        // Reported by a worker rather than by a person, so there is no request
        // to take the organisation from — it comes from the machine's own row,
        // and the `WHERE` makes a report about a host outside this scope write
        // nothing rather than write it under the wrong organisation.
        let scoped = self.scoped().await?;
        let now = chrono::Utc::now();
        for a in found {
            let done = sqlx::query(
                "INSERT INTO agent_presence
                     (host_id, org_id, kind, installed, version, logged_in, account, checked_at)
                 SELECT h.id, h.org_id, $2, $3, $4, $5, $6, $7 FROM hosts h
                  WHERE h.id = $1 AND h.org_id = $8
                 ON CONFLICT(host_id, kind) DO UPDATE SET installed = excluded.installed,
                                                          version = excluded.version,
                                                          logged_in = excluded.logged_in,
                                                          account = excluded.account,
                                                          checked_at = excluded.checked_at",
            )
            .bind(host.as_str())
            .bind(format!("{:?}", a.kind))
            .bind(a.installed)
            .bind(a.version.as_deref())
            .bind(a.logged_in)
            .bind(a.account.as_deref())
            .bind(now)
            .bind(scoped.org_id())
            .execute(scoped.pool())
            .await?;
            self.host_write_landed(done.rows_affected(), host, "recording a host's agents")
                .await?;
        }
        Ok(())
    }

    /// Everything every host last reported.
    pub async fn presence(&self) -> Result<Vec<StoredPresence>> {
        let scoped = self.scoped().await?;
        let rows = sqlx::query("SELECT * FROM agent_presence WHERE org_id = $1")
            .bind(scoped.org_id())
            .fetch_all(scoped.pool())
            .await?;

        Ok(rows
            .iter()
            .filter_map(|r| {
                Some(StoredPresence {
                    host: HostId::from_stored(r.get::<String, _>("host_id")),
                    found: AgentPresence {
                        kind: Agent::from_name(&r.get::<String, _>("kind"))?,
                        installed: r.get::<bool, _>("installed"),
                        version: r.get::<Option<String>, _>("version"),
                        logged_in: r.get::<Option<bool>, _>("logged_in"),
                        account: r.get::<Option<String>, _>("account"),
                    },
                    checked_at: r.get::<chrono::DateTime<chrono::Utc>, _>("checked_at"),
                })
            })
            .collect())
    }

    /// One person's row for a remote.
    ///
    /// Scoped, and see [`Db::repos_of`] for why every read here is: the
    /// predicate is a path built from a slug, and a slug is a tenant's.
    pub async fn repo_of_remote(&self, remote: &str, person: &str) -> Result<Option<Repo>> {
        let scoped = self.scoped().await?;
        let row = sqlx::query(&format!(
            "SELECT {REPO_COLUMNS} FROM repos r
              WHERE r.org_id = $3
                AND r.remote = $1
                AND r.path <@ ('u.' || (SELECT slug FROM principals WHERE user_id = $2 AND org_id = $3))::ltree"
        ))
        .bind(remote)
        .bind(person)
        .bind(scoped.org_id())
        .fetch_optional(scoped.pool())
        .await?;
        Ok(row.map(repo_from_row))
    }

    /// The row for a slug that answers for *this* person, falling back to any.
    ///
    /// Several people can have connected the same codebase, and their rows
    /// differ in everything a person chose — the setup script, the variables,
    /// who owns it. An earlier version of this took the oldest row of the slug
    /// and said in as many words that they "do not differ in the remote".
    ///
    /// **They differ in the remote the moment two hosts hold the same slug.**
    /// `acme/web` on github.com and `acme/web` on a GitLab somebody runs is
    /// the ordinary shape of a migration, and the oldest row is then somebody
    /// else's, on the other host. Everything downstream is chosen from that
    /// row: `credential_for` picks the provider from its *remote*, so a push
    /// to GitLab went out with a GitHub token and a 403; `connection_for_repo`
    /// reads its `connection_id`, so "open a request" tried a GitHub pull
    /// request for a branch that only exists on GitLab, and the sheet called
    /// it a pull request on a GitLab job. The asker's own token was always the
    /// one used — nobody ever acted as anybody else — but every message named
    /// a host their session had nothing to do with.
    ///
    /// Theirs first, then the oldest, in one query. The fallback is still
    /// wanted: a session can outlive the row it was cut from, and another
    /// person's row for the same slug carries the same remote in every case
    /// but this one.
    ///
    /// **The fallback is why this one is the sharpest of the five.** Every
    /// other read here narrows by the path and returns nothing when it misses.
    /// This one orders by the path and takes the first row whatever happens,
    /// so with no organisation on it a slug nobody here has connected fell
    /// through to *any* installation row of that name — another tenant's
    /// remote, their `connection_id` and their setup script, handed to a
    /// session as the repository it is working in.
    pub async fn repo_for(&self, slug: &str, person: &str) -> Result<Option<Repo>> {
        let scoped = self.scoped().await?;
        let row = sqlx::query(&format!(
            "SELECT {REPO_COLUMNS} FROM repos r
              WHERE r.org_id = $3
                AND r.slug = $1
              ORDER BY (r.path <@ ('u.' || (SELECT slug FROM principals WHERE user_id = $2 AND org_id = $3))::ltree)
                           DESC,
                       r.created_at
              LIMIT 1"
        ))
        .bind(slug)
        .bind(person)
        .bind(scoped.org_id())
        .fetch_optional(scoped.pool())
        .await?;
        Ok(row.map(repo_from_row))
    }

    /// Sessions that would be orphaned by disconnecting a repository.
    ///
    /// Ended ones don't count — their work is done and their history stays
    /// readable either way.
    pub async fn live_sessions_for_repo(&self, slug: &str) -> Result<Vec<String>> {
        let scoped = self.scoped().await?;
        let rows = sqlx::query(
            "SELECT s.title FROM sessions s
                   JOIN workspaces w ON w.id = s.workspace_id
                  WHERE w.repo = $1 AND s.org_id = $4 AND w.org_id = $4
                    AND s.status NOT IN ($2, $3)",
        )
        .bind(slug)
        .bind(format!("{:?}", SessionStatus::Ended))
        .bind(format!("{:?}", SessionStatus::Failed))
        .bind(scoped.org_id())
        .fetch_all(scoped.pool())
        .await?;
        Ok(rows.iter().map(|r| r.get::<String, _>("title")).collect())
    }

    /// Disconnect a repository.
    ///
    /// Keyed by a ULID, so the filter is defence in depth rather than the
    /// thing stopping anybody — an id that leaks in a log, a screenshot or a
    /// support ticket should not by itself be enough to delete another
    /// tenant's row. One bound parameter, and the id is still the key.
    pub async fn delete_repo(&self, id: &RepoId) -> Result<()> {
        let scoped = self.scoped().await?;
        sqlx::query("DELETE FROM repos WHERE id = $1 AND org_id = $2")
            .bind(id.as_str())
            .bind(scoped.org_id())
            .execute(scoped.pool())
            .await?;
        Ok(())
    }

    /// One person's row for a slug.
    pub async fn repo_of_slug(&self, slug: &str, person: &str) -> Result<Option<Repo>> {
        let scoped = self.scoped().await?;
        let row = sqlx::query(&format!(
            "SELECT {REPO_COLUMNS} FROM repos r
              WHERE r.org_id = $3
                AND r.slug = $1
                AND r.path <@ ('u.' || (SELECT slug FROM principals WHERE user_id = $2 AND org_id = $3))::ltree"
        ))
        .bind(slug)
        .bind(person)
        .bind(scoped.org_id())
        .fetch_optional(scoped.pool())
        .await?;
        Ok(row.map(repo_from_row))
    }

    /// Record the trunk once something has read the remote.
    ///
    /// A repository connected while nothing could answer has none, and the
    /// first session to clone it finds out.
    ///
    /// Scoped for the reason [`Db::delete_repo`] gives — the id is the key and
    /// the organisation is depth behind it.
    pub async fn set_default_branch(&self, id: &RepoId, branch: &str) -> Result<()> {
        let scoped = self.scoped().await?;
        sqlx::query("UPDATE repos SET default_branch = $1 WHERE id = $2 AND org_id = $3")
            .bind(branch)
            .bind(id.as_str())
            .bind(scoped.org_id())
            .execute(scoped.pool())
            .await?;
        Ok(())
    }

    /// A repository by id, with nobody asking.
    ///
    /// For the paths that legitimately have no person: the id came from a row
    /// we wrote rather than from a request. Anything handed an id by somebody
    /// wants [`Db::repo_of`] — this one answers for any id **in this
    /// organisation**, and answering for any id in the installation is the
    /// whole of what made three handlers reachable with somebody else's.
    ///
    /// *With nobody asking* is about a person, not about an organisation.
    /// There is always an organisation: [`crate::org::Home`] is exactly the
    /// answer for a sweep, a worker callback or a schedule, which is where
    /// this one is reached from.
    pub async fn repo(&self, id: &RepoId) -> Result<Option<Repo>> {
        let scoped = self.scoped().await?;
        let row = sqlx::query(&format!(
            "SELECT {REPO_COLUMNS} FROM repos r WHERE r.id = $1 AND r.org_id = $2"
        ))
        .bind(id.as_str())
        .bind(scoped.org_id())
        .fetch_optional(scoped.pool())
        .await?;
        Ok(row.map(repo_from_row))
    }

    /// One person's repository, by id. `None` when it is not theirs.
    ///
    /// [`Db::repos_of`]'s predicate, for a single row. Three handlers took an
    /// id from a request and looked it up with [`Db::repo`], which asks only
    /// that the row exist — and two of them then read that repository's vault
    /// secrets into a worker's environment. The predicate belongs in the
    /// lookup rather than at each call site: a fourth caller arriving later
    /// has to choose a function, and the one it will reach for is the one that
    /// takes the person it already has.
    ///
    /// **`None` rather than a refusal**, matching `api::repos`' own note:
    /// somebody else's repository is not something you are being refused, it
    /// is something that does not exist as far as you are concerned. Telling
    /// the two apart tells a member which codebases their colleagues work on.
    ///
    /// The predicate in SQL rather than filtering [`Db::repo`]'s answer the
    /// way `api::repos::mine` does, because `mine` reads the slug off a
    /// `Principal` and not every caller has one: a scheduled run has an owner
    /// id and nobody present.
    pub async fn repo_of(&self, person: &str, id: &RepoId) -> Result<Option<Repo>> {
        let scoped = self.scoped().await?;
        let row = sqlx::query(&format!(
            "SELECT {REPO_COLUMNS} FROM repos r
              WHERE r.org_id = $3
                AND r.id = $1
                AND r.path <@ ('u.' || (SELECT slug FROM principals WHERE user_id = $2 AND org_id = $3))::ltree"
        ))
        .bind(id.as_str())
        .bind(person)
        .bind(scoped.org_id())
        .fetch_optional(scoped.pool())
        .await?;
        Ok(row.map(repo_from_row))
    }

    /// The repositories one person has connected.
    ///
    /// Not `filed_where`: that answers "may I see this", which for every other
    /// kind depends on directories, teams and exceptions. A repository is
    /// personal and stays personal, so the question collapses to "is it mine"
    /// and the predicate should say exactly that much. Anything more would
    /// imply there is a way to be given one, and there is not.
    ///
    /// **And that is why `repos` needed scoping separately.** `filed_where`
    /// gained the organisation in one place and closed around sixty query
    /// sites with it; these five were outside that predicate — a raw
    /// `path <@ 'u.<slug>'` with no organisation anywhere. A slug is unique
    /// only within one (`principals_by_slug` is `(org_id, slug)`), so "is it
    /// mine" was answered by two organisations' `kevin` alike, and
    /// `repos_org_id_remote_path_key` is `(org_id, remote, path)` — it leads
    /// with the organisation, so the schema permits both rows to exist.
    /// There was nothing waiting on a second organisation except a second
    /// organisation.
    ///
    /// The organisation comes from [`crate::org::Home`] through
    /// [`Db::scoped`], the way `workspace_for` and `live_sessions_for_repo`
    /// already take it here — the same resolver that wrote `repos.org_id` in
    /// [`Db::ensure_repo`], so a row can only be read back as the
    /// organisation it was filed under.
    pub async fn repos_of(&self, person: &str) -> Result<Vec<Repo>> {
        let scoped = self.scoped().await?;
        Ok(sqlx::query(&format!(
            "SELECT {REPO_COLUMNS} FROM repos r
              WHERE r.org_id = $2
                AND r.path <@ ('u.' || (SELECT slug FROM principals WHERE user_id = $1 AND org_id = $2))::ltree
              ORDER BY r.slug"
        ))
        .bind(person)
        .bind(scoped.org_id())
        .fetch_all(scoped.pool())
        .await?
        .into_iter()
        .map(repo_from_row)
        .collect())
    }

    // ── sessions ───────────────────────────────────────────────────────

    #[allow(clippy::too_many_arguments)]
    /// Every session sharing a workspace with this one, including itself.
    ///
    /// A workspace reading covers the place, and the place holds any number of
    /// agents — so a reading named by one of them belongs to all of them. Two
    /// agents in one directory are not using half each; they are both using
    /// what the directory is using.
    /// Change a workspace's share, named by any session in it.
    pub async fn set_workspace_share(
        &self,
        session_id: &SessionId,
        share: ft_core::Share,
    ) -> Result<()> {
        let scoped = self.scoped().await?;
        sqlx::query(
            "UPDATE workspaces SET share = $1, updated_at = $2
              WHERE id = (SELECT workspace_id FROM sessions WHERE id = $3 AND org_id = $4)
                AND org_id = $4",
        )
        .bind(serde_json::to_string(&share)?.trim_matches('"').to_string())
        .bind(chrono::Utc::now())
        .bind(session_id.as_str())
        .bind(scoped.org_id())
        .execute(scoped.pool())
        .await?;
        Ok(())
    }

    pub async fn sessions_in_workspace_of(&self, session_id: &SessionId) -> Result<Vec<SessionId>> {
        let scoped = self.scoped().await?;
        let rows = sqlx::query(
            "SELECT id FROM sessions
              WHERE org_id = $2
                AND workspace_id = (SELECT workspace_id FROM sessions
                                     WHERE id = $1 AND org_id = $2)",
        )
        .bind(session_id.as_str())
        .bind(scoped.org_id())
        .fetch_all(scoped.pool())
        .await?;

        Ok(rows
            .into_iter()
            .map(|r| SessionId::from_stored(r.get::<String, _>("id")))
            .collect())
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn insert_session(
        &self,
        id: &SessionId,
        host_id: &HostId,
        owner: &str,
        repo: Option<&str>,
        title: &str,
        prompt: &str,
        branch: Option<&str>,
        base: Option<&str>,
        agent: &str,
        size: WorkspaceSize,
        share: ft_core::Share,
        steps: &[ft_core::Step],
        // What to call the place. `None` falls back to `Agent {number}`, which
        // is all a bare agent with no branch to be named after has.
        name: Option<&str>,
    ) -> Result<()> {
        let now = chrono::Utc::now();
        let scoped = self.scoped().await?;
        let mut tx = scoped.pool().begin().await?;

        // Where it goes if nobody says otherwise: the creator's own space, which
        // is exactly what a workspace has always been — theirs and nobody
        // else's. Moving it into a directory is a deliberate act afterwards,
        // through `Access::transfer`.
        //
        // Not a parameter, and not for want of one. Putting it here keeps
        // `insert_session` from growing a fourteenth argument and forty call
        // sites from being rewritten to pass the same default. The failure is
        // the safe one: a move that does not happen leaves the workspace
        // private rather than shared.
        //
        // Read **before** the number is claimed, which is the one thing about
        // the order here that matters: claiming takes a row lock held until
        // this transaction commits, so everything that can be done without the
        // number is done while nobody else in this organisation is waiting.
        let slug: String =
            sqlx::query_scalar("SELECT slug FROM principals WHERE user_id = $1 AND org_id = $2")
                .bind(owner)
                .bind(scoped.org_id())
                .fetch_optional(&mut *tx)
                .await?
                .with_context(|| format!("{owner} has no path of their own to file this under"))?;

        // The place first. It takes the session's id, so the worker's directory
        // and tmux names — built from the session id, and already on somebody's
        // machine — go on meaning the same thing.
        //
        // One workspace, one session, for now. Nothing here stops a second
        // session naming the same `workspace_id`; the rest of the control plane
        // is what is not ready for it yet.
        //
        // The number is claimed here so the workspace can fall back to it, and
        // the session below is given the same one rather than claiming a
        // second. Inside the transaction on purpose: a launch that fails after
        // this point puts the number back, and "gapless" is the whole reason
        // the counter replaced a sequence — `nextval` is explicitly exempt
        // from rollback and would have left the hole behind.
        let number = claim_session_number(scoped.org_id(), &mut *tx).await?;

        let called = name
            .map(str::to_string)
            .unwrap_or_else(|| format!("Agent {number}"));
        // The id's own tail keeps two workspaces of the same name apart, which
        // `workspaces_path_unique` would otherwise refuse — and two agents on
        // the same branch is the ordinary case, not a corner one.
        let path = format!(
            "u.{slug}.{}_{}",
            ft_core::slug(&called),
            &id.as_str()[2..10.min(id.as_str().len())]
        );

        // `org_id` is taken from the machine the worktree will live on, which
        // is the route the migration backfilled by and the only one that is
        // never null. Read out of `hosts` inside the insert rather than bound,
        // so there is no way to file a workspace under an organisation its
        // host does not belong to — and the `WHERE` refuses the insert
        // outright if the host is outside this scope, rather than silently
        // writing somebody else's row.
        let placed = sqlx::query(
            "INSERT INTO workspaces
               (id, created_by, host_id, org_id, repo, branch, base, size, share, name,
                created_at, updated_at, path)
             SELECT $1, $2, h.id, h.org_id, $4, $5, $6, $7, $8, $9, $10, $10, $11::ltree
               FROM hosts h WHERE h.id = $3 AND h.org_id = $12",
        )
        .bind(id.as_str())
        .bind(owner)
        .bind(host_id.as_str())
        .bind(repo)
        .bind(branch)
        .bind(base)
        .bind(serde_json::to_string(&size)?.trim_matches('"').to_string())
        .bind(serde_json::to_string(&share)?.trim_matches('"').to_string())
        .bind(&called)
        .bind(now)
        .bind(&path)
        .bind(scoped.org_id())
        .execute(&mut *tx)
        .await?;
        if placed.rows_affected() == 0 {
            // Says nothing about whose machine it is. A refusal that confirms
            // the row exists is the disclosure `Db::session_of` refuses to
            // make, and the same argument applies on the way in.
            anyhow::bail!("no such machine here to start work on");
        }

        // `org_id` is read back out of the workspace that was just written
        // rather than bound, for that insert's own reason: the workspace took
        // its organisation from its host, under a `WHERE` that refused any
        // host outside this scope, so the row is the proof. Binding
        // `scoped.org_id()` here would say the same thing one hop further
        // from the fact.
        sqlx::query(
            "INSERT INTO sessions
               (id, user_id, workspace_id, org_id, title, prompt, agent, status,
                steps, created_at, updated_at, number)
             SELECT $1, $2, w.id, w.org_id, $4, $5, $6, 'Starting', $7, $8, $8, $9
               FROM workspaces w WHERE w.id = $3",
        )
        .bind(id.as_str())
        // Whoever started it. Everything about who may see it, whose token
        // pushes it and whose name is on its commits is read from here.
        .bind(owner)
        .bind(id.as_str())
        .bind(title)
        .bind(prompt)
        .bind(agent)
        .bind(serde_json::to_value(steps)?)
        .bind(now)
        .bind(number)
        .execute(&mut *tx)
        .await?;

        tx.commit().await?;
        Ok(())
    }

    /// Say which task this worktree was cut for.
    ///
    /// Its own statement rather than two more arguments on `insert_session`,
    /// which already takes a dozen. If it fails the worktree is still correct —
    /// the rail just does not show `#5138` — so it is not worth the churn of
    /// threading it through every caller and test to get it inside the
    /// transaction.
    pub async fn bind_task(&self, workspace: &SessionId, key: &str, url: &str) -> Result<()> {
        let scoped = self.scoped().await?;
        sqlx::query(
            "UPDATE workspaces SET task_key = $1, task_url = $2 WHERE id = $3 AND org_id = $4",
        )
        .bind(key)
        .bind(url)
        .bind(workspace.as_str())
        .bind(scoped.org_id())
        .execute(scoped.pool())
        .await?;
        Ok(())
    }

    // ── lineage ──────────────────────────────────────────────────────────

    /// Record which session asked for this one.
    ///
    /// After the insert rather than inside it, for the reason `bind_task` is:
    /// a lineage that fails to record costs the child its place in the tree
    /// and nothing else, which is not worth another argument on every caller
    /// of `insert_session` and `insert_run`.
    pub async fn set_lineage(
        &self,
        child: &SessionId,
        parent: &SessionId,
        reason: Option<&str>,
        req: Option<&str>,
    ) -> Result<()> {
        let scoped = self.scoped().await?;
        // The parent is filtered too, not only the child. A lineage is the
        // one write here that names a *second* session, and a child pointed
        // at a parent next door would put somebody else's agent in this
        // organisation's tree — and, through `children_in_flight`, let it
        // hold their lead mid-turn.
        sqlx::query(
            "UPDATE sessions SET parent_id = $1, spawn_reason = $2, spawn_req = $3
              WHERE id = $4 AND org_id = $5
                AND EXISTS (SELECT 1 FROM sessions p WHERE p.id = $1 AND p.org_id = $5)",
        )
        .bind(parent.as_str())
        .bind(reason)
        .bind(req)
        .bind(child.as_str())
        .bind(scoped.org_id())
        .execute(scoped.pool())
        .await?;
        Ok(())
    }

    /// Record which profile a session was started as.
    ///
    /// Set after the row exists rather than on the insert, for the same reason
    /// the lineage is: it is one more thing a session may or may not have, not
    /// worth another argument on every `insert_session` caller.
    pub async fn set_profile(&self, session: &SessionId, profile: &str) -> Result<()> {
        let scoped = self.scoped().await?;
        sqlx::query("UPDATE sessions SET profile_id = $1 WHERE id = $2 AND org_id = $3")
            .bind(profile)
            .bind(session.as_str())
            .bind(scoped.org_id())
            .execute(scoped.pool())
            .await?;
        Ok(())
    }

    /// Record which position of which team a session occupies.
    ///
    /// Written beside `set_profile` and for the same reason it is: one more
    /// thing a session may or may not have, not worth another argument on
    /// every `insert_session` caller. The pair is always written together —
    /// a position without its team would leave the map unable to say which
    /// tree a running agent is standing in.
    pub async fn set_position(
        &self,
        session: &SessionId,
        team: &str,
        position: &str,
    ) -> Result<()> {
        let scoped = self.scoped().await?;
        sqlx::query(
            "UPDATE sessions SET team_id = $1, position_id = $2
              WHERE id = $3 AND org_id = $4",
        )
        .bind(team)
        .bind(position)
        .bind(session.as_str())
        .bind(scoped.org_id())
        .execute(scoped.pool())
        .await?;
        Ok(())
    }

    /// Keep the system prompt a session was launched with.
    ///
    /// Written whenever a run is launched or relaunched, because a relaunch
    /// composes the persona again and the profile may have been edited since.
    /// What is stored is always what was last sent to the worker, which is
    /// what the agent is working from.
    pub async fn set_persona(&self, session: &SessionId, persona: &str) -> Result<()> {
        let scoped = self.scoped().await?;
        sqlx::query("UPDATE sessions SET persona = $1 WHERE id = $2 AND org_id = $3")
            .bind(persona)
            .bind(session.as_str())
            .bind(scoped.org_id())
            .execute(scoped.pool())
            .await?;
        Ok(())
    }

    /// What a session is running as, or `None` for a plain agent.
    ///
    /// Read on its own rather than carried on [`Session`]: a persona is pages
    /// of text, every list of sessions would carry one per row, and the one
    /// place that wants it is the screen somebody opened to read it.
    pub async fn persona(&self, session: &SessionId) -> Result<Option<String>> {
        let scoped = self.scoped().await?;
        let text: Option<Option<String>> =
            sqlx::query_scalar("SELECT persona FROM sessions WHERE id = $1 AND org_id = $2")
                .bind(session.as_str())
                .bind(scoped.org_id())
                .fetch_optional(scoped.pool())
                .await?;
        Ok(text.flatten().filter(|t| !t.trim().is_empty()))
    }

    /// How many of this session's children are still starting or working.
    ///
    /// What decides whether a lead that has ended its turn is resting or
    /// waiting: with any of these above zero, nothing is for the person yet.
    pub async fn children_in_flight(&self, parent: &SessionId) -> Result<usize> {
        let scoped = self.scoped().await?;
        let count: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM sessions
              WHERE parent_id = $1 AND org_id = $2
                AND status IN ('Starting', 'Working')",
        )
        .bind(parent.as_str())
        .bind(scoped.org_id())
        .fetch_one(scoped.pool())
        .await?;
        Ok(count.max(0) as usize)
    }

    /// The session that asked for this one, if one did.
    /// Pin the plan a run was resolved onto.
    ///
    /// Written by the launch path once the boundary has decided which plan it
    /// may use, so the `pin_agent_account` trigger — which picks the owner's
    /// default and knows nothing about any policy — never gets to choose.
    /// `api::accounts::pin` is the other, person-facing one; it checks the
    /// policy itself, where this is called with a plan that has already been
    /// through the gate.
    pub async fn pin_account(
        &self,
        session_id: &SessionId,
        owner: &str,
        account_id: &str,
    ) -> Result<()> {
        let scoped = self.scoped().await?;
        sqlx::query(
            "UPDATE sessions SET agent_account_id=$1 \
              WHERE id=$2 AND user_id=$3 AND org_id=$4",
        )
        .bind(account_id)
        .bind(session_id.as_str())
        .bind(owner)
        .bind(scoped.org_id())
        .execute(scoped.pool())
        .await?;
        Ok(())
    }

    pub async fn parent_of(&self, session_id: &SessionId) -> Result<Option<SessionId>> {
        let scoped = self.scoped().await?;
        let stored: Option<Option<String>> =
            sqlx::query_scalar("SELECT parent_id FROM sessions WHERE id = $1 AND org_id = $2")
                .bind(session_id.as_str())
                .bind(scoped.org_id())
                .fetch_optional(scoped.pool())
                .await?;
        Ok(stored.flatten().map(SessionId::from_stored))
    }

    /// The child a lead's spawn request already made, if it did.
    ///
    /// A worker that reconnects re-announces every question its agent is still
    /// blocked on, so the same spawn can arrive twice. The agent's own id for
    /// the call is what tells a second arrival from a new request, and this
    /// is what answers it with the child it already has rather than a second
    /// child.
    pub async fn child_by_req(&self, parent: &SessionId, req: &str) -> Result<Option<Session>> {
        let scoped = self.scoped().await?;
        let row = sqlx::query(
            format!(
                "SELECT {columns} FROM sessions s
                   JOIN workspaces w ON w.id = s.workspace_id
                  WHERE s.parent_id = $1 AND s.spawn_req = $2
                    AND s.org_id = $3 AND w.org_id = $3",
                columns = session_columns(None)
            )
            .as_str(),
        )
        .bind(parent.as_str())
        .bind(req)
        .bind(scoped.org_id())
        .fetch_optional(scoped.pool())
        .await?;
        let Some(row) = row else { return Ok(None) };
        Ok(self.with_checkouts(vec![row]).await?.pop())
    }

    /// Every session this one asked for, oldest first.
    ///
    /// Whoever they belong to — which is whoever the lead belongs to, since a
    /// child is made in its lead's owner's name. For the control plane acting
    /// on the lead's behalf, never for a handler acting for a person: those
    /// list sessions through the predicate that knows what the person may see.
    pub async fn children_of(&self, parent: &SessionId) -> Result<Vec<Session>> {
        let scoped = self.scoped().await?;
        let rows = sqlx::query(
            format!(
                "SELECT {columns} FROM sessions s
                   JOIN workspaces w ON w.id = s.workspace_id
                  WHERE s.parent_id = $1 AND s.org_id = $2 AND w.org_id = $2
                  ORDER BY s.created_at",
                columns = session_columns(None)
            )
            .as_str(),
        )
        .bind(parent.as_str())
        .bind(scoped.org_id())
        .fetch_all(scoped.pool())
        .await?;
        self.with_checkouts(rows).await
    }

    // ── deliveries ───────────────────────────────────────────────────────

    /// Hold a result for a lead that is mid-turn.
    ///
    /// A result is delivered between a lead's turns, never into one. When the
    /// lead is working, this is where it waits; `take_deliveries` is what
    /// sends it the moment the lead stops.
    /// Record that somebody did something in a session.
    ///
    /// Speaking follows `writer` now, so a colleague's approval runs a command
    /// under the owner's identity. That is the accepted trade, and this row is
    /// what makes it accountable afterwards — see `docs/multiplayer.md`.
    ///
    /// **Best effort, and deliberately so.** An audit row that could refuse an
    /// approval would mean a full disk stops somebody unblocking an agent. The
    /// caller logs and carries on; the thing being recorded has already been
    /// decided by a person either way.
    ///
    /// Idempotent per request: `session_acts_by_req` is unique, so a double
    /// submit of the same answer records one act rather than two.
    pub async fn record_act(
        &self,
        session_id: &SessionId,
        user_id: &str,
        kind: &str,
        req: Option<&str>,
        detail: Option<&str>,
    ) -> Result<()> {
        let scoped = self.scoped().await?;
        sqlx::query(
            "INSERT INTO session_acts (id, session_id, org_id, user_id, kind, req, detail)
             SELECT $1, s.id, s.org_id, $3, $4, $5, $6
               FROM sessions s
              WHERE s.id = $2 AND s.org_id = $7
             ON CONFLICT (session_id, req) WHERE req IS NOT NULL DO NOTHING",
        )
        .bind(ft_core::ActId::new().as_str())
        .bind(session_id.as_str())
        .bind(user_id)
        .bind(kind)
        .bind(req)
        .bind(detail)
        .bind(scoped.org_id())
        .execute(scoped.pool())
        .await?;
        Ok(())
    }

    /// Who answered each of a session's prompts, by the agent's own request id.
    ///
    /// Keyed by `req` because that is the one identifier both ends of the
    /// conversation hold: the browser sends it when it answers, and the agent's
    /// log carries it back on `RequestResolved`. Nothing else about a resolved
    /// prompt can be matched to a person.
    pub async fn who_answered(
        &self,
        session_id: &SessionId,
    ) -> Result<std::collections::HashMap<String, (String, String)>> {
        let scoped = self.scoped().await?;
        let rows = sqlx::query(
            "SELECT a.req, p.slug, u.username
               FROM session_acts a
               JOIN users u ON u.id = a.user_id
               LEFT JOIN principals p ON p.user_id = a.user_id AND p.org_id = a.org_id
              WHERE a.session_id = $1 AND a.org_id = $2 AND a.req IS NOT NULL",
        )
        .bind(session_id.as_str())
        .bind(scoped.org_id())
        .fetch_all(scoped.pool())
        .await?;

        Ok(rows
            .into_iter()
            .map(|r| {
                let req: String = r.get("req");
                let name: String = r.get("username");
                let slug: Option<String> = r.try_get("slug").ok().flatten();
                (req, (slug.unwrap_or_else(|| name.clone()), name))
            })
            .collect())
    }

    pub async fn queue_delivery(
        &self,
        to: &SessionId,
        from: Option<&SessionId>,
        body: &str,
    ) -> Result<()> {
        let scoped = self.scoped().await?;
        // The organisation is read out of the lead this is for, and the
        // `WHERE` refuses a lead outside this scope — so a result cannot be
        // queued into another organisation's conversation, which is what an
        // id in a log or a screenshot would otherwise be enough to do.
        //
        // `from_session` is deliberately *not* also checked, and the reason
        // was verified rather than assumed. It is nullable; it is never
        // resolved back to a session — `take_deliveries` returns it and its
        // only caller hands it to `delegate::joined`, which discards it
        // (`.map(|(_, body)| body)`); and a child and its lead are in one
        // organisation by construction, because `set_lineage` is the only
        // production writer of `parent_id` and it now checks both ends.
        sqlx::query(
            "INSERT INTO deliveries (id, to_session, from_session, body, org_id)
             SELECT $1, s.id, $3, $4, s.org_id
               FROM sessions s WHERE s.id = $2 AND s.org_id = $5",
        )
        .bind(ft_core::DeliveryId::new().as_str())
        .bind(to.as_str())
        .bind(from.map(SessionId::as_str))
        .bind(body)
        .bind(scoped.org_id())
        .execute(scoped.pool())
        .await?;
        Ok(())
    }

    /// Everything waiting for this session, oldest first, claimed on the way out.
    ///
    /// Claimed in the same statement that reads it, so two deliverers racing
    /// for the same lead — a status change and a sweep, say — cannot both send
    /// one row. Ordered afterwards because `RETURNING` promises no order.
    pub async fn take_deliveries(
        &self,
        to: &SessionId,
    ) -> Result<Vec<(Option<SessionId>, String)>> {
        let scoped = self.scoped().await?;
        let rows = sqlx::query(
            "UPDATE deliveries SET delivered_at = now()
              WHERE to_session = $1 AND org_id = $2 AND delivered_at IS NULL
              RETURNING from_session, body, created_at",
        )
        .bind(to.as_str())
        .bind(scoped.org_id())
        .fetch_all(scoped.pool())
        .await?;
        let mut taken: Vec<(chrono::DateTime<chrono::Utc>, Option<SessionId>, String)> = rows
            .into_iter()
            .map(|r| {
                (
                    r.get("created_at"),
                    r.get::<Option<String>, _>("from_session")
                        .map(SessionId::from_stored),
                    r.get("body"),
                )
            })
            .collect();
        taken.sort_by_key(|t| t.0);
        Ok(taken
            .into_iter()
            .map(|(_, from, body)| (from, body))
            .collect())
    }

    /// Every repository a workspace has checked out, by **id**, in order.
    ///
    /// [`WorkspacePlace::repo`] is the first checkout's slug — a caption, for
    /// a row in a list — and anything resolving against a repository wants the
    /// id. A slug bound to a `repo_id` column matches nothing and says nothing
    /// about it, which is exactly what `include_repo_defaults` did for a second
    /// agent until this existed. A checkout whose repository has since been
    /// disconnected has no id and is not one defaults can be read for.
    pub async fn repo_ids_in(&self, workspace: &WorkspaceId) -> Result<Vec<RepoId>> {
        let scoped = self.scoped().await?;
        Ok(sqlx::query_scalar::<_, String>(
            "SELECT repo_id FROM workspace_repos \
              WHERE workspace_id = $1 AND org_id = $2 AND repo_id IS NOT NULL \
              ORDER BY position",
        )
        .bind(workspace.as_str())
        .bind(scoped.org_id())
        .fetch_all(scoped.pool())
        .await
        .context("reading a workspace's repositories")?
        .into_iter()
        .map(RepoId::from_stored)
        .collect())
    }

    /// One workspace they may work in, for starting another agent in it.
    ///
    /// Writer, not viewer: this is the read that precedes putting an agent into
    /// somebody's worktree, and being allowed to watch is not being allowed to
    /// join. Absent rather than refused when they may not, for the reason
    /// [`Db::session_of`] gives.
    pub async fn workspace_for(
        &self,
        owner: &str,
        id: &WorkspaceId,
    ) -> Result<Option<WorkspacePlace>> {
        let scoped = self.scoped().await?;
        let row = sqlx::query(&format!(
            "SELECT w.id, w.host_id, w.repo, w.branch, w.base, w.size, w.share,
                        w.forgotten_at, {project}
                   FROM workspaces w WHERE w.id = $1 AND w.org_id = $3 AND {visible}",
            project = visible_project_id(2, 3),
            visible = filed_where("w", 2, 3, Level::Writer)
        ))
        .bind(id.as_str())
        .bind(owner)
        .bind(scoped.org_id())
        .fetch_optional(scoped.pool())
        .await?;

        let Some(r) = row else { return Ok(None) };
        let size: String = r.get("size");
        let share: String = r.get("share");
        Ok(Some(WorkspacePlace {
            id: WorkspaceId::from_stored(r.get::<String, _>("id")),
            host_id: HostId::from_stored(r.get::<String, _>("host_id")),
            repo: r.get("repo"),
            branch: r.get("branch"),
            base: r.get("base"),
            size: serde_json::from_str(&format!("\"{size}\"")).context("decoding size")?,
            share: serde_json::from_str(&format!("\"{share}\"")).context("decoding share")?,
            // Null for a workspace in no project, and for one whose project
            // this person may not see. The two are one value here on purpose,
            // for the reason `session_from_row` gives: telling them apart is
            // telling them the project exists.
            project_id: r.try_get::<Option<String>, _>("project_id").ok().flatten(),
            forgotten: r
                .get::<Option<chrono::DateTime<chrono::Utc>>, _>("forgotten_at")
                .is_some(),
        }))
    }

    /// Another agent in a workspace that already exists.
    ///
    /// The place is not touched: its host, its repositories and its branch are
    /// what they were. This adds the work, which is a second `sessions` row
    /// naming the same `workspace_id` — the shape the schema has allowed since
    /// the two were split, and which nothing until now asked for.
    pub async fn insert_run(&self, run: NewRun<'_>) -> Result<()> {
        let NewRun {
            id,
            workspace_id,
            owner,
            title,
            prompt,
            agent,
            steps,
        } = run;
        let now = chrono::Utc::now();
        let scoped = self.scoped().await?;

        // A transaction for two statements, where there used to be one and no
        // transaction at all. The number is claimed from a row now rather than
        // from a sequence, and a row put back by a rollback is the difference
        // between "the counter is gapless" and "the counter is gapless unless
        // an insert fails" — see [`claim_session_number`].
        let mut tx = scoped.pool().begin().await?;
        let number = claim_session_number(scoped.org_id(), &mut *tx).await?;

        // The organisation comes out of the workspace this is joining, and the
        // `WHERE` is what makes that safe: a workspace in another
        // organisation matches nothing, no row is written, and the caller is
        // told below. Binding the organisation into the column instead would
        // have filed somebody else's workspace under this one.
        let placed = sqlx::query(
            "INSERT INTO sessions
               (id, user_id, workspace_id, org_id, title, prompt, agent, status,
                steps, created_at, updated_at, number)
             SELECT $1, $2, w.id, w.org_id, $4, $5, $6, 'Starting', $7, $8, $8, $9
               FROM workspaces w WHERE w.id = $3 AND w.org_id = $10",
        )
        .bind(id.as_str())
        .bind(owner)
        .bind(workspace_id.as_str())
        .bind(title)
        .bind(prompt)
        .bind(agent)
        .bind(serde_json::to_value(steps)?)
        .bind(now)
        .bind(number)
        .bind(scoped.org_id())
        .execute(&mut *tx)
        .await?;
        if placed.rows_affected() == 0 {
            // Says nothing about whose workspace it is, for the reason
            // `insert_session` gives: a refusal that confirms the row exists
            // is the disclosure `Db::session_of` refuses to make.
            //
            // Worded to match `insert_session`'s "no such machine here to
            // start work on", which is the same act — a row refused on the
            // way in for being outside this scope — rather than
            // `rename_session`'s "no longer here", which is about a row that
            // was found and has since gone. "No longer" would claim this
            // workspace once existed here, which is a thing this statement
            // cannot know and should not imply.
            anyhow::bail!("no such workspace here to start work in");
        }

        tx.commit().await?;
        Ok(())
    }

    pub async fn sessions(&self, owner: &str) -> Result<Vec<Session>> {
        self.sessions_page(owner, None, None).await
    }

    /// Newest first, optionally a page at a time.
    ///
    /// Ordered and paged by id rather than by a timestamp. A cursor needs a key
    /// that never moves, and `updated_at` changes under you — which makes a
    /// page skip rows or repeat them.
    ///
    /// Ids sort close enough to creation order to read as "newest first"; two
    /// made in the same millisecond may swap, which nobody can tell apart.
    pub async fn sessions_page(
        &self,
        owner: &str,
        limit: Option<u32>,
        before: Option<&str>,
    ) -> Result<Vec<Session>> {
        let scoped = self.scoped().await?;
        let rows = sqlx::query(
            format!(
                "SELECT {columns} FROM sessions s
                   JOIN workspaces w ON w.id = s.workspace_id
                  WHERE s.org_id = $4 AND w.org_id = $4 AND {visible}
                    AND ($1::text IS NULL OR s.id < $1)
                  ORDER BY s.id DESC
                  LIMIT $2",
                columns = session_columns(Some((3, 4))),
                visible = filed_where("w", 3, 4, Level::Viewer)
            )
            .as_str(),
        )
        .bind(before)
        // NULL is how Postgres spells "no limit".
        .bind(limit.map(i64::from))
        .bind(owner)
        .bind(scoped.org_id())
        .fetch_all(scoped.pool())
        .await?;

        self.with_checkouts(rows).await
    }

    /// The agents still running in a workspace, other than this one.
    ///
    /// Ending a workspace has to take them with it. A workspace holds any
    /// number of agents and only the first has the workspace's own id, so
    /// ending that one alone would leave the rest running against a directory
    /// that is about to be reclaimed — invisible, because nothing lists a
    /// session whose workspace has gone.
    ///
    /// **Every agent in it, not only the asker's.** A shared workspace holds
    /// runs belonging to several people, and they are all in the one worktree
    /// that is about to go. Ending only your own would leave a colleague's
    /// agent writing into a directory being deleted underneath it. What is
    /// checked is therefore the workspace — whoever may work here may end what
    /// is running here — rather than each row's owner.
    pub async fn live_runs_beside(
        &self,
        owner: &str,
        workspace_id: &WorkspaceId,
        excluding: &SessionId,
    ) -> Result<Vec<SessionId>> {
        let scoped = self.scoped().await?;
        let rows = sqlx::query(&format!(
            "SELECT s.id FROM sessions s
                   JOIN workspaces w ON w.id = s.workspace_id
                  WHERE s.org_id = $5 AND w.org_id = $5 AND {visible}
                    AND s.workspace_id = $2 AND s.id <> $3 AND s.status <> $4",
            visible = filed_where("w", 1, 5, Level::Writer)
        ))
        .bind(owner)
        .bind(workspace_id.as_str())
        .bind(excluding.as_str())
        .bind(format!("{:?}", SessionStatus::Ended))
        .bind(scoped.org_id())
        .fetch_all(scoped.pool())
        .await?;

        Ok(rows
            .into_iter()
            .map(|r| SessionId::from_stored(r.get::<String, _>("id")))
            .collect())
    }

    /// Every session of this person's that hasn't ended, for stopping them all
    /// at once. Never anybody else's — "end all" ends yours.
    pub async fn live_sessions(&self, owner: &str) -> Result<Vec<Session>> {
        let scoped = self.scoped().await?;
        let rows = sqlx::query(
            format!(
                "SELECT {columns} FROM sessions s
                   JOIN workspaces w ON w.id = s.workspace_id
                  WHERE s.user_id = $2 AND s.org_id = $3 AND w.org_id = $3
                    AND s.status != $1
                  ORDER BY s.id DESC",
                columns = session_columns(None)
            )
            .as_str(),
        )
        .bind(format!("{:?}", SessionStatus::Ended))
        .bind(owner)
        .bind(scoped.org_id())
        .fetch_all(scoped.pool())
        .await?;

        self.with_checkouts(rows).await
    }

    /// One session, if they may *see* it.
    ///
    /// Theirs, or filed in a directory somebody granted them at least a look
    /// in. Absent rather than refused when it is neither: a 403 and a 404
    /// differ only in confirming that the session exists, which is itself
    /// something the asker was not meant to learn.
    ///
    /// **Reads only.** A viewer may watch a session and read its conversation;
    /// they may not end it, rename it, send it a turn, or open a terminal in it.
    /// Anything that changes something asks [`Db::session_to_work_in`], and the
    /// two are separate methods rather than a level argument so that a handler
    /// naming the wrong one reads wrongly at the call site.
    pub async fn session_of(&self, owner: &str, id: &SessionId) -> Result<Option<Session>> {
        self.one_session(owner, id, Level::Viewer).await
    }

    /// One session, if they may *work in* it.
    ///
    /// Writer, and the difference from [`Db::session_of`] is the whole of what a
    /// viewer grant means. A viewer who could end a session, rename it, drive
    /// its terminal or send it a turn would be a writer with a misleading label
    /// — and the level a directory was shared at is the only promise this
    /// system makes.
    ///
    /// **Speaking is working.** This was once two methods: `session_to_speak_in`
    /// added `s.user_id = $owner`, so a colleague with writer could open a
    /// terminal in the workspace and not type into the agent sitting in it.
    /// Two people on one conversation is what that filter cost, and the thing
    /// it was protecting — "you are about to spend somebody's subscription and
    /// commit under their name" — is already what a writer grant on a personal
    /// workspace says out loud. `docs/multiplayer.md` has the whole of it, and
    /// `docs/permissions.md` §6 is where the rule now reads.
    ///
    /// **Still no administrator bypass**, because there was never a branch for
    /// one: `access::filed_where` has four routes and `role = 'admin'` is in
    /// none of them, and an `extra_perms` exception can never be `admin`. An
    /// organisation administrator reaches somebody's personal root only by
    /// being named on it, same as anybody.
    ///
    /// Absent rather than refused, for the same reason as `session_of`: what
    /// somebody may not touch, they are not told is there. A viewer asking to
    /// delete gets the same 404 as a stranger.
    pub async fn session_to_work_in(&self, owner: &str, id: &SessionId) -> Result<Option<Session>> {
        self.one_session(owner, id, Level::Writer).await
    }

    async fn one_session(
        &self,
        owner: &str,
        id: &SessionId,
        at_least: Level,
    ) -> Result<Option<Session>> {
        let scoped = self.scoped().await?;
        let row = sqlx::query(
            format!(
                "SELECT {columns} FROM sessions s
                   JOIN workspaces w ON w.id = s.workspace_id
                  WHERE s.id = $1 AND s.org_id = $3 AND w.org_id = $3
                    AND {visible}",
                columns = session_columns(Some((2, 3))),
                visible = filed_where("w", 2, 3, at_least)
            )
            .as_str(),
        )
        .bind(id.as_str())
        .bind(owner)
        .bind(scoped.org_id())
        .fetch_optional(scoped.pool())
        .await?;
        let Some(row) = row else { return Ok(None) };
        Ok(self.with_checkouts(vec![row]).await?.pop())
    }

    /// One session, whoever it belongs to.
    ///
    /// For the parts of the control plane that act on their own — a worker
    /// reconnecting, a clean-up sweep — where there is no request and so
    /// nobody to check against. Never reachable from an API handler: those use
    /// [`Db::session_of`].
    pub async fn session(&self, id: &SessionId) -> Result<Option<Session>> {
        let scoped = self.scoped().await?;
        let row = sqlx::query(
            format!(
                "SELECT {columns} FROM sessions s
                   JOIN workspaces w ON w.id = s.workspace_id
                  WHERE s.id = $1 AND s.org_id = $2 AND w.org_id = $2",
                columns = session_columns(None)
            )
            .as_str(),
        )
        .bind(id.as_str())
        .bind(scoped.org_id())
        .fetch_optional(scoped.pool())
        .await?;
        let Some(row) = row else { return Ok(None) };
        Ok(self.with_checkouts(vec![row]).await?.pop())
    }

    /// Fill in what each of these sessions has checked out.
    ///
    /// One query for the lot rather than one per session: the dashboard asks
    /// for every session there is, and a list that costs a round trip per row
    /// is a list that gets slower the more you use Firetower.
    async fn with_checkouts(&self, rows: Vec<sqlx::postgres::PgRow>) -> Result<Vec<Session>> {
        let mut sessions: Vec<Session> = rows
            .into_iter()
            .map(session_from_row)
            .collect::<Result<_>>()?;

        let ids: Vec<String> = sessions.iter().map(|s| s.id.as_str().to_string()).collect();
        if ids.is_empty() {
            return Ok(sessions);
        }

        let scoped = self.scoped().await?;
        let rows = sqlx::query(
            "SELECT s.id AS session_id, r.repo_id, r.slug, r.base, r.branch,
                    r.path, r.trouble, r.pull_request, r.pull_state
               FROM workspace_repos r
               JOIN sessions s ON s.workspace_id = r.workspace_id
              WHERE s.id = ANY($1) AND s.org_id = $2 AND r.org_id = $2
              ORDER BY s.id, r.position",
        )
        .bind(&ids)
        .bind(scoped.org_id())
        .fetch_all(scoped.pool())
        .await?;

        let mut by_session: std::collections::HashMap<String, Vec<Checkout>> =
            std::collections::HashMap::new();
        for r in rows {
            by_session
                .entry(r.get::<String, _>("session_id"))
                .or_default()
                .push(Checkout {
                    repo_id: r
                        .get::<Option<String>, _>("repo_id")
                        .map(RepoId::from_stored),
                    slug: r.get("slug"),
                    base: r.get("base"),
                    branch: r.get("branch"),
                    path: r.get("path"),
                    trouble: r.get("trouble"),
                    pull_request: r.get("pull_request"),
                    pull_state: Self::read_pull_state(r.get("pull_state")),
                });
        }

        for session in &mut sessions {
            session.checkouts = by_session.remove(session.id.as_str()).unwrap_or_default();
        }
        Ok(sessions)
    }

    /// Write down what a session is checking out, replacing whatever was there.
    pub async fn record_checkouts(&self, id: &SessionId, checkouts: &[Checkout]) -> Result<()> {
        let scoped = self.scoped().await?;
        let mut tx = scoped.pool().begin().await?;
        sqlx::query(
            "DELETE FROM workspace_repos
             WHERE workspace_id = (SELECT workspace_id FROM sessions WHERE id = $1 AND org_id = $2)
               AND org_id = $2",
        )
        .bind(id.as_str())
        .bind(scoped.org_id())
        .execute(&mut *tx)
        .await?;

        for (position, c) in checkouts.iter().enumerate() {
            // A checkout belongs to the place it is checked out in, so its
            // organisation is read from the workspace rather than bound —
            // there is then no value to get wrong. A workspace outside this
            // scope selects no row and writes nothing.
            sqlx::query(
                "INSERT INTO workspace_repos
                   (workspace_id, org_id, position, repo_id, slug, base, branch, path,
                    trouble, pull_request)
                 SELECT w.id, w.org_id, $2, $3, $4, $5, $6, $7, $8, $9
                   FROM sessions s JOIN workspaces w ON w.id = s.workspace_id
                  WHERE s.id = $1 AND s.org_id = $10 AND w.org_id = $10",
            )
            .bind(id.as_str())
            .bind(position as i32)
            .bind(c.repo_id.as_ref().map(|r| r.as_str()))
            .bind(&c.slug)
            .bind(&c.base)
            .bind(&c.branch)
            .bind(&c.path)
            .bind(c.trouble.as_deref())
            .bind(c.pull_request.as_deref())
            .bind(scoped.org_id())
            .execute(&mut *tx)
            .await?;
        }

        tx.commit().await?;
        Ok(())
    }

    /// Add one to a session that is already running.
    ///
    /// In one transaction, because the row and the caption below have to agree:
    /// a checkout that landed while the caption stayed empty is the stranded
    /// state this function exists to avoid, and two separate writes are how you
    /// get one.
    pub async fn add_checkout(&self, id: &SessionId, c: &Checkout) -> Result<()> {
        let scoped = self.scoped().await?;
        let mut tx = scoped.pool().begin().await?;

        // `position` is an INT4, so `MAX(position) + 1` is one too. Reading it
        // as an i64 made sqlx refuse the row, which is what adding a repository
        // to a running session did instead of working.
        let next: i32 = sqlx::query_scalar(
            "SELECT COALESCE(MAX(position) + 1, 0) FROM workspace_repos
              WHERE workspace_id = (SELECT workspace_id FROM sessions WHERE id = $1 AND org_id = $2)
                AND org_id = $2",
        )
        .bind(id.as_str())
        .bind(scoped.org_id())
        .fetch_one(&mut *tx)
        .await?;

        sqlx::query(
            "INSERT INTO workspace_repos
               (workspace_id, org_id, position, repo_id, slug, base, branch, path,
                trouble, pull_request)
             SELECT w.id, w.org_id, $2, $3, $4, $5, $6, $7, $8, $9
               FROM sessions s JOIN workspaces w ON w.id = s.workspace_id
              WHERE s.id = $1 AND s.org_id = $10 AND w.org_id = $10",
        )
        .bind(id.as_str())
        .bind(next)
        .bind(c.repo_id.as_ref().map(|r| r.as_str()))
        .bind(&c.slug)
        .bind(&c.base)
        .bind(&c.branch)
        .bind(&c.path)
        .bind(c.trouble.as_deref())
        .bind(c.pull_request.as_deref())
        .bind(scoped.org_id())
        .execute(&mut *tx)
        .await?;

        // **The caption, when this is the first thing checked out here.**
        //
        // A bare agent is a workspace with all three of these null, and they
        // are what `Session::repo`, `::branch` and `::base` are read from — so
        // leaving them null after a repository arrives is not merely a cosmetic
        // miss. `run_action` refuses to commit or push while `repo` is none,
        // and the credential for the remote is looked up from it, so the agent
        // would check out a repository, change it, and have no way to send the
        // work anywhere. The rail files it under "no repository" for the same
        // reason.
        //
        // `repo IS NULL` rather than `position = 0`: what matters is that the
        // caption is unset, and a workspace that already names a repository
        // must keep naming its *first* one when a second is added beside it.
        sqlx::query(
            "UPDATE workspaces SET repo = $1, branch = $2, base = $3, updated_at = now()
              WHERE id = (SELECT workspace_id FROM sessions WHERE id = $4 AND org_id = $5)
                AND org_id = $5
                AND repo IS NULL",
        )
        .bind(&c.slug)
        .bind(&c.branch)
        .bind(&c.base)
        .bind(id.as_str())
        .bind(scoped.org_id())
        .execute(&mut *tx)
        .await?;

        tx.commit().await?;
        Ok(())
    }

    /// Write down where a session's branches moved to.
    ///
    /// The branch is cut from the first line of a prompt, before anybody has
    /// said what the work is; the agent's first turn says, and
    /// `delegate::rename_workspace` moves the branch to match. What is on disk
    /// is the authority, so this is called with what the worker reported back
    /// rather than with what was asked for — and only for the checkouts that
    /// actually moved.
    ///
    /// Per checkout, because git numbers a name it finds taken and may have
    /// numbered differently in each repository. The session's own branch — the
    /// one a caption shows — is the first checkout's, which is the same rule
    /// `Db::record_event` applies to a worktree that was just cut.
    ///
    /// One transaction: a caption naming a branch no checkout is on is the
    /// disagreement this is here to avoid.
    pub async fn rename_branches(&self, id: &SessionId, moved: &[(String, String)]) -> Result<()> {
        if moved.is_empty() {
            return Ok(());
        }
        let scoped = self.scoped().await?;
        let mut tx = scoped.pool().begin().await?;
        let now = chrono::Utc::now();

        for (path, branch) in moved {
            sqlx::query(
                "UPDATE workspace_repos SET branch = $1
                  WHERE workspace_id = (SELECT workspace_id FROM sessions WHERE id = $2 AND org_id = $4)
                    AND org_id = $4
                    AND path = $3",
            )
            .bind(branch)
            .bind(id.as_str())
            .bind(path)
            .bind(scoped.org_id())
            .execute(&mut *tx)
            .await?;

            // The caption follows position zero and nothing else. A second
            // repository that moved is written above and stops there.
            let first = sqlx::query_scalar::<_, i32>(
                "SELECT position FROM workspace_repos
                  WHERE workspace_id = (SELECT workspace_id FROM sessions WHERE id = $1 AND org_id = $3)
                    AND org_id = $3
                    AND path = $2",
            )
            .bind(id.as_str())
            .bind(path)
            .bind(scoped.org_id())
            .fetch_optional(&mut *tx)
            .await?
            .is_some_and(|position| position == 0);

            if first {
                sqlx::query(
                    "UPDATE workspaces SET branch = $1, updated_at = $2
                      WHERE id = (SELECT workspace_id FROM sessions WHERE id = $3 AND org_id = $4)
                        AND org_id = $4",
                )
                .bind(branch)
                .bind(now)
                .bind(id.as_str())
                .bind(scoped.org_id())
                .execute(&mut *tx)
                .await?;
            }
        }

        tx.commit().await?;
        Ok(())
    }

    /// Remember where one checkout's pull request went.
    pub async fn set_checkout_pull_request(
        &self,
        id: &SessionId,
        path: &str,
        url: &str,
    ) -> Result<()> {
        let scoped = self.scoped().await?;
        sqlx::query(
            // **And forget what became of the last one.** This is only ever
            // called having just opened a request, so whatever `pull_state`
            // held describes a different request — leaving a `merged` behind
            // would mark the new one merged the moment it was created, and it
            // would stay that way until the poller next ran.
            "UPDATE workspace_repos SET pull_request = $1, pull_state = NULL
              WHERE workspace_id = (SELECT workspace_id FROM sessions WHERE id = $2 AND org_id = $4)
                AND org_id = $4
                AND path = $3",
        )
        .bind(url)
        .bind(id.as_str())
        .bind(path)
        .bind(scoped.org_id())
        .execute(scoped.pool())
        .await?;
        Ok(())
    }

    /// Remember what became of a request, and when we last asked.
    ///
    /// The time is kept as well as the answer so the asking can be throttled:
    /// this is a call to somebody else's API on a screen that refreshes.
    pub async fn set_checkout_pull_state(
        &self,
        workspace: &WorkspaceId,
        path: &str,
        state: crate::oauth::PullState,
    ) -> Result<()> {
        let scoped = self.scoped().await?;
        sqlx::query(
            "UPDATE workspace_repos SET pull_state = $1, pull_checked_at = now()
              WHERE workspace_id = $2 AND org_id = $4 AND path = $3",
        )
        .bind(serde_json::to_string(&state)?.trim_matches('"'))
        .bind(workspace.as_str())
        .bind(path)
        .bind(scoped.org_id())
        .execute(scoped.pool())
        .await?;
        Ok(())
    }

    /// Every request in a workspace worth asking about, and how stale each is.
    ///
    /// Only the ones that have an address and are not already finished: merged
    /// and closed do not change back, so asking again is a call spent on an
    /// answer that cannot differ.
    pub async fn pull_requests_to_check(
        &self,
        workspace: &WorkspaceId,
    ) -> Result<Vec<(String, String, Option<chrono::DateTime<chrono::Utc>>)>> {
        let scoped = self.scoped().await?;
        let rows = sqlx::query(
            "SELECT path, pull_request, pull_checked_at FROM workspace_repos
              WHERE workspace_id = $1
                AND org_id = $2
                AND pull_request IS NOT NULL
                AND (pull_state IS NULL OR pull_state = 'open')",
        )
        .bind(workspace.as_str())
        .bind(scoped.org_id())
        .fetch_all(scoped.pool())
        .await?;

        Ok(rows
            .into_iter()
            .map(|r| {
                (
                    r.get::<String, _>("path"),
                    r.get::<String, _>("pull_request"),
                    r.get("pull_checked_at"),
                )
            })
            .collect())
    }

    /// The stored word for what became of a request, back into the type.
    ///
    /// Anything unrecognised reads as "nobody has asked", which is what an older
    /// row says and the honest answer for a word a later version wrote.
    fn read_pull_state(stored: Option<String>) -> Option<ft_core::session::PullState> {
        serde_json::from_str(&format!("\"{}\"", stored?)).ok()
    }

    // ── events ─────────────────────────────────────────────────────────

    /// Record an event from a worker and advance that worker's cursor.
    ///
    /// Replays are expected — a worker resends anything we might have missed —
    /// so a duplicate is ignored rather than treated as an error.
    ///
    /// The id of the row written, or `None` for a replay we already had. That
    /// answer is what the caller broadcasts as the event's `seq`, and it is why
    /// it is returned rather than assumed: the fan-out used to forward the
    /// *worker's* number, which lives in a different space from the one the
    /// replay endpoint reads, so a client resuming from a live frame asked for
    /// the wrong place in the log. `None` also stops a replay being announced
    /// twice.
    ///
    /// **Deliberately not given a [`Db::host_write_landed`] guard, and this
    /// is where that decision is written down.** It was one of the four the
    /// review named after 0.97.4, and it is the one that needs nothing:
    ///
    ///   * *Zero rows is ordinary here.* `None` is a replay, and a worker
    ///     resends anything we might have missed on every single reconnect.
    ///     A guard on it would fire constantly, and a guard that fires on
    ///     normal operation is one somebody deletes — taking the case it was
    ///     written for with it.
    ///   * *The wrong organisation is already refused, one layer down.*
    ///     [`Db::write_event`] derives `org_id` with a `COALESCE` over the
    ///     host and the session, both read through the policy, so a handle
    ///     keyed elsewhere resolves null — and the `org_isolation` policy
    ///     declares no separate `WITH CHECK`, so Postgres applies its
    ///     `USING` clause to the new row and refuses it. Not silence: an
    ///     error, with the table named, before anything is broadcast.
    ///
    /// `an_event_recorded_in_the_wrong_organisation_cannot_be_written_at_all`
    /// is what holds the second claim, and
    /// `an_event_the_organisation_already_has_is_a_quiet_replay` the first.
    /// If the derivation is ever replaced by an organisation passed in, the
    /// first of those goes red and this note stops being true.
    pub async fn record_event(
        &self,
        host_id: &HostId,
        seq: i64,
        session_id: &SessionId,
        kind: &EventKind,
        at: chrono::DateTime<chrono::Utc>,
    ) -> Result<Option<i64>> {
        self.write_event(Some((host_id, seq)), session_id, kind, at)
            .await
    }

    /// Record an event the control plane raised itself.
    ///
    /// Same log, same side effects, same broadcast — the only difference is
    /// that there is no worker behind it, so no host and no host cursor. See the
    /// `local_events` migration for why that is a null rather than a borrowed
    /// number.
    pub async fn record_local_event(
        &self,
        session_id: &SessionId,
        kind: &EventKind,
        at: chrono::DateTime<chrono::Utc>,
    ) -> Result<Option<i64>> {
        self.write_event(None, session_id, kind, at).await
    }

    /// The one body behind both, so a locally raised event cannot drift from a
    /// worker's in what it does to the rest of the tables.
    async fn write_event(
        &self,
        from: Option<(&HostId, i64)>,
        session_id: &SessionId,
        kind: &EventKind,
        at: chrono::DateTime<chrono::Utc>,
    ) -> Result<Option<i64>> {
        let scoped = self.scoped().await?;
        let mut tx = scoped.pool().begin().await?;

        // `ON CONFLICT` names the worker's pair, which is the only thing that
        // can collide. A local event has no host, and NULLs are distinct, so it
        // never matches and always writes.
        // `org_id` is derived here rather than passed in, because the two
        // callers that reach this have different things to hand and neither
        // has the organisation: a worker's event arrives with a host, a local
        // one with only a session.
        //
        // The host first, which is one hop and the common case. A local event
        // has no host at all — `from` is `None` — so it falls through to the
        // session's owner.
        //
        // **The second arm cannot come back empty, and since C2 release 2 it
        // is not allowed to.** It used to be fine for it to: the column was
        // nullable, a row that resolved nothing was written unscoped and the
        // backfill picked it up later. Release 2 made it `not null`, so a
        // `COALESCE` returning null now fails the insert.
        //
        // That is safe because the chain is `not null` end to end —
        // `events.session_id` to `sessions`, and `sessions.org_id` has been
        // `not null` since `20261204120000_sessions_org.sql` — and the
        // foreign key means the session this row names exists.
        // `backfill::tests::an_organisation_is_always_reachable_from_a_row`
        // asserts every link of it against the live catalogue, and is the
        // test that fails if somebody makes one of them optional.
        //
        // **One hop, not two, since M3.** It went `sessions` to `users` to
        // `users.org_id`, which is the organisation the owner's *account*
        // was created in — not the one the session is in. With one
        // organisation those are the same value; with two they are not, and
        // an event filed under the owner's old organisation is a row in the
        // wrong tenant. `sessions.org_id` is the session's own.
        //
        // A deleted host still resolves: that is what the fall-through is
        // for, and it is why the host arm is a `COALESCE` and not the only
        // answer.
        let written: Option<i64> = sqlx::query_scalar(
            "INSERT INTO events (host_id, seq, session_id, payload, created_at, org_id)
             VALUES ($1, $2, $3, $4, $5, COALESCE(
                 (SELECT h.org_id FROM hosts h WHERE h.id = $1),
                 (SELECT s.org_id FROM sessions s WHERE s.id = $3)
             ))
             ON CONFLICT (host_id, seq) DO NOTHING
             RETURNING id",
        )
        .bind(from.map(|(host, _)| host.as_str()))
        .bind(from.map(|(_, seq)| seq))
        .bind(session_id.as_str())
        .bind(serde_json::to_value(kind)?)
        .bind(at)
        .fetch_optional(&mut *tx)
        .await?;

        // Nothing was written, so none of the side effects below should run: a
        // replayed `StatusChanged` would put an old status back over a newer
        // one. The cursor still has to move, though — it is what a worker is
        // told to resume from, and leaving it behind the log it already holds
        // would have it replay the same stretch on every reconnect, forever.
        let Some(id) = written else {
            if let Some((host_id, seq)) = from {
                advance(tx.tx(), host_id, seq).await?;
            }
            tx.commit().await?;
            return Ok(None);
        };

        // The worker may have had to disambiguate the branch name, so the
        // authoritative value arrives with the event rather than being what we
        // asked for.
        if let EventKind::WorktreeAdded { branch, repo, .. } = kind {
            // Which checkout, when the worker says. Git may have numbered the
            // name differently in each repository, so the correction belongs to
            // one row rather than to the session.
            if let Some(slug) = repo {
                sqlx::query(
                    "UPDATE workspace_repos SET branch = $1
                      WHERE workspace_id = (SELECT workspace_id FROM sessions WHERE id = $2 AND org_id = $4)
                        AND org_id = $4
                        AND slug = $3",
                )
                .bind(branch)
                .bind(session_id.as_str())
                .bind(slug)
                .bind(scoped.org_id())
                .execute(&mut *tx)
                .await?;
            }

            // The session's own branch is the first checkout's, and is what a
            // caption shows. Left alone for any other checkout.
            let first = match repo {
                // `position` is an INT4. Reading it as an i64 made sqlx refuse
                // the row at runtime, which failed this whole transaction —
                // so every WorktreeAdded from a session that names its
                // repository was rolled back and lost, and the branch the
                // worker actually created never reached the database.
                Some(slug) => sqlx::query_scalar::<_, i32>(
                    "SELECT position FROM workspace_repos
                      WHERE workspace_id = (SELECT workspace_id FROM sessions WHERE id = $1 AND org_id = $3)
                        AND org_id = $3
                        AND slug = $2",
                )
                .bind(session_id.as_str())
                .bind(slug)
                .bind(scoped.org_id())
                .fetch_optional(&mut *tx)
                .await?
                .is_some_and(|position| position == 0),
                None => true,
            };

            if first {
                sqlx::query(
                    "UPDATE workspaces SET branch = $1, updated_at = $2
                      WHERE id = (SELECT workspace_id FROM sessions WHERE id = $3 AND org_id = $4)
                        AND org_id = $4",
                )
                .bind(branch)
                .bind(at)
                .bind(session_id.as_str())
                .bind(scoped.org_id())
                .execute(&mut *tx)
                .await?;
            }
        }

        if let EventKind::StatusChanged { status, note } = kind {
            // The note is replaced every time, including with nothing. A
            // question that has been answered should not still be on the card
            // after the agent went back to work.
            // Not for a session you removed while its host was away. The
            // worker knows nothing about that and will happily report it as
            // working; applying that here would put a ghost back on the inbox.
            // `status <> 'Ended'` because nothing escapes the terminal state —
            // `SessionStatus::can_transition_to` answers `(Ended, _) => false`
            // and this is where that is held. It used to live only on the
            // direct write, so an event could put a finished session back to
            // work and disagree with the model; now both paths run through
            // here, so it is enforced in one place for both.
            sqlx::query(
                "UPDATE sessions SET status = $1, note = $2, updated_at = $3
                  WHERE id = $4
                    AND org_id = $5
                    AND status <> 'Ended'
                    AND workspace_id IN (SELECT id FROM workspaces
                                          WHERE forgotten_at IS NULL AND org_id = $5)",
            )
            .bind(serde_json::to_string(status)?.trim_matches('"'))
            .bind(note.as_deref())
            .bind(at)
            .bind(session_id.as_str())
            .bind(scoped.org_id())
            .execute(&mut *tx)
            .await?;
        }

        // Only a worker has a cursor to advance. A local event is not something
        // any host has to catch up on.
        if let Some((host_id, seq)) = from {
            advance(tx.tx(), host_id, seq).await?;
        }

        tx.commit().await?;
        Ok(Some(id))
    }

    /// Keep one line a structured agent printed.
    ///
    /// Idempotent because a worker replays from a cursor after a reconnect, so
    /// the same line arriving twice is ordinary. Its own numbering is the key,
    /// not an identity of ours: both ends have to agree on what has been seen.
    /// Keep a line, and say whether it was new.
    ///
    /// `false` means we already had it, which is the only signal anything has
    /// that a line arrived twice — two forwarders on one session store one row
    /// and would otherwise announce it twice, which reaches a browser as every
    /// word written twice.
    ///
    /// **`false` means that and nothing else.** A session this handle cannot
    /// see is an error now rather than a third thing wearing the same answer;
    /// the statement below says why, and
    /// `a_line_written_into_the_organisation_next_door_is_not_mistaken_for_a_replay`
    /// holds it apart from
    /// `a_line_the_organisation_already_has_is_still_a_quiet_replay`.
    pub async fn record_agent_line(
        &self,
        session_id: &SessionId,
        line_no: i64,
        line: &str,
    ) -> Result<bool> {
        // **`SELECT`, not `VALUES`, and that is the whole of the fix.** The
        // organisation used to be derived from the session named — so a caller
        // handing this another tenant's session id wrote a correctly-filed row
        // into that tenant's transcript, which the conversation replays as the
        // agent's own words. The `Scoped` was taken and then not used. Now the
        // row comes from a `sessions` row that has to be this organisation's,
        // the way `set_agent_mode` has always done it, and a session next door
        // matches nothing and writes nothing.
        //
        // `s.org_id` rather than the old hop through `users`: it is one join
        // fewer and `sessions.org_id` has been `NOT NULL` since the migration
        // that added it (`20261204120000_sessions_org.sql`).
        //
        // **Two different zeroes, which used to be one.** `rows_affected()
        // == 0` meant either *we already had this line* — ordinary, and what
        // `false` is for — or *that session is not this organisation's*,
        // which is the defect `host_write_landed` was written for arriving
        // in a table where the obvious guard would have cried wolf on every
        // reconnect in the product. The frame loop reads `false` and logs
        // `a line arrived twice` at debug, so a supervisor keyed to the
        // wrong organisation dropped every word an agent said and left that
        // line as the only trace.
        //
        // So the statement answers both questions at once. `mine` is the
        // session this organisation can see; `written` is what the insert
        // did with it. `matched = 0` is the hidden row and is loud below;
        // `matched = 1, stored = 0` is the replay and stays quiet.
        let scoped = self.scoped().await?;
        let (matched, stored): (i64, i64) = sqlx::query_as(
            "WITH mine AS (
                 SELECT s.id, s.org_id FROM sessions s
                  WHERE s.id = $1 AND s.org_id = $4
             ), written AS (
                 INSERT INTO agent_lines (session_id, line_no, line, org_id)
                 SELECT mine.id, $2, $3, mine.org_id FROM mine
                 ON CONFLICT (session_id, line_no) DO NOTHING
                 RETURNING 1
             )
             SELECT (SELECT count(*) FROM mine), (SELECT count(*) FROM written)",
        )
        .bind(session_id.as_str())
        .bind(line_no)
        .bind(line)
        .bind(scoped.org_id())
        .fetch_one(scoped.pool())
        .await?;

        // [`Db::host_write_landed`]'s sentence, keyed by a session instead of
        // a machine, and naming the organisation the statement acted in for
        // the same reason: without it "no such session" reads as one somebody
        // removed and sends an operator to look at the wrong thing. An
        // operator's line, in a log or a frame loop, reaching no interface.
        if matched == 0 {
            let acting = self
                .org()
                .await
                .unwrap_or_else(|_| "an organisation it could not resolve".to_string());
            anyhow::bail!(
                "keeping a line of session {session_id} found no such session, \
                 acting in {acting}. Either the session has been removed, or \
                 this handle is keyed to an organisation the session is not in \
                 and row-level security is hiding its row"
            )
        }
        Ok(stored > 0)
    }

    /// Keep the plan an agent set through `firetower:plan`.
    ///
    /// Restated whole each time, like a todo list, so this replaces rather than
    /// merges — there is no "half a plan".
    pub async fn set_session_plan(
        &self,
        session_id: &SessionId,
        plan: &[ft_core::turn::PlanStep],
    ) -> Result<()> {
        let scoped = self.scoped().await?;
        sqlx::query(
            "UPDATE sessions SET plan = $1, updated_at = now()
              WHERE id = $2 AND org_id = $3",
        )
        .bind(serde_json::to_value(plan)?)
        .bind(session_id.as_str())
        .bind(scoped.org_id())
        .execute(scoped.pool())
        .await
        .context("storing a session's plan")?;
        Ok(())
    }

    /// Remember where a session's pull request is.
    ///
    /// Written once it exists, so a screen can tell "pushed" from "already
    /// open" without asking GitHub every time somebody looks.
    pub async fn record_pull_request(&self, session_id: &SessionId, url: &str) -> Result<()> {
        let scoped = self.scoped().await?;
        sqlx::query(
            "UPDATE workspaces SET pull_request = $1, updated_at = now()
              WHERE id = (SELECT workspace_id FROM sessions WHERE id = $2 AND org_id = $3)
                AND org_id = $3",
        )
        .bind(url)
        .bind(session_id.as_str())
        .bind(scoped.org_id())
        .execute(scoped.pool())
        .await?;
        Ok(())
    }

    /// Keep what the agent proposed calling its work.
    ///
    /// Replaced whenever a newer one arrives: a session that carried on working
    /// has a newer answer, and the older one describes a diff that no longer
    /// exists.
    pub async fn record_proposal(
        &self,
        session_id: &SessionId,
        title: &str,
        body: &str,
    ) -> Result<()> {
        let scoped = self.scoped().await?;
        sqlx::query(
            "UPDATE sessions SET proposed_title = $1, proposed_body = $2, updated_at = now()
              WHERE id = $3 AND org_id = $4",
        )
        .bind(title)
        .bind(body)
        .bind(session_id.as_str())
        .bind(scoped.org_id())
        .execute(scoped.pool())
        .await?;
        Ok(())
    }

    /// What this session is currently reported as doing.
    ///
    /// Read before writing, so a notification can be sent on the *change* into
    /// needing somebody rather than every time we are reminded that it does.
    /// Without it, a reconnect re-announces every waiting session and somebody
    /// with four of them gets four notifications for things they already knew.
    pub async fn session_status(&self, session_id: &SessionId) -> Result<Option<SessionStatus>> {
        let scoped = self.scoped().await?;
        let stored: Option<String> =
            sqlx::query_scalar("SELECT status FROM sessions WHERE id = $1 AND org_id = $2")
                .bind(session_id.as_str())
                .bind(scoped.org_id())
                .fetch_optional(scoped.pool())
                .await?;
        Ok(stored.and_then(|s| serde_json::from_str(&format!("\"{s}\"")).ok()))
    }

    /// Which agent a session runs, and what it was first asked to do.
    ///
    /// Read when a session's first line arrives, because reading its lines
    /// means knowing whose protocol they are — and for the agents that need a
    /// handshake before a prompt can be sent, the prompt has to be to hand
    /// when the handshake finishes.
    pub async fn session_agent(&self, session_id: &SessionId) -> Result<Option<(Agent, String)>> {
        let scoped = self.scoped().await?;
        let row: Option<(String, String)> =
            sqlx::query_as("SELECT agent, prompt FROM sessions WHERE id = $1 AND org_id = $2")
                .bind(session_id.as_str())
                .bind(scoped.org_id())
                .fetch_optional(scoped.pool())
                .await?;

        Ok(row.and_then(|(agent, prompt)| {
            serde_json::from_str::<Agent>(&format!("\"{agent}\""))
                .ok()
                .map(|agent| (agent, prompt))
        }))
    }

    /// Write down a choice somebody made about a session.
    ///
    /// Only for the settings nothing can be *told* — Codex takes its model,
    /// effort, approval policy and fence as parameters on every turn, so the
    /// choice has to be held and put on the next one. Held in the reader, it
    /// lasted exactly as long as the agent process did: the reader is thrown
    /// away when that ends, and the rebuilt one carried the defaults while the
    /// picker went on showing what had been asked for.
    ///
    /// Claude Code is not written down here, and must not be. It is sent the
    /// change, it answers with what it is now running, and that answer is what
    /// the picker shows — a second record of the same thing could only disagree
    /// with it.
    pub async fn remember_control(
        &self,
        session_id: &SessionId,
        kind: ft_core::controls::ControlKind,
        value: &str,
    ) -> Result<()> {
        let scoped = self.scoped().await?;
        // The organisation is read out of the session this is a choice about,
        // and the `WHERE` refuses a session outside this scope — the same
        // shape every other write keyed by a session takes here.
        sqlx::query(
            "INSERT INTO session_controls (session_id, kind, value, org_id) \
             SELECT s.id, $2, $3, s.org_id FROM sessions s \
              WHERE s.id = $1 AND s.org_id = $4 \
             ON CONFLICT (session_id, kind) DO UPDATE SET value = $3, chosen_at = now()",
        )
        .bind(session_id.as_str())
        .bind(control_kind(kind))
        .bind(value)
        .bind(scoped.org_id())
        .execute(scoped.pool())
        .await?;
        Ok(())
    }

    /// Remember what somebody chose about an agent, for their next session.
    ///
    /// Per person and per agent. The rule is that a session opens on the
    /// settings you were last working with, whichever session that was —
    /// otherwise every new one starts on a default you have already rejected
    /// once and have to correct again.
    ///
    /// Unlike [`Db::remember_control`], this is kept for *every* agent. The
    /// invariant that Claude Code is never written down is about what a session
    /// is **running** — it answers that itself, and a second record could only
    /// disagree. What somebody prefers is a different fact, it is about the
    /// person rather than the session, and nothing else holds it.
    pub async fn prefer_control(
        &self,
        user_id: &str,
        agent: ft_core::Agent,
        kind: ft_core::controls::ControlKind,
        value: &str,
    ) -> Result<()> {
        let scoped = self.scoped().await?;
        sqlx::query(
            "INSERT INTO agent_control_preferences (user_id, org_id, agent, kind, value) \
             SELECT u.id, $5, $2, $3, $4 FROM users u \
              WHERE u.id = $1 \
                AND EXISTS (SELECT 1 FROM memberships m \
                             WHERE m.user_id = u.id AND m.org_id = $5) \
             ON CONFLICT (user_id, agent, kind) DO UPDATE SET value = $4, chosen_at = now()",
        )
        .bind(user_id)
        .bind(format!("{agent:?}"))
        .bind(control_kind(kind))
        .bind(value)
        .bind(scoped.org_id())
        .execute(scoped.pool())
        .await?;
        Ok(())
    }

    /// What this person last chose about this agent.
    ///
    /// A kind this build no longer offers is skipped, for the same reason
    /// [`Db::chosen_controls`] skips one.
    pub async fn preferred_controls(
        &self,
        user_id: &str,
        agent: ft_core::Agent,
    ) -> Result<Vec<(ft_core::controls::ControlKind, String)>> {
        let scoped = self.scoped().await?;
        let rows: Vec<(String, String)> = sqlx::query_as(
            "SELECT kind, value FROM agent_control_preferences \
              WHERE user_id = $1 AND agent = $2 AND org_id = $3",
        )
        .bind(user_id)
        .bind(format!("{agent:?}"))
        .bind(scoped.org_id())
        .fetch_all(scoped.pool())
        .await?;
        Ok(rows
            .into_iter()
            .filter_map(|(kind, value)| {
                serde_json::from_str(&format!("\"{kind}\""))
                    .ok()
                    .map(|k| (k, value))
            })
            .collect())
    }

    /// Everything somebody has chosen about a session, for a reader being built.
    ///
    /// A kind we no longer have is skipped rather than refused: a row written by
    /// a version that offered something this one does not is not a reason to
    /// open the session with nothing in force.
    pub async fn chosen_controls(
        &self,
        session_id: &SessionId,
    ) -> Result<Vec<(ft_core::controls::ControlKind, String)>> {
        let scoped = self.scoped().await?;
        let rows: Vec<(String, String)> = sqlx::query_as(
            "SELECT kind, value FROM session_controls WHERE session_id = $1 AND org_id = $2",
        )
        .bind(session_id.as_str())
        .bind(scoped.org_id())
        .fetch_all(scoped.pool())
        .await?;

        Ok(rows
            .into_iter()
            .filter_map(|(kind, value)| {
                serde_json::from_str(&format!("\"{kind}\""))
                    .ok()
                    .map(|kind| (kind, value))
            })
            .collect())
    }

    /// Everything the agent has said, in order, from `since` onward.
    pub async fn agent_lines_since(
        &self,
        session_id: &SessionId,
        since: i64,
    ) -> Result<Vec<(i64, String)>> {
        let rows: Vec<(i64, String)> = sqlx::query_as(
            "SELECT line_no, line FROM agent_lines
              WHERE session_id = $1 AND line_no > $2
              ORDER BY line_no",
        )
        .bind(session_id.as_str())
        .bind(since)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows)
    }

    /// How far the agent's log has got here.
    ///
    /// Sent to a worker as the resume cursor, so a reconnecting control plane
    /// asks only for what it is missing.
    pub async fn last_agent_line(&self, session_id: &SessionId) -> Result<i64> {
        let last: Option<i64> =
            sqlx::query_scalar("SELECT MAX(line_no) FROM agent_lines WHERE session_id = $1")
                .bind(session_id.as_str())
                .fetch_one(&self.pool)
                .await?;
        Ok(last.unwrap_or(0))
    }

    /// Every event since a cursor, in **this handle's organisation**.
    ///
    /// For the control plane's own use — a worker reconnecting, the tests —
    /// where there is no request and so nobody to narrow to. API callers use
    /// [`Db::events_since_for`], which asks whose.
    ///
    /// **The first line used to read "whoever they belong to", and that was
    /// not true of this statement.** There is no `org_id` in the SQL, but it
    /// runs on [`Db::pool`], `events` carries `org_id`, and the
    /// `org_isolation` policy therefore holds it to the organisation the
    /// handle is keyed to. A doc comment claiming a breadth the statement
    /// does not have is how `8ce929c7` cost every tenant their fleet at a
    /// restart: `Db::hosts` said "unfiltered on purpose" for releases while
    /// the guard quietly narrowed it to one organisation.
    ///
    /// Nothing is wrong here today, and the narrowing is what both callers
    /// want — `api::events` says so at its own call site, and
    /// `api::stream::follow_sessions` filters per person on top. What the
    /// old wording invited is the opposite mistake: a future caller that
    /// genuinely needs every organisation's events reading this line,
    /// believing it, and getting one organisation's. That caller wants
    /// [`Pool::unguarded`] and an entry on
    /// `isolation::rls::DELIBERATELY_UNGUARDED`, the way
    /// [`Db::hosts_in_every_organisation`] has.
    pub async fn events_since(&self, since: i64) -> Result<Vec<Event>> {
        let rows = sqlx::query(
            "SELECT id, session_id, payload, created_at FROM events
             WHERE id > $1 ORDER BY id",
        )
        .bind(since)
        .fetch_all(&self.pool)
        .await?;

        rows.into_iter().map(event_from_row).collect()
    }

    /// Replay, optionally narrowed to one session.
    ///
    /// Narrowing in SQL rather than in the caller: a session's page wants tens
    /// of rows and the log holds every event from every host.
    pub async fn events_since_for(
        &self,
        owner: &str,
        since: i64,
        session: Option<&SessionId>,
    ) -> Result<Vec<Event>> {
        // Numbered rather than positional: mixing `?` and `?1` makes SQLite
        // reuse the first binding for both, which silently matches nothing.
        //
        // Joined to `sessions` rather than filtered on the id given: an event
        // stream is how a session narrates itself, and asking for somebody
        // else's id must return nothing rather than their build steps.
        let scoped = self.scoped().await?;
        let rows = sqlx::query(&format!(
            "SELECT e.id, e.session_id, e.payload, e.created_at
                 FROM events e JOIN sessions s ON s.id = e.session_id
                              JOIN workspaces w ON w.id = s.workspace_id
                 WHERE e.id > $1 AND ($2::text IS NULL OR e.session_id = $2)
                   AND s.org_id = $4 AND w.org_id = $4
                   AND {visible}
                 ORDER BY e.id",
            visible = filed_where("w", 3, 4, Level::Viewer)
        ))
        .bind(since)
        .bind(session.map(|s| s.as_str()))
        .bind(owner)
        .bind(scoped.org_id())
        .fetch_all(scoped.pool())
        .await?;

        rows.into_iter().map(event_from_row).collect()
    }

    // ── schedules ──────────────────────────────────────────────────────

    /// Every schedule of one person's, newest change first.
    ///
    /// Theirs, in SQL. A schedule is not shared — no `path`, no `filed_where`
    /// — so the question collapses to "is it mine" exactly as it does for a
    /// repository, and the predicate says that much and no more.
    pub async fn schedules_of(&self, person: &str) -> Result<Vec<ScheduleRow>> {
        Ok(sqlx::query(&format!(
            "SELECT {SCHEDULE_COLUMNS} FROM schedules s
              WHERE s.owner_id = $1
              ORDER BY s.updated_at DESC"
        ))
        .bind(person)
        .fetch_all(&self.pool)
        .await?
        .iter()
        .map(schedule_from_row)
        .collect())
    }

    /// One schedule of theirs. `None` when it is somebody else's, which is the
    /// same answer as it not existing.
    pub async fn schedule_of(&self, person: &str, id: &ScheduleId) -> Result<Option<ScheduleRow>> {
        Ok(sqlx::query(&format!(
            "SELECT {SCHEDULE_COLUMNS} FROM schedules s WHERE s.id = $1 AND s.owner_id = $2"
        ))
        .bind(id.as_str())
        .bind(person)
        .fetch_optional(&self.pool)
        .await?
        .as_ref()
        .map(schedule_from_row))
    }

    /// One schedule, with nobody asking — for the sweep, which has an owner id
    /// on the row rather than a person making a request.
    ///
    /// **Held to this handle's organisation**, by `org_isolation` rather than
    /// by a `WHERE` of its own, which is the whole schedules surface's shape
    /// and is written up in `isolation::inventory` as a gap of its own.
    ///
    /// That is worth a sentence here because this read is where the clock's
    /// defect lived. The sweep listed every organisation's due triggers and
    /// then called this on the **installation's** handle: a tenant's row is
    /// not in the installation's organisation, the policy answered nothing,
    /// and the trigger was skipped. `Ok(None)` for a row that is plainly
    /// there, treated as "deleted". `schedules::due` now moves its state onto
    /// `DueTrigger::org` before it gets here, so the handle and the row agree.
    pub async fn schedule(&self, id: &ScheduleId) -> Result<Option<ScheduleRow>> {
        Ok(sqlx::query(&format!(
            "SELECT {SCHEDULE_COLUMNS} FROM schedules s WHERE s.id = $1"
        ))
        .bind(id.as_str())
        .fetch_optional(&self.pool)
        .await?
        .as_ref()
        .map(schedule_from_row))
    }

    /// Write a schedule down. Inactive and unapproved: turning it on is a
    /// separate act, which is the whole of the propose-but-not-activate rule.
    #[allow(clippy::too_many_arguments)]
    pub async fn insert_schedule(
        &self,
        id: &ScheduleId,
        owner: &str,
        created_by: &str,
        from_session_id: Option<&str>,
        name: &str,
        spec: &serde_json::Value,
        pins: &serde_json::Value,
        delete_clean_runs: bool,
    ) -> Result<()> {
        // **This handle's organisation, not the owner's account's.** It read
        // `users.org_id` — the organisation the owner signed up in — so a
        // schedule written by somebody acting in a second organisation
        // landed in their first. M3 takes that column away and this is the
        // value the rest of the statement is scoped to anyway.
        let scoped = self.scoped().await?;
        sqlx::query(
            "INSERT INTO schedules
               (id, org_id, owner_id, created_by, from_session_id, name, spec, pins,
                delete_clean_runs)
             VALUES ($1, $9, $2, $3, $4, $5, $6, $7, $8)",
        )
        .bind(id.as_str())
        .bind(owner)
        .bind(created_by)
        .bind(from_session_id)
        .bind(name)
        .bind(spec)
        .bind(pins)
        .bind(delete_clean_runs)
        .bind(scoped.org_id())
        .execute(scoped.pool())
        .await?;
        Ok(())
    }

    /// Replace what a schedule runs, and clear its approval.
    ///
    /// **An edit bumps the revision and un-approves.** A schedule an agent
    /// proposed and a person approved is an authorization over a particular
    /// text; changing the text means the next occurrence is refused until
    /// somebody looks again. A run already in flight carries the revision it
    /// started on and is untouched.
    #[allow(clippy::too_many_arguments)]
    pub async fn update_schedule(
        &self,
        id: &ScheduleId,
        name: &str,
        spec: &serde_json::Value,
        pins: &serde_json::Value,
        delete_clean_runs: bool,
    ) -> Result<i32> {
        Ok(sqlx::query_scalar(
            "UPDATE schedules
                SET name = $2, spec = $3, pins = $4, delete_clean_runs = $5,
                    revision = revision + 1, approved_by = NULL, approved_at = NULL,
                    updated_at = now()
              WHERE id = $1
              RETURNING revision",
        )
        .bind(id.as_str())
        .bind(name)
        .bind(spec)
        .bind(pins)
        .bind(delete_clean_runs)
        .fetch_one(&self.pool)
        .await?)
    }

    // **`set_schedule_pins` was here, and both halves of it were wrong.** It
    // took a whole `pins` object the caller had read earlier and wrote it
    // back with no revision condition — so approval could put a snapshot from
    // before somebody's edit over the top of it, and it ran *before* the
    // revision comparison, so a rejected approval had already written. The
    // one field approval resolves is now set by [`Db::approve_schedule`], in
    // the same statement, on one key, under the same condition.

    /// Turn a schedule on, or off, and say which rule did it.
    ///
    /// `paused_reason` is `None` for a person — "you paused this" and "this
    /// gave up" have to read differently, and the absence is the cheapest way
    /// to tell them apart. Turning one *on* always clears it.
    pub async fn set_schedule_active(
        &self,
        id: &ScheduleId,
        active: bool,
        paused_reason: Option<&str>,
    ) -> Result<()> {
        sqlx::query(
            "UPDATE schedules
                SET active = $2, paused_reason = CASE WHEN $2 THEN NULL ELSE $3 END,
                    updated_at = now()
              WHERE id = $1",
        )
        .bind(id.as_str())
        .bind(active)
        .bind(paused_reason)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Stop a schedule, once, and say so only if it was running.
    ///
    /// The compare-and-set the sweep needs: two passes reaching the same
    /// conclusion must pause once, and the second must not re-announce it.
    /// Zero rows means somebody else got there first, which is fine.
    pub async fn pause_schedule(&self, id: &ScheduleId, reason: &str) -> Result<bool> {
        let changed = sqlx::query(
            "UPDATE schedules
                SET active = false, paused_reason = $2, updated_at = now()
              WHERE id = $1 AND active",
        )
        .bind(id.as_str())
        .bind(reason)
        .execute(&self.pool)
        .await?
        .rows_affected();
        Ok(changed > 0)
    }

    /// Approve one, as somebody.
    /// Approve a **particular revision**, or do nothing.
    ///
    /// Taking only the id authorized whatever the row said at that instant,
    /// which is not necessarily what the person approving had read: open a
    /// proposal in one tab, edit it in another, approve the stale tab, and you
    /// have authorized changes you never saw. So the caller says which
    /// revision it is approving and this refuses to be the one that moved.
    ///
    /// `false` means somebody else changed it first, which is the same shape
    /// every other compare-and-set here has.
    ///
    /// **And the subscription is recorded here, in this statement.** It was
    /// written by a separate call that ran before this comparison and carried
    /// no condition of its own, so a rejected approval had already changed
    /// the row, and the object it wrote was one the caller had read before —
    /// which could put a stale snapshot of every other pin over the top of
    /// somebody's edit. One `jsonb_set` on one key, guarded by the same
    /// revision, cannot do either: a rejected approval changes nothing, and
    /// nothing but `accountId` is touched however old the caller's copy is.
    ///
    /// `None` leaves the pins alone, which is what an engine that
    /// authenticates nothing needs, and what an already-pinned schedule
    /// needs.
    pub async fn approve_schedule(
        &self,
        id: &ScheduleId,
        by: &str,
        revision: i32,
        account: Option<&str>,
    ) -> Result<bool> {
        let moved = sqlx::query(
            "UPDATE schedules
                SET approved_by = $2, approved_at = now(), updated_at = now(),
                    pins = CASE WHEN $4::text IS NULL THEN pins
                                ELSE jsonb_set(pins, '{accountId}', to_jsonb($4::text), true)
                           END
              WHERE id = $1 AND revision = $3",
        )
        .bind(id.as_str())
        .bind(by)
        .bind(revision)
        .bind(account)
        .execute(&self.pool)
        .await?
        .rows_affected();
        Ok(moved > 0)
    }

    pub async fn delete_schedule(&self, id: &ScheduleId) -> Result<()> {
        sqlx::query("DELETE FROM schedules WHERE id = $1")
            .bind(id.as_str())
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    // ── triggers ───────────────────────────────────────────────────────

    pub async fn triggers_of(&self, schedule: &ScheduleId) -> Result<Vec<TriggerRow>> {
        Ok(sqlx::query(
            "SELECT id, schedule_id, kind, config, enabled, next_fire_at
               FROM schedule_triggers WHERE schedule_id = $1 ORDER BY created_at",
        )
        .bind(schedule.as_str())
        .fetch_all(&self.pool)
        .await?
        .iter()
        .map(trigger_from_row)
        .collect())
    }

    pub async fn insert_trigger(
        &self,
        id: &TriggerId,
        schedule: &ScheduleId,
        kind: &str,
        config: &serde_json::Value,
        next_fire_at: Option<chrono::DateTime<chrono::Utc>>,
    ) -> Result<()> {
        sqlx::query(
            "INSERT INTO schedule_triggers (id, schedule_id, kind, config, next_fire_at)
             VALUES ($1, $2, $3, $4, $5)",
        )
        .bind(id.as_str())
        .bind(schedule.as_str())
        .bind(kind)
        .bind(config)
        .bind(next_fire_at)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Replace every trigger on a schedule.
    ///
    /// An edit rewrites them rather than patching: a cadence is one thing a
    /// person changes as a whole, and matching old rows to new ones would be a
    /// diff nobody asked for.
    pub async fn replace_triggers(&self, schedule: &ScheduleId) -> Result<()> {
        sqlx::query("DELETE FROM schedule_triggers WHERE schedule_id = $1")
            .bind(schedule.as_str())
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Where a trigger's clock stands.
    ///
    /// `None` takes it out of the due index entirely, which is what a paused
    /// schedule's triggers hold — the partial index then stays the size of the
    /// active set rather than of the library.
    pub async fn set_next_fire_at(
        &self,
        id: &TriggerId,
        at: Option<chrono::DateTime<chrono::Utc>>,
    ) -> Result<()> {
        sqlx::query(
            "UPDATE schedule_triggers SET next_fire_at = $2, updated_at = now() WHERE id = $1",
        )
        .bind(id.as_str())
        .bind(at)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Which triggers want a run.
    ///
    /// **The only query the clock runs.** `$1` is `now`, passed in rather than
    /// `now()`, so no query depends on the database session's `TimeZone`; `$2`
    /// is a cap rather than a batch size — a backlog is worked off over
    /// several passes.
    ///
    /// `busy` is computed here rather than asked per row, so the overlap skip
    /// costs nothing extra. A schedule with a live run is still listed,
    /// because it has to be recorded as skipped rather than silently omitted.
    pub async fn schedules_due(
        &self,
        now: chrono::DateTime<chrono::Utc>,
        at_once: i64,
    ) -> Result<Vec<DueTrigger>> {
        let rows = sqlx::query(
            "SELECT t.id AS trigger_id, t.schedule_id, t.kind, t.config, t.next_fire_at,
                    s.owner_id, s.revision, s.org_id,
                    -- \"Still going\" is `SessionStatus::in_flight()` — Starting
                    -- or Working, and nothing else. A run parked at a question
                    -- is not in flight and does not block tomorrow; a run
                    -- still launching is.
                    -- **Unfiltered, and here is why.** This is the
                    -- deployment's clock. It has to fire every
                    -- organisation's schedules, so narrowing it to one would
                    -- stop the others running at all — which is a different
                    -- shape from a tenant's read and is why it is an
                    -- exception rather than an oversight.
                    --
                    -- To be exact about what is and is not available here,
                    -- because a written reason that is wrong is worse than
                    -- none: `schedule_runs` and `schedule_triggers` carry no
                    -- `org_id` at all. `schedules` **does** carry one, and
                    -- `s.org_id` above is it. **This statement is where the
                    -- clock learns whose work each trigger is.** It is not
                    -- filtered on — filtering it is what would stop every
                    -- tenant but the first firing — it is *selected*, carried
                    -- out on `DueTrigger::org`, and `schedules::due` moves
                    -- the whole state onto it before it reads the schedule,
                    -- claims the occurrence or launches anything.
                    --
                    -- The sentence here used to say that nothing in this
                    -- crate filtered on `schedules.org_id` and that scoping
                    -- it was a ticket of its own. That was true when it was
                    -- written and was the whole defect: the clock listed
                    -- every organisation's due triggers and then read each
                    -- schedule back through the installation's handle, where
                    -- `org_isolation` answered a tenant's row with nothing.
                    -- Every tenant's schedule was skipped, before
                    -- `set_next_fire_at`, so the clock did not even advance.
                    --
                    -- What C1 is answerable for is the `sessions` read, and
                    -- nothing crosses a boundary through it: the session is
                    -- reached only through a run that already names it, and
                    -- only to collapse a status into a boolean about a
                    -- schedule the caller already holds. No session row
                    -- leaves this query.
                    EXISTS (SELECT 1 FROM schedule_runs r
                             LEFT JOIN sessions x ON x.id = r.session_id
                             WHERE r.schedule_id = s.id
                               AND (r.state = 'claimed'
                                 OR (r.state = 'running'
                                     AND x.status IN ('Starting', 'Working')))) AS busy
               FROM schedule_triggers t
               JOIN schedules s ON s.id = t.schedule_id
              WHERE t.enabled
                AND s.active
                AND s.approved_at IS NOT NULL
                AND t.next_fire_at IS NOT NULL
                AND t.next_fire_at <= $1
              ORDER BY t.next_fire_at
              LIMIT $2",
        )
        .bind(now)
        .bind(at_once)
        // `unguarded`, for the reason written into the statement above: this
        // is the deployment's clock and it has to see every organisation's
        // schedules. On the default path the policy would narrow it to the
        // installation's own and the others would simply stop firing.
        .fetch_all(&self.pool.unguarded())
        .await?;

        Ok(rows
            .iter()
            .map(|r| DueTrigger {
                trigger_id: TriggerId::from_stored(r.get::<String, _>("trigger_id")),
                schedule_id: ScheduleId::from_stored(r.get::<String, _>("schedule_id")),
                kind: r.get("kind"),
                config: r.get("config"),
                due_at: r.get("next_fire_at"),
                owner_id: r.get("owner_id"),
                revision: r.get("revision"),
                // Bound back out of the row rather than taken from anything a
                // caller sent, which is `org::of_host`'s discipline and the
                // reason the mint lives in `org` rather than here.
                org: crate::org::of_schedule_row(r.get::<String, _>("org_id")),
                busy: r.get("busy"),
            })
            .collect())
    }

    // ── runs ───────────────────────────────────────────────────────────

    /// Take an occurrence, or find somebody already has.
    ///
    /// **This is the whole of the locking.** `unique (schedule_id, fire_at)`
    /// is the lock and the insert is the claim: two passes, or two processes,
    /// or a pass that overlaps its own tick produce one agent either way.
    /// `None` means somebody else got there first, which is the same
    /// `Ok(0) => {}` `reclaim::sweep` treats as fine.
    #[allow(clippy::too_many_arguments)]
    pub async fn claim_run(
        &self,
        id: &ScheduleRunId,
        schedule: &ScheduleId,
        trigger: Option<&TriggerId>,
        fire_at: chrono::DateTime<chrono::Utc>,
        revision: i32,
        source: &str,
        state: &str,
        detail: Option<&str>,
        require_live: bool,
    ) -> Result<Option<ScheduleRunId>> {
        // **`require_live` closes a race the due list cannot.**
        //
        // `schedules_due` is a snapshot. Between it returning and this insert,
        // somebody can pause the schedule, turn it off, or edit it — and the
        // claim went ahead, so one more credential-bearing run started after
        // the pause. The condition is in the insert because that is the only
        // place it cannot be raced: an `INSERT … SELECT … WHERE` evaluates
        // against the row as it is at that instant.
        //
        // The revision is in it too, so an edit between the snapshot and the
        // claim does not run the version nobody approved.
        //
        // Off for a run somebody started by hand — they are present and
        // pressed it — and off for recording a `missed` or `skipped`
        // occurrence, which is a history line about a schedule rather than a
        // run of it, and is worth keeping whatever happened to the schedule
        // since.
        let taken: Option<String> = sqlx::query_scalar(
            "INSERT INTO schedule_runs
               (id, schedule_id, trigger_id, fire_at, revision, state, source, detail, ended_at)
             SELECT $1, $2, $3, $4, $5, $6, $7, $8,
                    CASE WHEN $6 IN ('claimed', 'running') THEN NULL ELSE now() END
               FROM schedules s
              WHERE s.id = $2
                AND (NOT $9 OR (s.active AND s.approved_at IS NOT NULL AND s.revision = $5))
                 ON CONFLICT (schedule_id, fire_at) DO NOTHING
               RETURNING id",
        )
        .bind(id.as_str())
        .bind(schedule.as_str())
        .bind(trigger.map(|t| t.as_str()))
        .bind(fire_at)
        .bind(revision)
        .bind(state)
        .bind(source)
        .bind(detail)
        .bind(require_live)
        .fetch_optional(&self.pool)
        .await?;
        Ok(taken.map(ScheduleRunId::from_stored))
    }

    /// The session this run is about to become, written before the launch is
    /// attempted — see `api::sessions::Launch::id`.
    pub async fn set_run_session(&self, id: &ScheduleRunId, session: &SessionId) -> Result<()> {
        sqlx::query("UPDATE schedule_runs SET session_id = $2 WHERE id = $1")
            .bind(id.as_str())
            .bind(session.as_str())
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Whether a schedule started this session, which is the same question as
    /// **is anybody watching it**.
    ///
    /// A scheduled run is unattended by definition: its permission mode is set
    /// to refuse rather than ask (`api::schedules::settings_for`), and the run
    /// ends on a timer. So anything that has to put a question to a person has
    /// to know, or it waits for somebody who never arrives.
    ///
    /// The reverse of `set_run_session`, and the direction
    /// `schedule_runs_by_session` was indexed for — "which run is this
    /// workspace from?", asked from a session rather than from a schedule.
    pub async fn started_by_a_schedule(&self, session: &SessionId) -> Result<bool> {
        sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS (SELECT 1 FROM schedule_runs WHERE session_id = $1)",
        )
        .bind(session.as_str())
        .fetch_one(&self.pool)
        .await
        .context("reading whether a schedule started this session")
    }

    /// A session exists and is running. Compare-and-set: zero rows means
    /// somebody else moved it on.
    pub async fn run_launched(
        &self,
        id: &ScheduleRunId,
        session: &SessionId,
        host_name: &str,
    ) -> Result<bool> {
        let moved = sqlx::query(
            "UPDATE schedule_runs
                SET state = 'running', session_id = $2, host_name = $3, launched_at = now(),
                    workspace_kept = true
              WHERE id = $1 AND state = 'claimed'",
        )
        .bind(id.as_str())
        .bind(session.as_str())
        .bind(host_name)
        .execute(&self.pool)
        .await?
        .rows_affected();
        Ok(moved > 0)
    }

    /// How a run ended. Compare-and-set on the states that can still move, so
    /// two passes reaching the same conclusion settle it once.
    #[allow(clippy::too_many_arguments)]
    pub async fn settle_run(
        &self,
        id: &ScheduleRunId,
        state: &str,
        outcome: Option<&str>,
        detail: Option<&str>,
        summary: Option<&str>,
        error_code: Option<&str>,
        workspace_kept: bool,
    ) -> Result<bool> {
        let moved = sqlx::query(
            "UPDATE schedule_runs
                SET state = $2, outcome = $3, detail = $4,
                    summary = COALESCE($5, summary), error_code = $6,
                    workspace_kept = $7, ended_at = now()
              WHERE id = $1 AND state IN ('claimed', 'running')",
        )
        .bind(id.as_str())
        .bind(state)
        .bind(outcome)
        .bind(detail)
        .bind(summary)
        .bind(error_code)
        .bind(workspace_kept)
        .execute(&self.pool)
        .await?
        .rows_affected();
        Ok(moved > 0)
    }

    /// Forget the workspaces that have been reclaimed out from under us.
    ///
    /// **What the foreign key used to do, as a sweep.** `session_id` is a copy
    /// rather than a reference — it has to be, because the scheduler writes it
    /// before the session exists — so nothing nulls it when `reclaim` purges
    /// the workspace a *kept* run was holding. Without this a history row
    /// would go on offering to open a workspace that is not there.
    ///
    /// Once per pass, over the kept rows only, which is a small set by
    /// definition: with no cap it is the one number standing between a
    /// schedule and a full disk, and anybody watching it would notice it
    /// climbing into the thousands long before this query did.
    ///
    /// Returns how many stopped holding one.
    pub async fn forget_purged_workspaces(&self) -> Result<u64> {
        Ok(sqlx::query(
            "UPDATE schedule_runs r SET workspace_kept = false
              WHERE r.workspace_kept
                AND r.session_id IS NOT NULL
                -- Unfiltered for `schedules_due`'s reason: this is the
                -- deployment's sweep, and `schedule_runs` carries no
                -- `org_id` to filter it by. What is asked of `sessions` is
                -- only whether the row still exists, and the answer is a
                -- count of rows updated. `session_id` here is a copy rather
                -- than a foreign key — the scheduler writes it before the
                -- session exists — and it is a ULID, so it names at most one
                -- session in the installation whichever organisation that
                -- session is in.
                AND NOT EXISTS (SELECT 1 FROM sessions s WHERE s.id = r.session_id)",
        )
        .execute(&self.pool.unguarded())
        .await?
        .rows_affected())
    }

    /// The workspace has gone. The line stays — the summary was copied before
    /// the teardown, which is the whole reason it is a copy.
    pub async fn run_workspace_gone(&self, id: &ScheduleRunId) -> Result<()> {
        sqlx::query("UPDATE schedule_runs SET workspace_kept = false WHERE id = $1")
            .bind(id.as_str())
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Note an observation against a run without settling it.
    ///
    /// For the overrun rule, which counts observations of one run that has not
    /// finished rather than runs. The run is untouched otherwise: nothing in
    /// this product ends a session for taking too long.
    /// The agent's own words, once they arrive, and the line composed from
    /// them.
    ///
    /// **Only while the summary is still absent**, which is what makes this
    /// safe to run from a sweep: two control planes both seeing the summary
    /// land write the same thing once. `settle_run`'s own `COALESCE` keeps a
    /// summary that is already there; this will not overwrite one either.
    pub async fn set_run_summary(
        &self,
        id: &ScheduleRunId,
        summary: &str,
        detail: &str,
    ) -> Result<bool> {
        let written = sqlx::query(
            "UPDATE schedule_runs SET summary = $2, detail = $3
              WHERE id = $1 AND summary IS NULL",
        )
        .bind(id.as_str())
        .bind(summary)
        .bind(detail)
        .execute(&self.pool)
        .await?
        .rows_affected();
        Ok(written > 0)
    }

    /// Stop owing this run a teardown, and say on the line why.
    ///
    /// **The workspace stays and nothing will come back for it.** Called when
    /// the deferred teardown re-reads the world and finds a different one —
    /// somebody working in the workspace, or work in it that was not there
    /// when the run ended. Both are states where deleting is the wrong act,
    /// and retrying next sweep would make it a question of timing.
    pub async fn abandon_teardown(&self, id: &ScheduleRunId, detail: &str) -> Result<()> {
        sqlx::query(
            "UPDATE schedule_runs SET teardown_at = now(), detail = $2
              WHERE id = $1 AND teardown_at IS NULL",
        )
        .bind(id.as_str())
        .bind(detail)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn set_run_detail(&self, id: &ScheduleRunId, detail: &str) -> Result<()> {
        sqlx::query("UPDATE schedule_runs SET detail = $2 WHERE id = $1")
            .bind(id.as_str())
            .bind(detail)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// The history a page draws, newest first.
    ///
    /// `before` is a cursor, not an offset — see
    /// [`crate::api::schedules::RunPage`]. `schedule_runs_history` is
    /// `(schedule_id, fire_at desc)`, so this is a range scan from where the
    /// last page stopped whether it is the first page or the fortieth.
    pub async fn runs_of(
        &self,
        schedule: &ScheduleId,
        limit: i64,
        before: Option<chrono::DateTime<chrono::Utc>>,
    ) -> Result<Vec<RunRow>> {
        Ok(sqlx::query(&format!(
            "SELECT {RUN_COLUMNS} FROM schedule_runs r
              WHERE r.schedule_id = $1
                AND ($3::timestamptz IS NULL OR r.fire_at < $3)
              ORDER BY r.fire_at DESC
              LIMIT $2"
        ))
        .bind(schedule.as_str())
        .bind(limit)
        .bind(before)
        .fetch_all(&self.pool)
        .await?
        .iter()
        .map(run_from_row)
        .collect())
    }

    /// Every run, across every schedule of one person's. The All runs page.
    pub async fn runs_for(&self, person: &str, limit: i64) -> Result<Vec<(String, RunRow)>> {
        Ok(sqlx::query(&format!(
            "SELECT {RUN_COLUMNS}, s.name AS schedule_name
               FROM schedule_runs r
               JOIN schedules s ON s.id = r.schedule_id
              WHERE s.owner_id = $1
              ORDER BY r.fire_at DESC
              LIMIT $2"
        ))
        .bind(person)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?
        .iter()
        .map(|r| (r.get::<String, _>("schedule_name"), run_from_row(r)))
        .collect())
    }

    /// The window the pause rule reads.
    ///
    /// **Scheduled runs only.** A run somebody started by hand is not
    /// transparent — it is not in the list at all, which is what "ignored
    /// entirely" means, and filtering here rather than in Rust means the
    /// window holds fifty runs the rule can actually read.
    pub async fn runs_for_streak(&self, schedule: &ScheduleId, limit: i64) -> Result<Vec<RunRow>> {
        Ok(sqlx::query(&format!(
            "SELECT {RUN_COLUMNS} FROM schedule_runs r
              WHERE r.schedule_id = $1 AND r.source <> 'manual'
              ORDER BY r.fire_at DESC
              LIMIT $2"
        ))
        .bind(schedule.as_str())
        .bind(limit)
        .fetch_all(&self.pool)
        .await?
        .iter()
        .map(run_from_row)
        .collect())
    }

    /// How many runs there have ever been, and how many still hold a
    /// workspace.
    ///
    /// The second is read from `workspace_kept` rather than from
    /// `session_id is not null`: that goes null the moment `reclaim` purges a
    /// deleted run, so a count reading it would quietly fall to zero exactly
    /// as the real number climbed.
    pub async fn run_counts(&self, schedule: &ScheduleId) -> Result<(u32, u32)> {
        let row = sqlx::query(
            "SELECT count(*) AS total,
                    count(*) FILTER (WHERE workspace_kept) AS kept
               FROM schedule_runs WHERE schedule_id = $1",
        )
        .bind(schedule.as_str())
        .fetch_one(&self.pool)
        .await?;
        Ok((
            row.get::<i64, _>("total") as u32,
            row.get::<i64, _>("kept") as u32,
        ))
    }

    /// Runs **this organisation** still has something to do about.
    ///
    /// A scan of `schedule_runs_live`, which is the size of the fleet's live
    /// work rather than of all history.
    ///
    /// Held to this handle's organisation, which is right for the one thing
    /// that calls it: `schedules::launch::live_run_of`, the question *does
    /// the schedule in front of somebody have a run in flight*. The sweep
    /// wants [`Self::live_runs_everywhere`] instead, and the two are separate
    /// methods rather than one with a flag precisely so that neither caller
    /// can get the other's answer by accident.
    ///
    /// **And `live_run_of` has no caller of its own today**, which is said
    /// here rather than left for somebody to discover: this method's whole
    /// live chain is one `pub` function nothing reaches. It is kept guarded
    /// anyway, for `vault::names`' reason one crate over — removing a `pub`
    /// method is a separate decision from keying it — and because the shape
    /// it is kept in decides what happens the day a page asks the question.
    /// A deployment-wide `live_runs` wired to a handler would answer with
    /// every organisation's runs, filtered only by a schedule id.
    pub async fn live_runs(&self) -> Result<Vec<LiveRun>> {
        let scoped = self.scoped().await?;
        let rows = sqlx::query(&format!(
            "SELECT {RUN_WORK}
              WHERE r.state IN ('claimed', 'running') AND s.org_id = $1
              ORDER BY r.claimed_at"
        ))
        .bind(scoped.org_id())
        .fetch_all(scoped.pool())
        .await?;

        Ok(rows.iter().map(as_live_run).collect())
    }

    /// The same, for the **clock**: every organisation's live runs.
    ///
    /// **The second half of the defect the due phase had.** `schedule_runs`
    /// carries no `org_id`, but [`RUN_WORK`] joins `schedules`, which does —
    /// so the policy dropped every tenant's row and the reconciler and the
    /// settle phases saw nothing but the installation's own. Once a tenant's
    /// schedule fires, a run nobody settles stays `running` for ever, the
    /// overlap check reads it as busy for ever, and the schedule fires
    /// exactly once in its life. A read that silently answers with a subset
    /// is the shape this programme keeps finding.
    ///
    /// Each row carries [`LiveRun::org`] and the sweep moves its whole state
    /// onto it before it reads a session, settles a run or tears a workspace
    /// down — so nothing here is a tenant's data reaching a handle that is
    /// not theirs. This read returns the run's own bookkeeping and the
    /// schedule's owner, and nothing a session holds.
    pub async fn live_runs_everywhere(&self) -> Result<Vec<LiveRun>> {
        let rows = sqlx::query(&format!(
            "SELECT {RUN_WORK} WHERE r.state IN ('claimed', 'running') ORDER BY r.claimed_at"
        ))
        // `unguarded`, for the reason written above and for `schedules_due`'s:
        // this is the deployment's clock and it has to see every
        // organisation's work or that organisation's schedules stop after one
        // run each.
        .fetch_all(&self.pool.unguarded())
        .await?;

        Ok(rows.iter().map(as_live_run).collect())
    }

    /// Runs that have ended and whose summary has not arrived yet.
    ///
    /// `describe()` writes one seconds after a hand-back, and waiting for it
    /// before settling meant a run that had plainly finished was recorded as
    /// still running for up to a sweep plus the grace. The state settles at
    /// once now and the words come afterwards.
    ///
    /// Bounded by `ended_at`, so this is the recent tail of the history
    /// rather than all of it.
    pub async fn runs_awaiting_a_summary(
        &self,
        since: chrono::DateTime<chrono::Utc>,
    ) -> Result<Vec<LiveRun>> {
        let rows = sqlx::query(&format!(
            "SELECT {RUN_WORK}
              WHERE r.state = 'finished'
                AND r.session_id IS NOT NULL
                AND r.ended_at > $1
                AND r.summary IS NULL
              ORDER BY r.ended_at"
        ))
        .bind(since)
        // Deployment-wide, for [`Self::live_runs_everywhere`]'s reason: this
        // is the clock, its one caller is `schedules::settle::words`, and a
        // tenant's finished run whose summary never arrived would otherwise
        // keep its empty summary for ever. Each row carries its organisation
        // and the sweep acts in it.
        .fetch_all(&self.pool.unguarded())
        .await?;

        Ok(rows.iter().map(as_live_run).collect())
    }

    /// Clean runs whose workspace is still to be deleted.
    ///
    /// **Its own question, asked of its own column.** This used to be the
    /// other half of an `OR` with the summary, and `summary IS NULL`
    /// therefore let a run back in for a teardown that had already been given
    /// up on: abandon it while somebody was working, wait past the grace with
    /// no summary ever arriving, and the next sweep deleted the workspace it
    /// had just decided to keep. One column, one meaning, and the two
    /// questions are asked separately.
    pub async fn runs_awaiting_teardown(
        &self,
        since: chrono::DateTime<chrono::Utc>,
    ) -> Result<Vec<LiveRun>> {
        let rows = sqlx::query(&format!(
            "SELECT {RUN_WORK}
              WHERE r.state = 'finished'
                AND r.session_id IS NOT NULL
                AND r.ended_at > $1
                AND r.teardown_at IS NULL
                AND r.workspace_kept
                AND r.outcome = 'clean'
                AND s.delete_clean_runs
              ORDER BY r.ended_at"
        ))
        .bind(since)
        // Deployment-wide, for [`Self::live_runs_everywhere`]'s reason: its
        // one caller is `schedules::settle::teardowns`, and a tenant's clean
        // run whose workspace this never saw would hold a worktree on that
        // customer's machine for ever, against a `delete_clean_runs` they
        // asked for. Each row carries its organisation and the sweep acts in
        // it — which matters more here than anywhere else in the module,
        // because what follows is a delete.
        .fetch_all(&self.pool.unguarded())
        .await?;

        Ok(rows.iter().map(as_live_run).collect())
    }

    /// **Take the right to delete this run's workspace, if nobody is in it.**
    ///
    /// The one statement everything destructive about a deferred teardown
    /// hangs off, and it is a compare-and-set for the same reason the claim
    /// and the approval are. Reading the session's status and then deleting
    /// is not a guard: there is a git round trip in between, and a resume can
    /// land inside it. Here the proof and the act of taking it are the same
    /// write.
    ///
    /// **Every session in the workspace**, not the one the run started. A
    /// person who opens a finished run and picks the work up is a *second*
    /// agent in that workspace — the scheduled session is still handed back,
    /// and tearing the workspace down takes the sibling with it.
    ///
    /// `true` means this sweep owns the teardown and nobody else will try.
    /// `false` means somebody is working, or it is already settled.
    pub async fn claim_teardown(&self, id: &ScheduleRunId) -> Result<bool> {
        let won = sqlx::query(
            "UPDATE schedule_runs r
                SET teardown_at = now()
              WHERE r.id = $1
                AND r.teardown_at IS NULL
                AND r.workspace_kept
                -- Unfiltered for `schedules_due`'s reason: the sweep is the
                -- deployment's and `schedule_runs` carries no `org_id` to
                -- filter it by. Both sessions here are reached through the
                -- run's own id, and nothing about either row is returned —
                -- the answer is one boolean about whether this sweep owns
                -- the teardown.
                AND NOT EXISTS (
                      SELECT 1
                        FROM sessions mine
                        JOIN sessions kin
                          ON kin.workspace_id = mine.workspace_id
                       WHERE mine.id = r.session_id
                         AND kin.status IN ('Starting', 'Working', 'NeedsYou'))",
        )
        .bind(id.as_str())
        .execute(&self.pool.unguarded())
        .await?
        .rows_affected();
        Ok(won > 0)
    }

    /// Give the claim back, for a teardown that was owned and could not be
    /// done — a host that stopped answering mid-delete. The next sweep
    /// re-asks every question from the beginning.
    pub async fn release_teardown(&self, id: &ScheduleRunId) -> Result<()> {
        sqlx::query("UPDATE schedule_runs SET teardown_at = NULL WHERE id = $1")
            .bind(id.as_str())
            .execute(&self.pool)
            .await?;
        Ok(())
    }
}

/// What the sweep reads about a run, and the schedule behind it.
const RUN_WORK: &str = "r.id, r.schedule_id, r.session_id, r.state, r.outcome, r.detail,
            r.fire_at, r.claimed_at, r.launched_at, r.ended_at, r.source,
            s.org_id, s.owner_id, s.delete_clean_runs,
            extract(epoch FROM s.max_runtime)::bigint AS max_runtime_secs,
            extract(epoch FROM s.needs_you_within)::bigint AS needs_you_secs
       FROM schedule_runs r
       JOIN schedules s ON s.id = r.schedule_id";

fn as_live_run(r: &sqlx::postgres::PgRow) -> LiveRun {
    LiveRun {
        id: ScheduleRunId::from_stored(r.get::<String, _>("id")),
        schedule_id: ScheduleId::from_stored(r.get::<String, _>("schedule_id")),
        org: crate::org::of_schedule_row(r.get::<String, _>("org_id")),
        session_id: r
            .get::<Option<String>, _>("session_id")
            .map(SessionId::from_stored),
        state: r.get("state"),
        outcome: r.get("outcome"),
        detail: r.get("detail"),
        fire_at: r.get("fire_at"),
        claimed_at: r.get("claimed_at"),
        launched_at: r.get("launched_at"),
        ended_at: r.get("ended_at"),
        source: r.get("source"),
        owner_id: r.get("owner_id"),
        delete_clean_runs: r.get("delete_clean_runs"),
        max_runtime_secs: r.get::<Option<i64>, _>("max_runtime_secs").unwrap_or(7200),
        needs_you_secs: r.get::<Option<i64>, _>("needs_you_secs").unwrap_or(900),
    }
}

impl Db {
    /// Whether a session with this id exists at all.
    ///
    /// The one question minting the id early makes answerable:
    /// `insert_session` is the first thing in a launch that commits, so a
    /// claim naming a session that is not there means **nothing was
    /// started** — no workspace was made, no agent ran, nothing reached a
    /// machine.
    ///
    /// It does **not** mean no credential was read, and the difference is
    /// worth keeping straight. The launch resolves the owner's git
    /// authorization before it inserts anything, and a repository whose trunk
    /// is not known yet is probed on their token — both before this row
    /// exists. `secret_access` records those reads against their owner and
    /// the reason given, never against a session, so the vault's log is what
    /// answers "was anything read" and this answers "did anything start".
    pub async fn session_exists(&self, id: &SessionId) -> Result<bool> {
        let scoped = self.scoped().await?;
        // Filtered, even though a ULID cannot collide across organisations.
        // "Does this exist" is exactly the question that must answer *no*
        // about a session next door: it is what the launch failure path asks
        // to decide whether anything started, and a true for somebody else's
        // row would confirm their session exists to a caller holding only an
        // id.
        Ok(sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS (SELECT 1 FROM sessions WHERE id = $1 AND org_id = $2)",
        )
        .bind(id.as_str())
        .bind(scoped.org_id())
        .fetch_one(scoped.pool())
        .await?)
    }

    /// Whether a subscription can be spent: it is theirs, it is on, and it is
    /// connected.
    ///
    /// `None` when there is no such account of theirs, which is what an
    /// account deleted since approval looks like. The name comes back with it,
    /// because a refusal that cannot say which subscription is a refusal
    /// nobody can act on.
    pub async fn account_spendable(
        &self,
        person: &str,
        account_id: &str,
    ) -> Result<Option<(String, bool)>> {
        let scoped = self.scoped().await?;
        Ok(sqlx::query(
            "SELECT name, (enabled AND state = 'connected') AS spendable
               FROM agent_accounts WHERE id = $1 AND user_id = $2 AND org_id = $3",
        )
        .bind(account_id)
        .bind(person)
        .bind(scoped.org_id())
        .fetch_optional(scoped.pool())
        .await?
        .map(|r| (r.get("name"), r.get("spendable"))))
    }

    /// Whether a subscription is at its usage limit.
    ///
    /// The same predicate `fallback_tick` uses, so the two cannot disagree
    /// about what "blocked" means. **Observed rather than authoritative** —
    /// the table's own comment says so, and headroom on a subscription nothing
    /// has run on for a week is a week old. This catches the common case and
    /// is not a cap.
    pub async fn account_at_its_limit(&self, account_id: &str) -> Result<bool> {
        let scoped = self.scoped().await?;
        Ok(sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS (SELECT 1 FROM agent_account_limits l
                             WHERE l.account_id = $1
                               AND l.org_id = $2
                               AND l.status IN ('blocked', 'rejected')
                               AND (l.resets_at IS NULL
                                 OR l.resets_at > extract(epoch FROM now())))",
        )
        .bind(account_id)
        .bind(scoped.org_id())
        .fetch_one(scoped.pool())
        .await?)
    }

    // **`skill_versions_resolve` was here, and asking it was the bug.** It
    // answered "does every pinned version still exist", which is true of a
    // version whose skill has moved out of the owner's reach — and that is
    // the case where the launch delivers nothing. The question the gate asks
    // now is `Skills::undeliverable`, which is existence *and* authorization
    // in one predicate. Two predicates were free to disagree, and did.

    /// Hold the scheduler's pass against a second control plane.
    ///
    /// Not needed for correctness — the unique index stops a double launch and
    /// every settle step is a compare-and-set. What it buys is that two
    /// control planes degrade to one scheduler and one idle loop, which is a
    /// sentence somebody can write down, rather than to two schedulers that
    /// happen not to collide, which is a sentence that stops being true the
    /// first time somebody adds a step that is not idempotent.
    ///
    /// The precedent and the argument are `vault.rs`'s one advisory lock. A
    /// session-level lock rather than a transaction one, because the pass is
    /// many statements and holding a transaction open across a launch would
    /// hold a pool connection for two minutes.
    pub async fn take_scheduler_lock(&self) -> Result<Option<SchedulerLock>> {
        let mut conn = self.pool.acquire().await?;
        let got: bool = sqlx::query_scalar(
            "SELECT pg_try_advisory_lock(hashtext(current_schema() || $1)::bigint)",
        )
        .bind(SCHEDULER_LOCK)
        .fetch_one(&mut *conn)
        .await?;
        match got {
            true => Ok(Some(SchedulerLock { conn })),
            false => Ok(None),
        }
    }
}

/// One row of the event log.
/// Move a host's resume cursor forward, never back.
///
/// Its own function because it runs on both paths through `write_event` — a
/// new event and a replayed one. A replay still has to move it: it is what the
/// host is told to resume from, and a cursor left behind the log we already
/// hold means the same stretch arrives again on every reconnect.
///
/// **`last_seq < $3` is why this matches no row most of the time, and why it
/// gets no guard.** "Never back" is spelled as a predicate, so a frame that
/// does not move the cursor forward is one the `WHERE` declines — which is
/// every replayed frame. It is also unreachable in the wrong organisation:
/// the insert above it is refused by the policy before the transaction gets
/// this far. See [`Db::record_event`] for the decision and the tests on it.
async fn advance(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    host_id: &HostId,
    seq: i64,
) -> Result<()> {
    sqlx::query("UPDATE hosts SET last_seq = $1 WHERE id = $2 AND last_seq < $3")
        .bind(seq)
        .bind(host_id.as_str())
        .bind(seq)
        .execute(&mut **tx)
        .await?;
    Ok(())
}

fn event_from_row(r: sqlx::postgres::PgRow) -> Result<Event> {
    let payload: serde_json::Value = r.get("payload");
    Ok(Event {
        seq: r.get("id"),
        session_id: SessionId::from_stored(r.get::<String, _>("session_id")),
        kind: serde_json::from_value(payload)?,
        at: r.get("created_at"),
    })
}

/// Drop the schemas left behind by runs that are over.
///
/// On the way *in*, not on the way out, and that is the whole design. Rust has
/// no teardown hook; `Drop` cannot help because `Db` is cloned into half the
/// crate and dropping a schema is an async query a synchronous `Drop` cannot
/// await; and anything that does run at the end is skipped by exactly the
/// panicking test you most want to look at. So each run tidies up after the
/// last one, and however this process dies, the next one cleans up after it.
///
/// Left to itself this leaked 1,117 schemas and half a gigabyte into a database
/// whose real contents are a few dozen rows.
///
/// Once per process. Failures are ignored on purpose: this is housekeeping, and
/// a test that cannot run is a better thing to report than a test that could
/// not tidy up.
#[cfg(test)]
async fn sweep_test_schemas(pool: &sqlx::PgPool) {
    static SWEPT: tokio::sync::OnceCell<()> = tokio::sync::OnceCell::const_new();

    SWEPT
        .get_or_init(|| async {
            // An hour. The whole suite takes seconds, so nothing this old can
            // belong to a test that is still running — including one in another
            // process, which is why this is not "anything but mine".
            let stale: Vec<String> = match sqlx::query_scalar(
                "SELECT schema_name::text FROM information_schema.schemata
                  WHERE schema_name LIKE 'test\\_%' ESCAPE '\\'",
            )
            .fetch_all(pool)
            .await
            {
                Ok(found) => found,
                Err(e) => {
                    tracing::debug!("could not list test schemas: {e}");
                    return;
                }
            };

            let cutoff = chrono::Utc::now() - chrono::Duration::hours(1);
            let mut dropped = 0;

            for name in stale {
                // The name carries when it was made: `test_<ulid>`, and a ULID
                // is a timestamp with randomness after it.
                let Some(made) = name
                    .strip_prefix("test_")
                    .and_then(|id| ulid::Ulid::from_string(&id.to_uppercase()).ok())
                    .and_then(|id| {
                        chrono::DateTime::from_timestamp_millis(id.timestamp_ms() as i64)
                    })
                else {
                    continue;
                };

                if made >= cutoff {
                    continue;
                }

                // One statement per schema, each its own transaction. Dropping
                // a thousand of them in one goes through `max_locks_per_transaction`
                // and fails with `out of shared memory`, having done nothing.
                if sqlx::query(&format!("DROP SCHEMA \"{name}\" CASCADE"))
                    .execute(pool)
                    .await
                    .is_ok()
                {
                    dropped += 1;
                }
            }

            if dropped > 0 {
                eprintln!("swept {dropped} test schemas left by earlier runs");
            }
        })
        .await;
}

/// A host row, or nothing and a line in the log saying which one.
///
/// A row gets unreadable by being written by a different build: a version that
/// knew a kind of compute this one doesn't, or a downgrade. Refusing to start
/// over it is the worst available answer — it used to fail the whole query,
/// which failed start-up, naming neither the host nor the fact that every other
/// one was fine. Skipping it loudly means the fleet keeps working and the row is
/// still there to look at.
/// The ssh machine [`Db::ensure_test_host`] writes.
#[cfg(test)]
fn test_compute(host: &str) -> Compute {
    Compute::Server {
        host: host.to_string(),
        user: Some("deploy".to_string()),
        port: None,
        key: ft_core::SshKey::Default,
        host_key: None,
    }
}

/// Which box this is, as two comparable values.
///
/// `None` for anything that is not reached over a network — `Compute::Local`
/// is retired and nothing can be started on one, so there is no shared worker
/// to be shared wrongly. See [`Db::machine_held_elsewhere`] for why the user
/// and the key are left out.
///
/// Lowercased because a hostname is case-insensitive and `Fire-01` typed in
/// one organisation must not read as a different machine from `fire-01` in
/// another. The default port is filled in here rather than left null, so that
/// `fire-01` and `fire-01:22` are one machine.
fn machine_address(compute: &Compute) -> Option<(String, u16)> {
    match compute {
        Compute::Server { host, port, .. } => {
            let address = host.trim().to_lowercase();
            match address.is_empty() {
                true => None,
                false => Some((address, port.unwrap_or(22))),
            }
        }
        Compute::Local => None,
    }
}

fn skip_unreadable_host(row: sqlx::postgres::PgRow) -> Option<Host> {
    let id: String = row.get("id");
    let name: String = row.get("name");
    match host_from_row(row) {
        Ok(host) => Some(host),
        Err(e) => {
            tracing::error!(
                host = %name,
                id = %id,
                "this build cannot read that host, so it is being left out of the fleet: {e:#}. \
                 It was probably written by a different version. Nothing has been deleted."
            );
            None
        }
    }
}

fn host_from_row(r: sqlx::postgres::PgRow) -> Result<Host> {
    let raw: String = r.get("state");
    Ok(Host {
        machine: r.get("machine"),
        path: ft_core::ResourcePath::from_stored(r.get::<String, _>("path")),
        id: HostId::from_stored(r.get::<String, _>("id")),
        name: r.get("name"),
        state: serde_json::from_str::<HostState>(&format!("\"{raw}\""))
            .context("decoding host state")?,
        compute: serde_json::from_value(r.get("compute")).context("decoding compute")?,
        // Null on every machine nobody is renting, which is every machine in
        // a self-hosted installation and every machine that existed before
        // the column did.
        //
        // **Not swallowed like `diagnosis` and `docker` below.** Those are
        // measurements the next handshake replaces, so an unreadable one
        // costs a round trip. A lease is a thing somebody is paying for and
        // this column holds the only copy of its reference: a build that
        // read a lease it did not understand as "no lease" would leave a
        // machine running with nothing able to release it. So it fails the
        // row, `skip_unreadable_host` leaves that host out of the fleet and
        // says so in the log, and nothing is deleted — which is exactly what
        // `compute` above already does.
        lease: r
            .get::<Option<serde_json::Value>, _>("lease")
            .map(|v| serde_json::from_value(v).context("decoding lease"))
            .transpose()?,
        drained: r.get("drained"),
        cpus: r.get::<Option<i32>, _>("cpus").map(|v| v as u32),
        memory_mb: r.get::<Option<i64>, _>("memory_mb").map(|v| v as u64),
        worker_version: r.get("worker_version"),
        // A diagnosis that no longer parses is not worth failing the row
        // over; connecting again regenerates it.
        diagnosis: r
            .get::<Option<serde_json::Value>, _>("diagnosis")
            .and_then(|v| serde_json::from_value(v).ok()),
        // Null, or a shape from an older release: both mean nobody has
        // established this, which is what `Unknown` says. Same reasoning as
        // the diagnosis above — the next handshake writes a fresh answer.
        docker: r
            .get::<Option<serde_json::Value>, _>("docker")
            .and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or_default(),
        // Answered by the fleet, which is the only thing that knows.
        // Filled in by `api::hosts::seen` from what the fleet was last told.
        capacity: None,
        reconnecting: false,
    })
}

fn repo_from_row(r: sqlx::postgres::PgRow) -> Repo {
    Repo {
        id: RepoId::from_stored(r.get::<String, _>("id")),
        path: ResourcePath::from(r.get::<String, _>("path")),
        slug: r.get("slug"),
        remote: r.get("remote"),
        connection_id: r.try_get("connection_id").ok().flatten(),
        default_branch: r.get("default_branch"),
        setup: r.get("setup"),
        env_file: r.get("env_file"),
        // Filled in by whoever asks the vault; a row knows only the path.
        env: Vec::new(),
    }
}

/// A session and the workspace it runs in, as one row.
///
/// Everything above this file still sees one `Session`, because from the
/// outside that is what it is: some work, in a place. The split is about what
/// can be *said* — a workspace with two sessions in it is now expressible —
/// rather than about what a screen draws today.
/// A run to add to a workspace that already exists.
///
/// A struct because these travel together and describe one thing, and as
/// arguments they were an unlabelled row of five strings — three of which are
/// interchangeable at a call site and none of which the compiler would catch.
pub struct NewRun<'a> {
    pub id: &'a SessionId,
    pub workspace_id: &'a WorkspaceId,
    pub owner: &'a str,
    pub title: &'a str,
    pub prompt: &'a str,
    pub agent: &'a str,
    pub steps: &'a [ft_core::Step],
}

/// Where a workspace is, for starting another agent in it.
///
/// Not [`ft_core::session::Workspace`], which is what a worker reports about a
/// directory it made. This is what the control plane knows before it asks for
/// anything: whose machine, which repository, which branch.
#[derive(Debug, Clone)]
pub struct WorkspacePlace {
    pub id: WorkspaceId,
    pub host_id: HostId,
    pub repo: Option<String>,
    pub branch: Option<String>,
    pub base: Option<String>,
    pub size: ft_core::WorkspaceSize,
    pub share: ft_core::Share,
    /// Which project this workspace belongs with, if any — and if the person
    /// starting an agent in it may see that project.
    ///
    /// Here because what a project points at decides what a session started in
    /// it begins with, and a second agent is a session. Resolved through
    /// [`visible_project_id`], the same predicate [`Session::project_id`]
    /// goes through and for the same reason: an exception names one row, so
    /// somebody let into this workspace holds nothing on the project it is
    /// grouped under, and an opaque id is a correlation handle rather than
    /// nothing.
    pub project_id: Option<String>,
    /// Removed here while its host was away. Nothing new starts in one.
    pub forgotten: bool,
}

/// Take the next session number for this organisation.
///
/// **One statement, and that is the whole of the correctness argument.**
/// What this replaced was `nextval('session_number_seq')`, and a Postgres
/// sequence cannot produce a duplicate however many callers ask at once. A
/// counter row can, and the window is narrow enough that a test creating
/// sessions one after another will never open it. So the shape here is load
/// bearing in a way the shape of the old call was not:
///
/// * `INSERT … ON CONFLICT DO UPDATE SET last_number = session_numbers.last_number + 1
///   … RETURNING last_number` is **one** statement. The read, the increment
///   and the write are the same statement, so there is no instant at which
///   two callers can both be holding the same `last_number`. A second caller
///   arriving mid-flight blocks on the row lock, and when it proceeds it
///   re-reads the committed row — Postgres' `EvalPlanQual` for `DO UPDATE` —
///   so it increments the *new* value, not the one it first saw.
/// * `SELECT … FOR UPDATE` followed by an `UPDATE` would also be correct, and
///   holds the lock from the `SELECT` rather than from the write.
/// * Reading, incrementing in Rust and writing back is **wrong**, and would
///   pass every sequential test in this file. The signature helps a little:
///   `E: Executor` is consumed by the one call, so the two-statement version
///   cannot be written here without changing it first.
///
/// That is reasoning, so it was checked. Replacing the `SET` below with
/// `SET last_number = (SELECT … WHERE org_id = $1) + 1` — a form that looks
/// equivalent, is still one statement, and reads the counter from the
/// snapshot rather than from the locked row — makes
/// `the_claim_alone_is_atomic` fail with `[1, 2, 2, 2, 2, 2, 2, 2]`: seven of
/// eight callers handed the same number.
///
/// **The upsert is not tidiness either.** An organisation created after
/// `20261204120000` ran has no counter row — the migration seeded the ones
/// that existed then — and its first session has to work. "Create the
/// counter" and "increment the counter" are different statements, and doing
/// them as two is another window: both callers find no row, both insert, one
/// fails on the primary key. `ON CONFLICT` makes the two cases one statement
/// with one outcome.
///
/// Takes an executor rather than a [`Scoped`](crate::org::Scoped) so that the
/// claim can happen **inside** the caller's transaction, which is where it
/// belongs: a launch that fails after claiming must put the number back, and
/// `nextval` is explicitly exempt from rollback in a way a row is not. The
/// cost is that the row lock is held until that transaction commits, so two
/// sessions starting at once in one organisation serialise over the two
/// inserts between here and the commit. That is milliseconds, and it is the
/// price of a number that does not skip.
async fn claim_session_number<'e, E>(org_id: &str, executor: E) -> Result<i64>
where
    E: sqlx::Executor<'e, Database = sqlx::Postgres>,
{
    sqlx::query_scalar(
        "INSERT INTO session_numbers (org_id, last_number, updated_at)
              VALUES ($1, 1, now())
         ON CONFLICT (org_id) DO UPDATE
                 SET last_number = session_numbers.last_number + 1,
                     updated_at = now()
           RETURNING last_number",
    )
    .bind(org_id)
    .fetch_one(executor)
    .await
    .context("taking the next session number")
}

const SESSION_FIELDS: &str = "\
    s.*, w.host_id, w.repo, w.branch, w.base, w.size, w.share, w.pull_request, \
    w.forgotten_at, w.cleaned_at, w.name, w.task_key, w.task_url, \
    w.path::text AS path, \
    (SELECT username FROM users WHERE users.id = s.user_id) AS owner_name";

/// Which project this workspace is in — **only when they can see the project**.
///
/// It was once selected flat, on the argument that a project shares its
/// workspaces' permission root so anybody reaching the workspace reaches the
/// project too. That is false, and `extra_perms` is why: an exception names a
/// person on **one row**, so two workspaces under one root can have different
/// audiences. Somebody given a viewer exception on one of my workspaces holds
/// nothing on the project it belongs to.
///
/// An opaque id is not nothing. It is a correlation handle: it says a project
/// exists that they cannot read, which of the workspaces they *can* reach are
/// grouped together, and when one joins or leaves.
///
/// So the project is resolved through `filed_where` at `Viewer` — the same
/// predicate that decides every other read, never a hand-written `path <@` —
/// and the column comes back NULL when they may not see it. **Absent, not
/// refused**, which is the rule for a thing somebody was not meant to learn
/// exists. Written generally rather than as "is it their own space", which is
/// what made it still correct when a project could be filed in a directory:
/// the reduced form would have become a privilege boundary failure that day,
/// invisible until then.
fn visible_project_id(person: usize, org: usize) -> String {
    format!(
        "(SELECT p.id FROM projects p \
           WHERE p.id = w.project_id AND {visible}) AS project_id",
        visible = filed_where("p", person, org, Level::Viewer)
    )
}

/// The session's own columns, plus whether the person asking may act in it.
///
/// **Computed here rather than derived by the client.** A client holds the
/// directories it can see and the level it has on each, which was once enough
/// to work this out — and is not, because an exception named on one workspace
/// is not in any directory. Somebody given a look at a single piece of work
/// has no grant anywhere that says so, so the only honest answer comes from
/// the same predicate that enforces it.
///
/// `None` for the reads that have nobody to ask about: the internal lookup a
/// reconnecting worker does, and "every session of mine", which is already
/// filtered to the owner. Both are a writer by construction.
///
/// **A tuple rather than two parameters, and that is the point of it.** The
/// person and the organisation have to be the same request's: a predicate
/// resolving one organisation's names while judging another's rows is the
/// defect this release exists to remove. `Option<(usize, usize)>` makes
/// supplying one without the other impossible, which is the same move as
/// `AppState::acting_in` naming every field and `org::Org` having no public
/// constructor — make the wrong call unwritable rather than remembered. Do
/// not "simplify" it back to two arguments.
///
/// `project_id` goes the same way, through [`visible_project_id`]. The `None`
/// reads keep it flat because there is no person to resolve it against — a
/// supervisor reconnecting is not acting for anybody — and none of them answer
/// a request: `child_by_req` and `session` are the fleet's, `children_of` is
/// the control plane acting for a lead, and `live_sessions` is consumed by
/// "end all", which sends back a count rather than the rows.
///
/// **`may_speak` is the same predicate as `may_write`, and still its own
/// column.** It was `({visible}) AND s.user_id = ${n}` — writer, *and* the
/// person who started it — until a conversation stopped being one person's.
/// The field stays on the wire because the clients read it as
/// `maySpeak !== false`, so removing it would make every one of them draw a
/// composer for a viewer: "never draw a control the server will refuse"
/// (`docs/permissions.md` §9). Two columns saying the same thing today is the
/// price of the two questions staying askable apart.
fn session_columns(asking: Option<(usize, usize)>) -> String {
    match asking {
        Some((n, org)) => format!(
            "{SESSION_FIELDS}, {project}, ({visible}) AS may_write, \
             ({visible}) AS may_speak",
            project = visible_project_id(n, org),
            visible = filed_where("w", n, org, Level::Writer)
        ),
        None => format!("{SESSION_FIELDS}, w.project_id, TRUE AS may_write, TRUE AS may_speak"),
    }
}

fn session_from_row(r: sqlx::postgres::PgRow) -> Result<Session> {
    let status: String = r.get("status");
    let agent: String = r.get("agent");
    let size: String = r.get("size");
    let share: String = r.get("share");

    Ok(Session {
        may_write: r.get("may_write"),
        may_speak: r.get("may_speak"),
        number: r.get("number"),
        owner: ft_core::UserId::from_stored(r.get::<String, _>("user_id")),
        // Read here rather than by the caller, because every read of a session
        // is a read somebody may be doing of somebody else's now, and a list
        // that cannot say whose it is makes a shared directory unreadable.
        owner_name: r.get("owner_name"),
        path: ft_core::ResourcePath::from_stored(r.get::<String, _>("path")),
        // Null for every workspace that is in no project, which is most of
        // them — and also where the asker may not see the project it is in,
        // which `visible_project_id` is what decides. The two are one value
        // here on purpose: absent and not-allowed read the same to a client,
        // because telling them apart is telling them the project exists.
        // `try_get` so a read against a database the migration has not
        // reached yet degrades to "no project" rather than failing to decode a
        // session at all — the same care `team_id` takes below.
        project_id: r.try_get::<Option<String>, _>("project_id").ok().flatten(),
        // Filled in by `with_checkouts`, which asks for the lot in one query.
        checkouts: Vec::new(),
        // On the workspace, and never absent: the migration that moved it here
        // filled every row.
        name: r.get("name"),
        task_key: r.get("task_key"),
        task_url: r.get("task_url"),
        note: r.get("note"),
        id: SessionId::from_stored(r.get::<String, _>("id")),
        repo: r.get("repo"),
        title: r.get("title"),
        prompt: r.get("prompt"),
        branch: r.get("branch"),
        base: r.get("base"),
        agent: serde_json::from_str(&format!("\"{agent}\"")).context("decoding agent")?,
        size: serde_json::from_str(&format!("\"{size}\"")).context("decoding size")?,
        share: serde_json::from_str(&format!("\"{share}\"")).context("decoding share")?,
        // Filled in by the handlers from what the fleet was last told; the
        // database has never been shown it. See `fleet::usage_of`.
        usage: None,
        status: serde_json::from_str::<SessionStatus>(&format!("\"{status}\""))
            .context("decoding session status")?,
        forgotten_at: r.get("forgotten_at"),
        pull_request: r.get("pull_request"),
        proposed_title: r.get("proposed_title"),
        proposed_body: r.get("proposed_body"),
        // Both null for every session a person started, which is every
        // session there was before a lead could ask for a child.
        parent_id: r
            .get::<Option<String>, _>("parent_id")
            .map(SessionId::from_stored),
        profile_id: r.get::<Option<String>, _>("profile_id"),
        // Null for every session started without a team, which is every
        // session there was before a team existed. `try_get` so a read against
        // a database the migration has not reached yet degrades to "no team"
        // rather than failing to decode a session at all.
        team_id: r.try_get::<Option<String>, _>("team_id").ok().flatten(),
        position_id: r.try_get::<Option<String>, _>("position_id").ok().flatten(),
        spawn_reason: r.get("spawn_reason"),
        // Null for every session whose agent never set one through the plan
        // tool — which is most of them, since the two engines we drive keep
        // their own and it arrives live instead.
        plan: r
            .try_get::<Option<serde_json::Value>, _>("plan")
            .ok()
            .flatten()
            .and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or_default(),
        host_id: HostId::from_stored(r.get::<String, _>("host_id")),
        // A real id now, rather than the `None` it was while a session and the
        // place it runs in were the same row.
        workspace_id: Some(ft_core::WorkspaceId::from_stored(
            r.get::<String, _>("workspace_id"),
        )),
        // Sessions created before steps were recorded have none, which renders
        // as the activity list it always did rather than as an empty checklist.
        steps: serde_json::from_value(r.get("steps")).unwrap_or_default(),
        created_at: r.get("created_at"),
        updated_at: r.get("updated_at"),
    })
}

/// Which picker a stored choice belongs to, spelled the way it goes over the
/// wire — so a row and a request use one word for one thing.
fn control_kind(kind: ft_core::controls::ControlKind) -> String {
    serde_json::to_value(kind)
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_default()
}

// ── schedules ──────────────────────────────────────────────────────────

/// What every read of a schedule selects.
///
/// A `const` rather than a literal repeated in three queries, for the reason
/// `HOST_COLUMNS` is: the intervals are selected as epoch seconds rather than
/// as `interval`, so nothing here has to decode Postgres's own interval type
/// to answer "how long may a run take".
const SCHEDULE_COLUMNS: &str = "s.id, s.org_id, s.owner_id, s.created_by, s.from_session_id, \
     s.name, \
     s.spec, s.pins, s.approved_by, s.approved_at, s.revision, s.active, s.paused_reason, \
     s.delete_clean_runs, s.created_at, s.updated_at, \
     extract(epoch FROM s.max_runtime)::bigint AS max_runtime_secs, \
     extract(epoch FROM s.needs_you_within)::bigint AS needs_you_secs";

const RUN_COLUMNS: &str = "r.id, r.schedule_id, r.trigger_id, r.fire_at, r.revision, r.state, \
     r.outcome, r.detail, r.summary, r.session_id, r.host_name, r.source, r.error_code, \
     r.workspace_kept, r.claimed_at, r.launched_at, r.ended_at";

/// The key the scheduler's advisory lock is taken on.
///
/// **Derived from the schema**, because an advisory lock is per *database* and
/// not per schema. In a deployment that is the same thing — one database, one
/// `public`, one scheduler, which is the whole point of taking it. Where it is
/// not the same thing, two installations sharing one Postgres server under
/// different schemas are different installations, and one must not stop the
/// other's clock. (It is also what lets the sweep be tested at all: the suite
/// gives every test its own schema in one database.)
///
/// `hashtext` is stable within a major version and the key is never stored, so
/// a change across an upgrade costs nothing — at worst one pass runs while an
/// old process still holds the previous key, which is the degradation this
/// lock is insurance against rather than a new one.
const SCHEDULER_LOCK: &str = "firetower:schedules";

/// A held advisory lock, released when it is dropped.
///
/// Holds its own connection, because a session-level lock belongs to the
/// connection that took it. Dropping it returns the connection to the pool —
/// and Postgres releases the lock when the session ends, so even a process
/// that dies mid-pass does not leave the scheduler wedged.
pub struct SchedulerLock {
    /// The connection, and with it the organisation's permit — held for as
    /// long as the lock is, which is what a sweep occupying a share of the
    /// pool is supposed to look like.
    conn: pool::Conn,
}

impl SchedulerLock {
    /// Give it back, rather than waiting for the connection to be recycled.
    pub async fn release(mut self) {
        let _ = sqlx::query("SELECT pg_advisory_unlock(hashtext(current_schema() || $1)::bigint)")
            .bind(SCHEDULER_LOCK)
            .execute(&mut *self.conn)
            .await;
    }
}

/// One schedule's row, as stored.
///
/// Separate from [`ft_core::schedule::Schedule`], which is what a client
/// reads: that one carries the triggers, the streak and the counts, and
/// assembling it is three more reads. This is the row.
#[derive(Debug, Clone)]
pub struct ScheduleRow {
    pub id: ScheduleId,
    /// **Which organisation this schedule belongs to**, off its own row.
    ///
    /// Carried rather than looked up again, and carried as an
    /// [`crate::org::Org`] rather than a `String`, so that `schedules::launch`
    /// can name the organisation a run acts in without asking
    /// `AppState::installation_org` — which on a state nobody moved answers
    /// *ours*, and would file a tenant's session, its workspace and
    /// everything the agent writes in the control plane's own organisation.
    ///
    /// **It cannot disagree with the handle that read it.** Every read of
    /// `schedules` on the default path is held to one organisation by
    /// `org_isolation`, so a row that came back at all came back from the
    /// organisation this names. See [`crate::org::of_schedule_row`].
    pub org: crate::org::Org,
    pub owner_id: String,
    pub created_by: String,
    pub from_session_id: Option<String>,
    pub name: String,
    pub spec: serde_json::Value,
    pub pins: serde_json::Value,
    pub approved_by: Option<String>,
    pub approved_at: Option<chrono::DateTime<chrono::Utc>>,
    pub revision: i32,
    pub active: bool,
    pub paused_reason: Option<String>,
    pub delete_clean_runs: bool,
    pub max_runtime_secs: i64,
    pub needs_you_secs: i64,
    pub created_at: chrono::DateTime<chrono::Utc>,
    pub updated_at: chrono::DateTime<chrono::Utc>,
}

fn schedule_from_row(r: &sqlx::postgres::PgRow) -> ScheduleRow {
    ScheduleRow {
        id: ScheduleId::from_stored(r.get::<String, _>("id")),
        org: crate::org::of_schedule_row(r.get::<String, _>("org_id")),
        owner_id: r.get("owner_id"),
        created_by: r.get("created_by"),
        from_session_id: r.get("from_session_id"),
        name: r.get("name"),
        spec: r.get("spec"),
        pins: r.get("pins"),
        approved_by: r.get("approved_by"),
        approved_at: r.get("approved_at"),
        revision: r.get("revision"),
        active: r.get("active"),
        paused_reason: r.get("paused_reason"),
        delete_clean_runs: r.get("delete_clean_runs"),
        // Defaulted rather than unwrapped: the column is `not null` with a
        // default, so this only fires for a build reading a row it wrote
        // itself, and a panic in the sweep over an interval is a poor trade.
        max_runtime_secs: r.get::<Option<i64>, _>("max_runtime_secs").unwrap_or(7200),
        needs_you_secs: r.get::<Option<i64>, _>("needs_you_secs").unwrap_or(900),
        created_at: r.get("created_at"),
        updated_at: r.get("updated_at"),
    }
}

/// One trigger's row.
#[derive(Debug, Clone)]
pub struct TriggerRow {
    pub id: TriggerId,
    pub schedule_id: ScheduleId,
    pub kind: String,
    pub config: serde_json::Value,
    pub enabled: bool,
    pub next_fire_at: Option<chrono::DateTime<chrono::Utc>>,
}

fn trigger_from_row(r: &sqlx::postgres::PgRow) -> TriggerRow {
    TriggerRow {
        id: TriggerId::from_stored(r.get::<String, _>("id")),
        schedule_id: ScheduleId::from_stored(r.get::<String, _>("schedule_id")),
        kind: r.get("kind"),
        config: r.get("config"),
        enabled: r.get("enabled"),
        next_fire_at: r.get("next_fire_at"),
    }
}

/// A trigger that wants a run, and whether its schedule is already busy.
#[derive(Debug, Clone)]
pub struct DueTrigger {
    pub trigger_id: TriggerId,
    pub schedule_id: ScheduleId,
    pub kind: String,
    pub config: serde_json::Value,
    pub due_at: Option<chrono::DateTime<chrono::Utc>>,
    pub owner_id: String,
    pub revision: i32,
    /// **Whose schedule this is**, off the `schedules` row the sweep is
    /// already joined to.
    ///
    /// An [`crate::org::Org`] and not a `String`, so the clock cannot reach a
    /// tenant's rows without having resolved one — `crate::org::Home::fixed`
    /// takes an `Org`, and `Org` has no public constructor. The sweep itself
    /// is deployment-wide and has to be; everything the clock does *with* a
    /// trigger happens in this organisation. See
    /// [`crate::org::of_schedule_row`].
    pub org: crate::org::Org,
    /// Whether a run of this schedule is still in flight. A run parked at a
    /// question is not.
    pub busy: bool,
}

/// One run's row, as stored.
#[derive(Debug, Clone)]
pub struct RunRow {
    pub id: ScheduleRunId,
    pub schedule_id: ScheduleId,
    pub fire_at: chrono::DateTime<chrono::Utc>,
    pub revision: i32,
    pub state: String,
    pub outcome: Option<String>,
    pub detail: Option<String>,
    pub summary: Option<String>,
    pub session_id: Option<SessionId>,
    pub host_name: Option<String>,
    pub source: String,
    pub error_code: Option<String>,
    pub workspace_kept: bool,
    pub launched_at: Option<chrono::DateTime<chrono::Utc>>,
    pub ended_at: Option<chrono::DateTime<chrono::Utc>>,
}

fn run_from_row(r: &sqlx::postgres::PgRow) -> RunRow {
    RunRow {
        id: ScheduleRunId::from_stored(r.get::<String, _>("id")),
        schedule_id: ScheduleId::from_stored(r.get::<String, _>("schedule_id")),
        fire_at: r.get("fire_at"),
        revision: r.get("revision"),
        state: r.get("state"),
        outcome: r.get("outcome"),
        detail: r.get("detail"),
        summary: r.get("summary"),
        session_id: r
            .get::<Option<String>, _>("session_id")
            .map(SessionId::from_stored),
        host_name: r.get("host_name"),
        source: r.get("source"),
        error_code: r.get("error_code"),
        workspace_kept: r.get("workspace_kept"),
        launched_at: r.get("launched_at"),
        ended_at: r.get("ended_at"),
    }
}

/// A run the sweep still has something to do about, with the two deadlines
/// from its schedule already in hand.
#[derive(Debug, Clone)]
pub struct LiveRun {
    pub id: ScheduleRunId,
    pub schedule_id: ScheduleId,
    /// **Whose run this is**, off the `schedules` row this read is joined to.
    ///
    /// The settle phases are the other half of the clock, and they have the
    /// same deficit the due phase had: `schedule_runs` carries no `org_id`,
    /// but [`RUN_WORK`] joins `schedules`, which does — so on the
    /// installation's handle `org_isolation` dropped every tenant's run and
    /// the sweep saw none of them. A tenant's run would have been launched
    /// and then never settled, never reconciled, and never torn down: `busy`
    /// would stay true for ever and the schedule would fire exactly once in
    /// its life.
    ///
    /// So the sweep's reads are deployment-wide and this is what
    /// `AppState::acting_in` is handed for each row. See
    /// [`crate::org::of_schedule_row`].
    pub org: crate::org::Org,
    pub session_id: Option<SessionId>,
    pub state: String,
    /// What a finished run left, by name. Read rather than re-derived when a
    /// run's line is composed a second time, because classifying costs a
    /// round trip to the machine and the answer is already written down.
    pub outcome: Option<String>,
    pub detail: Option<String>,
    pub fire_at: chrono::DateTime<chrono::Utc>,
    pub claimed_at: chrono::DateTime<chrono::Utc>,
    pub launched_at: Option<chrono::DateTime<chrono::Utc>>,
    pub ended_at: Option<chrono::DateTime<chrono::Utc>>,
    pub source: String,
    pub owner_id: String,
    pub delete_clean_runs: bool,
    pub max_runtime_secs: i64,
    pub needs_you_secs: i64,
}

/// A connection string without its password, for a message someone will paste.
fn redacted(url: &str) -> String {
    match (url.find("://"), url.find('@')) {
        (Some(scheme), Some(at)) if at > scheme => {
            format!("{}://…@{}", &url[..scheme], &url[at + 1..])
        }
        _ => url.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A database with somebody in it.
    ///
    /// Every table that matters now has an owner and a foreign key to enforce
    /// it, so a test that inserts a session needs an account for it to belong
    /// to — the same account the first boot creates.
    async fn db_with_user() -> (Db, String) {
        Db::open_for_test_owned().await.unwrap()
    }

    /// A second account, for the questions that only have an answer when
    /// there are two people.
    async fn a_colleague(db: &Db, username: &str) -> String {
        let accounts = crate::accounts::Accounts::new(db.pool().clone());
        let org = crate::org::Org::resolved(db.org().await.unwrap());
        accounts
            .create_user(
                &org,
                username,
                &format!("{username}@example.com"),
                "member",
                crate::billing::seats::Allowance::Unlimited,
            )
            .await
            .unwrap()
            .0
            .id
            .as_str()
            .to_string()
    }

    /// **The predicate three handlers were missing.**
    ///
    /// `repo_of` answers for the person who asked, so an id belonging to
    /// somebody else is `None` — which is what makes it safe to hand it an id
    /// straight out of a request body. `repo` deliberately still answers for
    /// both, because the paths that call it have no person to ask about.
    #[tokio::test]
    async fn a_repository_is_only_found_by_the_person_whose_it_is() {
        let (db, mine) = db_with_user().await;
        let theirs = a_colleague(&db, "colleague").await;

        let ours = db
            .ensure_repo(
                "ours",
                "git@example.com:a/ours.git",
                None,
                None,
                &mine,
                None,
            )
            .await
            .unwrap();
        let hers = db
            .ensure_repo(
                "hers",
                "git@example.com:b/hers.git",
                None,
                None,
                &theirs,
                None,
            )
            .await
            .unwrap();

        assert_eq!(
            db.repo_of(&mine, &ours.id).await.unwrap().map(|r| r.id),
            Some(ours.id.clone()),
            "my own, found"
        );
        assert!(
            db.repo_of(&mine, &hers.id).await.unwrap().is_none(),
            "somebody else's does not exist as far as I am concerned"
        );
        assert!(
            db.repo_of(&theirs, &ours.id).await.unwrap().is_none(),
            "and the question is not one-sided"
        );
        assert!(
            db.repo(&hers.id).await.unwrap().is_some(),
            "the unfiltered lookup still answers, for the paths with nobody to ask about"
        );
    }

    /// Nobody is a person, and `None` is the only safe answer.
    ///
    /// With authentication off there is no owner, and every other repository
    /// read in this product already refuses for the same reason. A lookup that
    /// fell open here would make the unfiltered one reachable again by passing
    /// an empty string.
    #[tokio::test]
    async fn a_repository_belongs_to_nobody_who_is_not_somebody() {
        let (db, mine) = db_with_user().await;
        let ours = db
            .ensure_repo(
                "ours",
                "git@example.com:a/ours.git",
                None,
                None,
                &mine,
                None,
            )
            .await
            .unwrap();

        assert!(db.repo_of("", &ours.id).await.unwrap().is_none());
        assert!(db.repo_of("u_nobody", &ours.id).await.unwrap().is_none());
    }

    /// Publish a page, as the real path does.
    async fn publish(db: &Db, who: &str, slug: &str, body: &[u8]) -> ft_core::ArtifactId {
        let org = crate::org::Org::resolved(db.org().await.unwrap());
        let files = vec![(
            "index.html".to_string(),
            "text/html; charset=utf-8".to_string(),
            body.to_vec(),
        )];
        db.publish_artifact(
            who,
            org.as_str(),
            slug,
            slug,
            "index.html",
            &files,
            None,
            None,
        )
        .await
        .unwrap()
        .0
    }

    async fn current_version(db: &Db, id: &ft_core::ArtifactId) -> String {
        db.artifact_current(id).await.unwrap().unwrap().id
    }

    /// The picture goes in and comes back, named by the version it is of.
    #[tokio::test]
    async fn a_poster_is_kept_and_read_back() {
        let (db, who) = db_with_user().await;
        let id = publish(&db, &who, "pricing", b"<html>one</html>").await;
        let version = current_version(&db, &id).await;

        assert!(db.artifact_poster(&id).await.unwrap().is_none());
        assert!(db
            .set_artifact_poster(&version, b"\x89PNG...")
            .await
            .unwrap());

        let (named, bytes) = db.artifact_poster(&id).await.unwrap().unwrap();
        assert_eq!(named, version, "the poster is named by its own version");
        assert_eq!(bytes, b"\x89PNG...");
    }

    /// Two clients looking at the same library both notice the gap and both
    /// render. The second write is a no-op rather than a conflict, and the
    /// first picture stands.
    #[tokio::test]
    async fn a_second_photograph_does_not_replace_the_first() {
        let (db, who) = db_with_user().await;
        let id = publish(&db, &who, "pricing", b"<html>one</html>").await;
        let version = current_version(&db, &id).await;

        assert!(db.set_artifact_poster(&version, b"first").await.unwrap());
        assert!(
            !db.set_artifact_poster(&version, b"second").await.unwrap(),
            "somebody got there first, and that is not a failure"
        );
        assert_eq!(db.artifact_poster(&id).await.unwrap().unwrap().1, b"first");
    }

    /// **The staleness bug, held down.**
    ///
    /// A republish mints a version, and the new one has no picture — which is
    /// the signal to take another. If this ever came back true the library
    /// would go on drawing the previous version with nothing to say so.
    #[tokio::test]
    async fn republishing_leaves_the_new_version_without_a_picture() {
        let (db, who) = db_with_user().await;
        let id = publish(&db, &who, "pricing", b"<html>one</html>").await;
        let first = current_version(&db, &id).await;
        db.set_artifact_poster(&first, b"a picture of one")
            .await
            .unwrap();
        assert!(db.artifacts_of(&who).await.unwrap()[0].has_poster);

        publish(&db, &who, "pricing", b"<html>two</html>").await;
        let second = current_version(&db, &id).await;
        assert_ne!(second, first, "different bytes are a different version");

        assert!(db.artifact_poster(&id).await.unwrap().is_none());
        let row = &db.artifacts_of(&who).await.unwrap()[0];
        assert_eq!(row.version, 2);
        assert!(!row.has_poster, "v2 has not been photographed yet");
    }

    /// Republishing the same bytes is not a version, so the picture survives —
    /// the client polls and can be wrong in either direction.
    #[tokio::test]
    async fn republishing_the_same_page_keeps_its_picture() {
        let (db, who) = db_with_user().await;
        let id = publish(&db, &who, "pricing", b"<html>one</html>").await;
        let version = current_version(&db, &id).await;
        db.set_artifact_poster(&version, b"a picture")
            .await
            .unwrap();

        publish(&db, &who, "pricing", b"<html>one</html>").await;

        assert_eq!(current_version(&db, &id).await, version);
        assert!(db.artifacts_of(&who).await.unwrap()[0].has_poster);
    }

    /// A version id alone is not permission to write to it.
    #[tokio::test]
    async fn a_version_nobody_can_see_cannot_be_photographed() {
        let (db, who) = db_with_user().await;
        let id = publish(&db, &who, "pricing", b"<html>one</html>").await;
        let version = current_version(&db, &id).await;

        assert_eq!(
            db.artifact_version_visible_to(&who, &version)
                .await
                .unwrap(),
            Some(id.as_str().to_string())
        );
        assert!(db
            .artifact_version_visible_to(&who, "arv_nothing")
            .await
            .unwrap()
            .is_none());
        assert!(db
            .artifact_version_visible_to("u_somebody_else", &version)
            .await
            .unwrap()
            .is_none());
    }

    /// A turn's bill, written down and read back.
    ///
    /// The half of the write path with a database in it. Everything on the
    /// usage page until now was seeded straight into the table, which proves
    /// the reading and nothing about the writing — so this drives
    /// `record_consumption` the way `fleet` does and checks what landed.
    ///
    /// Four things it is here to hold:
    ///   * the names are copied in, so the row survives the workspace;
    ///   * a turn fans out to one row per model;
    ///   * an agent that reports no breakdown still bills, against whatever it
    ///     was last told to run;
    ///   * the same turn arriving twice does not bill twice.
    async fn a_session(db: &Db, who: &str) -> String {
        let org = crate::org::Org::resolved(db.org().await.unwrap());
        sqlx::query(
            "INSERT INTO hosts (id, org_id, name, state, compute, path, created_by)
             VALUES ('h_w', $1, 'mac', 'Online', '{}'::jsonb, 'u.admin'::ltree, $2)",
        )
        .bind(org.as_str())
        .bind(who)
        .execute(db.pool())
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO workspaces (id, created_by, host_id, org_id, name, path, repo, branch,
                                     task_key, task_provider, task_url)
             SELECT 'w_w', $1, h.id, h.org_id, 'agent/usage', 'u.admin'::ltree, 'acme/web', 'main',
                    'github:acme/web#5138', 'github', 'https://github.com/acme/web/issues/5138'
               FROM hosts h WHERE h.id = 'h_w'",
        )
        .bind(who)
        .execute(db.pool())
        .await
        .unwrap();
        // `number` and `org_id` are spelled out because the column no longer
        // has a default to fall back on: `20261204120000` dropped it with the
        // sequence, so that claiming a number through the per-organisation
        // counter is the only way to get one.
        sqlx::query(
            "INSERT INTO sessions
               (id, user_id, workspace_id, org_id, title, prompt, agent, status, number)
             SELECT 's_w', $1, w.id, w.org_id, 'Usage tracking', 'do it', 'claude', 'Working', 1
               FROM workspaces w WHERE w.id = 'w_w'",
        )
        .bind(who)
        .execute(db.pool())
        .await
        .unwrap();
        "s_w".to_string()
    }

    /// Who answered a prompt is recorded, and reads back by the agent's own
    /// request id.
    ///
    /// The half of multiplayer that makes a colleague approving a command
    /// under the owner's identity accountable. Without the record, the only
    /// trace of that approval is a resolved request in a log that cannot say
    /// who resolved it.
    #[tokio::test]
    async fn who_answered_a_prompt_is_recorded_and_reads_back_by_request() {
        let (db, me) = Db::open_for_test_owned().await.unwrap();
        let session = SessionId::from_stored(a_session(&db, me.as_str()).await);

        db.record_act(
            &session,
            me.as_str(),
            "approved",
            Some("req-1"),
            Some("allow"),
        )
        .await
        .unwrap();

        let answered = db.who_answered(&session).await.unwrap();
        let (_slug, name) = answered.get("req-1").expect("the prompt that was answered");
        assert!(!name.is_empty(), "the record must name somebody");

        // **Idempotent per request.** The composer can submit the same answer
        // twice — a double click, a retry after a slow response — and an audit
        // trail that grew a second row for it would report two people
        // approving where one did.
        db.record_act(
            &session,
            me.as_str(),
            "approved",
            Some("req-1"),
            Some("allow"),
        )
        .await
        .unwrap();
        assert_eq!(
            db.who_answered(&session).await.unwrap().len(),
            1,
            "answering the same prompt twice is one act, not two"
        );

        // The bait. A lookup that returned everything it had would pass the
        // assertions above while telling the interface that a prompt nobody
        // has touched was answered.
        assert!(
            !db.who_answered(&session)
                .await
                .unwrap()
                .contains_key("req-never-asked"),
            "a prompt nobody answered must not come back as answered"
        );
    }

    /// **Two hosts, one slug — whose row answers.**
    ///
    /// The report, and the shape of a migration: `acme/web` lived on
    /// github.com, the team moved it to a GitLab they run, and the two rows
    /// now differ in the remote and in the host they name.
    ///
    /// The lookup this replaced took the *oldest* row of the slug and ignored
    /// who was asking. Everything downstream is chosen from the row it
    /// returns: the credential comes from its remote, the connection from its
    /// `connection_id`, the noun on the ship sheet from that connection. So
    /// Bob, working on GitLab, pushed with a GitHub token and was told to
    /// authorize a host his session had nothing to do with.
    /// Opening a request forgets what became of the last one.
    ///
    /// Reported on a Gitea session: a request was opened, merged, and more
    /// work followed. The next request recorded against that checkout
    /// inherited `merged` from the one before it, so a brand-new request was
    /// drawn as already merged until the poller next ran.
    #[tokio::test]
    async fn recording_a_request_clears_the_last_one_s_outcome() {
        let (db, who) = db_with_user().await;
        let session = SessionId::from_stored(a_session(&db, &who).await);

        sqlx::query(
            "INSERT INTO workspace_repos (workspace_id, org_id, path, slug, branch, base, position)
             SELECT w.id, w.org_id, 'infra', 'acme/web', 'agent/x', 'main', 0
               FROM workspaces w WHERE w.id = 'w_w'",
        )
        .execute(db.pool())
        .await
        .unwrap();

        db.set_checkout_pull_request(&session, "infra", "https://host/acme/web/pulls/1")
            .await
            .unwrap();
        db.set_checkout_pull_state(
            &ft_core::WorkspaceId::from_stored("w_w".to_string()),
            "infra",
            ft_core::session::PullState::Merged,
        )
        .await
        .unwrap();

        // The next one is a different request, whatever happened to the last.
        db.set_checkout_pull_request(&session, "infra", "https://host/acme/web/pulls/2")
            .await
            .unwrap();

        let (url, state): (Option<String>, Option<String>) = sqlx::query_as(
            "SELECT pull_request, pull_state FROM workspace_repos
              WHERE workspace_id = 'w_w' AND path = 'infra'",
        )
        .fetch_one(db.pool())
        .await
        .unwrap();

        assert_eq!(url.as_deref(), Some("https://host/acme/web/pulls/2"));
        assert_eq!(state, None, "a new request is not merged");
    }

    #[tokio::test]
    async fn the_row_for_a_slug_is_the_asker_s_own() {
        let (db, ana) = db_with_user().await;
        let org = crate::org::Org::resolved(db.org().await.unwrap());
        let accounts = crate::accounts::Accounts::new(db.pool().clone());
        let bob = accounts
            .create_user(
                &org,
                "bob",
                "bob@example.com",
                "member",
                crate::billing::seats::Allowance::Unlimited,
            )
            .await
            .unwrap()
            .0
            .id
            .as_str()
            .to_string();

        // The GitLab they moved to. `github` is already there — a migration
        // seeds it — and this is the second host that makes the slug
        // ambiguous.
        sqlx::query(
            "INSERT INTO git_connections
                 (id, kind, label, base_url, api_base, git_host, auth, builtin, position)
             VALUES ('gitlab_lab', 'gitlab', 'GitLab (ours)',
                     'https://git.acme.internal', 'https://git.acme.internal/api/v4',
                     'git.acme.internal', 'token', false, 9)",
        )
        .execute(db.pool())
        .await
        .unwrap();

        // Ana connected it first, on github.com.
        let hers = db
            .ensure_repo(
                "acme/web",
                "https://github.com/acme/web.git",
                Some("main"),
                None,
                &ana,
                Some("github"),
            )
            .await
            .unwrap();

        // Bob connected the same slug afterwards, on the GitLab they moved to.
        let his = db
            .ensure_repo(
                "acme/web",
                "https://git.acme.internal/acme/web.git",
                Some("main"),
                None,
                &bob,
                Some("gitlab_lab"),
            )
            .await
            .unwrap();
        assert_ne!(hers.id, his.id, "two rows, one slug");

        // Each is answered with their own, which is the whole fix: Bob's row
        // names GitLab, so his push is credentialed for GitLab.
        let for_bob = db.repo_for("acme/web", &bob).await.unwrap().unwrap();
        assert_eq!(for_bob.id, his.id);
        assert_eq!(for_bob.remote, "https://git.acme.internal/acme/web.git");
        assert_eq!(for_bob.connection_id.as_deref(), Some("gitlab_lab"));

        let for_ana = db.repo_for("acme/web", &ana).await.unwrap().unwrap();
        assert_eq!(for_ana.id, hers.id);
        assert_eq!(for_ana.connection_id.as_deref(), Some("github"));

        // And somebody with no row of their own still gets one rather than
        // nothing — a session can outlive the row it was cut from, and every
        // other slug really does share a remote.
        let carol = accounts
            .create_user(
                &org,
                "carol",
                "carol@example.com",
                "member",
                crate::billing::seats::Allowance::Unlimited,
            )
            .await
            .unwrap()
            .0
            .id;
        let fallback = db
            .repo_for("acme/web", carol.as_str())
            .await
            .unwrap()
            .expect("falls back rather than refusing");
        assert_eq!(fallback.id, hers.id, "the oldest, deterministically");
    }

    #[tokio::test]
    async fn records_what_a_turn_cost() {
        use ft_core::turn::{ModelUsage, Usage};
        let (db, who) = db_with_user().await;
        let session = SessionId::from_stored(a_session(&db, &who).await);

        let model = |name: &str, input: u64, cost: f64| ModelUsage {
            model: name.to_string(),
            input_tokens: input,
            output_tokens: input / 10,
            cache_read_tokens: input * 2,
            cache_write_tokens: 0,
            context_window: None,
            cost_usd: Some(cost),
        };
        let usage = Usage {
            input_tokens: 1_100,
            output_tokens: 110,
            cost_usd: Some(0.061),
            duration_ms: Some(4_200),
            models: vec![
                model("claude-sonnet-5", 1_000, 0.06),
                model("claude-haiku-4-5", 100, 0.001),
            ],
            ..Default::default()
        };

        let wrote = db
            .record_consumption(&session, "turn_1", &usage, None)
            .await
            .unwrap();
        assert_eq!(wrote, 2, "one row per model that ran");

        let rows = sqlx::query(
            "SELECT model, input_tokens, cache_read_tokens, cost_usd::float8 AS cost,
                    workspace_name, session_title, task_key, task_provider, repo_remote,
                    branch, agent, ran_as, path::text AS path, duration_ms
               FROM consumption_events WHERE session_id = 's_w' ORDER BY model",
        )
        .fetch_all(db.pool())
        .await
        .unwrap();
        assert_eq!(rows.len(), 2);

        let haiku = &rows[0];
        assert_eq!(haiku.get::<String, _>("model"), "claude-haiku-4-5");
        assert_eq!(haiku.get::<i64, _>("input_tokens"), 100);
        assert_eq!(haiku.get::<i64, _>("cache_read_tokens"), 200);

        // Every name copied in, because in a minute the workspace may be gone.
        assert_eq!(
            haiku.get::<Option<String>, _>("workspace_name").as_deref(),
            Some("agent/usage")
        );
        assert_eq!(
            haiku.get::<Option<String>, _>("session_title").as_deref(),
            Some("Usage tracking")
        );
        assert_eq!(
            haiku.get::<Option<String>, _>("task_key").as_deref(),
            Some("github:acme/web#5138")
        );
        assert_eq!(
            haiku.get::<Option<String>, _>("task_provider").as_deref(),
            Some("github")
        );
        assert_eq!(
            haiku.get::<Option<String>, _>("repo_remote").as_deref(),
            Some("acme/web")
        );
        assert_eq!(haiku.get::<String, _>("path"), "u.admin");
        assert_eq!(
            haiku.get::<Option<String>, _>("ran_as").as_deref(),
            Some(who.as_str())
        );
        // The turn's duration, not the model's share of it.
        assert_eq!(haiku.get::<Option<i64>, _>("duration_ms"), Some(4_200));

        // The same turn again: a line replayed after a reconnect must not bill
        // a second time.
        let again = db
            .record_consumption(&session, "turn_1", &usage, None)
            .await
            .unwrap();
        assert_eq!(again, 0, "a replayed turn is already paid for");
        let total: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM consumption_events WHERE session_id = 's_w'")
                .fetch_one(db.pool())
                .await
                .unwrap();
        assert_eq!(total, 2);
    }

    #[tokio::test]
    async fn the_two_kinds_of_cache_write_follow_who_wrote() {
        use ft_core::turn::{ModelUsage, Usage};
        let (db, who) = db_with_user().await;
        let session = SessionId::from_stored(a_session(&db, &who).await);

        let wrote_this = |name: &str, write: u64| ModelUsage {
            model: name.to_string(),
            input_tokens: 10,
            output_tokens: 1,
            cache_read_tokens: 0,
            cache_write_tokens: write,
            context_window: None,
            cost_usd: None,
        };
        // The split is stated once for the turn — 4,000 written, four fifths of
        // it for an hour — while the rows are per model. Three quarters of the
        // writing was sonnet's, so three quarters of each kind is sonnet's.
        let usage = Usage {
            cache_write_tokens: Some(4_000),
            cache_write_1h_tokens: Some(3_200),
            cache_write_5m_tokens: Some(800),
            models: vec![
                wrote_this("claude-sonnet-5", 3_000),
                wrote_this("claude-haiku-4-5", 1_000),
            ],
            ..Default::default()
        };
        db.record_consumption(&session, "turn_ttl", &usage, None)
            .await
            .unwrap();

        let rows: Vec<(String, i64, Option<i64>, Option<i64>)> = sqlx::query_as(
            "SELECT model, cache_write_tokens, cache_write_1h_tokens, cache_write_5m_tokens
               FROM consumption_events WHERE turn_id = 'turn_ttl' ORDER BY model",
        )
        .fetch_all(db.pool())
        .await
        .unwrap();
        assert_eq!(
            rows,
            vec![
                ("claude-haiku-4-5".to_string(), 1_000, Some(800), Some(200)),
                ("claude-sonnet-5".to_string(), 3_000, Some(2_400), Some(600)),
            ],
        );
        // Whatever it is apportioned to, the turn's own total survives: a sum
        // over the rows is still the figure the agent reported.
        let (hour, minutes): (i64, i64) = sqlx::query_as(
            "SELECT SUM(cache_write_1h_tokens)::bigint, SUM(cache_write_5m_tokens)::bigint
               FROM consumption_events WHERE turn_id = 'turn_ttl'",
        )
        .fetch_one(db.pool())
        .await
        .unwrap();
        assert_eq!((hour, minutes), (3_200, 800));

        // Codex says nothing about either kind, and NULL says that where a zero
        // would claim it wrote nothing for an hour.
        let silent = Usage {
            input_tokens: 10,
            output_tokens: 1,
            ..Default::default()
        };
        db.record_consumption(&session, "turn_mute", &silent, Some("gpt-5-codex"))
            .await
            .unwrap();
        let said: (Option<i64>, Option<i64>) = sqlx::query_as(
            "SELECT cache_write_1h_tokens, cache_write_5m_tokens
               FROM consumption_events WHERE turn_id = 'turn_mute'",
        )
        .fetch_one(db.pool())
        .await
        .unwrap();
        assert_eq!(said, (None, None));
    }

    /// A turn nobody told us the cost of is recorded as exactly that.
    ///
    /// Every ACP agent today reports how full its context is and nothing about
    /// what it spent — Kimi answers a finished prompt with a stop reason alone
    /// and says in its own source that its engine has no cost data. Dropping
    /// those turns made the sessions invisible rather than unknown: one ran,
    /// finished, was reclaimed, and the page showed no trace of it.
    ///
    /// So the row is written and the zeros in it are disowned by
    /// `tokens_known`. A total is unaffected either way — adding zero changes
    /// no sum — and what is gained is that the page can say how much of the
    /// period it cannot account for.
    #[tokio::test]
    async fn a_turn_whose_agent_reported_no_tokens_is_recorded_as_unknown() {
        use ft_core::turn::Usage;
        let (db, who) = db_with_user().await;
        let session = SessionId::from_stored(a_session(&db, &who).await);

        // What an ACP turn hands back: how full the window is, and nothing else.
        let gauge = Usage {
            context_used: Some(20_237),
            context_window: Some(1_048_576),
            ..Default::default()
        };
        let wrote = db
            .record_consumption(
                &session,
                "turn_acp",
                &gauge,
                Some("kimi-code/kimi-for-coding"),
            )
            .await
            .unwrap();
        assert_eq!(wrote, 1, "a turn that happened is a turn that is recorded");

        let (model, known, tokens): (String, bool, i64) = sqlx::query_as(
            "SELECT model, tokens_known, input_tokens + output_tokens
                  + cache_read_tokens + cache_write_tokens
               FROM consumption_events WHERE turn_id = 'turn_acp'",
        )
        .fetch_one(db.pool())
        .await
        .unwrap();
        // Named for what ran, not for the agent that ran it.
        assert_eq!(model, "kimi-code/kimi-for-coding");
        assert!(!known, "the agent said nothing about tokens");
        assert_eq!(tokens, 0, "and the zeros are placeholders, which is why");

        // A turn that did report is not tarred with it.
        let real = Usage {
            input_tokens: 900,
            output_tokens: 90,
            ..Default::default()
        };
        db.record_consumption(&session, "turn_real", &real, Some("gpt-5-codex"))
            .await
            .unwrap();
        let known: bool = sqlx::query_scalar(
            "SELECT tokens_known FROM consumption_events WHERE turn_id = 'turn_real'",
        )
        .fetch_one(db.pool())
        .await
        .unwrap();
        assert!(known);

        // And the period says how much of itself it cannot speak for.
        let totals = db
            .consumption_totals(
                who.as_str(),
                &Slice {
                    from: chrono::Utc::now() - chrono::Duration::hours(1),
                    to: chrono::Utc::now() + chrono::Duration::hours(1),
                    person: None,
                    team: None,
                    find: None,
                    within: None,
                },
            )
            .await
            .unwrap();
        assert_eq!(totals.turns, 2);
        assert_eq!(totals.unreported_turns, 1);
        assert_eq!(totals.tokens, 990, "the gauge adds nothing to the bill");
        // The fixture session is cut from one, so both turns are its work.
        assert_eq!(totals.tasks, 1);
    }

    #[tokio::test]
    async fn an_agent_that_reports_no_breakdown_still_bills() {
        use ft_core::turn::Usage;
        let (db, who) = db_with_user().await;
        let session = SessionId::from_stored(a_session(&db, &who).await);

        // Codex reports one set of totals and no `modelUsage` at all, so the
        // only statement of what ran is what the session was last told to use.
        let usage = Usage {
            input_tokens: 900,
            output_tokens: 90,
            cost_usd: None,
            ..Default::default()
        };
        let wrote = db
            .record_consumption(&session, "turn_c", &usage, Some("gpt-5-codex"))
            .await
            .unwrap();
        assert_eq!(wrote, 1, "no breakdown is one row, not none");

        let (model, cost): (String, Option<f64>) = sqlx::query_as(
            "SELECT model, cost_usd::float8 FROM consumption_events WHERE turn_id = 'turn_c'",
        )
        .fetch_one(db.pool())
        .await
        .unwrap();
        assert_eq!(model, "gpt-5-codex");
        // NULL, not zero. Codex reports no price and a zero would read as free.
        assert_eq!(cost, None);

        // And with nothing known at all, the agent's own name is a true
        // statement where a guessed model would not be.
        db.record_consumption(&session, "turn_d", &usage, None)
            .await
            .unwrap();
        let fell_back: String =
            sqlx::query_scalar("SELECT model FROM consumption_events WHERE turn_id = 'turn_d'")
                .fetch_one(db.pool())
                .await
                .unwrap();
        assert_eq!(fell_back, "claude", "the agent, since the model is unknown");
    }

    #[tokio::test]
    async fn a_turn_whose_session_is_already_gone_writes_nothing() {
        use ft_core::turn::Usage;
        let (db, who) = db_with_user().await;
        let session = SessionId::from_stored(a_session(&db, &who).await);
        sqlx::query("DELETE FROM workspaces WHERE id = 'w_w'")
            .execute(db.pool())
            .await
            .unwrap();

        // `reclaim.rs` takes a workspace within the minute of its last session
        // ending, and the last turn can land after that. It is one statement
        // against the session, so this writes nothing and says so rather than
        // failing — the caller logs it instead of tearing down the line reader.
        let wrote = db
            .record_consumption(
                &session,
                "turn_late",
                &Usage::default(),
                Some("claude-opus-5"),
            )
            .await
            .unwrap();
        assert_eq!(wrote, 0);
    }

    /// **The retention window hides rows and keeps them**, which is the
    /// whole of what the signup card is promising.
    ///
    /// *Analytics data retention · 6 months* is on the card and
    /// `consumption_events` is the table it names. Three facts have to hold
    /// together and only a real database can show all three:
    ///
    /// * a row inside the window is read;
    /// * a row outside it is not;
    /// * **the row outside it is still there**, so lengthening the window
    ///   gives it back and nothing has been destroyed.
    ///
    /// The third is the one that matters. `reclaim.rs` used to say retention
    /// belonged in `workspaces_to_purge` — the *deleting* route — and taken
    /// there this would have erased the spend ledger the Usage pane reads,
    /// which is the opposite of what the card is selling. A test that only
    /// checked the first two would pass against that build.
    #[tokio::test]
    async fn the_retention_window_hides_old_rows_without_removing_them() {
        let (kept, who) = db_with_user().await;
        let org = crate::org::Org::resolved(kept.org().await.unwrap());

        // Two turns in one session: one from this morning, one from well
        // outside six months.
        for (turn, days_ago) in [("turn_recent", 1_i32), ("turn_ancient", 200)] {
            sqlx::query(
                "INSERT INTO consumption_events (
                     org_id, occurred_at, path, ran_as, workspace_id, workspace_name,
                     session_id, session_title, turn_id, agent, account_id,
                     account_name, model, input_tokens, output_tokens, cost_usd)
                 VALUES ($1, now() - ($2 || ' days')::interval, 'u.admin'::ltree, $3,
                         'w_ret', 'agent/retention', 's_ret', 'Retention', $4,
                         'claude', 'acc', 'An account', 'claude-opus-5', 1000, 100, 0.5)",
            )
            .bind(org.as_str())
            .bind(days_ago.to_string())
            .bind(&who)
            .bind(turn)
            .execute(kept.pool())
            .await
            .unwrap();
        }

        let tokens = |db: &Db| {
            let db = db.clone();
            let org = org.as_str().to_string();
            async move {
                db.token_usage(&org, &["s_ret".to_string()])
                    .await
                    .unwrap()
                    .first()
                    .map(|(_, n)| *n)
                    .unwrap_or_default()
            }
        };

        // **The control, and it is the self-hoster's deployment.** No window
        // means no predicate at all, so both turns are read — 2 × 1100.
        assert_eq!(
            tokens(&kept).await,
            2200,
            "a deployment with no window stopped seeing its own rows"
        );

        // And with six months, only the one inside it.
        let bounded = kept.clone().keeping(Some(180));
        assert_eq!(
            tokens(&bounded).await,
            1100,
            "the window did not bound the read"
        );

        // **The row is still there.** Asked without the window again, and
        // straight at the table, because what a filtered read cannot tell
        // you is whether something was deleted.
        assert_eq!(tokens(&kept).await, 2200, "the window deleted a row");
        let rows: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM consumption_events WHERE session_id = 's_ret'",
        )
        .fetch_one(kept.pool())
        .await
        .unwrap();
        assert_eq!(rows, 2, "a read filter removed rows from the table");

        // And lengthening it gives the data back, which is what makes this
        // reversible in both directions.
        assert_eq!(tokens(&kept.clone().keeping(Some(365))).await, 2200);
    }

    /// Every way of ordering the ledger returns the rows it was asked for.    /// Every way of ordering the ledger returns the rows it was asked for.
    ///
    /// Cheap to write and worth more than it looks. An `ORDER BY` naming a
    /// column the grouping does not select is a query that compiles, type
    /// checks, passes review and then fails at run time — and only for the one
    /// option nobody clicked. That is exactly how "costliest turns" shipped
    /// returning an empty page while the other five were fine.
    ///
    /// So: every dimension, every sort, both directions. 108 queries against
    /// four rows, which is seconds, and it fails loudly the next time a sort
    /// is added that needs something the grouping does not have.
    #[tokio::test]
    async fn every_sort_returns_rows() {
        let (db, who) = db_with_user().await;
        let org = crate::org::Org::resolved(db.org().await.unwrap());

        for n in 0..4 {
            sqlx::query(
                "INSERT INTO consumption_events (
                     org_id, occurred_at, path, ran_as, workspace_id, workspace_name,
                     session_id, session_title, turn_id, task_key, task_provider,
                     repo_remote, agent, account_id, account_name, model,
                     input_tokens, output_tokens, cost_usd)
                 VALUES ($1, now() - ($2 || ' hours')::interval, 'u.admin'::ltree, $3,
                         'w' || $2, 'agent/thing' || $2, 's' || $2, 'Thing ' || $2,
                         't' || $2, 'github:acme/web#' || $2, 'github', 'acme/web',
                         'claude', 'acc', 'An account', $4, 1000, 100, 0.5)",
            )
            .bind(org.as_str())
            .bind(n.to_string())
            .bind(&who)
            .bind(if n % 2 == 0 {
                "claude-opus-5"
            } else {
                "gpt-5-codex"
            })
            .execute(db.pool())
            .await
            .unwrap();
        }

        let slice = Slice {
            from: chrono::Utc::now() - chrono::Duration::days(1),
            to: chrono::Utc::now() + chrono::Duration::days(1),
            person: None,
            team: None,
            find: None,
            within: None,
        };

        for by in [
            Dimension::Task,
            Dimension::Model,
            Dimension::Person,
            Dimension::Repository,
            Dimension::Directory,
            Dimension::Subscription,
            Dimension::Workspace,
        ] {
            for sort in [Sort::Tokens, Sort::Recent, Sort::Breadth, Sort::Name] {
                for dir in [Direction::Desc, Direction::Asc] {
                    let cut = Ledger {
                        by,
                        sort,
                        direction: dir,
                        limit: 25,
                        offset: 0,
                    };
                    let (groups, _, total) = db
                        .consumption_groups(&who, &slice, cut, None)
                        .await
                        .unwrap_or_else(|e| panic!("{by:?} by {sort:?} {dir:?}: {e:#}"));
                    assert!(
                        !groups.is_empty() && total > 0,
                        "{by:?} sorted by {sort:?} {dir:?} came back empty"
                    );
                    // The detail queries run off the page's keys, so an empty
                    // breakdown means the keying is wrong rather than the sort.
                    assert!(
                        groups.iter().any(|g| !g.models.is_empty()),
                        "{by:?} by {sort:?} {dir:?}: no row carried a model split"
                    );
                }
            }
        }
    }

    /// Every second-level grouping, not just the one that used to work.
    ///
    /// `then by` was built for person and nothing else: narrowing meant
    /// setting `Slice::person`, so "by model, then by person" had nowhere to
    /// say which model and came back with no children at all. Six of the seven
    /// groupings silently drew an explanation where the data should have been.
    ///
    /// This is the same shape of guard as `every_sort_returns_rows` above, and
    /// for the same reason: the failure is a SQL that only breaks for some
    /// combinations, at run time, where nothing else looks.
    #[tokio::test]
    async fn every_second_level_narrows_to_its_parent() {
        let (db, who) = db_with_user().await;
        let org = crate::org::Org::resolved(db.org().await.unwrap());

        // Two of everything that can vary, so a second level has something to
        // be a subset of. One person throughout — a second principal is more
        // setup than the assertions need, and `person` as an inner dimension
        // returning one child still proves the narrowing ran.
        for n in 0..8i32 {
            sqlx::query(
                "INSERT INTO consumption_events (
                     org_id, occurred_at, path, ran_as, workspace_id, workspace_name,
                     session_id, session_title, turn_id, task_key, task_provider,
                     repo_remote, agent, account_id, account_name, model,
                     input_tokens, output_tokens, cost_usd)
                 VALUES ($1, now() - ($2::text || ' minutes')::interval, 'u.admin'::ltree, $3,
                         'w' || ($2 % 2), 'agent/thing' || ($2 % 2),
                         's' || ($2 % 2), 'Thing', 't' || $2::text,
                         'github:acme/web#' || ($2 % 2), 'github',
                         'acme/repo' || ($2 % 2), 'claude',
                         'acc' || ($2 % 2), 'Account', $4, 1000, 100, 0.5)",
            )
            .bind(org.as_str())
            .bind(n)
            .bind(who.as_str())
            .bind(if n % 2 == 0 {
                "claude-opus-5"
            } else {
                "claude-haiku-4-5"
            })
            .execute(db.pool())
            .await
            .unwrap();
        }

        let every = [
            Dimension::Task,
            Dimension::Model,
            Dimension::Person,
            Dimension::Repository,
            Dimension::Directory,
            Dimension::Subscription,
            Dimension::Workspace,
        ];
        let when = |within| Slice {
            from: chrono::Utc::now() - chrono::Duration::days(1),
            to: chrono::Utc::now() + chrono::Duration::days(1),
            person: None,
            team: None,
            find: None,
            within,
        };
        let cut = |by| Ledger {
            by,
            sort: Sort::Tokens,
            direction: Direction::Desc,
            limit: 6,
            offset: 0,
        };

        for outer in every {
            // The rows as the page would draw them, to narrow to one of.
            let (parents, _, _) = db
                .consumption_groups(&who, &when(None), cut(outer), None)
                .await
                .unwrap_or_else(|e| panic!("{outer:?}: {e:#}"));
            let parent = parents.first().expect("a ledger to narrow");
            let (parent_key, parent_tokens) = (parent.key.clone(), parent.tokens);

            for inner in every.into_iter().filter(|d| *d != outer) {
                let narrowed = when(Some((outer, parent_key.clone())));
                let (children, _, _) = db
                    .consumption_groups(&who, &narrowed, cut(inner), None)
                    .await
                    .unwrap_or_else(|e| panic!("{outer:?} then {inner:?}: {e:#}"));

                assert!(
                    !children.is_empty(),
                    "{outer:?} then {inner:?} came back with nothing",
                );
                // Narrowed, not merely grouped again: a second level that adds
                // up to more than its parent is the filter having done nothing,
                // which is exactly how this looked before.
                let under: i64 = children.iter().map(|c| c.tokens).sum();
                assert!(
                    under <= parent_tokens,
                    "{outer:?} then {inner:?}: {under} under a parent of {parent_tokens}",
                );
            }
        }
    }

    /// Move a session's status the way production does.
    ///
    /// Through the event log, because that is now the only way a status
    /// changes: `Fleet::set_status` records one of these and broadcasts the
    /// row id. Tests that used to call a direct write were checking a statement
    /// nothing ran any more.
    async fn set_status(
        db: &Db,
        id: &SessionId,
        status: ft_core::SessionStatus,
        note: Option<&str>,
    ) {
        db.record_local_event(
            id,
            &EventKind::StatusChanged {
                status,
                note: note.map(str::to_string),
            },
            chrono::Utc::now(),
        )
        .await
        .unwrap();
    }

    /// Every part of a destination has to survive being stored and read back:
    /// one missing field is a host that connects to a different machine, or to
    /// none.
    #[tokio::test]
    async fn a_host_keeps_every_part_of_its_destination() {
        let (db, _owner) = db_with_user().await;
        let plain = db
            .ensure_test_host("build-box", _owner.as_str())
            .await
            .unwrap();
        let remote = db
            .ensure_host(
                "fire-01",
                Compute::Server {
                    host: "203.0.113.44".into(),
                    user: Some("root".into()),
                    port: Some(2222),
                    key: ft_core::SshKey::File {
                        path: "~/.ssh/fire".into(),
                    },
                    host_key: None,
                },
                _owner.as_str(),
            )
            .await
            .unwrap();

        assert!(matches!(plain.compute, Compute::Server { .. }));
        assert_eq!(
            remote.compute,
            Compute::Server {
                host: "203.0.113.44".into(),
                user: Some("root".into()),
                port: Some(2222),
                key: ft_core::SshKey::File {
                    path: "~/.ssh/fire".into()
                },
                host_key: None,
            }
        );
        assert_eq!(db.hosts().await.unwrap().len(), 2);
    }

    /// The migration that retired the control plane's own container.
    ///
    /// It is the one thing in this change that could destroy the record of
    /// what ran there: `hosts` cascades, so a `delete` here would take the
    /// sessions, the workspaces and the events with it — the evidence of the
    /// incident the feature was removed over. So the statement is run against
    /// rows that point at the retired machine, and nothing may move.
    #[tokio::test]
    async fn retiring_the_local_host_deletes_nothing() {
        let (db, owner) = db_with_user().await;
        // Written the way a version that still had the feature wrote it.
        let host = db
            .ensure_host("localhost", Compute::Local, owner.as_str())
            .await
            .unwrap();
        let session = SessionId::new();
        db.insert_session(
            &session,
            &host.id,
            &owner,
            Some("acme/backend"),
            "What it was doing",
            "do a thing",
            Some("agent/x"),
            Some("main"),
            "ClaudeCode",
            WorkspaceSize::Medium,
            ft_core::Share::Equal,
            &ft_core::Step::plan(true, false),
            None,
        )
        .await
        .unwrap();
        db.record_event(
            &host.id,
            1,
            &session,
            &EventKind::RepoFetched {
                detail: "the line somebody will read back".into(),
            },
            chrono::Utc::now(),
        )
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO secret_access
                 (scope, name, owner, action, reason, at, digest, org_id)
             VALUES ('GIT', 'github.com', $1, 'read', 'cloning', now(), '\\x00', $2)",
        )
        .bind(&owner)
        .bind(db.org().await.unwrap())
        .execute(db.pool())
        .await
        .unwrap();

        let counts = || async {
            let mut counted = Vec::new();
            for table in ["hosts", "sessions", "workspaces", "events", "secret_access"] {
                let n: i64 = sqlx::query_scalar(&format!("SELECT count(*) FROM {table}"))
                    .fetch_one(db.pool())
                    .await
                    .unwrap();
                counted.push((table, n));
            }
            counted
        };

        let before = counts().await;
        assert!(
            before.iter().all(|(_, n)| *n > 0),
            "the test has to have something to lose: {before:?}"
        );

        sqlx::raw_sql(include_str!(
            "../../../migrations/server/20261106120000_retire_local_host.sql"
        ))
        .execute(db.pool())
        .await
        .unwrap();

        assert_eq!(before, counts().await, "the migration deletes nothing");

        // Still readable, which is what makes that session open.
        let read = db.host_by_id(&host.id).await.unwrap().expect("still there");
        assert_eq!(read.compute, Compute::Local);
        assert!(read.drained, "and takes no work");
        assert!(
            db.hosts().await.unwrap().is_empty(),
            "while being in no list"
        );
        assert!(db
            .hosts_for(&owner, Level::Viewer)
            .await
            .unwrap()
            .is_empty());
        assert_eq!(
            db.session(&session).await.unwrap().map(|s| s.title),
            Some("What it was doing".to_string()),
            "and the session still reads"
        );
    }

    #[tokio::test]
    async fn a_host_with_live_sessions_refuses_to_be_forgotten() {
        let (db, owner) = db_with_user().await;
        let host = db
            .ensure_test_host("localhost", owner.as_str())
            .await
            .unwrap();
        let id = SessionId::new();

        db.insert_session(
            &id,
            &host.id,
            &owner,
            Some("acme/backend"),
            "Still going",
            "do a thing",
            Some("agent/x"),
            Some("main"),
            "Shell",
            WorkspaceSize::Medium,
            ft_core::Share::Equal,
            &ft_core::Step::plan(true, false),
            None,
        )
        .await
        .unwrap();

        assert_eq!(
            db.live_sessions_on(&host.id).await.unwrap(),
            vec!["Still going"],
            "removing this host would orphan running work"
        );
    }

    /// Somebody let into one workspace by name, and nothing else.
    ///
    /// This is the case that broke the composer. An exception lives on the
    /// resource and in no directory, so a client holding its directories and
    /// their levels has nothing that mentions it — it drew a text box, took a
    /// message, and the server answered 404. `may_write` comes from the same
    /// predicate that refused the send, so the two cannot disagree.
    #[tokio::test]
    async fn a_viewer_named_on_one_workspace_may_watch_and_not_act() {
        let (db, owner) = db_with_user().await;
        let accounts = crate::accounts::Accounts::new(db.pool().clone());
        let access = crate::access::Access::new(db.pool().clone());
        let org = crate::org::Org::resolved(db.org().await.unwrap());
        let bob = accounts
            .create_user(
                &org,
                "bob",
                "bob@example.test",
                "member",
                crate::billing::seats::Allowance::Unlimited,
            )
            .await
            .unwrap()
            .0
            .id;

        let host = db
            .ensure_test_host("localhost", owner.as_str())
            .await
            .unwrap();
        let id = SessionId::new();
        db.insert_session(
            &id,
            &host.id,
            &owner,
            Some("acme/backend"),
            "Mine",
            "do a thing",
            Some("agent/x"),
            Some("main"),
            "Shell",
            WorkspaceSize::Medium,
            ft_core::Share::Equal,
            &ft_core::Step::plan(true, false),
            None,
        )
        .await
        .unwrap();

        let workspace = db
            .session(&id)
            .await
            .unwrap()
            .unwrap()
            .workspace_id
            .unwrap();

        assert!(
            db.session_of(bob.as_str(), &id).await.unwrap().is_none(),
            "nothing of anybody's is visible before it is shared"
        );

        access
            .set_exception(
                crate::access::FiledKind::Workspace,
                workspace.as_str(),
                bob.as_str(),
                Level::Viewer,
            )
            .await
            .unwrap();

        let seen = db
            .session_of(bob.as_str(), &id)
            .await
            .unwrap()
            .expect("named on it, so he can watch");
        assert!(
            !seen.may_write,
            "and that is the whole of what viewer means"
        );

        assert!(
            db.session_to_work_in(bob.as_str(), &id)
                .await
                .unwrap()
                .is_none(),
            "the same answer from the path that enforces it"
        );

        let mine = db.session_of(&owner, &id).await.unwrap().unwrap();
        assert!(mine.may_write, "their own is still theirs to act in");
    }

    #[tokio::test]
    async fn a_workspace_left_on_the_column_default_still_decodes() {
        // `share` goes to the database through serde, and `Share` renames to
        // camelCase — so a default written in the enum's Rust spelling is a
        // value nothing can read back, and every session in that workspace
        // 500s instead of loading.
        let (db, owner) = db_with_user().await;
        let host = db
            .ensure_test_host("localhost", owner.as_str())
            .await
            .unwrap();
        let id = SessionId::new();

        db.insert_session(
            &id,
            &host.id,
            &owner,
            Some("acme/backend"),
            "Takes its turn",
            "do a thing",
            Some("agent/x"),
            Some("main"),
            "Shell",
            WorkspaceSize::Medium,
            ft_core::Share::Equal,
            &ft_core::Step::plan(true, false),
            None,
        )
        .await
        .unwrap();

        // What a row that predates the column has: nobody wrote the share, so
        // it holds whatever the migration put there.
        sqlx::query("UPDATE workspaces SET share = DEFAULT")
            .execute(&db.pool)
            .await
            .unwrap();

        let session = db.session_of(&owner, &id).await.unwrap().unwrap();
        assert_eq!(
            session.share,
            ft_core::Share::Equal,
            "the default has to be the spelling serde writes"
        );
    }

    #[tokio::test]
    async fn draining_is_separate_from_being_unreachable() {
        // A draining host is still online and still finishing what it has;
        // folding the two together would make its sessions look lost.
        let (db, _owner) = db_with_user().await;
        let host = db
            .ensure_test_host("localhost", _owner.as_str())
            .await
            .unwrap();

        assert!(!db.is_drained(&host.id).await.unwrap());
        db.set_drained(&host.id, true).await.unwrap();
        assert!(db.is_drained(&host.id).await.unwrap());

        let still = db.hosts().await.unwrap();
        assert_eq!(still[0].state, HostState::Unreachable, "state is untouched");
    }

    #[tokio::test]
    async fn registering_a_host_twice_is_harmless() {
        let (db, _owner) = db_with_user().await;
        let first = db
            .ensure_test_host("localhost", _owner.as_str())
            .await
            .unwrap();
        let again = db
            .ensure_test_host("localhost", _owner.as_str())
            .await
            .unwrap();
        assert_eq!(first.id, again.id);
        assert_eq!(db.hosts().await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn a_host_starts_unreachable_until_it_says_hello() {
        let (db, _owner) = db_with_user().await;
        let host = db
            .ensure_test_host("localhost", _owner.as_str())
            .await
            .unwrap();
        assert_eq!(host.state, HostState::Unreachable);

        assert_eq!(
            host.docker.status,
            ft_core::DockerStatus::Unknown,
            "nobody has asked it anything yet"
        );

        db.mark_host_online(
            &host.id,
            "0.1.0",
            8,
            16384,
            &ft_core::DockerState::running("27.0.3"),
        )
        .await
        .unwrap();
        let online = db.host_by_name("localhost").await.unwrap().unwrap();
        assert_eq!(online.state, HostState::Online);
        assert_eq!(online.cpus, Some(8));

        // What the worker said about its machine survives the round trip, so
        // a screen listing hosts can say which of them can run a stack.
        assert_eq!(online.docker, ft_core::DockerState::running("27.0.3"));
        assert!(online.docker.usable());
    }

    /// The answer is re-read every handshake, so a machine that gained or lost
    /// a daemon since last time is described as it is now rather than as it was.
    #[tokio::test]
    async fn what_a_host_can_run_is_replaced_rather_than_accumulated() {
        let (db, _owner) = db_with_user().await;
        let host = db
            .ensure_test_host("localhost", _owner.as_str())
            .await
            .unwrap();

        for state in [
            ft_core::DockerState::absent(),
            ft_core::DockerState::running("27.0.3"),
            ft_core::DockerState::stopped("it died"),
        ] {
            db.mark_host_online(&host.id, "0.1.0", 1, 1024, &state)
                .await
                .unwrap();
            let back = db.host_by_id(&host.id).await.unwrap().unwrap();
            assert_eq!(back.docker, state);
        }
    }

    /// A failure that nobody was watching still has to be readable later.
    #[tokio::test]
    async fn why_a_host_failed_outlives_the_attempt() {
        let (db, _owner) = db_with_user().await;
        let host = db
            .ensure_test_host("fire-01", _owner.as_str())
            .await
            .unwrap();
        assert!(host.diagnosis.is_none(), "nothing has failed yet");

        let told = ft_core::Diagnosis::new(
            ft_core::Cause::WorkerMissing,
            "Firetower isn't installed on that machine.",
        )
        .with_detail("bash: firetower: command not found");
        db.record_diagnosis(&host.id, &told).await.unwrap();

        let stored = db.host_by_id(&host.id).await.unwrap().unwrap();
        assert_eq!(stored.state, HostState::Unreachable);
        let found = stored.diagnosis.expect("it said why");
        assert_eq!(found.cause, ft_core::Cause::WorkerMissing);
        assert_eq!(
            found.detail.as_deref(),
            Some("bash: firetower: command not found"),
            "the raw text is what gets pasted into an issue"
        );
    }

    /// And stops saying it once it stops being true.
    #[tokio::test]
    async fn a_host_that_comes_back_stops_explaining_itself() {
        let (db, _owner) = db_with_user().await;
        let host = db
            .ensure_test_host("fire-01", _owner.as_str())
            .await
            .unwrap();

        db.record_diagnosis(
            &host.id,
            &ft_core::Diagnosis::new(ft_core::Cause::Unreachable, "Nothing answered."),
        )
        .await
        .unwrap();

        db.mark_host_online(&host.id, "0.1.0", 4, 8192, &ft_core::DockerState::absent())
            .await
            .unwrap();

        let back = db.host_by_id(&host.id).await.unwrap().unwrap();
        assert_eq!(back.state, HostState::Online);
        assert!(back.diagnosis.is_none(), "it is answering");
    }

    #[tokio::test]
    async fn a_status_event_updates_the_session_projection() {
        let (db, owner) = db_with_user().await;
        let host = db
            .ensure_test_host("localhost", owner.as_str())
            .await
            .unwrap();
        let id = SessionId::new();
        db.insert_session(
            &id,
            &host.id,
            &owner,
            Some("acme/backend"),
            "Fix",
            "Fix",
            Some("agent/fix"),
            Some("main"),
            "ClaudeCode",
            WorkspaceSize::Medium,
            ft_core::Share::Equal,
            &ft_core::Step::plan(true, false),
            None,
        )
        .await
        .unwrap();

        assert_eq!(
            db.session(&id).await.unwrap().unwrap().status,
            SessionStatus::Starting
        );

        db.record_event(
            &host.id,
            1,
            &id,
            &EventKind::StatusChanged {
                status: SessionStatus::NeedsYou,
                note: None,
            },
            chrono::Utc::now(),
        )
        .await
        .unwrap();

        assert_eq!(
            db.session(&id).await.unwrap().unwrap().status,
            SessionStatus::NeedsYou
        );
    }

    #[tokio::test]
    async fn the_branch_the_worker_actually_used_wins() {
        let (db, owner) = db_with_user().await;
        let host = db
            .ensure_test_host("localhost", owner.as_str())
            .await
            .unwrap();
        let id = SessionId::new();
        db.insert_session(
            &id,
            &host.id,
            &owner,
            Some("acme/backend"),
            "Fix",
            "Fix",
            Some("agent/fix"),
            Some("main"),
            "ClaudeCode",
            WorkspaceSize::Medium,
            ft_core::Share::Equal,
            &ft_core::Step::plan(true, false),
            None,
        )
        .await
        .unwrap();

        // a second session on the same prompt: the worker had to number it
        db.record_event(
            &host.id,
            1,
            &id,
            &EventKind::WorktreeAdded {
                branch: "agent/fix-2".into(),
                repo: None,
                asked_for: None,
            },
            chrono::Utc::now(),
        )
        .await
        .unwrap();

        assert_eq!(
            db.session(&id).await.unwrap().unwrap().branch.as_deref(),
            Some("agent/fix-2")
        );
    }

    #[tokio::test]
    async fn a_replayed_event_is_ignored_rather_than_duplicated() {
        let (db, owner) = db_with_user().await;
        let host = db
            .ensure_test_host("localhost", owner.as_str())
            .await
            .unwrap();
        let id = SessionId::new();
        db.insert_session(
            &id,
            &host.id,
            &owner,
            Some("acme/backend"),
            "Fix",
            "Fix",
            Some("agent/fix"),
            Some("main"),
            "ClaudeCode",
            WorkspaceSize::Medium,
            ft_core::Share::Equal,
            &ft_core::Step::plan(true, false),
            None,
        )
        .await
        .unwrap();

        let kind = EventKind::WorktreeAdded {
            branch: "agent/fix".into(),
            repo: None,
            asked_for: None,
        };
        let now = chrono::Utc::now();

        // a worker replays everything it isn't sure we saw
        db.record_event(&host.id, 7, &id, &kind, now).await.unwrap();
        db.record_event(&host.id, 7, &id, &kind, now).await.unwrap();

        assert_eq!(db.events_since(0).await.unwrap().len(), 1);
    }

    /// Adding a repository to a running session never worked: `position` is
    /// an INT4 and the next one was read as an i64, so sqlx refused the row and
    /// the interface showed the type error rather than a checkout.
    #[tokio::test]
    async fn a_repository_can_be_added_to_a_running_session() {
        let (db, owner) = db_with_user().await;
        let host = db
            .ensure_test_host("localhost", owner.as_str())
            .await
            .unwrap();
        let id = SessionId::new();

        db.insert_session(
            &id,
            &host.id,
            &owner,
            Some("acme/backend"),
            "Fix",
            "fix",
            Some("agent/hello"),
            Some("main"),
            "ClaudeCode",
            WorkspaceSize::Medium,
            ft_core::Share::Equal,
            &ft_core::Step::plan(true, false),
            None,
        )
        .await
        .unwrap();

        let checkout = |slug: &str, path: &str| Checkout {
            repo_id: None,
            slug: slug.into(),
            base: "main".into(),
            branch: "agent/hello".into(),
            path: path.into(),
            trouble: None,
            pull_request: None,
            pull_state: None,
        };

        db.record_checkouts(&id, &[checkout("acme/backend", "backend")])
            .await
            .unwrap();

        db.add_checkout(&id, &checkout("acme/web", "web"))
            .await
            .expect("adding a second repository must work");

        let held = db.session(&id).await.unwrap().unwrap().checkouts;
        assert_eq!(held.len(), 2);
        assert_eq!(held[1].slug, "acme/web", "and it goes after the first");

        // And a third, so the position really is being counted rather than
        // landing on a primary key that happens to be free.
        db.add_checkout(&id, &checkout("acme/docs", "docs"))
            .await
            .unwrap();
        assert_eq!(db.session(&id).await.unwrap().unwrap().checkouts.len(), 3);
    }

    /// The regression that hid for a day: every event covered by a test used
    /// `repo: None`, which skips the query that was reading an INT4 as an i64.
    /// A session that names its repository took the other branch, the
    /// transaction failed, and the event was silently rolled back — so the
    /// branch git actually created never reached the database.
    #[tokio::test]
    async fn a_worktree_event_that_names_its_repository_is_recorded() {
        let (db, owner) = db_with_user().await;
        let host = db
            .ensure_test_host("localhost", owner.as_str())
            .await
            .unwrap();
        let id = SessionId::new();

        db.insert_session(
            &id,
            &host.id,
            &owner,
            Some("acme/backend"),
            "Fix",
            "fix",
            Some("agent/hello"),
            Some("main"),
            "ClaudeCode",
            WorkspaceSize::Medium,
            ft_core::Share::Equal,
            &ft_core::Step::plan(true, false),
            None,
        )
        .await
        .unwrap();

        db.record_checkouts(
            &id,
            &[Checkout {
                repo_id: None,
                slug: "acme/backend".into(),
                base: "main".into(),
                branch: "agent/hello".into(),
                path: "backend".into(),
                trouble: None,
                pull_request: None,
                pull_state: None,
            }],
        )
        .await
        .unwrap();

        // Git had to number it, because another session held the clean name.
        db.record_event(
            &host.id,
            1,
            &id,
            &EventKind::WorktreeAdded {
                branch: "agent/hello-2".into(),
                repo: Some("acme/backend".into()),
                asked_for: Some("agent/hello".into()),
            },
            chrono::Utc::now(),
        )
        .await
        .expect("recording must not fail");

        assert_eq!(
            db.events_since(0).await.unwrap().len(),
            1,
            "the event was dropped"
        );

        // And the correction reached both places that show a branch.
        let session = db.session(&id).await.unwrap().unwrap();
        assert_eq!(session.branch.as_deref(), Some("agent/hello-2"));
        assert_eq!(
            session.checkouts.first().map(|c| c.branch.as_str()),
            Some("agent/hello-2"),
        );
    }

    #[tokio::test]
    async fn a_session_can_have_no_repository_at_all() {
        // A bare agent: somewhere to work, nothing checked out. The columns
        // that describe a checkout are absent rather than empty strings.
        let (db, owner) = db_with_user().await;
        let host = db
            .ensure_test_host("localhost", owner.as_str())
            .await
            .unwrap();
        let id = SessionId::new();

        db.insert_session(
            &id,
            &host.id,
            &owner,
            None,
            "Poke around",
            "have a look",
            None,
            None,
            "Shell",
            WorkspaceSize::Medium,
            ft_core::Share::Equal,
            &ft_core::Step::plan(true, false),
            None,
        )
        .await
        .unwrap();

        let session = db.session(&id).await.unwrap().unwrap();
        assert_eq!(session.repo, None);
        assert_eq!(session.branch, None);
        assert_eq!(session.base, None);
    }

    /// A bare agent that gains a repository has to become an ordinary session.
    ///
    /// It half-worked, which was worse than not working: the checkout landed in
    /// `workspace_repos` and nothing filled in the caption on `workspaces`, so
    /// `Session::repo` stayed none. The diff and the pull request read the
    /// checkouts and were fine; `run_action` reads `repo` and refused every
    /// commit and push with "this session has no repository", about a
    /// repository that was checked out on disk. The work had nowhere to go.
    #[tokio::test]
    async fn adding_a_repository_to_a_bare_agent_names_it() {
        let (db, owner) = db_with_user().await;
        let host = db
            .ensure_test_host("localhost", owner.as_str())
            .await
            .unwrap();
        let id = SessionId::new();

        db.insert_session(
            &id,
            &host.id,
            &owner,
            None,
            "Poke around",
            "have a look",
            None,
            None,
            "Shell",
            WorkspaceSize::Medium,
            ft_core::Share::Equal,
            &ft_core::Step::plan(false, false),
            None,
        )
        .await
        .unwrap();

        db.add_checkout(
            &id,
            &Checkout {
                repo_id: None,
                slug: "acme/backend".into(),
                base: "main".into(),
                branch: "agent/hello".into(),
                path: "backend".into(),
                trouble: None,
                pull_request: None,
                pull_state: None,
            },
        )
        .await
        .unwrap();

        let session = db.session(&id).await.unwrap().unwrap();
        assert_eq!(session.checkouts.len(), 1);
        // The three that decide whether this session may commit, push and be
        // filed under its repository in the rail.
        assert_eq!(session.repo.as_deref(), Some("acme/backend"));
        assert_eq!(session.branch.as_deref(), Some("agent/hello"));
        assert_eq!(session.base.as_deref(), Some("main"));
    }

    /// And the second one does not take the caption off the first.
    ///
    /// The backfill is for a workspace that names nothing. A session that
    /// already names `acme/backend` keeps naming it when the API it calls is
    /// checked out beside it — otherwise adding a repository would quietly
    /// re-file the workspace under whichever one went in last.
    #[tokio::test]
    async fn a_second_repository_leaves_the_caption_on_the_first() {
        let (db, owner) = db_with_user().await;
        let host = db
            .ensure_test_host("localhost", owner.as_str())
            .await
            .unwrap();
        let id = SessionId::new();

        db.insert_session(
            &id,
            &host.id,
            &owner,
            Some("acme/backend"),
            "Fix",
            "fix",
            Some("agent/hello"),
            Some("main"),
            "ClaudeCode",
            WorkspaceSize::Medium,
            ft_core::Share::Equal,
            &ft_core::Step::plan(true, false),
            None,
        )
        .await
        .unwrap();

        db.add_checkout(
            &id,
            &Checkout {
                repo_id: None,
                slug: "acme/web".into(),
                base: "trunk".into(),
                branch: "agent/hello".into(),
                path: "web".into(),
                trouble: None,
                pull_request: None,
                pull_state: None,
            },
        )
        .await
        .unwrap();

        let session = db.session(&id).await.unwrap().unwrap();
        assert_eq!(session.repo.as_deref(), Some("acme/backend"));
        assert_eq!(session.base.as_deref(), Some("main"));
    }

    /// A choice is the person's, so it is kept against the session and not
    /// against whatever happens to be reading its lines at the time.
    #[tokio::test]
    async fn a_choice_is_kept_until_it_is_changed() {
        use ft_core::controls::ControlKind as K;

        let (db, owner) = db_with_user().await;
        let host = db
            .ensure_test_host("localhost", owner.as_str())
            .await
            .unwrap();
        let id = SessionId::new();
        db.insert_session(
            &id,
            &host.id,
            &owner,
            None,
            "A Codex session",
            "go",
            None,
            None,
            "Codex",
            WorkspaceSize::Medium,
            ft_core::Share::Equal,
            &ft_core::Step::plan(false, false),
            None,
        )
        .await
        .unwrap();

        assert!(db.chosen_controls(&id).await.unwrap().is_empty());

        db.remember_control(&id, K::Mode, "never").await.unwrap();
        db.remember_control(&id, K::Model, "gpt-5.6-sol")
            .await
            .unwrap();
        // Changing one's mind replaces the choice rather than adding a second.
        db.remember_control(&id, K::Mode, "untrusted")
            .await
            .unwrap();

        let mut chosen = db.chosen_controls(&id).await.unwrap();
        chosen.sort_by(|a, b| a.1.cmp(&b.1));
        assert_eq!(
            chosen,
            vec![
                (K::Model, "gpt-5.6-sol".to_string()),
                (K::Mode, "untrusted".to_string()),
            ]
        );

        // A row from a version that offered something this one does not is
        // skipped, not fatal: the session still opens with the rest in force.
        sqlx::query(
            "INSERT INTO session_controls (session_id, kind, value, org_id) \
             SELECT s.id, $2, $3, s.org_id FROM sessions s WHERE s.id = $1",
        )
        .bind(id.as_str())
        .bind("telepathy")
        .bind("on")
        .execute(db.pool())
        .await
        .unwrap();
        assert_eq!(db.chosen_controls(&id).await.unwrap().len(), 2);
    }

    #[tokio::test]
    async fn paging_walks_backwards_without_skipping_or_repeating() {
        let (db, owner) = db_with_user().await;
        let host = db
            .ensure_test_host("localhost", owner.as_str())
            .await
            .unwrap();

        for n in 0..5 {
            let id = SessionId::new();
            db.insert_session(
                &id,
                &host.id,
                &owner,
                Some("acme/backend"),
                &format!("Session {n}"),
                "do a thing",
                Some("agent/x"),
                Some("main"),
                "Shell",
                WorkspaceSize::Medium,
                ft_core::Share::Equal,
                &ft_core::Step::plan(true, false),
                None,
            )
            .await
            .unwrap();
        }

        let first = db.sessions_page(&owner, Some(2), None).await.unwrap();
        assert_eq!(first.len(), 2);

        let cursor = first.last().unwrap().id.to_string();
        let second = db
            .sessions_page(&owner, Some(2), Some(&cursor))
            .await
            .unwrap();
        assert_eq!(second.len(), 2);

        let paged: Vec<String> = first
            .iter()
            .chain(second.iter())
            .map(|s| s.id.to_string())
            .collect();

        // The invariant that matters: walking the pages gives exactly what
        // reading the whole list gives, in the same order. Nothing skipped,
        // nothing seen twice.
        let whole: Vec<String> = db
            .sessions_page(&owner, None, None)
            .await
            .unwrap()
            .iter()
            .map(|s| s.id.to_string())
            .collect();

        assert_eq!(paged, whole[..4], "pages should agree with the full list");
        assert_eq!(
            paged.iter().collect::<std::collections::HashSet<_>>().len(),
            4,
            "a page must not repeat what the previous one returned"
        );
    }

    #[tokio::test]
    async fn replay_can_be_narrowed_to_one_session() {
        let (db, owner) = db_with_user().await;
        let host = db
            .ensure_test_host("localhost", owner.as_str())
            .await
            .unwrap();

        // Real sessions, because the log is now read through them: an event
        // belongs to whoever owns the session it is about, and that is how
        // narrowing knows whose it is.
        let mine = SessionId::new();
        let theirs = SessionId::new();
        for id in [&mine, &theirs] {
            db.insert_session(
                id,
                &host.id,
                &owner,
                None,
                "A session",
                "do a thing",
                None,
                None,
                "ClaudeCode",
                WorkspaceSize::Medium,
                ft_core::Share::Equal,
                &[],
                None,
            )
            .await
            .unwrap();
        }

        for (n, id) in [(1, &mine), (2, &theirs), (3, &mine)] {
            db.record_event(
                &host.id,
                n,
                id,
                &EventKind::StatusChanged {
                    status: SessionStatus::Working,
                    note: None,
                },
                chrono::Utc::now(),
            )
            .await
            .unwrap();
        }

        assert_eq!(db.events_since(0).await.unwrap().len(), 3);
        assert_eq!(
            db.events_since_for(&owner, 0, Some(&mine))
                .await
                .unwrap()
                .len(),
            2,
            "narrowing should return only that session's events"
        );
    }

    #[tokio::test]
    async fn the_resume_cursor_only_moves_forward() {
        let (db, owner) = db_with_user().await;
        let host = db
            .ensure_test_host("localhost", owner.as_str())
            .await
            .unwrap();
        let id = SessionId::new();
        db.insert_session(
            &id,
            &host.id,
            &owner,
            Some("r"),
            "t",
            "p",
            Some("b"),
            Some("main"),
            "Shell",
            WorkspaceSize::Medium,
            ft_core::Share::Equal,
            &ft_core::Step::plan(true, false),
            None,
        )
        .await
        .unwrap();
        let kind = EventKind::RepoFetched { detail: "x".into() };

        db.record_event(&host.id, 5, &id, &kind, chrono::Utc::now())
            .await
            .unwrap();
        assert_eq!(db.last_seq(&host.id).await.unwrap(), 5);

        // an out-of-order replay must not rewind us
        db.record_event(&host.id, 2, &id, &kind, chrono::Utc::now())
            .await
            .unwrap();
        assert_eq!(db.last_seq(&host.id).await.unwrap(), 5);
    }

    #[tokio::test]
    async fn repositories_are_deduplicated_per_person() {
        let (db, owner) = db_with_user().await;
        let a = db
            .ensure_repo(
                "acme/backend",
                "git@x:acme/backend",
                Some("main"),
                None,
                owner.as_str(),
                None,
            )
            .await
            .unwrap();
        let b = db
            .ensure_repo(
                "acme/backend",
                "git@x:acme/backend",
                Some("main"),
                None,
                owner.as_str(),
                None,
            )
            .await
            .unwrap();
        assert_eq!(a.id, b.id, "connecting it twice is the same row");
        assert_eq!(db.repos_of(owner.as_str()).await.unwrap().len(), 1);
        assert_eq!(
            a.path.to_string(),
            "u/admin",
            "filed under whoever connected it"
        );
    }

    /// The whole of it, in one test.
    ///
    /// Repositories had no path, so `SELECT * FROM repos` was the list and
    /// everybody got everybody's: a member could see which codebases their
    /// colleagues worked on, read the names of their variables, rewrite their
    /// setup script and delete the row. What made it invisible is that a
    /// repository is *opened* by a personal token, so it looked private from
    /// the outside while being completely public from the inside.
    #[tokio::test]
    async fn one_persons_repositories_are_not_another_persons() {
        let (db, admin) = db_with_user().await;
        let accounts = crate::accounts::Accounts::new(db.pool().clone());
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

        let theirs = db
            .ensure_repo(
                "acme/backend",
                "git@x:acme/backend",
                None,
                None,
                &admin,
                None,
            )
            .await
            .unwrap();

        assert!(
            db.repos_of(ana.as_str()).await.unwrap().is_empty(),
            "a member sees none of the administrator's"
        );
        assert_eq!(db.repos_of(&admin).await.unwrap().len(), 1);

        // The same remote, connected by somebody else, is their own row. The
        // old `(org_id, remote)` unique constraint made this impossible, which
        // is why one row had to serve everybody.
        let hers = db
            .ensure_repo(
                "acme/backend",
                "git@x:acme/backend",
                None,
                None,
                ana.as_str(),
                None,
            )
            .await
            .unwrap();

        assert_ne!(theirs.id, hers.id, "two people, two rows");
        assert_eq!(hers.path.to_string(), "u/ana");
        assert_eq!(db.repos_of(ana.as_str()).await.unwrap().len(), 1);
        assert_eq!(
            db.repos_of(&admin).await.unwrap().len(),
            1,
            "and hers did not appear in his list"
        );

        // Addressed by slug, each gets their own.
        assert_eq!(
            db.repo_of_slug("acme/backend", ana.as_str())
                .await
                .unwrap()
                .map(|r| r.id),
            Some(hers.id),
        );
    }

    #[tokio::test]
    async fn configuring_an_agent_twice_updates_rather_than_duplicates() {
        let (db, owner) = db_with_user().await;
        db.set_agent_mode(&owner, Agent::ClaudeCode, AgentMode::Subscription, true)
            .await
            .unwrap();
        db.set_agent_mode(&owner, Agent::ClaudeCode, AgentMode::ApiKey, true)
            .await
            .unwrap();

        let modes = db.agent_modes(&owner).await.unwrap();
        assert_eq!(modes.len(), 1);
        assert_eq!(modes[0].1, AgentMode::ApiKey);
    }

    #[tokio::test]
    async fn an_unconfigured_agent_is_absent_not_defaulted() {
        let (db, owner) = db_with_user().await;
        assert!(db.agent_modes(&owner).await.unwrap().is_empty());

        db.set_agent_mode(&owner, Agent::Codex, AgentMode::ApiKey, true)
            .await
            .unwrap();
        db.forget_agent(&owner, Agent::Codex).await.unwrap();
        assert!(db.agent_modes(&owner).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn presence_is_remembered_per_host_and_refreshed_in_place() {
        let (db, _owner) = db_with_user().await;
        let host = db
            .ensure_test_host("localhost", _owner.as_str())
            .await
            .unwrap();

        db.record_presence(
            &host.id,
            &[AgentPresence {
                kind: Agent::ClaudeCode,
                installed: false,
                version: None,
                logged_in: None,
                account: None,
            }],
        )
        .await
        .unwrap();

        db.record_presence(
            &host.id,
            &[AgentPresence {
                kind: Agent::ClaudeCode,
                installed: true,
                version: Some("2.1.44".into()),
                logged_in: Some(true),
                account: Some("someone@example.com · max".into()),
            }],
        )
        .await
        .unwrap();

        let seen = db.presence().await.unwrap();
        assert_eq!(seen.len(), 1, "the second probe replaces the first");
        assert!(seen[0].found.installed);
        assert_eq!(seen[0].found.version.as_deref(), Some("2.1.44"));
        assert_eq!(seen[0].found.logged_in, Some(true));
    }

    #[tokio::test]
    async fn a_host_can_be_renamed_and_keeps_everything_else() {
        let (db, _owner) = db_with_user().await;
        let host = db
            .ensure_host(
                "34.122.172.74",
                Compute::Server {
                    host: "34.122.172.74".into(),
                    user: Some("kevin".into()),
                    port: None,
                    key: ft_core::SshKey::Default,
                    host_key: None,
                },
                _owner.as_str(),
            )
            .await
            .unwrap();

        db.rename_host(&host.id, "fire-02").await.unwrap();

        let after = db.host_by_id(&host.id).await.unwrap().unwrap();
        assert_eq!(after.name, "fire-02");
        assert_eq!(after.id, host.id, "renaming is not replacing");
        assert_eq!(
            after.compute, host.compute,
            "the name is what changed, not where it is"
        );
    }

    /// A session removed while its host was away stays removed.
    ///
    /// The machine knows nothing about it. When it comes back it reports that
    /// session as working, because it is — and applying that would put a ghost
    /// back on the inbox that nobody can get rid of a second time.
    #[tokio::test]
    async fn a_forgotten_session_is_not_resurrected_by_its_host() {
        let (db, owner) = db_with_user().await;
        let host = db
            .ensure_test_host("fire-01", owner.as_str())
            .await
            .unwrap();

        let id = SessionId::new();
        db.insert_session(
            &id,
            &host.id,
            &owner,
            Some("acme/backend"),
            "Fix the flaky test",
            "fix the flaky test",
            None,
            Some("main"),
            "ClaudeCode",
            WorkspaceSize::Medium,
            ft_core::Share::Equal,
            &[],
            None,
        )
        .await
        .unwrap();

        db.forget_session(&id).await.unwrap();

        let gone = db.session(&id).await.unwrap().unwrap();
        assert_eq!(gone.status, ft_core::SessionStatus::Ended);
        assert!(
            gone.forgotten_at.is_some(),
            "removed here, not by the worker"
        );

        // The machine comes back and says what it has always said.
        db.record_event(
            &host.id,
            1,
            &id,
            &EventKind::StatusChanged {
                status: ft_core::SessionStatus::NeedsYou,
                note: Some("What would you like to work on next?".into()),
            },
            chrono::Utc::now(),
        )
        .await
        .unwrap();

        let still = db.session(&id).await.unwrap().unwrap();
        assert_eq!(
            still.status,
            ft_core::SessionStatus::Ended,
            "a removed session does not come back"
        );
        assert_eq!(still.note, None, "and brings no question with it");
    }

    /// What the fleet calls every time a session moves.
    ///
    /// It went untested, and so did the fact that it names a column. When
    /// `forgotten_at` moved to `workspaces` this statement kept asking
    /// `sessions` for it — which postgres answers with an error rather than
    /// with no rows, so every status change since had been thrown away in a
    /// warning nobody reads.
    #[tokio::test]
    async fn a_session_state_is_written_unless_the_workspace_is_gone() {
        let (db, owner) = db_with_user().await;
        let host = db
            .ensure_test_host("fire-01", owner.as_str())
            .await
            .unwrap();

        let id = SessionId::new();
        db.insert_session(
            &id,
            &host.id,
            &owner,
            Some("acme/backend"),
            "Fix the flaky test",
            "fix the flaky test",
            None,
            Some("main"),
            "ClaudeCode",
            WorkspaceSize::Medium,
            ft_core::Share::Equal,
            &[],
            None,
        )
        .await
        .unwrap();

        set_status(
            &db,
            &id,
            ft_core::SessionStatus::NeedsYou,
            Some("which one?"),
        )
        .await;

        let moved = db.session(&id).await.unwrap().unwrap();
        assert_eq!(
            moved.status,
            ft_core::SessionStatus::NeedsYou,
            "the status the fleet reported is the status stored"
        );
        assert_eq!(moved.note.as_deref(), Some("which one?"));

        // The note is replaced every time, including with nothing.
        set_status(&db, &id, ft_core::SessionStatus::Working, None).await;
        let back = db.session(&id).await.unwrap().unwrap();
        assert_eq!(back.status, ft_core::SessionStatus::Working);
        assert_eq!(
            back.note, None,
            "an answered question does not stay on the card"
        );

        // Removed here while the host was away: the worker knows nothing about
        // it and goes on reporting, and none of that applies any more.
        db.forget_session(&id).await.unwrap();
        set_status(
            &db,
            &id,
            ft_core::SessionStatus::Working,
            Some("still going"),
        )
        .await;

        let ghost = db.session(&id).await.unwrap().unwrap();
        assert_eq!(
            ghost.status,
            ft_core::SessionStatus::Ended,
            "a forgotten session is not brought back by its host"
        );
        assert_eq!(ghost.note, None);
    }

    /// A status the control plane decides is on the stream like any other.
    ///
    /// The bug this covers: `NeedsYou` from a permission prompt was written
    /// straight to the row, so it reached no client. Every client is fed by the
    /// event log and polls for nothing, which made a blocked agent look idle in
    /// the rail until something happened to refetch the list. A local event has
    /// no host — see the `local_events` migration — so what is asserted here is
    /// that it still lands, still moves the session, and still turns up in a
    /// replay from a cursor.
    #[tokio::test]
    async fn a_status_the_control_plane_decides_is_on_the_stream() {
        let (db, owner) = db_with_user().await;
        let host = db
            .ensure_test_host("fire-01", owner.as_str())
            .await
            .unwrap();

        let id = SessionId::new();
        db.insert_session(
            &id,
            &host.id,
            &owner,
            Some("acme/backend"),
            "Fix the flaky test",
            "fix the flaky test",
            None,
            Some("main"),
            "ClaudeCode",
            WorkspaceSize::Medium,
            ft_core::Share::Equal,
            &[],
            None,
        )
        .await
        .unwrap();

        let before = db.events_since(0).await.unwrap().len() as i64;
        set_status(
            &db,
            &id,
            ft_core::SessionStatus::NeedsYou,
            Some("Write: /tmp/x"),
        )
        .await;

        // The row moved, as the direct write used to manage.
        let moved = db.session(&id).await.unwrap().unwrap();
        assert_eq!(moved.status, ft_core::SessionStatus::NeedsYou);
        assert_eq!(moved.note.as_deref(), Some("Write: /tmp/x"));

        // And — the point — it is in the log a reconnecting client replays.
        let replayed = db.events_since(before).await.unwrap();
        assert!(
            replayed.iter().any(|e| e.session_id == id
                && matches!(
                    &e.kind,
                    EventKind::StatusChanged { status, note }
                        if *status == ft_core::SessionStatus::NeedsYou
                            && note.as_deref() == Some("Write: /tmp/x")
                )),
            "a blocked agent has to be on the stream, or no screen hears about it"
        );
    }

    /// `(Ended, _) => false`, held where both paths now run.
    ///
    /// This guard used to be on the direct write only, so an event could put a
    /// finished session back to work and disagree with the state machine.
    #[tokio::test]
    async fn nothing_brings_an_ended_session_back() {
        let (db, owner) = db_with_user().await;
        let host = db
            .ensure_test_host("fire-01", owner.as_str())
            .await
            .unwrap();

        let id = SessionId::new();
        db.insert_session(
            &id,
            &host.id,
            &owner,
            Some("acme/backend"),
            "Fix the flaky test",
            "fix the flaky test",
            None,
            Some("main"),
            "ClaudeCode",
            WorkspaceSize::Medium,
            ft_core::Share::Equal,
            &[],
            None,
        )
        .await
        .unwrap();

        set_status(&db, &id, ft_core::SessionStatus::Ended, None).await;
        set_status(
            &db,
            &id,
            ft_core::SessionStatus::Working,
            Some("back to it"),
        )
        .await;

        let still = db.session(&id).await.unwrap().unwrap();
        assert_eq!(
            still.status,
            ft_core::SessionStatus::Ended,
            "nothing escapes the terminal state"
        );
        assert_eq!(still.note, None);
    }

    /// A session, ready to be finished and swept.
    async fn a_run(db: &Db, host: &HostId, owner: &str) -> SessionId {
        let id = SessionId::new();
        db.insert_session(
            &id,
            host,
            owner,
            None,
            "Ask me anything",
            "ask me anything",
            None,
            None,
            "ClaudeCode",
            WorkspaceSize::Medium,
            ft_core::Share::Equal,
            &[],
            None,
        )
        .await
        .unwrap();
        id
    }

    /// The workspace a run belongs to.
    async fn workspace_of(db: &Db, id: &SessionId) -> WorkspaceId {
        db.session(id)
            .await
            .unwrap()
            .unwrap()
            .workspace_id
            .expect("a run always belongs to a workspace")
    }

    async fn lines_held(db: &Db, id: &SessionId) -> i64 {
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM agent_lines WHERE session_id = $1")
            .bind(id.as_str())
            .fetch_one(&db.pool)
            .await
            .unwrap()
    }

    /// The whole point: a workspace that is over stops costing anything.
    #[tokio::test]
    async fn a_finished_workspace_gives_back_what_it_was_holding() {
        let (db, owner) = db_with_user().await;
        let host = db
            .ensure_test_host("fire-01", owner.as_str())
            .await
            .unwrap();
        let id = a_run(&db, &host.id, &owner).await;

        db.record_agent_line(&id, 1, r#"{"type":"assistant"}"#)
            .await
            .unwrap();
        assert_eq!(lines_held(&db, &id).await, 1);

        set_status(&db, &id, ft_core::SessionStatus::Ended, None).await;

        let workspace = workspace_of(&db, &id).await;
        assert_eq!(
            db.workspaces_to_purge(10).await.unwrap(),
            vec![workspace.clone()],
            "every run in it has ended, so there is nothing left to read"
        );

        assert_eq!(db.purge_workspace(&workspace).await.unwrap(), 1);
        assert_eq!(lines_held(&db, &id).await, 0, "the log goes with it");
        assert!(db.session(&id).await.unwrap().is_none());
    }

    /// The one that matters most. Everything else here is recoverable; this is
    /// somebody's work being deleted while they are doing it.
    #[tokio::test]
    async fn a_workspace_still_working_is_left_alone() {
        let (db, owner) = db_with_user().await;
        let host = db
            .ensure_test_host("fire-01", owner.as_str())
            .await
            .unwrap();
        let id = a_run(&db, &host.id, &owner).await;

        set_status(&db, &id, ft_core::SessionStatus::Working, None).await;
        assert!(
            db.workspaces_to_purge(10).await.unwrap().is_empty(),
            "a run in flight is not rubbish"
        );

        // And one ended run beside a live one does not settle it either.
        let second = a_run(&db, &host.id, &owner).await;
        set_status(&db, &second, ft_core::SessionStatus::Ended, None).await;
        let live = workspace_of(&db, &id).await;
        assert!(
            !db.workspaces_to_purge(10).await.unwrap().contains(&live),
            "the workspace is over when all of its work is, not when some is"
        );
    }

    /// A workspace with nothing in it at all is rubbish — and was immortal.
    ///
    /// This used to assert the opposite, to protect "the seconds between
    /// making a workspace and starting anything in it", `NOT EXISTS` over an
    /// empty set being true. There are no such seconds: `insert_session`
    /// writes the workspace and its first session in one transaction and
    /// nothing else makes a workspace, so a committed row is never
    /// legitimately session-less. What the guard actually protected was a row
    /// whose sessions had gone some other way, which nothing could then ever
    /// collect — and with the handler refusing to end a place whose founding
    /// session had ended, nothing could remove it by hand either. One sat on
    /// the reporter's dashboard for nine days.
    ///
    /// Both halves are here, because the second is the one that must never
    /// regress: an empty workspace is collected, and a workspace with a live
    /// session in it is not, however the rest of it has ended.
    #[tokio::test]
    async fn a_workspace_with_no_sessions_left_in_it_is_collected() {
        let (db, owner) = db_with_user().await;
        let host = db
            .ensure_test_host("fire-01", owner.as_str())
            .await
            .unwrap();

        let empty = WorkspaceId::new();
        sqlx::query(
            "INSERT INTO workspaces (id, created_by, host_id, org_id, name, path)
             SELECT $1, $2, h.id, h.org_id, 'nothing left in it',
                    ('u.' || (SELECT slug FROM principals WHERE id = $2) || '.nothing')::ltree
               FROM hosts h WHERE h.id = $3",
        )
        .bind(empty.as_str())
        .bind(&owner)
        .bind(host.id.as_str())
        .execute(&db.pool)
        .await
        .unwrap();

        assert!(
            db.workspaces_to_purge(10).await.unwrap().contains(&empty),
            "a workspace holding no sessions is holding nothing anybody can read"
        );

        // And the half that matters more. A session arriving in it — which is
        // the only state the old guard was written for — takes it straight
        // back out of the sweep's way.
        let live = a_run(&db, &host.id, &owner).await;
        sqlx::query("UPDATE sessions SET workspace_id = $1 WHERE id = $2")
            .bind(empty.as_str())
            .bind(live.as_str())
            .execute(&db.pool)
            .await
            .unwrap();
        set_status(&db, &live, ft_core::SessionStatus::Working, None).await;

        assert!(
            !db.workspaces_to_purge(10).await.unwrap().contains(&empty),
            "somebody is working in it"
        );
    }

    /// Two passes can see the same workspace; the second must be uneventful.
    #[tokio::test]
    async fn purging_the_same_workspace_twice_is_not_an_error() {
        let (db, owner) = db_with_user().await;
        let host = db
            .ensure_test_host("fire-01", owner.as_str())
            .await
            .unwrap();
        let id = a_run(&db, &host.id, &owner).await;
        set_status(&db, &id, ft_core::SessionStatus::Ended, None).await;

        let workspace = workspace_of(&db, &id).await;
        assert_eq!(db.purge_workspace(&workspace).await.unwrap(), 1);
        assert_eq!(db.purge_workspace(&workspace).await.unwrap(), 0);
    }

    /// The delete `destroy_session` does inline, and the live run it must not
    /// touch.
    ///
    /// `purge_finished_workspace` exists so that ending a place that is
    /// already over removes the row while somebody is looking at it, instead of
    /// waiting on the sweep. It carries the sweep's predicate rather than the
    /// caller's view of the place, so this is where that is held: a run that has
    /// not ended refuses the delete, whoever can or cannot see it.
    #[tokio::test]
    async fn a_place_is_only_purged_on_the_way_out_when_nothing_is_running_in_it() {
        let (db, owner) = db_with_user().await;
        let host = db
            .ensure_test_host("fire-01", owner.as_str())
            .await
            .unwrap();
        let first = a_run(&db, &host.id, &owner).await;
        let workspace = workspace_of(&db, &first).await;

        let second = SessionId::new();
        db.insert_run(NewRun {
            id: &second,
            workspace_id: &workspace,
            owner: &owner,
            title: "The one that joined",
            prompt: "",
            agent: "Codex",
            steps: &[],
        })
        .await
        .unwrap();

        set_status(&db, &first, ft_core::SessionStatus::Ended, None).await;
        assert!(
            !db.purge_finished_workspace(&workspace).await.unwrap(),
            "the agent that joined is still working in it"
        );
        assert!(
            db.session(&second).await.unwrap().is_some(),
            "and is still there to work in"
        );

        set_status(&db, &second, ft_core::SessionStatus::Ended, None).await;
        assert!(
            db.purge_finished_workspace(&workspace).await.unwrap(),
            "with the last of them ended there is nothing left to keep"
        );
        assert!(db.session(&first).await.unwrap().is_none());
        assert!(db.session(&second).await.unwrap().is_none());

        assert!(
            !db.purge_finished_workspace(&workspace).await.unwrap(),
            "a place that has already gone is the same nothing to do"
        );
    }

    /// **A run starting while the place is being purged is not deleted with
    /// it.** The one that nearly shipped.
    ///
    /// A single guarded `DELETE` is not enough, and a security review proved it
    /// on this schema. Under READ COMMITTED the delete's `NOT EXISTS` is
    /// answered from the snapshot taken when the statement began, so a session
    /// inserted and not yet committed is invisible to it: the predicate holds,
    /// the delete then blocks on the `FOR KEY SHARE` lock that insert takes on
    /// the parent row, and when the other transaction commits the delete
    /// proceeds on its *old* answer — taking the run that has just arrived, and
    /// its transcript, with no teardown asked of any worker and no debt written
    /// down. The caller is told 202 and somebody else's agent is simply gone.
    ///
    /// `EvalPlanQual` does not save us: it re-checks the qual against a new
    /// version of the *target* row, and the workspace row was never updated —
    /// only locked.
    ///
    /// So the lock is taken first and the delete is a second statement, which
    /// gets its own snapshot. This test is the schedule, held open on a second
    /// connection, and it fails against the single-statement version.
    #[tokio::test]
    async fn a_run_starting_as_the_place_is_purged_survives_it() {
        let (db, owner) = db_with_user().await;
        let host = db
            .ensure_test_host("fire-01", owner.as_str())
            .await
            .unwrap();
        let first = a_run(&db, &host.id, &owner).await;
        let workspace = workspace_of(&db, &first).await;
        set_status(&db, &first, ft_core::SessionStatus::Ended, None).await;

        // Somebody starts another agent in the place — `insert_run`'s own
        // statement — and has not committed yet.
        // **Unguarded, and the reason is about the probe rather than the
        // race.** The loop below asks `pg_stat_activity` whether anybody is
        // blocked on *this* connection, so it has to run on this connection —
        // and PostgreSQL redacts `query` and `wait_event_type` for backends
        // belonging to another user unless you hold `pg_read_all_stats`.
        // Inside a guarded transaction `current_user` is the constrained
        // role, which holds nothing of the kind by design, so the probe would
        // see the purge's row with every interesting column null and time out
        // against a race that was happening perfectly well. Measured on 17.11.
        //
        // The role makes no difference to the race itself: what this
        // transaction contributes is an uncommitted `sessions` insert and the
        // `FOR KEY SHARE` lock it takes on the workspace. `ft-server` has no
        // other `pg_stat_activity` query, so this is the only place it bites.
        let plain = db.pool.unguarded();
        let mut joining = plain.begin().await.unwrap();
        let joined = SessionId::new();
        sqlx::query(
            "INSERT INTO sessions
               (id, user_id, workspace_id, org_id, title, prompt, agent, status,
                steps, created_at, updated_at, number)
             SELECT $1, $2, w.id, w.org_id, 'The one that joined', '', 'Shell', 'Starting',
                    '[]'::jsonb, now(), now(), 9001
               FROM workspaces w WHERE w.id = $3",
        )
        .bind(joined.as_str())
        .bind(&owner)
        .bind(workspace.as_str())
        .execute(&mut *joining)
        .await
        .unwrap();

        // ...while the place is being ended. This blocks on the row lock rather
        // than answering, which is the whole point of it.
        let purging = {
            let db = db.clone();
            let workspace = workspace.clone();
            tokio::spawn(async move { db.purge_finished_workspace(&workspace).await.unwrap() })
        };

        // **Waited for, not slept through.** This used to give the purge 250 ms
        // and hope, which is the one way a test like this fails silently: on a
        // loaded machine the insert commits before the purge ever reaches the
        // row, no two statements overlap, and the assertions below then pass
        // against the very implementation they exist to reject. A race the test
        // does not establish is a race the test does not protect.
        //
        // So the race is observed from the connection holding it open — asking
        // "is anybody waiting on me?" rather than inspecting a table, which
        // needs no third connection and cannot mistake another test's
        // contention for this one's. The deadline is there so that a purge
        // which never arrives is a failure with a sentence rather than a
        // suite that hangs.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            let waiting: bool = sqlx::query_scalar(
                "SELECT EXISTS (
                   SELECT 1 FROM pg_stat_activity
                    WHERE datname = current_database()
                      AND wait_event_type = 'Lock'
                      AND pg_backend_pid() = ANY (pg_blocking_pids(pid)))",
            )
            .fetch_one(&mut *joining)
            .await
            .unwrap();
            if waiting {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "nothing ever blocked on the half-finished insert, so this is not \
                 the schedule this test is about"
            );
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }

        // Now, with the delete demonstrably waiting on it, the run arrives.
        joining.commit().await.unwrap();

        assert!(
            !purging.await.unwrap(),
            "a run arrived while the place was being let go of, so it is not finished"
        );
        assert!(
            db.session(&joined).await.unwrap().is_some(),
            "and the agent somebody just started is still there"
        );
        assert!(
            db.workspaces_to_purge(10)
                .await
                .unwrap()
                .iter()
                .all(|w| w != &workspace),
            "nor is the sweep about to take it instead"
        );
    }

    /// `events.session_id` had no reference at all, so every control-plane
    /// event outlived the session it was about — forever, because nothing
    /// else would ever match it either.
    #[tokio::test]
    async fn no_event_outlives_the_session_it_was_about() {
        let (db, owner) = db_with_user().await;
        let host = db
            .ensure_test_host("fire-01", owner.as_str())
            .await
            .unwrap();
        let id = a_run(&db, &host.id, &owner).await;

        set_status(&db, &id, ft_core::SessionStatus::Ended, None).await;
        let left =
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM events WHERE session_id = $1")
                .bind(id.as_str())
                .fetch_one(&db.pool)
                .await
                .unwrap();
        assert!(left > 0, "the status change is an event; this proves it");

        let workspace = workspace_of(&db, &id).await;
        db.purge_workspace(&workspace).await.unwrap();

        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM events WHERE session_id = $1")
                .bind(id.as_str())
                .fetch_one(&db.pool)
                .await
                .unwrap(),
            0,
            "they go with it now"
        );
    }

    /// `next_session_id` was declared with no `ON DELETE`, so a switch
    /// pointing at a session refused to let that session be deleted — which
    /// took the whole purge down with it, and `DELETE FROM hosts` before that.
    #[tokio::test]
    async fn a_switch_pointing_at_a_run_does_not_refuse_to_let_it_go() {
        let (db, owner) = db_with_user().await;
        let host = db
            .ensure_test_host("fire-01", owner.as_str())
            .await
            .unwrap();
        let from = a_run(&db, &host.id, &owner).await;
        let to = a_run(&db, &host.id, &owner).await;

        let account = format!("aa_{}", SessionId::new());
        sqlx::query(
            "INSERT INTO agent_accounts(id,user_id,org_id,kind,name,mode,credential_key,state,path)
             SELECT $1,u.id,m.org_id,'ClaudeCode','Acme','Subscription',$1,'ready',
                    ('u.' || (SELECT slug FROM principals WHERE id = $2) || '.acme')::ltree
               FROM users u JOIN memberships m ON m.user_id = u.id WHERE u.id = $2",
        )
        .bind(&account)
        .bind(&owner)
        .execute(&db.pool)
        .await
        .unwrap();

        sqlx::query(
            "INSERT INTO agent_account_switches(session_id,org_id,to_account_id,next_session_id,after_line)
             SELECT s.id,s.org_id,$2,$3,0
               FROM sessions s WHERE s.id = $1",
        )
        .bind(from.as_str())
        .bind(&account)
        .bind(to.as_str())
        .execute(&db.pool)
        .await
        .unwrap();

        set_status(&db, &to, ft_core::SessionStatus::Ended, None).await;
        let workspace = workspace_of(&db, &to).await;

        db.purge_workspace(&workspace)
            .await
            .expect("a switch with nowhere to go is a null, not a refusal");

        assert_eq!(
            sqlx::query_scalar::<_, Option<String>>(
                "SELECT next_session_id FROM agent_account_switches WHERE session_id = $1"
            )
            .bind(from.as_str())
            .fetch_one(&db.pool)
            .await
            .unwrap(),
            None
        );
    }

    /// Removing it here leaves a teardown owed on the machine.
    #[tokio::test]
    async fn a_forgotten_session_is_owed_a_teardown_until_it_is_told() {
        let (db, owner) = db_with_user().await;
        let host = db
            .ensure_test_host("fire-01", owner.as_str())
            .await
            .unwrap();

        let id = SessionId::new();
        db.insert_session(
            &id,
            &host.id,
            &owner,
            None,
            "Ask me anything",
            "ask me anything",
            None,
            None,
            "ClaudeCode",
            WorkspaceSize::Medium,
            ft_core::Share::Equal,
            &[],
            None,
        )
        .await
        .unwrap();

        assert!(
            db.owed_cleanup_on(&host.id).await.unwrap().is_empty(),
            "a session nobody removed is nobody's debt"
        );

        db.forget_session(&id).await.unwrap();
        assert_eq!(
            db.owed_cleanup_on(&host.id).await.unwrap(),
            vec![id.clone()]
        );

        db.mark_cleaned(&id).await.unwrap();
        assert!(
            db.owed_cleanup_on(&host.id).await.unwrap().is_empty(),
            "asking twice would kill a session started since"
        );
    }

    /// The place and the work are separate rows now.
    ///
    /// Nothing above the database can tell — a `Session` still arrives whole —
    /// so these assert against the tables directly. They are the reason the
    /// split is worth anything: what they describe is a workspace that could
    /// hold a second session, which the schema previously made impossible.
    #[tokio::test]
    async fn a_session_runs_inside_a_workspace() {
        let (db, owner) = db_with_user().await;
        let host = db
            .ensure_test_host("localhost", owner.as_str())
            .await
            .unwrap();

        let id = SessionId::new();
        db.insert_session(
            &id,
            &host.id,
            &owner,
            Some("acme/backend"),
            "Split the refresh path",
            "split the refresh path out of auth",
            None,
            Some("main"),
            "ClaudeCode",
            WorkspaceSize::Medium,
            ft_core::Share::Equal,
            &[],
            None,
        )
        .await
        .unwrap();

        let session = db.session(&id).await.unwrap().unwrap();

        // The worktree's facts still reach the caller, from the other table.
        assert_eq!(session.host_id, host.id);
        assert_eq!(session.repo.as_deref(), Some("acme/backend"));
        assert_eq!(session.base.as_deref(), Some("main"));

        // And it names the place it runs in.
        assert_eq!(
            session.workspace_id.as_ref().map(|w| w.as_str()),
            Some(id.as_str()),
            "a workspace keeps the id of the session it was split from, so \
             directories and tmux sessions already on a host still match"
        );

        let workspaces: i64 = sqlx::query_scalar("SELECT count(*) FROM workspaces WHERE id = $1")
            .bind(id.as_str())
            .fetch_one(&db.pool)
            .await
            .unwrap();
        assert_eq!(workspaces, 1, "one workspace, holding one session");
    }

    /// What is checked out belongs to the place.
    ///
    /// Two agents in one workspace read the same files out of the same
    /// directories, so the rows hang off the workspace and not off whichever
    /// session happened to ask for them.
    #[tokio::test]
    async fn checkouts_belong_to_the_workspace() {
        let (db, owner) = db_with_user().await;
        let host = db
            .ensure_test_host("localhost", owner.as_str())
            .await
            .unwrap();

        let id = SessionId::new();
        db.insert_session(
            &id,
            &host.id,
            &owner,
            Some("acme/backend"),
            "Two repositories",
            "change the api and the client",
            None,
            Some("main"),
            "ClaudeCode",
            WorkspaceSize::Medium,
            ft_core::Share::Equal,
            &[],
            None,
        )
        .await
        .unwrap();

        db.record_checkouts(
            &id,
            &[Checkout {
                repo_id: None,
                slug: "acme/backend".into(),
                base: "main".into(),
                branch: "agent/two".into(),
                path: String::new(),
                trouble: None,
                pull_request: None,
                pull_state: None,
            }],
        )
        .await
        .unwrap();

        let workspace_id: String =
            sqlx::query_scalar("SELECT workspace_id FROM sessions WHERE id = $1")
                .bind(id.as_str())
                .fetch_one(&db.pool)
                .await
                .unwrap();
        let rows: i64 =
            sqlx::query_scalar("SELECT count(*) FROM workspace_repos WHERE workspace_id = $1")
                .bind(&workspace_id)
                .fetch_one(&db.pool)
                .await
                .unwrap();
        assert_eq!(rows, 1, "the checkout is filed under the workspace");

        // And it still comes back on the session, which is what every screen
        // reads.
        let session = db.session(&id).await.unwrap().unwrap();
        assert_eq!(session.checkouts.len(), 1);
        assert_eq!(session.checkouts[0].branch, "agent/two");
    }

    /// Ending the work marks the place as gone, in both rows.
    ///
    /// They are separate facts now — a session that has ended, and a directory
    /// nobody has torn down — and the teardown debt is read from the second.
    #[tokio::test]
    async fn forgetting_ends_the_session_and_marks_the_workspace() {
        let (db, owner) = db_with_user().await;
        let host = db
            .ensure_test_host("localhost", owner.as_str())
            .await
            .unwrap();

        let id = SessionId::new();
        db.insert_session(
            &id,
            &host.id,
            &owner,
            None,
            "Nothing much",
            "nothing much",
            None,
            None,
            "ClaudeCode",
            WorkspaceSize::Medium,
            ft_core::Share::Equal,
            &[],
            None,
        )
        .await
        .unwrap();

        db.forget_session(&id).await.unwrap();

        let session = db.session(&id).await.unwrap().unwrap();
        assert_eq!(session.status, SessionStatus::Ended);
        assert!(
            session.forgotten_at.is_some(),
            "the caller still sees when it was removed, from the workspace"
        );
        assert_eq!(
            db.owed_cleanup_on(&host.id).await.unwrap(),
            vec![id.clone()],
            "the host is still owed a teardown, now read off the workspace"
        );
    }

    /// A workspace is called after the work, not after a counter.
    ///
    /// `Agent 14` named the agent, which is the least interesting thing about a
    /// branch somebody will come back to tomorrow. The number stays — it is
    /// still a unique handle — it is just no longer what the place is called.
    #[tokio::test]
    async fn a_workspace_is_named_for_its_work() {
        let (db, owner) = db_with_user().await;
        let host = db
            .ensure_test_host("localhost", owner.as_str())
            .await
            .unwrap();

        let named = SessionId::new();
        db.insert_session(
            &named,
            &host.id,
            &owner,
            Some("acme/backend"),
            "Split the refresh path",
            "split the refresh path out of auth",
            Some("agent/auth-refactor"),
            Some("main"),
            "ClaudeCode",
            WorkspaceSize::Medium,
            ft_core::Share::Equal,
            &[],
            Some("auth-refactor"),
        )
        .await
        .unwrap();
        assert_eq!(
            db.session(&named).await.unwrap().unwrap().name,
            "auth-refactor"
        );

        // Nothing to be named after: a bare agent with no branch keeps the
        // old form, because a blank row in the rail would be worse.
        let bare = SessionId::new();
        db.insert_session(
            &bare,
            &host.id,
            &owner,
            None,
            "Ask me",
            "ask me a question",
            None,
            None,
            "ClaudeCode",
            WorkspaceSize::Medium,
            ft_core::Share::Equal,
            &[],
            None,
        )
        .await
        .unwrap();
        let session = db.session(&bare).await.unwrap().unwrap();
        assert_eq!(session.name, format!("Agent {}", session.number));
    }

    /// Renaming names the place, and the work inside it goes on being itself.
    /// The branch is cut from the first line of a prompt, before anybody has
    /// said what the work is. The agent's first turn says, and the branch
    /// moves to match — in both places that show one.
    #[tokio::test]
    async fn a_renamed_branch_reaches_both_places_that_show_one() {
        let (db, owner) = db_with_user().await;
        let host = db
            .ensure_test_host("localhost", owner.as_str())
            .await
            .unwrap();
        let id = SessionId::new();

        db.insert_session(
            &id,
            &host.id,
            &owner,
            Some("acme/backend"),
            "Okay so there is a team",
            "okay so there is a team that is working security design",
            Some("agent/okay-team-working-security"),
            Some("main"),
            "ClaudeCode",
            WorkspaceSize::Medium,
            ft_core::Share::Equal,
            &ft_core::Step::plan(true, false),
            None,
        )
        .await
        .unwrap();

        db.record_checkouts(
            &id,
            &[
                Checkout {
                    repo_id: None,
                    slug: "acme/backend".into(),
                    base: "main".into(),
                    branch: "agent/okay-team-working-security".into(),
                    path: "backend".into(),
                    trouble: None,
                    pull_request: None,
                    pull_state: None,
                },
                Checkout {
                    repo_id: None,
                    slug: "acme/web".into(),
                    base: "main".into(),
                    branch: "agent/okay-team-working-security".into(),
                    path: "web".into(),
                    trouble: None,
                    pull_request: None,
                    pull_state: None,
                },
            ],
        )
        .await
        .unwrap();

        // What the worker reported back, which is what is on disk. Git
        // numbered the second repository's, because somebody else held the
        // clean name there — so the two are written separately rather than
        // from one value.
        db.rename_branches(
            &id,
            &[
                ("backend".into(), "agent/security-design-review".into()),
                ("web".into(), "agent/security-design-review-2".into()),
            ],
        )
        .await
        .unwrap();

        let session = db.session(&id).await.unwrap().unwrap();
        assert_eq!(
            session.branch.as_deref(),
            Some("agent/security-design-review"),
            "the caption follows the first checkout"
        );
        let branches: Vec<&str> = session
            .checkouts
            .iter()
            .map(|c| c.branch.as_str())
            .collect();
        assert_eq!(
            branches,
            vec![
                "agent/security-design-review",
                "agent/security-design-review-2"
            ],
        );

        // The directory is not touched. It was derived from the branch when
        // the workspace was built, and an agent keys its conversation history
        // by working directory — see `ft_core::workspace_name`.
        let paths: Vec<&str> = session.checkouts.iter().map(|c| c.path.as_str()).collect();
        assert_eq!(paths, vec!["backend", "web"]);
    }

    /// Nothing moved is nothing written, rather than a transaction that
    /// rewrites every row with what it already held.
    #[tokio::test]
    async fn renaming_no_branches_writes_nothing() {
        let (db, owner) = db_with_user().await;
        let host = db
            .ensure_test_host("localhost", owner.as_str())
            .await
            .unwrap();
        let id = SessionId::new();

        db.insert_session(
            &id,
            &host.id,
            &owner,
            Some("acme/backend"),
            "Fix",
            "fix",
            Some("agent/fix"),
            Some("main"),
            "ClaudeCode",
            WorkspaceSize::Medium,
            ft_core::Share::Equal,
            &ft_core::Step::plan(true, false),
            None,
        )
        .await
        .unwrap();

        db.rename_branches(&id, &[]).await.unwrap();
        assert_eq!(
            db.session(&id).await.unwrap().unwrap().branch.as_deref(),
            Some("agent/fix")
        );
    }

    #[tokio::test]
    async fn renaming_a_session_renames_its_workspace() {
        let (db, owner) = db_with_user().await;
        let host = db
            .ensure_test_host("localhost", owner.as_str())
            .await
            .unwrap();

        let id = SessionId::new();
        db.insert_session(
            &id,
            &host.id,
            &owner,
            None,
            "Something",
            "something",
            None,
            None,
            "ClaudeCode",
            WorkspaceSize::Medium,
            ft_core::Share::Equal,
            &[],
            Some("first-name"),
        )
        .await
        .unwrap();

        db.rename_session(&id, "second-name", ft_core::NamedBy::Human)
            .await
            .unwrap();
        assert_eq!(db.session(&id).await.unwrap().unwrap().name, "second-name");

        let on_workspace: String = sqlx::query_scalar("SELECT name FROM workspaces WHERE id = $1")
            .bind(id.as_str())
            .fetch_one(&db.pool)
            .await
            .unwrap();
        assert_eq!(
            on_workspace, "second-name",
            "the name lives on the workspace"
        );
    }

    /// Who named a workspace, read back off the row.
    ///
    /// Raw SQL because nothing on [`ft_core::Session`] carries it — see
    /// [`Db::workspace_named_by`], which is the same read with the string
    /// parsed.
    async fn naming(db: &Db, id: &SessionId) -> (Option<String>, bool) {
        let row = sqlx::query(
            "SELECT name_set_by, name_set_at IS NOT NULL AS stamped FROM workspaces WHERE id = $1",
        )
        .bind(id.as_str())
        .fetch_one(&db.pool)
        .await
        .unwrap();
        (row.get("name_set_by"), row.get("stamped"))
    }

    /// A workspace nobody has deliberately named yet says so.
    ///
    /// **Null is the load-bearing value here.** It is what every workspace that
    /// existed before these columns holds, and what a name the desktop derived
    /// from the first line of a prompt leaves behind — so if a fresh workspace
    /// came up stamped, the agent would be blocked on every workspace there is
    /// and the feature would do nothing at all, silently.
    #[tokio::test]
    async fn a_new_workspace_has_nobody_down_as_having_named_it() {
        let (db, owner) = db_with_user().await;
        let host = db
            .ensure_test_host("localhost", owner.as_str())
            .await
            .unwrap();

        let id = SessionId::new();
        db.insert_session(
            &id,
            &host.id,
            &owner,
            None,
            "Something",
            "something",
            None,
            None,
            "ClaudeCode",
            WorkspaceSize::Medium,
            ft_core::Share::Equal,
            &[],
            // A name the way a client derives one: the first line of the
            // prompt, which is not a choice anybody made.
            Some("can you look at why the deploy keeps falling over on"),
        )
        .await
        .unwrap();

        assert_eq!(naming(&db, &id).await, (None, false));
        assert_eq!(db.workspace_named_by(&id).await.unwrap(), None);
    }

    /// The agent names a workspace once; a person names it as often as they
    /// like.
    ///
    /// The whole asymmetry in one test, because the two halves are one
    /// statement and splitting them would let the predicate rot on the side
    /// that was not asserted. In order: the agent claims an unnamed workspace
    /// and the stamp says so; a second agent write is refused and the name does
    /// not move; a person writes over it anyway; and the agent is then refused
    /// for good.
    #[tokio::test]
    async fn an_agent_names_a_workspace_once_and_a_person_whenever_they_want() {
        let (db, owner) = db_with_user().await;
        let host = db
            .ensure_test_host("localhost", owner.as_str())
            .await
            .unwrap();

        let id = SessionId::new();
        db.insert_session(
            &id,
            &host.id,
            &owner,
            None,
            "Something",
            "something",
            None,
            None,
            "ClaudeCode",
            WorkspaceSize::Medium,
            ft_core::Share::Equal,
            &[],
            Some("so when i start a conversation in a new workspace"),
        )
        .await
        .unwrap();

        // The claim.
        assert_eq!(
            db.rename_session(&id, "Staging deploy failures", ft_core::NamedBy::Agent)
                .await
                .unwrap(),
            None,
            "an unnamed workspace is the agent's to name"
        );
        assert_eq!(
            db.session(&id).await.unwrap().unwrap().name,
            "Staging deploy failures"
        );
        assert_eq!(
            naming(&db, &id).await,
            (Some("agent".into()), true),
            "both columns, or `once` is not enforceable"
        );

        // And once is once.
        assert_eq!(
            db.rename_session(&id, "Something else entirely", ft_core::NamedBy::Agent)
                .await
                .unwrap(),
            Some(ft_core::NamedBy::Agent),
            "a second agent write says who had it rather than failing"
        );
        assert_eq!(
            db.session(&id).await.unwrap().unwrap().name,
            "Staging deploy failures",
            "refused means nothing was written"
        );

        // A person is never refused, including over the agent's own name.
        assert_eq!(
            db.rename_session(&id, "Deploys", ft_core::NamedBy::Human)
                .await
                .unwrap(),
            None
        );
        assert_eq!(db.session(&id).await.unwrap().unwrap().name, "Deploys");
        assert_eq!(naming(&db, &id).await, (Some("human".into()), true));

        // Twice, to be sure the human path carries no condition of its own.
        assert_eq!(
            db.rename_session(&id, "Deploy work", ft_core::NamedBy::Human)
                .await
                .unwrap(),
            None,
            "a person may rename as often as they like"
        );

        // And the agent is now shut out permanently, not merely for one turn.
        assert_eq!(
            db.rename_session(&id, "Anything", ft_core::NamedBy::Agent)
                .await
                .unwrap(),
            Some(ft_core::NamedBy::Human),
        );
        assert_eq!(db.session(&id).await.unwrap().unwrap().name, "Deploy work");
    }

    /// A name typed into the web's create form is a choice, and is stamped as
    /// one before the agent has had a turn.
    ///
    /// The one case this feature could otherwise cost somebody their own
    /// input — see `create_session_as`, which calls this.
    #[tokio::test]
    async fn a_name_chosen_at_creation_is_closed_to_the_agent() {
        let (db, owner) = db_with_user().await;
        let host = db
            .ensure_test_host("localhost", owner.as_str())
            .await
            .unwrap();

        let id = SessionId::new();
        db.insert_session(
            &id,
            &host.id,
            &owner,
            None,
            "Something",
            "something",
            None,
            None,
            "ClaudeCode",
            WorkspaceSize::Medium,
            ft_core::Share::Equal,
            &[],
            Some("Q4 billing migration"),
        )
        .await
        .unwrap();
        db.stamp_created_name(&id, ft_core::NamedBy::Human)
            .await
            .unwrap();

        assert_eq!(
            db.workspace_named_by(&id).await.unwrap(),
            Some(ft_core::NamedBy::Human)
        );
        assert_eq!(
            db.rename_session(&id, "Billing", ft_core::NamedBy::Agent)
                .await
                .unwrap(),
            Some(ft_core::NamedBy::Human),
        );
        assert_eq!(
            db.session(&id).await.unwrap().unwrap().name,
            "Q4 billing migration",
            "what they typed is what they keep"
        );
    }

    /// A workspace keeps the id of the session it was split from.
    ///
    /// Load-bearing, and not obviously so. The directory a workspace occupies
    /// on its host was named from that session's id when it was built, and the
    /// worker was never told the workspace id — so starting a *second* agent
    /// there means deriving the same directory name again, from this. If ids
    /// ever stopped matching, a second agent would be launched into a directory
    /// that does not exist, or worse, somebody else's.
    #[tokio::test]
    async fn a_workspace_keeps_its_first_sessions_id() {
        let (db, owner) = db_with_user().await;
        let host = db
            .ensure_test_host("localhost", owner.as_str())
            .await
            .unwrap();

        let id = SessionId::new();
        db.insert_session(
            &id,
            &host.id,
            &owner,
            Some("acme/backend"),
            "Something",
            "something",
            Some("agent/thing"),
            Some("main"),
            "ClaudeCode",
            WorkspaceSize::Medium,
            ft_core::Share::Equal,
            &[],
            None,
        )
        .await
        .unwrap();

        let session = db.session(&id).await.unwrap().unwrap();
        assert_eq!(
            session.workspace_id.as_ref().map(|w| w.as_str()),
            Some(id.as_str()),
        );
    }

    /// A second agent is a second session in one workspace.
    #[tokio::test]
    async fn a_workspace_can_hold_two_agents() {
        let (db, owner) = db_with_user().await;
        let host = db
            .ensure_test_host("localhost", owner.as_str())
            .await
            .unwrap();

        let first = SessionId::new();
        db.insert_session(
            &first,
            &host.id,
            &owner,
            Some("acme/backend"),
            "Split the refresh path",
            "split the refresh path",
            Some("agent/auth"),
            Some("main"),
            "ClaudeCode",
            WorkspaceSize::Medium,
            ft_core::Share::Equal,
            &[],
            Some("auth"),
        )
        .await
        .unwrap();

        let workspace = db
            .session(&first)
            .await
            .unwrap()
            .unwrap()
            .workspace_id
            .unwrap();

        let second = SessionId::new();
        db.insert_run(NewRun {
            id: &second,
            workspace_id: &workspace,
            owner: &owner,
            title: "Codex",
            prompt: "",
            agent: "Codex",
            steps: &[],
        })
        .await
        .unwrap();

        // Two runs, one place — and the second reads the first's worktree back
        // out of the workspace it was told to join.
        let run = db.session(&second).await.unwrap().unwrap();
        assert_eq!(run.workspace_id.as_ref(), Some(&workspace));
        assert_eq!(run.agent, Agent::Codex);
        assert_eq!(
            run.host_id, host.id,
            "the same machine, because it is the same directory"
        );
        assert_eq!(run.branch.as_deref(), Some("agent/auth"));
        assert_eq!(
            run.name, "auth",
            "both runs are in the workspace of that name"
        );

        // And its number is its own: two runs are two things in a list.
        assert_ne!(
            run.number,
            db.session(&first).await.unwrap().unwrap().number
        );

        let held: i64 = sqlx::query_scalar("SELECT count(*) FROM sessions WHERE workspace_id = $1")
            .bind(workspace.as_str())
            .fetch_one(&db.pool)
            .await
            .unwrap();
        assert_eq!(held, 2);
    }

    /// Ending a workspace has to find the agents that are not named after it.
    #[tokio::test]
    async fn a_workspace_knows_the_other_agents_it_has_to_take_with_it() {
        let (db, owner) = db_with_user().await;
        let host = db
            .ensure_test_host("localhost", owner.as_str())
            .await
            .unwrap();

        let first = SessionId::new();
        db.insert_session(
            &first,
            &host.id,
            &owner,
            Some("acme/backend"),
            "Split the refresh path",
            "split the refresh path",
            Some("agent/auth"),
            Some("main"),
            "ClaudeCode",
            WorkspaceSize::Medium,
            ft_core::Share::Equal,
            &[],
            Some("auth"),
        )
        .await
        .unwrap();

        let workspace = db
            .session(&first)
            .await
            .unwrap()
            .unwrap()
            .workspace_id
            .unwrap();

        let mut runs = vec![];
        for agent in ["Codex", "ClaudeCode"] {
            let id = SessionId::new();
            db.insert_run(NewRun {
                id: &id,
                workspace_id: &workspace,
                owner: &owner,
                title: agent,
                prompt: "",
                agent,
                steps: &[],
            })
            .await
            .unwrap();
            runs.push(id);
        }

        let beside = db
            .live_runs_beside(&owner, &workspace, &first)
            .await
            .unwrap();
        assert_eq!(beside.len(), 2, "both of the workspace's other agents");
        for id in &runs {
            assert!(
                beside.iter().any(|f| f == id),
                "{id} should be in {beside:?}"
            );
        }

        // One that has already ended is not ended twice.
        db.forget_session(&runs[0]).await.unwrap();
        let beside = db
            .live_runs_beside(&owner, &workspace, &first)
            .await
            .unwrap();
        assert_eq!(beside, vec![runs[1].clone()]);
    }

    /// Ending one run does not take the other, or the place.
    #[tokio::test]
    async fn ending_one_agent_leaves_the_workspace_and_its_neighbour() {
        let (db, owner) = db_with_user().await;
        let host = db
            .ensure_test_host("localhost", owner.as_str())
            .await
            .unwrap();

        let first = SessionId::new();
        db.insert_session(
            &first,
            &host.id,
            &owner,
            None,
            "One",
            "one",
            None,
            None,
            "ClaudeCode",
            WorkspaceSize::Medium,
            ft_core::Share::Equal,
            &[],
            Some("shared"),
        )
        .await
        .unwrap();
        let workspace = db
            .session(&first)
            .await
            .unwrap()
            .unwrap()
            .workspace_id
            .unwrap();

        let second = SessionId::new();
        db.insert_run(NewRun {
            id: &second,
            workspace_id: &workspace,
            owner: &owner,
            title: "Two",
            prompt: "",
            agent: "Codex",
            steps: &[],
        })
        .await
        .unwrap();

        db.forget_session(&second).await.unwrap();

        assert_eq!(
            db.session(&second).await.unwrap().unwrap().status,
            SessionStatus::Ended
        );
        assert_ne!(
            db.session(&first).await.unwrap().unwrap().status,
            SessionStatus::Ended,
            "ending one agent must not end the one beside it"
        );
    }

    /// Numbers are handed out once and never handed out again.
    ///
    /// Reuse would mean a number written down last week coming back pointing at
    /// somebody else's session, and the inbox is a place people come back to.
    #[tokio::test]
    async fn every_session_gets_its_own_number_and_a_name_from_it() {
        let (db, owner) = db_with_user().await;
        let host = db
            .ensure_test_host("localhost", owner.as_str())
            .await
            .unwrap();

        let mut made = Vec::new();
        for expected in 1..=3 {
            let id = SessionId::new();
            db.insert_session(
                &id,
                &host.id,
                &owner,
                Some("acme/backend"),
                "Ask me question about",
                "ask me a question about this repo",
                None,
                Some("main"),
                "ClaudeCode",
                WorkspaceSize::Medium,
                ft_core::Share::Equal,
                &[],
                None,
            )
            .await
            .unwrap();

            let session = db.session(&id).await.unwrap().unwrap();
            assert_eq!(
                session.number, expected,
                "numbering starts at 1 and counts up, on a fresh install too"
            );
            assert_eq!(
                session.name,
                format!("Agent {}", session.number),
                "a session is called after the number it was given"
            );
            made.push((id, session.number));
        }

        let mut numbers: Vec<i64> = made.iter().map(|(_, n)| *n).collect();
        numbers.sort_unstable();
        numbers.dedup();
        assert_eq!(numbers.len(), 3, "no two sessions share a number");

        // Renaming leaves the number alone: it is what a renamed session can
        // still be traced back to.
        let (id, number) = &made[0];
        db.rename_session(id, "the flaky test", ft_core::NamedBy::Human)
            .await
            .unwrap();

        let after = db.session(id).await.unwrap().unwrap();
        assert_eq!(after.name, "the flaky test");
        assert_eq!(after.number, *number, "the handle does not move");
    }

    /// Somebody else on this Firetower, for the tests that have to prove one
    /// person cannot see another's work.
    ///
    /// Made the way a real one is rather than with an `INSERT`, because a person
    /// now arrives with a `slug` — the label every path of theirs begins with.
    /// Inserted by hand they have nowhere to put a workspace, and the failure
    /// lands at the first `insert_session` rather than here.
    async fn second_user(db: &Db) -> String {
        let accounts = crate::accounts::Accounts::new(db.pool().clone());
        let org = crate::org::Org::resolved(db.org().await.unwrap());
        accounts
            .create_user(
                &org,
                "somebody-else",
                "somebody-else@example.test",
                "admin",
                crate::billing::seats::Allowance::Unlimited,
            )
            .await
            .unwrap()
            .0
            .id
            .as_str()
            .to_string()
    }

    /// Clearing a typed identity brings the host's answer back.
    #[tokio::test]
    async fn clearing_a_typed_identity_lets_the_host_answer_again() {
        let (db, mine) = db_with_user().await;

        db.remember_git_identity(
            &mine,
            "github",
            &ft_proto::Author {
                name: "Typed".into(),
                email: "typed@example.com".into(),
            },
            "set",
        )
        .await
        .unwrap();
        assert_eq!(
            db.git_identity_source(&mine, "github")
                .await
                .unwrap()
                .as_deref(),
            Some("set")
        );

        db.forget_git_identity(&mine, "github").await.unwrap();
        assert_eq!(db.git_identity(&mine, "github").await.unwrap(), None);

        // And the host's answer takes hold again, rather than being refused
        // because a typed one once existed.
        let derived = ft_proto::Author {
            name: "kevinpiac".into(),
            email: "1+kevinpiac@users.noreply.github.com".into(),
        };
        db.remember_git_identity(&mine, "github", &derived, "host")
            .await
            .unwrap();
        assert_eq!(
            db.git_identity(&mine, "github").await.unwrap(),
            Some(derived)
        );
    }

    /// A session belongs to whoever started it, and to nobody else.
    ///
    /// Absent rather than refused: a 403 would confirm that the id names
    /// something, which is the one thing the asker had no way to know.
    #[tokio::test]
    async fn one_persons_session_is_not_another_persons() {
        let (db, mine) = db_with_user().await;
        let theirs = second_user(&db).await;
        let host = db
            .ensure_test_host("localhost", mine.as_str())
            .await
            .unwrap();

        let id = SessionId::new();
        db.insert_session(
            &id,
            &host.id,
            &mine,
            None,
            "Mine",
            "do a thing",
            None,
            None,
            "ClaudeCode",
            WorkspaceSize::Medium,
            ft_core::Share::Equal,
            &[],
            None,
        )
        .await
        .unwrap();

        assert!(db.session_of(&mine, &id).await.unwrap().is_some());
        assert!(
            db.session_of(&theirs, &id).await.unwrap().is_none(),
            "somebody else's session must not be readable"
        );
    }

    /// The lists, too. A leak here is quieter than a fetch: nobody asked for
    /// the row, it simply appeared.
    #[tokio::test]
    async fn the_session_list_holds_only_your_own() {
        let (db, mine) = db_with_user().await;
        let theirs = second_user(&db).await;
        let host = db
            .ensure_test_host("localhost", mine.as_str())
            .await
            .unwrap();

        for owner in [&mine, &theirs] {
            db.insert_session(
                &SessionId::new(),
                &host.id,
                owner,
                None,
                "A session",
                "do a thing",
                None,
                None,
                "ClaudeCode",
                WorkspaceSize::Medium,
                ft_core::Share::Equal,
                &[],
                None,
            )
            .await
            .unwrap();
        }

        assert_eq!(db.sessions(&mine).await.unwrap().len(), 1);
        assert_eq!(db.sessions(&theirs).await.unwrap().len(), 1);
        assert_eq!(db.live_sessions(&mine).await.unwrap().len(), 1);
    }

    /// A child knows its lead, a lead can list its children, and a spawn that
    /// arrives twice finds the child it already made.
    #[tokio::test]
    async fn a_child_remembers_which_session_asked_for_it() {
        let (db, mine) = db_with_user().await;
        let host = db
            .ensure_test_host("localhost", mine.as_str())
            .await
            .unwrap();

        let lead = SessionId::new();
        let child = SessionId::new();
        for (id, title) in [(&lead, "Lead"), (&child, "Child")] {
            db.insert_session(
                id,
                &host.id,
                &mine,
                None,
                title,
                "do a thing",
                None,
                None,
                "ClaudeCode",
                WorkspaceSize::Medium,
                ft_core::Share::Equal,
                &[],
                None,
            )
            .await
            .unwrap();
        }

        // Every session starts as a root.
        assert!(db.parent_of(&child).await.unwrap().is_none());
        assert!(db.children_of(&lead).await.unwrap().is_empty());

        db.set_lineage(&child, &lead, Some("review the diff"), Some("toolu_1"))
            .await
            .unwrap();

        assert_eq!(db.parent_of(&child).await.unwrap(), Some(lead.clone()));
        let children = db.children_of(&lead).await.unwrap();
        assert_eq!(children.len(), 1);
        assert_eq!(children[0].id, child);
        assert_eq!(children[0].parent_id, Some(lead.clone()));
        assert_eq!(children[0].spawn_reason.as_deref(), Some("review the diff"));

        // The same request again is the same child, not a second one.
        let again = db.child_by_req(&lead, "toolu_1").await.unwrap().unwrap();
        assert_eq!(again.id, child);
        assert!(db.child_by_req(&lead, "toolu_2").await.unwrap().is_none());

        // And the lead is still a root, read back through the ordinary path.
        let read = db.session(&lead).await.unwrap().unwrap();
        assert!(read.parent_id.is_none());

        // A child counts as in flight while it is starting or working, and
        // stops counting the moment it is anything else.
        assert_eq!(db.children_in_flight(&lead).await.unwrap(), 1);
        db.record_local_event(
            &child,
            &EventKind::StatusChanged {
                status: SessionStatus::HandedBack,
                note: None,
            },
            chrono::Utc::now(),
        )
        .await
        .unwrap();
        assert_eq!(db.children_in_flight(&lead).await.unwrap(), 0);
    }

    /// A result for a lead that is mid-turn waits, and is handed over once in
    /// the order it arrived.
    #[tokio::test]
    async fn deliveries_wait_and_are_taken_once_in_order() {
        let (db, mine) = db_with_user().await;
        let host = db
            .ensure_test_host("localhost", mine.as_str())
            .await
            .unwrap();
        let lead = SessionId::new();
        db.insert_session(
            &lead,
            &host.id,
            &mine,
            None,
            "Lead",
            "do a thing",
            None,
            None,
            "ClaudeCode",
            WorkspaceSize::Medium,
            ft_core::Share::Equal,
            &[],
            None,
        )
        .await
        .unwrap();

        db.queue_delivery(&lead, None, "first").await.unwrap();
        db.queue_delivery(&lead, None, "second").await.unwrap();

        let taken = db.take_deliveries(&lead).await.unwrap();
        assert_eq!(
            taken
                .iter()
                .map(|(_, body)| body.as_str())
                .collect::<Vec<_>>(),
            ["first", "second"]
        );
        assert!(
            db.take_deliveries(&lead).await.unwrap().is_empty(),
            "a delivery is handed over once"
        );
    }

    /// What a session narrated is as much its owner's as the session is.
    #[tokio::test]
    async fn the_event_log_is_narrowed_to_its_owner() {
        let (db, mine) = db_with_user().await;
        let theirs = second_user(&db).await;
        let host = db
            .ensure_test_host("localhost", mine.as_str())
            .await
            .unwrap();

        let id = SessionId::new();
        db.insert_session(
            &id,
            &host.id,
            &mine,
            None,
            "Mine",
            "do a thing",
            None,
            None,
            "ClaudeCode",
            WorkspaceSize::Medium,
            ft_core::Share::Equal,
            &[],
            None,
        )
        .await
        .unwrap();

        db.record_event(
            &host.id,
            1,
            &id,
            &EventKind::StatusChanged {
                status: SessionStatus::Working,
                note: None,
            },
            chrono::Utc::now(),
        )
        .await
        .unwrap();

        assert_eq!(db.events_since_for(&mine, 0, None).await.unwrap().len(), 1);
        assert_eq!(
            db.events_since_for(&theirs, 0, None).await.unwrap().len(),
            0,
            "somebody else's build steps are not yours to replay"
        );
        assert_eq!(
            db.events_since_for(&theirs, 0, Some(&id))
                .await
                .unwrap()
                .len(),
            0,
            "naming the session directly must not get round it either"
        );
    }

    /// A git identity is one person's answer for one host.
    #[tokio::test]
    async fn a_git_identity_belongs_to_one_person() {
        let (db, mine) = db_with_user().await;
        let theirs = second_user(&db).await;

        let me = ft_proto::Author {
            name: "Kevin".into(),
            email: "kevin@example.com".into(),
        };
        db.remember_git_identity(&mine, "github", &me, "host")
            .await
            .unwrap();

        assert_eq!(db.git_identity(&mine, "github").await.unwrap(), Some(me));
        assert_eq!(db.git_identity(&theirs, "github").await.unwrap(), None);
    }

    /// One somebody typed is never replaced by one read from the host: the
    /// whole reason to type one is that the derived answer was wrong.
    #[tokio::test]
    async fn a_typed_identity_survives_the_host_disagreeing() {
        let (db, mine) = db_with_user().await;

        let typed = ft_proto::Author {
            name: "Kevin Piacentini".into(),
            email: "kevin@work.example".into(),
        };
        db.remember_git_identity(&mine, "github", &typed, "set")
            .await
            .unwrap();

        db.remember_git_identity(
            &mine,
            "github",
            &ft_proto::Author {
                name: "kevinpiac".into(),
                email: "1+kevinpiac@users.noreply.github.com".into(),
            },
            "host",
        )
        .await
        .unwrap();

        assert_eq!(db.git_identity(&mine, "github").await.unwrap(), Some(typed));
    }

    /// A viewer may watch and may not touch.
    ///
    /// The regression this pins: every mutation of a session used to go through
    /// the same read that a viewer passes, so somebody shared a directory to
    /// look in could end the sessions in it. The level a directory was shared
    /// at is the only promise this system makes.
    #[tokio::test]
    async fn a_viewer_can_watch_a_session_and_not_work_in_it() {
        let (db, admin) = db_with_user().await;
        let accounts = crate::accounts::Accounts::new(db.pool().clone());
        let access = crate::access::Access::new(db.pool().clone());
        let vault =
            crate::vault::Vault::new(db.pool().clone(), crate::vault::crypto::RootKey::generate());
        let org = crate::org::Org::resolved(db.org().await.unwrap());
        let admin_id = ft_core::UserId::from_stored(admin.clone());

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

        // Hers to look in, and nothing more.
        let shelf = access
            .create_directory(&org, "Shelf", &admin_id, &[])
            .await
            .unwrap();
        access
            .set_grant(
                shelf.id.as_str(),
                crate::access::SubjectKind::Person,
                ana.as_str(),
                Level::Viewer,
                &admin_id,
            )
            .await
            .unwrap();

        let host = db.ensure_test_host("fire-01", &admin).await.unwrap();
        let id = a_run(&db, &host.id, &admin).await;
        let workspace = workspace_of(&db, &id).await;
        let at = access
            .path_of(crate::access::FiledKind::Workspace, workspace.as_str())
            .await
            .unwrap()
            .unwrap();
        access
            .transfer(
                &vault,
                crate::access::FiledKind::Workspace,
                workspace.as_str(),
                &at.moved_to(ft_core::path::DIRECTORY, &shelf.slug),
                "admin",
            )
            .await
            .unwrap();

        assert!(
            db.session_of(ana.as_str(), &id).await.unwrap().is_some(),
            "a viewer can watch it"
        );
        assert!(
            db.session_to_work_in(ana.as_str(), &id)
                .await
                .unwrap()
                .is_none(),
            "and cannot end it, rename it, or open a terminal in it"
        );

        // Promoted, and now she can.
        access
            .set_grant(
                shelf.id.as_str(),
                crate::access::SubjectKind::Person,
                ana.as_str(),
                Level::Writer,
                &admin_id,
            )
            .await
            .unwrap();
        assert!(db
            .session_to_work_in(ana.as_str(), &id)
            .await
            .unwrap()
            .is_some());
    }

    /// An exception is on **one row**, so a project id is not free to give.
    ///
    /// The regression this pins: `project_id` was selected flat, on the
    /// argument that a project shares its workspaces' permission root so
    /// anybody who reaches the workspace reaches the project too. `extra_perms`
    /// is what makes that false — it names a person on a single workspace, and
    /// they hold nothing on the project it belongs to. An id is not nothing to
    /// them: it says a project exists they cannot read, and which of the
    /// workspaces they can reach are grouped together.
    #[tokio::test]
    async fn an_exception_on_a_workspace_does_not_hand_over_its_project() {
        let (db, mine) = db_with_user().await;
        let projects = crate::projects::Projects::new(db.pool().clone());
        let org = crate::org::Org::resolved(db.org().await.unwrap());
        let my_slug = db.slug_of(&mine).await.unwrap();

        let ana = a_colleague(&db, "ana").await;
        let ana_slug = db.slug_of(&ana).await.unwrap();

        // Mine, in my own space, with a workspace of mine in it.
        let project = projects
            .create(
                &org,
                &mine,
                &crate::projects::Root::Personal(my_slug.clone()),
                &crate::projects::NewProject {
                    name: "Acme".into(),
                    description: None,
                    directory_id: None,
                    environment_id: None,
                },
            )
            .await
            .unwrap();
        let host = db.ensure_test_host("fire-01", &mine).await.unwrap();
        let id = a_run(&db, &host.id, &mine).await;
        let workspace = workspace_of(&db, &id).await;
        assert!(projects
            .assign(&mine, workspace.as_str(), project.as_str())
            .await
            .unwrap());

        // Ana is named on the workspace and on nothing else — no grant, no
        // directory, and nothing at all on the project. The fourth route into
        // `filed_where`, and the one that breaks the subset claim.
        sqlx::query("UPDATE workspaces SET extra_perms = $2::jsonb WHERE id = $1")
            .bind(workspace.as_str())
            .bind(format!(r#"{{"u/{ana_slug}": "viewer"}}"#))
            .execute(db.pool())
            .await
            .unwrap();

        let hers = db
            .session_of(&ana, &id)
            .await
            .unwrap()
            .expect("the exception is what lets her read the workspace at all");
        assert_eq!(
            hers.project_id, None,
            "and it tells her nothing about the project the workspace is in"
        );

        // The dashboard's list is the other read a person makes, and the one
        // where ids would actually correlate.
        let listed = db.sessions_page(&ana, None, None).await.unwrap();
        assert_eq!(listed.len(), 1, "the one workspace she was named on");
        assert_eq!(listed[0].project_id, None, "and still no project with it");

        // Absent, not refused: the same read answers me, because I can reach
        // the project.
        let ours = db.session_of(&mine, &id).await.unwrap().unwrap();
        assert_eq!(
            ours.project_id.as_deref(),
            Some(project.as_str()),
            "whoever can reach the project is still told which one it is"
        );
    }

    #[tokio::test]
    async fn a_host_this_build_cannot_read_is_skipped_rather_than_fatal() {
        let (db, _owner) = db_with_user().await;
        let keep = db
            .ensure_test_host("localhost", _owner.as_str())
            .await
            .unwrap();

        // What a newer version would have left behind.
        sqlx::query(
            "INSERT INTO hosts (id, org_id, name, compute, state, created_at, path)
             VALUES ($1, $2, $3, $4, $5, $6, 'd.shared.mystery'::ltree)",
        )
        .bind("h_fromthefuture")
        .bind(db.org().await.unwrap())
        .bind("mystery")
        .bind(serde_json::json!({ "type": "SomethingElse", "port": 9 }))
        .bind("Unreachable")
        .bind(chrono::Utc::now())
        .execute(db.pool())
        .await
        .unwrap();

        let hosts = db
            .hosts()
            .await
            .expect("one unreadable row must not fail the query");

        assert_eq!(hosts.len(), 1, "the readable host is still there");
        assert_eq!(hosts[0].id, keep.id);
    }
}

// ── Two organisations, one database ─────────────────────────────────────

/// What ticket C3 exists to make false.
///
/// Every test in here asserts a **negative**: that one organisation's read
/// comes back *empty* for another organisation's row. A test that only
/// checked "A can see its own workspace" passes perfectly happily while A can
/// also see B's, which is the entire failure this programme is about.
///
/// The collision is deliberate and is the point. Both organisations have a
/// person called `admin`, so both slug to `admin`, so both file their work
/// under the path `u.admin.…` — `principals_by_slug` is `(org_id, slug)`, so
/// that is not a mistake either of them made. `filed_where` asks whether a
/// row's path is under the asker's own prefix and gets `true` for the other
/// organisation's workspace. The organisation is the only thing that tells
/// them apart.
/// **Does this migration keep the numbers that are already there?**
///
/// The one question a migration that replaces a sequence has to answer, and
/// the one an empty database cannot be asked. Every other test in this file
/// starts from `Db::open_for_test`, which runs every migration and then
/// inserts — so the rows it sees were numbered by the counter this ticket
/// added, and a migration that silently renumbered an installation's history
/// would pass all of them.
///
/// So this one applies the real migrations in order, stops **before** the
/// one this ticket ships, seeds sessions the way an existing installation
/// holds them, and then applies that file as it ships — `m.sql`, straight out
/// of `migrations/server/`, not a hand-written equivalent that could drift
/// from it.
#[cfg(test)]
mod numbers_across_the_migration {
    use super::*;
    use sqlx::Executor;

    /// The migration this ticket ships.
    ///
    /// Named once, and asserted to exist below: a file renamed without this
    /// being changed would otherwise leave the test applying everything and
    /// seeding nothing, which passes.
    const THIS_ONE: i64 = 20261204120000;

    /// A schema with every migration *before* this ticket's applied to it.
    ///
    /// Returns a plain `PgPool`. Not a [`Db`] — a `Db` is the thing that runs
    /// all the migrations, which is precisely what must not happen yet.
    async fn as_it_was() -> sqlx::PgPool {
        let schema = format!("test_{}", ulid::Ulid::new().to_string().to_lowercase());
        let pool = sqlx::postgres::PgPoolOptions::new()
            .max_connections(2)
            .after_connect(move |conn, _| {
                let schema = schema.clone();
                Box::pin(async move {
                    conn.execute(format!("CREATE SCHEMA IF NOT EXISTS {schema}").as_str())
                        .await?;
                    conn.execute(format!("SET search_path TO {schema}, public").as_str())
                        .await?;
                    Ok(())
                })
            })
            .connect(&pool::test_url())
            .await
            .expect("these tests need Postgres. Start it with `just db`, or set DATABASE_URL");

        let mut applied = 0;
        for m in sqlx::migrate!("../../migrations/server").iter() {
            if m.version >= THIS_ONE {
                break;
            }
            sqlx::raw_sql(&m.sql)
                .execute(&pool)
                .await
                .unwrap_or_else(|e| panic!("applying {}: {e}", m.version));
            applied += 1;
        }
        assert!(
            applied > 0,
            "nothing ran before {THIS_ONE} — the version in this test does not match any file"
        );
        pool
    }

    /// The migration under test, as it ships.
    async fn and_then_this_ticket(pool: &sqlx::PgPool) {
        let this = sqlx::migrate!("../../migrations/server")
            .iter()
            .find(|m| m.version == THIS_ONE)
            .unwrap_or_else(|| {
                panic!("no migration {THIS_ONE} — it was renamed and this test was not")
            })
            .clone();
        sqlx::raw_sql(&this.sql)
            .execute(pool)
            .await
            .expect("the migration this ticket ships");
    }

    /// An organisation with a person, a machine and a workspace in it, ready
    /// for sessions.
    ///
    /// Written out rather than reached through `Db`, because `Db` is on the
    /// other side of the migration.
    async fn an_organisation(pool: &sqlx::PgPool, org: &str, slug: &str) {
        for sql in [
            "INSERT INTO organizations (id, name) VALUES ($1, $1)",
            "INSERT INTO principals (id, org_id, kind, slug, name) \
             VALUES ($1 || '_p', $1, 'user', $2, $2)",
            "INSERT INTO users (id, org_id, username, password_hash) \
             VALUES ($1 || '_p', $1, $2, 'x')",
            "INSERT INTO hosts (id, org_id, name, state, compute, path, created_by) \
             VALUES ($1 || '_h', $1, 'fire-01', 'Online', '{}'::jsonb, \
                     ('u.' || $2)::ltree, $1 || '_p')",
            "INSERT INTO workspaces (id, org_id, host_id, created_by, name, path) \
             VALUES ($1 || '_w', $1, $1 || '_h', $1 || '_p', 'Ledger', \
                     ('u.' || $2 || '.ledger')::ltree)",
        ] {
            sqlx::query(sql)
                .bind(org)
                .bind(slug)
                .execute(pool)
                .await
                .unwrap_or_else(|e| panic!("seeding {org}: {e}"));
        }
    }

    /// A session numbered the way the old global sequence numbered them:
    /// every organisation drawing from one counter, so the numbers interleave.
    async fn a_session(pool: &sqlx::PgPool, org: &str, id: &str) -> i64 {
        sqlx::query_scalar(
            "INSERT INTO sessions \
               (id, user_id, workspace_id, title, prompt, agent, status) \
             VALUES ($2, $1 || '_p', $1 || '_w', $2, 'do it', 'ClaudeCode', 'Ended') \
             RETURNING number",
        )
        .bind(org)
        .bind(id)
        .fetch_one(pool)
        .await
        .unwrap_or_else(|e| panic!("seeding a session in {org}: {e}"))
    }

    async fn numbers(pool: &sqlx::PgPool) -> Vec<(String, i64)> {
        sqlx::query_as("SELECT id, number FROM sessions ORDER BY id")
            .fetch_all(pool)
            .await
            .unwrap()
    }

    /// **The headline.** Nothing is renumbered, and each organisation's
    /// counter picks up from where that organisation had got to.
    #[tokio::test]
    async fn every_session_keeps_the_number_it_had() {
        let pool = as_it_was().await;
        an_organisation(&pool, "org_one", "kevin").await;
        an_organisation(&pool, "org_two", "ana").await;

        // Interleaved on purpose, which is the state this ticket exists to
        // end: one sequence, so the second organisation's sessions are
        // numbered around the first's.
        a_session(&pool, "org_one", "s_one_a").await;
        a_session(&pool, "org_two", "s_two_a").await;
        a_session(&pool, "org_one", "s_one_b").await;
        a_session(&pool, "org_two", "s_two_b").await;
        let highest_two = a_session(&pool, "org_two", "s_two_c").await;
        let highest_one = a_session(&pool, "org_one", "s_one_c").await;

        // The gaps are real, and this is the evidence they were there: an
        // organisation's own sessions are not consecutive.
        let before = numbers(&pool).await;
        assert_eq!(
            before,
            vec![
                ("s_one_a".to_string(), 1),
                ("s_one_b".to_string(), 3),
                ("s_one_c".to_string(), 6),
                ("s_two_a".to_string(), 2),
                ("s_two_b".to_string(), 4),
                ("s_two_c".to_string(), 5),
            ],
            "the old global sequence interleaves two organisations"
        );

        and_then_this_ticket(&pool).await;

        assert_eq!(
            numbers(&pool).await,
            before,
            "every session keeps the number it had — the gaps that exist are \
             history, and renumbering them would change what a person has \
             already called a session to a colleague"
        );

        // And each counter starts at that organisation's maximum, so the next
        // number continues rather than repeating one already issued.
        let counters: Vec<(String, i64)> =
            sqlx::query_as("SELECT org_id, last_number FROM session_numbers ORDER BY org_id")
                .fetch_all(&pool)
                .await
                .unwrap();
        assert_eq!(
            counters,
            vec![
                ("org_one".to_string(), highest_one),
                ("org_two".to_string(), highest_two),
            ],
            "each organisation's counter starts at its own maximum"
        );

        // The sessions themselves carry their organisation now, taken through
        // `user_id`.
        let filed: Vec<(String, String)> =
            sqlx::query_as("SELECT id, org_id FROM sessions ORDER BY id")
                .fetch_all(&pool)
                .await
                .unwrap();
        assert_eq!(
            filed,
            vec![
                ("s_one_a".to_string(), "org_one".to_string()),
                ("s_one_b".to_string(), "org_one".to_string()),
                ("s_one_c".to_string(), "org_one".to_string()),
                ("s_two_a".to_string(), "org_two".to_string()),
                ("s_two_b".to_string(), "org_two".to_string()),
                ("s_two_c".to_string(), "org_two".to_string()),
            ]
        );
    }

    /// An organisation that has never started a session seeds at zero, so its
    /// first session is `#1` rather than `#0` or a null.
    #[tokio::test]
    async fn an_organisation_with_no_sessions_still_gets_a_counter() {
        let pool = as_it_was().await;
        an_organisation(&pool, "org_one", "kevin").await;
        an_organisation(&pool, "org_quiet", "nobody").await;
        a_session(&pool, "org_one", "s_one_a").await;

        and_then_this_ticket(&pool).await;

        let quiet: i64 = sqlx::query_scalar(
            "SELECT last_number FROM session_numbers WHERE org_id = 'org_quiet'",
        )
        .fetch_one(&pool)
        .await
        .expect("an organisation with no sessions still gets a row");
        assert_eq!(quiet, 0, "none issued, so the first one issued will be #1");
    }

    /// The old claim was `unique (number)` across the whole installation.
    /// After this it is `unique (org_id, number)`, which is what lets two
    /// organisations each have a `#1` — and still refuses a repeat inside one.
    #[tokio::test]
    async fn the_number_is_unique_within_an_organisation_and_not_across_them() {
        let pool = as_it_was().await;
        an_organisation(&pool, "org_one", "kevin").await;
        an_organisation(&pool, "org_two", "ana").await;
        and_then_this_ticket(&pool).await;

        let numbered = |org: &str, id: &str, n: i64| {
            let pool = pool.clone();
            let (org, id) = (org.to_string(), id.to_string());
            async move {
                sqlx::query(
                    "INSERT INTO sessions \
                       (id, user_id, workspace_id, org_id, title, prompt, agent, status, number) \
                     VALUES ($2, $1 || '_p', $1 || '_w', $1, $2, 'do it', 'ClaudeCode', 'Ended', $3)",
                )
                .bind(org)
                .bind(id)
                .bind(n)
                .execute(&pool)
                .await
            }
        };

        numbered("org_one", "s_one", 1).await.expect("the first #1");
        numbered("org_two", "s_two", 1)
            .await
            .expect("and the organisation next door may also have a #1");

        let refused = numbered("org_one", "s_again", 1)
            .await
            .expect_err("but not twice within one organisation");
        let refused = refused
            .as_database_error()
            .expect("the database refused it, rather than the pool");
        assert!(refused.is_unique_violation());
        assert_eq!(refused.constraint(), Some("sessions_number_per_org"));
    }
}

/// **A sequence could not hand the same number out twice. A row can.**
///
/// `nextval('session_number_seq')` was atomic and never blocked, whatever
/// arrived at once. Replacing it with a counter row replaces that guarantee
/// with one the statement has to earn, and the window is narrow enough that a
/// test creating sessions one after another will never open it — which is
/// exactly why the test below creates them at once instead.
#[cfg(test)]
mod numbers_under_load {
    use super::*;

    /// How many at once.
    ///
    /// Enough that a read-then-write in Rust loses the race on essentially
    /// every run — eight tasks each yielding at the read is eight chances for
    /// two of them to hold the same value — and small enough that the pool
    /// and the suite do not notice.
    const AT_ONCE: usize = 8;

    async fn a_place_to_start_from(db: &Db) -> (String, HostId) {
        let accounts = crate::accounts::Accounts::new(db.pool().clone());
        let user = accounts
            .create_first_admin("admin", "first-password")
            .await
            .unwrap();
        let owner = user.id.as_str().to_string();
        let host = db.ensure_test_host("fire-01", &owner).await.unwrap();
        (owner, host.id)
    }

    /// **The one that bites.** Eight sessions started in one organisation at
    /// the same moment take eight different numbers.
    ///
    /// A real runtime with real threads, and a pool with room for all of
    /// them — see [`Db::open_for_test_sized`]. With the suite's usual two
    /// connections this would be two at a time and six queued, and an
    /// implementation that reads the counter, adds one in Rust and writes it
    /// back would pass.
    ///
    /// Asserted as the exact run `1..=8` rather than as a count of distinct
    /// values, because that is the stronger claim and the one a person
    /// cares about: not merely that nothing collided, but that the
    /// organisation's numbering is gapless from its own point of view.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn claiming_a_number_under_load_hands_out_each_one_once() {
        let db = Db::open_for_test_sized(AT_ONCE + 2).await.unwrap();
        let (owner, host) = a_place_to_start_from(&db).await;

        let mut starting = Vec::with_capacity(AT_ONCE);
        for n in 0..AT_ONCE {
            let db = db.clone();
            let owner = owner.clone();
            let host = host.clone();
            starting.push(tokio::spawn(async move {
                let id = SessionId::new();
                db.insert_session(
                    &id,
                    &host,
                    &owner,
                    None,
                    &format!("task {n}"),
                    "do it",
                    None,
                    None,
                    "ClaudeCode",
                    WorkspaceSize::Medium,
                    ft_core::Share::Equal,
                    &[],
                    None,
                )
                .await
                .expect("a session started while seven others were starting");
            }));
        }
        for one in starting {
            one.await.expect("a session start panicked");
        }

        let handed_out: Vec<i64> =
            sqlx::query_scalar("SELECT number FROM sessions ORDER BY number")
                .fetch_all(db.pool())
                .await
                .unwrap();
        assert_eq!(
            handed_out,
            (1..=AT_ONCE as i64).collect::<Vec<_>>(),
            "eight sessions started at once take #1 to #8 — a repeat here is \
             two agents answering to one number, and a gap is the counter \
             having been read twice before it was written once"
        );
    }

    /// The same statement, hammered directly, with nothing else in the
    /// transaction to widen the window.
    ///
    /// [`Db::insert_session`] holds its counter row from the claim to the
    /// commit, which makes the race *easier* to win and the test above a
    /// weaker probe than it looks. This one claims and commits immediately,
    /// which is the narrowest the window gets — and the shape a future caller
    /// that claims outside a transaction would have.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn the_claim_alone_is_atomic() {
        let db = Db::open_for_test_sized(AT_ONCE + 2).await.unwrap();
        a_place_to_start_from(&db).await;
        let scoped = db.scoped().await.unwrap();

        let mut claiming = Vec::with_capacity(AT_ONCE);
        for _ in 0..AT_ONCE {
            let scoped = scoped.clone();
            claiming.push(tokio::spawn(async move {
                claim_session_number(scoped.org_id(), scoped.pool())
                    .await
                    .expect("claiming a number")
            }));
        }
        let mut taken = Vec::with_capacity(AT_ONCE);
        for one in claiming {
            taken.push(one.await.expect("a claim panicked"));
        }
        taken.sort_unstable();
        assert_eq!(
            taken,
            (1..=AT_ONCE as i64).collect::<Vec<_>>(),
            "each caller is handed a number nobody else was handed"
        );
    }

    /// And the case the counter row does not exist for yet: an organisation
    /// created after the migration ran.
    ///
    /// "Create the counter" and "increment the counter" are different
    /// statements, and doing them as two is a window of its own — both
    /// callers find no row, both insert, one fails on the primary key. So
    /// several at once, from nothing.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn an_organisation_with_no_counter_row_yet_starts_at_one() {
        let db = Db::open_for_test_sized(AT_ONCE + 2).await.unwrap();
        a_place_to_start_from(&db).await;

        // An organisation the migration never saw, so `session_numbers` holds
        // nothing for it.
        sqlx::query("INSERT INTO organizations (id, name) VALUES ('org_later', 'Later')")
            .execute(db.pool())
            .await
            .unwrap();
        let later = db.as_org(crate::org::Org::resolved("org_later"));
        let scoped = later.scoped().await.unwrap();
        assert_eq!(
            sqlx::query_scalar::<_, i64>(
                "SELECT count(*) FROM session_numbers WHERE org_id = 'org_later'"
            )
            .fetch_one(db.pool())
            .await
            .unwrap(),
            0,
            "the premise: no counter row for this organisation"
        );

        let mut claiming = Vec::with_capacity(AT_ONCE);
        for _ in 0..AT_ONCE {
            let scoped = scoped.clone();
            claiming.push(tokio::spawn(async move {
                claim_session_number(scoped.org_id(), scoped.pool())
                    .await
                    .expect("the first session in a new organisation")
            }));
        }
        let mut taken = Vec::with_capacity(AT_ONCE);
        for one in claiming {
            taken.push(one.await.expect("a claim panicked"));
        }
        taken.sort_unstable();
        assert_eq!(
            taken,
            (1..=AT_ONCE as i64).collect::<Vec<_>>(),
            "the first number in a new organisation is #1, even when several \
             callers ask for it at once"
        );
    }
}

#[cfg(test)]
mod two_organisations {
    use super::*;
    use crate::org::Org;

    /// The second organisation cannot be created through a supported path —
    /// `create_first_admin` refuses once any user exists — so it goes in with
    /// raw SQL, the same way `skills.rs` and `accounts.rs` do it. A fixture
    /// for this is a ticket of its own.
    const NEXT_DOOR: &str = "org_second";

    /// A second organisation with a person in it **filed under a slug the
    /// first organisation already uses**.
    ///
    /// `under` is the slug, not the username. They were one thing until M2
    /// made `users_by_username` unique across the installation: two
    /// organisations cannot both hold an `admin` now, while
    /// `principals_by_slug` is still `(org_id, slug)` so both can still be
    /// filed at `u.admin`. The second is the collision every test below is
    /// about; the first was only how the fixture used to reach it.
    ///
    /// Returns a `Db` acting as that organisation, and its admin's id.
    async fn next_door(db: &Db, under: &str) -> (Db, String) {
        // Unguarded: this plants a second organisation's rows from an
        // installation that belongs to the first, which is what the policies
        // are there to refuse. `isolation::World::bare` says more.
        let plain = db.pool().unguarded();
        sqlx::query("INSERT INTO organizations (id, name) VALUES ($1, 'Second')")
            .bind(NEXT_DOOR)
            .execute(&plain)
            .await
            .unwrap();

        let accounts = crate::accounts::Accounts::new(plain.clone());
        let (user, _) = accounts
            .create_user(
                &crate::org::Org::resolved(NEXT_DOOR),
                &format!("{under}.next-door"),
                "admin@second.test",
                "admin",
                crate::billing::seats::Allowance::Unlimited,
            )
            .await
            .unwrap();

        // **A name of their own, filed under a slug that collides**, which M2
        // made two separate facts. `users_by_username` is unique across the
        // installation, so two organisations cannot both hold an `admin`;
        // `principals_by_slug` is still `(org_id, slug)`, so both people can
        // still be filed at `u.admin`, and that is the collision these tests
        // are about. `isolation::surfaces::refile` is the same act with the
        // whole argument written out.
        //
        // Refuses to do nothing: a silent no-op would leave every assertion
        // below passing against no collision at all.
        let filed = sqlx::query("UPDATE principals SET slug = $2 WHERE id = $1")
            .bind(user.id.as_str())
            .bind(under)
            .execute(&plain)
            .await
            .unwrap();
        assert_eq!(
            filed.rows_affected(),
            1,
            "filing the neighbour under {under} changed no row, so the \
             collision these tests rest on was never set up"
        );

        (
            db.as_org(Org::resolved(NEXT_DOOR)),
            user.id.as_str().to_string(),
        )
    }

    /// One machine and one workspace belonging to whichever organisation
    /// `db` is acting as, and the session running in it.
    async fn a_workspace(db: &Db, owner: &str, machine: &str) -> SessionId {
        let host = db.ensure_test_host(machine, owner).await.unwrap();
        let id = SessionId::new();
        db.insert_session(
            &id,
            &host.id,
            owner,
            Some("acme/web"),
            "Round the ledger",
            "do it",
            Some("ledger"),
            Some("main"),
            "ClaudeCode",
            WorkspaceSize::Medium,
            ft_core::Share::Equal,
            &[],
            Some("Ledger rounding"),
        )
        .await
        .unwrap();
        id
    }

    /// The same, with the work named — so that two of them in one
    /// organisation do not land on one path.
    ///
    /// They would: `insert_session` builds the path from the name and eight
    /// characters of the session id, and those eight are the **head** of the
    /// ULID, which is its millisecond timestamp. Two workspaces of one name
    /// started in one organisation inside the same 256 ms therefore collide
    /// on `workspaces_path_unique`. That is a real defect and it is reported
    /// rather than fixed here — it predates this ticket, and changing how a
    /// workspace path is built is a product-visible decision. Named
    /// differently is enough for a test about numbering.
    async fn a_workspace_called(db: &Db, owner: &str, machine: &str, called: &str) -> SessionId {
        let host = db.ensure_test_host(machine, owner).await.unwrap();
        let id = SessionId::new();
        db.insert_session(
            &id,
            &host.id,
            owner,
            Some("acme/web"),
            called,
            "do it",
            Some("ledger"),
            Some("main"),
            "ClaudeCode",
            WorkspaceSize::Medium,
            ft_core::Share::Equal,
            &[],
            Some(called),
        )
        .await
        .unwrap();
        id
    }

    /// **The headline.** A workspace id from the organisation next door
    /// resolves to nothing here, even though the person asking has the same
    /// slug as the person it is filed under.
    #[tokio::test]
    async fn one_organisation_cannot_read_another_s_workspace_by_id() {
        let (db, mine) = Db::open_for_test_owned().await.unwrap();
        let (theirs, them) = next_door(&db, "admin").await;

        let ours = a_workspace(&db, &mine, "our-machine").await;
        let next = a_workspace(&theirs, &them, "their-machine").await;

        let ours = WorkspaceId::from_stored(ours.as_str().to_string());
        let next = WorkspaceId::from_stored(next.as_str().to_string());

        // Each organisation finds its own. Asserted first so that an empty
        // answer below cannot be "the read is broken for everybody".
        assert!(
            db.workspace_for(&mine, &ours).await.unwrap().is_some(),
            "an organisation reads its own workspace"
        );
        assert!(
            theirs.workspace_for(&them, &next).await.unwrap().is_some(),
            "and so does the other one"
        );

        // And neither finds the other's. **Empty, not refused** — the id is
        // the whole of the request, and there is nothing here that answers it.
        assert!(
            db.workspace_for(&mine, &next).await.unwrap().is_none(),
            "the organisation next door's workspace must not resolve here"
        );
        assert!(
            theirs.workspace_for(&them, &ours).await.unwrap().is_none(),
            "and this one's must not resolve there"
        );

        // The same question asked of the other person's id, which is the
        // version that would pass on an access check alone rather than on the
        // organisation.
        assert!(
            db.workspace_for(&them, &next).await.unwrap().is_none(),
            "nor by naming the person it belongs to"
        );
    }

    /// The session reads behind the same workspace, by all three routes a
    /// caller has: with a person, without one, and in a list.
    #[tokio::test]
    async fn a_session_in_another_organisation_is_not_here_either() {
        let (db, mine) = Db::open_for_test_owned().await.unwrap();
        let (theirs, them) = next_door(&db, "admin").await;

        let ours = a_workspace(&db, &mine, "our-machine").await;
        let next = a_workspace(&theirs, &them, "their-machine").await;

        assert!(db.session_of(&mine, &ours).await.unwrap().is_some());
        assert!(
            db.session_of(&mine, &next).await.unwrap().is_none(),
            "a session filed under an identical path in another organisation"
        );
        assert!(
            db.session_to_work_in(&mine, &next).await.unwrap().is_none(),
            "and it cannot be worked in either"
        );

        // `session` takes no person at all — it is what the fleet and the
        // sweeps use — so the organisation is the only thing filtering it.
        assert!(db.session(&ours).await.unwrap().is_some());
        assert!(
            db.session(&next).await.unwrap().is_none(),
            "the unauthenticated read is scoped too, or the fleet is the way in"
        );

        let listed = db.sessions(&mine).await.unwrap();
        assert_eq!(listed.len(), 1, "one organisation, one session");
        assert_eq!(listed[0].id, ours);
    }

    /// The other half of the same fact, in the schema: `workspaces_path_unique`
    /// was `(path)` and is now `(org_id, path)`.
    ///
    /// Without the widening, the second organisation to file a workspace at
    /// `u.admin.ledger_rounding` is refused by a unique index — a hard failure
    /// on an ordinary act, caused by a row it cannot see.
    ///
    /// The path is written out rather than taken from
    /// [`Db::insert_session`]'s generator, because what is being tested is the
    /// index and a generated path that happened to differ would test nothing.
    #[tokio::test]
    async fn two_organisations_may_file_a_workspace_at_the_same_path() {
        let (db, mine) = Db::open_for_test_owned().await.unwrap();
        let (theirs, them) = next_door(&db, "admin").await;

        // For the machines. Both organisations need one before they can hold
        // a workspace, and `workspaces.host_id` is how a workspace reaches its
        // organisation in the first place.
        a_workspace(&db, &mine, "our-machine").await;
        a_workspace(&theirs, &them, "their-machine").await;

        let home = db.org().await.unwrap();
        let taken = "u.admin.ledger_rounding";
        let file = |org: &str, id: &str| {
            let pool = db.pool().clone();
            let (org, id) = (org.to_string(), id.to_string());
            async move {
                sqlx::query(
                    "INSERT INTO workspaces (id, org_id, host_id, name, path)
                     SELECT $1, $2, h.id, 'Ledger rounding', $3::ltree
                       FROM hosts h WHERE h.org_id = $2 LIMIT 1",
                )
                .bind(id)
                .bind(org)
                .bind(taken)
                .execute(&pool)
                .await
            }
        };

        file(&home, "w_ours").await.expect("ours lands");
        file(NEXT_DOOR, "w_theirs")
            .await
            .expect("a second organisation may file a workspace at the same path");

        // And the claim the index still makes: one of these *per organisation*.
        let refused = file(&home, "w_again")
            .await
            .expect_err("but not twice within one organisation");
        let refused = refused
            .as_database_error()
            .expect("the database refused it, rather than the pool");
        assert!(refused.is_unique_violation());
        assert_eq!(
            refused.constraint(),
            Some("workspaces_path_unique"),
            "it has to be the path index that refuses"
        );
    }

    /// **Each organisation counts from one.**
    ///
    /// The product half of this ticket. Under the old global sequence the
    /// second organisation's first session would have been `#2` here and
    /// `#4817` on a busy installation — a gap that is both a disclosure and
    /// a thing a customer reports as a bug.
    #[tokio::test]
    async fn each_organisation_numbers_its_sessions_from_one() {
        let (db, mine) = Db::open_for_test_owned().await.unwrap();
        let (theirs, them) = next_door(&db, "admin").await;

        let ours = a_workspace(&db, &mine, "our-machine").await;
        let next = a_workspace(&theirs, &them, "their-machine").await;
        let ours_again =
            a_workspace_called(&db, &mine, "our-second-machine", "Second piece of work").await;

        let number = |db: &Db, id: &SessionId| {
            let (db, id) = (db.clone(), id.clone());
            async move { db.session(&id).await.unwrap().unwrap().number }
        };

        assert_eq!(number(&db, &ours).await, 1, "the first session here is #1");
        assert_eq!(
            number(&theirs, &next).await,
            1,
            "and the first session next door is also #1, rather than #2"
        );
        assert_eq!(
            number(&db, &ours_again).await,
            2,
            "this organisation's second session is #2 — the one next door did \
             not take a number out of the middle of it"
        );
    }

    /// **Org A cannot read org B's session by id — the empty result.**
    ///
    /// The id is the whole of the request here: a ULID that cannot collide,
    /// so nothing but the organisation filter is telling these apart. Every
    /// one of these reads was unfiltered before this ticket and every one
    /// answered about the session next door.
    ///
    /// Asserted as *absent* rather than refused, for `session_of`'s reason: a
    /// 403 and a 404 differ only in confirming the session exists, which is
    /// itself the thing the asker was not meant to learn.
    #[tokio::test]
    async fn one_organisation_cannot_read_another_s_session_by_id() {
        let (db, mine) = Db::open_for_test_owned().await.unwrap();
        let (theirs, them) = next_door(&db, "admin").await;

        let ours = a_workspace(&db, &mine, "our-machine").await;
        let next = a_workspace(&theirs, &them, "their-machine").await;

        // Each organisation finds its own. First, so that an empty answer
        // below cannot be "the read is broken for everybody".
        assert!(db.session(&ours).await.unwrap().is_some());
        assert!(db.session_exists(&ours).await.unwrap());
        assert!(db.session_status(&ours).await.unwrap().is_some());
        assert!(db.session_agent(&ours).await.unwrap().is_some());

        assert!(
            db.session(&next).await.unwrap().is_none(),
            "the organisation next door's session must not resolve here"
        );
        assert!(
            !db.session_exists(&next).await.unwrap(),
            "and 'does it exist' must answer no — it is what a failed launch \
             asks, so a yes confirms somebody else's session to a caller \
             holding only an id"
        );
        assert!(
            db.session_status(&next).await.unwrap().is_none(),
            "nor what it is doing"
        );
        assert!(
            db.session_agent(&next).await.unwrap().is_none(),
            "nor which agent it runs, nor the prompt it was given"
        );
        assert!(
            db.persona(&next).await.unwrap().is_none(),
            "nor the system prompt it was launched with"
        );
        assert!(
            db.parent_of(&next).await.unwrap().is_none(),
            "nor what asked for it"
        );
        assert!(
            db.sessions_in_workspace_of(&next).await.unwrap().is_empty(),
            "nor what else is running in its workspace"
        );

        // And it holds in the other direction, which is the half that fails
        // when a filter is bound to the wrong handle rather than missing.
        assert!(theirs.session(&ours).await.unwrap().is_none());
        assert!(!theirs.session_exists(&ours).await.unwrap());
    }

    /// A write keyed by another organisation's session id changes nothing.
    ///
    /// An id is unguessable, so this is not exploitable today — it is the
    /// defence `docs/org-scoping.md` asks for anyway, because an id that
    /// leaks in a log or a support ticket should not by itself be enough to
    /// drive somebody else's agent.
    #[tokio::test]
    async fn a_write_aimed_at_another_organisation_s_session_lands_nowhere() {
        let (db, mine) = Db::open_for_test_owned().await.unwrap();
        let (theirs, them) = next_door(&db, "admin").await;

        let ours = a_workspace(&db, &mine, "our-machine").await;
        let next = a_workspace(&theirs, &them, "their-machine").await;

        db.set_persona(&next, "you are somebody else's agent")
            .await
            .unwrap();
        assert!(
            theirs.persona(&next).await.unwrap().is_none(),
            "a persona written from the wrong organisation does not land"
        );

        db.record_proposal(&next, "Taken over", "by the wrong tenant")
            .await
            .unwrap();
        let next_door_still = theirs.session(&next).await.unwrap().unwrap();
        assert!(next_door_still.proposed_title.is_none(), "nor a proposal");

        // And the same write against our own session does land, so the
        // assertions above are about the organisation and not about the
        // method being broken.
        db.set_persona(&ours, "you are our agent").await.unwrap();
        assert_eq!(
            db.persona(&ours).await.unwrap().as_deref(),
            Some("you are our agent")
        );
    }

    /// The tables keyed by a session, which had no route to an organisation
    /// at all before this ticket.
    #[tokio::test]
    async fn a_session_s_controls_and_deliveries_stay_in_their_organisation() {
        use ft_core::controls::ControlKind;

        let (db, mine) = Db::open_for_test_owned().await.unwrap();
        let (theirs, them) = next_door(&db, "admin").await;

        let ours = a_workspace(&db, &mine, "our-machine").await;
        let next = a_workspace(&theirs, &them, "their-machine").await;

        db.remember_control(&ours, ControlKind::Model, "gpt-5.6-sol")
            .await
            .unwrap();
        theirs
            .remember_control(&next, ControlKind::Model, "claude-opus-5")
            .await
            .unwrap();

        assert_eq!(
            db.chosen_controls(&ours).await.unwrap(),
            vec![(ControlKind::Model, "gpt-5.6-sol".to_string())],
            "each organisation reads its own choice"
        );
        assert!(
            db.chosen_controls(&next).await.unwrap().is_empty(),
            "and nothing of the one next door's"
        );

        // A choice written from the wrong organisation is not written at all,
        // rather than written and then filtered out of the read.
        db.remember_control(&next, ControlKind::Model, "something-else")
            .await
            .unwrap();
        assert_eq!(
            theirs.chosen_controls(&next).await.unwrap(),
            vec![(ControlKind::Model, "claude-opus-5".to_string())],
            "the session next door still has the choice it had"
        );

        // Deliveries, which are how a child hands a result back to its lead.
        db.queue_delivery(&ours, None, "ours").await.unwrap();
        theirs.queue_delivery(&next, None, "theirs").await.unwrap();
        db.queue_delivery(&next, None, "aimed next door")
            .await
            .unwrap();

        assert!(
            db.take_deliveries(&next).await.unwrap().is_empty(),
            "a result waiting for a lead next door is not ours to take"
        );
        assert_eq!(
            theirs.take_deliveries(&next).await.unwrap().len(),
            1,
            "and the only thing waiting for it is what its own organisation \
             queued — the delivery aimed at it from outside was never written"
        );
        assert_eq!(db.take_deliveries(&ours).await.unwrap().len(), 1);
    }

    /// **`Db::host_by_name` was `WHERE h.name = $1` against `unique (org_id,
    /// name)`.**
    ///
    /// Not strictly C1, and fixed here because it was unowned — found by C3
    /// and reported rather than fixed. It is the same shape as the
    /// cross-tenant authentication hole B1 closed, and it is load bearing:
    /// [`Db::ensure_host`] returns the row this finds, so the second
    /// organisation to add a `build-server` was handed the **first
    /// organisation's machine**, and every workspace started on it
    /// afterwards was filed on hardware belonging to somebody else.
    #[tokio::test]
    async fn a_machine_of_the_same_name_next_door_does_not_resolve_here() {
        let (db, mine) = Db::open_for_test_owned().await.unwrap();
        let (theirs, them) = next_door(&db, "admin").await;

        let ours = db.ensure_test_host("build-server", &mine).await.unwrap();

        assert!(
            theirs.host_by_name("build-server").await.unwrap().is_none(),
            "a machine of that name in the organisation next door must not \
             resolve here — this is the empty result the fix is about"
        );

        // And `ensure_host`, which is what the hole was reachable through:
        // the second organisation gets a machine of its own rather than a
        // handle on the first organisation's.
        let next = theirs
            .ensure_test_host("build-server", &them)
            .await
            .unwrap();
        assert_ne!(
            next.id, ours.id,
            "adding `build-server` next door makes a second machine, rather \
             than handing back ours"
        );

        // Each still finds its own, by the name, which is the half that
        // would break if the filter were bound to the wrong organisation.
        assert_eq!(
            db.host_by_name("build-server").await.unwrap().unwrap().id,
            ours.id
        );
        assert_eq!(
            theirs
                .host_by_name("build-server")
                .await
                .unwrap()
                .unwrap()
                .id,
            next.id
        );

        // And a workspace started next door lands on *their* machine, which
        // is the consequence the hole actually had.
        let started = a_workspace(&theirs, &them, "build-server").await;
        let place = theirs
            .workspace_for(
                &them,
                &WorkspaceId::from_stored(started.as_str().to_string()),
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            place.host_id, next.id,
            "work started next door runs on the machine next door"
        );
    }

    /// **A machine belongs to exactly one organisation**, and a second one
    /// cannot adopt a machine the first already has.
    ///
    /// The pair above and this one are the two halves of the same decision,
    /// and they point opposite ways, which is why they are next to each
    /// other:
    ///
    /// - two organisations may each have a machine **called** `build-server`,
    ///   because `hosts` is `unique (org_id, name)` and a name is a label;
    /// - they may not both reach the **same box**, because everything running
    ///   on it shares one worker, one state directory and one tmux server.
    ///
    /// The second was an assumption until now. `crates/ft-worker` has no idea
    /// what an organisation is — it is handed a session and a workspace — and
    /// that is only correct while this holds. If it stops holding, the leak
    /// is on the far side of the ssh connection where no `org_id` filter can
    /// reach it.
    #[tokio::test]
    async fn a_machine_belongs_to_exactly_one_organisation() {
        let (db, mine) = Db::open_for_test_owned().await.unwrap();
        let (theirs, them) = next_door(&db, "admin").await;

        // One box, named the same way twice, which is the only way to say
        // "the same machine" to something that takes an ssh destination.
        let box_at = |port| Compute::Server {
            host: "build-01.internal".to_string(),
            user: Some("deploy".to_string()),
            port,
            key: ft_core::SshKey::Default,
            host_key: None,
        };

        let ours = db
            .ensure_host("builder", box_at(None), &mine)
            .await
            .unwrap();

        let refused = theirs
            .ensure_host("their-builder", box_at(None), &them)
            .await
            .expect_err("the organisation next door must not adopt our machine");
        let said = format!("{refused:#}");
        assert!(
            said.contains("build-01.internal"),
            "the refusal has to name the machine: {said}"
        );
        assert!(
            said.contains("one organisation"),
            "and say why, because the person reading it can see only half \
             the picture: {said}"
        );

        // Nothing was written. A refusal that left a row behind would be the
        // same leak with an error message in front of it.
        assert!(
            theirs
                .host_by_name("their-builder")
                .await
                .unwrap()
                .is_none(),
            "a refused machine is not a machine that was added anyway"
        );
        assert_eq!(
            unscoped_host_count(&db, "build-01.internal").await,
            1,
            "counted straight at the pool: exactly one row names that box, \
             in either organisation"
        );

        // The *user* is not the machine. Arriving as somebody else on the
        // same box reaches the same worker and the same state directory, so
        // it is the same refusal.
        let as_someone_else = Compute::Server {
            host: "build-01.internal".to_string(),
            user: Some("ci".to_string()),
            port: None,
            key: ft_core::SshKey::Default,
            host_key: None,
        };
        assert!(
            theirs
                .ensure_host("their-builder", as_someone_else, &them)
                .await
                .is_err(),
            "a different login on the same box is still that box"
        );

        // And the port *is* the machine: a second ssh daemon on that address
        // is a second container with a filesystem of its own, so this one is
        // allowed.
        let elsewhere = theirs
            .ensure_host("their-builder", box_at(Some(2222)), &them)
            .await
            .expect("a different port is a different machine");
        assert_ne!(elsewhere.id, ours.id);

        // The first organisation is untouched by any of it, and still has
        // the machine it added.
        assert_eq!(
            db.host_by_name("builder").await.unwrap().unwrap().id,
            ours.id
        );
    }

    /// **A machine next door cannot be deleted from here, and the policy is
    /// switched off so that the statement has to answer for itself.**
    ///
    /// `Db::delete_host` was `DELETE FROM hosts WHERE id = $1` with no
    /// organisation in it. It was not reachable across organisations: the
    /// `org_isolation` policy hid the row, and both callers resolve the
    /// machine through a scoped read and answer `404` first. What made it
    /// worth closing anyway is the cascade. One row of `hosts` takes
    /// `workspaces`, and `workspaces` takes `sessions`, and `sessions` takes
    /// `agent_lines`, `events`, `deliveries`, `session_acts`,
    /// `session_controls`, `skill_pins` and `preview_annotations` — so a
    /// single statement with the wrong id is the whole history of another
    /// tenant.
    ///
    /// **Run with the policy on, this test would pass against the build it
    /// is about.** That is `surfaces.rs`'s rule and this is the first write
    /// in this module it applies to: the layer underneath would answer the
    /// assertion whether or not the predicate existed, so the suite would go
    /// green on the code before the fix. `hosts` loses its policy for the
    /// duration and the `AND org_id = $2` is the only thing left standing.
    ///
    /// The control on that is the first assertion: with the policy off, A's
    /// own guarded handle must be able to *see* B's machine in an unfiltered
    /// count. If it cannot, the policy is still on and nothing below proves
    /// anything.
    #[tokio::test]
    async fn a_machine_next_door_cannot_be_deleted_from_here() {
        let (db, mine) = Db::open_for_test_owned().await.unwrap();
        let (theirs, them) = next_door(&db, "admin").await;

        // One machine each, each with a workspace and a session on it, so
        // that what survives is measured over the cascade rather than over
        // one row.
        let ours = a_workspace(&db, &mine, "our-machine").await;
        let next = a_workspace(&theirs, &them, "their-machine").await;
        let our_host = db.host_by_name("our-machine").await.unwrap().unwrap().id;
        let their_host = theirs
            .host_by_name("their-machine")
            .await
            .unwrap()
            .unwrap()
            .id;

        crate::isolation::without_the_policy_on(&db, "hosts").await;

        // **The control on the control.** An unfiltered count through A's
        // own guarded handle has to see both machines now. While the policy
        // is on it sees one, and every assertion below would hold on a build
        // with no predicate at all.
        let visible: i64 = sqlx::query_scalar("SELECT count(*) FROM hosts")
            .fetch_one(db.pool())
            .await
            .unwrap();
        assert_eq!(
            visible, 2,
            "with the policy off, an unfiltered count through this handle \
             must see the machine next door as well as ours. It sees \
             {visible}, so the policy is still in force and this test is \
             measuring it rather than the predicate in the statement"
        );

        // The statement under test, aimed next door.
        let refused = db.delete_host(&their_host).await;

        // **Nothing of theirs went**, counted straight at the pool with
        // every guard off, because a count through a filtered read would
        // agree with itself. Asserted before the error below, because this
        // is the thing anybody cares about: an error on a statement that
        // had already wiped the tenant would be a loud nothing.
        let plain = db.pool().unguarded();
        for (table, column, id) in [
            ("hosts", "id", their_host.as_str()),
            ("workspaces", "host_id", their_host.as_str()),
            ("sessions", "id", next.as_str()),
        ] {
            let left: i64 =
                sqlx::query_scalar(&format!("SELECT count(*) FROM {table} WHERE {column} = $1"))
                    .bind(id)
                    .fetch_one(&plain)
                    .await
                    .unwrap();
            assert_eq!(
                left, 1,
                "the organisation next door lost its {table} row to a delete \
                 aimed at it from outside"
            );
        }

        // And it said so rather than reporting success over zero rows.
        assert!(
            refused.is_err(),
            "deleting a machine in another organisation changed nothing and \
             reported success. `Ok` over zero rows is the shape three of the \
             five defects found on 2026-12-29 had in common, and here it \
             tells somebody a machine and everything that ran on it are gone \
             when nothing has happened"
        );

        // **The control: our own still goes, and still takes its cascade.**
        // Without this the test above would pass against a `delete_host`
        // that deleted nothing for anybody.
        db.delete_host(&our_host)
            .await
            .expect("removing our own machine still works");
        for (table, column, id) in [
            ("hosts", "id", our_host.as_str()),
            ("workspaces", "host_id", our_host.as_str()),
            ("sessions", "id", ours.as_str()),
        ] {
            let left: i64 =
                sqlx::query_scalar(&format!("SELECT count(*) FROM {table} WHERE {column} = $1"))
                    .bind(id)
                    .fetch_one(&plain)
                    .await
                    .unwrap();
            assert_eq!(
                left, 0,
                "removing our own machine left its {table} row behind, so the \
                 cascade this statement is dangerous for is not happening and \
                 the assertions above are about a delete that does nothing"
            );
        }
    }

    /// How many `hosts` rows name this address, asked with no organisation
    /// on it and no guard under it.
    ///
    /// The isolation suite's rule, applied here: a negative assertion that
    /// counts through a scoped read can pass against a table that is simply
    /// empty. This one cannot.
    ///
    /// **It went through [`Db::pool`] and so did not keep that promise.**
    /// There is no `org_id` in the statement, but that handle is guarded and
    /// `hosts` carries the `org_isolation` policy — so the count was held to
    /// the organisation `db` is acting as, and a row wrongly written *next
    /// door* was invisible to the assertion written to catch exactly that.
    /// It read 1 and would have read 1 either way. `unguarded()` is what the
    /// sentence above always claimed.
    #[cfg(test)]
    async fn unscoped_host_count(db: &Db, address: &str) -> i64 {
        sqlx::query_scalar("SELECT count(*) FROM hosts WHERE compute->>'host' = $1")
            .bind(address)
            .fetch_one(&db.pool().unguarded())
            .await
            .unwrap()
    }

    /// An agent account is the other table C3 widened, and the one holding a
    /// credential — so the same question, asked of the thing that actually
    /// costs money when it is answered wrongly.
    #[tokio::test]
    async fn one_organisation_cannot_read_another_s_agent_account() {
        let (db, mine) = Db::open_for_test_owned().await.unwrap();
        let (theirs, them) = next_door(&db, "admin").await;

        let account = |db: &Db, owner: &str, id: &str| {
            let db = db.clone();
            let (owner, id) = (owner.to_string(), id.to_string());
            async move {
                let scoped = db.scoped().await.unwrap();
                sqlx::query(
                    "INSERT INTO agent_accounts
                       (id, user_id, org_id, kind, name, mode, credential_key, state, path)
                     SELECT $1, u.id, m.org_id, 'ClaudeCode', 'Default account',
                            'Subscription', $1, 'connected',
                            ('u.' || p.slug || '.claude')::ltree
                       FROM users u JOIN principals p ON p.id = u.id
                       JOIN memberships m ON m.user_id = u.id
                      WHERE u.id = $2 AND m.org_id = $3",
                )
                .bind(&id)
                .bind(&owner)
                .bind(scoped.org_id())
                .execute(db.pool())
                .await
                .unwrap();
                id
            }
        };

        let ours = account(&db, &mine, "acc_ours").await;
        let next = account(&theirs, &them, "acc_theirs").await;

        assert!(
            db.account_spendable(&mine, &ours).await.unwrap().is_some(),
            "an organisation reads its own subscription"
        );
        assert!(
            db.account_spendable(&them, &next).await.unwrap().is_none(),
            "and not the one next door, even naming its owner"
        );
        assert!(
            theirs
                .account_spendable(&mine, &ours)
                .await
                .unwrap()
                .is_none(),
            "which holds in the other direction as well"
        );
    }
}

// ── Consumption, read back ──────────────────────────────────────────────
//
// Every read goes through `filed_where`, the same predicate as hosts,
// workspaces and secrets. That is the whole defence described in `access.rs`:
// one function, and `grep` finds every caller. A page about money is exactly
// the kind of new reader that would otherwise quietly return everybody's rows.

/// Which way to cut the ledger.
///
/// An enum rather than a string from the query, because these become SQL. The
/// shape of every one is the same — a key to group on and a name to draw — so
/// adding the next dimension is two lines here and nothing anywhere else.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize, serde::Serialize, utoipa::ToSchema,
)]
#[serde(rename_all = "camelCase")]
pub enum Dimension {
    Task,
    /// Which agent did the work.
    ///
    /// Distinct from the model and worth its own cut: one agent runs several
    /// models, and an agent that reports no model at all — Cursor on Auto —
    /// is invisible under `Model` while being exactly the thing somebody is
    /// trying to count when they ask what the fleet is running.
    Agent,
    Model,
    Person,
    Repository,
    Directory,
    Subscription,
    Workspace,
}

impl Dimension {
    /// `(key, name)` as SQL. The key identifies the row; the name is what to
    /// draw, and is NULL when nothing ever told us one.
    fn columns(self) -> (&'static str, &'static str) {
        match self {
            Self::Task => ("c.task_key", "t.title"),
            Self::Agent => ("c.agent", "c.agent"),
            Self::Model => ("c.model", "c.model"),
            Self::Person => ("c.ran_as", "p.name"),
            Self::Repository => ("c.repo_remote", "c.repo_remote"),
            Self::Directory => ("c.path::text", "c.path::text"),
            Self::Subscription => ("c.account_id", "c.account_name"),
            Self::Workspace => ("c.workspace_id", "c.workspace_name"),
        }
    }
}

/// What to put at the top.
///
/// Five of these mean the same thing whatever is being grouped; `breadth` is
/// the one that changes, because the count worth ranking by depends on what a
/// row is — a task sprawling across worktrees, a model reaching people.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize, serde::Serialize, utoipa::ToSchema,
)]
#[serde(rename_all = "camelCase")]
pub enum Sort {
    Tokens,
    /// What the agent said it cost. Back, because the token sum turned out not
    /// to rank by money at all — a turn with twice the tokens of another came
    /// to 18% more.
    Cost,
    /// When something was last worked on.
    Recent,
    /// Whichever count means something for this grouping.
    Breadth,
    Name,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize, serde::Serialize, utoipa::ToSchema,
)]
#[serde(rename_all = "camelCase")]
pub enum Direction {
    Asc,
    Desc,
}

impl Sort {
    /// The `ORDER BY`, against the aliases the grouping query selects.
    ///
    /// Cost puts NULLs last in **both** directions on purpose. Codex reports no
    /// price, so ascending by cost would otherwise rank "we do not know" as
    /// cheapest — which is not a smaller number, it is no number.
    fn order(self, dir: Direction, breadth: &str) -> String {
        let d = match dir {
            Direction::Asc => "ASC",
            Direction::Desc => "DESC",
        };
        match self {
            Self::Tokens => format!("tokens {d}"),
            // NULLs last either way: Codex reports no price, and ascending
            // would otherwise rank "we do not know" as the cheapest.
            Self::Cost => format!("cost_usd {d} NULLS LAST"),
            Self::Recent => format!("last_at {d}"),
            Self::Breadth => format!("{breadth} {d}"),
            // Groups with nothing to call them sort last either way rather than
            // forming a block of blanks at the top.
            Self::Name => format!("name {d} NULLS LAST"),
        }
    }
}

/// How wide a column on the chart is.
#[derive(Debug, Clone, Copy, serde::Deserialize, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum Bucket {
    Day,
    Week,
    Month,
}

impl Bucket {
    fn unit(self) -> &'static str {
        match self {
            Self::Day => "day",
            Self::Week => "week",
            Self::Month => "month",
        }
    }
}

/// What a request asked for, before access is applied to it.
pub struct Slice {
    pub from: chrono::DateTime<chrono::Utc>,
    pub to: chrono::DateTime<chrono::Utc>,
    /// Only this person's turns.
    pub person: Option<String>,
    /// Only the turns of whoever is in this team.
    pub team: Option<String>,
    /// Only groups whose name or key contains this.
    ///
    /// The thing that makes a thousand tasks usable: at that size finding the
    /// one you mean matters more than ranking all of them.
    pub find: Option<String>,
    /// Only the turns belonging to one value of one dimension.
    ///
    /// What makes a second level possible for anything rather than only for
    /// people. "Group by model, then by person" is the person-grouped ledger
    /// asked again with the rows narrowed to one model — and before this there
    /// was nowhere to say which model, so `person` was the only dimension the
    /// slice could express and every other combination came back empty.
    ///
    /// The key is itself an `Option`, and that is the point rather than an
    /// oversight: a row filed against no task is a real group with a NULL key,
    /// and narrowing to it has to mean "the ones with no task" instead of "do
    /// not narrow". Hence the bool beside it in SQL.
    pub within: Option<(Dimension, Option<String>)>,
}

/// How to cut the ledger, and how much of it to hand back.
///
/// A struct rather than five more parameters: these travel together, they are
/// all about the shape of one list, and a call site passing
/// `(by, sort, dir, 25, 0)` positionally is one transposition away from
/// silently paging the wrong way.
#[derive(Debug, Clone, Copy)]
pub struct Ledger {
    pub by: Dimension,
    pub sort: Sort,
    pub direction: Direction,
    pub limit: i64,
    pub offset: i64,
}

/// The totals a period adds up to.
#[derive(Debug, Default, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Totals {
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub cache_read_tokens: i64,
    pub cache_write_tokens: i64,
    /// The expensive half of the write, where the agent said which it was.
    pub cache_write1h_tokens: i64,
    pub cache_write5m_tokens: i64,
    /// Everything processed. Not a bill: a cache read is about a tenth of an
    /// input token and a one-hour write about twice one, so this tracks volume
    /// and `cost_usd` tracks money.
    pub tokens: i64,
    /// The sum of what the agents reported, over the rows that reported any.
    ///
    /// Partial by construction: Codex reports no price. `pricedRows` against
    /// `rows` is how far to trust it, and the interface says so out loud.
    pub cost_usd: Option<f64>,
    pub priced_rows: i64,
    pub rows: i64,
    /// Turns whose agent reported no token counts at all.
    ///
    /// Not a share of `turns` that happened to be cheap — these are turns we
    /// were told nothing about, and everything above is a total over the rest.
    /// Every ACP agent is in here today: Kimi answers a finished prompt with a
    /// stop reason and nothing else, and says in its own source that its engine
    /// has no cost data. A page that silently left them out would report a
    /// smaller fleet than the one that ran.
    pub unreported_turns: i64,
    pub turns: i64,
    pub conversations: i64,
    pub workspaces: i64,
    pub people: i64,
    /// Tasks worked on, where a workspace was cut from one.
    ///
    /// Zero is the ordinary answer on an installation nobody starts from a
    /// tracker, and it is a true one: a session with no `task_key` is not a
    /// task we failed to record, it is work that was not filed against one.
    pub tasks: i64,
}

/// One model's share of one bucket or one group.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ByModel {
    pub model: String,
    pub tokens: i64,
}

/// One column of the chart.
#[derive(Debug, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Column {
    pub start: chrono::DateTime<chrono::Utc>,
    pub models: Vec<ByModel>,
}

/// One row of the ledger.
#[derive(Debug, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Group {
    /// What was grouped on. NULL where the dimension does not apply — a turn
    /// with no task, a model with no subscription — which is a real row and
    /// not an omission.
    pub key: Option<String>,
    /// What to call it, where anything knows. A task nobody could read the
    /// title of has a key and no name, and the page draws that rather than
    /// pretending.
    pub name: Option<String>,
    pub models: Vec<ByModel>,
    pub tokens: i64,
    pub cost_usd: Option<f64>,
    pub priced_rows: i64,
    pub rows: i64,
    pub turns: i64,
    pub conversations: i64,
    pub workspaces: i64,
    pub people: i64,
    pub tasks: i64,
    /// When this was first and last worked on.
    ///
    /// Absent on the folded remainder, which is not a thing that happened at a
    /// time. Without these "recently active" cannot be offered at all.
    pub first_at: Option<chrono::DateTime<chrono::Utc>>,
    pub last_at: Option<chrono::DateTime<chrono::Utc>>,
    /// The second level, when one was asked for.
    ///
    /// `no_recursion` because this type contains itself: without it the schema
    /// builder follows `children` forever and `gen-openapi` dies on a stack
    /// overflow. The nesting really is only two deep — past that the interface
    /// drills rather than expands — so the contract describing one level of
    /// children and stopping is accurate rather than a concession.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    #[schema(no_recursion)]
    pub children: Vec<Group>,
}

/// The retention window, as a predicate, or nothing at all.
///
/// **Nothing at all is the point.** A deployment with no window runs exactly
/// the statement it ran before this existed — not one with a condition that
/// happens to be true. That is what makes *no regression for self-hosters* a
/// property of the SQL rather than of a value being right.
///
/// `make_interval(days => n)` rather than an interval literal because the
/// number is a variable; `>` rather than `>=` because a boundary second is
/// not worth a decision.
fn kept_for(alias: &str, days: Option<i64>) -> String {
    match days {
        None => String::new(),
        Some(days) => {
            format!(" AND {alias}.occurred_at > now() - make_interval(days => {days})")
        }
    }
}

#[cfg(test)]
mod the_retention_window {
    use super::kept_for;

    /// **No window is no predicate, not a predicate that is always true.**
    ///
    /// The difference is the whole of *no regression for self-hosters*: a
    /// deployment that keeps everything runs the statement it ran before
    /// this existed, byte for byte, rather than one carrying a condition
    /// somebody has reasoned is harmless.
    #[test]
    fn a_deployment_with_no_window_gets_no_clause() {
        assert_eq!(kept_for("c", None), "");
    }

    /// And one with a window gets exactly one, on the right column, with the
    /// right alias.
    ///
    /// The alias matters: these fragments are pasted beside a *second* copy
    /// of `consumption_events` in one statement, so a predicate that named
    /// the wrong one would bound the wrong half of the query and do it
    /// silently.
    #[test]
    fn a_window_is_one_clause_on_the_aliased_table() {
        assert_eq!(
            kept_for("c", Some(180)),
            " AND c.occurred_at > now() - make_interval(days => 180)"
        );
        assert!(kept_for("d", Some(180)).contains("d.occurred_at"));
        assert_eq!(kept_for("c", Some(180)).matches(" AND ").count(), 1);
    }

    /// **A read filter, and never a delete.**
    ///
    /// `reclaim.rs`'s header used to invite the other route — a predicate in
    /// `workspaces_to_purge` — and that is the one a reader reaches for
    /// first. Taken here it would destroy the ledger the Usage pane is built
    /// on, which is the opposite of what the card promises. Every row is
    /// kept; a window is what is shown, which is also why lengthening it
    /// gives the data back.
    #[test]
    fn it_hides_rows_rather_than_removing_them() {
        let clause = kept_for("c", Some(180));
        for destructive in ["delete", "DELETE", "drop", "DROP", "truncate"] {
            assert!(
                !clause.contains(destructive),
                "the retention window became a delete"
            );
        }
        assert!(clause.trim_start().starts_with("AND "));
    }
}

impl Db {
    /// The prelude every consumption read opens with: the person's reach,
    /// resolved once. See [`crate::access::reachable`] for why.
    fn consumption_with(org: usize) -> String {
        format!("WITH {}", reachable(1, org, Level::Viewer))
    }

    /// The shared tail: access, then the period, then whatever narrowed it.
    ///
    /// `$1` is the person asking, `$2`/`$3` the period, `$4`/`$5` the scope,
    /// `$6` the search. Fixed positions so the fragment can be pasted into any
    /// of these queries without each one counting its own placeholders.
    fn consumption_where(&self, org: usize) -> String {
        self.consumption_where_on("c", org)
    }

    /// Narrowed to one value of one dimension, for a second-level grouping.
    ///
    /// `$9` says whether to narrow at all and `$10` is the value, two
    /// parameters rather than one because `$10 IS NULL` cannot tell "every
    /// row" from "the rows filed against nothing". `IS NOT DISTINCT FROM`
    /// rather than `=` for the same reason: NULL = NULL is not true, and the
    /// group with no key is one people open.
    fn narrowed(within: Option<Dimension>) -> String {
        match within {
            None => " AND NOT $9::bool AND $10::text IS NULL".into(),
            Some(d) => {
                let (key, _) = d.columns();
                format!(" AND (NOT $9::bool OR {key} IS NOT DISTINCT FROM $10::text)")
            }
        }
    }

    /// The same, for a second copy of the table inside the one statement.
    ///
    /// **The retention window is written in here**, which is the one place
    /// every Usage query shares — and the one place it can be added without
    /// renumbering the fixed positions the fragment's whole contract rests
    /// on. See [`Db::retention`].
    ///
    /// Formatted rather than bound, for that reason and no other: the
    /// positions above are a documented contract across five statements, and
    /// a seventh placeholder in the middle of them is five chances to get a
    /// `.bind` order wrong. The value is an `i64` this process set at
    /// start-up and never anybody's input. Where there is no window there is
    /// no predicate at all, so a deployment that keeps everything runs the
    /// query it ran before.
    fn consumption_where_on(&self, a: &str, org: usize) -> String {
        format!(
            "{visible} \
             AND {a}.occurred_at >= $2 AND {a}.occurred_at < $3 \
             AND ($4::text IS NULL OR {a}.ran_as = $4) \
             AND ($5::text IS NULL OR {a}.ran_as IN \
                  (SELECT m.user_id FROM team_members m WHERE m.team_id = $5)){kept}",
            visible = filed_within(a, 1, org, Level::Viewer),
            kept = kept_for(a, self.retention),
        )
    }

    /// What a period came to.
    pub async fn consumption_totals(&self, person: &str, slice: &Slice) -> Result<Totals> {
        let scoped = self.scoped().await?;
        let row = sqlx::query(&format!(
            // Counted by `GROUP BY` in a subquery rather than `COUNT(DISTINCT)`.
            //
            // They are the same answer and not the same query: `COUNT(DISTINCT)`
            // always sorts, and on a year of 2.06 M rows that was an external
            // merge spilling 300 MB to disk across four of them — 5.3 s.
            // `GROUP BY` is free to hash, which it does, and runs in 2.0 s.
            // Raising `work_mem` instead made it *slower*: a sort big enough to
            // fit in memory loses the parallel workers that were splitting it.
            //
            // `SUM` over a bigint also widens to numeric, which will not decode
            // as an i64, so every total is cast back on the way out.
            "{with_}, rows AS MATERIALIZED (\
                 SELECT c.session_id, c.turn_id, c.workspace_id, c.ran_as, \
                        c.input_tokens, c.output_tokens, c.cache_read_tokens, \
                        c.cache_write_tokens, c.cache_write_1h_tokens, \
                        c.cache_write_5m_tokens, c.cost_usd, c.tokens_known, c.task_key \
                   FROM consumption_events c WHERE {tail}) \
             SELECT COALESCE(SUM(input_tokens), 0)::bigint       AS input_tokens, \
                    COALESCE(SUM(output_tokens), 0)::bigint      AS output_tokens, \
                    COALESCE(SUM(cache_read_tokens), 0)::bigint  AS cache_read_tokens, \
                    COALESCE(SUM(cache_write_tokens), 0)::bigint AS cache_write_tokens, \
                    COALESCE(SUM(cache_write_1h_tokens), 0)::bigint AS cache_write_1h, \
                    COALESCE(SUM(cache_write_5m_tokens), 0)::bigint AS cache_write_5m, \
                    SUM(cost_usd)::float8                        AS cost_usd, \
                    COUNT(cost_usd)                              AS priced_rows, \
                    COUNT(*)                                     AS rows, \
                    (SELECT count(*) FROM (SELECT session_id, turn_id FROM rows GROUP BY 1, 2) a) AS turns, \
                    (SELECT count(*) FROM (SELECT session_id, turn_id FROM rows \
                        WHERE NOT tokens_known GROUP BY 1, 2) e)                                  AS unreported_turns, \
                    (SELECT count(*) FROM (SELECT session_id FROM rows GROUP BY 1) b)             AS conversations, \
                    (SELECT count(*) FROM (SELECT workspace_id FROM rows GROUP BY 1) c)           AS workspaces, \
                    (SELECT count(*) FROM (SELECT ran_as FROM rows WHERE ran_as IS NOT NULL GROUP BY 1) d) AS people, \
                    (SELECT count(*) FROM (SELECT task_key FROM rows WHERE task_key IS NOT NULL GROUP BY 1) f) AS tasks \
               FROM rows",
            with_ = Self::consumption_with(7),
            tail = self.consumption_where(7)
        ))
        .bind(person)
        .bind(slice.from)
        .bind(slice.to)
        .bind(slice.person.as_deref())
        .bind(slice.team.as_deref())
        .bind(slice.find.as_deref())
        .bind(scoped.org_id())
        .fetch_one(scoped.pool())
        .await
        .context("adding up a period's consumption")?;

        let input: i64 = row.get("input_tokens");
        let output: i64 = row.get("output_tokens");
        let cache_read: i64 = row.get("cache_read_tokens");
        let cache_write: i64 = row.get("cache_write_tokens");
        Ok(Totals {
            input_tokens: input,
            output_tokens: output,
            cache_read_tokens: cache_read,
            cache_write_tokens: cache_write,
            cache_write1h_tokens: row.get("cache_write_1h"),
            cache_write5m_tokens: row.get("cache_write_5m"),
            // What the bill is made of: everything that was charged, including
            // both kinds of cache. Not the context the model saw.
            tokens: input + output + cache_read + cache_write,
            cost_usd: row.get("cost_usd"),
            priced_rows: row.get("priced_rows"),
            rows: row.get("rows"),
            unreported_turns: row.get("unreported_turns"),
            turns: row.get("turns"),
            conversations: row.get("conversations"),
            workspaces: row.get("workspaces"),
            people: row.get("people"),
            tasks: row.get("tasks"),
        })
    }

    /// The chart: one column per bucket, split by model.
    ///
    /// Buckets are made by Postgres rather than in Rust so that a month is a
    /// month in the database's own calendar, and an empty one still has to be
    /// filled in by the caller — `date_trunc` cannot invent a row for a week
    /// when nothing ran.
    pub async fn consumption_series(
        &self,
        person: &str,
        slice: &Slice,
        bucket: Bucket,
    ) -> Result<Vec<Column>> {
        let scoped = self.scoped().await?;
        let rows = sqlx::query(&format!(
            "{with_} SELECT date_trunc('{unit}', c.occurred_at) AS start,
                    c.model,
                    SUM(c.input_tokens + c.output_tokens
                        + c.cache_read_tokens + c.cache_write_tokens)::bigint AS tokens
               FROM consumption_events c
              WHERE {tail}
              GROUP BY 1, 2
              ORDER BY 1, 3 DESC",
            with_ = Self::consumption_with(7),
            unit = bucket.unit(),
            tail = self.consumption_where(7)
        ))
        .bind(person)
        .bind(slice.from)
        .bind(slice.to)
        .bind(slice.person.as_deref())
        .bind(slice.team.as_deref())
        .bind(slice.find.as_deref())
        .bind(scoped.org_id())
        .fetch_all(scoped.pool())
        .await
        .context("reading consumption over time")?;

        let mut out: Vec<Column> = Vec::new();
        for r in rows {
            let start: chrono::DateTime<chrono::Utc> = r.get("start");
            let entry = ByModel {
                model: r.get("model"),
                tokens: r.get("tokens"),
            };
            match out.last_mut() {
                Some(last) if last.start == start => last.models.push(entry),
                _ => out.push(Column {
                    start,
                    models: vec![entry],
                }),
            }
        }
        Ok(out)
    }

    /// Which count is worth ranking a row by, for this grouping.
    ///
    /// "Breadth" is not one number: a task that sprawled across many worktrees
    /// and a model that reached many people are both breadth, and neither is
    /// the other's column.
    fn breadth_of(by: Dimension) -> &'static str {
        match by {
            Dimension::Task => "workspaces",
            Dimension::Person => "tasks",
            Dimension::Agent | Dimension::Model | Dimension::Subscription => "people",
            Dimension::Repository | Dimension::Directory => "tasks",
            Dimension::Workspace => "turns",
        }
    }

    /// Everything the ledger reads from.
    ///
    /// **The counts are asked only for the rows that will be drawn.** Folding
    /// them into the grouping meant computing five `COUNT(DISTINCT)` for every
    /// group to display twenty-five: on 2.06 M rows that was 2.4 s against
    /// 0.55 s for the sums alone, and the difference was 47,166 answers nobody
    /// was going to see. They are laterals against the page instead, each one
    /// an index lookup on its grouping key.
    ///
    /// The exception is sorting *by* a count — there the whole set has to be
    /// counted to know what the top of it is, so the column joins the grouping
    /// and only then.
    fn ledger_sql(
        &self,
        by: Dimension,
        sort: Sort,
        dir: Direction,
        tail_select: bool,
        within: Option<Dimension>,
    ) -> String {
        let (key, name) = by.columns();
        let joins = Self::consumption_joins(by);
        let breadth = Self::breadth_of(by);
        let order = sort.order(dir, breadth);
        let tok = "(c.input_tokens + c.output_tokens + c.cache_read_tokens + c.cache_write_tokens)";

        // Two of the orders divide by, or rank on, a count — and the counts
        // were moved off the grouping because computing them for every group
        // to draw twenty-five was most of the query. So the one the order
        // actually needs comes back, and only that one.
        //
        // This is deliberately the single place that decides it. Ordering by a
        // column the grouping does not select is a query that fails at run
        // time and nowhere else, which is how `perTurn` shipped returning
        // nothing at all — see `every_sort_returns_rows`.
        let extra = match sort {
            Sort::Breadth => format!(
                ", COUNT(DISTINCT {}) AS {breadth}",
                Self::breadth_source(by)
            ),
            _ => String::new(),
        };

        let body = format!(
            "{with_}, \
             grouped AS (\
                 SELECT {key} AS key, MAX({name}) AS name, \
                        SUM{tok}::bigint AS tokens, SUM(c.cost_usd)::float8 AS cost_usd, \
                        COUNT(c.cost_usd) AS priced_rows, COUNT(*) AS rows, \
                        MIN(c.occurred_at) AS first_at, MAX(c.occurred_at) AS last_at\
                        {extra} \
                   FROM consumption_events c {joins} \
                  WHERE {tail}{narrow} \
                    AND ($6::text IS NULL \
                         OR COALESCE({name}, '') || ' ' || COALESCE({key}, '') ILIKE '%' || $6 || '%') \
                  GROUP BY 1), \
             ranked AS (\
                 SELECT g.*, row_number() OVER (ORDER BY {order}) AS rn, \
                        COUNT(*) OVER () AS total \
                   FROM grouped g)",
            with_ = Self::consumption_with(11),
            tail = self.consumption_where(11),
            narrow = Self::narrowed(within),
        );

        if tail_select {
            return format!(
                "{body} SELECT COUNT(*) AS groups, COALESCE(SUM(tokens), 0)::bigint AS tokens, \
                        SUM(cost_usd)::float8 AS cost_usd, \
                        COALESCE(SUM(priced_rows), 0)::bigint AS priced_rows, \
                        COALESCE(SUM(rows), 0)::bigint AS rows, \
                        MAX(total) AS total \
                   FROM ranked WHERE rn > $7 + $8"
            );
        }

        // The page's own rows, and nothing else. Detail is fetched separately,
        // keyed by an array of what came back — see `ledger_detail_sql`.
        format!("{body} SELECT * FROM ranked WHERE rn > $7 AND rn <= $7 + $8 ORDER BY rn")
    }

    /// Everything about the rows that will be drawn, and nothing about the rest.
    ///
    /// Keyed by `= ANY($12)` rather than a lateral per row. A correlated
    /// `key = p.key OR (p.key IS NULL AND key IS NULL)` cannot use an index —
    /// whether the NULL branch applies is not known until the row is read — and
    /// twenty-five of those cost ten seconds on 2.06 M rows. An array
    /// comparison is one indexed scan for all of them.
    ///
    /// `$13` says whether the page included the group with no key at all — work
    /// filed against no task — because `= ANY` can never match a NULL.
    fn ledger_detail_sql(&self, by: Dimension, within: Option<Dimension>) -> String {
        let (key, _) = by.columns();
        format!(
            "{with_} \
             SELECT {key} AS key, \
                    COUNT(DISTINCT (c.session_id, c.turn_id)) AS turns, \
                    COUNT(DISTINCT c.session_id) AS conversations, \
                    COUNT(DISTINCT c.workspace_id) AS workspaces, \
                    COUNT(DISTINCT c.ran_as) AS people, \
                    COUNT(DISTINCT c.task_key) AS tasks \
               FROM consumption_events c \
              WHERE {tail}{narrow} AND ({key} = ANY($12) OR ($13 AND {key} IS NULL)) \
              GROUP BY 1",
            with_ = Self::consumption_with(11),
            tail = self.consumption_where(11),
            narrow = Self::narrowed(within),
        )
    }

    /// The per-model split for the drawn rows, same keying as the detail.
    fn ledger_models_sql(&self, by: Dimension, within: Option<Dimension>) -> String {
        let (key, _) = by.columns();
        format!(
            "{with_} \
             SELECT {key} AS key, c.model, \
                    SUM(c.input_tokens + c.output_tokens \
                        + c.cache_read_tokens + c.cache_write_tokens)::bigint AS tokens \
               FROM consumption_events c \
              WHERE {tail}{narrow} AND ({key} = ANY($12) OR ($13 AND {key} IS NULL)) \
              GROUP BY 1, 2 ORDER BY 3 DESC",
            with_ = Self::consumption_with(11),
            tail = self.consumption_where(11),
            narrow = Self::narrowed(within),
        )
    }

    /// The column `breadth` counts, as opposed to what the page calls it.
    fn breadth_source(by: Dimension) -> &'static str {
        match by {
            Dimension::Task => "c.workspace_id",
            Dimension::Person => "c.task_key",
            Dimension::Agent | Dimension::Model | Dimension::Subscription => "c.ran_as",
            Dimension::Repository | Dimension::Directory => "c.task_key",
            // A turn is a session and a turn id together, which is why this
            // returns an expression rather than a column name.
            Dimension::Workspace => "(c.session_id, c.turn_id)",
        }
    }

    /// The ledger, cut one way, sorted and paged.
    ///
    /// Sorting happens here rather than after the fact. It has to: a page of a
    /// list the client sorted is a page of nothing in particular, and the
    /// remainder underneath it would be wrong too.
    pub async fn consumption_groups(
        &self,
        person: &str,
        slice: &Slice,
        cut: Ledger,
        totals: Option<&Totals>,
    ) -> Result<(Vec<Group>, Option<Group>, i64)> {
        let Ledger {
            by,
            sort,
            direction: dir,
            limit,
            offset,
        } = cut;
        // A macro rather than a closure: every query here binds the same eight
        // values in the same order, and a closure cannot hand back a borrowed
        // `Query` without naming a lifetime it does not have.
        let scoped = self.scoped().await?;
        macro_rules! bound {
            ($sql:expr) => {
                sqlx::query($sql)
                    .bind(person)
                    .bind(slice.from)
                    .bind(slice.to)
                    .bind(slice.person.as_deref())
                    .bind(slice.team.as_deref())
                    .bind(slice.find.as_deref())
                    .bind(offset)
                    .bind(limit)
                    // Narrowing: whether to, and to what. Always bound, so
                    // every query here still takes the same shape.
                    .bind(slice.within.is_some())
                    .bind(slice.within.as_ref().and_then(|(_, k)| k.clone()))
                    // `$11`, the organisation these rows must belong to.
                    // Bound here rather than at each call site so every query
                    // in this family takes the same shape — and so the keys
                    // the detail and model queries add start at `$12`.
                    .bind(scoped.org_id())
            };
        }

        let within = slice.within.as_ref().map(|(d, _)| *d);
        let page = self.ledger_sql(by, sort, dir, false, within);
        let rows = bound!(&page)
            .fetch_all(scoped.pool())
            .await
            .context("reading the ledger")?;

        let mut total = 0i64;
        let mut groups: Vec<Group> = Vec::with_capacity(rows.len());
        for r in rows {
            total = r.get("total");
            groups.push(Group {
                key: r.get("key"),
                name: r.get("name"),
                models: Vec::new(),
                tokens: r.get("tokens"),
                cost_usd: r.get("cost_usd"),
                priced_rows: r.get("priced_rows"),
                rows: r.get("rows"),
                turns: 0,
                conversations: 0,
                workspaces: 0,
                people: 0,
                tasks: 0,
                first_at: r.get("first_at"),
                last_at: r.get("last_at"),
                children: Vec::new(),
            });
        }

        // Detail for the drawn rows only, keyed by what came back.
        if !groups.is_empty() {
            let keys: Vec<String> = groups.iter().filter_map(|g| g.key.clone()).collect();
            let has_null = groups.iter().any(|g| g.key.is_none());
            let at = |g: &Group| g.key.clone();

            let detail = self.ledger_detail_sql(by, within);
            for r in bound!(&detail)
                .bind(&keys)
                .bind(has_null)
                .fetch_all(scoped.pool())
                .await
                .context("counting what the drawn rows are made of")?
            {
                let k: Option<String> = r.get("key");
                if let Some(g) = groups.iter_mut().find(|g| at(g) == k) {
                    g.turns = r.get("turns");
                    g.conversations = r.get("conversations");
                    g.workspaces = r.get("workspaces");
                    g.people = r.get("people");
                    g.tasks = r.get("tasks");
                }
            }

            let models = self.ledger_models_sql(by, within);
            for r in bound!(&models)
                .bind(&keys)
                .bind(has_null)
                .fetch_all(scoped.pool())
                .await
                .context("splitting the drawn rows by model")?
            {
                let k: Option<String> = r.get("key");
                if let Some(g) = groups.iter_mut().find(|g| at(g) == k) {
                    g.models.push(ByModel {
                        model: r.get("model"),
                        tokens: r.get("tokens"),
                    });
                }
            }
        }

        // Every row belongs to exactly one group, so the groups add up to the
        // period. On the first page that makes the remainder arithmetic —
        // what the period came to, less what is on screen — and saves grouping
        // two million rows a second time to learn something already known.
        //
        // Only on the first page: past it there are earlier pages between the
        // total and the remainder, and those are not "the rest".
        if offset == 0 && total > limit {
            if let Some(t) = totals {
                let shown: i64 = groups.iter().map(|g| g.tokens).sum();
                let shown_cost: f64 = groups.iter().filter_map(|g| g.cost_usd).sum();
                let shown_priced: i64 = groups.iter().map(|g| g.priced_rows).sum();
                let shown_rows: i64 = groups.iter().map(|g| g.rows).sum();
                return Ok((
                    groups,
                    Some(Group {
                        key: None,
                        name: None,
                        models: Vec::new(),
                        tokens: t.tokens - shown,
                        // NULL stays NULL: a remainder of nothing but Codex has
                        // no price, and zero would claim it was free.
                        cost_usd: t
                            .cost_usd
                            .map(|c| c - shown_cost)
                            .filter(|_| t.priced_rows > shown_priced),
                        priced_rows: t.priced_rows - shown_priced,
                        rows: t.rows - shown_rows,
                        turns: 0,
                        conversations: 0,
                        workspaces: 0,
                        people: 0,
                        tasks: total - limit,
                        first_at: None,
                        last_at: None,
                        children: Vec::new(),
                    }),
                    total,
                ));
            }
        }

        // Only worth asking when something was left out.
        let rest = if total > offset + limit {
            let tail = self.ledger_sql(by, sort, dir, true, within);
            let r = bound!(&tail)
                .fetch_one(&self.pool)
                .await
                .context("adding up the rest of the ledger")?;
            Some(Group {
                key: None,
                name: None,
                models: Vec::new(),
                tokens: r.get("tokens"),
                cost_usd: r.get("cost_usd"),
                priced_rows: r.get("priced_rows"),
                rows: r.get("rows"),
                turns: 0,
                conversations: 0,
                workspaces: 0,
                people: 0,
                tasks: r.get::<i64, _>("groups"),
                first_at: None,
                last_at: None,
                children: Vec::new(),
            })
        } else {
            None
        };

        Ok((groups, rest, total))
    }

    /// What a dimension has to reach for to find a name.
    ///
    /// Only two do. A task's title lives in `consumption_tasks` because the
    /// tracker owns it and we only ever borrowed it; a person's name lives in
    /// `principals`, which is never deleted, so somebody who left is still
    /// drawn by name rather than as an id.
    fn consumption_joins(by: Dimension) -> &'static str {
        match by {
            Dimension::Task => {
                "LEFT JOIN consumption_tasks t ON t.org_id = c.org_id AND t.task_key = c.task_key"
            }
            Dimension::Person => "LEFT JOIN principals p ON p.id = c.ran_as",
            _ => "",
        }
    }
}

/* ── Artifacts ─────────────────────────────────────────────────────────
 *
 * Owned by a person, not by a workspace. Everything here deliberately avoids
 * a foreign key to `sessions`: `reclaim.rs` would follow it within the minute.
 * See `migrations/server/20261023120000_artifacts.sql`.
 */

/// The version being served, and what it needs to serve it.
#[derive(Debug, Clone)]
pub struct CurrentVersion {
    pub id: String,
    pub n: i32,
    pub entry: String,
    /// Provenance, copied at publish. `None` once there never was one.
    pub from_session: Option<String>,
}

/// One artifact, as a list shows it.
#[derive(Debug, Clone, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactRow {
    pub id: String,
    /// Where in the producing session's log this first appeared.
    ///
    /// What the conversation anchors its card to. `None` for rows written
    /// before this existed, which fall back to the end of the transcript.
    pub first_seen_line: Option<i64>,
    /// Where it is filed. `u/<somebody>/<slug>` until it is moved.
    pub path: ft_core::ResourcePath,
    /// Whether the asker may move it — drawn as the move control, and
    /// re-decided server-side by `may_share` whatever the client drew.
    pub may_share: bool,
    /// True when it is filed at the asker's own root rather than shared.
    pub mine: bool,
    /// The version currently served.
    ///
    /// Exposed because the picker injected into the page identifies itself by
    /// it — a note belongs to the bytes it was written on, not to the artifact
    /// in general — so a client that cannot name the version cannot complete
    /// the handshake, and Annotate stays dead with nothing to say why.
    pub version_id: Option<String>,
    /// Whether this version has been photographed yet.
    ///
    /// What the library draws instead of mounting the artifact, and what tells
    /// a client which versions still need a picture taking. False is an
    /// ordinary state — a version is published before anything has rendered
    /// it — so the tile shows a placeholder rather than an error.
    pub has_poster: bool,
    pub title: String,
    pub slug: String,
    pub version: i32,
    pub bytes: i64,
    pub from_session_id: Option<String>,
    pub from_workspace_name: Option<String>,
    pub updated_at: chrono::DateTime<chrono::Utc>,
}

impl Db {
    /// The version an address currently points at.
    pub async fn artifact_current(
        &self,
        id: &ft_core::ArtifactId,
    ) -> Result<Option<CurrentVersion>> {
        let row = sqlx::query(
            "SELECT v.id, v.n, v.entry, a.from_session_id
               FROM artifacts a
               JOIN artifact_versions v ON v.id = a.current_version_id
              WHERE a.id = $1",
        )
        .bind(id.as_str())
        .fetch_optional(&self.pool)
        .await
        .context("looking up an artifact's current version")?;

        Ok(row.map(|r| CurrentVersion {
            id: r.get("id"),
            n: r.get("n"),
            entry: r.get("entry"),
            from_session: r.get("from_session_id"),
        }))
    }

    /// One file out of one version.
    pub async fn artifact_file(
        &self,
        version_id: &str,
        path: &str,
    ) -> Result<Option<crate::artifact::Stored>> {
        let row = sqlx::query(
            "SELECT content_type, body FROM artifact_files WHERE version_id = $1 AND path = $2",
        )
        .bind(version_id)
        .bind(path)
        .fetch_optional(&self.pool)
        .await
        .context("reading an artifact file")?;

        Ok(row.map(|r| crate::artifact::Stored {
            content_type: r.get("content_type"),
            body: r.get("body"),
        }))
    }

    /// The picture of whatever this artifact currently points at.
    ///
    /// Returns the version id alongside the bytes because that is the
    /// validator the response is cached on — the caller has no other way to
    /// name which render it just received.
    pub async fn artifact_poster(
        &self,
        id: &ft_core::ArtifactId,
    ) -> Result<Option<(String, Vec<u8>)>> {
        let row = sqlx::query(
            "SELECT v.id, v.poster
               FROM artifacts a
               JOIN artifact_versions v ON v.id = a.current_version_id
              WHERE a.id = $1 AND v.poster IS NOT NULL",
        )
        .bind(id.as_str())
        .fetch_optional(&self.pool)
        .await
        .context("reading an artifact's poster")?;

        Ok(row.map(|r| (r.get("id"), r.get("poster"))))
    }

    /// Keep a picture of a version, if it does not already have one.
    ///
    /// `WHERE poster IS NULL` is what makes two clients looking at the same
    /// library harmless: both notice the gap, both render, and the second
    /// write is a no-op rather than a conflict or a needless rewrite of the
    /// same page. It also means a poster is taken once for the life of a
    /// version, which is the whole saving — a republish makes a new row.
    ///
    /// `false` means somebody else got there first, which is not a failure.
    pub async fn set_artifact_poster(&self, version_id: &str, png: &[u8]) -> Result<bool> {
        let done = sqlx::query(
            "UPDATE artifact_versions
                SET poster = $2, poster_at = now()
              WHERE id = $1 AND poster IS NULL",
        )
        .bind(version_id)
        .bind(png)
        .execute(&self.pool)
        .await
        .context("storing an artifact's poster")?;

        Ok(done.rows_affected() > 0)
    }

    /// Which artifact a version belongs to, if this person may see it.
    ///
    /// **Viewer, and the name says so now** — it was `artifact_version_for_writer`,
    /// which described neither what it checks nor what it is for, on a function
    /// whose whole job is an access decision.
    ///
    /// Viewer is deliberate. A poster is a cache of what a page looks like, not
    /// a change to the artifact, so somebody a directory was shared with can
    /// fill one in. Requiring writer would leave every shared artifact without
    /// a picture for exactly the people it was shared with.
    pub async fn artifact_version_visible_to(
        &self,
        person: &str,
        version_id: &str,
    ) -> Result<Option<String>> {
        use crate::access::{filed_where, Level};
        let sql = format!(
            "SELECT a.id
               FROM artifacts a
               JOIN artifact_versions v ON v.artifact_id = a.id
              WHERE v.id = $2 AND {visible}",
            visible = filed_where("a", 1, 3, Level::Viewer),
        );
        let scoped = self.scoped().await?;
        let row = sqlx::query(&sql)
            .bind(person)
            .bind(version_id)
            .bind(scoped.org_id())
            .fetch_optional(scoped.pool())
            .await
            .context("checking who may photograph an artifact")?;

        Ok(row.map(|r| r.get("id")))
    }

    /// Store a new version, making the artifact if this is the first.
    ///
    /// The slug is the identity: publishing `pricing` twice is version 2 of
    /// one artifact rather than two artifacts. One transaction, because a
    /// version whose files are half-written is a page that renders broken and
    /// would be indistinguishable from one the agent wrote badly.
    #[allow(clippy::too_many_arguments)]
    pub async fn publish_artifact(
        &self,
        owner: &str,
        org: &str,
        slug: &str,
        title: &str,
        entry: &str,
        files: &[(String, String, Vec<u8>)],
        from_session: Option<&str>,
        from_workspace: Option<&str>,
    ) -> Result<(ft_core::ArtifactId, i32)> {
        let mut tx = self.pool.begin().await?;

        let existing: Option<(String, Option<chrono::DateTime<chrono::Utc>>)> = sqlx::query_as(
            "SELECT id, deleted_at FROM artifacts WHERE owner_id = $1 AND slug = $2",
        )
        .bind(owner)
        .bind(slug)
        .fetch_optional(&mut *tx)
        .await?;

        // Tombstoned — the person deleted this slug. Do not resurrect it from
        // the folder the agent left on disk; version 0 tells the caller nothing
        // was published and it should leave the slug alone.
        if let Some((id, Some(_deleted_at))) = &existing {
            let id = ft_core::ArtifactId::from_stored(id.clone());
            tx.rollback().await.ok();
            return Ok((id, 0));
        }
        let existing: Option<String> = existing.map(|(id, _)| id);

        let artifact = match existing {
            // Nothing is written yet. An identical republish must leave this
            // row completely alone — not even `updated_at` — and the check for
            // that is below, after the files are known.
            Some(id) => ft_core::ArtifactId::from_stored(id),
            None => {
                let id = ft_core::ArtifactId::new();
                // Born at the owner's own root. Never into the workspace's
                // directory, however convenient that would be: a mock-up is
                // work in progress, and filing one into a team's directory the
                // moment it exists shares it with everybody by default.
                // Moving it later is one gesture; unsharing something nobody
                // meant to share is not.
                sqlx::query(
                    "INSERT INTO artifacts (id, org_id, owner_id, title, slug,
                                            from_session_id, from_workspace_name,
                                            from_project_id, from_project_name,
                                            created_by, path, first_seen_line)
                     VALUES ($1,$2,$3,$4,$5,$6,$7,
                             -- Which project the producing workspace was in at
                             -- the moment of publication, and what it was
                             -- called. Two facts and not one: the id is a live
                             -- relation the database releases when the project
                             -- goes, the name is Recorded and survives it. Both
                             -- stamped here and nowhere else — the session's
                             -- workspace is destroyed within a minute of its
                             -- last run ending, so this is the only moment the
                             -- chain can be walked at all. Null when the
                             -- workspace was in no project, which is the
                             -- ordinary case.
                             -- Both of these reach `workspaces`, so both name
                             -- the organisation. `$2` is the one the artifact
                             -- is being written into, which is the only one
                             -- whose workspace may stamp its provenance.
                             (SELECT w.project_id FROM sessions s
                                JOIN workspaces w ON w.id = s.workspace_id
                               WHERE s.id = $6 AND s.org_id = $2 AND w.org_id = $2),
                             (SELECT pr.name FROM sessions s
                                JOIN workspaces w ON w.id = s.workspace_id
                                JOIN projects pr ON pr.id = w.project_id
                               WHERE s.id = $6 AND s.org_id = $2 AND w.org_id = $2),
                             $3,
                             -- **Their identity in the organisation this is
                             -- being written into**, which is what `$3`
                             -- alone could not name.
                             --
                             -- It read `WHERE id = $3`, and `$3` is a
                             -- `users.id`. That found a row for as long as
                             -- everybody's principal *was* their account —
                             -- true of every first principal, and so true of
                             -- every self-hosted installation and of
                             -- everybody acting in the organisation their
                             -- account was created in. It is false of
                             -- `Whose::PersonAlsoIn`, whose id is minted
                             -- because the account's is already taken, so
                             -- somebody publishing from a session in a
                             -- *second* organisation matched nothing, `path`
                             -- came back null, and the insert failed on a
                             -- not-null constraint. On
                             -- `cloud.usefiretower.com` that is every
                             -- customer organisation the operator works in.
                             --
                             -- Both halves are needed and neither is
                             -- redundant. `user_id` is the question — which
                             -- principal is this account's — and `org_id`
                             -- is the organisation it is being asked about,
                             -- which `principals_person_per_org` makes
                             -- exactly one row. The `org_isolation` policy
                             -- would narrow this to the same row, and that
                             -- is precisely why the filter is written out:
                             -- a statement whose answer depends on a policy
                             -- returns the wrong thing silently the day it
                             -- is read through an unguarded handle.
                             -- `Db::artifacts_where`, which reads this
                             -- column back, has always asked it this way.
                             (SELECT ('u.' || slug || '.' || $5)::ltree
                                FROM principals
                               WHERE user_id = $3 AND org_id = $2),
                             -- Where the conversation had got to. Stamped only
                             -- here, so the card marks where the artifact
                             -- appeared and does not move when it is edited.
                             (SELECT max(line_no) FROM agent_lines
                               WHERE session_id = $6))",
                )
                .bind(id.as_str())
                .bind(org)
                .bind(owner)
                .bind(title)
                .bind(slug)
                .bind(from_session)
                .bind(from_workspace)
                .execute(&mut *tx)
                .await?;
                id
            }
        };

        // A version identical to the one already current is not a version.
        //
        // The backstop that lets a caller publish whenever it is unsure. The
        // client polls for changes and can be wrong in either direction — a
        // fingerprint that moves when nothing did, a republish after a
        // reconnect — and without this, each of those mints a version, so the
        // history fills with v2..v9 that are all the same page.
        let current: Vec<(String, Vec<u8>)> = sqlx::query_as(
            "SELECT f.path, f.body
               FROM artifact_files f
               JOIN artifacts a ON a.current_version_id = f.version_id
              WHERE a.id = $1
              ORDER BY f.path",
        )
        .bind(artifact.as_str())
        .fetch_all(&mut *tx)
        .await?;

        if !current.is_empty() {
            let mut incoming: Vec<(String, Vec<u8>)> = files
                .iter()
                .map(|(p, _, b)| (p.clone(), b.clone()))
                .collect();
            incoming.sort_by(|a, b| a.0.cmp(&b.0));
            if incoming == current {
                // Identical. No version, no touched timestamp, and above all
                // no change of provenance: a second agent in the same
                // workspace polls the same folder, and letting its republish
                // claim the artifact moved the card into a conversation that
                // had never said anything.
                let n: i32 = sqlx::query_scalar(
                    "SELECT v.n FROM artifact_versions v
                       JOIN artifacts a ON a.current_version_id = v.id
                      WHERE a.id = $1",
                )
                .bind(artifact.as_str())
                .fetch_one(&mut *tx)
                .await?;
                tx.commit().await?;
                return Ok((artifact, n));
            }
        }

        let n: i32 = sqlx::query_scalar(
            "SELECT coalesce(max(n), 0) + 1 FROM artifact_versions WHERE artifact_id = $1",
        )
        .bind(artifact.as_str())
        .fetch_one(&mut *tx)
        .await?;

        let bytes: i64 = files.iter().map(|(_, _, b)| b.len() as i64).sum();
        let version = ft_core::ArtifactVersionId::new();
        sqlx::query(
            "INSERT INTO artifact_versions (id, artifact_id, n, entry, bytes)
             VALUES ($1,$2,$3,$4,$5)",
        )
        .bind(version.as_str())
        .bind(artifact.as_str())
        .bind(n)
        .bind(entry)
        .bind(bytes)
        .execute(&mut *tx)
        .await?;

        for (path, content_type, body) in files {
            sqlx::query(
                "INSERT INTO artifact_files (version_id, path, content_type, body)
                 VALUES ($1,$2,$3,$4)",
            )
            .bind(version.as_str())
            .bind(path)
            .bind(content_type)
            .bind(body)
            .execute(&mut *tx)
            .await?;
        }

        // Provenance is first-writer-wins: `coalesce(column, $n)`, not
        // `coalesce($n, column)`. The second spelling is what shipped, and it
        // meant whichever session published last owned the artifact — so
        // opening a new agent in the same workspace silently took it.
        //
        // Which session *made* a thing does not change when another one edits
        // it. The title does, because that is what the publisher called it.
        // The title is *not* set here, only on insert.
        //
        // Publishing happens every time the agent touches the file, and the
        // title it sends is derived from the folder name — so overwriting
        // would undo a rename within seconds of somebody typing it. The name
        // belongs to whoever named it last on purpose, which is a person
        // pressing enter, not a poller.
        //
        // **`from_project_id` and `from_project_name` are deliberately not
        // here.** They are stamped on the insert and nowhere else. A
        // `coalesce` for them would be a rolling backfill: an artifact that
        // already carries one session's provenance would pick up a project
        // read from a *different*, later publication, pairing a project with
        // a moment that did not make it. That is the same invented fact the
        // migration's preamble refuses to write in bulk, arriving one row at
        // a time instead. Null stays null.
        sqlx::query(
            "UPDATE artifacts
                SET current_version_id = $2,
                    updated_at = now(),
                    from_session_id = coalesce(from_session_id, $3),
                    from_workspace_name = coalesce(from_workspace_name, $4)
              WHERE id = $1",
        )
        .bind(artifact.as_str())
        .bind(version.as_str())
        .bind(from_session)
        .bind(from_workspace)
        .execute(&mut *tx)
        .await?;

        // Only the current version is kept.
        //
        // Deliberately the simplest rule there is, and taken knowing what it
        // costs: there is no going back to the page as it was before this
        // save. The alternative — keep the last two — is worth almost nothing
        // while publishing is driven by polling, because an agent writes a
        // file two or three times inside one turn and "previous" is then the
        // same page from eight seconds ago. Keeping more becomes worth doing
        // when a publish is one deliberate act (the MCP tool, §5), not before.
        //
        // Deleting here rather than in a sweep: the moment a version stops
        // being current is the moment it stops being wanted, and a sweep would
        // be a second mechanism deciding the same thing. `artifact_files`
        // cascades, and so would any note anchored to the version — which is
        // only harmless while notes are not durable. Wiring §8 means revisiting
        // this line, not adding to it.
        sqlx::query("DELETE FROM artifact_versions WHERE artifact_id = $1 AND id <> $2")
            .bind(artifact.as_str())
            .bind(version.as_str())
            .execute(&mut *tx)
            .await?;

        tx.commit().await?;
        Ok((artifact, n))
    }

    /// Every artifact this person may see, newest first.
    ///
    /// `filed_where` rather than `owner_id = $1`: that is the only definition
    /// of "may see this" in the product, and an artifact filed into a
    /// directory has to appear for everybody with a grant on it. Writing a
    /// second predicate here is how two answers come to disagree.
    pub async fn artifacts_of(&self, person: &str) -> Result<Vec<ArtifactRow>> {
        self.artifacts_where(person, None, None, false).await
    }

    /// Every artifact this person may see that was published from a workspace
    /// in this project, newest first.
    ///
    /// **Through the same `filed_where` as every other read, and that is the
    /// whole of why this is not a bare `WHERE from_project_id = $1`.** An
    /// artifact is Placed and is born at its *owner's* root rather than in the
    /// workspace's directory — see the comment above the insert in
    /// [`Self::publish_artifact`] — so a project's artifacts do not inherit
    /// the project's audience. Somebody named on a project, or on the
    /// directory it is filed in, holds nothing on an artifact by that route.
    /// Listing one here unfiltered would be the count disclosure the security
    /// review found on the workspace count, one table along.
    pub async fn artifacts_in_project(
        &self,
        person: &str,
        project: &str,
    ) -> Result<Vec<ArtifactRow>> {
        self.artifacts_where(person, None, Some(project), false)
            .await
    }

    /// Every artifact this person may see, or the one of them named, or the
    /// ones a project's workspaces made.
    ///
    /// One query behind all three so the access predicate cannot come to mean
    /// different things depending on which handler asked.
    async fn artifacts_where(
        &self,
        person: &str,
        one: Option<&str>,
        project: Option<&str>,
        include_deleted: bool,
    ) -> Result<Vec<ArtifactRow>> {
        use crate::access::{filed_where, Level};
        // `$1` is the person and `$2` the organisation, always bound, so the
        // optional filters start at `$3`.
        let only = if one.is_some() { "AND a.id = $3" } else { "" };
        // The next free placeholder, so the two filters can be asked for
        // together without the binds coming apart below.
        let within = match (project.is_some(), one.is_some()) {
            (false, _) => "",
            (true, false) => "AND a.from_project_id = $3",
            (true, true) => "AND a.from_project_id = $4",
        };
        // A tombstoned artifact is gone to everyone but `publish_artifact`,
        // which reads it to refuse resurrecting the slug.
        let alive = if include_deleted {
            ""
        } else {
            "AND a.deleted_at IS NULL"
        };
        let sql = format!(
            "SELECT a.id, a.first_seen_line, a.path::text AS path, a.current_version_id,
                    a.title, a.slug,
                    a.from_session_id, a.from_workspace_name, a.updated_at, v.n, v.bytes,
                    (v.poster IS NOT NULL) AS has_poster,
                    (a.path <@ (SELECT ('u.' || slug)::ltree FROM principals
                                 WHERE user_id = $1 AND org_id = $2)) AS mine,
                    {shareable} AS may_share
               FROM artifacts a
               LEFT JOIN artifact_versions v ON v.id = a.current_version_id
              WHERE {visible} {only} {within} {alive}
              ORDER BY a.updated_at DESC",
            visible = filed_where("a", 1, 2, Level::Viewer),
            shareable = filed_where("a", 1, 2, Level::Writer),
        );
        let scoped = self.scoped().await?;
        let mut q = sqlx::query(&sql).bind(person).bind(scoped.org_id());
        if let Some(id) = one {
            q = q.bind(id);
        }
        if let Some(id) = project {
            q = q.bind(id);
        }
        let rows = q
            .fetch_all(scoped.pool())
            .await
            .context("listing artifacts")?;

        Ok(rows
            .into_iter()
            .map(|r| ArtifactRow {
                id: r.get("id"),
                first_seen_line: r.try_get("first_seen_line").unwrap_or(None),
                path: ft_core::ResourcePath::from_stored(r.get::<String, _>("path")),
                may_share: r.try_get("may_share").unwrap_or(false),
                mine: r.try_get("mine").unwrap_or(false),
                version_id: r.get("current_version_id"),
                has_poster: r.try_get("has_poster").unwrap_or(false),
                title: r.get("title"),
                slug: r.get("slug"),
                version: r.try_get("n").unwrap_or(0),
                bytes: r.try_get("bytes").unwrap_or(0),
                from_session_id: r.get("from_session_id"),
                from_workspace_name: r.get("from_workspace_name"),
                updated_at: r.get("updated_at"),
            })
            .collect())
    }

    /// One artifact this person may see.
    ///
    /// `artifacts_of` filtered in Rust was how three handlers found a single
    /// row: the address, the rename's answer and the download's access check
    /// each pulled every artifact in the organisation across the wire, ran the
    /// access predicate over all of them, and then kept one. Same predicate,
    /// same answer, one row.
    pub async fn artifact_of(
        &self,
        person: &str,
        id: &ft_core::ArtifactId,
    ) -> Result<Option<ArtifactRow>> {
        Ok(self
            .artifacts_where(person, Some(id.as_str()), None, false)
            .await?
            .into_iter()
            .next())
    }

    /// Like [`Self::artifact_of`] but finds a tombstoned one too. For the
    /// publish handler, so it can hand a deleted slug's row back to a watcher
    /// instead of recreating it.
    pub async fn artifact_of_any(
        &self,
        person: &str,
        id: &ft_core::ArtifactId,
    ) -> Result<Option<ArtifactRow>> {
        Ok(self
            .artifacts_where(person, Some(id.as_str()), None, true)
            .await?
            .into_iter()
            .next())
    }

    /// Give an artifact the name a person chose.
    ///
    /// The **title** only. The slug is the folder the agent writes into and
    /// the key a republish is matched on — renaming that would orphan the
    /// artifact and the next save would appear as a second one.
    ///
    /// Writer, not viewer: this changes something, and reading at viewer then
    /// writing is the first mistake `paths-and-ownership.md` names.
    pub async fn rename_artifact(
        &self,
        person: &str,
        id: &ft_core::ArtifactId,
        title: &str,
    ) -> Result<bool> {
        use crate::access::{filed_where, Level};
        let sql = format!(
            "UPDATE artifacts a SET title = $3, updated_at = now()
              WHERE a.id = $2 AND {allowed}",
            allowed = filed_where("a", 1, 4, Level::Writer),
        );
        let scoped = self.scoped().await?;
        let done = sqlx::query(&sql)
            .bind(person)
            .bind(id.as_str())
            .bind(title)
            .bind(scoped.org_id())
            .execute(scoped.pool())
            .await
            .context("renaming an artifact")?;
        Ok(done.rows_affected() > 0)
    }

    /// Remove an artifact and everything under it.
    ///
    /// Writer, like renaming. The versions and their bytes go with it by
    /// cascade, and so does any note anchored to one — which is the whole of
    /// what deleting an artifact means, and why it is asked about first.
    /// Tombstone an artifact: mark it deleted and free its bytes, but keep the
    /// row. The agent's folder is still on disk, and the auto-publisher would
    /// recreate the artifact from it; a row that remains, marked `deleted_at`,
    /// is what `publish_artifact` reads to refuse that. The versions and their
    /// files go, so nothing is stored for a page nobody will see again.
    pub async fn delete_artifact(&self, person: &str, id: &ft_core::ArtifactId) -> Result<bool> {
        use crate::access::{filed_where, Level};
        let scoped = self.scoped().await?;
        let mut tx = scoped.pool().begin().await?;
        let sql = format!(
            "UPDATE artifacts a SET deleted_at = now(), current_version_id = NULL \
               WHERE a.id = $2 AND a.org_id = $3 AND a.deleted_at IS NULL AND {allowed}",
            allowed = filed_where("a", 1, 3, Level::Writer),
        );
        let done = sqlx::query(&sql)
            .bind(person)
            .bind(id.as_str())
            .bind(scoped.org_id())
            .execute(&mut *tx)
            .await
            .context("deleting an artifact")?;
        if done.rows_affected() > 0 {
            // `on delete cascade` from versions takes the files with them.
            sqlx::query("DELETE FROM artifact_versions WHERE artifact_id = $1")
                .bind(id.as_str())
                .execute(&mut *tx)
                .await
                .context("freeing a deleted artifact's bytes")?;
        }
        tx.commit().await?;
        Ok(done.rows_affected() > 0)
    }

    /// Every file of an artifact's current version, for an export.
    pub async fn artifact_bundle(
        &self,
        id: &ft_core::ArtifactId,
    ) -> Result<Option<(String, i32, Vec<(String, Vec<u8>)>)>> {
        let head = sqlx::query(
            "SELECT a.slug, v.n FROM artifacts a
               JOIN artifact_versions v ON v.id = a.current_version_id
              WHERE a.id = $1",
        )
        .bind(id.as_str())
        .fetch_optional(&self.pool)
        .await
        .context("looking up an artifact to export")?;

        let Some(head) = head else { return Ok(None) };

        let files: Vec<(String, Vec<u8>)> = sqlx::query_as(
            "SELECT f.path, f.body FROM artifact_files f
               JOIN artifacts a ON a.current_version_id = f.version_id
              WHERE a.id = $1 ORDER BY f.path",
        )
        .bind(id.as_str())
        .fetch_all(&self.pool)
        .await
        .context("reading an artifact's files")?;

        Ok(Some((head.get("slug"), head.get("n"), files)))
    }

    /// The organisation a session belongs to, for stamping an artifact a
    /// worker left behind.
    ///
    /// **It used to read `users.org_id`** — the organisation the *owner's
    /// account* was created in — and M3 takes that column away for the reason
    /// that makes this a defect rather than a rename: somebody who switched
    /// to another organisation and started a workspace there would have had
    /// its artifacts stamped with the organisation they signed up in, which
    /// is a row written into the wrong tenant by a path no filter sits on.
    /// The session carries the answer, it is the thing the artifact is *of*,
    /// and `sessions.org_id` has been `not null` since
    /// `20261204120000_sessions_org.sql`.
    ///
    /// Keyed by a ULID, so there is nothing for an organisation to narrow —
    /// and narrowing it would be circular, since this is what says which
    /// organisation to narrow to.
    pub async fn org_of_session(&self, session: &ft_core::SessionId) -> Result<Option<String>> {
        sqlx::query_scalar("SELECT org_id FROM sessions WHERE id = $1")
            .bind(session.as_str())
            .fetch_optional(&self.pool)
            .await
            .context("finding which organisation a session is in")
    }
}
