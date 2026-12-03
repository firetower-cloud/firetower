-- `agent_lines.org_id` is promised to be filled in, without looking at the rows
-- already there.
--
-- `NOT VALID` is named for the half of its behaviour that is least useful
-- here. It does skip the rows already in the table, which is what makes this
-- a catalogue write rather than a full scan. But it is **enforced on every
-- insert and update from the moment it is recorded** — so once this commits,
-- the set of `agent_lines` rows with no organisation is closed and nothing can add
-- another one. That is what makes `20261205130400` able to validate against
-- a table that is not still gaining nulls underneath it, and it is the whole
-- of the mechanism: looping the backfill would not close that window, and
-- the count in `20261205130200` is not what protects it.
--
-- ── why this is one table in one file ───────────────────────────────────
--
-- This statement and the matching one for `events` used to share a file,
-- and that was measured to be far worse than it looks. `ALTER TABLE` takes
-- ACCESS EXCLUSIVE, and a transaction does not give a lock back until it
-- commits — so the first `ALTER` locked its table and then the second one
-- *waited* for a lock on the other, with the first table still held shut for
-- the whole of that wait. QA measured **28.4 seconds of ACCESS EXCLUSIVE on
-- `events` with a single ordinary reader on `agent_lines`, on a two-row
-- table.** The duration had nothing to do with the size of either table and
-- no upper bound at all: it was however long somebody else's query ran.
--
-- One table per file means one lock per transaction. Waiting for `agent_lines` now
-- delays only `agent_lines`. `20261205130500` and
-- `20261205130510` are split for the same reason.
--
-- ── and why it gives up rather than queueing ────────────────────────────
--
-- A waiting ACCESS EXCLUSIVE request is not passive. Every reader that
-- arrives behind it queues behind it too, so a statement that waits five
-- minutes for one long transaction has taken the table down for five minutes
-- just as surely as if it had held the lock. `lock_timeout` keeps each
-- attempt short, and abandoning an attempt drains that queue and lets the
-- readers through before the next one starts.
--
-- Retrying rather than failing on the first refusal is what keeps this an
-- upgrade rather than an outage: a transient reader costs a couple of
-- seconds, and only something holding `agent_lines` for over a minute gets as far
-- as raising. When it does raise, nothing has been applied — this file is
-- one transaction — so the next start of the control plane runs it again
-- from the beginning, which is the shape to want when nobody is watching.
do $$
declare
    attempts int := 0;
begin
    -- Set outside the loop deliberately: a `set local` inside the block below
    -- would be rolled back along with the subtransaction on every failed
    -- attempt, and every attempt after the first would wait for ever.
    set local lock_timeout = '2s';
    loop
        begin
            alter table agent_lines
                add constraint agent_lines_org_id_not_null check (org_id is not null) not valid;
            return;
        exception when lock_not_available then
            attempts := attempts + 1;
            exit when attempts >= 30;
            -- Stand back far enough for the queue that built up behind the
            -- last attempt to clear before joining it again.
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
