-- **The transitional trigger goes, and this file is the instruction
-- `20261208120100_memberships_mirrored.sql` wrote for whoever arrived here.**
--
-- That file mirrors `users.org_id` and `users.role` into `memberships` on
-- every write, so that the new shape is true of every row — including the raw
-- inserts the test suite is full of — for the whole length of the expand
-- phase. It names its own exit condition, and this is it:
--
--   > when M3 has moved organisation resolution onto the session and
--   > `memberships` is what the authorisation reads ask, drop this trigger
--   > and then this function, in that order, in a migration of their own —
--   > in the same release that drops `users.org_id` and `users.role`, and
--   > before the `ALTER TABLE ... DROP COLUMN`s in it.
--
-- All four of those conditions are met by the release this file is in. M3a
-- moved resolution onto `user_sessions.current_org_id`; `memberships` is what
-- `accounts::member_of` asks; `20261213120200_users_carry_no_organisation.sql`
-- drops both columns; and this is a file of its own, ordered in front of it.
--
-- **The order is not tidiness.** Taken the other way round the trigger would
-- outlive the columns it reads, and `new.org_id` would name a column that is
-- not there — so it would not be merely redundant, it would **refuse every
-- write to `users`**: no password change, no sign-in code, nobody switched
-- off, on an installation mid-upgrade with nobody watching.
--
-- ── the function goes after the trigger, and that order is also not tidiness
--
-- `DROP FUNCTION` without `CASCADE` refuses while a trigger still references
-- it, so the two statements below are in the only order that works. Both
-- carry `IF EXISTS`, so a retry that already got through the first one does
-- not fail on the second.
--
-- ── what this locks ─────────────────────────────────────────────────────
--
-- **`ACCESS EXCLUSIVE` on `users`, which is stronger than what created it.**
-- `CREATE TRIGGER` has taken `ShareRowExclusive` since PostgreSQL 9.5;
-- `DROP TRIGGER` has not followed it and still takes the full lock.
-- `20261208120100` measured the asymmetry and said in as many words that the
-- removal "wants the `lock_timeout` and the retry this file uses, and a file
-- to itself". Measured here on 17.11 rather than carried over: `pg_locks`
-- shows `users | AccessExclusiveLock` for the length of this transaction and
-- nothing on any other relation.
--
-- So unlike its creation, **this blocks readers too** — every `SELECT` on
-- `users`, which is every authenticated request. That is the whole argument
-- for the `lock_timeout`: the window is a catalogue write and is over in
-- single-digit milliseconds once the lock is granted, but *waiting* for the
-- lock is unbounded, because its length is however long somebody else's
-- transaction runs.
--
-- **Measured, on 17.11, against a populated `users` with a concurrent reader
-- and a concurrent writer — each of their statements in its own transaction,
-- so neither holds a lock across the window being measured.** Server-side
-- time for the whole file:
--
--   |                  | a thousand users | a million users |
--   |------------------|------------------|-----------------|
--   | nothing else running | 2.9 ms       | 17.6 ms         |
--   | under reader + writer | 3.8 ms      | 20.5 ms         |
--
-- **It is not independent of the row count and it is not a scan**, which are
-- both worth saying because the first is what you would guess from "it is a
-- catalogue write" and the second is what actually matters. `relfilenode` and
-- `pg_total_relation_size` are unchanged across the file — 198 MB before and
-- after at a million rows — so nothing is rewritten and nothing is read. What
-- grows is the catalogue work and the cache invalidation that follows it,
-- six-fold over a thousand-fold more rows.
--
-- The whole release is **40 ms at a million users** across its three files,
-- and the longest single window any table was unavailable is 25.8 ms — the
-- view, next door. `20261213120200` carries the table in full.
--
-- **One table in one file.** `20261205130210` is where that rule was learned
-- and what it cost: 28.4 s of `ACCESS EXCLUSIVE` on a two-row table, because
-- one `ALTER TABLE` waited on a reader while holding another table shut.
-- Nothing here touches a second relation, so this transaction cannot be the
-- one holding `users` while it waits for something else.
--
-- **Giving up is bounded and resuming is the next start of the control
-- plane.** sqlx leaves a failed migration's version unrecorded, so an upgrade
-- that times out here applies this file on the next attempt with nothing
-- half-done: both statements are in one transaction, so either the trigger
-- and the function are both gone or neither is.
--
-- `grep -rn ft_mirror_membership` returns nothing after this. That was the
-- whole of the mechanism — one function, one trigger, one file — and this is
-- the receipt.
do $$
declare
    attempts int := 0;
begin
    -- Outside the loop: a `set local` inside the block would be rolled back
    -- with the subtransaction on every failed attempt, and every attempt
    -- after the first would wait for ever.
    set local lock_timeout = '2s';
    loop
        begin
            drop trigger if exists users_mirror_membership on users;
            drop function if exists ft_mirror_membership();
            return;
        exception when lock_not_available then
            attempts := attempts + 1;
            exit when attempts >= 30;
            perform pg_sleep(1);
        end;
    end loop;

    raise exception using
        errcode = 'lock_not_available',
        message = 'Could not get a lock on users within 90 seconds. The trigger that '
               || 'kept memberships in step with users is still in place and nothing '
               || 'was changed.',
        hint = 'Something is holding a long transaction on users. End it, or restart '
            || 'the control plane to try again.';
end
$$;
