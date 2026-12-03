-- `events` and `agent_lines` require an organisation. **Release 2 of two**,
-- and this first file only writes down how the backfill is done;
-- `20261205130100_high_volume_org_backfill_run.sql` is what runs it.
--
-- Release 1 (`20261202090000_high_volume_org_release_1.sql`) added the
-- columns nullable, which is a catalogue-only change and instant at any
-- size, and `crates/ft-server/src/backfill.rs` has been filling them in
-- since, a few thousand rows at a time, while the product carried on
-- serving. This is the half that finally requires the work to be done.
--
-- ─────────────────────────────────────────────────────────────────────────
-- **A correction that belongs in release 1 and cannot be put there.**
--
-- `20261202090000_high_volume_org_release_1.sql` says, beside its four
-- `CREATE INDEX` statements, that `concurrently` is deliberately not used
-- because "these are being created on a column that is entirely null right
-- now, so there is nothing to scan and nothing to lock for any length of
-- time".
--
-- **Both halves of that are false.** Building a btree scans the whole heap
-- whatever the column holds — the values decide what goes in the index, not
-- whether it is read. `events_by_org` is not partial, so it indexes every
-- row. And the two partial indexes are predicated on `org_id is null`, which
-- at the moment they are created matches **100% of rows** rather than none
-- of them. What the file actually does is take ACCESS EXCLUSIVE on `events`
-- at its first `ALTER TABLE` and hold it, through all four builds, until it
-- commits — because a transaction does not give a lock back before then.
-- Measured at 5M rows per table: **19 s with both tables fully locked**, and
-- with no upper bound if anything is reading, since the builds also wait.
--
-- **Do not correct it in that file.** `20261202090000` shipped in
-- `firetower-v0.68.0` on 2026-12-02. sqlx records a SHA-384 of each
-- migration's bytes in `_sqlx_migrations` and refuses to start when a
-- recorded migration no longer hashes to what it did —
-- `migration 20261202090000 was previously applied but has been modified`.
-- **A comment is bytes.** Editing that paragraph, changing its wording, or
-- reflowing it stops the control plane of every installation that has taken
-- v0.68.0, and no retry recovers it; it has to be rolled back by hand. That
-- was tried on this branch and reverted.
--
-- The correction therefore lives here, where the same subject is being
-- discussed and the file has never shipped.
-- `upgrade::a_published_migration_is_never_edited` holds the three published
-- files to their v0.68.0 checksums so that this is caught by a test rather
-- than by somebody's upgrade.
--
-- What it costs to leave it: an installation applying release 1 for the
-- first time against populated tables takes that 19 s lock. Installations
-- already on v0.68.0 have paid it; a fresh install has no rows and pays
-- nothing. That is the whole of the price, and it is smaller than the one
-- for being wrong about who has the release.
-- ─────────────────────────────────────────────────────────────────────────
--
-- ─────────────────────────────────────────────────────────────────────────
-- **It finishes the job itself, and that is not an optimisation.**
--
-- This used to count the unscoped rows and refuse if there were any, telling
-- the operator to stay on the previous release until the background backfill
-- had emptied them. **That is a manual two-stage upgrade, and it cannot be
-- asked of anybody.** Firetower upgrades itself: an operator clicks upgrade,
-- the fleet stops for a `PROTOCOL_VERSION` bump, and the control plane
-- applies every outstanding migration before it answers anything. Nobody is
-- there to read a hint.
--
-- Worse, the refusal was not an edge case. The background backfill only runs
-- once the control plane is up, which is *after* migrations have run — so on
-- any installation that had ever recorded a session, release 1 added the
-- column, release 2 counted it a moment later, and the count was never zero.
-- Every upgrade with history behind it failed.
--
-- So the backfill happens here, inline, before the count.
--
-- **And it cannot leave anything behind.** Every row reaches an organisation:
--
--     events.session_id       NOT NULL, FK → sessions
--     agent_lines.session_id  NOT NULL, FK → sessions
--     sessions.user_id        NOT NULL, FK → users
--     users.org_id            NOT NULL
--
-- so the two-hop lookup below is total for every row that exists. That is
-- asserted against the live
-- catalogue rather than read off these files by
-- `backfill::tests::an_organisation_is_always_reachable_from_a_row`, which
-- matters: the `events → sessions` foreign key is not in that table's
-- original definition and was added by
-- `20260924120000_workspace_teardown.sql`, so the text and the catalogue have
-- already disagreed here once.
--
-- **The background backfill stays, and stops being load-bearing.** It becomes
-- what it should have been: the thing that does the bulk gradually while the
-- product serves, so that by the time an installation takes this release the
-- procedure below has little or nothing left to do. Nothing waits on it and
-- nothing is broken if it never ran at all.
-- ─────────────────────────────────────────────────────────────────────────
--
-- **Why a procedure, and why it commits.**
--
-- The statement this replaces was a single `UPDATE` over the whole table. It
-- had two costs and the second is the one that fails an upgrade outright:
--
--   * It ran two **correlated subqueries per row** — one of them joining
--     `sessions` to `users` — which is why it scaled worse than linearly.
--     The `UPDATE ... FROM` below resolves a whole batch with one pass of
--     joins instead.
--   * Every row it rewrote left a dead tuple that could not be vacuumed
--     until the statement committed, because nothing may reclaim a version
--     another transaction might still need. One transaction over the whole
--     table therefore holds **every** dead tuple live at once, which is what
--     more than doubled the on-disk size of both tables. An operator whose
--     disk cannot absorb that gets a failed upgrade and a half-migrated
--     database. Committing each batch is what lets autovacuum reclaim as it
--     goes, and is the whole reason for the `commit` below.
--
-- A procedure is the only way to commit part-way through: `COMMIT` is
-- allowed inside one when the `CALL` is itself outside a transaction block,
-- which is what the single-statement `-- no-transaction` file next door
-- arranges.
--
-- It is called **twice** — once in `20261205130100` for the bulk, and again
-- in `20261205130300` for whatever arrived while that was running — and
-- dropped in `20261205130510`. Calling it a second time is safe and usually
-- instant: the work it looks for is "rows with no organisation", which is a
-- question the database answers afresh each time, so a call with nothing to
-- do exits on its first lookup.
create or replace procedure ft_fill_org_in_batches()
language plpgsql
as $ft$
declare
    -- **Deliberately the same number as `BATCH` in
    -- `crates/ft-server/src/backfill.rs`**, not coincidentally the same.
    -- That task and this procedure do the same work to the same two tables
    -- by the same route; a batch size that was right for one and not for the
    -- other would be two answers to one question. Small enough that the row
    -- locks each batch takes are held for milliseconds, which is what keeps
    -- it invisible to anything else writing to these tables.
    batch constant bigint := 2000;

    -- **Cursors, and they are what makes this terminate.** The obvious loop
    -- — "while any row is still null, do another batch" — never ends if a
    -- row cannot be resolved at all, because that row is still null on the
    -- next pass and is picked again for ever. Walking the key instead means
    -- an unresolvable row is passed over once and left for the count in
    -- `20261205130200` to refuse. `events` is keyed by a bigserial `id` and
    -- `agent_lines` by `(session_id, line_no)`, hence the two shapes.
    events_from   bigint := 0;
    events_to     bigint;
    -- The empty string sorts before every session id there can be, so the
    -- first batch starts at the beginning of the table.
    lines_session text   := '';
    lines_line    bigint := 0;
    to_session    text;
    to_line       bigint;
    done          bigint;
begin
    -- ── events ──────────────────────────────────────────────────────────
    --
    -- **`events` prefers its host and falls back to its session**, because
    -- `events.host_id` has been nullable since
    -- `20260918120000_local_events.sql`: a status change decided by the
    -- control plane has no host and no place in any host's sequence. The
    -- second arm is what makes this total, and on an installation that has
    -- raised a single local event it is doing real work rather than sitting
    -- there as defence. It is the same expression `Db::write_event` and
    -- `backfill.rs` use, so a row filled in here and a row filled in there
    -- cannot disagree about which organisation it is.
    --
    -- `where org_id is null` is served by `events_unscoped`, the partial
    -- index release 1 created for exactly this predicate, and the
    -- `id > events_from` bound keeps each batch's lookup a range scan rather
    -- than a walk over everything already done.
    loop
        select max(b.id) into events_to
          from (select id from events
                 where org_id is null and id > events_from
                 order by id limit batch) b;
        exit when events_to is null;

        update events e
           set org_id = coalesce(h.org_id, u.org_id)
          from events src
          left join hosts    h on h.id = src.host_id
          left join sessions s on s.id = src.session_id
          left join users    u on u.id = s.user_id
         where src.id = e.id
           and e.id > events_from
           and e.id <= events_to
           and e.org_id is null
           and coalesce(h.org_id, u.org_id) is not null;

        get diagnostics done = row_count;
        update org_backfill_progress
           set rows_done = rows_done + done, cursor = events_to::text, updated_at = now()
         where table_name = 'events';

        events_from := events_to;
        commit;
    end loop;

    -- ── agent_lines ─────────────────────────────────────────────────────
    --
    -- One hop, because `sessions.org_id` is `not null` from
    -- `20261204120000_sessions_org.sql`, which ran before this and filled it
    -- in with `from users u where u.id = s.user_id`. The same value as the
    -- two-hop route above, arrived at the same way.
    --
    -- The join to `sessions` is what resolves the row, so a line whose
    -- session is somehow missing simply is not updated — the cursor steps
    -- over it rather than looping on it, and the count next door refuses.
    loop
        select b.session_id, b.line_no into to_session, to_line
          from (select session_id, line_no from agent_lines
                 where org_id is null
                   and (session_id, line_no) > (lines_session, lines_line)
                 order by session_id, line_no limit batch) b
         order by b.session_id desc, b.line_no desc
         limit 1;
        exit when to_session is null;

        update agent_lines a
           set org_id = s.org_id
          from sessions s
         where s.id = a.session_id
           and a.org_id is null
           and (a.session_id, a.line_no) >  (lines_session, lines_line)
           and (a.session_id, a.line_no) <= (to_session, to_line);

        get diagnostics done = row_count;
        update org_backfill_progress
           set rows_done = rows_done + done,
               cursor = to_session || ':' || to_line,
               updated_at = now()
         where table_name = 'agent_lines';

        lines_session := to_session;
        lines_line    := to_line;
        commit;
    end loop;
end
$ft$;
