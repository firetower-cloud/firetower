//! **Throwaway spike. Do not build on this and do not merge it.**
//!
//! The companion to `spike_schema_per_tenant.rs`, and it is about the *other*
//! design. Design R — `org_id` on every table — plans a Postgres row-level
//! security backstop on the four highest-value tables, driven by a GUC set
//! with `SET LOCAL app.current_org` inside a transaction.
//!
//! `SET LOCAL` outside a transaction is a silent no-op for *any* setting, not
//! just `search_path`. So this asks whether the backstop meant to protect the
//! credential vault has the same hole, and what a sound version looks like.
//!
//! ```text
//! DATABASE_URL=postgres://firetower:firetower@127.0.0.1:55499/firetower \
//!   cargo test -p ft-server --test spike_rls_backstop -- --ignored --nocapture --test-threads=1
//! ```

use sqlx::postgres::PgPoolOptions;
use sqlx::{Executor, PgPool, Row};
use std::sync::atomic::{AtomicUsize, Ordering};

fn url() -> Option<String> {
    std::env::var("DATABASE_URL").ok()
}

fn tag(what: &str) -> String {
    static N: AtomicUsize = AtomicUsize::new(0);
    format!("rls_{what}_{}", N.fetch_add(1, Ordering::Relaxed))
}

/// The same URL, as an unprivileged role. Design R's RLS is worth nothing
/// without one, which is one of the things being measured here.
fn as_role(url: &str, role: &str) -> String {
    let (scheme, rest) = url.split_once("://").unwrap();
    let after_at = rest.rsplit_once('@').map(|(_, h)| h).unwrap_or(rest);
    format!("{scheme}://{role}:spike@{after_at}")
}

/// `secrets` as design R would have it: the real columns plus `org_id`, with
/// two organisations' credentials in it.
async fn vault_with_two_orgs(pool: &PgPool, t: &str) {
    pool.execute(&*format!("DROP TABLE IF EXISTS {t}")).await.unwrap();
    pool.execute(&*format!(
        "CREATE TABLE {t} (
             org_id text not null, scope text not null, name text not null,
             owner text not null default '', ciphertext text not null,
             primary key (org_id, scope, name, owner))"
    ))
    .await
    .unwrap();
    pool.execute(&*format!(
        "INSERT INTO {t} (org_id, scope, name, ciphertext) VALUES
            ('org-a', 'firetower', 'github', 'org-a-github-token'),
            ('org-b', 'firetower', 'github', 'org-b-github-token')"
    ))
    .await
    .unwrap();
}

/// The naive policy: compare the row's org against the GUC, erroring if the
/// GUC was never set.
async fn policy_strict(pool: &PgPool, t: &str) {
    pool.execute(&*format!("ALTER TABLE {t} ENABLE ROW LEVEL SECURITY")).await.unwrap();
    pool.execute(&*format!(
        "CREATE POLICY one_org ON {t} USING (org_id = current_setting('app.current_org'))"
    ))
    .await
    .unwrap();
}

/// The forgiving form, with `missing_ok` — the one most people write once the
/// strict one has blown up in their face.
async fn policy_missing_ok(pool: &PgPool, t: &str) {
    pool.execute(&*format!("ALTER TABLE {t} ENABLE ROW LEVEL SECURITY")).await.unwrap();
    pool.execute(&*format!(
        "CREATE POLICY one_org ON {t} USING (org_id = current_setting('app.current_org', true))"
    ))
    .await
    .unwrap();
}

async fn count_visible(ex: &PgPool, t: &str) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar(&format!("SELECT count(*) FROM {t}")).fetch_one(ex).await
}

async fn ensure_role(admin: &PgPool, role: &str) {
    let _ = admin.execute(&*format!("DROP OWNED BY {role}")).await;
    let _ = admin.execute(&*format!("DROP ROLE IF EXISTS {role}")).await;
    admin
        .execute(&*format!("CREATE ROLE {role} LOGIN PASSWORD 'spike'"))
        .await
        .unwrap();
}

// ── 0. the precondition nobody tests ───────────────────────────────────────

/// **RLS does not apply to the table's owner, and never applies to a
/// superuser.** The control plane connects with the credentials in
/// `DATABASE_URL`, runs the migrations, and therefore owns every table. In
/// the shipped compose file that role is also the bootstrap superuser.
///
/// So this is the first thing to establish: with the policy in place and the
/// GUC never set, how many of the other organisation's credentials can the
/// application role read?
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn rls_is_inert_for_the_role_that_owns_the_table() {
    let Some(url) = url() else { return };
    let t = tag("owner");
    let admin = PgPoolOptions::new().max_connections(2).connect(&url).await.unwrap();
    vault_with_two_orgs(&admin, &t).await;
    policy_missing_ok(&admin, &t).await;

    // The GUC is not set. The policy should admit nothing.
    let seen = count_visible(&admin, &t).await.unwrap();
    let is_super: bool = sqlx::query_scalar("SELECT usesuper FROM pg_user WHERE usename = current_user")
        .fetch_one(&admin)
        .await
        .unwrap_or(false);

    admin.execute(&*format!("DROP TABLE {t}")).await.unwrap();
    eprintln!(
        "connected as {}, superuser={is_super}: saw {seen} of 2 rows with RLS on and no org set",
        std::env::var("PGUSER").unwrap_or_else(|_| "the DATABASE_URL role".into())
    );
    assert_eq!(
        seen, 2,
        "expected RLS to be bypassed: the connecting role owns the table (and here is also \
         superuser), so ENABLE ROW LEVEL SECURITY alone protects nothing"
    );
}

/// `FORCE ROW LEVEL SECURITY` is what makes the policy apply to the owner —
/// but a superuser still walks through it.
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn force_binds_the_owner_but_not_a_superuser() {
    let Some(url) = url() else { return };
    let t = tag("force");
    let admin = PgPoolOptions::new().max_connections(2).connect(&url).await.unwrap();
    vault_with_two_orgs(&admin, &t).await;
    policy_missing_ok(&admin, &t).await;
    admin.execute(&*format!("ALTER TABLE {t} FORCE ROW LEVEL SECURITY")).await.unwrap();

    let is_super: bool = sqlx::query_scalar("SELECT usesuper FROM pg_user WHERE usename = current_user")
        .fetch_one(&admin)
        .await
        .unwrap_or(false);
    let seen = count_visible(&admin, &t).await.unwrap();
    admin.execute(&*format!("DROP TABLE {t}")).await.unwrap();

    if is_super {
        assert_eq!(seen, 2, "a superuser bypasses RLS even with FORCE");
        eprintln!("FORCE + superuser: still saw {seen} of 2 rows. RLS is not a backstop for a superuser.");
    } else {
        assert_eq!(seen, 0, "FORCE should make the unset GUC fail closed for the owner");
        eprintln!("FORCE + non-superuser owner: saw {seen} of 2 rows — fails closed.");
    }
}

// ── 1. SET LOCAL, on a GUC rather than search_path ─────────────────────────

/// The same silent no-op, on the setting design R's policy reads.
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn set_local_on_a_guc_outside_a_transaction_is_also_a_silent_no_op() {
    let Some(url) = url() else { return };
    let pool = PgPoolOptions::new().max_connections(1).connect(&url).await.unwrap();
    let mut conn = pool.acquire().await.unwrap();

    conn.execute("SET app.current_org = 'org-a'").await.unwrap();
    // The request for org B, done the way the specification says.
    let outcome = conn.execute("SET LOCAL app.current_org = 'org-b'").await;
    assert!(outcome.is_ok(), "SET LOCAL outside a transaction returns Ok");

    let now: String = sqlx::query_scalar("SELECT current_setting('app.current_org', true)")
        .fetch_one(&mut *conn)
        .await
        .unwrap();
    assert_eq!(
        now, "org-a",
        "SET LOCAL outside a transaction left the previous request's org in place"
    );
    eprintln!("GUC SILENT NO-OP CONFIRMED: after `SET LOCAL app.current_org='org-b'`, it is still {now}");
}

// ── 2. fail open or fail closed ────────────────────────────────────────────

/// With `current_setting(x)` and no `missing_ok`, an unset GUC is an **error**
/// — loud, and therefore safe, but it takes down every query that forgot.
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn a_strict_policy_errors_when_the_org_was_never_set() {
    let Some(url) = url() else { return };
    let t = tag("strict");
    let admin = PgPoolOptions::new().max_connections(2).connect(&url).await.unwrap();
    let role = "spike_app_strict";
    ensure_role(&admin, role).await;
    vault_with_two_orgs(&admin, &t).await;
    policy_strict(&admin, &t).await;
    admin.execute(&*format!("GRANT SELECT ON {t} TO {role}")).await.unwrap();

    let app = PgPoolOptions::new().max_connections(1).connect(&as_role(&url, role)).await.unwrap();
    let outcome = count_visible(&app, &t).await;
    app.close().await;
    admin.execute(&*format!("DROP TABLE {t}")).await.unwrap();
    let _ = admin.execute(&*format!("DROP ROLE {role}")).await;

    let err = outcome.expect_err("an unset GUC with a strict policy should error");
    eprintln!("STRICT POLICY, ORG UNSET: {err}");
    assert!(err.to_string().contains("unrecognized configuration parameter"));
}

/// With `missing_ok`, the comparison is against NULL, the predicate is NULL,
/// and no row qualifies. Fails closed — quietly.
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn a_missing_ok_policy_fails_closed_when_the_org_was_never_set() {
    let Some(url) = url() else { return };
    let t = tag("missingok");
    let admin = PgPoolOptions::new().max_connections(2).connect(&url).await.unwrap();
    let role = "spike_app_missingok";
    ensure_role(&admin, role).await;
    vault_with_two_orgs(&admin, &t).await;
    policy_missing_ok(&admin, &t).await;
    admin.execute(&*format!("GRANT SELECT ON {t} TO {role}")).await.unwrap();

    let app = PgPoolOptions::new().max_connections(1).connect(&as_role(&url, role)).await.unwrap();
    let seen = count_visible(&app, &t).await.unwrap();
    app.close().await;
    admin.execute(&*format!("DROP TABLE {t}")).await.unwrap();
    let _ = admin.execute(&*format!("DROP ROLE {role}")).await;

    assert_eq!(seen, 0, "an unset org should admit no rows");
    eprintln!("MISSING_OK POLICY, ORG UNSET: saw {seen} of 2 rows — fails closed, silently");
}

// ── 3. the one that matters ────────────────────────────────────────────────

/// **The cross-tenant read of the credential vault, through the mechanism
/// chosen to prevent it.** A pooled connection carries the previous request's
/// `app.current_org`. This request's `SET LOCAL` does nothing because there is
/// no transaction around it — which is true of 276 of the 403 production
/// query sites. The policy then applies the *previous* tenant's org, and
/// admits their credential.
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn a_dirty_guc_makes_the_policy_admit_the_previous_tenants_credential() {
    let Some(url) = url() else { return };
    let t = tag("dirty");
    let admin = PgPoolOptions::new().max_connections(2).connect(&url).await.unwrap();
    let role = "spike_app_dirty";
    ensure_role(&admin, role).await;
    vault_with_two_orgs(&admin, &t).await;
    policy_missing_ok(&admin, &t).await;
    admin.execute(&*format!("GRANT SELECT ON {t} TO {role}")).await.unwrap();

    // One connection, so request two is guaranteed to get request one's.
    let app = PgPoolOptions::new().max_connections(1).connect(&as_role(&url, role)).await.unwrap();

    // Request one: org A, inside a transaction, exactly as specified.
    {
        let mut tx = app.begin().await.unwrap();
        tx.execute("SET app.current_org = 'org-a'").await.unwrap();
        tx.commit().await.unwrap();
    }

    // Request two: org B, at one of the 276 sites with no transaction.
    let leaked: String = {
        let mut conn = app.acquire().await.unwrap();
        let _ = conn.execute("SET LOCAL app.current_org = 'org-b'").await;
        sqlx::query(&format!("SELECT ciphertext FROM {t}"))
            .fetch_one(&mut *conn)
            .await
            .unwrap()
            .get("ciphertext")
    };

    app.close().await;
    admin.execute(&*format!("DROP TABLE {t}")).await.unwrap();
    let _ = admin.execute(&*format!("DROP ROLE {role}")).await;

    assert_eq!(
        leaked, "org-a-github-token",
        "the backstop admitted the previous tenant's credential"
    );
    eprintln!("RLS BACKSTOP BREACHED: a request for org-b read `{leaked}` — through the policy, not around it");
}

// ── 4. what closes it ──────────────────────────────────────────────────────

/// What a reset in `after_release` actually costs, by variant.
///
/// Returns what the next borrower of the connection could see, or the error
/// it hit trying.
async fn reset_variant(
    url: &str,
    statement: &'static str,
) -> Result<i64, String> {
    let t = tag("reset");
    let admin = PgPoolOptions::new().max_connections(2).connect(url).await.unwrap();
    let role = format!("spike_app_{t}");
    ensure_role(&admin, &role).await;
    vault_with_two_orgs(&admin, &t).await;
    policy_missing_ok(&admin, &t).await;
    admin.execute(&*format!("GRANT SELECT ON {t} TO {role}")).await.unwrap();

    let app = PgPoolOptions::new()
        .max_connections(1)
        .after_release(move |conn, _| {
            Box::pin(async move {
                conn.execute(statement).await?;
                Ok(true)
            })
        })
        .connect(&as_role(url, &role))
        .await
        .unwrap();
    // Request one: org A. The policy admits its one row, so it is live.
    {
        let mut conn = app.acquire().await.unwrap();
        conn.execute("SET app.current_org = 'org-a'").await.unwrap();
        let mine: i64 = sqlx::query_scalar(&format!("SELECT count(*) FROM {t}"))
            .fetch_one(&mut *conn)
            .await
            .unwrap();
        assert_eq!(mine, 1, "org A should see its own row and only its own");
    }
    tokio::time::sleep(std::time::Duration::from_millis(150)).await;

    // Request two: the same connection, nothing set. Same statement text as
    // request one, which is what exercises the statement cache.
    let seen = sqlx::query_scalar::<_, i64>(&format!("SELECT count(*) FROM {t}"))
        .fetch_one(&app)
        .await
        .map_err(|e| e.to_string());

    app.close().await;
    let _ = admin.execute(&*format!("DROP TABLE {t}")).await;
    let _ = admin.execute(&*format!("DROP ROLE {role}")).await;
    seen
}

/// **`DISCARD ALL` breaks the connection.** It deallocates every prepared
/// statement server-side, and sqlx's per-connection statement cache does not
/// know — so the next query that reuses a cached statement name fails.
///
/// This matters because `DISCARD ALL` is the reset everyone reaches for.
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn discard_all_scrubs_the_guc_and_breaks_sqlx() {
    let Some(url) = url() else { return };
    let seen = reset_variant(&url, "DISCARD ALL").await;
    match seen {
        Err(e) => {
            eprintln!("DISCARD ALL: next query failed — {e}");
            assert!(
                e.contains("prepared statement"),
                "expected the statement cache to be the casualty, got: {e}"
            );
        }
        Ok(n) => panic!("expected DISCARD ALL to break the statement cache, saw {n} rows instead"),
    }
}

/// **`RESET ALL` is the one that works.** It returns every setting to its
/// session default and leaves prepared statements alone.
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn reset_all_scrubs_the_guc_without_breaking_sqlx() {
    let Some(url) = url() else { return };
    let seen = reset_variant(&url, "RESET ALL").await;
    let n = seen.expect("RESET ALL should leave the connection usable");
    assert_eq!(n, 0, "after RESET ALL the next borrower should see nothing");
    eprintln!("RESET ALL: next borrower saw {n} of 2 rows, connection still usable");
}

/// And the narrow form, resetting only the setting in question.
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn resetting_just_the_org_also_works() {
    let Some(url) = url() else { return };
    let seen = reset_variant(&url, "RESET app.current_org").await;
    let n = seen.expect("a narrow RESET should leave the connection usable");
    assert_eq!(n, 0, "after RESET app.current_org the next borrower should see nothing");
    eprintln!("RESET app.current_org: next borrower saw {n} of 2 rows");
}

/// And `RESET ALL` still runs when the request is cancelled mid-flight, which
/// is what axum does to a handler whose client went away.
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn reset_all_still_runs_when_the_request_is_cancelled() {
    let Some(url) = url() else { return };
    let t = tag("cancel");
    let admin = PgPoolOptions::new().max_connections(2).connect(&url).await.unwrap();
    let role = "spike_app_cancel";
    ensure_role(&admin, role).await;
    vault_with_two_orgs(&admin, &t).await;
    policy_missing_ok(&admin, &t).await;
    admin.execute(&*format!("GRANT SELECT ON {t} TO {role}")).await.unwrap();

    let app = PgPoolOptions::new()
        .max_connections(1)
        .after_release(|conn, _| {
            Box::pin(async move {
                conn.execute("RESET ALL").await?;
                Ok(true)
            })
        })
        .connect(&as_role(&url, role))
        .await
        .unwrap();

    let handler = {
        let app = app.clone();
        tokio::spawn(async move {
            let mut conn = app.acquire().await.unwrap();
            conn.execute("SET app.current_org = 'org-a'").await.unwrap();
            std::future::pending::<()>().await;
        })
    };
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    handler.abort();
    let _ = handler.await;
    tokio::time::sleep(std::time::Duration::from_millis(250)).await;

    let seen = count_visible(&app, &t).await.unwrap();
    app.close().await;
    admin.execute(&*format!("DROP TABLE {t}")).await.unwrap();
    let _ = admin.execute(&*format!("DROP ROLE {role}")).await;

    assert_eq!(seen, 0, "a cancelled request's connection should come back scrubbed");
    eprintln!("CANCELLED REQUEST + RESET ALL: next borrower saw {seen} of 2 rows");
}

/// **The sound formulation, with no transaction requirement.** The org is
/// bound to the *connection* when the pool opens it — `after_connect`, one
/// pool per organisation — and nothing per-request sets anything. A site that
/// forgets cannot exist, because there is nothing to forget.
///
/// This is the same shape as the schema-per-tenant fix, which is the point:
/// both designs end up sound only when isolation is a property of the
/// connection rather than of the statement.
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn binding_the_org_to_the_connection_needs_no_transactions() {
    let Some(url) = url() else { return };
    let t = tag("bound");
    let admin = PgPoolOptions::new().max_connections(2).connect(&url).await.unwrap();
    let role = "spike_app_bound";
    ensure_role(&admin, role).await;
    vault_with_two_orgs(&admin, &t).await;
    policy_missing_ok(&admin, &t).await;
    admin.execute(&*format!("GRANT SELECT ON {t} TO {role}")).await.unwrap();

    async fn bound(url: &str, org: &'static str) -> PgPool {
        PgPoolOptions::new()
            .max_connections(2)
            .after_connect(move |conn, _| {
                Box::pin(async move {
                    conn.execute(&*format!("SET app.current_org = '{org}'")).await?;
                    Ok(())
                })
            })
            .connect(url)
            .await
            .unwrap()
    }

    let at = as_role(&url, role);
    let pa = bound(&at, "org-a").await;
    let pb = bound(&at, "org-b").await;

    for _ in 0..25 {
        let q = format!("SELECT ciphertext FROM {t}");
        let (ra, rb) = tokio::join!(
            sqlx::query(&q).fetch_one(&pa),
            sqlx::query(&q).fetch_one(&pb),
        );
        assert_eq!(ra.unwrap().get::<String, _>("ciphertext"), "org-a-github-token");
        assert_eq!(rb.unwrap().get::<String, _>("ciphertext"), "org-b-github-token");
    }

    pa.close().await;
    pb.close().await;
    admin.execute(&*format!("DROP TABLE {t}")).await.unwrap();
    let _ = admin.execute(&*format!("DROP ROLE {role}")).await;
    eprintln!("ORG BOUND TO THE CONNECTION: 25 interleaved rounds, no transactions, no crossing");
}
