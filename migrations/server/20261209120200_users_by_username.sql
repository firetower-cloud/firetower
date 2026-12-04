-- A username identifies a person, not a person-in-an-organisation.
--
-- Sign-in no longer names an organisation. You sign in, and then you are in
-- one and can switch, so `admin` has to mean one account on this
-- installation rather than one per organisation. This is the index that
-- makes that true. `20261209120400` takes `unique (org_id, username)` away
-- once this is in place, so there is no instant at which a username is
-- unconstrained.
--
-- **Named like `users_by_email`** rather than after the constraint it
-- replaces, which is the convention `20261201121000_skills_path_per_org.sql`
-- records: an index keeps its name when it becomes a different claim, so
-- what a reader greps for does not move about.
--
-- ── why this is not `concurrently`, which was tried and measured ────────
--
-- The obvious shape for an index on a table people are using is
-- `CREATE INDEX CONCURRENTLY`: it holds only `SHARE UPDATE EXCLUSIVE`, so
-- it blocks no reader and no writer, where the form below holds `SHARE` for
-- the length of the build and blocks every writer. This file was written
-- that way first. **It deadlocks, and the deadlock is in the interaction
-- with sqlx rather than with anything in this schema.**
--
-- sqlx takes a session-level advisory lock keyed on the database name
-- before applying anything, so that two processes cannot migrate over each
-- other. A second process arriving while the first is migrating therefore
-- sits in `SELECT pg_advisory_lock($1)` — a *running statement*, which
-- means a live virtual transaction. `CREATE INDEX CONCURRENTLY` waits for
-- every live virtual transaction in the database, including that one.
-- The first process waits for the second's virtual transaction; the second
-- waits for the first's advisory lock; PostgreSQL detects the cycle and
-- kills one of them.
--
-- Read off `pg_locks` on 17.11 rather than reasoned about:
--
--     Process 579 waits for ExclusiveLock on advisory lock […];
--                 blocked by process 581.
--     Process 581 waits for ShareLock on virtual transaction 202/9;
--                 blocked by process 579.
--     Process 579: SELECT pg_advisory_lock($1)
--     Process 581: CREATE INDEX CONCURRENTLY …
--
-- So the concurrent form turns "two processes tried to migrate at once"
-- from the case the advisory lock exists to make safe into a failed
-- upgrade. That is worse than what it was avoiding, and by a wide margin:
-- the write window below is bounded by the size of `users`, while the
-- deadlock is a control plane that does not start.
--
-- It also cannot be worked around from inside a migration. Nothing this
-- file can do stops the other process from holding a virtual transaction
-- while it waits, and `lock_timeout` does not apply to a deadlock.
--
-- **Two things come back with the ordinary form, and both are worth
-- having.** It rolls back: a failed `CREATE INDEX CONCURRENTLY` leaves the
-- index behind marked invalid — not used by the planner, possibly still
-- enforced on writes, and silently skipped by the `IF NOT EXISTS` of any
-- retry — which needed a guard file of its own to clean up. This needs
-- none. And it is atomic with sqlx's own record of the version, because
-- both are in one transaction, so there is no window in which the index
-- exists and the migration is not recorded.
--
-- ── what this locks, and for how long ───────────────────────────────────
--
-- `SHARE` on `users`, held to the commit. It does not conflict with
-- `ACCESS SHARE`, so **reads are never blocked** — which is the half that
-- matters most, because `session_user` reaches `users` on every
-- authenticated request. It does conflict with `ROW EXCLUSIVE`, so writes
-- wait: a password change, a role change, a disable, and `create_user`.
--
-- The window is the build, which is the row count. Measured on PostgreSQL
-- 17.11 with an ordinary reader and an ordinary writer on `users`
-- throughout:
--
--      1,000 users     62 ms       no writer waited longer than 0 ms
--  1,000,000 users    597 ms       the worst writer wait was 527 ms
--
-- and at both sizes **no read waited longer than 1 ms**, against a steady
-- state of 0.3 ms. That is the whole trade stated in numbers: half a second
-- of waiting for the handful of writes `users` takes during an upgrade — a
-- password change, a role change, a disable, `create_user` — and nothing at
-- all for the reads that every authenticated request makes.
--
-- **So the form that could not be used here was also not needed.**
-- `concurrently` exists to avoid a write outage whose size is unknown, and
-- the measurement says this one is half a second at a million users and
-- nothing at a thousand. That is worth recording because it changes what the
-- next person should do when they meet the deadlock above: measure the
-- ordinary form before going looking for a way around it.
--
-- The `lock_timeout` and the retry are `20261205130210`'s lesson, which
-- this release meets three times: a waiting lock request is not passive,
-- anything conflicting queues behind it, and the length of the wait is
-- however long somebody else's transaction runs rather than anything about
-- this table. If it gives up, nothing is applied — the subtransaction takes
-- the attempt back — and sqlx leaves the version unrecorded, so the next
-- start of the control plane is the retry.
--
-- ── the one thing it does not do ────────────────────────────────────────
--
-- It does not check for duplicate usernames. `20261209120100` did, before
-- anything was built and with the accounts named. If one somehow arrives
-- between the two, `create unique index` raises `unique_violation` with the
-- key in the message and nothing is applied: the same outcome, one message
-- less clear.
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
            create unique index users_by_username on users (username);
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
        message = 'Could not get a lock on users within 90 seconds. The index that '
               || 'makes a username name one person was not created and nothing was '
               || 'changed.',
        hint = 'Something is holding a long transaction on users. End it, or restart '
            || 'the control plane to try again.';
end
$$;
