//! **Throwaway spike. Do not build on this and do not merge it.**
//!
//! Question 1 of the row-per-tenant brief: can the tenant be carried in a
//! *session-scoped* GUC set when a pooled connection is checked out, rather
//! than in a transaction-local one — so that the 276 production query sites
//! with no transaction around them do not have to change?
//!
//! The previous spike established that `SET LOCAL` outside a transaction is a
//! silent no-op that returns `Ok`, and that a pooled connection carrying the
//! previous tenant's GUC makes an RLS policy admit the previous tenant's rows.
//! Everything here is measured against that same failure.
//!
//! ```text
//! DATABASE_URL=postgres://postgres:postgres@127.0.0.1:55601/firetower \
//!   cargo test -p spike-r --test session_guc -- --ignored --nocapture --test-threads=1
//! ```

use sqlx::postgres::{PgPool, PgPoolOptions};
use sqlx::{Acquire, Executor, Row};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

// ── the ambient org, and the hook that reads it ────────────────────────────

tokio::task_local! {
    /// What a request's middleware would set. `before_acquire` reads it, which
    /// is the whole proposal: the scoping lives in the pool, not at the call
    /// site.
    static CURRENT_ORG: Option<String>;
}

fn ambient_org() -> Option<String> {
    CURRENT_ORG.try_with(|o| o.clone()).ok().flatten()
}

/// How many times each hook actually fired, so the tests can assert on it
/// rather than assume.
#[derive(Default)]
struct Counts {
    after_connect: AtomicUsize,
    before_acquire: AtomicUsize,
    after_release: AtomicUsize,
    /// Checkouts where the hook ran but there was no ambient org to set.
    unscoped: AtomicUsize,
}

fn url() -> Option<String> {
    std::env::var("DATABASE_URL").ok()
}

fn as_role(url: &str, role: &str) -> String {
    let (scheme, rest) = url.split_once("://").unwrap();
    let after_at = rest.rsplit_once('@').map(|(_, h)| h).unwrap_or(rest);
    format!("{scheme}://{role}:spike@{after_at}")
}

fn tag(what: &str) -> String {
    static N: AtomicUsize = AtomicUsize::new(0);
    format!("sg_{what}_{}", N.fetch_add(1, Ordering::Relaxed))
}

/// The pool configuration under test.
///
/// * `in_before_acquire` — set the org when an **idle** connection is handed out.
/// * `in_after_connect` — also set it when a **new** connection is opened,
///   which is the hole `before_acquire` alone leaves (see
///   `before_acquire_never_runs_on_a_freshly_opened_connection`).
/// * `reset` — what `after_release` runs.
fn scoped_pool(
    url: &str,
    max: u32,
    in_before_acquire: bool,
    in_after_connect: bool,
    reset: &'static str,
    counts: Arc<Counts>,
) -> PgPool {
    let mut opts = PgPoolOptions::new().max_connections(max).min_connections(0);

    if in_after_connect {
        let c = counts.clone();
        opts = opts.after_connect(move |conn, _| {
            let c = c.clone();
            let org = ambient_org();
            Box::pin(async move {
                c.after_connect.fetch_add(1, Ordering::Relaxed);
                match org {
                    Some(org) => {
                        sqlx::query("SELECT set_config('app.current_org', $1, false)")
                            .bind(org)
                            .execute(&mut *conn)
                            .await?;
                    }
                    None => {
                        c.unscoped.fetch_add(1, Ordering::Relaxed);
                    }
                }
                Ok(())
            })
        });
    }

    if in_before_acquire {
        let c = counts.clone();
        opts = opts.before_acquire(move |conn, _| {
            let c = c.clone();
            let org = ambient_org();
            Box::pin(async move {
                c.before_acquire.fetch_add(1, Ordering::Relaxed);
                match org {
                    Some(org) => {
                        // `false` is the third argument: session scope, not
                        // transaction-local. This is the proposal.
                        sqlx::query("SELECT set_config('app.current_org', $1, false)")
                            .bind(org)
                            .execute(&mut *conn)
                            .await?;
                    }
                    None => {
                        c.unscoped.fetch_add(1, Ordering::Relaxed);
                    }
                }
                Ok(true)
            })
        });
    }

    let c = counts.clone();
    opts.after_release(move |conn, _| {
        let c = c.clone();
        Box::pin(async move {
            c.after_release.fetch_add(1, Ordering::Relaxed);
            conn.execute(reset).await?;
            Ok(true)
        })
    })
    .connect_lazy(url)
    .expect("lazy connect")
}

// ── the fixture: two orgs' credentials behind a fail-closed policy ─────────

const OWNER: &str = "spike_r_owner";
const APP: &str = "spike_r_app";

/// Roles as question 2 says they have to be: an owner that is **not**
/// superuser, and an application role that owns nothing and has no
/// `BYPASSRLS`. Without both, none of this measures anything — the previous
/// spike proved RLS is inert for a superuser.
async fn ensure_roles(admin: &PgPool) {
    for (role, extra) in [
        (OWNER, "NOSUPERUSER NOBYPASSRLS CREATEDB"),
        (APP, "NOSUPERUSER NOBYPASSRLS"),
    ] {
        let exists: bool =
            sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = $1)")
                .bind(role)
                .fetch_one(admin)
                .await
                .unwrap();
        if !exists {
            admin
                .execute(&*format!(
                    "CREATE ROLE {role} LOGIN PASSWORD 'spike' {extra}"
                ))
                .await
                .unwrap();
        }
        admin
            .execute(&*format!("GRANT CREATE, USAGE ON SCHEMA public TO {role}"))
            .await
            .unwrap();
    }
}

/// A `secrets` table shaped the way design R would have it, owned by the
/// non-superuser owner role, `FORCE`d, with the fail-closed policy and the
/// grants the application role needs.
async fn vault(owner: &PgPool, t: &str) {
    owner
        .execute(&*format!("DROP TABLE IF EXISTS {t}"))
        .await
        .unwrap();
    owner
        .execute(&*format!(
            "CREATE TABLE {t} (
                 org_id text not null, scope text not null, name text not null,
                 ciphertext text not null,
                 primary key (org_id, scope, name))"
        ))
        .await
        .unwrap();
    owner
        .execute(&*format!(
            "INSERT INTO {t} (org_id, scope, name, ciphertext) VALUES
                ('org-a', 'firetower', 'github', 'org-a-github-token'),
                ('org-b', 'firetower', 'github', 'org-b-github-token')"
        ))
        .await
        .unwrap();
    owner
        .execute(&*format!("ALTER TABLE {t} ENABLE ROW LEVEL SECURITY"))
        .await
        .unwrap();
    owner
        .execute(&*format!("ALTER TABLE {t} FORCE ROW LEVEL SECURITY"))
        .await
        .unwrap();
    owner
        .execute(&*format!(
            "CREATE POLICY one_org ON {t} USING (org_id = nullif(current_setting('app.current_org', true), ''))"
        ))
        .await
        .unwrap();
    owner
        .execute(&*format!(
            "GRANT SELECT, INSERT, UPDATE, DELETE ON {t} TO {APP}"
        ))
        .await
        .unwrap();
}

struct Fixture {
    admin: PgPool,
    owner: PgPool,
    t: String,
    url: String,
}

impl Fixture {
    async fn new(what: &str) -> Option<Self> {
        let url = url()?;
        let admin = PgPoolOptions::new()
            .max_connections(3)
            .connect(&url)
            .await
            .unwrap();
        ensure_roles(&admin).await;
        let owner = PgPoolOptions::new()
            .max_connections(2)
            .connect(&as_role(&url, OWNER))
            .await
            .unwrap();
        let t = tag(what);
        vault(&owner, &t).await;
        Some(Self {
            admin,
            owner,
            t,
            url,
        })
    }

    fn app_url(&self) -> String {
        as_role(&self.url, APP)
    }

    async fn done(self) {
        let _ = self
            .owner
            .execute(&*format!("DROP TABLE IF EXISTS {}", self.t))
            .await;
        self.owner.close().await;
        self.admin.close().await;
    }
}

/// What a request sees: the credential it can read, or nothing.
async fn read_as(pool: &PgPool, t: &str, org: &str) -> Result<Vec<String>, sqlx::Error> {
    CURRENT_ORG
        .scope(Some(org.to_string()), async {
            let rows = sqlx::query(&format!("SELECT ciphertext FROM {t} ORDER BY 1"))
                .fetch_all(pool)
                .await?;
            Ok(rows
                .iter()
                .map(|r| r.get::<String, _>("ciphertext"))
                .collect())
        })
        .await
}

/// A read with no ambient org at all — a background loop, or a handler that
/// ran outside the middleware.
async fn read_unscoped(pool: &PgPool, t: &str) -> Result<Vec<String>, sqlx::Error> {
    let rows = sqlx::query(&format!("SELECT ciphertext FROM {t} ORDER BY 1"))
        .fetch_all(pool)
        .await?;
    Ok(rows
        .iter()
        .map(|r| r.get::<String, _>("ciphertext"))
        .collect())
}

// ── 1. does session scope work where SET LOCAL does not? ───────────────────

/// **The question the brief opens with.** No transaction anywhere.
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn session_scope_works_outside_a_transaction() {
    let Some(f) = Fixture::new("outside").await else {
        return;
    };
    let counts = Arc::new(Counts::default());
    let app = scoped_pool(
        &f.app_url(),
        1,
        true,
        true,
        "RESET app.current_org",
        counts.clone(),
    );

    let a = read_as(&app, &f.t, "org-a").await.unwrap();
    let b = read_as(&app, &f.t, "org-b").await.unwrap();

    app.close().await;
    f.done().await;

    assert_eq!(a, vec!["org-a-github-token"]);
    assert_eq!(b, vec!["org-b-github-token"]);
    eprintln!(
        "OUTSIDE A TRANSACTION: org-a saw {a:?}, org-b saw {b:?} \
         (after_connect {}, before_acquire {})",
        counts.after_connect.load(Ordering::Relaxed),
        counts.before_acquire.load(Ordering::Relaxed)
    );
}

/// And inside one — the 127 sites that do open a transaction keep working.
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn session_scope_works_inside_a_transaction() {
    let Some(f) = Fixture::new("inside").await else {
        return;
    };
    let counts = Arc::new(Counts::default());
    let app = scoped_pool(&f.app_url(), 1, true, true, "RESET app.current_org", counts);

    let seen: Vec<String> = CURRENT_ORG
        .scope(Some("org-b".to_string()), async {
            let mut tx = app.begin().await.unwrap();
            let rows = sqlx::query(&format!("SELECT ciphertext FROM {}", f.t))
                .fetch_all(&mut *tx)
                .await
                .unwrap();
            tx.commit().await.unwrap();
            rows.iter()
                .map(|r| r.get::<String, _>("ciphertext"))
                .collect()
        })
        .await;

    app.close().await;
    f.done().await;
    assert_eq!(seen, vec!["org-b-github-token"]);
    eprintln!("INSIDE A TRANSACTION: {seen:?} — `begin()` acquires, so the hook has already run");
}

/// **A commit does not clear it, and a rollback does not either** — as long as
/// the `set_config` happened *before* `BEGIN`, which is where the hook puts it.
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn a_rollback_does_not_undo_an_org_set_before_begin() {
    let Some(f) = Fixture::new("rollback").await else {
        return;
    };
    let counts = Arc::new(Counts::default());
    let app = scoped_pool(&f.app_url(), 1, true, true, "RESET app.current_org", counts);

    let after: Vec<String> = CURRENT_ORG
        .scope(Some("org-a".to_string()), async {
            let mut conn = app.acquire().await.unwrap();
            let mut tx = conn.begin().await.unwrap();
            let _ = sqlx::query(&format!("SELECT ciphertext FROM {}", f.t))
                .fetch_all(&mut *tx)
                .await
                .unwrap();
            tx.rollback().await.unwrap();
            // Same connection, after the rollback, no transaction.
            let rows = sqlx::query(&format!("SELECT ciphertext FROM {}", f.t))
                .fetch_all(&mut *conn)
                .await
                .unwrap();
            rows.iter()
                .map(|r| r.get::<String, _>("ciphertext"))
                .collect()
        })
        .await;

    app.close().await;
    f.done().await;
    assert_eq!(after, vec!["org-a-github-token"]);
    eprintln!("ROLLBACK, ORG SET BEFORE BEGIN: still {after:?} afterwards");
}

/// **The trap.** A session-scoped `SET` issued *inside* a transaction is
/// undone by `ROLLBACK` — back to whatever the connection carried before,
/// which on a pooled connection is the previous tenant unless something reset
/// it. This is why the hook must run on acquire and not at the top of a
/// handler that has already opened a transaction.
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn an_org_set_inside_a_transaction_is_undone_by_rollback() {
    let Some(f) = Fixture::new("txset").await else {
        return;
    };
    let app = PgPoolOptions::new()
        .max_connections(1)
        .connect(&f.app_url())
        .await
        .unwrap();

    let mut conn = app.acquire().await.unwrap();
    // The previous request on this connection.
    conn.execute("SELECT set_config('app.current_org', 'org-a', false)")
        .await
        .unwrap();
    let mut tx = conn.begin().await.unwrap();
    tx.execute("SELECT set_config('app.current_org', 'org-b', false)")
        .await
        .unwrap();
    let inside: String = sqlx::query_scalar("SELECT current_setting('app.current_org', true)")
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    tx.rollback().await.unwrap();
    let after: String = sqlx::query_scalar("SELECT current_setting('app.current_org', true)")
        .fetch_one(&mut *conn)
        .await
        .unwrap();
    drop(conn);
    app.close().await;
    f.done().await;

    assert_eq!(inside, "org-b");
    assert_eq!(after, "org-a");
    eprintln!(
        "SET INSIDE A TRANSACTION, THEN ROLLBACK: was {inside} inside, {after} after — \
         the previous tenant's value came back"
    );
}

/// Same shape, one level down: a savepoint rollback undoes a `set_config` made
/// after the savepoint. `sqlx` uses savepoints for nested `begin()`.
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn a_savepoint_rollback_undoes_an_org_set_after_it() {
    let Some(f) = Fixture::new("savepoint").await else {
        return;
    };
    let app = PgPoolOptions::new()
        .max_connections(1)
        .connect(&f.app_url())
        .await
        .unwrap();
    let mut conn = app.acquire().await.unwrap();

    conn.execute("BEGIN").await.unwrap();
    conn.execute("SELECT set_config('app.current_org', 'org-a', false)")
        .await
        .unwrap();
    conn.execute("SAVEPOINT s1").await.unwrap();
    conn.execute("SELECT set_config('app.current_org', 'org-b', false)")
        .await
        .unwrap();
    let inside: String = sqlx::query_scalar("SELECT current_setting('app.current_org', true)")
        .fetch_one(&mut *conn)
        .await
        .unwrap();
    conn.execute("ROLLBACK TO SAVEPOINT s1").await.unwrap();
    let after: String = sqlx::query_scalar("SELECT current_setting('app.current_org', true)")
        .fetch_one(&mut *conn)
        .await
        .unwrap();
    conn.execute("ROLLBACK").await.unwrap();
    drop(conn);
    app.close().await;
    f.done().await;

    assert_eq!(inside, "org-b");
    assert_eq!(after, "org-a");
    eprintln!("SAVEPOINT ROLLBACK: was {inside}, reverted to {after}");
}

// ── 2. the previous spike's leak test, against session scope ───────────────

/// **The one that decides it.** Request one is org A. Request two is org B, on
/// the same pooled connection, at a site with no transaction. Under `SET
/// LOCAL` this returned org A's credential.
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn the_leak_test_against_session_scope() {
    let Some(f) = Fixture::new("leak").await else {
        return;
    };
    let counts = Arc::new(Counts::default());
    // One connection, so request two is guaranteed to get request one's.
    let app = scoped_pool(
        &f.app_url(),
        1,
        true,
        true,
        "RESET app.current_org",
        counts.clone(),
    );

    let first = read_as(&app, &f.t, "org-a").await.unwrap();
    let second = read_as(&app, &f.t, "org-b").await.unwrap();
    // And a third with no org at all, which is the background-loop case.
    let third = read_unscoped(&app, &f.t).await.unwrap();

    app.close().await;
    f.done().await;

    assert_eq!(first, vec!["org-a-github-token"]);
    assert_eq!(
        second,
        vec!["org-b-github-token"],
        "org B must not see org A"
    );
    assert!(third.is_empty(), "an unscoped read must see nothing");
    eprintln!(
        "LEAK TEST, SESSION SCOPE: a={first:?} b={second:?} unscoped={third:?} \
         (after_release fired {} times)",
        counts.after_release.load(Ordering::Relaxed)
    );
}

/// Many rounds, interleaved, several connections, random order — trying to
/// catch a crossing that one round would miss.
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn interleaved_requests_never_cross() {
    let Some(f) = Fixture::new("interleave").await else {
        return;
    };
    let counts = Arc::new(Counts::default());
    let app = scoped_pool(
        &f.app_url(),
        4,
        true,
        true,
        "RESET app.current_org",
        counts.clone(),
    );
    let t = f.t.clone();

    let mut bad = 0usize;
    for round in 0..100 {
        let mut tasks = Vec::new();
        for i in 0..8 {
            let app = app.clone();
            let t = t.clone();
            let org = if (round + i) % 2 == 0 {
                "org-a"
            } else {
                "org-b"
            };
            tasks.push(tokio::spawn(async move {
                let seen = read_as(&app, &t, org).await.unwrap();
                (org, seen)
            }));
        }
        for h in tasks {
            let (org, seen) = h.await.unwrap();
            if seen != vec![format!("{org}-github-token")] {
                bad += 1;
            }
        }
    }

    app.close().await;
    f.done().await;
    assert_eq!(bad, 0, "{bad} of 800 reads returned the wrong tenant's row");
    eprintln!(
        "800 INTERLEAVED READS, 4 CONNECTIONS: {bad} crossings \
         (before_acquire {}, after_connect {}, after_release {})",
        counts.before_acquire.load(Ordering::Relaxed),
        counts.after_connect.load(Ordering::Relaxed),
        counts.after_release.load(Ordering::Relaxed),
    );
}

// ── 3. where the hook does not run, or runs with the wrong org ─────────────

/// **The named failure mode.** `before_acquire` is only called from
/// `check_idle_conn` — a connection the pool has just *opened* goes straight
/// to the borrower through `after_connect` alone
/// (`sqlx-core-0.8.6/src/pool/inner.rs:355` versus `:481`).
///
/// So a pool that scopes only in `before_acquire` hands out an unscoped
/// connection every time it grows. With a fail-closed policy that is zero
/// rows, not somebody else's rows — but it is a real bug, and it appears
/// under load, which is when nobody is looking.
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn before_acquire_never_runs_on_a_freshly_opened_connection() {
    let Some(f) = Fixture::new("fresh").await else {
        return;
    };
    let counts = Arc::new(Counts::default());
    // before_acquire only. No after_connect.
    let app = scoped_pool(
        &f.app_url(),
        2,
        true,
        false,
        "RESET app.current_org",
        counts.clone(),
    );

    // First ever checkout: the pool has to open a connection.
    let first = read_as(&app, &f.t, "org-a").await.unwrap();
    let ba_after_first = counts.before_acquire.load(Ordering::Relaxed);
    // `after_release` runs on a spawned task, so wait for the connection to
    // actually re-enter the idle queue.
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    // Second checkout: the connection is idle now, so the hook runs.
    let second = read_as(&app, &f.t, "org-a").await.unwrap();
    let ba_after_second = counts.before_acquire.load(Ordering::Relaxed);

    app.close().await;
    f.done().await;

    assert_eq!(
        ba_after_first, 0,
        "before_acquire should not have run on a new connection"
    );
    assert_eq!(ba_after_second, 1, "and should have run on the idle one");
    assert!(first.is_empty(), "the first read was unscoped");
    assert_eq!(second, vec!["org-a-github-token"]);
    eprintln!(
        "FRESH CONNECTION SKIPS before_acquire: first read saw {first:?} (hook ran {ba_after_first} times), \
         second saw {second:?} (hook ran {ba_after_second} times)"
    );
}

/// And the repair: set it in `after_connect` too. `after_connect` is awaited
/// on the acquiring task when the pool grows to serve a request, so the
/// task-local is visible there.
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn after_connect_closes_the_fresh_connection_hole() {
    let Some(f) = Fixture::new("freshfix").await else {
        return;
    };
    let counts = Arc::new(Counts::default());
    let app = scoped_pool(
        &f.app_url(),
        2,
        true,
        true,
        "RESET app.current_org",
        counts.clone(),
    );

    let first = read_as(&app, &f.t, "org-a").await.unwrap();
    app.close().await;
    f.done().await;

    assert_eq!(first, vec!["org-a-github-token"]);
    eprintln!(
        "after_connect ON THE ACQUIRING TASK: first-ever read saw {first:?} \
         (after_connect {}, unscoped {})",
        counts.after_connect.load(Ordering::Relaxed),
        counts.unscoped.load(Ordering::Relaxed)
    );
}

/// **`min_connections` reopens the hole.** Connections the pool creates to
/// reach its floor are opened on a background task, where no request's
/// task-local exists — so `after_connect` sets nothing, and `after_release`
/// is skipped for them entirely
/// (`sqlx-core-0.8.6/src/pool/inner.rs:411`).
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn min_connections_opens_connections_with_no_request_behind_them() {
    let Some(f) = Fixture::new("minconn").await else {
        return;
    };
    let counts = Arc::new(Counts::default());
    let c = counts.clone();
    let app = PgPoolOptions::new()
        .max_connections(4)
        .min_connections(4)
        .after_connect(move |conn, _| {
            let c = c.clone();
            let org = ambient_org();
            Box::pin(async move {
                c.after_connect.fetch_add(1, Ordering::Relaxed);
                if org.is_none() {
                    c.unscoped.fetch_add(1, Ordering::Relaxed);
                }
                let _ = conn;
                Ok(())
            })
        })
        .connect(&f.app_url())
        .await
        .unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    let opened = counts.after_connect.load(Ordering::Relaxed);
    let unscoped = counts.unscoped.load(Ordering::Relaxed);
    app.close().await;
    f.done().await;

    assert!(opened >= 1);
    assert_eq!(
        unscoped, opened,
        "every min_connections connection was opened unscoped"
    );
    eprintln!(
        "min_connections: {opened} connections opened, {unscoped} of them with no ambient org"
    );
}

/// A connection the application holds across two logical units of work keeps
/// the org it was checked out with. Nothing in the pool re-runs, because
/// nothing is re-acquired.
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn a_held_connection_keeps_the_org_it_was_checked_out_with() {
    let Some(f) = Fixture::new("held").await else {
        return;
    };
    let counts = Arc::new(Counts::default());
    let app = scoped_pool(&f.app_url(), 2, true, true, "RESET app.current_org", counts);

    let t = f.t.clone();
    let seen: Vec<String> = CURRENT_ORG
        .scope(Some("org-a".to_string()), async {
            let conn = app.acquire().await.unwrap();
            // Now pretend the next request happens while this is still held.
            let t = t.clone();
            CURRENT_ORG
                .scope(Some("org-b".to_string()), async move {
                    let mut conn = conn;
                    let rows = sqlx::query(&format!("SELECT ciphertext FROM {t}"))
                        .fetch_all(&mut *conn)
                        .await
                        .unwrap();
                    rows.iter()
                        .map(|r| r.get::<String, _>("ciphertext"))
                        .collect()
                })
                .await
        })
        .await;

    app.close().await;
    let t = f.t.clone();
    f.done().await;

    assert_eq!(seen, vec!["org-a-github-token"]);
    eprintln!(
        "A HELD CONNECTION ({t}): work claiming to be org-b, on a connection checked out for \
         org-a, read {seen:?}. The GUC follows the checkout, not the caller."
    );
}

// ── 4. trying hard to break the reset ──────────────────────────────────────

/// A panic between acquire and release.
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn a_panic_between_acquire_and_release_still_scrubs() {
    let Some(f) = Fixture::new("panic").await else {
        return;
    };
    let counts = Arc::new(Counts::default());
    let app = scoped_pool(&f.app_url(), 1, true, true, "RESET app.current_org", counts);

    let h = {
        let app = app.clone();
        let t = f.t.clone();
        tokio::spawn(CURRENT_ORG.scope(Some("org-a".to_string()), async move {
            let mut conn = app.acquire().await.unwrap();
            let _ = sqlx::query(&format!("SELECT 1 FROM {t}"))
                .fetch_all(&mut *conn)
                .await;
            panic!("spike: a handler panicking with a connection checked out");
        }))
    };
    assert!(h.await.is_err(), "the task should have panicked");
    tokio::time::sleep(std::time::Duration::from_millis(250)).await;

    let after = read_unscoped(&app, &f.t).await.unwrap();
    app.close().await;
    f.done().await;
    assert!(after.is_empty(), "the connection came back carrying org-a");
    eprintln!("PANIC BETWEEN ACQUIRE AND RELEASE: next unscoped borrower saw {after:?}");
}

/// Request cancellation mid-flight — what axum does when the client hangs up.
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn cancellation_mid_flight_still_scrubs() {
    let Some(f) = Fixture::new("cancel").await else {
        return;
    };
    let counts = Arc::new(Counts::default());
    let app = scoped_pool(&f.app_url(), 1, true, true, "RESET app.current_org", counts);

    let h = {
        let app = app.clone();
        tokio::spawn(CURRENT_ORG.scope(Some("org-a".to_string()), async move {
            let _conn = app.acquire().await.unwrap();
            std::future::pending::<()>().await;
        }))
    };
    tokio::time::sleep(std::time::Duration::from_millis(150)).await;
    h.abort();
    let _ = h.await;
    tokio::time::sleep(std::time::Duration::from_millis(250)).await;

    let after = read_unscoped(&app, &f.t).await.unwrap();
    app.close().await;
    f.done().await;
    assert!(after.is_empty());
    eprintln!("CANCELLED MID-FLIGHT: next unscoped borrower saw {after:?}");
}

/// A query that errors. The connection goes back to the pool.
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn a_failed_query_returns_a_scrubbed_connection() {
    let Some(f) = Fixture::new("err").await else {
        return;
    };
    let counts = Arc::new(Counts::default());
    let app = scoped_pool(&f.app_url(), 1, true, true, "RESET app.current_org", counts);

    let boom = CURRENT_ORG
        .scope(Some("org-a".to_string()), async {
            sqlx::query("SELECT 1 / 0").execute(&app).await
        })
        .await;
    assert!(boom.is_err());
    tokio::time::sleep(std::time::Duration::from_millis(150)).await;

    let after = read_unscoped(&app, &f.t).await.unwrap();
    app.close().await;
    f.done().await;
    assert!(after.is_empty());
    eprintln!("AFTER A FAILED QUERY: next unscoped borrower saw {after:?}");
}

/// A transaction that errors and is left aborted, then dropped.
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn an_aborted_transaction_returns_a_scrubbed_connection() {
    let Some(f) = Fixture::new("abort").await else {
        return;
    };
    let counts = Arc::new(Counts::default());
    let app = scoped_pool(&f.app_url(), 1, true, true, "RESET app.current_org", counts);

    CURRENT_ORG
        .scope(Some("org-a".to_string()), async {
            let mut tx = app.begin().await.unwrap();
            let _ = sqlx::query("SELECT 1 / 0").execute(&mut *tx).await;
            // dropped without commit or rollback
        })
        .await;
    tokio::time::sleep(std::time::Duration::from_millis(250)).await;

    let after = read_unscoped(&app, &f.t).await.unwrap();
    app.close().await;
    f.done().await;
    assert!(after.is_empty());
    eprintln!("AFTER AN ABORTED TRANSACTION: next unscoped borrower saw {after:?}");
}

/// A `LISTEN` connection holds a `PoolConnection` for its whole life
/// (`sqlx-postgres-0.8.6/src/listener.rs:30`), so it is checked out once and
/// never re-scoped. Firetower has no `LISTEN`/`NOTIFY` today; this measures
/// what adding one would mean.
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn a_listener_holds_one_checkout_for_its_whole_life() {
    let Some(f) = Fixture::new("listen").await else {
        return;
    };
    let counts = Arc::new(Counts::default());
    let app = scoped_pool(
        &f.app_url(),
        2,
        true,
        true,
        "RESET app.current_org",
        counts.clone(),
    );

    let before = counts.before_acquire.load(Ordering::Relaxed)
        + counts.after_connect.load(Ordering::Relaxed);
    let listener = CURRENT_ORG
        .scope(Some("org-a".to_string()), async {
            let mut l = sqlx::postgres::PgListener::connect_with(&app)
                .await
                .unwrap();
            l.listen("spike_channel").await.unwrap();
            l
        })
        .await;
    // Time passes. Other orgs' requests come and go.
    let _ = read_as(&app, &f.t, "org-b").await.unwrap();
    let after = counts.before_acquire.load(Ordering::Relaxed)
        + counts.after_connect.load(Ordering::Relaxed);
    drop(listener);
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    app.close().await;
    f.done().await;

    eprintln!(
        "PgListener: checked out once at creation (hooks before={before}, after={after}); \
         it is pinned to whichever org was ambient when it was built"
    );
}

// ── 5. what the reset costs, and what it breaks ────────────────────────────

/// **`RESET ALL` destroys anything `after_connect` set** — including the
/// `search_path` the existing test harness binds there
/// (`crates/ft-server/src/db.rs:168`). `RESET` returns a setting to its
/// *session default*, not to the value a previous `SET` gave it.
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn reset_all_destroys_a_search_path_set_in_after_connect() {
    let Some(url) = url() else { return };
    for reset in ["RESET ALL", "RESET app.current_org"] {
        let pool = PgPoolOptions::new()
            .max_connections(1)
            .after_connect(|conn, _| {
                Box::pin(async move {
                    conn.execute("SET search_path TO pg_catalog, public")
                        .await?;
                    Ok(())
                })
            })
            .after_release(move |conn, _| {
                Box::pin(async move {
                    conn.execute(reset).await?;
                    Ok(true)
                })
            })
            .connect(&url)
            .await
            .unwrap();
        // First checkout, then release, then look at what the next one sees.
        let _: i32 = sqlx::query_scalar("SELECT 1")
            .fetch_one(&pool)
            .await
            .unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
        let path: String = sqlx::query_scalar("SHOW search_path")
            .fetch_one(&pool)
            .await
            .unwrap();
        pool.close().await;
        eprintln!("after_release `{reset}` → next borrower's search_path is `{path}`");
        if reset == "RESET ALL" {
            assert_ne!(path, "pg_catalog, public", "RESET ALL should have wiped it");
        } else {
            assert_eq!(
                path, "pg_catalog, public",
                "a narrow RESET should leave it alone"
            );
        }
    }
}

/// What the extra round trips cost, against the pool as it is configured
/// today. Reported, not asserted.
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn the_cost_of_scoping_every_checkout() {
    let Some(f) = Fixture::new("cost").await else {
        return;
    };
    let n = 500usize;

    async fn bench(pool: &PgPool, t: &str, scoped: bool, n: usize) -> (f64, f64) {
        let mut times = Vec::with_capacity(n);
        for _ in 0..n {
            let start = std::time::Instant::now();
            if scoped {
                let _ = read_as(pool, t, "org-a").await.unwrap();
            } else {
                let _ = sqlx::query(&format!("SELECT ciphertext FROM {t}"))
                    .fetch_all(pool)
                    .await
                    .unwrap();
            }
            times.push(start.elapsed().as_secs_f64() * 1000.0);
        }
        times.sort_by(|a, b| a.partial_cmp(b).unwrap());
        (times[n / 2], times[(n * 99) / 100])
    }

    // Baseline: today's pool. No RLS in the way, no hooks.
    let plain_t = tag("costplain");
    f.owner
        .execute(&*format!(
            "CREATE TABLE {plain_t} AS SELECT * FROM {} WHERE false",
            f.t
        ))
        .await
        .unwrap();
    f.owner
        .execute(&*format!(
            "INSERT INTO {plain_t} VALUES ('org-a','firetower','github','org-a-github-token')"
        ))
        .await
        .unwrap();
    f.owner
        .execute(&*format!("GRANT SELECT ON {plain_t} TO {APP}"))
        .await
        .unwrap();

    let baseline = PgPoolOptions::new()
        .max_connections(8)
        .connect(&f.app_url())
        .await
        .unwrap();
    let (b50, b99) = bench(&baseline, &plain_t, false, n).await;
    baseline.close().await;

    // With the hooks, the policy, and the reset.
    let counts = Arc::new(Counts::default());
    let scoped = scoped_pool(
        &f.app_url(),
        8,
        true,
        true,
        "RESET app.current_org",
        counts.clone(),
    );
    let (s50, s99) = bench(&scoped, &f.t, true, n).await;
    scoped.close().await;

    // And the reset's share of it, measured alone.
    let noreset = PgPoolOptions::new()
        .max_connections(8)
        .before_acquire(|conn, _| {
            Box::pin(async move {
                sqlx::query("SELECT set_config('app.current_org', $1, false)")
                    .bind("org-a")
                    .execute(&mut *conn)
                    .await?;
                Ok(true)
            })
        })
        .connect(&f.app_url())
        .await
        .unwrap();
    let (n50, n99) = bench(&noreset, &f.t, false, n).await;
    noreset.close().await;

    let _ = f.owner.execute(&*format!("DROP TABLE {plain_t}")).await;
    f.done().await;

    eprintln!("COST, {n} round trips each, median / p99 in ms:");
    eprintln!("  today, no hooks, no policy       {b50:.3} / {b99:.3}");
    eprintln!("  set_config on acquire, no reset  {n50:.3} / {n99:.3}");
    eprintln!("  set_config + RESET + RLS policy  {s50:.3} / {s99:.3}");
    eprintln!(
        "  added by the full arrangement    {:.3} ms median",
        s50 - b50
    );
}

/// The malformed case: an empty string is a *set* value, and `current_setting`
/// with `missing_ok` cannot tell it from a real org. If any row could ever
/// carry `org_id = ''`, the naive policy hands it to everybody who forgot.
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn an_empty_org_is_not_the_same_as_no_org() {
    let Some(f) = Fixture::new("empty").await else {
        return;
    };
    let t = tag("emptypol");
    f.owner
        .execute(&*format!(
            "CREATE TABLE {t} (org_id text not null, ciphertext text not null)"
        ))
        .await
        .unwrap();
    f.owner
        .execute(&*format!(
            "INSERT INTO {t} VALUES ('', 'a-row-with-no-org'), ('org-a', 'org-a-token')"
        ))
        .await
        .unwrap();
    f.owner
        .execute(&*format!("ALTER TABLE {t} ENABLE ROW LEVEL SECURITY"))
        .await
        .unwrap();
    f.owner
        .execute(&*format!("ALTER TABLE {t} FORCE ROW LEVEL SECURITY"))
        .await
        .unwrap();
    f.owner
        .execute(&*format!(
            "CREATE POLICY naive ON {t} USING (org_id = current_setting('app.current_org', true))"
        ))
        .await
        .unwrap();
    f.owner
        .execute(&*format!("GRANT SELECT ON {t} TO {APP}"))
        .await
        .unwrap();

    let app = PgPoolOptions::new()
        .max_connections(1)
        .connect(&f.app_url())
        .await
        .unwrap();
    let mut conn = app.acquire().await.unwrap();
    // A middleware that resolved "no org" to the empty string.
    conn.execute("SELECT set_config('app.current_org', '', false)")
        .await
        .unwrap();
    let seen: Vec<String> = sqlx::query(&format!("SELECT ciphertext FROM {t}"))
        .fetch_all(&mut *conn)
        .await
        .unwrap()
        .iter()
        .map(|r| r.get("ciphertext"))
        .collect();
    drop(conn);
    app.close().await;
    let _ = f.owner.execute(&*format!("DROP TABLE {t}")).await;
    f.done().await;

    assert_eq!(seen, vec!["a-row-with-no-org"]);
    eprintln!(
        "EMPTY-STRING ORG: `set_config(..., '')` with the naive policy read {seen:?} — \
         write `nullif(current_setting('app.current_org', true), '')` instead"
    );
}

/// **The decay risk, measured.** A `tokio::task_local` is per task. Work the
/// handler spawns — and this codebase spawns a great deal of it — starts with
/// no ambient org, so the hook sets nothing and the query returns an empty
/// result. Fail-closed, so not a leak; but it is a bug that only appears on
/// the paths that spawn, and the obvious repair (a default org, a
/// last-known-org) is the one that turns it back into a leak.
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn work_the_handler_spawns_loses_the_ambient_org() {
    let Some(f) = Fixture::new("spawn").await else {
        return;
    };
    let counts = Arc::new(Counts::default());
    let app = scoped_pool(
        &f.app_url(),
        4,
        true,
        true,
        "RESET app.current_org",
        counts.clone(),
    );

    let (in_handler, in_spawned) = CURRENT_ORG
        .scope(Some("org-a".to_string()), {
            let app = app.clone();
            let t = f.t.clone();
            async move {
                let here = read_as(&app, &t, "org-a").await.unwrap();
                let there = tokio::spawn({
                    let app = app.clone();
                    let t = t.clone();
                    async move { read_unscoped(&app, &t).await.unwrap() }
                })
                .await
                .unwrap();
                (here, there)
            }
        })
        .await;

    app.close().await;
    f.done().await;

    assert_eq!(in_handler, vec!["org-a-github-token"]);
    assert!(
        in_spawned.is_empty(),
        "a spawned task should see nothing, not org-a's row"
    );
    eprintln!(
        "SPAWNED WORK: in the handler {in_handler:?}; in a task it spawned {in_spawned:?} \
         (unscoped checkouts: {})",
        counts.unscoped.load(Ordering::Relaxed)
    );
}

/// The same thing for a response that is produced lazily, after the handler's
/// scope has ended — a stream, an SSE body, a `BoxStream` returned from a
/// handler. Same answer, same reason.
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
// The nested async is the point: the handler returns a future that is awaited
// after its scope has ended, which is what a stream body does.
#[allow(clippy::async_yields_async)]
async fn a_lazy_response_body_runs_outside_the_scope() {
    let Some(f) = Fixture::new("lazy").await else {
        return;
    };
    let counts = Arc::new(Counts::default());
    let app = scoped_pool(&f.app_url(), 2, true, true, "RESET app.current_org", counts);

    // The handler builds the future and returns it. The scope ends.
    let deferred = CURRENT_ORG
        .scope(Some("org-a".to_string()), {
            let app = app.clone();
            let t = f.t.clone();
            async move { async move { read_unscoped(&app, &t).await.unwrap() } }
        })
        .await;
    let later: Vec<String> = deferred.await;

    app.close().await;
    f.done().await;
    assert!(later.is_empty());
    eprintln!("A LAZILY-PRODUCED BODY: read {later:?} after the request scope ended");
}
