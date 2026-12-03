-- `events` and `agent_lines` require an organisation.
--
-- **Release 2 of two.** Release 1
-- (`20261202090000_high_volume_org_release_1.sql`) added the columns
-- nullable, which is a catalogue-only change and instant at any size, and
-- `crates/ft-server/src/backfill.rs` has been filling them in since, a few
-- thousand rows at a time, while the product carried on serving. This is the
-- half that finally requires the work to be done.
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
-- so the two-hop lookup below is total. That is asserted against the live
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
-- statements below have little or nothing left to do. Nothing waits on it and
-- nothing is broken if it never ran at all.
-- ─────────────────────────────────────────────────────────────────────────

-- ── 1. the backfill, inline ─────────────────────────────────────────────
--
-- The same two expressions the product itself writes with (`Db::write_event`
-- and `Db::record_agent_line`), and the same two
-- `crates/ft-server/src/backfill.rs` uses. So a row filled in here and a row
-- filled in there cannot disagree about which organisation it is.
--
-- **`events` prefers its host and falls back to its session**, because
-- `events.host_id` has been nullable since
-- `20260918120000_local_events.sql`: a status change decided by the control
-- plane has no host and no place in any host's sequence. The second arm is
-- what makes the statement total, and on an installation that has raised a
-- single local event it is doing real work rather than sitting there as
-- defence.
--
-- `where org_id is null` is served by `events_unscoped` and
-- `agent_lines_unscoped`, the partial indexes release 1 created for exactly
-- this predicate, so neither statement scans a table to find its work.

update events e
   set org_id = coalesce(
           (select h.org_id from hosts h where h.id = e.host_id),
           (select u.org_id from sessions s
              join users u on u.id = s.user_id
             where s.id = e.session_id)
       )
 where e.org_id is null;

-- One hop, because `sessions.org_id` is `not null` from
-- `20261204120000_sessions_org.sql`, which ran before this and filled it in
-- with `from users u where u.id = s.user_id`. The same value as the two-hop
-- route above, arrived at the same way.
update agent_lines a
   set org_id = (select s.org_id from sessions s where s.id = a.session_id)
 where a.org_id is null;

-- ── 2. the count, which should now be unreachable ───────────────────────
--
-- Kept, and deliberately. The statements above are total given the four
-- `NOT NULL`s listed at the top, so this can no longer fire — **and a gate
-- that cannot fire is the right kind of gate.** If somebody relaxes one of
-- those links, this is what refuses the whole migration instead of applying
-- a constraint that breaks the installation it is applied to.
--
-- It is here rather than in Rust because in the same transaction as the
-- `ALTER` there is no instant between checking and acting in which a row
-- could arrive, and nothing that applies migrations can skip it: the control
-- plane at start-up, `sqlx migrate run` by hand, or an operator with psql.
-- `backfill::rows_without_an_organisation` asks the same two questions from
-- Rust, for an operator who wants to watch rather than to act.
--
-- `upgrade::release_2_still_refuses_a_row_that_can_reach_no_organisation`
-- takes the foreign key away and proves this still works, because a gate
-- nothing can trip is also a gate nothing tests.

do $$
declare
    unscoped_events bigint;
    unscoped_lines  bigint;
begin
    select count(*) into unscoped_events from events      where org_id is null;
    select count(*) into unscoped_lines  from agent_lines where org_id is null;

    if unscoped_events > 0 or unscoped_lines > 0 then
        raise exception using
            errcode = 'check_violation',
            message = format(
                '%s rows in events and %s in agent_lines cannot reach an organisation. '
                || 'Nothing was changed.',
                unscoped_events, unscoped_lines),
            hint = 'Every row reaches one through its session: session_id to '
                || 'sessions.user_id to users.org_id, all NOT NULL. One of those links '
                || 'is missing. Restore it and upgrade again.';
    end if;
end
$$;

-- ── 3. and then it is required ──────────────────────────────────────────
--
-- The scan `SET NOT NULL` does to prove there is nothing left is a read of a
-- table the two statements above have just been through, so its rows are
-- already in cache. On Postgres 12 and later a matching
-- `CHECK (org_id IS NOT NULL) NOT VALID`, validated, then `SET NOT NULL`,
-- would avoid even that; it is not used here because it is three statements
-- and two of them take their own locks, which is more moving parts than one
-- scan.

alter table events      alter column org_id set not null;
alter table agent_lines alter column org_id set not null;

-- The two partial indexes release 1 created to make `where org_id is null`
-- cheap, including for the backfill above. Their predicate can no longer
-- match anything, so they are dead weight on every insert into the two
-- highest-volume tables in the schema.
--
-- `if exists` because this migration has to be applicable from any state
-- release 1 could have left behind, including one where an operator dropped
-- them by hand after watching the backfill finish.
drop index if exists events_unscoped;
drop index if exists agent_lines_unscoped;

-- `events_by_org` and `agent_lines_by_org` stay. They are the indexes the
-- org-filtered reads actually use, and they were created in release 1 on
-- purpose so that this migration builds no index of its own.
--
-- `org_backfill_progress` stays too, rows and all. It is the record of what
-- happened and how long it took, it is two rows, and a table that is only
-- interesting in hindsight is not worth a `drop table` in a migration that is
-- already doing something irreversible.
