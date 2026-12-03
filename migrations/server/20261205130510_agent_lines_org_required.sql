-- And then `agent_lines.org_id` is required.
--
-- **Every statement here is a catalogue write.** `SET NOT NULL` on
-- PostgreSQL 12 and later looks for a validated `CHECK (col IS NOT NULL)`
-- before it scans, finds the one `20261205130410` has just proved, and skips
-- the scan — so what would have been a full read of one of the largest
-- tables in the schema under ACCESS EXCLUSIVE becomes a flag flipped in
-- `pg_attribute`. Measured directly at 5M rows: 3.2 ms.
--
-- Firetower ships `postgres:17-alpine` in `compose.yaml` and in
-- `deploy/firetower.yml`, so the floor is 17 and the optimisation is always
-- there. On PostgreSQL 11 or earlier it would not apply and this would do
-- the scan the single-file version did: slower, and never silently wrong.
--
-- **One table per file**, for the reason `20261205130210` sets out in full:
-- these three statements and the three for `events` used to share a
-- transaction, so ACCESS EXCLUSIVE on the first table was held for as long
-- as the second one spent waiting for a lock of its own — a window with no
-- upper bound, measured by QA at 28.4 s on a two-row table with one ordinary
-- reader. The `lock_timeout` and the retry are from the same file and for
-- the same reason: a waiting ACCESS EXCLUSIVE request queues every reader
-- behind it, so each attempt is kept short and the queue is allowed to drain
-- between attempts.
--
-- All three statements are inside the retry, which is deliberate. They take
-- the same lock on the same table, so only the first can wait; and if a
-- later one fails, the subtransaction takes the earlier ones back with it
-- and the next attempt starts from a clean slate rather than a half-applied
-- one.
do $$
declare
    attempts int := 0;
begin
    set local lock_timeout = '2s';
    loop
        begin
            alter table agent_lines alter column org_id set not null;

            -- The `CHECK` has carried the proof across and is now redundant
            -- beside the `NOT NULL` it produced. Left in place it would be a
            -- second expression evaluated on every insert into one of the two
            -- highest-volume tables in the schema.
            alter table agent_lines drop constraint if exists agent_lines_org_id_not_null;

            -- The partial index release 1 created to make `where org_id is
            -- null` cheap, including for the batched backfill. Its predicate
            -- can no longer match anything, so it is dead weight on every
            -- insert into that same table.
            --
            -- `if exists` because this has to be applicable from any state the
            -- earlier files could have left behind, including one where an
            -- operator dropped it by hand after watching the backfill finish.
            drop index if exists agent_lines_unscoped;
            return;
        exception when lock_not_available then
            attempts := attempts + 1;
            exit when attempts >= 30;
            perform pg_sleep(1);
        end;
    end loop;

    raise exception using
        errcode = 'lock_not_available',
        message = 'Could not get a lock on agent_lines within 90 seconds. '
               || 'org_id is still nullable and no rows were removed.',
        hint = 'Something is holding a long transaction on agent_lines. End it, or '
            || 'restart the control plane to try again.';
end
$$;

-- `events_by_org` and `agent_lines_by_org` stay. They are the indexes the
-- org-filtered reads actually use, and release 1 built them so that this half
-- of the programme builds no index of its own.
--
-- `org_backfill_progress` stays too, rows and all. It is the record of what
-- happened and how long it took, it is two rows, and a table that is only
-- interesting in hindsight is not worth a `drop table` in a migration that is
-- already doing something irreversible.
