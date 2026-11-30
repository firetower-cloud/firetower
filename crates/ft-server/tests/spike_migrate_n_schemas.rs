//! **Throwaway spike. Do not build on this and do not merge it.**
//!
//! What it costs to bring N tenant schemas up to date with the migrator the
//! product actually uses — `sqlx::migrate!`, run from `Db::open` at process
//! start. There is no separate migration step in this deployment: the control
//! plane migrates itself on boot, so this time is deploy downtime.
//!
//! ```text
//! SPIKE_SCHEMAS=50 DATABASE_URL=postgres://… \
//!   cargo test -p ft-server --test spike_migrate_n_schemas -- --ignored --nocapture --test-threads=1
//! ```

use sqlx::postgres::PgPoolOptions;
use sqlx::{Executor, PgPool};
use std::time::Instant;

fn url() -> Option<String> {
    std::env::var("DATABASE_URL").ok()
}

fn how_many() -> usize {
    std::env::var("SPIKE_SCHEMAS").ok().and_then(|s| s.parse().ok()).unwrap_or(25)
}

/// A pool whose every connection lives in one tenant's schema — the shape
/// design S needs, and the same shape `Db::open_for_test` already uses.
async fn bound(url: &str, schema: String) -> PgPool {
    PgPoolOptions::new()
        .max_connections(1)
        .after_connect(move |conn, _| {
            let schema = schema.clone();
            Box::pin(async move {
                conn.execute(&*format!("CREATE SCHEMA IF NOT EXISTS {schema}")).await?;
                conn.execute(&*format!("SET search_path TO {schema}, public")).await?;
                Ok(())
            })
        })
        .connect(url)
        .await
        .unwrap()
}

const MIGRATIONS: sqlx::migrate::Migrator = sqlx::migrate!("../../migrations/server");

#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn migrating_n_schemas_from_cold() {
    let Some(url) = url() else { return };
    let n = how_many();
    let run = ulid::Ulid::new().to_string().to_lowercase();
    let names: Vec<String> = (0..n).map(|i| format!("mig_{run}_{i:04}")).collect();

    eprintln!("{} migrations, {n} schemas, one at a time, locking on (the default)", MIGRATIONS.iter().count());

    let started = Instant::now();
    let mut first = None;
    for (i, name) in names.iter().enumerate() {
        let t = Instant::now();
        let pool = bound(&url, name.clone()).await;
        MIGRATIONS.run(&pool).await.unwrap();
        pool.close().await;
        if i == 0 {
            first = Some(t.elapsed());
        }
    }
    let cold = started.elapsed();

    // The common case on redeploy: every schema is already current, so each
    // one is a lock, a read of `_sqlx_migrations`, and an unlock.
    let started = Instant::now();
    for name in &names {
        let pool = bound(&url, name.clone()).await;
        MIGRATIONS.run(&pool).await.unwrap();
        pool.close().await;
    }
    let warm = started.elapsed();

    // Clean up.
    let admin = PgPoolOptions::new().max_connections(1).connect(&url).await.unwrap();
    for name in &names {
        admin.execute(&*format!("DROP SCHEMA IF EXISTS {name} CASCADE")).await.unwrap();
    }

    let per_cold = cold.as_secs_f64() / n as f64;
    let per_warm = warm.as_secs_f64() / n as f64;
    eprintln!("  first schema (cold)        : {:?}", first.unwrap());
    eprintln!("  {n} schemas, all new        : {cold:?}  ({per_cold:.3}s each)");
    eprintln!("  {n} schemas, already current: {warm:?}  ({per_warm:.3}s each)");
    eprintln!("  => extrapolated to 300 tenants: {:.1}s cold, {:.1}s on a no-op redeploy",
              per_cold * 300.0, per_warm * 300.0);
    eprintln!("  => extrapolated to 1000 tenants: {:.1}s cold, {:.1}s on a no-op redeploy",
              per_cold * 1000.0, per_warm * 1000.0);
}

/// **The migrator's lock is per *database*, not per schema.** sqlx takes
/// `pg_advisory_lock(crc(current_database()))` around every run, so N schemas
/// cannot be migrated in parallel with the default migrator however many
/// tasks you start — they queue behind each other.
///
/// Turning locking off lets them run in parallel, and then the per-schema
/// lock is yours to take. `db.rs` already has that pattern for the scheduler:
/// `pg_try_advisory_lock(hashtext(current_schema() || …))`.
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn locking_off_lets_schemas_migrate_in_parallel() {
    let Some(url) = url() else { return };
    let n = how_many();
    let run = ulid::Ulid::new().to_string().to_lowercase();
    let names: Vec<String> = (0..n).map(|i| format!("par_{run}_{i:04}")).collect();

    let started = Instant::now();
    let mut tasks = Vec::new();
    for name in names.clone() {
        let url = url.clone();
        tasks.push(tokio::spawn(async move {
            // `Migrator` is not `Clone`, so each task builds its own from the
            // same const and turns the database-wide lock off.
            let mut m = MIGRATIONS;
            m.set_locking(false);
            let pool = bound(&url, name).await;
            m.run(&pool).await.unwrap();
            pool.close().await;
        }));
    }
    for t in tasks {
        t.await.unwrap();
    }
    let parallel = started.elapsed();

    let admin = PgPoolOptions::new().max_connections(1).connect(&url).await.unwrap();
    for name in &names {
        admin.execute(&*format!("DROP SCHEMA IF EXISTS {name} CASCADE")).await.unwrap();
    }

    eprintln!("  {n} schemas in parallel, locking off: {parallel:?} ({:.3}s each)",
              parallel.as_secs_f64() / n as f64);
    eprintln!("  => extrapolated to 300 tenants: {:.1}s", parallel.as_secs_f64() / n as f64 * 300.0);
}

/// **What a half-finished migration leaves behind.** One schema's migration
/// fails; the others have already moved on. There is no transaction across
/// schemas and there cannot be one, so the database holds two versions at
/// once and the code has to run against both.
#[tokio::test]
#[ignore = "needs DATABASE_URL"]
async fn a_schema_that_fails_halfway_leaves_the_estate_split() {
    let Some(url) = url() else { return };
    let run = ulid::Ulid::new().to_string().to_lowercase();
    let good = format!("split_{run}_good");
    let bad = format!("split_{run}_bad");

    // Both schemas current.
    for name in [&good, &bad] {
        let pool = bound(&url, name.clone()).await;
        MIGRATIONS.run(&pool).await.unwrap();
        pool.close().await;
    }

    // The next migration adds a column — and in one schema something is
    // already in the way, which is exactly how a real one fails: a constraint
    // that one tenant's data violates.
    let p_bad = bound(&url, bad.clone()).await;
    p_bad.execute("ALTER TABLE hosts ADD COLUMN region text").await.unwrap();

    let p_good = bound(&url, good.clone()).await;
    p_good.execute("ALTER TABLE hosts ADD COLUMN region text").await.unwrap();
    p_good.execute("ALTER TABLE hosts ADD COLUMN tier text").await.unwrap();

    // The "new migration" re-run against the one that was already changed.
    let failed = p_bad.execute("ALTER TABLE hosts ADD COLUMN region text").await;
    assert!(failed.is_err(), "the second schema's migration should fail");

    let good_cols: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM information_schema.columns
          WHERE table_schema = $1 AND table_name = 'hosts' AND column_name IN ('region','tier')",
    )
    .bind(&good)
    .fetch_one(&p_good)
    .await
    .unwrap();
    let bad_cols: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM information_schema.columns
          WHERE table_schema = $1 AND table_name = 'hosts' AND column_name IN ('region','tier')",
    )
    .bind(&bad)
    .fetch_one(&p_good)
    .await
    .unwrap();

    let admin = PgPoolOptions::new().max_connections(1).connect(&url).await.unwrap();
    p_good.close().await;
    p_bad.close().await;
    for name in [&good, &bad] {
        admin.execute(&*format!("DROP SCHEMA IF EXISTS {name} CASCADE")).await.unwrap();
    }

    assert_eq!(good_cols, 2);
    assert_eq!(bad_cols, 1);
    eprintln!(
        "SPLIT ESTATE: {good} has {good_cols} of the new columns, {bad} has {bad_cols}. \
         One process, one binary, two schema versions, and no transaction that spans them."
    );
}
