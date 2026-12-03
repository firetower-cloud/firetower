-- `memberships` is kept true, rather than filled in once and left.
--
-- **Why this is not an optimisation, and why it is a trigger.**
--
-- Expand/contract only works if the new shape is *correct* for the whole
-- length of the expand phase, not just at the instant the backfill ran.
-- Between this release and M3, `users.org_id` and `users.role` are still the
-- truth and still being written: `UPDATE users SET role = $1` is a shipped
-- endpoint, and `create_first_admin` and `create_user` both insert people.
-- A table backfilled once and then left would be wrong about who may
-- administer what the first time somebody is promoted, and would hold no row
-- at all for anybody created after the upgrade — and M3's whole job is to
-- move the authorisation reads onto it. Moving them onto a stale answer is
-- the worst outcome available here, and it would not look like a defect in
-- M3's diff.
--
-- So the two copies cannot be allowed to disagree. There are two ways to
-- arrange that and the choice is deliberate:
--
--   * **in Rust**, beside each of the three statements that write `users`.
--     Greppable, which this codebase rightly values. But it covers only the
--     call sites that exist when it is written, and it covers none of the
--     raw-SQL inserts the test suite is full of — `upgrade.rs`,
--     `isolation/rls.rs`, `db.rs` and `skills.rs` all write `users` directly,
--     deliberately, because they are standing in for a world the product
--     cannot yet create. Every one of those fixtures would have no membership,
--     and M3 would arrive to a suite where its membership check fails
--     everywhere for reasons that have nothing to do with M3;
--   * **in the database**, here. It cannot be forgotten by a call site that
--     has not been written yet, and it makes the new shape true of every row
--     in every fixture on the day this lands. That is what "make the new
--     shape real" has to mean for a table nothing reads yet.
--
-- The cost is that it is invisible from Rust, which is a real cost in a
-- codebase whose convention is that the exceptions are greppable. It is paid
-- down by being temporary and by being named: `grep -rn ft_mirror_membership`
-- finds it, and the contract step below says when it goes.
--
-- ── this is transitional, and here is what removes it ───────────────────
--
-- **It must not outlive the column it mirrors.** The moment `users.org_id`
-- and `users.role` are gone, this trigger is a write-path cost maintaining a
-- copy of nothing, and `new.org_id` names a column that is not there — so it
-- is not merely redundant, it would refuse every write to `users`.
--
-- The exit condition, in full, so that M3 finds an instruction rather than a
-- mystery:
--
--   **when M3 has moved organisation resolution onto the session and
--   `memberships` is what the authorisation reads ask, drop this trigger and
--   then this function, in that order, in a migration of their own — in the
--   same release that drops `users.org_id` and `users.role`, and before the
--   `ALTER TABLE ... DROP COLUMN`s in it.**
--
--     drop trigger if exists users_mirror_membership on users;
--     drop function if exists ft_mirror_membership();
--
-- `DROP TRIGGER` takes ACCESS EXCLUSIVE on `users` — unlike `CREATE TRIGGER`,
-- which is the asymmetry measured below — so it wants the `lock_timeout` and
-- the retry this file uses, and a file to itself.
--
-- M3 is also where the two copies stop being able to disagree by becoming
-- one. Until then, `grep -rn ft_mirror_membership` is the whole of this
-- mechanism: one function, one trigger, this file.
--
-- ── what happens if the membership insert fails ─────────────────────────
--
-- **It takes the write to `users` down with it, and that is the decision
-- rather than a side effect.** There is no `exception when others then null`
-- here and there must not be: a trigger that swallowed its own failure would
-- create a person with no membership, and from M3 on a person with no
-- membership is somebody who signs in successfully and can see nothing. A
-- refused `create_user` is a clear failure an administrator retries; a user
-- who exists and resolves to no organisation is a support ticket that looks
-- like a bug in the product.
--
-- What makes that trade cheap is that the set of things which can fail here
-- is close to empty, and it was enumerated rather than waved at:
--
--   * the foreign key to `organizations` — `users.org_id` already references
--     it, so an organisation that satisfied the `users` row satisfies this;
--   * the foreign key to `users` — the row was written a moment ago in this
--     same transaction;
--   * the primary key — `on conflict (user_id, org_id) do update` is what
--     that arm is for, so a membership that already exists is an update and
--     not a failure;
--   * the row-level-security policy — proven impossible above: `users`
--     carries a policy of its own, so a connection that was allowed to write
--     the `users` row has the matching organisation set, and this row carries
--     that same organisation;
--   * the `insert`/`update` grant to `firetower_tenant` — granted in advance
--     by `20261206120000_row_level_security.sql`. If an operator revokes it
--     by hand, user creation fails loudly, which is the better of the two
--     outcomes: the alternative is an installation quietly accumulating
--     people who cannot be placed in an organisation.
--
-- What is left is the database being unable to write at all, which fails the
-- `users` insert on its own account.
--
-- ── what it does, exactly ───────────────────────────────────────────────
--
-- One statement, `on conflict … do update`, so there is no instant at which
-- the row is absent or at which two callers disagree, and so it is safe to
-- run against a row the backfill has already written. The backfill in
-- `20261208120200` and this trigger therefore cannot produce different
-- answers: it is the same three values from the same row either way.
--
-- `after`, not `before`: `memberships.user_id` references `users(id)`, so the
-- row has to be in `users` before a membership may name it.
--
-- `update of org_id, role` rather than `update`, so the ordinary writes to
-- `users` — a password change, `must_change_password`, `disabled`, `email` —
-- do not fire it at all.
--
-- **Nothing in the crate updates `users.org_id`**, which was checked rather
-- than assumed: the six `UPDATE users` statements in `ft-server` set `email`,
-- `role`, `disabled` or `password_hash`, and none touches `org_id`. It is in
-- the `update of` list anyway, because if something ever does move a person,
-- the membership following them is the only behaviour that is not actively
-- wrong. Be clear about what that leaves: the membership naming their
-- *previous* organisation stays. In a world where a person can be in several
-- organisations, moving is not leaving, and this file has no way to tell the
-- two apart — so it adds and never removes, and whoever writes the move
-- decides what to withdraw.
--
-- Removal needs nothing here: `memberships.user_id` is
-- `on delete cascade`, so deleting the `users` row takes the membership with
-- it. Measured, not assumed.
--
-- ── privileges, which is the part that could have been got wrong ────────
--
-- **Not `security definer`, deliberately.** The function runs as whoever
-- wrote the `users` row, so the insert into `memberships` is held to exactly
-- the same row-level-security policy as the write that caused it. That is
-- what makes this incapable of adding a failure mode: `users` carries an
-- `org_isolation` policy of its own, so a guarded connection can only insert
-- a `users` row whose `org_id` matches the organisation the transaction is
-- set to — and the membership this writes carries that same `org_id`, so it
-- cannot be refused where the write that triggered it was allowed. A
-- `security definer` function would have run as the table owner and quietly
-- bypassed the policy instead, which is the direction not to fail in.
--
-- `search_path` is left unpinned, matching `ft_fill_org_in_batches` in
-- `20261205130000_high_volume_org_release_2.sql`. Unpinned `search_path` is a
-- privilege-escalation vector in a `security definer` function and nothing at
-- all in an invoker-rights one — there is no privilege to escalate to. It is
-- also what makes this work in the test suite, where every test migrates into
-- a schema of its own and `memberships` has to resolve to that schema's.
--
-- `firetower_tenant` needs `insert` and `update` on `memberships`;
-- `20261206120000_row_level_security.sql` granted that in advance with
-- `alter default privileges … grant select, insert, update, delete on tables`,
-- which is the half of that migration that exists for exactly this — a table
-- created by a later migration getting its grant without anybody remembering.
create or replace function ft_mirror_membership() returns trigger
language plpgsql
as $ft$
begin
    insert into memberships (user_id, org_id, role)
    values (new.id, new.org_id, new.role)
    on conflict (user_id, org_id) do update set role = excluded.role;
    return null;
end
$ft$;

-- ── what this locks ─────────────────────────────────────────────────────
--
-- `ShareRowExclusiveLock` on `users`, and **that is lower than it looks**.
-- `CREATE TRIGGER` has not taken `ACCESS EXCLUSIVE` since PostgreSQL 9.5, and
-- it was measured here rather than read about, because the whole lock profile
-- of this release rests on it: `pg_locks` shows `users |
-- ShareRowExclusiveLock` and nothing stronger, on 17.11, which is the floor
-- Firetower ships (`compose.yaml` and `deploy/firetower.yml` both pin
-- `postgres:17-alpine`).
--
-- So **reads are never blocked**. A `SELECT` on `users` arriving 1.2 s into a
-- queued wait was measured at 41 ms. Writes are: the same experiment put an
-- ordinary `UPDATE` at **4.78 s**, which is the whole remaining length of the
-- transaction being waited on. That is the `20261205130210` failure in
-- miniature — a wait with no upper bound, because its length is however long
-- somebody else's transaction runs — and the `lock_timeout` and the retry are
-- that file's answer, for that file's reason. `users` is written on a
-- password change, a role change and a disable, so the exposure is small; it
-- is not zero, and it is unbounded, which is the combination worth two
-- seconds of care.
--
-- The whole file is **41 ms at a million users and 42 ms at a thousand**,
-- which is the shape to expect: it is a catalogue write, with no scan, no
-- rewrite and no dependence on how many rows the table holds.
--
-- **One table in one file**, so this transaction cannot hold `users` while
-- waiting for anything else. `20261205130210` is where that rule was learned
-- and what it cost — 28.4 s of `ACCESS EXCLUSIVE` on a two-row table, because
-- one `ALTER TABLE` waited on a reader while holding another table shut.
--
-- It can also wait behind a **vacuum** on `users`, because
-- `ShareRowExclusive` conflicts with `ShareUpdateExclusive`.
-- `20261208120000` has that in full, including the one case that is not
-- merely a `deadlock_timeout`: an anti-wraparound autovacuum, which is not
-- cancellable.
--
-- `create or replace trigger` rather than `create trigger`: available from
-- PostgreSQL 14, and it makes each retry idempotent without an `if exists`
-- lookup that would be a second thing to keep in step with the name.
--
-- **Giving up and resuming were both executed.** Against a writer holding
-- `users` for two minutes this file raised after **89.16 s**, and
-- `pg_trigger` and `pg_proc` were then both empty of it: the function is
-- created in this same transaction, so it goes back with the trigger rather
-- than being left behind as a function nothing calls. Once the blocker went,
-- the same file applied in **0.17 s**, the backfill next door ran in 0.09 s,
-- and no user was left without a matching membership. That is the whole
-- claim — a bounded wait is only safe if the retry converges, and sqlx leaves
-- a failed migration's version unrecorded precisely so the next start of the
-- control plane is that retry.
do $$
declare
    attempts int := 0;
begin
    set local lock_timeout = '2s';
    loop
        begin
            create or replace trigger users_mirror_membership
                after insert or update of org_id, role on users
                for each row execute function ft_mirror_membership();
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
               || 'keeps memberships in step with users was not created and nothing '
               || 'was changed.',
        hint = 'Something is holding a long transaction on users. End it, or restart '
            || 'the control plane to try again.';
end
$$;
