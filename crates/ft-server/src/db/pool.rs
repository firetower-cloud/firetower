//! The pool, and the share of it any one organisation may hold.
//!
//! Two separate things live here, and they fix two separate faults.
//!
//! **How many connections there are.** This was `max_connections(8)` for the
//! whole process — every HTTP request and all worker event ingestion through
//! eight connections, so one slow query took an eighth of the control plane
//! with it and eight of them took all of it. A Postgres connection is an OS
//! process, so the number cannot simply be raised either: past roughly four
//! per core the server spends its time context-switching and contending on
//! locks, and a bigger pool produces a *worse* failure rather than a later
//! one. So: sized from the machine, clamped at both ends, and configurable
//! for the case where the database is not on this machine at all.
//!
//! **Who may hold them.** Sizing alone does not stop one tenant occupying the
//! pool — it only raises the number of slow queries it takes. [`Pool`] keeps a
//! semaphore per organisation and holds a permit for as long as the query
//! holds a connection, so no organisation can be using more than
//! [`Settings::per_org`] of the pool at once and there is always a share left
//! for everybody else.
//!
//! Today the key is the installation's single organisation, read once from the
//! `installation` row, which makes it a global limit with one key in the map.
//! That is deliberate: the mechanism is the part that is hard to get right and
//! the key is one line. See [`Key`].
//!
//! ## What does *not* take a permit
//!
//! Three things, and they are listed because "everything goes through the gate"
//! is the kind of sentence that stops the next person checking. Each is here on
//! purpose; none of them is a hole to be closed later.
//!
//! | route | why |
//! |---|---|
//! | [`Pool::raw`] — migrations | **Required.** The organisation lives in a table these statements are in the middle of creating, and a migration is nobody's query. One call site, in [`super::Db::migrated`]. |
//! | [`sample`] — the saturation probe | **Required.** It exists to time a real acquisition against the pool. Through the gate it would be timing the gate. One connection every [`SAMPLE_EVERY`]. |
//! | [`Pool::org`] — resolving the key | **Required, and must stay that way.** You need the key to pick the semaphore, so a permit here would be waiting on itself. It is instead bounded by [`LOOK_AGAIN_AFTER`], which is why that throttle is load-bearing rather than tidiness. |
//!
//! Nothing else can reach a connection. `Pool` has no `Deref` to `PgPool` and
//! does not implement `sqlx::Acquire`, so [`Pool::raw`] is the only way out and
//! it greps in one line.
//!
//! ## What it reports
//!
//! There is no metrics system in this process — `tracing` is the whole of the
//! observability — so these go out as structured events on the `db.pool`
//! target ([`TARGET`]), with field names chosen to survive being turned into
//! real metrics later. The names, and nothing else, are the contract:
//!
//! | field                | meaning                                              |
//! |----------------------|------------------------------------------------------|
//! | `pool_size`          | `max_connections` — the ceiling                      |
//! | `pool_connections`   | connections actually established right now           |
//! | `pool_idle`          | established and not checked out                      |
//! | `pool_in_use`        | established and checked out                          |
//! | `pool_used_pct`      | `pool_in_use` as a percentage of `pool_size`         |
//! | `acquire_wait_ms`    | how long a connection took to come, just now         |
//! | `org`                | which organisation's share is being spoken about     |
//! | `org_limit`          | how many connections one organisation may hold       |
//! | `org_in_use`         | how many it is holding                               |
//! | `wait_ms`            | how long it waited for its share                     |
//! | `timeout_ms`         | how long it was willing to wait                      |
//! | `cores`              | what the default was computed from                   |
//! | `size_from`          | `"default"` or the variable it was read from         |
//!
//! Four events carry them. `opened` once at start-up (info); `pool` every
//! [`SAMPLE_EVERY`] (debug, or warn when the pool is full); `waited` when an
//! organisation had to queue for its share (debug); and `gave up` when it
//! waited past the timeout (warn).

use anyhow::{Context, Result};
use futures::stream::{BoxStream, Stream};
use futures::{FutureExt, TryStreamExt};
use sqlx::pool::PoolConnection;
use sqlx::postgres::{PgPoolOptions, PgQueryResult, PgRow, PgStatement, PgTypeInfo};
use sqlx::{
    Connection, Describe, Either, Error, Execute, Executor, PgConnection, PgPool, Postgres,
    Transaction,
};
use std::collections::HashMap;
use std::pin::Pin;
use std::sync::{Arc, RwLock};
use std::task::{Context as TaskContext, Poll};
use std::time::{Duration, Instant};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

/// Where every event here is published. A target of its own so that turning
/// this on is `RUST_LOG=db.pool=debug` and not the whole crate.
pub const TARGET: &str = "db.pool";

/// The role a tenant's query runs as.
///
/// Created by `migrations/server/20261206120000_row_level_security.sql`, with
/// neither `SUPERUSER` nor `BYPASSRLS` and no password, because nothing ever
/// connects as it — it is reached only by `SET LOCAL ROLE` from the session
/// the server already has. That is what makes slice D need no new
/// `DATABASE_URL` and no operator action, which was the hard requirement.
///
/// **Switching to it drops superuser for the duration**, which is the whole
/// design: PostgreSQL decides whether to apply a policy from the *current*
/// user rather than the session user, so the policies bite even though every
/// shipped installation connects as the cluster's bootstrap superuser. The
/// migration proves the switch works before it finishes, and
/// `db::tx_overhead::the_shipped_role_is_constrained_by_every_policy` proves
/// it again against the pool the product actually uses.
pub const TENANT_ROLE: &str = "firetower_tenant";

/// The setting the policies read, and the one [`constrain`] writes.
///
/// A name with a dot in it, which is what PostgreSQL requires of a setting
/// that is not one of its own. The policies ask for it with the missing-is-
/// null flag, so a connection that skipped the preamble sees **nothing**
/// rather than everything — which is the direction to fail in, and the reason
/// the role and the organisation are written by one statement that either
/// lands or does not.
pub const ORG_SETTING: &str = "firetower.org_id";

/// How many connections to open, if the machine's shape is the wrong guess —
/// a database on another machine, mostly, where the cores that matter are not
/// the ones this process can count.
pub const SIZE_ENV: &str = "FIRETOWER_DB_POOL";

/// How much of that pool one organisation may hold at once. Rarely worth
/// setting; the default leaves a quarter of the pool for everybody else.
pub const PER_ORG_ENV: &str = "FIRETOWER_DB_POOL_PER_ORG";

/// Connections per core, for the default.
///
/// The useful range for Postgres is about two to four per core and four is the
/// top of it. Higher is not "more throughput, more risk" — it is less
/// throughput, because every connection is an OS process and the server starts
/// spending its time switching between them and contending for locks.
const PER_CORE: usize = 4;

/// The narrowest and widest pools that can be asked for, whatever is
/// configured. The floor is there so a mistyped variable cannot produce a
/// control plane with two connections; the ceiling is [`PER_CORE`]'s argument
/// again, as a number rather than a rule, for the machines where the variable
/// is set by hand.
const MIN: usize = 4;
const MAX: usize = 64;

/// What the pool this replaces made available: eight connections, every one of
/// them usable by the single organisation an installation has.
const REPLACED: usize = 8;

/// What the default never drops below.
///
/// **Not [`REPLACED`] itself**, which is the obvious answer and leaves a small
/// machine worse off than it started. Three quarters of 8 is 6, so a floor of
/// eight would have handed a one- or two-core box six usable connections where
/// it had eight — this change costing capacity on exactly the machines with the
/// least of it. The floor is instead the smallest pool whose *share* is still
/// [`REPLACED`], which is what makes "nothing comes out of this smaller than it
/// went in" true rather than nearly true.
const DEFAULT_FLOOR: usize = (REPLACED * 4).div_ceil(3);

/// How long to wait for a connection before giving up. Unchanged.
const ACQUIRE_TIMEOUT: Duration = Duration::from_secs(10);

/// How often the pool says how full it is.
pub const SAMPLE_EVERY: Duration = Duration::from_secs(30);

/// How much of the pool one organisation may hold: three quarters of it, so a
/// quarter is always there for everybody else.
///
/// Not a half, which is the obvious number and the wrong one. Every
/// installation today has exactly one organisation, so the per-organisation
/// limit *is* the usable size of the pool for almost everybody, and halving it
/// would be this change handing back most of what it just gained. Three
/// quarters keeps the single-organisation case nearly whole while still making
/// "one tenant takes all of it" impossible.
fn share_of(size: usize) -> usize {
    ((size * 3) / 4).max(1)
}

/// How many cores this process can see. One, if the platform will not say.
fn cores() -> usize {
    std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1)
}

/// The shape of the pool, worked out once at start-up.
#[derive(Debug, Clone, Copy)]
pub struct Settings {
    /// `max_connections`.
    pub size: usize,
    /// How many of those one organisation may hold at once.
    pub per_org: usize,
    /// How long either queue will be waited in.
    pub acquire_timeout: Duration,
    /// What the default was computed from.
    pub cores: usize,
    /// `"default"`, or the variable the size was read from.
    pub size_from: &'static str,
}

impl Settings {
    /// From the machine, and from the environment where it says otherwise.
    pub fn chosen() -> Self {
        let cores = cores();
        let (size, size_from) = match read(SIZE_ENV) {
            Some(n) => (held(n, SIZE_ENV, MIN, MAX), SIZE_ENV),
            None => (default_size(cores), "default"),
        };
        // Both ends of this one bite, and neither should bite silently. Above
        // the pool size it is not a limit at all — one tenant is handed the
        // whole pool, which is the fault this exists to fix. Below
        // [`PER_ORG_MIN`] it wedges: the scheduler pins a connection for the
        // whole of every sweep, so a share of one leaves an organisation able
        // to do nothing else while that runs.
        let per_org = read(PER_ORG_ENV)
            .map(|n| held(n, PER_ORG_ENV, PER_ORG_MIN, size))
            .unwrap_or_else(|| share_of(size));
        Self {
            size,
            per_org,
            acquire_timeout: ACQUIRE_TIMEOUT,
            cores,
            size_from,
        }
    }

    /// For a test that wants a pool of a known shape.
    #[cfg(test)]
    pub fn of(size: usize, per_org: usize, acquire_timeout: Duration) -> Self {
        Self {
            size,
            per_org,
            acquire_timeout,
            cores: cores(),
            size_from: "test",
        }
    }
}

/// What to open when nobody has said. [`PER_CORE`] of them, never so few that
/// the share falls below what [`REPLACED`] made available, and never more than
/// [`MAX`].
fn default_size(cores: usize) -> usize {
    (cores * PER_CORE).clamp(DEFAULT_FLOOR, MAX)
}

/// A number from the environment, or nothing if it is absent or not a number.
fn read(name: &'static str) -> Option<usize> {
    let raw = std::env::var(name).ok()?;
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    match raw.parse::<usize>() {
        Ok(0) | Err(_) => {
            tracing::warn!(
                target: TARGET,
                "{name}={raw} is not a number of connections — using the default"
            );
            None
        }
        Ok(n) => Some(n),
    }
}

/// The least of the pool one organisation may be given.
///
/// One is not a share, it is a wedge. The scheduler holds a connection for the
/// duration of every sweep, so an organisation limited to a single connection
/// can do nothing else while one is running.
const PER_ORG_MIN: usize = 2;

/// Held to a range, out loud when it bites — for both variables, because a
/// number that was quietly ignored is worse than one that was refused.
///
/// For the pool size the ceiling is the part that matters: a pool of 200 does
/// not fail later than a pool of 8, it fails worse, with the database too busy
/// switching between connections to finish any of them.
fn held(asked: usize, name: &'static str, low: usize, high: usize) -> usize {
    let kept = asked.clamp(low, high);
    if kept != asked {
        tracing::warn!(
            target: TARGET,
            "{name}={asked} is outside {low}-{high} — using {kept}"
        );
    }
    kept
}

/// Which organisation a query is being run for.
///
/// **The one line that ticket B1 replaces.** It will carry the organisation on
/// the request instead, at which point this becomes "read it from there" and
/// nothing else in this file changes — not the map, not the permit, not the
/// accounting. Until then every installation has exactly one organisation, so
/// there is one key in the map and the limit is global.
#[derive(Clone, Debug)]
enum Key {
    /// Read once from the `installation` row and kept. It cannot change: a
    /// control plane belongs to one organisation for the life of its database.
    ///
    /// **No request reaches this arm, and here is the exact failure if one
    /// ever does again.** Since slice D this key decides more than a
    /// semaphore: it is also the organisation the row-level-security policies
    /// are set to. A request acting in B that runs a query through a handle
    /// on this arm gets the policy set to **A**, the installation's — and an
    /// unfiltered read then returns A's rows to somebody acting in B. That is
    /// the leak direction, not the safe one, and it does not crash and does
    /// not log.
    ///
    /// What keeps requests off it is `crate::AppState::acting_in`, called by
    /// the `api::Acting` extractor before a handler is given anything: every
    /// component in the state it hands over has been moved to
    /// [`Key::Fixed`], and the `org::Home` beside it has moved with it, so
    /// the `WHERE org_id = $1` and the policy follow one resolved answer.
    /// `isolation::resolution::an_unfiltered_read_through_a_handlers_state_sees_one_organisation`
    /// is that asserted with the only statement shape that can fail it.
    ///
    /// What legitimately stays here is work with **no request behind it** —
    /// the fleet, session start-up, the schedule tick, the sweeps. None of
    /// them has a principal to read an organisation off, and the
    /// installation's is the only answer there is.
    /// `isolation::rls::the_default_handle_is_the_installations_organisation`
    /// pins that, so a change to it is a failing test rather than a memory.
    Installation(Arc<Resolver>),
    /// An organisation the caller already resolved — the request's own, via
    /// [`crate::org::Scoped`].
    ///
    /// This is the arm ticket B1 added. Everything else in this file is
    /// unchanged by it: not the map, not the permit, not the accounting. A
    /// pool keyed this way rations the organisation that is actually acting,
    /// rather than the one the installation happens to belong to.
    ///
    /// Also what the tests use, which is the point — two organisations
    /// competing for one pool is now the same mechanism production uses, not
    /// a test-only shape that could drift from it.
    Fixed(Arc<str>),
}

/// What a log line calls an organisation that has not been resolved.
///
/// **A label, and nothing decides anything by comparing against it.** This
/// replaced `const UNKNOWN: &str = "unknown"`, which was a sentinel *in the
/// same namespace as real organisation ids* — so an installation whose
/// organisation was genuinely called `unknown` was treated as unresolved, and
/// under slice D that meant its queries ran unconstrained. Proved by
/// execution: it returned every seeded organisation's rows. An organisation
/// is now an `Option`, so "there is not one" and "there is one, called that"
/// are different values of different shapes and cannot be confused.
///
/// The reasoning is `crate::org::Org`'s, one file over: a thing that decides
/// what you may see does not get to be a string that happened to be in scope.
const NO_ORGANISATION: &str = "<unresolved>";

/// How often to go and look again while there is still nothing to find.
///
/// Without this the lookup is a second round trip on *every* query for as
/// long as an installation has no organisation — which is a short window on a
/// real first boot, and for ever in a test fixture that never creates one.
///
/// **It applies to [`Asking::ForAPermit`] and never to
/// [`Asking::ToConstrain`]**, and that distinction is the whole of what makes
/// refusing safe. A caller picking a semaphore can use "unresolved" — it is a
/// bucket. A caller about to hold a statement to an organisation cannot: it
/// would be refusing on the strength of a stamp somebody else left, and the
/// somebody else is the *unguarded bootstrap*. `deployment_claimed` and
/// `create_first_admin` both stamp this on their way past, so a guarded query
/// arriving in the half second after an installation is created would be
/// refused — a security fix turned into a first-boot outage.
const LOOK_AGAIN_AFTER: Duration = Duration::from_millis(500);

/// Why the organisation is being asked for.
///
/// Two callers with different tolerances for not knowing, named rather than
/// passed as a `bool` because the difference is the subtle part.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Asking {
    /// To pick a semaphore. An unresolved answer is usable — it is its own
    /// bucket — so this may be answered from the throttle.
    ForAPermit,
    /// To hold a statement to an organisation. An unresolved answer **refuses
    /// the query**, so this is never answered from a stale negative: it looks
    /// again unless a look has already happened since this caller arrived.
    ToConstrain,
}

/// Which organisation this Firetower is, and the one lookup that answers it.
#[derive(Debug, Default)]
struct Resolver {
    known: RwLock<Known>,
    /// Held across the round trip, so that a burst of callers makes **one**
    /// lookup and waits for its answer rather than one lookup each.
    ///
    /// This replaced a throttle that was doing two jobs. Coalescing is what
    /// bounds the burst; the throttle is now only about how often to go back
    /// when there is nothing to find. Separating them is what lets
    /// [`Asking::ToConstrain`] ignore the throttle without turning every
    /// guarded query on an unclaimed installation into its own round trip.
    looking: tokio::sync::Mutex<()>,
}

/// What has been learned about which organisation this Firetower is.
#[derive(Debug, Default)]
struct Known {
    /// The answer, once there is one. A control plane belongs to one
    /// organisation for the life of its database, so this is never re-read.
    org: Option<Arc<str>>,
    /// When the last fruitless look was, so that the lookup does not run once
    /// per query while there is nothing to find.
    looked: Option<Instant>,
    /// How many looks have been made.
    ///
    /// Instrumentation, and deliberately not a comment. This lookup has been
    /// wrong three times — once caching only a successful answer, once
    /// stamping its claim after the query instead of before it, and once
    /// answering "unresolved" to a caller that would run unconstrained on
    /// it — and **none of the three showed up as a failing test**. All were
    /// about how often it runs or what it says when it fails, which nothing
    /// could see. Counting is what makes "one look per burst, and none at all
    /// once it is known" an assertion rather than an argument.
    #[cfg(test)]
    looks: usize,
}

impl Resolver {
    /// Whether a fruitless look is recent enough to answer with.
    fn throttled(&self) -> bool {
        self.known
            .read()
            .expect("db.pool org")
            .looked
            .is_some_and(|at| at.elapsed() < LOOK_AGAIN_AFTER)
    }

    /// Whether somebody looked *after* the given moment, so their answer is
    /// at least as fresh as a look this caller would make now.
    fn looked_since(&self, arrived: Instant) -> bool {
        self.known
            .read()
            .expect("db.pool org")
            .looked
            .is_some_and(|at| at > arrived)
    }

    fn resolved(&self) -> Option<Arc<str>> {
        self.known.read().expect("db.pool org").org.clone()
    }
}

/// The semaphores, one per organisation.
#[derive(Debug)]
struct Limits {
    settings: Settings,
    /// Written once per organisation and read on every query. Never held
    /// across an await.
    ///
    /// Keyed by `Option`, so an organisation that has not been resolved has a
    /// bucket of its own that no organisation can collide with — including
    /// one named whatever [`NO_ORGANISATION`] happens to say.
    shares: RwLock<HashMap<Option<Arc<str>>, Arc<Semaphore>>>,
}

impl Limits {
    fn share(&self, org: Option<&Arc<str>>) -> Arc<Semaphore> {
        if let Some(found) = self
            .shares
            .read()
            .expect("db.pool shares")
            .get(&org.cloned())
        {
            return found.clone();
        }
        self.shares
            .write()
            .expect("db.pool shares")
            .entry(org.cloned())
            .or_insert_with(|| Arc::new(Semaphore::new(self.settings.per_org)))
            .clone()
    }
}

/// Whether queries through this handle run as [`TENANT_ROLE`].
///
/// **On by default, and that is the whole value of slice D.** A backstop that
/// only protected queries which had already gone through [`crate::org::Scoped`]
/// would protect the queries that were written correctly and miss the ones
/// that were not — the two layers would fail together, against exactly the
/// failure the second layer exists for. So every handle in the product is
/// [`Guard::On`], and *seeing across organisations is the thing that takes an
/// act*: [`Pool::unguarded`], which greps in one line, at a call site that
/// says why.
///
/// That inverts the thing worth inverting. Forgetting a `WHERE org_id = $1`
/// is safe, because the policy is still there. Forgetting to use `Scoped` is
/// safe, because the handle you reached for instead is guarded too. What is
/// *not* safe by default is looking at the whole deployment, which is a
/// decision somebody has to write down.
///
/// Nine queries in the product genuinely are the deployment's rather than a
/// tenant's — the three scheduler sweeps that fire every organisation's
/// schedules, the start-up sweep over `agent_account_switches`,
/// `accounts::deployment_claimed` and `create_first_admin`, `backfill`'s two
/// `WHERE org_id IS NULL` passes, and `Db::machine_held_elsewhere`. Each of
/// those names `unguarded()` and carries its reason, which is the same
/// standard `docs/org-scoping.md` already sets for a query with no
/// `WHERE org_id` in it, and
/// `isolation::rls::the_guard_is_only_turned_off_where_it_is_meant_to_be`
/// pins the count so a tenth cannot arrive quietly.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Guard {
    /// Every statement runs inside a transaction that first switches to
    /// [`TENANT_ROLE`] and sets the organisation. Both are undone by the
    /// commit.
    On,
    /// Deliberately not. See [`Pool::unguarded`].
    Off,
}

/// The control plane's connection pool.
///
/// Stands in for `PgPool` everywhere a query is run — it is an
/// [`sqlx::Executor`], so `sqlx::query(..).execute(&pool)` reads the same as
/// it always did — and takes an organisation's permit before the query goes
/// anywhere near a connection.
#[derive(Clone, Debug)]
pub struct Pool {
    inner: PgPool,
    limits: Arc<Limits>,
    key: Key,
    guard: Guard,
}

impl Pool {
    /// Connect, with the shape [`Settings::chosen`] worked out.
    pub async fn open(url: &str, settings: Settings) -> Result<Self> {
        let inner = PgPoolOptions::new()
            .max_connections(settings.size as u32)
            .acquire_timeout(settings.acquire_timeout)
            .connect(url)
            .await
            .with_context(|| format!("connecting to {}", super::redacted(url)))?;
        Ok(Self::over(inner, settings))
    }

    /// Around a pool somebody else built — the per-test one, and the tests here.
    pub fn over(inner: PgPool, settings: Settings) -> Self {
        Self {
            inner,
            limits: Arc::new(Limits {
                settings,
                shares: RwLock::new(HashMap::new()),
            }),
            key: Key::Installation(Arc::new(Resolver::default())),
            guard: Guard::On,
        }
    }

    /// The same pool and the same limits, keyed to an organisation the caller
    /// has already resolved.
    ///
    /// **The seam B1 arrived through.** Reach for it via
    /// [`crate::org::Scoped::new`] rather than directly: a pool keyed to an
    /// organisation nobody checked rations the wrong tenant, and `Scoped` is
    /// where that check is proven.
    pub fn as_org(&self, org: &str) -> Self {
        Self {
            inner: self.inner.clone(),
            limits: self.limits.clone(),
            key: Key::Fixed(org.into()),
            // Inherited rather than forced on, so that a handle somebody
            // deliberately opted out of does not quietly opt back in when it
            // is scoped. There is one way to turn the guard off and it is
            // below.
            guard: self.guard,
        }
    }

    /// The same pool, with the row-level-security guard off.
    ///
    /// **The opt-out, and it is meant to be conspicuous.** Everything else in
    /// the product is held to one organisation by the database as well as by
    /// its own `WHERE` clause; this is how a query says it is the
    /// deployment's rather than a tenant's. `grep -n 'unguarded()'` is the
    /// whole list, and every one of them carries a reason the way
    /// `docs/org-scoping.md` requires of a query with no organisation in it.
    ///
    /// Three shapes qualify, and nothing else should:
    ///
    /// | shape | why |
    /// |---|---|
    /// | a sweep that is the clock's, not a tenant's | `schedules_due`, `forget_purged_workspaces`, `claim_teardown`, the start-up sweep over `agent_account_switches` — narrowing them stops the other organisations' work running |
    /// | a question *about* the deployment | `accounts::deployment_claimed`, `Db::machine_held_elsewhere`, `backfill`'s `WHERE org_id IS NULL` — the answer is only meaningful across organisations |
    /// | a test fixture planting what a request could not | the second organisation in `isolation`, and the benchmark's two |
    ///
    /// If what you are writing is none of those, it is a tenant's query and
    /// it belongs on the default path.
    pub fn unguarded(&self) -> Self {
        Self {
            guard: Guard::Off,
            ..self.clone()
        }
    }

    /// This organisation's permit, and the organisation its statements are
    /// held to if this handle is guarded.
    ///
    /// One resolution for both, because they are the same question asked
    /// twice — which organisation is this query for — and asking it twice
    /// would be a second round trip on every statement before the
    /// `installation` row is cached.
    ///
    /// **An unresolvable organisation refuses the query.** It used to run it
    /// unguarded, as the owner, which bypasses every policy — and the window
    /// was not the first-boot sliver the comment here claimed. A *cold cache*
    /// and a *failed lookup* both land in it, so a burst of queries at
    /// process start, or any transient error against the `installation` row,
    /// ran unconstrained and returned every organisation's rows. That was
    /// proved by execution, not argued. Nothing is lost by refusing: the one
    /// path that genuinely has no organisation to be held to is
    /// `create_first_admin`, which creates it, and that opts out by name
    /// through [`Pool::unguarded`] at a call site that says why.
    ///
    /// **Where the organisation comes from, and what slice E must change.**
    /// The same place the `WHERE org_id = $1` gets it: [`Pool::org`], which
    /// is the `installation` row for a handle on [`Key::Installation`] and
    /// the resolved organisation for one on [`Key::Fixed`]. Deliberately the
    /// same, so the filter and the policy cannot be set to two different
    /// organisations. See [`Key::Installation`] for the one way that becomes
    /// wrong.
    async fn gated(&self) -> Result<(OwnedSemaphorePermit, Option<Arc<str>>), Error> {
        if self.guard == Guard::Off {
            // Unguarded, so an unresolved organisation is only ever a
            // semaphore bucket and the throttle may answer it.
            let org = self.org(Asking::ForAPermit).await;
            let permit = self.permit_for(org.as_ref()).await?;
            return Ok((permit, None));
        }
        let Some(org) = self.org(Asking::ToConstrain).await else {
            return Err(unresolved());
        };
        let permit = self.permit_for(Some(&org)).await?;
        Ok((permit, Some(org)))
    }

    /// The pool underneath, for the two things that are not queries:
    /// running migrations, and sweeping the schemas the tests leave behind.
    pub fn raw(&self) -> &PgPool {
        &self.inner
    }

    pub fn settings(&self) -> Settings {
        self.limits.settings
    }

    /// How many times this pool has gone to the `installation` row.
    #[cfg(test)]
    fn lookups(&self) -> usize {
        match &self.key {
            Key::Installation(resolver) => resolver.known.read().expect("db.pool org").looks,
            Key::Fixed(_) => 0,
        }
    }

    /// Which organisation this pool has worked out it belongs to, if it has.
    #[cfg(test)]
    fn resolved(&self) -> Option<Arc<str>> {
        match &self.key {
            Key::Installation(resolver) => resolver.resolved(),
            Key::Fixed(org) => Some(org.clone()),
        }
    }

    /// Say what was opened. Once, at start-up, so that the first question
    /// anybody asks about a saturated pool — how big is it — is already
    /// answered in the log.
    pub fn announce(&self) {
        let s = self.limits.settings;
        tracing::info!(
            target: TARGET,
            pool_size = s.size,
            org_limit = s.per_org,
            cores = s.cores,
            size_from = s.size_from,
            timeout_ms = s.acquire_timeout.as_millis() as u64,
            "opened"
        );
    }

    /// Which organisation the next query is for, if that is known.
    ///
    /// `None` is "not resolved" and it is not a name: not looked yet, no
    /// `installation` row, or a look that failed. What the caller does with
    /// that depends on why it asked — see [`Asking`], and [`Pool::gated`] for
    /// the half that refuses.
    async fn org(&self, asking: Asking) -> Option<Arc<str>> {
        // B1 added the second real source, so both arms are now reachable in
        // a release build and the `cfg(test)` that used to sit on the first
        // is gone.
        let resolver = match &self.key {
            Key::Fixed(org) => return Some(org.clone()),
            Key::Installation(resolver) => resolver,
        };
        // Resolved, and it never changes again — a read lock, because this is
        // every query after the first.
        if let Some(org) = resolver.resolved() {
            return Some(org);
        }
        if asking == Asking::ForAPermit && resolver.throttled() {
            return None;
        }

        // **One lookup per burst, by waiting rather than by stamping.** The
        // claim used to be stamped under a write lock before the round trip,
        // and everybody who saw the stamp was told "unresolved" — which was
        // fine when that only chose a semaphore and is not fine now that it
        // decides whether a statement is constrained. So the burst is bounded
        // by making the others *wait for the answer* instead.
        let arrived = Instant::now();
        let _looking = resolver.looking.lock().await;

        // Somebody may have resolved it while this caller was waiting.
        if let Some(org) = resolver.resolved() {
            return Some(org);
        }
        // A look that happened after this caller arrived answered its
        // question too, so there is nothing to gain from a second one. For a
        // permit the ordinary throttle is enough; for a statement about to be
        // refused, only a look this fresh will do.
        let answered = match asking {
            Asking::ForAPermit => resolver.throttled(),
            Asking::ToConstrain => resolver.looked_since(arrived),
        };
        if answered {
            return None;
        }

        {
            let mut known = resolver.known.write().expect("db.pool org");
            known.looked = Some(Instant::now());
            #[cfg(test)]
            {
                known.looks += 1;
            }
        }

        // Straight at the pool, not through `self`: this is the lookup that
        // decides which permit to take and whether this statement is
        // constrained, so it can be waiting on neither. It is also why there
        // is no circularity to worry about — nothing here goes back through a
        // guarded handle.
        //
        // A failure is first boot — no `installation` row yet, or the
        // migrations still running — or a database that is not answering.
        // Both come back as `None`, and `None` refuses a guarded query.
        let found: Option<Arc<str>> =
            sqlx::query_scalar::<_, String>("SELECT org_id FROM installation")
                .fetch_optional(&self.inner)
                .await
                .ok()
                .flatten()
                .map(Into::into);

        if let Some(org) = &found {
            resolver.known.write().expect("db.pool org").org = Some(org.clone());
        }
        found
    }

    /// This organisation's place in the pool, waited for if it has to be.
    ///
    /// Gives up after [`Settings::acquire_timeout`] rather than waiting for
    /// ever, and gives up the same way the pool itself does — a caller that
    /// could already see `PoolTimedOut` when the pool was full sees it when
    /// its organisation is full, and nothing above here has to learn a new
    /// error.
    async fn permit(&self) -> Result<OwnedSemaphorePermit, Error> {
        let org = self.org(Asking::ForAPermit).await;
        self.permit_for(org.as_ref()).await
    }

    /// The same, for a caller that has already resolved which organisation
    /// this statement is for — see [`Pool::gated`].
    ///
    /// `None` is its own share rather than an error: these are the three
    /// routes that do not take the guard anyway — [`Pool::acquire`] for the
    /// scheduler's session lock, and `prepare_with` and `describe`, which ask
    /// about the shape of a statement and read no row.
    async fn permit_for(&self, org: Option<&Arc<str>>) -> Result<OwnedSemaphorePermit, Error> {
        let share = self.limits.share(org);
        let name = org.map(|o| &**o).unwrap_or(NO_ORGANISATION);
        if let Ok(permit) = share.clone().try_acquire_owned() {
            return Ok(permit);
        }

        let settings = self.limits.settings;
        let queued = Instant::now();
        let waiting = share.clone().acquire_owned();
        match tokio::time::timeout(settings.acquire_timeout, waiting).await {
            Ok(Ok(permit)) => {
                tracing::debug!(
                    target: TARGET,
                    org = %name,
                    wait_ms = queued.elapsed().as_millis() as u64,
                    org_limit = settings.per_org,
                    org_in_use = settings.per_org - share.available_permits(),
                    pool_size = settings.size,
                    "waited"
                );
                Ok(permit)
            }
            // Nothing ever closes these semaphores, so this is unreachable;
            // it is reported as the pool being gone rather than panicked on.
            Ok(Err(_)) => Err(Error::PoolClosed),
            Err(_) => {
                tracing::warn!(
                    target: TARGET,
                    org = %name,
                    wait_ms = queued.elapsed().as_millis() as u64,
                    timeout_ms = settings.acquire_timeout.as_millis() as u64,
                    org_limit = settings.per_org,
                    pool_size = settings.size,
                    "gave up"
                );
                Err(Error::PoolTimedOut)
            }
        }
    }

    /// A transaction, holding this organisation's permit until it ends.
    ///
    /// The permit covers the whole transaction and not each statement in it,
    /// which is the point: a transaction holds a connection from `BEGIN` to
    /// `COMMIT`, and that is exactly the span a slow tenant occupies the pool
    /// for.
    pub async fn begin(&self) -> Result<Tx<'_>, Error> {
        let (permit, held) = self.gated().await?;
        let mut tx = self.inner.begin().await?;
        // The one extra round trip slice D costs a transaction. Inside it,
        // rather than before `BEGIN`, because `SET LOCAL` is what makes both
        // settings revert at the commit — a `SET` that outlived the
        // transaction would ride the connection back into the pool and the
        // next caller would inherit somebody else's organisation.
        if let Some(org) = held {
            constrain(&mut tx, &org).await?;
        }
        Ok(Tx {
            tx,
            _permit: permit,
        })
    }

    /// One connection, held until it is dropped, with the permit alongside it.
    ///
    /// **Not guarded**, and it has one caller: `Db::take_scheduler_lock`,
    /// which holds a session-level advisory lock across a whole scheduler
    /// pass. A session lock is the point there — a transaction one would mean
    /// holding a pool connection open for the two minutes a launch takes — so
    /// there is no transaction to hang a `SET LOCAL` on, and the pass is the
    /// deployment's work rather than a tenant's in any case.
    pub async fn acquire(&self) -> Result<Conn, Error> {
        let permit = self.permit().await?;
        let conn = self.inner.acquire().await?;
        Ok(Conn {
            conn,
            _permit: permit,
        })
    }
}

/// What a guarded query is refused with when the organisation is not known.
///
/// **Refusing is the whole point**, so this is worth a word. The alternative
/// — running the statement unconstrained — is a cross-tenant read the moment
/// there is more than one organisation, and on one organisation it is a
/// statement that reads as protected and is not. An error here is a failed
/// request; the other is a silent one that succeeds with somebody else's
/// rows.
///
/// `Configuration` rather than a database error because nothing went wrong in
/// the database: the control plane could not work out which organisation it
/// was acting in. It reaches a caller through `anyhow`, which will add the
/// context the call site gives it.
fn unresolved() -> Error {
    Error::Configuration(
        "could not work out which organisation this query is for, so it was refused \
         rather than run without the organisation filter the database enforces. This \
         is first boot before an administrator exists, or the installation row did \
         not answer."
            .into(),
    )
}

/// Hand a connection to [`TENANT_ROLE`], for this transaction only.
///
/// **One statement, and that is deliberate.** The role and the organisation
/// have to arrive together or not at all: a connection holding the role with
/// no organisation sees nothing, and a connection holding the organisation
/// with no role is not constrained by anything. One round trip also keeps the
/// wrapper at the four the D0 benchmark priced — `BEGIN`, this, the query,
/// `COMMIT` — rather than five.
///
/// `set_config('role', …)` rather than `SET LOCAL ROLE …`, because `SET` will
/// not take a bound parameter and an organisation interpolated into SQL is
/// the shape of defect this whole programme is about not shipping. The two
/// are the same thing: `SET ROLE x` is `SET role = x`, and `role` is an
/// ordinary setting. `true` is the local flag, so the commit undoes both.
async fn constrain(conn: &mut PgConnection, org: &str) -> Result<(), Error> {
    sqlx::query("SELECT set_config('role', $1, true), set_config($2, $3, true)")
        .bind(TENANT_ROLE)
        .bind(ORG_SETTING)
        .bind(org)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// A transaction and the permit it is running under.
///
/// Derefs to the connection, the way [`Transaction`] itself does, so `&mut *tx`
/// is still what a statement runs against and `tx.commit()` still ends it.
/// [`Tx::tx`] is for the handful of helpers that want the transaction itself.
pub struct Tx<'c> {
    tx: Transaction<'c, Postgres>,
    _permit: OwnedSemaphorePermit,
}

// Straight through to the connection, the way `Transaction` itself derefs,
// so that `&mut *tx` is the same `&mut PgConnection` every statement in this
// crate is already written against.
impl std::ops::Deref for Tx<'_> {
    type Target = PgConnection;
    fn deref(&self) -> &Self::Target {
        &self.tx
    }
}

impl std::ops::DerefMut for Tx<'_> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.tx
    }
}

impl<'c> Tx<'c> {
    /// The transaction itself, for the handful of helpers that take one so
    /// that a caller can pass their own transaction in.
    pub fn tx(&mut self) -> &mut Transaction<'c, Postgres> {
        &mut self.tx
    }
}

impl Tx<'_> {
    pub async fn commit(self) -> Result<(), Error> {
        self.tx.commit().await
    }

    #[allow(dead_code)]
    pub async fn rollback(self) -> Result<(), Error> {
        self.tx.rollback().await
    }
}

/// A connection and the permit it is running under.
pub struct Conn {
    conn: PoolConnection<Postgres>,
    _permit: OwnedSemaphorePermit,
}

impl std::ops::Deref for Conn {
    type Target = PgConnection;
    fn deref(&self) -> &Self::Target {
        &self.conn
    }
}

impl std::ops::DerefMut for Conn {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.conn
    }
}

/// A stream with a permit riding along, so the permit is given back when the
/// rows stop rather than when the query was issued.
struct Held<S> {
    inner: S,
    _permit: OwnedSemaphorePermit,
}

impl<S: Stream + Unpin> Stream for Held<S> {
    type Item = S::Item;
    fn poll_next(self: Pin<&mut Self>, cx: &mut TaskContext<'_>) -> Poll<Option<S::Item>> {
        Pin::new(&mut self.get_mut().inner).poll_next(cx)
    }
}

/// Every query in the control plane goes through here.
///
/// Each method is the pool's own, with a permit taken first and held for as
/// long as the query holds a connection. The permit is this organisation's,
/// so the most of the pool it can ever be occupying is its share of it.
///
/// ## What slice D added, and what it costs
///
/// On a handle [`Pool::as_org`] produced — a tenant's, reached through
/// [`crate::org::Scoped`] — a statement is no longer one round trip. It is
/// `BEGIN`, [`constrain`], the statement, `COMMIT`, because `SET LOCAL` only
/// exists inside a transaction and a session-level `SET` would ride a pooled
/// connection into somebody else's request. Four round trips instead of one
/// is exactly what ticket D0 measured before any of this was written; see
/// [`super::tx_overhead`] for the numbers rather than the arithmetic.
///
/// `sqlx` funnels `fetch_all`, `fetch_one`, `fetch_optional` and `execute`
/// through the two methods below, so there is nowhere else to put this.
///
/// **The rows are collected before the commit**, which is forced rather than
/// chosen: the transaction has to end on the way out of this call, so a
/// stream that outlived it would be reading from a connection that had
/// already been handed back. Every reader in this crate is `fetch_all`,
/// `fetch_one` or `fetch_optional`, each of which collects anyway — there is
/// not one `.fetch(` against a pool in `ft-server` — so nothing is buffering
/// that was not buffering before.
///
/// One thing that is *not* a problem, said because it looks like one: both
/// kinds of handle share the same connections, and `sqlx` caches prepared
/// statements on them. A plan made under one role is not reused under
/// another — PostgreSQL records which role a plan's row-level security was
/// resolved for and re-plans when it changes. The cost of that is why
/// [`super::tx_overhead`] throws away the first queries after it moves a
/// policy.
impl<'p> Executor<'p> for &'p Pool {
    type Database = Postgres;

    fn fetch_many<'e, 'q: 'e, E>(
        self,
        query: E,
    ) -> BoxStream<'e, Result<Either<PgQueryResult, PgRow>, Error>>
    where
        'p: 'e,
        E: 'q + Execute<'q, Postgres>,
    {
        Box::pin(
            async move {
                let (permit, held) = match self.gated().await {
                    Ok(both) => both,
                    Err(e) => {
                        return Box::pin(futures::stream::once(std::future::ready(Err(e))))
                            as BoxStream<'e, _>
                    }
                };
                let Some(org) = held else {
                    return Box::pin(Held {
                        inner: self.inner.fetch_many(query),
                        _permit: permit,
                    });
                };
                let got: Result<Vec<_>, Error> = async {
                    let mut conn = self.inner.acquire().await?;
                    let mut tx = conn.begin().await?;
                    constrain(&mut tx, &org).await?;
                    let rows = (&mut *tx).fetch_many(query).try_collect().await?;
                    tx.commit().await?;
                    Ok(rows)
                }
                .await;
                // Given back here rather than ridden out on the stream: the
                // connection has already gone, so the share this organisation
                // is occupying is zero from this point and holding the permit
                // would ration it for time it is not using.
                drop(permit);
                match got {
                    Ok(rows) => Box::pin(futures::stream::iter(rows.into_iter().map(Ok))),
                    Err(e) => Box::pin(futures::stream::once(std::future::ready(Err(e)))),
                }
            }
            .flatten_stream(),
        )
    }

    fn fetch_optional<'e, 'q: 'e, E>(
        self,
        query: E,
    ) -> futures::future::BoxFuture<'e, Result<Option<PgRow>, Error>>
    where
        'p: 'e,
        E: 'q + Execute<'q, Postgres>,
    {
        Box::pin(async move {
            let (_permit, held) = self.gated().await?;
            let Some(org) = held else {
                return self.inner.fetch_optional(query).await;
            };
            let mut conn = self.inner.acquire().await?;
            let mut tx = conn.begin().await?;
            constrain(&mut tx, &org).await?;
            // On the error path `tx` is dropped unawaited, which is how
            // `sqlx` rolls a transaction back — so a statement the policy
            // refuses hands the connection back clean rather than poisoned.
            let got = (&mut *tx).fetch_optional(query).await?;
            tx.commit().await?;
            Ok(got)
        })
    }

    /// Not guarded, and neither is [`Executor::describe`] below: both ask
    /// the server about the *shape* of a statement and neither reads a row,
    /// so there is nothing for a policy to filter. Wrapping them would buy
    /// three round trips and no isolation.
    fn prepare_with<'e, 'q: 'e>(
        self,
        sql: &'q str,
        parameters: &'e [PgTypeInfo],
    ) -> futures::future::BoxFuture<'e, Result<PgStatement<'q>, Error>>
    where
        'p: 'e,
    {
        Box::pin(async move {
            let _permit = self.permit().await?;
            self.inner.prepare_with(sql, parameters).await
        })
    }

    fn describe<'e, 'q: 'e>(
        self,
        sql: &'q str,
    ) -> futures::future::BoxFuture<'e, Result<Describe<Postgres>, Error>>
    where
        'p: 'e,
    {
        Box::pin(async move {
            let _permit = self.permit().await?;
            self.inner.describe(sql).await
        })
    }
}

/// How full the pool is, every [`SAMPLE_EVERY`], for as long as the process runs.
///
/// The wait is measured rather than inferred: it asks the pool for a
/// connection and times how long that took. Counts alone cannot tell a pool
/// that is busy from a pool that is blocking, and the second one is the
/// failure this ticket exists to make visible.
pub async fn watch(pool: Pool) {
    loop {
        tokio::time::sleep(SAMPLE_EVERY).await;
        sample(&pool).await;
    }
}

async fn sample(pool: &Pool) {
    let settings = pool.limits.settings;
    let asked = Instant::now();
    // The pool's own, not an organisation's: this is measuring the pool.
    let got = pool.inner.acquire().await;
    let waited = asked.elapsed().as_millis() as u64;
    let open = pool.inner.size() as usize;
    let idle = pool.inner.num_idle();
    let in_use = open.saturating_sub(idle);
    drop(got);

    let used_pct = (in_use * 100 / settings.size.max(1)) as u64;
    // Warned about rather than noted once it is actually full, because by
    // then somebody is being made to wait and the counts are the evidence.
    if in_use >= settings.size || waited >= settings.acquire_timeout.as_millis() as u64 / 2 {
        tracing::warn!(
            target: TARGET,
            pool_size = settings.size,
            pool_connections = open,
            pool_idle = idle,
            pool_in_use = in_use,
            pool_used_pct = used_pct,
            acquire_wait_ms = waited,
            org_limit = settings.per_org,
            "pool"
        );
    } else {
        tracing::debug!(
            target: TARGET,
            pool_size = settings.size,
            pool_connections = open,
            pool_idle = idle,
            pool_in_use = in_use,
            pool_used_pct = used_pct,
            acquire_wait_ms = waited,
            org_limit = settings.per_org,
            "pool"
        );
    }
}

/// Where the tests' Postgres is. One place, because two of them want it: the
/// per-test schema in [`super::Db::open_for_test`], and the pools built here.
#[cfg(test)]
pub fn test_url() -> String {
    std::env::var("DATABASE_URL")
        .unwrap_or_else(|_| "postgres://firetower:firetower@localhost:5433/firetower".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use sqlx::Row as _;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// How big the pools in these tests are, and how much of one organisation
    /// may have. The same arithmetic as production — `share_of(4) == 3` — so
    /// what these show is the shipped rule and not a rule invented for a test.
    const SIZE: usize = 4;
    const PER_ORG: usize = 3;
    /// Long enough to be unambiguously slow, short enough that the suite does
    /// not notice.
    const SLOW: &str = "SELECT pg_sleep(3)";
    /// A second to get a connection, against three-second queries: the gap is
    /// what makes "it timed out" and "it did not" a fact rather than a race.
    const GIVE_UP_AFTER: Duration = Duration::from_secs(1);
    /// More work than the pool can hold at once.
    const BUSY: usize = 8;

    async fn connected() -> PgPool {
        let url = test_url();
        PgPoolOptions::new()
            .max_connections(SIZE as u32)
            .acquire_timeout(GIVE_UP_AFTER)
            .connect(&url)
            .await
            .unwrap_or_else(|e| {
                panic!(
                    "these tests need Postgres. Start it with `just db`, or set \
                     DATABASE_URL. Tried {}: {e}",
                    super::super::redacted(&url)
                )
            })
    }

    fn governed(inner: PgPool) -> Pool {
        Pool::over(inner, Settings::of(SIZE, PER_ORG, GIVE_UP_AFTER))
    }

    /// Long enough for the slow queries to have taken what they are going to
    /// take, short enough to be nowhere near [`SLOW`].
    async fn settle() {
        tokio::time::sleep(Duration::from_millis(400)).await;
    }

    /// **The fault, reproduced.** One tenant's slow queries, one pool, and
    /// everybody else gets an error.
    ///
    /// This is the control for the test below it, and it is here rather than
    /// in a script because the difference between the two is the whole of
    /// what this change claims.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn ungoverned_one_tenant_takes_the_whole_pool() {
        let pool = connected().await;

        let mut busy = Vec::new();
        for _ in 0..BUSY {
            let pool = pool.clone();
            busy.push(tokio::spawn(async move {
                let _ = sqlx::query(SLOW).execute(&pool).await;
            }));
        }
        settle().await;

        let asked = Instant::now();
        let answer = sqlx::query("SELECT 1").execute(&pool).await;
        let waited = asked.elapsed();

        assert!(
            answer.is_err(),
            "a pool with no per-organisation limit let a second tenant through \
             in {waited:?} — the control for the test below does not reproduce \
             the fault it is the control for"
        );
        eprintln!(
            "  before: pool of {SIZE}, {BUSY} slow queries from one tenant — \
             a second tenant waited {waited:?} and got {:?}",
            answer.err()
        );
        for task in busy {
            let _ = task.await;
        }
    }

    /// **The fix.** The same load, the same pool size, a second organisation
    /// that is served anyway.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn one_organisation_cannot_starve_another() {
        let pool = governed(connected().await);
        let noisy = pool.as_org("org-noisy");
        let quiet = pool.as_org("org-quiet");

        let mut busy = Vec::new();
        for _ in 0..BUSY {
            let noisy = noisy.clone();
            busy.push(tokio::spawn(async move {
                let _ = sqlx::query(SLOW).execute(&noisy).await;
            }));
        }
        settle().await;

        let asked = Instant::now();
        let answer = sqlx::query("SELECT 1").execute(&quiet).await;
        let waited = asked.elapsed();

        assert!(
            answer.is_ok(),
            "a second organisation was refused after {waited:?}: {:?}",
            answer.err()
        );
        assert!(
            waited < GIVE_UP_AFTER,
            "a second organisation was served, but only after {waited:?} — it \
             queued behind the first rather than having a share of its own"
        );
        eprintln!(
            "  after:  pool of {SIZE}, share of {PER_ORG}, {BUSY} slow queries \
             from one organisation — another was served in {waited:?}"
        );
        for task in busy {
            let _ = task.await;
        }
    }

    /// The share is a ceiling and not an average: at no instant is one
    /// organisation holding more than [`Settings::per_org`] connections.
    ///
    /// Counted inside the gate — a transaction is only handed back once the
    /// permit is in hand — so what this measures is connections held and not
    /// requests made.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn an_organisation_never_holds_more_than_its_share() {
        let inner = connected().await;
        // A patient timeout here, because this test wants every task to get
        // its turn rather than to watch the ones that do not.
        let pool = Pool::over(inner, Settings::of(SIZE, PER_ORG, Duration::from_secs(10)));
        let org = pool.as_org("org-counting");

        let now = Arc::new(AtomicUsize::new(0));
        let most = Arc::new(AtomicUsize::new(0));

        let mut busy = Vec::new();
        for _ in 0..BUSY {
            let org = org.clone();
            let (now, most) = (now.clone(), most.clone());
            busy.push(tokio::spawn(async move {
                let tx = org.begin().await.expect("a transaction");
                let holding = now.fetch_add(1, Ordering::SeqCst) + 1;
                most.fetch_max(holding, Ordering::SeqCst);
                tokio::time::sleep(Duration::from_millis(100)).await;
                now.fetch_sub(1, Ordering::SeqCst);
                tx.commit().await.expect("committing");
            }));
        }
        for task in busy {
            task.await.expect("a task");
        }

        let seen = most.load(Ordering::SeqCst);
        assert!(
            seen <= PER_ORG,
            "{BUSY} queries from one organisation held {seen} connections at \
             once, and its share is {PER_ORG}"
        );
        assert!(
            seen > 1,
            "nothing ever overlapped, so this proved nothing — saw {seen}"
        );
    }

    /// A transaction holds the permit until it ends, not until its first
    /// statement does — otherwise the span that actually occupies a connection
    /// is the one span that is not counted.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_transaction_holds_its_share_until_it_commits() {
        let pool = governed(connected().await);
        let org = pool.as_org("org-transacting");

        let mut held = Vec::new();
        for _ in 0..PER_ORG {
            held.push(org.begin().await.expect("a transaction"));
        }

        // Every one of this organisation's permits is now inside a
        // transaction, so its next query waits and gives up.
        let refused = sqlx::query("SELECT 1").execute(&org).await;
        assert!(
            matches!(refused, Err(Error::PoolTimedOut)),
            "an organisation at its limit was served anyway: {refused:?}"
        );

        // Another organisation is unaffected, which is the point of keying it.
        let other = pool.as_org("org-elsewhere");
        sqlx::query("SELECT 1")
            .execute(&other)
            .await
            .expect("another organisation while the first is full");

        for tx in held {
            tx.commit().await.expect("committing");
        }
        sqlx::query("SELECT 1")
            .execute(&org)
            .await
            .expect("the share comes back when the transactions end");
    }

    /// The key is the installation's organisation, read from the row rather
    /// than configured — and read once, not once per query.
    ///
    /// This is the one line ticket B1 replaces, so it is worth a test of its
    /// own: everything above keys off whatever this returns.
    #[tokio::test]
    async fn the_key_is_the_installations_organisation() {
        let (db, _who) = crate::db::Db::open_for_test_owned().await.unwrap();
        let wanted = db.org().await.expect("an organisation");

        // Past the throttle, so the next query is one that actually looks.
        // Everything before this ran while the row was still being created.
        tokio::time::sleep(LOOK_AGAIN_AFTER).await;
        sqlx::query("SELECT 1")
            .execute(db.pool())
            .await
            .expect("a query");

        let got = db
            .pool()
            .resolved()
            .expect("the organisation, after a query");
        assert_eq!(
            &*got, wanted,
            "the pool keyed its limit on something other than the installation's organisation"
        );
    }

    /// **One look, not one per query.** The defect review found: the claim was
    /// stamped *after* the lookup returned, so every query arriving while one
    /// was in flight saw no stamp and went as well — the burst was the size of
    /// the concurrency. Worse, the in-flight window is the pool's own acquire
    /// latency, so under load the ungoverned lookups piled into the pool they
    /// were contending for.
    ///
    /// A database with no organisation in it yet, which is first boot: the
    /// migrations have run and nobody has been created.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_burst_with_no_organisation_yet_looks_once() {
        let db = crate::db::Db::open_for_test().await.unwrap();
        let pool = db.pool().clone();
        assert_eq!(pool.lookups(), 0, "nothing has looked yet");

        const ARRIVING: usize = 24;
        let mut asking = Vec::new();
        for _ in 0..ARRIVING {
            let pool = pool.clone();
            asking.push(tokio::spawn(
                async move { pool.org(Asking::ForAPermit).await },
            ));
        }
        for task in asking {
            let got = task.await.expect("a task");
            assert_eq!(got, None, "there is no organisation to find yet");
        }

        let looks = pool.lookups();
        assert_eq!(
            looks, 1,
            "{ARRIVING} queries arrived with the key unresolved and {looks} of them went to \
             the database. The claim is being stamped after the lookup rather than before \
             it, so the burst is the size of the concurrency."
        );
    }

    /// **And none at all once it is known.** The defect found by reading a
    /// killed run's log: only a *successful* answer was cached, so an
    /// installation with no row re-read it on every single query.
    ///
    /// The waits are what make this mean something. Resolving happens past the
    /// throttle, so it is a real look and not a stale one; asking again happens
    /// well past it, so what stops the second look is the cached answer rather
    /// than the window.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn once_the_organisation_is_known_it_is_never_asked_for_again() {
        let (db, _who) = crate::db::Db::open_for_test_owned().await.unwrap();
        let pool = db.pool().clone();

        tokio::time::sleep(LOOK_AGAIN_AFTER).await;
        let org = pool.org(Asking::ForAPermit).await;
        assert!(org.is_some(), "the organisation exists and should be found");
        let settled = pool.lookups();

        tokio::time::sleep(LOOK_AGAIN_AFTER * 3).await;
        for _ in 0..24 {
            assert_eq!(
                pool.org(Asking::ForAPermit).await,
                org,
                "the answer changed"
            );
            assert_eq!(
                pool.org(Asking::ToConstrain).await,
                org,
                "a guarded caller got a different answer from an unguarded one"
            );
        }
        sqlx::query("SELECT 1")
            .execute(&pool)
            .await
            .expect("an ordinary query");

        assert_eq!(
            pool.lookups(),
            settled,
            "the row was read again after it was already known — three throttle windows \
             later, so this is a cache that does not cache rather than a window that expired"
        );
    }

    /// **Nothing to find degrades, rather than hammering or wedging.** It
    /// answers immediately every time, goes back to the database only once a
    /// window, and never stops going back.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn with_nothing_to_find_it_looks_again_on_the_throttle_and_no_sooner() {
        let db = crate::db::Db::open_for_test().await.unwrap();
        let pool = db.pool().clone();

        assert_eq!(pool.org(Asking::ForAPermit).await, None);
        assert_eq!(pool.lookups(), 1, "the first ask should look");

        for _ in 0..8 {
            assert_eq!(
                pool.org(Asking::ForAPermit).await,
                None,
                "it should still answer"
            );
        }
        assert_eq!(
            pool.lookups(),
            1,
            "it went back to the database inside its own throttle"
        );

        tokio::time::sleep(LOOK_AGAIN_AFTER + Duration::from_millis(100)).await;
        assert_eq!(pool.org(Asking::ForAPermit).await, None);
        assert_eq!(
            pool.lookups(),
            2,
            "it stopped looking altogether — an organisation created after this pool \
             opened would never be noticed"
        );
    }

    /// **A guarded caller does not refuse on a stamp the bootstrap left.**
    ///
    /// The failure this guards is the one that turns a security fix into a
    /// first-boot outage, and it is invisible without a test: the unguarded
    /// bootstrap calls — `deployment_claimed`, `create_first_admin` — go
    /// through this pool and stamp the throttle while there is nothing to
    /// find. The installation row then appears. For the next half second the
    /// throttle says "do not look again", and before this fix a guarded query
    /// arriving in that window was told "unresolved" and **refused**, on a
    /// freshly bootstrapped installation.
    ///
    /// The row is written with two raw inserts rather than through
    /// `create_first_admin`, because that hashes a password and would carry
    /// the test past the throttle it is trying to be inside. The
    /// `ForAPermit` assertion is what proves it still is.
    #[tokio::test]
    async fn a_guarded_caller_does_not_refuse_on_a_stamp_the_bootstrap_left() {
        let db = crate::db::Db::open_for_test().await.unwrap();
        let pool = db.pool().clone();

        // What the bootstrap does on its way past, before anybody exists.
        assert_eq!(pool.org(Asking::ForAPermit).await, None);
        assert_eq!(pool.lookups(), 1, "the first ask should look");

        // And then an installation claims itself.
        let plain = pool.unguarded();
        sqlx::query("INSERT INTO organizations (id, name) VALUES ($1, 'Bootstrapped')")
            .bind("org_bootstrapped")
            .execute(&plain)
            .await
            .expect("an organisation");
        sqlx::query("INSERT INTO installation (org_id) VALUES ($1)")
            .bind("org_bootstrapped")
            .execute(&plain)
            .await
            .expect("the installation row");

        assert_eq!(
            pool.org(Asking::ForAPermit).await,
            None,
            "the throttle expired before this test could ask, so it is not \
             testing the window it means to"
        );
        assert_eq!(
            pool.org(Asking::ToConstrain).await.as_deref(),
            Some("org_bootstrapped"),
            "a caller that is about to hold a statement to an organisation \
             trusted a stale negative stamp. Every query in the half second \
             after an installation is created would be refused"
        );
    }

    /// **A burst of guarded callers makes one lookup and all of them get the
    /// answer.**
    ///
    /// The cold-cache case, which is where the fail-open was. Before this,
    /// everybody arriving while one lookup was in flight was told
    /// "unresolved" — and "unresolved" ran the statement unconstrained, as
    /// the owner, so a burst at process start returned every organisation's
    /// rows. Waiting for the answer is what replaced stamping a claim and
    /// telling everybody else to give up.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_burst_of_guarded_callers_makes_one_lookup_and_all_get_the_answer() {
        let (db, _who) = crate::db::Db::open_for_test_owned().await.unwrap();
        // A handle that has never resolved, against a database that has an
        // organisation to find. `Db::open_for_test_owned` has already warmed
        // its own.
        let cold = Pool::over(db.pool().raw().clone(), db.pool().settings());
        assert_eq!(cold.lookups(), 0, "nothing has looked yet");

        const ARRIVING: usize = 24;
        let mut asking = Vec::new();
        for _ in 0..ARRIVING {
            let cold = cold.clone();
            asking.push(tokio::spawn(
                async move { cold.org(Asking::ToConstrain).await },
            ));
        }
        let mut answers = Vec::new();
        for task in asking {
            answers.push(task.await.expect("a task"));
        }

        let wanted = db.org().await.expect("an organisation");
        for got in &answers {
            assert_eq!(
                got.as_deref(),
                Some(wanted.as_str()),
                "a caller in the cold-cache burst did not get the organisation. \
                 Before slice D's fix it was told `None`, and `None` ran the \
                 statement unconstrained"
            );
        }
        let looks = cold.lookups();
        assert_eq!(
            looks, 1,
            "{ARRIVING} guarded callers arrived with the key unresolved and \
             {looks} of them went to the database. They are meant to wait for \
             one answer, not make one each"
        );
    }

    /// The number the ticket asks for: not eight, and not a hundred either.
    #[test]
    fn the_default_is_sized_from_the_machine() {
        assert_eq!(default_size(1), DEFAULT_FLOOR, "a one-core box");
        assert_eq!(default_size(2), DEFAULT_FLOOR, "a two-core box");
        assert!(
            (32..=64).contains(&default_size(16)),
            "a sixteen-core box should get 32-64, got {}",
            default_size(16)
        );
        assert_eq!(default_size(1024), MAX, "and never more than the ceiling");
    }

    /// **No machine loses capacity.** The share is what an organisation can
    /// actually use, and every installation has exactly one organisation, so
    /// the share — not the pool size — is what has to beat the eight this
    /// replaced. A floor of eight would not have: three quarters of 8 is 6.
    #[test]
    fn a_small_machine_is_not_left_worse_off() {
        for cores in 1..=256 {
            let usable = share_of(default_size(cores));
            assert!(
                usable >= REPLACED,
                "a {cores}-core box gets {usable} usable connections where it had {REPLACED}"
            );
        }
    }

    /// Both ends, for both variables, because a number quietly ignored is
    /// worse than one refused — and the ceiling is the one that matters: a
    /// pool of 200 fails worse than a pool of 8, not later.
    #[test]
    fn a_configured_number_is_held_to_something_sane() {
        assert_eq!(held(200, SIZE_ENV, MIN, MAX), MAX);
        assert_eq!(held(1, SIZE_ENV, MIN, MAX), MIN);
        assert_eq!(held(24, SIZE_ENV, MIN, MAX), 24);

        // A share bigger than the pool is no share at all, and a share of one
        // wedges anything that holds a connection for a while.
        assert_eq!(held(999, PER_ORG_ENV, PER_ORG_MIN, 16), 16);
        assert_eq!(held(1, PER_ORG_ENV, PER_ORG_MIN, 16), PER_ORG_MIN);
        assert_eq!(held(4, PER_ORG_ENV, PER_ORG_MIN, 16), 4);
    }

    /// Three quarters, so a single-organisation installation keeps nearly all
    /// of its pool and still cannot have all of it.
    #[test]
    fn a_share_leaves_room_for_somebody_else() {
        for size in [MIN, 8, 16, 32, MAX] {
            let share = share_of(size);
            assert!(share < size, "{size} leaves nothing for anybody else");
            assert!(share >= size / 2, "{size} gives away more than it keeps");
        }
    }

    /// **Every table the guard needs is reachable by the role it switches to.**
    ///
    /// ## Why this test has to exist under exactly this name
    ///
    /// `20261206120000_row_level_security.sql` cites
    /// `db::pool::tests::the_tenant_role_can_reach_every_table` by name as the
    /// check that its grants held. **It did not exist.** The claim was true —
    /// the grants do hold — but a reader who followed the citation found
    /// nothing, and a reader who did not follow it believed a verification had
    /// happened that never had. That is the same family as every other defect
    /// this programme has turned up, in a shape worth naming on its own: not a
    /// test that cannot fail, but a *citation with no test behind it*.
    ///
    /// **And the comment cannot be corrected.** That migration shipped in
    /// v0.70.0. sqlx checksums every applied version, so changing one byte of
    /// it makes an installation's next upgrade fail with the control plane
    /// refusing to start — the same bind release 1's false note about
    /// `CONCURRENTLY` left behind. So the citation is made true instead of
    /// accurate. **If you move or rename this function you are breaking a
    /// reference in a file that can never be edited to point at the new one.**
    ///
    /// ## What it asserts, and why it can fail
    ///
    /// The constraint on `firetower_tenant` is row-level security, not a thin
    /// privilege list: every tenant query in the product runs through it,
    /// against tables that carry no organisation as well as ones that do. A
    /// grant missed here does not surface as a defence — it surfaces as
    /// `permission denied` on somebody's installation after an upgrade.
    ///
    /// Three things, and the third is the one with a future in it:
    ///
    /// 1. **Every table in the schema**, from the catalogue rather than a list,
    ///    for all four of the privileges the migration grants. A floor on the
    ///    count beside it, so an enumeration that silently returns nothing
    ///    cannot pass vacuously — `isolation::rls::
    ///    every_org_bearing_table_is_under_a_policy` is the pattern.
    /// 2. **The schema and its sequences**, because an `INSERT` into a table
    ///    with a serial column needs the sequence as well as the table, and
    ///    that grant has the same shape and the same way of going missing.
    /// 3. **A table created after the migration ran.** This is the half that
    ///    is easy to leave out and expensive to leave out: the explicit
    ///    `grant … on all tables` covered what existed in v0.70.0, and every
    ///    table since is covered only by `alter default privileges`.
    ///    `memberships` and `mail_settings` are both already in that position.
    ///    A probe table created inside this test asks the mechanism rather
    ///    than its past results, so this test keeps working as a check instead
    ///    of decaying into a snapshot.
    #[tokio::test]
    async fn the_tenant_role_can_reach_every_table() {
        /// Comfortably under the ~70 a migrated schema holds, and far above
        /// anything a broken enumeration would return. It is a floor on the
        /// *count*, not a statement about which tables exist: the list itself
        /// comes from the catalogue, and this only stops an empty answer
        /// reading as success.
        const AT_LEAST: usize = 60;

        let db = crate::db::Db::open_for_test().await.unwrap();
        // The owner's handle: `firetower_tenant` has USAGE on the schema and
        // not CREATE — it runs queries, it does not build schemas — so the
        // catalogue reads and the probe's DDL go through the role that ran the
        // migrations, which is the role a deployment connects as.
        let owner = db.pool().unguarded();

        let rows = sqlx::query(
            "SELECT c.relname::text AS name,
                    has_table_privilege(CAST($1 AS name), c.oid, 'SELECT') AS s,
                    has_table_privilege(CAST($1 AS name), c.oid, 'INSERT') AS i,
                    has_table_privilege(CAST($1 AS name), c.oid, 'UPDATE') AS u,
                    has_table_privilege(CAST($1 AS name), c.oid, 'DELETE') AS d
               FROM pg_class c
               JOIN pg_namespace n ON n.oid = c.relnamespace
              WHERE n.nspname = current_schema()
                AND c.relkind = 'r'
              ORDER BY 1",
        )
        .bind(TENANT_ROLE)
        .fetch_all(&owner)
        .await
        .expect("asking the catalogue which tables the tenant role may reach");

        let out_of_reach: Vec<String> = rows
            .iter()
            .filter(|r| {
                !(r.get::<bool, _>("s")
                    && r.get::<bool, _>("i")
                    && r.get::<bool, _>("u")
                    && r.get::<bool, _>("d"))
            })
            .map(|r| r.get::<String, _>("name"))
            .collect();
        assert!(
            out_of_reach.is_empty(),
            "{TENANT_ROLE} cannot reach {out_of_reach:?}. Every tenant query in              the product runs as that role, so this is `permission denied` on an              installation after an upgrade rather than a defence. If a table was              added by a migration that ran somewhere the default privileges do              not apply, the grant has to be made explicitly in that migration"
        );
        assert!(
            rows.len() >= AT_LEAST,
            "the catalogue answered with {} tables and a migrated schema holds              at least {AT_LEAST}. An enumeration that returns nothing would make              the assertion above pass while proving nothing, which is the one              way this test could go quiet",
            rows.len()
        );

        // The schema itself, and the sequences an INSERT needs beside a table.
        let (schema_usage, sequences, reachable_sequences): (bool, i64, i64) = sqlx::query_as(
            "SELECT has_schema_privilege(CAST($1 AS name), current_schema(), 'USAGE'),
                    count(*),
                    count(*) FILTER (
                        WHERE has_sequence_privilege(CAST($1 AS name), c.oid, 'USAGE')
                          AND has_sequence_privilege(CAST($1 AS name), c.oid, 'SELECT'))
               FROM pg_class c
               JOIN pg_namespace n ON n.oid = c.relnamespace
              WHERE n.nspname = current_schema()
                AND c.relkind = 'S'",
        )
        .bind(TENANT_ROLE)
        .fetch_one(&owner)
        .await
        .expect("asking the catalogue about the schema and its sequences");
        assert!(
            schema_usage,
            "{TENANT_ROLE} has no USAGE on the schema, so none of the grants              above can be exercised at all"
        );
        assert!(sequences > 0, "a migrated schema has sequences in it");
        assert_eq!(
            reachable_sequences, sequences,
            "{TENANT_ROLE} cannot use {} of the schema's {sequences} sequences.              An INSERT needs the sequence as well as the table",
            sequences - reachable_sequences
        );

        // ── and the half that has a future in it ──────────────────────────
        //
        // A table that did not exist when the migration ran. Nothing grants
        // this one by name; it is reached by `alter default privileges` or it
        // is not reached at all. Dropping that line from the migration would
        // leave every assertion above passing — they are all about tables the
        // explicit `grant … on all tables` already covered — and would break
        // the next table anybody adds.
        sqlx::query("CREATE TABLE granted_by_default (id text primary key)")
            .execute(&owner)
            .await
            .expect("creating a probe table as the migration-running role");
        let (s, i, u, d): (bool, bool, bool, bool) = sqlx::query_as(
            "SELECT has_table_privilege(CAST($1 AS name), 'granted_by_default', 'SELECT'),
                    has_table_privilege(CAST($1 AS name), 'granted_by_default', 'INSERT'),
                    has_table_privilege(CAST($1 AS name), 'granted_by_default', 'UPDATE'),
                    has_table_privilege(CAST($1 AS name), 'granted_by_default', 'DELETE')",
        )
        .bind(TENANT_ROLE)
        .fetch_one(&owner)
        .await
        .expect("asking about the probe table");
        assert!(
            s && i && u && d,
            "a table created after the row-level-security migration is not              reachable by {TENANT_ROLE} (select {s}, insert {i}, update {u},              delete {d}). `alter default privileges` is what grants it, and              without that every migration from here on ships a table the              tenant path cannot touch — which lands on a self-upgrading              installation rather than here"
        );
    }
}
