//! **Throwaway spike. Do not build on this and do not merge it.**
//!
//! It exists to answer one question with a running Postgres rather than an
//! argument: under the pool this product actually uses — `sqlx` 0.8 `PgPool`
//! — can one tenant's `search_path` be left on a connection that the next
//! tenant then borrows?
//!
//! Run it against the spike database:
//!
//! ```text
//! DATABASE_URL=postgres://firetower:firetower@127.0.0.1:55499/firetower \
//!   cargo test -p ft-server --test spike_schema_per_tenant -- --ignored --nocapture
//! ```
//!
//! Every test here makes its own pair of schemas and drops them at the end,
//! so it is safe to point at a database that has other things in it.

use sqlx::postgres::PgPoolOptions;
use sqlx::{Executor, PgPool, Row};
use std::sync::atomic::{AtomicUsize, Ordering};

fn url() -> Option<String> {
    std::env::var("DATABASE_URL").ok()
}

/// A distinct pair of schema names per test, so the file can run in parallel.
fn pair(tag: &str) -> (String, String) {
    static N: AtomicUsize = AtomicUsize::new(0);
    let n = N.fetch_add(1, Ordering::Relaxed);
    (format!("spike_{tag}_{n}_a"), format!("spike_{tag}_{n}_b"))
}

/// Two tenants, each with the credential vault's own table in it, each holding
/// a secret that names its owner. `secrets` on purpose: it is the table whose
/// leaking is the whole argument.
async fn two_tenants(pool: &PgPool, a: &str, b: &str) {
    for (schema, who) in [(a, "org-a"), (b, "org-b")] {
        pool.execute(&*format!("DROP SCHEMA IF EXISTS {schema} CASCADE"))
            .await
            .unwrap();
        pool.execute(&*format!("CREATE SCHEMA {schema}")).await.unwrap();
        pool.execute(&*format!(
            "CREATE TABLE {schema}.secrets (
                 scope text not null, name text not null, owner text not null default '',
                 version integer not null, wrapped_key bytea not null, ciphertext bytea not null,
                 primary key (scope, name, owner))"
        ))
        .await
        .unwrap();
        pool.execute(&*format!(
            "INSERT INTO {schema}.secrets (scope, name, version, wrapped_key, ciphertext)
             VALUES ('firetower', 'github', 1, '\\x00', '{who}'::bytea)"
        ))
        .await
        .unwrap();
    }
}

async fn drop_both(pool: &PgPool, a: &str, b: &str) {
    for s in [a, b] {
        let _ = pool.execute(&*format!("DROP SCHEMA IF EXISTS {s} CASCADE")).await;
    }
}

/// The exact query text `vault.rs` uses, near enough — the point is that it
/// names no schema at all, which is the whole of design S's claim.
const READ_THE_SECRET: &str =
    "SELECT encode(ciphertext, 'escape') AS who FROM secrets WHERE scope = 'firetower'";

// ── 1. the leak ────────────────────────────────────────────────────────────

/// **The leak test.** One shared pool, one connection, two tenants. The first
/// request sets its `search_path` the way a per-request hook would and the
/// second does not — a handler that forgot, a code path added later, a
/// background task.
///
/// If this passes, a missed `SET search_path` under design S is exactly as
/// dangerous as a missed `WHERE org_id` under design R.
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn a_shared_pool_hands_the_next_tenant_a_dirty_search_path() {
    let Some(url) = url() else { return };
    let (a, b) = pair("leak");
    // One connection, so the second acquire is guaranteed to be the first's.
    let pool = PgPoolOptions::new().max_connections(1).connect(&url).await.unwrap();
    two_tenants(&pool, &a, &b).await;

    // Request one: org A, path set, reads its own secret.
    {
        let mut conn = pool.acquire().await.unwrap();
        conn.execute(&*format!("SET search_path TO {a}, public")).await.unwrap();
        let who: String = sqlx::query(READ_THE_SECRET)
            .fetch_one(&mut *conn)
            .await
            .unwrap()
            .get("who");
        assert_eq!(who, "org-a");
    }

    // Request two: org B — but nothing set the path. The same connection is
    // handed back out carrying org A's.
    let leaked: String = {
        let mut conn = pool.acquire().await.unwrap();
        sqlx::query(READ_THE_SECRET)
            .fetch_one(&mut *conn)
            .await
            .unwrap()
            .get("who")
    };

    drop_both(&pool, &a, &b).await;
    assert_eq!(
        leaked, "org-a",
        "expected the leak: a pooled connection keeps the previous tenant's search_path"
    );
    eprintln!("LEAK CONFIRMED: request two, meant for {b}, read {a}'s credential");
}

// ── 2. SET LOCAL ───────────────────────────────────────────────────────────

/// `SET LOCAL` inside a transaction is undone at commit, so it cannot leak —
/// this is the half of the design that works.
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn set_local_is_undone_when_its_transaction_ends() {
    let Some(url) = url() else { return };
    let (a, b) = pair("setlocal");
    let pool = PgPoolOptions::new().max_connections(1).connect(&url).await.unwrap();
    two_tenants(&pool, &a, &b).await;

    {
        let mut tx = pool.begin().await.unwrap();
        tx.execute(&*format!("SET LOCAL search_path TO {a}, public")).await.unwrap();
        let who: String = sqlx::query(READ_THE_SECRET).fetch_one(&mut *tx).await.unwrap().get("who");
        assert_eq!(who, "org-a");
        tx.commit().await.unwrap();
    }

    let after: String = sqlx::query_scalar("SHOW search_path").fetch_one(&pool).await.unwrap();
    drop_both(&pool, &a, &b).await;
    assert!(
        !after.contains(&a),
        "SET LOCAL should not survive its transaction, but search_path is {after}"
    );
    eprintln!("SET LOCAL is contained: after commit, search_path is {after}");
}

/// **The sharp edge.** `SET LOCAL` with no transaction around it is not an
/// error. Postgres raises a `WARNING`, sqlx does not surface it, and the
/// statement does nothing — so the query that follows runs under whatever the
/// connection was already carrying.
///
/// This is the failure that would actually happen: somebody copies the
/// scoping helper into one of the 276 call sites that has no transaction, the
/// tests pass because the pool was clean, and in production the connection
/// was not.
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn set_local_outside_a_transaction_does_nothing_and_says_nothing() {
    let Some(url) = url() else { return };
    let (a, b) = pair("nolocal");
    let pool = PgPoolOptions::new().max_connections(1).connect(&url).await.unwrap();
    two_tenants(&pool, &a, &b).await;

    let mut conn = pool.acquire().await.unwrap();
    // Tenant A's request, done properly, session-level.
    conn.execute(&*format!("SET search_path TO {a}, public")).await.unwrap();

    // Tenant B's request, done with SET LOCAL and no transaction. No error.
    let outcome = conn.execute(&*format!("SET LOCAL search_path TO {b}, public")).await;
    assert!(outcome.is_ok(), "SET LOCAL outside a transaction is not an error");

    let who: String = sqlx::query(READ_THE_SECRET).fetch_one(&mut *conn).await.unwrap().get("who");
    drop(conn);
    drop_both(&pool, &a, &b).await;

    assert_eq!(
        who, "org-a",
        "SET LOCAL outside a transaction is a no-op, so the read stayed on the previous tenant"
    );
    eprintln!("SILENT NO-OP CONFIRMED: SET LOCAL returned Ok, changed nothing, and B read A");
}

// ── 3. the fixes ───────────────────────────────────────────────────────────

/// A reset in `after_release` closes the leak from test 1.
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn after_release_can_scrub_the_connection() {
    let Some(url) = url() else { return };
    let (a, b) = pair("release");
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .after_release(|conn, _| {
            Box::pin(async move {
                conn.execute("RESET search_path").await?;
                Ok(true)
            })
        })
        .connect(&url)
        .await
        .unwrap();
    two_tenants(&pool, &a, &b).await;

    {
        let mut conn = pool.acquire().await.unwrap();
        conn.execute(&*format!("SET search_path TO {a}, public")).await.unwrap();
        let _: String = sqlx::query(READ_THE_SECRET).fetch_one(&mut *conn).await.unwrap().get("who");
    }
    // The reset runs in a task spawned by `Drop`, so give it a tick.
    tokio::task::yield_now().await;
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;

    let second = sqlx::query(READ_THE_SECRET).fetch_one(&pool).await;
    drop_both(&pool, &a, &b).await;
    assert!(
        second.is_err(),
        "with the path reset, an unscoped query should fail to find `secrets` at all"
    );
    eprintln!("RESET WORKS: the unscoped second read failed closed — {:?}", second.err().map(|e| e.to_string()));
}

/// **What a cancelled request does.** axum drops the handler future when the
/// client goes away. `after_release` runs from `Drop`, in a task spawned onto
/// the runtime — so the question is whether a connection dropped by a
/// cancelled task is scrubbed before anyone else can borrow it.
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn a_cancelled_request_still_gets_its_connection_scrubbed() {
    let Some(url) = url() else { return };
    let (a, b) = pair("cancel");
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .after_release(|conn, _| {
            Box::pin(async move {
                conn.execute("RESET search_path").await?;
                Ok(true)
            })
        })
        .connect(&url)
        .await
        .unwrap();
    two_tenants(&pool, &a, &b).await;

    // A handler that sets its tenant's path and is then cancelled mid-flight.
    let handler = {
        let pool = pool.clone();
        let a = a.clone();
        tokio::spawn(async move {
            let mut conn = pool.acquire().await.unwrap();
            conn.execute(&*format!("SET search_path TO {a}, public")).await.unwrap();
            // Never returns: the abort below lands here.
            std::future::pending::<()>().await;
        })
    };
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    handler.abort();
    let _ = handler.await;
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;

    let after = sqlx::query(READ_THE_SECRET).fetch_one(&pool).await;
    drop_both(&pool, &a, &b).await;
    assert!(
        after.is_err(),
        "a connection released by a cancelled task should still have been scrubbed"
    );
    eprintln!("CANCELLATION IS SAFE: the aborted handler's connection came back clean");
}

/// A pool per tenant, bound in `after_connect`. Nothing per-request sets
/// anything, so nothing per-request can forget to.
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn a_pool_per_tenant_has_nowhere_to_leak_from() {
    let Some(url) = url() else { return };
    let (a, b) = pair("perpool");
    let admin = PgPoolOptions::new().max_connections(1).connect(&url).await.unwrap();
    two_tenants(&admin, &a, &b).await;

    async fn bound(url: &str, schema: &str) -> PgPool {
        let schema = schema.to_string();
        PgPoolOptions::new()
            .max_connections(2)
            .after_connect(move |conn, _| {
                let schema = schema.clone();
                Box::pin(async move {
                    conn.execute(&*format!("SET search_path TO {schema}, public")).await?;
                    Ok(())
                })
            })
            .connect(url)
            .await
            .unwrap()
    }

    let pa = bound(&url, &a).await;
    let pb = bound(&url, &b).await;

    // Interleaved, many times, on pools that share a Postgres and nothing else.
    for _ in 0..25 {
        let (ra, rb) = tokio::join!(
            sqlx::query(READ_THE_SECRET).fetch_one(&pa),
            sqlx::query(READ_THE_SECRET).fetch_one(&pb),
        );
        assert_eq!(ra.unwrap().get::<String, _>("who"), "org-a");
        assert_eq!(rb.unwrap().get::<String, _>("who"), "org-b");
    }

    drop_both(&admin, &a, &b).await;
    eprintln!("POOL PER TENANT: 25 interleaved rounds, no crossing");
}

// ── 4. what `public` on the path costs ─────────────────────────────────────

/// **A missing table falls through to `public`.** The test harness already
/// runs with `search_path TO <schema>, public` because `ltree` lives in
/// `public`. That same entry means a tenant schema that is missing a table —
/// a migration that failed halfway — reads a table of that name in `public`
/// instead of failing.
///
/// Today every table is in `public`, so a half-migrated tenant would read the
/// shared one. This is the argument for `public` holding the extension and
/// nothing else.
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn a_table_missing_from_the_tenant_schema_silently_resolves_in_public() {
    let Some(url) = url() else { return };
    let (a, b) = pair("fallthrough");
    let pool = PgPoolOptions::new().max_connections(1).connect(&url).await.unwrap();
    // `b` stands in for `public` here: a schema later on the path holding a
    // table of the same name. Using a named schema rather than `public`
    // itself keeps the test from writing to a database it does not own.
    two_tenants(&pool, &a, &b).await;
    // The tenant is missing the table — the halfway-failed migration.
    pool.execute(&*format!("DROP TABLE {a}.secrets")).await.unwrap();

    let mut conn = pool.acquire().await.unwrap();
    conn.execute(&*format!("SET search_path TO {a}, {b}")).await.unwrap();
    let who: String = sqlx::query(READ_THE_SECRET).fetch_one(&mut *conn).await.unwrap().get("who");
    drop(conn);
    drop_both(&pool, &a, &b).await;

    assert_eq!(
        who, "org-b",
        "a table absent from the tenant schema resolves in the next schema on the path"
    );
    eprintln!("FALL-THROUGH CONFIRMED: {a} had no `secrets`, so the read landed in {b}");
}
