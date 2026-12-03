-- `events` and `agent_lines` require an organisation.
--
-- **Release 2 of two.** Release 1
-- (`20261202090000_high_volume_org_release_1.sql`) added the columns
-- nullable, which is a catalogue-only change and instant at any size, and
-- `crates/ft-server/src/backfill.rs` has been filling them in since — a few
-- thousand rows at a time, with a pause between batches, while the product
-- carried on serving. This is the half that finally requires the work to be
-- done.
--
-- **The gate is a count, not the flag.** `org_backfill_progress.completed_at`
-- is a *claim made by a previous process*: it means "a pass found nothing
-- left when it last looked", it is cleared again if more rows appear, and it
-- was written by a build that may not be this one. `SET NOT NULL` is the
-- thing that cannot be taken back. So the two counts are taken here, now, and
-- a single unscoped row refuses the whole migration by name and number.
--
-- `backfill::rows_without_an_organisation` asks the same two questions from
-- Rust and is what the tests for this use. The gate lives *here* rather than
-- there for one reason: in the same statement as the `ALTER`, there is no
-- instant between checking and acting in which a row could arrive, and
-- nothing that applies migrations can skip it — the control plane at
-- start-up, `sqlx migrate run` by hand, or an operator with psql.
--
-- **Safe to run weeks later, or after several version jumps**, which is the
-- whole point of counting. An installation that was switched off for a month,
-- or that upgraded through four releases at once, reaches this with whatever
-- state its backfill actually got to — and the answer is the same: if there
-- is anything left, refuse and say how much.
--
-- **If it refuses, nothing is wrong.** The backfill is deliberately slow and
-- nothing waits on it. Stay on the previous release, leave the control plane
-- running, and apply this again when the count reaches zero.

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
                'the organisation backfill has not finished: events has %s row(s) with no '
                || 'organisation, agent_lines has %s. Requiring one now would fail, and '
                || 'requiring one is not reversible.',
                unscoped_events, unscoped_lines),
            hint = 'Stay on the previous release with the control plane running until both '
                || 'counts reach zero — crates/ft-server/src/backfill.rs is what moves them — '
                || 'then apply this again. There is no deadline on it.';
    end if;
end
$$;

-- The scan `SET NOT NULL` does to prove there is nothing left is the cost,
-- and it is a read of a table the gate above has just read. On Postgres 12
-- and later a matching `CHECK (org_id IS NOT NULL) NOT VALID`, validated,
-- then `SET NOT NULL`, would avoid even that — it is not used here because
-- it is three statements and two of them take their own locks, which is more
-- moving parts than a single scan on a table whose rows are already in cache
-- from the count.
alter table events      alter column org_id set not null;
alter table agent_lines alter column org_id set not null;

-- The two partial indexes release 1 created to make `where org_id is null`
-- cheap. Their predicate can no longer match anything, so they are dead
-- weight on every insert into the two highest-volume tables in the schema.
--
-- `if exists` because this migration has to be applicable from any state
-- release 1 could have left behind, including one where an operator dropped
-- them by hand after watching the backfill finish.
drop index if exists events_unscoped;
drop index if exists agent_lines_unscoped;

-- `events_by_org` and `agent_lines_by_org` stay. They are the indexes the
-- org-filtered reads actually use, and they were created in release 1 on
-- purpose so that this migration adds no index-building work of its own.
--
-- `org_backfill_progress` stays too, rows and all. It is the record of what
-- happened and how long it took, it is three rows, and a table that is only
-- interesting in hindsight is not worth a `drop table` in a migration that
-- is already doing something irreversible.
