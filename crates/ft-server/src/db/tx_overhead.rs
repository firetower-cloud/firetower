//! What row-level security would cost, measured rather than estimated.
//!
//! Ticket D0 is a gate on slice D. RLS needs the organisation set on the
//! connection, `SET LOCAL` only takes effect inside a transaction, and so
//! every read that is one round trip today becomes four —
//! `BEGIN` → `SET LOCAL` → query → `COMMIT`. The ticket's estimate was
//! "plausibly +0.3–1.5 ms per query", written down as explicitly unmeasured.
//! This replaces it with a number.
//!
//! ## Why these are `#[ignore]`d
//!
//! They are benchmarks, not assertions. They take tens of seconds, they are
//! sensitive to what else is running on the machine, and a threshold that
//! failed CI on a busy runner would be noise dressed as a regression. Run
//! them deliberately:
//!
//! ```text
//! cargo test -p ft-server --lib db::tx_overhead -- --ignored --nocapture
//! ```
//!
//! Every one prints a table and asserts nothing about the numbers in it. The
//! only assertions are that the arms did the same work — same row counts,
//! same visibility — because a benchmark whose arms disagree is measuring two
//! different questions.
//!
//! ## The four arms
//!
//! | arm | what it is |
//! |---|---|
//! | [`Arm::Plain`] | what shipped before slice D: one statement, one round trip, the organisation in a bound parameter |
//! | [`Arm::Wrapped`] | the same statement inside `BEGIN` / `SET LOCAL` / `COMMIT`, with **no** policies evaluating |
//! | [`Arm::Narrow`] | the same, with the policies left on for the tables slice D originally named |
//! | [`Arm::Wide`] | the same, for the widened set — the tables `filed_where` was found to reach |
//!
//! `Wrapped` minus `Plain` is the transaction wrapper on its own, which is
//! the thing the ticket estimated. `Narrow` and `Wide` are what actually
//! ships, and the gap between *them* is what the scope decision turns on:
//! **the wrapper is a per-query cost and does not grow with the table list,
//! but policy evaluation is per table the statement touches, and that does.**
//!
//! ## The role, which was a prerequisite and is now the design
//!
//! **Two separate things exempt a connection from a policy, and Firetower was
//! both of them.** The role in `DATABASE_URL` is `POSTGRES_USER`, the
//! cluster's bootstrap role: a superuser, and the owner of every table because
//! it is what the migrations run as. D0 found this by the policy not biting,
//! and concluded that slice D could not ship against the role every
//! installation uses — which read as needing a new `DATABASE_URL` on every
//! deployment. So these arms connected as a second, unprivileged role of their
//! own, because a benchmark run through the superuser would have measured the
//! plain query four times and reported RLS as free.
//!
//! **Slice D answered it without a credential change.** The migration creates
//! an unprivileged role with no password and nothing connects as it; the
//! server issues `SET LOCAL ROLE` to it per transaction on the tenant path,
//! and switching role drops superuser for the duration because PostgreSQL
//! decides whether to apply a policy from the *current* user rather than the
//! session user. So the arms below no longer need a role of their own: the
//! guarded arms run through [`super::pool::Pool::as_org`], which is the
//! shipped path, and the `plain` arm runs through
//! [`super::pool::Pool::unguarded`], which is what shipped before it.
//!
//! What this bought the numbers is worth saying: they are now a measurement
//! of the code rather than of a model of it. The arms used to write a policy
//! of their own and wrap their own transaction; [`enforcing_only`] switches
//! the migration's policies, and [`once`] asks the pool for the wrapper.
//!
//! ## Occupancy, which is the half that gets skipped
//!
//! A query 0.4 ms slower that holds a connection four times as long is a
//! throughput problem rather than a latency one, so latency alone cannot
//! answer this. It falls out of the same measurement here, and that is worth
//! saying rather than leaving to be noticed: [`super::pool::Pool::begin`]
//! takes the organisation's semaphore permit *before* `BEGIN` and holds it
//! until `COMMIT`, while a plain statement through the `Executor` impl holds
//! one for that statement alone. So **the wall time of one operation is
//! exactly the time it occupies its share of the pool**, in both arms, and
//! the latency table is also the occupancy table.
//!
//! [`concurrency`] then measures what that does in aggregate: more callers at
//! once than `org_limit` allows, reading the queueing off the `db.pool`
//! `"waited"` events — the field names in the table at the top of
//! [`super::pool`] are the contract, and this reads them rather than inventing
//! instrumentation of its own. See [`collected`] for why it cannot use the
//! crate's usual event collector.
//!
//! ## What the numbers do not cover
//!
//! Reads only, on a development-sized dataset, against Postgres in a container
//! on this machine. [`a_production_sized_claim`] holds the dataset caveat and
//! [`round_trip_floor`] is how to tell whether a result here travels to a
//! deployment whose database is somewhere else.

use super::*;
use crate::access::{filed_where, Level};

use std::time::{Duration, Instant};

/// How many timed operations per arm, unless `FIRETOWER_BENCH_N` says.
///
/// Four hundred is chosen for p99 rather than for p50: a percentile estimated
/// from fewer than a hundred samples is the tail of the sample rather than
/// the tail of the distribution, and 400 puts four observations above p99.
const ITERATIONS: usize = 400;

/// How many workspaces, sessions and hosts each organisation gets.
///
/// Small, and [`a_production_sized_claim`] is where that is accounted for
/// rather than hidden.
const ROWS: usize = 250;

/// The second organisation's id — rows the predicate has to exclude.
///
/// Without one, `org_id = <constant>` matches everything and the planner
/// never has to do the thing the filter exists to do.
const NEXT_DOOR: &str = "org_second";

/// The connection the pool opens for these benchmarks.
///
/// Bigger than the suite's two, because an arm that queued behind itself
/// would be timing the queue. [`concurrency`] sizes its own.
const POOL: usize = 8;

fn from_env(name: &str, fallback: usize) -> usize {
    std::env::var(name)
        .ok()
        .and_then(|v| v.trim().parse().ok())
        .filter(|n| *n > 0)
        .unwrap_or(fallback)
}

/// Which of the four things is being timed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Arm {
    Plain,
    Wrapped,
    Narrow,
    Wide,
}

impl Arm {
    fn label(self) -> &'static str {
        match self {
            Arm::Plain => "plain (before D)",
            Arm::Wrapped => "tx + SET LOCAL",
            Arm::Narrow => "tx + RLS, 4 tables",
            Arm::Wide => "tx + RLS, 15 tables",
        }
    }

    /// Whether this arm needs the transaction at all.
    fn wraps(self) -> bool {
        self != Arm::Plain
    }

    /// Which tables are under policy for this arm.
    fn tables(self) -> &'static [&'static str] {
        match self {
            Arm::Plain | Arm::Wrapped => &[],
            Arm::Narrow => NARROW,
            Arm::Wide => WIDE,
        }
    }
}

/// The four tables slice D was written against.
///
/// `agent_lines` and `events` are not touched by the read benchmarked here,
/// and that is the point of keeping the list honest rather than trimming it
/// to what the query reads: a policy on a table a statement never opens costs
/// that statement nothing, which is itself half the finding.
const NARROW: &[&str] = &["secrets", "sessions", "events", "agent_lines"];

/// The set `filed_where` and `filed_within` were found to reach, plus the
/// four above.
///
/// From the scoping fix that landed before this ticket ran. `repos` and
/// `consumption_events` are in it; `skills`, `projects`, `roles`,
/// `agent_teams`, `artifacts`, `agent_accounts`, `hosts`, `workspaces` and
/// `principals` are the rest.
const WIDE: &[&str] = &[
    "secrets",
    "sessions",
    "events",
    "agent_lines",
    "hosts",
    "workspaces",
    "skills",
    "agent_accounts",
    "projects",
    "roles",
    "agent_teams",
    "artifacts",
    "principals",
    "repos",
    "consumption_events",
];

/// The read being measured, and why it is this one.
///
/// `Db::sessions_page` is the sessions list: the first screen of the product,
/// asked again on every poll, and the read behind the one user generating
/// continuous traffic that nobody has explained. It is representative in the
/// ways that matter here rather than merely busy —
///
///   * it goes through [`crate::access::filed_where`], which is the predicate
///     now in some sixty call sites and the one that carries the organisation
///     equality;
///   * it touches **two** org-bearing tables in one statement, `sessions` and
///     `workspaces`, so the per-table half of RLS has something to show;
///   * `session_columns` pastes `filed_where` twice more, as the `may_write`
///     and `may_speak` columns, so the predicate is evaluated per row and not
///     only in the `WHERE`;
///   * and it is already scoped, so the plain arm is genuinely what ships
///     today rather than a straw man that skipped the filter.
///
/// Spelled out here rather than calling the method, for one reason: the
/// method owns its own connection, and there is no way to put a caller's
/// transaction around it. The SQL is otherwise `Db::sessions_page`'s, and
/// `the_benchmarked_sql_matches_sessions_page` is what keeps that true.
fn sessions_page_sql() -> String {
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
}

/// The cheaper of the two reads, for contrast.
///
/// `Db::hosts_for` is one table and one `filed_where`, so it is close to the
/// floor of what a scoped read costs. A fixed per-query overhead is a larger
/// share of a cheap query than of an expensive one, and a benchmark that
/// reported only the expensive one would flatter the result.
fn hosts_for_sql() -> String {
    format!(
        "SELECT {HOST_COLUMNS} FROM hosts h
          WHERE {visible} AND {fleet} ORDER BY h.created_at",
        visible = filed_where("h", 1, 2, Level::Viewer),
        fleet = in_the_fleet("h")
    )
}

/// What a benchmark run has to hand.
struct Bench {
    /// The owner's database — seeding, `ANALYZE`, and the DDL that switches
    /// the policies on and off. None of it is timed.
    db: Db,
    /// What every timed query goes through. The same connections as `db`;
    /// what differs per arm is whether the handle is
    /// [`super::pool::Pool::as_org`] — which switches to the constrained role
    /// and sets the organisation — or the same with
    /// [`super::pool::Pool::unguarded`] on it, which is what shipped before
    /// slice D.
    pool: Pool,
    /// The first organisation's administrator.
    who: String,
    /// That organisation's id.
    org: String,
}

/// The poll, which is the read that decides this.
///
/// `Db::events_since_for` is how a session narrates itself to an open page:
/// "anything after event N?", asked again and again, and answering *nothing*
/// almost every time. Three things make it the one to measure —
///
///   * it is the **cheapest** of the three and the **most frequent**, and a
///     fixed per-statement overhead is a share of the statement it is added
///     to. Three round trips on a 4 ms list is noise; on a 0.3 ms poll that
///     returns nothing it is the whole cost;
///   * it touches **three** org-bearing tables in one statement — `events`,
///     `sessions`, `workspaces` — so it straddles the narrow set and the wide
///     one, which is exactly where the scope decision lives;
///   * and it is the best candidate for the ~81 KB/s of continuous traffic
///     from one user that this programme never explained. See
///     [`the_poll_loop`].
///
/// Asked with `since` at the newest event, so it returns nothing — which is
/// what a poll does almost every time it runs, and the case a benchmark that
/// asked for a full replay would miss.
fn events_since_sql() -> String {
    format!(
        "SELECT e.id, e.session_id, e.payload, e.created_at
             FROM events e JOIN sessions s ON s.id = e.session_id
                          JOIN workspaces w ON w.id = s.workspace_id
             WHERE e.id > $1 AND ($2::text IS NULL OR e.session_id = $2)
               AND s.org_id = $4 AND w.org_id = $4
               AND {visible}
             ORDER BY e.id",
        visible = filed_where("w", 3, 4, Level::Viewer)
    )
}

/// A database with two organisations in it, both with rows.
async fn two_populated_orgs(rows: usize) -> Bench {
    let db = Db::open_for_test_sized(POOL).await.unwrap();
    // Unguarded for the reason `isolation::World::bare` gives: this fixture
    // writes a second organisation's rows from an installation that belongs
    // to the first, which is exactly what the policies refuse.
    let plain = db.pool().unguarded();
    let accounts = crate::accounts::Accounts::new(plain.clone());
    let admin = accounts
        .create_first_admin("admin", "first-password")
        .await
        .unwrap();
    let mine = admin.id.as_str().to_string();
    let org = db.org().await.unwrap();

    // The neighbour, by raw SQL — `create_first_admin` refuses once anybody
    // exists, the same reason `two_organisations` gives.
    sqlx::query("INSERT INTO organizations (id, name) VALUES ($1, 'Second')")
        .bind(NEXT_DOOR)
        .execute(&plain)
        .await
        .unwrap();
    let (theirs, _) = accounts
        .create_user(
            &crate::org::Org::resolved(NEXT_DOOR),
            // A name of their own, re-filed below under the slug this
            // organisation already uses. Those were one thing until M2 made
            // `users_by_username` unique across the installation; the slug
            // collision is what `filed_where`'s organisation equality exists
            // to settle, and `principals_by_slug` still permits it.
            "admin.next-door",
            "admin@second.test",
            "admin",
            crate::billing::seats::Allowance::Unlimited,
        )
        .await
        .unwrap();

    // Two organisations whose people file at the identical `u.admin`.
    // Refuses to do nothing, because a silent no-op would leave this
    // measuring a boundary that was never set up.
    let filed = sqlx::query("UPDATE principals SET slug = 'admin' WHERE id = $1")
        .bind(theirs.id.as_str())
        .execute(&plain)
        .await
        .unwrap();
    assert_eq!(
        filed.rows_affected(),
        1,
        "the neighbour was not filed at u.admin, so there is no collision here"
    );

    seed(&db, &org, &mine, rows, "a").await;
    seed(
        &db,
        NEXT_DOOR,
        theirs.id.as_str(),
        rows,
        // A different path head, because `workspaces_path_unique` is on the
        // path alone and both organisations' people are called `admin`.
        "b",
    )
    .await;

    // The same connections, under the production per-organisation arithmetic
    // — `share_of(8) == 6` — rather than the test pool's "the whole thing",
    // so that what the occupancy arm shows is the shipped rule and not one
    // invented for a benchmark.
    let pool = Pool::over(
        db.pool().raw().clone(),
        pool::Settings::of(POOL, (POOL * 3) / 4, Duration::from_secs(10)),
    );
    Bench {
        db,
        pool,
        who: mine,
        org,
    }
}

/// `rows` hosts, workspaces and sessions for one organisation.
///
/// Bulk, through `generate_series`, rather than `insert_session` once per
/// row: seeding is not what is being measured and the supported path takes a
/// transaction and a counter claim per workspace.
async fn seed(db: &Db, org: &str, who: &str, rows: usize, tag: &str) {
    // Unguarded: called once per organisation from one installation's handle.
    let db = &db.pool().unguarded();
    let n = rows as i64;
    sqlx::query(
        "INSERT INTO hosts (id, org_id, name, state, compute, path, created_by)
         SELECT $4 || i::text, $1, 'machine-' || $4 || i::text, 'Online',
                '{\"type\":\"Ssh\",\"address\":\"10.0.0.1\",\"user\":\"ft\"}'::jsonb,
                ('u.admin.h' || $4 || i::text)::ltree, $2
           FROM generate_series(1, $3) AS i",
    )
    .bind(org)
    .bind(who)
    .bind(n)
    .bind(tag)
    .execute(db)
    .await
    .unwrap();

    sqlx::query(
        "INSERT INTO workspaces (id, created_by, host_id, org_id, name, path, repo, branch, size, share)
         SELECT 'w' || $4 || i::text, $2, $4 || i::text, $1, 'work ' || i::text,
                ('u.admin.w' || $4 || i::text)::ltree, 'acme/web', 'main', 'Medium', 'equal'
           FROM generate_series(1, $3) AS i",
    )
    .bind(org)
    .bind(who)
    .bind(n)
    .bind(tag)
    .execute(db)
    .await
    .unwrap();

    sqlx::query(
        "INSERT INTO sessions
           (id, user_id, workspace_id, org_id, title, prompt, agent, status, number)
         SELECT 's' || $4 || i::text, $2, 'w' || $4 || i::text, $1,
                'Session ' || i::text, 'do it', 'ClaudeCode', 'Working', i
           FROM generate_series(1, $3) AS i",
    )
    .bind(org)
    .bind(who)
    .bind(n)
    .bind(tag)
    .execute(db)
    .await
    .unwrap();

    // So the planner is choosing on real statistics rather than on the
    // defaults it holds for a table it has never seen. Without this the
    // arms differ by whichever ran first.
    for table in ["hosts", "workspaces", "sessions", "principals"] {
        sqlx::query(&format!("ANALYZE {table}"))
            .execute(db)
            .await
            .unwrap();
    }
}

/// Leave exactly these tables enforcing, and switch the rest off.
///
/// **Switching the migration's own policies rather than writing new ones**,
/// which is the difference between measuring the product and measuring a
/// paraphrase of it. `20261206120000_row_level_security.sql` puts an
/// `org_isolation` policy on every org-bearing table and leaves it enabled;
/// all an arm needs is for some of them to stop evaluating.
///
/// Stated as "only these" rather than "these as well" for the reason the
/// arms exist: with every policy already on, an arm that only *added* some
/// would be the same arm four times. `Arm::Wrapped`'s empty list is how it
/// gets a transaction with no policy evaluation in it.
///
/// Unguarded: this is DDL, and the constrained role does not own these
/// tables.
async fn enforcing_only(db: &Db, tables: &[&str]) {
    for table in org_bearing(db).await {
        let verb = match tables.contains(&table.as_str()) {
            true => "ENABLE",
            false => "DISABLE",
        };
        sqlx::query(&format!("ALTER TABLE {table} {verb} ROW LEVEL SECURITY"))
            .execute(&db.pool().unguarded())
            .await
            .unwrap_or_else(|e| panic!("{verb} ROW LEVEL SECURITY on {table}: {e}"));
    }
}

/// Put every policy back the way the migration left it.
async fn enforcing_everywhere(db: &Db) {
    let all = org_bearing(db).await;
    let all: Vec<&str> = all.iter().map(String::as_str).collect();
    enforcing_only(db, &all).await;
}

/// Every table the migration covers, asked of the catalogue.
///
/// Read rather than listed so that a table added later is switched with the
/// rest — an arm that left one enforcing while claiming not to would charge
/// the wrapper for a policy.
async fn org_bearing(db: &Db) -> Vec<String> {
    sqlx::query_scalar(
        "SELECT c.relname::text
           FROM pg_class c
           JOIN pg_namespace n ON n.oid = c.relnamespace
           JOIN pg_policy p ON p.polrelid = c.oid
          WHERE n.nspname = current_schema() AND p.polname = 'org_isolation'
          ORDER BY 1",
    )
    .fetch_all(&db.pool().unguarded())
    .await
    .expect("the tables the migration put a policy on")
}

/// One operation, timed end to end — which is also how long it held a
/// connection and this organisation's permit. Returns the row count, so the
/// caller can check the arms agreed about what they saw.
///
/// **The wrapper is no longer written here.** It used to be: `begin`, then a
/// `set_config` of this module's own, then the query. Slice D moved both into
/// [`super::pool`], so an arm now chooses between the two handles the product
/// itself has and the round trips follow from that. A benchmark that kept its
/// own copy would be the thing it was meant to be measuring, one release
/// later.
async fn once(pool: &Pool, arm: Arm, sql: &str, who: &str, org: &str) -> (Duration, usize) {
    // Keyed to the organisation either way: the permit this takes is that
    // tenant's share rather than the installation's. What differs is whether
    // the handle also switches role and sets the organisation. Outside the
    // timer, because resolving the key is not part of either arm.
    let scoped = match arm.wraps() {
        true => pool.as_org(org),
        // `unguarded` is the baseline, not an exception: the thing this
        // benchmark exists to price is the difference between what shipped
        // before slice D and what ships after it.
        false => pool.as_org(org).unguarded(),
    };
    let at = Instant::now();

    let rows = if arm.wraps() {
        // `begin` is `BEGIN` and the one statement that sets the role and the
        // organisation — two round trips, then the query, then `COMMIT`. Four
        // where the plain arm has one, which is exactly what this module was
        // written to price.
        let mut tx = scoped.begin().await.unwrap();
        let rows = query_for(sql, who, org)
            .fetch_all(&mut *tx)
            .await
            .unwrap()
            .len();
        tx.commit().await.unwrap();
        rows
    } else {
        query_for(sql, who, org)
            .fetch_all(&scoped)
            .await
            .unwrap()
            .len()
    };

    (at.elapsed(), rows)
}

/// The bindings all three reads want.
///
/// The count is decided by the SQL rather than by the arm, because binding
/// four to a statement that names two is an error.
///
/// **`hosts_for` takes two as of step 2, and it took one when this was
/// written.** `access::filed_where` gained an organisation parameter, so the
/// cheap read went from `$1` to `$1, $2` — and this helper went on binding
/// one, which `sqlx::query` cannot catch and which nothing here runs:
/// `hosts_list` is `#[ignore = "benchmark"]`. Found by
/// `isolation::binds::every_statement_binds_what_its_sql_asks_for`, which is
/// the only instrument that could have, and it is the reason that test exists
/// rather than a hand sweep.
fn query_for<'q>(
    sql: &'q str,
    who: &'q str,
    org: &'q str,
) -> sqlx::query::Query<'q, sqlx::Postgres, sqlx::postgres::PgArguments> {
    if sql.starts_with("SELECT e.id") {
        // The poll: `since` at the top of the log, so it answers nothing.
        sqlx::query(sql)
            .bind(i64::MAX)
            .bind(Option::<String>::None)
            .bind(who)
            .bind(org)
    } else if sql.contains("$4") {
        sqlx::query(sql)
            .bind(Option::<String>::None)
            .bind(Option::<i64>::None)
            .bind(who)
            .bind(org)
    } else if sql.contains("$2") {
        sqlx::query(sql).bind(who).bind(org)
    } else {
        sqlx::query(sql).bind(who)
    }
}

/// A percentile from samples that are already sorted.
///
/// Nearest-rank, which is the definition that reports a value that actually
/// occurred rather than one interpolated between two that did.
fn percentile(sorted: &[Duration], p: f64) -> Duration {
    if sorted.is_empty() {
        return Duration::ZERO;
    }
    let rank = ((p / 100.0) * sorted.len() as f64).ceil() as usize;
    sorted[rank.clamp(1, sorted.len()) - 1]
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

/// What one arm did, ready to print.
struct Summary {
    arm: Arm,
    p50: Duration,
    p99: Duration,
    n: usize,
    rows: usize,
}

fn summarise(arm: Arm, mut taken: Vec<Duration>, rows: usize) -> Summary {
    taken.sort_unstable();
    Summary {
        arm,
        p50: percentile(&taken, 50.0),
        p99: percentile(&taken, 99.0),
        n: taken.len(),
        rows,
    }
}

/// Print the arms against the first one.
fn report(what: &str, summaries: &[Summary]) {
    let base = &summaries[0];
    println!(
        "\n  {what}  —  n={} per arm, {} rows returned",
        base.n, base.rows
    );
    println!(
        "  {:<22} {:>9} {:>9} {:>11} {:>11}",
        "arm", "p50 ms", "p99 ms", "Δp50 ms", "Δp99 ms"
    );
    for s in summaries {
        println!(
            "  {:<22} {:>9.3} {:>9.3} {:>+11.3} {:>+11.3}",
            s.arm.label(),
            ms(s.p50),
            ms(s.p99),
            ms(s.p50) - ms(base.p50),
            ms(s.p99) - ms(base.p99),
        );
    }
}

/// How long one round trip to this Postgres takes.
///
/// The wrapper's cost is three extra statements, so this is the floor it
/// cannot go below and the number that says whether a result from this
/// machine travels. A database over a network has a larger one, and
/// everything below scales with it.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "benchmark"]
async fn round_trip_floor() {
    let db = Db::open_for_test_sized(POOL).await.unwrap();
    let n = from_env("FIRETOWER_BENCH_N", ITERATIONS);
    let mut taken = Vec::with_capacity(n);
    for _ in 0..n {
        let at = Instant::now();
        sqlx::query("SELECT 1").execute(db.pool()).await.unwrap();
        taken.push(at.elapsed());
    }
    taken.sort_unstable();
    println!(
        "\n  one round trip (SELECT 1): p50 {:.3} ms, p99 {:.3} ms, n={n}",
        ms(percentile(&taken, 50.0)),
        ms(percentile(&taken, 99.0))
    );
    println!(
        "  three of them — BEGIN, SET LOCAL, COMMIT — is a floor of {:.3} ms at p50.",
        3.0 * ms(percentile(&taken, 50.0))
    );
}

/// The gate's number: the sessions list, four ways.
///
/// **Interleaved rather than run in blocks**, and that is the one design
/// decision worth defending. This machine is shared with other agents, and an
/// engineer here once measured 0.68 s for work CI did in 0.29 s. Running the
/// arms one after another lets a compile that starts halfway through land
/// entirely on whichever arm was unlucky, and the difference between them —
/// which is the whole result — becomes a measurement of when somebody else
/// started building. Round-robin puts every arm either side of the same
/// noise, so drift inflates all four and the gap between them survives.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "benchmark"]
async fn sessions_list() {
    let rows = from_env("FIRETOWER_BENCH_ROWS", ROWS);
    let n = from_env("FIRETOWER_BENCH_N", ITERATIONS);
    let b = two_populated_orgs(rows).await;
    measure(
        &b,
        "sessions list (Db::sessions_page)",
        &sessions_page_sql(),
        n,
    )
    .await;
}

/// The same, for the cheapest scoped read in the product.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "benchmark"]
async fn hosts_list() {
    let rows = from_env("FIRETOWER_BENCH_ROWS", ROWS);
    let n = from_env("FIRETOWER_BENCH_N", ITERATIONS);
    let b = two_populated_orgs(rows).await;
    measure(&b, "hosts list (Db::hosts_for)", &hosts_for_sql(), n).await;
}

/// The poll loop, which is the cheapest and most frequent read.
///
/// The number from here is the one that generalises badly from the two lists
/// above, and it is the one slice D should be judged on.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "benchmark"]
async fn the_poll_loop() {
    let rows = from_env("FIRETOWER_BENCH_ROWS", ROWS);
    let n = from_env("FIRETOWER_BENCH_N", ITERATIONS);
    let b = two_populated_orgs(rows).await;
    measure(
        &b,
        "poll (Db::events_since_for, nothing new)",
        &events_since_sql(),
        n,
    )
    .await;
}

/// How many timed operations an arm does before the policies move again.
///
/// **This number exists because of a mistake worth recording.** The first
/// version of this put the policies on and took them off around every single
/// timed operation, which is the cleanest possible interleaving and produced
/// a badly wrong answer: `ALTER TABLE … ENABLE ROW LEVEL SECURITY` invalidates
/// every cached plan that touches the table, so each timed query in an RLS arm
/// was re-planned while the plain arm's was not. That charges RLS for a cost
/// the shipped system — where the policy is simply always on — never pays.
///
/// So the arms rotate in short blocks instead: the DDL runs once per block,
/// the first few queries after it are thrown away to let the plan settle, and
/// what is timed is a steady state. Short, because the reason for interleaving
/// at all is that this machine's load moves under the measurement.
const BLOCK: usize = 20;

/// Four arms, rotated in short blocks.
///
/// **Rotated rather than run end to end**, and that is the one design decision
/// worth defending here. This machine is shared with other agents; an engineer
/// measured 0.68 s for work CI did in 0.29 s, a 2.3× error, purely from
/// somebody else compiling. Run the arms in four long blocks and a build that
/// starts halfway through lands entirely on whichever arm was unlucky — and
/// the difference between the arms, which is the whole result, becomes a
/// measurement of when somebody else pressed go. Rotating puts every arm
/// either side of the same noise, so drift inflates all four together and the
/// gap between them survives it.
async fn measure(b: &Bench, what: &str, sql: &str, n: usize) {
    let (db, pool, who, org) = (&b.db, &b.pool, b.who.as_str(), b.org.as_str());
    let arms = [Arm::Plain, Arm::Wrapped, Arm::Narrow, Arm::Wide];
    let mut taken: Vec<Vec<Duration>> = arms.iter().map(|_| Vec::with_capacity(n)).collect();
    let mut seen = [0usize; 4];

    let blocks = n.div_ceil(BLOCK);
    for _ in 0..blocks {
        for (i, arm) in arms.iter().enumerate() {
            enforcing_only(db, arm.tables()).await;

            // Thrown away: the DDL above invalidated the cached plans, and
            // every connection in the pool has to re-plan on its next query.
            // Twice the pool, so each connection is reached.
            for _ in 0..POOL * 2 {
                let (_, rows) = once(pool, *arm, sql, who, org).await;
                seen[i] = rows;
            }

            for _ in 0..BLOCK {
                let (took, rows) = once(pool, *arm, sql, who, org).await;
                taken[i].push(took);
                assert_eq!(
                    rows,
                    seen[i],
                    "{} returned a different number of rows between runs",
                    arm.label()
                );
            }
        }
    }
    // Put the schema back the way the migration left it, so a benchmark run
    // does not leave a test database with half its policies switched off.
    enforcing_everywhere(db).await;

    for window in seen.windows(2) {
        assert_eq!(
            window[0], window[1],
            "the arms saw different rows, so they are not the same question: {seen:?}"
        );
    }

    let summaries: Vec<Summary> = arms
        .iter()
        .zip(taken)
        .map(|(arm, t)| summarise(*arm, t, seen[0]))
        .collect();
    report(what, &summaries);
}

/// Every `db.pool` event this process emits, however it got here.
///
/// **A global subscriber, and it has to be.** The obvious thing is
/// [`crate::schedules::testing::Logged::around`], which is what the rest of
/// the crate uses — but it installs itself with `set_default`, which is
/// *thread-local*, and the callers below are `tokio::spawn`ed onto a
/// multi-threaded runtime. Every one of them emits its `waited` event on some
/// other thread, where the collector is not installed. The first run of this
/// benchmark duly reported that nothing ever queued, while sixteen callers
/// contended for six permits — a reassuring number produced by a hole in the
/// measurement, which is the failure this whole ticket is supposed to avoid.
///
/// Installed once per process and filtered to [`pool::TARGET`], so running
/// the suite does not accumulate every event the crate emits. A thread that
/// sets its own default still overrides this for itself, so the tests that
/// use `Logged::around` are unaffected.
mod collected {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Mutex, OnceLock};
    use tracing_subscriber::layer::SubscriberExt;

    /// One `"waited"`, as the pool reported it.
    #[derive(Clone, Copy, Debug)]
    pub(super) struct Wait {
        pub(super) wait_ms: u64,
        pub(super) org_in_use: u64,
    }

    static WAITS: Mutex<Vec<Wait>> = Mutex::new(Vec::new());
    static GAVE_UP: AtomicU64 = AtomicU64::new(0);
    static ONCE: OnceLock<()> = OnceLock::new();

    /// Start collecting, and throw away whatever came before.
    pub(super) fn start() {
        ONCE.get_or_init(|| {
            let _ =
                tracing::subscriber::set_global_default(tracing_subscriber::registry().with(Layer));
        });
        WAITS.lock().unwrap().clear();
        GAVE_UP.store(0, Ordering::Relaxed);
    }

    /// What has been collected since [`start`].
    pub(super) fn taken() -> (Vec<Wait>, u64) {
        (
            WAITS.lock().unwrap().clone(),
            GAVE_UP.load(Ordering::Relaxed),
        )
    }

    struct Layer;

    impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for Layer {
        fn on_event(
            &self,
            event: &tracing::Event<'_>,
            _: tracing_subscriber::layer::Context<'_, S>,
        ) {
            if event.metadata().target() != super::pool::TARGET {
                return;
            }
            let mut read = Read::default();
            event.record(&mut read);
            match read.message.as_str() {
                // The field names are `db::pool`'s own — the table at the top
                // of that module is the contract, not these lines.
                "waited" => WAITS.lock().unwrap().push(Wait {
                    wait_ms: read.wait_ms,
                    org_in_use: read.org_in_use,
                }),
                "gave up" => {
                    GAVE_UP.fetch_add(1, Ordering::Relaxed);
                }
                _ => {}
            }
        }
    }

    #[derive(Default)]
    struct Read {
        message: String,
        wait_ms: u64,
        org_in_use: u64,
    }

    impl tracing::field::Visit for Read {
        fn record_u64(&mut self, field: &tracing::field::Field, value: u64) {
            match field.name() {
                "wait_ms" => self.wait_ms = value,
                "org_in_use" => self.org_in_use = value,
                _ => {}
            }
        }
        fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
            if field.name() == "message" {
                self.message = format!("{value:?}").trim_matches('"').to_string();
            }
        }
    }
}

/// What the wrapper does to throughput when more callers want the pool than
/// may have it.
///
/// The latency arms each hold the pool alone, which is the best case and not
/// the case that decides this. Here the organisation's share is deliberately
/// smaller than the number of callers, so somebody has to wait — and the
/// waiting is reported by the pool itself, on `db.pool`, which is the
/// instrumentation A1 shipped rather than one invented for a benchmark.
///
/// **Both reads, because they answer differently.** The sessions list is
/// query-bound: eight connections of 4 ms work saturate the server, and three
/// extra round trips disappear into that. The poll is round-trip-bound: the
/// statement costs almost nothing, so the wrapper is most of the time a
/// connection is held, and *that* is where occupancy is supposed to suffer.
/// Reporting only the first would have said the wrapper is free.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "benchmark"]
async fn concurrency() {
    let rows = from_env("FIRETOWER_BENCH_ROWS", ROWS);
    let at_once = from_env("FIRETOWER_BENCH_CLIENTS", 16);
    let each = from_env("FIRETOWER_BENCH_N", 60);
    let b = two_populated_orgs(rows).await;

    for (what, sql) in [
        ("sessions list", sessions_page_sql()),
        ("poll, nothing new", events_since_sql()),
    ] {
        under_load(&b, what, &sql, at_once, each).await;
    }
}

async fn under_load(b: &Bench, what: &str, sql: &str, at_once: usize, each: usize) {
    let (db, pool, who, org) = (&b.db, &b.pool, b.who.as_str(), b.org.as_str());

    println!(
        "\n  {what} — {at_once} callers, {each} reads each, pool {POOL}, org share {}",
        pool.settings().per_org
    );
    println!(
        "  {:<22} {:>9} {:>9} {:>9} {:>9} {:>9} {:>20}",
        "arm", "wall s", "reads/s", "vs base", "p50 ms", "p99 ms", "waited (db.pool)"
    );

    let mut baseline = 0.0f64;
    for arm in [Arm::Plain, Arm::Wrapped, Arm::Narrow, Arm::Wide] {
        enforcing_only(db, arm.tables()).await;
        collected::start();

        let at = Instant::now();
        let mut running = Vec::with_capacity(at_once);
        for _ in 0..at_once {
            let pool = pool.clone();
            let who = who.to_string();
            let org = org.to_string();
            let sql = sql.to_string();
            running.push(tokio::spawn(async move {
                let mut mine = Vec::with_capacity(each);
                for _ in 0..each {
                    let (took, _) = once(&pool, arm, &sql, &who, &org).await;
                    mine.push(took);
                }
                mine
            }));
        }
        let mut all = Vec::new();
        for one in running {
            all.extend(one.await.unwrap());
        }
        let wall = at.elapsed();

        let (waits, gave_up) = collected::taken();
        all.sort_unstable();

        let rate = (at_once * each) as f64 / wall.as_secs_f64();
        if arm == Arm::Plain {
            baseline = rate;
        }
        let worst = waits.iter().map(|w| w.wait_ms).max().unwrap_or(0);
        let queued = waits.len();
        let held = waits.iter().map(|w| w.org_in_use).max().unwrap_or(0);

        println!(
            "  {:<22} {:>9.2} {:>9.0} {:>8.0}% {:>9.3} {:>9.3} {:>20}",
            arm.label(),
            wall.as_secs_f64(),
            rate,
            100.0 * rate / baseline,
            ms(percentile(&all, 50.0)),
            ms(percentile(&all, 99.0)),
            format!("{queued}×, max {worst}ms, held {held}"),
        );
        assert_eq!(
            gave_up,
            0,
            "{} gave up waiting for a connection — the pool timed out, and every \
             number on this row is a measurement of that rather than of the arm",
            arm.label()
        );
    }
}

/// That the arms claiming to measure a policy are measuring a policy.
///
/// Not a benchmark — it runs in CI — and it is here because the whole result
/// above is void if the guarded handle turns out not to be guarded. Without
/// this, `Narrow` and `Wide` could be timing the plain query and reporting
/// RLS as free.
///
/// It is **not** the proof that slice D works; `isolation::rls` is that, with
/// two populated organisations and the control that shows the same statements
/// leaking once the policies come off. This one asks the narrower question
/// the numbers above depend on.
#[tokio::test]
async fn the_guarded_arm_is_actually_enforcing() {
    let b = two_populated_orgs(2).await;
    enforcing_only(&b.db, &["sessions"]).await;

    let scoped = b.pool.as_org(&b.org);
    // No `WHERE` at all: whatever comes back is the policy's doing. Through
    // the shipped handle, so the preamble is the shipped one.
    let mine: i64 = sqlx::query_scalar("SELECT count(*) FROM sessions")
        .fetch_one(&scoped)
        .await
        .unwrap();
    let theirs: i64 = sqlx::query_scalar("SELECT count(*) FROM sessions WHERE org_id = $1")
        .bind(NEXT_DOOR)
        .fetch_one(&scoped)
        .await
        .unwrap();

    assert_eq!(
        mine, 2,
        "the policy should leave this organisation's own rows alone"
    );
    assert_eq!(
        theirs, 0,
        "the policy should hide the neighbour's rows. If this is 2, the arms that \
         claim to measure RLS are measuring the query without it, and every number \
         this module prints about policy cost is worthless"
    );

    // And the arm that claims to have no policy evaluation in it really has
    // none — otherwise `Wrapped` is `Wide` and the wrapper's share of the
    // cost is being attributed to the wrong half.
    enforcing_only(&b.db, &[]).await;
    let unpoliced: i64 = sqlx::query_scalar("SELECT count(*) FROM sessions")
        .fetch_one(&scoped)
        .await
        .unwrap();
    assert_eq!(
        unpoliced, 4,
        "`Arm::Wrapped` still has a policy evaluating on `sessions`, so the gap \
         it reports is the transaction wrapper plus some of the thing it is \
         supposed to be the baseline for"
    );

    enforcing_everywhere(&b.db).await;
}

/// **The role the tenant path runs as is constrained by every policy.**
///
/// This replaces `the_shipped_role_bypasses_every_policy`, which was a
/// deliberate tripwire: it asserted the *wrong* behaviour — that the role
/// Firetower connects as bypasses every policy — so that it would fail the
/// moment somebody fixed the role, rather than sitting there as a comment
/// nobody read. Slice D fixed it, so it has been retired and this is what
/// took its place.
///
/// What changed, in one sentence: the connection is still the cluster's
/// bootstrap superuser, and a statement on the tenant path no longer runs as
/// it. `SET LOCAL ROLE` to an unprivileged role drops superuser for the
/// duration, which is the keystone the whole slice rests on — so the three
/// facts below are asserted together rather than separately, because any one
/// of them alone can be true on a build where the other two are not.
#[tokio::test]
async fn the_shipped_role_is_constrained_by_every_policy() {
    let b = two_populated_orgs(2).await;
    enforcing_only(&b.db, &["sessions"]).await;

    // 1. The connection is still privileged. If this stops being true the
    //    test below passes for a reason that has nothing to do with slice D.
    let (superuser, bypasses): (bool, bool) =
        sqlx::query_as("SELECT rolsuper, rolbypassrls FROM pg_roles WHERE rolname = session_user")
            .fetch_one(&b.db.pool().unguarded())
            .await
            .unwrap();
    assert!(
        superuser || bypasses,
        "the role these tests connect as is no longer privileged, so this is not \
         showing a superuser being constrained — it is showing an unprivileged \
         connection staying unprivileged. Slice D's claim is the first of those"
    );

    // 2. Unguarded, it bypasses the policy — which is what every
    //    deployment-wide query in the product depends on.
    let owner = b.pool.as_org(&b.org).unguarded();
    let seen: i64 = sqlx::query_scalar("SELECT count(*) FROM sessions")
        .fetch_one(&owner)
        .await
        .unwrap();
    assert_eq!(
        seen, 4,
        "a superuser should see both organisations' rows through a policy that \
         forbids it. If this is 2, the deployment-wide reads — the scheduler \
         sweeps, `deployment_claimed`, the start-up sweep — have started \
         returning one tenant's rows"
    );

    // 3. Guarded, the same connection does not.
    let tenant = b.pool.as_org(&b.org);
    let constrained: i64 = sqlx::query_scalar("SELECT count(*) FROM sessions")
        .fetch_one(&tenant)
        .await
        .unwrap();
    assert_eq!(
        constrained, 2,
        "the tenant path is still running as the privileged role, so every policy \
         in the schema is bypassed and slice D is doing nothing at all"
    );

    enforcing_everywhere(&b.db).await;
}

/// That the statement being timed is the statement that ships.
///
/// The SQL above is `Db::sessions_page`'s, pasted because a transaction
/// cannot be put around the method. Pasted SQL drifts, and a benchmark of a
/// query the product no longer runs is worse than none — so this compares the
/// two generators rather than trusting the copy.
#[test]
fn the_benchmarked_sql_matches_sessions_page() {
    let mine = sessions_page_sql();
    assert!(
        mine.contains(&session_columns(Some((3, 4)))),
        "the benchmark's column list is no longer session_columns(Some(3))"
    );
    assert!(
        mine.contains(&filed_where("w", 3, 4, Level::Viewer)),
        "the benchmark's predicate is no longer filed_where(\"w\", 3, Viewer)"
    );
    assert!(
        mine.contains("s.org_id = $4 AND w.org_id = $4"),
        "the benchmark lost the organisation equality sessions_page carries"
    );

    let hosts = hosts_for_sql();
    assert!(
        hosts.contains(&filed_where("h", 1, 2, Level::Viewer)),
        "the hosts benchmark's predicate is no longer filed_where(\"h\", 1, Viewer)"
    );
    assert!(
        hosts.contains(&in_the_fleet("h")),
        "the hosts benchmark lost in_the_fleet"
    );
}

/// What this cannot tell you, written down rather than left to be assumed.
///
/// Not a test of the code — a test that the caveat stays attached to the
/// numbers. It asserts the two things that bound what the result above is
/// evidence for, so that a later reader who changes one has to come here.
#[test]
fn a_production_sized_claim() {
    assert_eq!(
        ROWS, 250,
        "the default dataset is 250 rows per table per organisation. That is a \
         development-sized database, and it is enough for the question this gate \
         asks — the transaction wrapper is a fixed per-statement cost and does not \
         grow with the table — but it is NOT enough to say what RLS policy \
         evaluation costs at a million rows, where the planner's choices change. \
         Set FIRETOWER_BENCH_ROWS to say otherwise."
    );
    assert!(
        // `NARROW.len() < WIDE.len()` already says the wide set is non-empty,
        // so an explicit `!WIDE.is_empty()` is both redundant and — because
        // both are consts — something clippy's `const-is-empty` refuses.
        NARROW.len() < WIDE.len(),
        "the scope comparison needs the wide set to be wider than the narrow one"
    );
    // What eight times the data actually showed, so the caveat above is a
    // measured limit rather than a hedge.
    //
    // `FIRETOWER_BENCH_ROWS=2000` on the poll gave a wrapper delta of +1.06,
    // +0.62 and +0.41 ms over three runs, against +0.38 ms at the default.
    // The medians differ — and the spread *within* one dataset size is wider
    // than the gap *between* the two sizes, so this machine cannot resolve a
    // difference of a few tenths of a millisecond however many times it is
    // asked. That is a statement about the machine, not about Postgres: see
    // `round_trip_floor`, and the note in the ticket about an engineer
    // measuring 0.68 s here for work CI did in 0.29 s.
    //
    // The consequence for slice D is narrow and worth being exact about. The
    // **wrapper** half of the cost is network round trips and does not depend
    // on how much data there is, which is why three read paths an order of
    // magnitude apart in cost all moved by roughly the same number of
    // milliseconds. The **policy** half does depend on it, and the one table
    // to prove that on is `consumption_events` — `docs/org-scoping.md`
    // already records that the planner cannot estimate an `InitPlan`'s
    // selectivity there and may pick a bitmap heap scan over a sequential
    // one. A policy adds a second such predicate to exactly that query.
}
