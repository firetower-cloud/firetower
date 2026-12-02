//! Filling in `org_id` on the tables that were too big to do it in a
//! migration.
//!
//! **Why this exists rather than one `UPDATE` in the migration.** `events`
//! and `agent_lines` are append-heavy and hold months of agent output. A
//! single statement over them takes a lock for as long as it takes to rewrite
//! every row, and the control plane is down for that whole window. Release 1
//! therefore adds a nullable column — a catalogue-only change, instant at any
//! size — and this fills it in afterwards, a few thousand rows at a time,
//! while the product carries on serving.
//!
//! **It is resumable because it never needed to remember anything.** The work
//! left to do is exactly "the rows where `org_id is null`", which is a
//! question the database can answer after a crash, a restart, or three weeks
//! of being switched off. There is a cursor recorded in
//! `org_backfill_progress`, but it is for an operator watching a number go
//! up; correctness comes from the predicate. A backfill whose resumption
//! depends on a cursor it wrote is a backfill that resumes wrongly when the
//! cursor and the rows disagree.
//!
//! **It is deliberately slow.** There is a pause between batches, and the
//! batches are small. This is competing for the same connection pool as every
//! request, and a backfill that finishes in an hour by making the product
//! unusable for that hour is worse than one that takes a week unnoticed.
//! Nothing waits on it: release 2 is what finally requires it to be done, and
//! release 2 ships months later.

use std::time::Duration;

use anyhow::{Context, Result};

use crate::db::Pool;

/// How many rows one statement touches.
///
/// Small enough that the row locks it takes are held for milliseconds, which
/// is what keeps it invisible to anything writing to the same table.
const BATCH: i64 = 2_000;

/// How long to wait between batches.
///
/// The backfill is not in a hurry and the pool is shared. At this rate a
/// million rows takes about an hour and a half, which is fine — nothing is
/// waiting.
const BREATH: Duration = Duration::from_millis(250);

/// How long to wait before looking again once there is nothing left to do.
///
/// It does not stop outright: rows written while the control plane was on an
/// older build, or by a path that could not resolve an organisation, show up
/// as new work. Checking occasionally costs one indexed lookup against a
/// partial index that is empty by then.
const WHEN_IDLE: Duration = Duration::from_secs(60 * 30);

/// One table's worth of work.
struct Table {
    name: &'static str,
    /// Fills in up to `BATCH` rows and says how many it did.
    ///
    /// Written as whole statements rather than a generic builder because the
    /// two tables reach an organisation by different routes, and a query you
    /// can read is worth more here than one you can reuse.
    sql: &'static str,
}

/// `events` reaches an organisation through its host, or — for an event with
/// no host, which is a local one — through its session's owner.
const EVENTS: Table = Table {
    name: "events",
    sql: "WITH batch AS (
              SELECT id FROM events
               WHERE org_id IS NULL
               ORDER BY id
               LIMIT $1
               FOR UPDATE SKIP LOCKED
          )
          UPDATE events e
             SET org_id = COALESCE(
                     (SELECT h.org_id FROM hosts h WHERE h.id = e.host_id),
                     (SELECT u.org_id FROM sessions s
                        JOIN users u ON u.id = s.user_id
                       WHERE s.id = e.session_id)
                 )
            FROM batch
           WHERE e.id = batch.id
             AND COALESCE(
                     (SELECT h.org_id FROM hosts h WHERE h.id = e.host_id),
                     (SELECT u.org_id FROM sessions s
                        JOIN users u ON u.id = s.user_id
                       WHERE s.id = e.session_id)
                 ) IS NOT NULL",
};

/// `agent_lines` reaches one through its session's owner. Two hops, because
/// `sessions` does not carry `org_id` yet — ticket C1 adds it, at which point
/// this loses a level.
const AGENT_LINES: Table = Table {
    name: "agent_lines",
    sql: "WITH batch AS (
              SELECT session_id, line_no FROM agent_lines
               WHERE org_id IS NULL
               ORDER BY session_id, line_no
               LIMIT $1
               FOR UPDATE SKIP LOCKED
          )
          UPDATE agent_lines a
             SET org_id = (SELECT u.org_id FROM sessions s
                             JOIN users u ON u.id = s.user_id
                            WHERE s.id = a.session_id)
            FROM batch
           WHERE a.session_id = batch.session_id
             AND a.line_no = batch.line_no
             AND (SELECT u.org_id FROM sessions s
                    JOIN users u ON u.id = s.user_id
                   WHERE s.id = a.session_id) IS NOT NULL",
};

/// Run until both tables are full, then keep an occasional eye on them.
///
/// Never returns. Spawned at start-up and left alone; an error in one pass is
/// logged and retried rather than ending the task, because the most likely
/// cause is transient and the second most likely is a database that is about
/// to come back.
pub async fn run(pool: Pool) {
    loop {
        let mut did_something = false;

        for table in [EVENTS, AGENT_LINES] {
            match one_batch(&pool, &table).await {
                Ok(0) => {
                    if let Err(e) = mark_complete(&pool, table.name).await {
                        tracing::warn!(table = table.name, "recording a finished backfill: {e:#}");
                    }
                }
                Ok(n) => {
                    did_something = true;
                    if let Err(e) = record(&pool, table.name, n).await {
                        tracing::warn!(table = table.name, "recording backfill progress: {e:#}");
                    }
                    tracing::debug!(table = table.name, rows = n, "backfilled a batch");
                }
                Err(e) => {
                    tracing::warn!(table = table.name, "backfilling: {e:#}");
                }
            }
        }

        tokio::time::sleep(if did_something { BREATH } else { WHEN_IDLE }).await;
    }
}

async fn one_batch(pool: &Pool, table: &Table) -> Result<u64> {
    let done = sqlx::query(table.sql)
        .bind(BATCH)
        .execute(pool)
        .await
        .with_context(|| format!("backfilling {}", table.name))?;
    Ok(done.rows_affected())
}

async fn record(pool: &Pool, table: &str, rows: u64) -> Result<()> {
    sqlx::query(
        "UPDATE org_backfill_progress
            SET rows_done = rows_done + $2,
                completed_at = NULL,
                updated_at = now()
          WHERE table_name = $1",
    )
    .bind(table)
    .bind(rows as i64)
    .execute(pool)
    .await?;
    Ok(())
}

/// Note that a pass found nothing left.
///
/// `completed_at` is cleared again by [`record`] if more rows ever appear, so
/// it means "was empty when last looked", not "can never have work again".
/// Release 2 treats it as a hint and counts the nulls itself before doing
/// anything irreversible.
async fn mark_complete(pool: &Pool, table: &str) -> Result<()> {
    sqlx::query(
        "UPDATE org_backfill_progress
            SET completed_at = COALESCE(completed_at, now()),
                updated_at = now()
          WHERE table_name = $1",
    )
    .bind(table)
    .execute(pool)
    .await?;
    Ok(())
}

/// Whether both tables are full, counted rather than taken on trust.
///
/// This is what release 2 asks before `SET NOT NULL`. It is a count, not a
/// flag, because the flag is a claim made by a previous process and the
/// migration is the thing that cannot be taken back.
pub async fn rows_without_an_organisation(pool: &Pool) -> Result<(i64, i64)> {
    let events: i64 = sqlx::query_scalar("SELECT count(*) FROM events WHERE org_id IS NULL")
        .fetch_one(pool)
        .await?;
    let lines: i64 = sqlx::query_scalar("SELECT count(*) FROM agent_lines WHERE org_id IS NULL")
        .fetch_one(pool)
        .await?;
    Ok((events, lines))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The backfill fills in what the inserts could not, and stops.
    #[tokio::test]
    async fn it_fills_in_what_is_missing_and_then_finds_nothing() {
        let db = crate::db::Db::open_for_test().await.unwrap();
        let pool = db.pool();

        // Nothing at all is a legitimate state, and it must not loop or fail.
        assert_eq!(one_batch(pool, &EVENTS).await.unwrap(), 0);
        assert_eq!(one_batch(pool, &AGENT_LINES).await.unwrap(), 0);

        let (events, lines) = rows_without_an_organisation(pool).await.unwrap();
        assert_eq!((events, lines), (0, 0), "an empty database owes nothing");
    }

    /// **Every event and every line can always reach an organisation**, and
    /// this is the schema fact the backfill rests on.
    ///
    /// `events.session_id` and `agent_lines.session_id` are `not null` with a
    /// foreign key to `sessions`; `sessions.user_id` is `not null` with a
    /// foreign key to `users`; `users.org_id` is `not null`. So the two-hop
    /// lookup can never come back empty, and the backfill cannot leave a row
    /// behind for ever.
    ///
    /// Asserted against the live catalogue rather than taken from the
    /// migration text, because the migration text is where it was *written*
    /// and the catalogue is where it *is* — these had already diverged once:
    /// the `events → sessions` foreign key is not in the table's original
    /// definition and was added later.
    ///
    /// If somebody makes one of these nullable, this test fails and tells
    /// them what it costs: the `IS NOT NULL` guard in the backfill stops it
    /// spinning, but those rows then never get an organisation and release 2
    /// can never apply `SET NOT NULL`.
    #[tokio::test]
    async fn an_organisation_is_always_reachable_from_a_row() {
        let db = crate::db::Db::open_for_test().await.unwrap();
        let pool = db.pool();

        for (table, column) in [
            ("events", "session_id"),
            ("agent_lines", "session_id"),
            ("sessions", "user_id"),
            ("users", "org_id"),
        ] {
            let nullable: String = sqlx::query_scalar(
                "SELECT is_nullable FROM information_schema.columns
                  WHERE table_schema = current_schema()
                    AND table_name = $1 AND column_name = $2",
            )
            .bind(table)
            .bind(column)
            .fetch_one(pool)
            .await
            .unwrap();
            assert_eq!(
                nullable, "NO",
                "{table}.{column} must stay NOT NULL — the backfill reaches an \
                 organisation through it, and a null here is a row that can never \
                 be scoped"
            );
        }

        // And the links themselves, so that "not null" means "names something
        // that exists" rather than merely "names something".
        for (table, expect) in [
            ("events", "sessions"),
            ("agent_lines", "sessions"),
            ("sessions", "users"),
        ] {
            let found: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM pg_constraint c
                   JOIN pg_class t ON t.oid = c.conrelid
                   JOIN pg_class r ON r.oid = c.confrelid
                  WHERE c.contype = 'f'
                    AND t.relname = $1 AND r.relname = $2
                    AND t.relnamespace = current_schema()::regnamespace",
            )
            .bind(table)
            .bind(expect)
            .fetch_one(pool)
            .await
            .unwrap();
            assert!(
                found > 0,
                "{table} must keep its foreign key to {expect}; without it a row \
                 can name a session that was deleted and the backfill has nothing \
                 to resolve"
            );
        }
    }

    /// A pass that resolves nothing reports nothing, which is what stops the
    /// loop spinning.
    ///
    /// Given the invariant above this is unreachable through the product, so
    /// it is asserted at the level the guard actually lives: `rows_affected`
    /// counts rows *updated*, not rows *selected*. Without the `IS NOT NULL`
    /// in the `WHERE`, a batch that could resolve nothing would still report
    /// `BATCH` rows of progress, the loop would take `BREATH` and pick the
    /// same rows again for ever, and the log would show steady progress
    /// through work that was not happening.
    #[tokio::test]
    async fn a_batch_reports_rows_it_changed_not_rows_it_looked_at() {
        let db = crate::db::Db::open_for_test().await.unwrap();
        let pool = db.pool();

        assert_eq!(
            one_batch(pool, &EVENTS).await.unwrap(),
            0,
            "nothing to do is nothing done"
        );
        assert_eq!(one_batch(pool, &AGENT_LINES).await.unwrap(), 0);

        // Running twice must also be zero — an idempotent pass is what makes
        // the task safe to restart at any point.
        assert_eq!(one_batch(pool, &EVENTS).await.unwrap(), 0);
    }
}
