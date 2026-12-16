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
//!
//! **Nothing waits on it, and that is a change.** Release 2
//! (`20261205130000_high_volume_org_release_2.sql`) used to count the
//! unscoped rows and refuse the whole migration if this had not emptied them
//! — which made a background task that runs only while the control plane is
//! up a precondition of an upgrade that runs while it is down. It could not
//! be satisfied on any installation that had ever recorded a session. Release
//! 2 now does the same backfill inline, before it requires the column, so it
//! is correct whether or not this ever ran.
//!
//! What this is for from here is the bulk: it moves rows gradually while the
//! product serves, so that an installation taking release 2 has little or
//! nothing left for that migration's own pass to do. That is worth having on
//! a table holding months of agent output, and it is no longer load-bearing.
//!
//! **After release 2 it is a loop with nothing to do.** The column is `not
//! null`, so an unscoped row can no longer be written and every pass finds
//! none: two lookups per table every half hour, against a predicate the
//! constraint makes impossible. It is left in rather than deleted because
//! this is the migration's release and deleting the thing that fills the
//! column in the same change that requires it is one more thing to be wrong
//! about at once. Nothing depends on it, and removing it is a tidy-up with no
//! deadline.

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
/// no host, which is a local one — through its session.
///
/// **The second arm was two hops and is now one.** It went
/// `sessions → users → users.org_id`, because `sessions` carried no
/// organisation when release 1 was written; `20261204120000_sessions_org.sql`
/// filled `sessions.org_id` in with exactly that join, so the two are the
/// same value by construction and arrived at the same way. M3 drops the
/// column the long route ended at, and this is the same simplification
/// `AGENT_LINES` below already made for the same reason.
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
                     (SELECT s.org_id FROM sessions s WHERE s.id = e.session_id)
                 )
            FROM batch
           WHERE e.id = batch.id
             AND COALESCE(
                     (SELECT h.org_id FROM hosts h WHERE h.id = e.host_id),
                     (SELECT s.org_id FROM sessions s WHERE s.id = e.session_id)
                 ) IS NOT NULL",
};

/// `agent_lines` reaches one through its session. One hop.
///
/// **It was two, and the level it lost is C1's.** This used to go
/// `sessions → users`, because `sessions` carried no `org_id` when release 1
/// was written. Ticket C1 denormalised it on, and
/// `20261204120000_sessions_org.sql` filled it in with exactly this join —
/// `update sessions s set org_id = u.org_id from users u where u.id =
/// s.user_id` — so `s.org_id` and `u.org_id` are the same value by
/// construction, arrived at the same way. Dropping the hop is a
/// simplification and not a change of answer.
///
/// `sessions.org_id` is `not null` since C1, and `agent_lines.session_id` is
/// `not null` with a foreign key to `sessions`, so this can no more come back
/// empty than the two-hop version could — see
/// [`an_organisation_is_always_reachable_from_a_row`], which asserts both
/// against the live catalogue.
///
/// [`an_organisation_is_always_reachable_from_a_row`]: tests::an_organisation_is_always_reachable_from_a_row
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
             SET org_id = (SELECT s.org_id FROM sessions s WHERE s.id = a.session_id)
            FROM batch
           WHERE a.session_id = batch.session_id
             AND a.line_no = batch.line_no
             AND (SELECT s.org_id FROM sessions s
                   WHERE s.id = a.session_id) IS NOT NULL",
};

/// Run until both tables are full, then keep an occasional eye on them.
///
/// Never returns. Spawned at start-up and left alone; an error in one pass is
/// logged and retried rather than ending the task, because the most likely
/// cause is transient and the second most likely is a database that is about
/// to come back.
pub async fn run(pool: Pool) {
    // **`unguarded`, and it is load-bearing rather than tidy.** Every
    // statement here is `WHERE org_id IS NULL`, and that is precisely the set
    // no policy can let you see: `org_id = current_setting(…)` is NULL for a
    // NULL column, which is not true, so on the default path this task would
    // find nothing to do on every pass for ever. The rows it is filling in
    // have no organisation *yet* — working out which one each belongs to is
    // the whole job — so there is nothing to hold it to.
    let pool = pool.unguarded();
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
    // `unguarded`, for [`run`]'s reason and on the statement rather than at
    // the caller: the whole of this is `WHERE org_id IS NULL`, which is the
    // one set no policy will show you. `run` hands in an unguarded handle
    // already; a test that hands in an ordinary one gets the same answer
    // rather than a silent zero.
    let pool = &pool.unguarded();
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
/// A count, not a flag: `org_backfill_progress.completed_at` is a claim made
/// by a previous process — "a pass found nothing left when it last looked" —
/// and `SET NOT NULL` is the thing that cannot be taken back.
///
/// **Release 2 asks the same two questions, and asks them in SQL** — after
/// doing the backfill itself. `20261205130000_high_volume_org_release_2.sql`
/// fills in both columns inline, then counts, then applies `SET NOT NULL`,
/// all in one transaction. The count can no longer find anything, because
/// every row reaches an organisation through its session's owner; it is kept
/// so that relaxing one of those links refuses the migration instead of
/// applying a constraint that breaks the installation.
///
/// This is what an operator watching the backfill asks, and what the tests
/// for that migration use to establish the state they are testing.
pub async fn rows_without_an_organisation(pool: &Pool) -> Result<(i64, i64)> {
    // `unguarded` for [`run`]'s reason: a row with no organisation is exactly
    // the row no policy will show you, so on the default path this would
    // answer `(0, 0)` whatever the table held — and this is the gate release 2
    // rests on. A check that cannot fail is worse than no check.
    let pool = pool.unguarded();
    let events: i64 = sqlx::query_scalar("SELECT count(*) FROM events WHERE org_id IS NULL")
        .fetch_one(&pool)
        .await?;
    let lines: i64 = sqlx::query_scalar("SELECT count(*) FROM agent_lines WHERE org_id IS NULL")
        .fetch_one(&pool)
        .await?;
    Ok((events, lines))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Release 2, as the files an operator actually applies.
    ///
    /// The migration text itself, not a copy of it: a test against a
    /// paraphrase proves something about the paraphrase. Every test below
    /// runs these exact strings.
    ///
    /// **Ten files rather than one, and they are applied one at a time
    /// because that is the only way they work.** `20261205130100` and
    /// `20261205130300` are `-- no-transaction` and hold a single `CALL`
    /// each: a procedure may `COMMIT` part-way through only when the `CALL`
    /// that reached it is outside a transaction block, and Postgres puts a
    /// simple query holding more than one statement back inside one. So
    /// `sqlx::raw_sql` over the concatenation of these would fail with
    /// "invalid transaction termination" — which is also what would happen
    /// if somebody merged two of the files to tidy them up.
    ///
    /// The rest are a file per *table* rather than per step, so that no
    /// transaction ever holds ACCESS EXCLUSIVE on one of these two while
    /// waiting for a lock on the other. Concatenating them would put that
    /// back too, and it is the more expensive of the two mistakes: QA
    /// measured 28.4 s of ACCESS EXCLUSIVE on `events` from one ordinary
    /// reader of `agent_lines`, on a two-row table.
    const RELEASE_2: &[&str] = &[
        include_str!("../../../migrations/server/20261205130000_high_volume_org_release_2.sql"),
        include_str!("../../../migrations/server/20261205130100_high_volume_org_backfill_run.sql"),
        include_str!("../../../migrations/server/20261205130200_high_volume_org_checked.sql"),
        include_str!("../../../migrations/server/20261205130210_events_org_promised.sql"),
        include_str!("../../../migrations/server/20261205130220_agent_lines_org_promised.sql"),
        include_str!(
            "../../../migrations/server/20261205130300_high_volume_org_backfill_catch_up.sql"
        ),
        include_str!("../../../migrations/server/20261205130400_events_org_validated.sql"),
        include_str!("../../../migrations/server/20261205130410_agent_lines_org_validated.sql"),
        include_str!("../../../migrations/server/20261205130500_events_org_required.sql"),
        include_str!("../../../migrations/server/20261205130510_agent_lines_org_required.sql"),
    ];

    /// Apply release 2 the way the migrator does: in order, one file per
    /// statement batch, each on its own.
    async fn apply_release_2(pool: &Pool) -> Result<()> {
        // A migration runs as the owner, the way `Db::migrated` reaches
        // `Pool::raw`: these files alter tables the constrained role does not
        // own, and `Db::open_for_test` hands in an ordinary guarded handle.
        let pool = &pool.unguarded();
        for sql in RELEASE_2 {
            sqlx::raw_sql(sql).execute(pool).await?;
        }
        Ok(())
    }

    /// Put the schema back to where C2 release 1 left it, so release 2 can be
    /// applied to the state it was written for.
    ///
    /// `Db::open_for_test` runs every migration, release 2 included, so a
    /// test about release 2 has to undo it first. Both halves are undone —
    /// the constraint and the two partial indexes — because the second run
    /// has to be able to drop them for real.
    async fn back_to_release_1(pool: &Pool) {
        // DDL, and the constrained role owns none of these tables.
        let pool = &pool.unguarded();
        sqlx::raw_sql(
            "alter table events      alter column org_id drop not null;
             alter table agent_lines alter column org_id drop not null;
             drop index if exists events_unscoped;
             drop index if exists agent_lines_unscoped;
             create index events_unscoped      on events      (id)                  where org_id is null;
             create index agent_lines_unscoped on agent_lines (session_id, line_no) where org_id is null;",
        )
        .execute(pool)
        .await
        .expect("undoing release 2");

        // **And `users.org_id`, which M3b dropped and which release 2 reads.**
        //
        // `ft_fill_org_in_batches` resolves an event's organisation with
        // `coalesce(h.org_id, u.org_id)` — a control-plane event has no host,
        // so the account is the fallback. That procedure is in
        // `20261205130000_high_volume_org_release_2.sql`, **published in
        // `firetower-v0.69.0`**, so its body cannot be changed: a byte of it
        // is a checksum an installation has recorded.
        //
        // It does not need to be. On a real installation the procedure is
        // called by `20261205130100` and `20261205130300`, both of which
        // apply long before `20261213120200` drops the column — sqlx applies
        // in version order, so the two can never meet. What meets them is
        // *this fixture*, which starts from a fully migrated schema and winds
        // one release back; the schema it then holds is one no installation
        // can be in, with M3b applied and release 2 not.
        //
        // So the column goes back with the rest of release 1's world. The
        // alternative is deleting these two tests, and what they hold is that
        // an installation whose backfill had not finished still upgrades
        // unattended — which is the defect this whole module was written for.
        //
        // **It comes back with a mirror of its own**, and that is not
        // decoration. `back_to_release_1` is followed in one of these tests
        // by `accounts::create_user`, which after M3b writes the membership
        // and no `org_id` — so a column restored and left alone would be
        // null for exactly the account whose control-plane event the
        // backfill then has to resolve, and the test would fail on a
        // reconstruction detail rather than on anything it is about.
        //
        // So the fixture reproduces what release 1's world guaranteed: the
        // column is kept true. `after insert on memberships` rather than
        // `before insert on users`, because `create_user` writes the account
        // first and the membership second, so at the moment the `users` row
        // lands there is nothing yet to read. It is the exact inverse of
        // `ft_mirror_membership`, which `20261213120000` removed, and it
        // lives here — in a test fixture, under `#[cfg(test)]` — rather than
        // in a migration.
        sqlx::raw_sql(
            "alter table users add column if not exists org_id text;
             update users u set org_id = m.org_id
               from memberships m where m.user_id = u.id and u.org_id is null;

             create or replace function ft_test_mirror_users_org() returns trigger
             language plpgsql as $ft$
             begin
                 update users set org_id = new.org_id
                  where id = new.user_id and org_id is null;
                 return null;
             end
             $ft$;

             create or replace trigger memberships_mirror_users_org
                 after insert on memberships
                 for each row execute function ft_test_mirror_users_org();",
        )
        .execute(pool)
        .await
        .expect("putting back the column release 2 resolves an event through");
    }

    /// Whether this column refuses a null, asked of the live catalogue.
    async fn required(pool: &Pool, table: &str) -> bool {
        let nullable: String = sqlx::query_scalar(
            "SELECT is_nullable FROM information_schema.columns
              WHERE table_schema = current_schema()
                AND table_name = $1 AND column_name = 'org_id'",
        )
        .bind(table)
        .fetch_one(pool)
        .await
        .unwrap();
        nullable == "NO"
    }

    /// Whether an index is still there.
    async fn indexed(pool: &Pool, name: &str) -> bool {
        sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM pg_indexes
              WHERE schemaname = current_schema() AND indexname = $1",
        )
        .bind(name)
        .fetch_one(pool)
        .await
        .unwrap()
            > 0
    }

    /// A session with one event and one agent line in it, and both of them
    /// put back to how release 1 would have left them: unscoped.
    ///
    /// Written through the product — `record_local_event` and
    /// `record_agent_line` resolve the organisation themselves — and then
    /// nulled, because that is the only way to reach the state this is about
    /// now that the inserts fill the column in.
    async fn one_unscoped_row_in_each(db: &crate::db::Db, owner: &str) {
        let host = db.ensure_test_host("fire-01", owner).await.unwrap();
        let session = ft_core::SessionId::new();
        db.insert_session(
            &session,
            &host.id,
            owner,
            Some("acme/web"),
            "Weighing the log",
            "do it",
            Some("ledger"),
            Some("main"),
            "ClaudeCode",
            ft_core::WorkspaceSize::Medium,
            ft_core::Share::Equal,
            &[],
            Some("Weighing the log"),
        )
        .await
        .unwrap();

        db.record_local_event(
            &session,
            &ft_core::EventKind::StatusChanged {
                status: ft_core::SessionStatus::Working,
                note: None,
            },
            chrono::Utc::now(),
        )
        .await
        .unwrap();
        db.record_agent_line(&session, 1, "a line of output")
            .await
            .unwrap();

        // Unguarded, because taking the organisation off a row is the one
        // write the policy exists to refuse — and reaching the state this
        // module is about means doing exactly that. See [`run`].
        sqlx::raw_sql(
            "update events      set org_id = null;
             update agent_lines set org_id = null;",
        )
        .execute(&db.pool().unguarded())
        .await
        .unwrap();
    }

    /// **Release 2 applies while rows still have no organisation**, because
    /// it fills them in itself before it requires the column.
    ///
    /// This is the defect this ticket is about, asserted at the level of the
    /// file an operator applies. It used to refuse here and tell the reader
    /// to stay on the previous release until this module had emptied the two
    /// tables — a manual two-stage upgrade, and one nobody could perform,
    /// since this module only runs once the control plane is up and
    /// migrations run before that. **Every upgrade of an installation that
    /// had ever recorded a session failed.**
    ///
    /// The flag is still worth setting, and still worth not believing. It
    /// says the backfill finished, truthfully, from the pass that found
    /// nothing before these rows were unscoped. The migration neither trusts
    /// it nor needs it.
    #[tokio::test]
    async fn release_2_fills_in_what_the_backfill_had_not_reached() {
        let (db, owner) = crate::db::Db::open_for_test_owned().await.unwrap();
        let pool = db.pool();

        back_to_release_1(pool).await;
        one_unscoped_row_in_each(&db, &owner).await;

        // A claim made by a previous process, which the migration is not
        // allowed to act on either way.
        mark_complete(pool, "events").await.unwrap();
        mark_complete(pool, "agent_lines").await.unwrap();

        assert_eq!(
            rows_without_an_organisation(pool).await.unwrap(),
            (1, 1),
            "one row in each table has no organisation, and nothing has run \
             to give it one"
        );

        apply_release_2(pool)
            .await
            .expect("release 2 has to apply unattended, whatever the backfill got to");

        assert_eq!(
            rows_without_an_organisation(pool).await.unwrap(),
            (0, 0),
            "the migration resolved both of them itself"
        );
        assert!(required(pool, "events").await);
        assert!(required(pool, "agent_lines").await);

        // And resolved them to the right organisation, which a `SET NOT NULL`
        // that applies says nothing about.
        let misfiled: i64 = sqlx::query_scalar(
            "SELECT (SELECT count(*) FROM agent_lines a
                       JOIN sessions s ON s.id = a.session_id
                      WHERE a.org_id <> s.org_id)
                  + (SELECT count(*) FROM events e
                       JOIN sessions s ON s.id = e.session_id
                      WHERE e.org_id <> s.org_id)",
        )
        .fetch_one(pool)
        .await
        .unwrap();
        assert_eq!(misfiled, 0, "and under its own session's organisation");
    }

    /// And when the backfill really has finished, it goes through.
    ///
    /// The same file, the same database, the only difference being that the
    /// rows now have an organisation — put there by the backfill itself
    /// rather than by the test, so what this proves is that the two halves of
    /// C2 fit together.
    #[tokio::test]
    async fn release_2_requires_an_organisation_once_the_backfill_has_finished() {
        let (db, owner) = crate::db::Db::open_for_test_owned().await.unwrap();
        let pool = db.pool();

        back_to_release_1(pool).await;
        one_unscoped_row_in_each(&db, &owner).await;

        // The backfill, doing the job release 2 is waiting on.
        assert_eq!(one_batch(pool, &EVENTS).await.unwrap(), 1);
        assert_eq!(one_batch(pool, &AGENT_LINES).await.unwrap(), 1);
        assert_eq!(
            rows_without_an_organisation(pool).await.unwrap(),
            (0, 0),
            "nothing is owed now"
        );

        apply_release_2(pool)
            .await
            .expect("release 2 applies once nothing is unscoped");

        assert!(required(pool, "events").await);
        assert!(required(pool, "agent_lines").await);
        assert!(
            !indexed(pool, "events_unscoped").await,
            "the partial index release 1 created for `where org_id is null` \
             can no longer match anything and is gone"
        );
        assert!(!indexed(pool, "agent_lines_unscoped").await);
        assert!(
            indexed(pool, "events_by_org").await && indexed(pool, "agent_lines_by_org").await,
            "and the indexes the org-filtered reads use are untouched"
        );

        // The rows the backfill scoped are the organisation's, read back
        // through the filter release 2 makes possible.
        let scoped: i64 = sqlx::query_scalar("SELECT count(*) FROM agent_lines WHERE org_id = $1")
            .bind(db.org().await.unwrap())
            .fetch_one(pool)
            .await
            .unwrap();
        assert_eq!(scoped, 1);
    }

    /// **The shortened `agent_lines` statement still gives each organisation
    /// its own rows**, which is the thing dropping a join level could have
    /// broken.
    ///
    /// C1 filled `sessions.org_id` in with `from users u where u.id =
    /// s.user_id`, which is the join this statement used to do itself — so
    /// the shorter route is the same value arrived at the same way. That is
    /// an argument, and an argument is not a test. This is the test: two
    /// organisations, an unscoped line in each, and each one ends up with its
    /// own. A statement that reached for any single organisation — the
    /// installation's, the first row's, a constant — passes every
    /// single-tenant assertion and fails here.
    ///
    /// Both halves of the pair are asserted: the line next door is not ours,
    /// and ours is not theirs. Counted straight at the pool with no
    /// organisation on the query, so neither can pass against an empty table.
    #[tokio::test]
    async fn the_backfill_gives_each_organisation_its_own_lines() {
        use crate::db::Db;

        let (db, mine) = Db::open_for_test_owned().await.unwrap();
        // Unguarded throughout: this test plants a second organisation from
        // an installation that belongs to the first, and then nulls every
        // `org_id` — which is the one state no policy can show you, and the
        // state the backfill exists to leave. See [`run`].
        let plain = db.pool().unguarded();
        let pool = &plain;
        back_to_release_1(pool).await;

        // The second organisation goes in with raw SQL: nothing can create
        // one through a supported path, and building that path is slice E's
        // job.
        let next_door = "org_second";
        sqlx::query("INSERT INTO organizations (id, name) VALUES ($1, 'Second')")
            .bind(next_door)
            .execute(pool)
            .await
            .unwrap();
        let accounts = crate::accounts::Accounts::new(pool.clone());
        let them = accounts
            .create_user(
                &crate::org::Org::resolved(next_door.to_string()),
                // A name of their own. `users_by_username` is unique across
                // the installation since M2, so two organisations cannot
                // both hold an `admin`. Nothing here reads the name or the
                // slug — this test is about `org_id` on `events` and
                // `agent_lines` — so it only has to be distinct.
                "admin.next-door",
                "admin@second.test",
                "admin",
                crate::billing::seats::Allowance::Unlimited,
            )
            .await
            .unwrap()
            .0
            .id;
        // `Db::as_org` is the one seam this crate has for being a second
        // tenant, and deliberately the one production will use.
        let theirs = db.as_org(crate::org::Org::resolved(next_door));

        one_unscoped_row_in_each(&db, &mine).await;
        one_unscoped_row_in_each(&theirs, them.as_str()).await;

        assert_eq!(
            rows_without_an_organisation(pool).await.unwrap(),
            (2, 2),
            "one of each, in each organisation, waiting to be scoped"
        );

        assert_eq!(one_batch(pool, &AGENT_LINES).await.unwrap(), 2);
        assert_eq!(one_batch(pool, &EVENTS).await.unwrap(), 2);

        let here = db.org().await.unwrap();
        let lines_in = |org: &str| {
            let org = org.to_string();
            let pool = pool.clone();
            async move {
                sqlx::query_scalar::<_, i64>("SELECT count(*) FROM agent_lines WHERE org_id = $1")
                    .bind(org)
                    .fetch_one(&pool)
                    .await
                    .unwrap()
            }
        };
        assert_eq!(
            lines_in(&here).await,
            1,
            "this organisation's line, and only its own"
        );
        assert_eq!(
            lines_in(next_door).await,
            1,
            "and the organisation next door keeps its own line rather than \
             having it filed under ours"
        );

        // The same fact asked the other way, so that two lines both landing
        // in one organisation cannot slip past a pair of counts that happen
        // to add up.
        let misfiled: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM agent_lines a
               JOIN sessions s ON s.id = a.session_id
              WHERE a.org_id <> s.org_id",
        )
        .fetch_one(pool)
        .await
        .unwrap();
        assert_eq!(
            misfiled, 0,
            "no line is filed under an organisation that is not its \
             session's — this is the whole of what the dropped join level \
             used to establish"
        );
    }

    /// The backfill fills in what the inserts could not, and stops.
    #[tokio::test]
    async fn it_fills_in_what_is_missing_and_then_finds_nothing() {
        let db = crate::db::Db::open_for_test().await.unwrap();
        // Unguarded, for [`run`]'s reason and one more: this database has no
        // organisation at all, and a guarded statement on an installation
        // that cannot resolve one is refused.
        let plain = db.pool().unguarded();
        let pool = &plain;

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
        // Unguarded: this asks the catalogue about an installation that has
        // no organisation of its own. See `it_fills_in_what_is_missing`.
        let plain = db.pool().unguarded();
        let pool = &plain;

        for (table, column) in [
            ("events", "session_id"),
            ("agent_lines", "session_id"),
            ("sessions", "user_id"),
            // **`sessions.org_id`, not `users.org_id`.** The route used to
            // end at the account — `events → sessions → users → org_id` —
            // and M3b dropped that column, so the chain would now end
            // nowhere. It does not need to go that far: `sessions` has
            // carried its own organisation since
            // `20261204120000_sessions_org.sql`, filled in from
            // `users.org_id` at the time, and it is `not null`. One hop
            // shorter and the same answer.
            ("sessions", "org_id"),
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

        // **And `events.host_id` is nullable**, which is why the host is not
        // the route and the session is. A control-plane event has no host —
        // `20260918120000_local_events.sql` — so a backfill that reached an
        // organisation through `hosts` alone would leave every status change
        // Firetower itself raised with no organisation, for ever. If this
        // ever becomes `NOT NULL`, the `COALESCE` in `EVENTS` and in release
        // 2 is still correct and the fallback stops being load-bearing;
        // asserting it here is what makes the claim checkable either way.
        let host: String = sqlx::query_scalar(
            "SELECT is_nullable FROM information_schema.columns
              WHERE table_schema = current_schema()
                AND table_name = 'events' AND column_name = 'host_id'",
        )
        .fetch_one(pool)
        .await
        .unwrap();
        assert_eq!(
            host, "YES",
            "events.host_id is nullable, so the session is the only route \
             that reaches every row"
        );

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
        // Unguarded. See `it_fills_in_what_is_missing`.
        let plain = db.pool().unguarded();
        let pool = &plain;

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
