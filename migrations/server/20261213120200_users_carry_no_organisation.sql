-- **`users.org_id` and `users.role` go. This is the contract half.**
--
-- M1 added `memberships (user_id, org_id, role)` and a trigger to keep it in
-- step; M2 moved the organisation a session is looking at onto
-- `user_sessions.current_org_id`; M3a moved every read off these two columns
-- and onto the request's organisation and `memberships`. Nothing in the
-- product has needed either column since. This removes them.
--
-- **`role` is the one that changes an answer rather than a spelling.** It was
-- a single scalar on an account, which has nowhere to put the second answer
-- when somebody administers one organisation and is an ordinary member of
-- another. `memberships.role` is a fact about the *pair*, which is the shape
-- the product needs and the reason this is not a rename.
--
-- ── the three statements, and why each is written out ───────────────────
--
-- **1. `drop policy org_isolation on users`.** The policy is
-- `org_id = nullif(current_setting('firetower.org_id', true), '')`, written by
-- `20261206120000_row_level_security.sql`'s catalogue loop, and PostgreSQL
-- refuses to drop a column a policy depends on. It has to go first and by
-- name.
--
-- **2. `alter table users disable row level security`.** Not tidying — the
-- step that must not be left out. Row-level security *enabled* with no policy
-- on it denies every row to anybody who is not the owner, and the tenant path
-- runs as `firetower_tenant`, which is not. Dropping the policy and leaving
-- the switch on would make `users` unreadable: nobody could sign in, and the
-- upgrade would report success. `isolation::rls::users_left_the_perimeter_and_
-- memberships_holds_it` is that asserted rather than hoped for.
--
-- **3. one `alter table`, both columns.** One lock acquisition and one
-- catalogue pass rather than two, and it is the same table either way, so the
-- one-table-per-file rule is satisfied by the file and not by splitting the
-- statement. PostgreSQL marks a dropped column dead rather than rewriting the
-- table, so neither of them reads a row — measured below, where
-- `relfilenode` is unchanged across the statement.
--
-- **Never `cascade`, and this is the sharpest thing in the file.**
-- PostgreSQL refuses `drop column org_id` while something depends on it, and
-- it names what: the `org_isolation` policy, the `users_mirror_membership`
-- trigger, and the `directory_access` view. That refusal is the *good*
-- outcome — it is loud, and an unattended upgrade that stops with it is an
-- installation that did not silently lose anything. `cascade` would make the
-- same statement succeed by **dropping the view**, and every directory read
-- in the product selects from it: the migration would report success and the
-- product would start failing queries at run time, with nothing to say when
-- it broke. So each dependency is dealt with by a statement of its own,
-- before this one, and this one is left able to refuse:
--
--   * the trigger, in `20261213120000_the_mirror_comes_down.sql`;
--   * the view, in `20261213120100_everyone_is_the_memberships.sql`;
--   * the policy, two statements above.
--
-- `upgrade::nothing_in_this_release_drops_a_dependent_object_by_cascade` is
-- the ratchet: no file in the programme may carry `cascade` on a `drop
-- column`. It is cheap and it is the thing that would have gone wrong.
--
-- **What goes with the columns, by PostgreSQL's own rules rather than by
-- anything here.** Dropping a column drops the constraints and indexes that
-- involve it, so these three need no statement and get none:
--
--   * `users_org_id_fkey`, `org_id references organizations(id)`;
--   * `users_org_matches_principal`, `(id, org_id) references principals(id,
--     org_id)` — the constraint that held an account and its principal in one
--     organisation. `users_are_principals` survives and still holds
--     `users.id` to a principal; what is gone is the second half of the pair,
--     which has nothing left to compare. `memberships.org_id` references
--     `organizations` directly, so an organisation is still a thing a person
--     can only belong to if it exists;
--   * `role`'s default of `'admin'`.
--
-- No index is lost. `users_by_username` and `users_by_email` have been
-- `(username)` and `(lower(email))` since
-- `20261210120400_a_username_is_a_persons.sql`, with no organisation in
-- either, and `users_pkey` is `(id)`.
--
-- ── what leaving the perimeter costs, stated rather than skipped ────────
--
-- `users` is no longer an org-bearing table, so it is no longer inside
-- row-level security, and `isolation::inventory` will stop listing it because
-- that inventory is derived from the catalogue rather than written down.
-- That is a real reduction and it is the intended one:
--
--   * **the question moved, it did not disappear.** "Who is in this
--     organisation" is `memberships`, which carries `org_id`, keeps its
--     `org_isolation` policy, and is what every user read in `accounts.rs`
--     now filters through (`accounts::member_of`). The backstop covers the
--     table that holds the fact;
--   * **`users` has no organisation to be held to.** A policy needs a column
--     on the row saying which organisation it is, and after this there is
--     none. A membership-shaped policy was considered and rejected: it would
--     have had to be `with check (true)`, because `create_user` writes the
--     `users` row before the membership that would authorise it, and a policy
--     whose write half is `true` is a read filter wearing a policy's name;
--   * **sign-in needs the whole installation.** `users_by_username` is unique
--     across the deployment and `accounts::authenticate_person` matches on it
--     with no organisation at all, because signing in names a person and not
--     an organisation. `accounts::authenticate_person`'s own documentation
--     has said since M2 that this is where the policy goes with the column.
--     With the policy still on, somebody whose only membership is in a second
--     organisation could not sign in — which is the next ticket's whole
--     subject.
--
-- ── what this locks, measured ───────────────────────────────────────────
--
-- `ACCESS EXCLUSIVE` on `users` for the length of the transaction, and
-- `ACCESS EXCLUSIVE` on `organizations` and `principals` for the moment the
-- two foreign keys are dropped — a constraint cannot be removed without
-- locking both sides of it, and there is no form of this statement that
-- avoids it.
--
-- **So this transaction does hold one table while acquiring locks on two
-- others**, which is the shape `20261205130210` cost 28.4 s of `ACCESS
-- EXCLUSIVE` on a two-row table. It cannot be split away — the dependency is
-- the constraint itself — so it is *bounded* instead: `lock_timeout` is 2 s,
-- the whole block is one retryable subtransaction, and a failed attempt
-- releases everything before sleeping. The worst window any of the three
-- tables sees is therefore one attempt, not one upgrade.
--
-- **Measured on 17.11 against a populated schema, with a concurrent reader
-- and a concurrent writer running against `users` throughout** — each of
-- their statements in its own transaction, so neither holds a lock across the
-- window being measured. Server-side time, per file:
--
--   | file | 1k quiet | 1M quiet | 1k loaded | 1M loaded |
--   |------|----------|----------|-----------|-----------|
--   | `20261213120000` the trigger | 2.9 ms | 17.6 ms | 3.8 ms | 20.5 ms |
--   | `20261213120100` the view    | 5.2 ms | 11.6 ms | 7.5 ms | 25.8 ms |
--   | `20261213120200` this file   | 4.6 ms | 10.9 ms | 7.3 ms | 15.8 ms |
--   | **the release**              | 12.7 ms | 40.1 ms | 18.6 ms | 62.1 ms |
--
-- **The longest any single table was unavailable is 25.8 ms** — the view, at
-- a million users, under load. The three windows do not overlap: they are
-- three transactions applied one after another, so no table is held while
-- another is waited for except the foreign keys described above, and those
-- are inside this file's 15.8 ms.
--
-- **Nothing is rewritten**, which is the claim that matters for a `DROP
-- COLUMN` on a large table: `relfilenode` is unchanged across this file and
-- `pg_total_relation_size('users')` reads 198 MB before and after at a
-- million rows. PostgreSQL marks a dropped column dead rather than rewriting,
-- and these figures are that behaviour confirmed rather than cited.
--
-- **It is not, however, independent of the row count**, and that is worth
-- saying because the opposite is the natural guess for a catalogue write.
-- A thousand-fold more rows costs between two and six times the time, in
-- catalogue work and the cache invalidation that follows it — not in a scan,
-- which is what the unchanged `relfilenode` rules out.
--
-- **What the concurrent reader and writer actually saw.** The slowest single
-- read of `users` during the whole release was 7.5 ms, against a baseline
-- worst of 2.4 ms with no migration running at all. The slowest single write
-- was 27.9 ms — against a **baseline worst of 45.3 ms**, so the writes this
-- release delayed were not delayed beyond what the table's own autovacuum and
-- checkpoint jitter already costs. Nobody signed in during the measurement
-- would have noticed it.
--
-- **Giving up is bounded and resuming is the next start of the control
-- plane.** sqlx leaves a failed migration's version unrecorded, so nothing
-- here is half-done: either both columns are gone, the policy with them, or
-- none of it is.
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
            drop policy if exists org_isolation on users;
            alter table users disable row level security;
            alter table users
                drop column if exists org_id,
                drop column if exists role;
            return;
        exception when lock_not_available then
            attempts := attempts + 1;
            exit when attempts >= 30;
            perform pg_sleep(1);
        end;
    end loop;

    raise exception using
        errcode = 'lock_not_available',
        message = 'Could not get a lock on users within 90 seconds. The columns org_id '
               || 'and role are still on it and nothing was changed.',
        hint = 'Something is holding a long transaction on users, organizations or '
            || 'principals. End it, or restart the control plane to try again.';
end
$$;
