-- A session remembers which organisation it is looking at.
--
-- **The product decision this expresses.** Signing in and choosing an
-- organisation are two acts: you sign in as a *person*, and then you are in
-- an organisation and can switch to another one you belong to. So the
-- current organisation is a property of the *session*, not of the account
-- and not of the token.
--
-- A column rather than a claim inside the token, for three reasons that are
-- each on their own enough:
--
--   * **it survives a reload.** A browser that is sent the same token back
--     after a refresh is in the organisation it was in, without the client
--     having to store anything or name one;
--   * **two browsers can sit in different organisations at once**, which a
--     fact about the account could not express and which is the thing people
--     actually do — one window on their own work, one on the client's;
--   * **the client never names an organisation.** Switching is an `UPDATE`
--     of this column against the session the request already proved it
--     holds, and every later request resolves the organisation server-side
--     from here. A token that carried an organisation would be a claim the
--     holder could edit, and re-checking it against membership on every
--     request would make the claim decorative.
--
-- `20260825000001_init.sql` put the token on `user_sessions` and nothing
-- about an organisation; `accounts::session_user` says in full why the
-- *token* must not carry one. This is the other half of that sentence: the
-- token answers **who**, the row answers **where they are looking**.
--
-- ── nullable, and it is not an oversight ────────────────────────────────
--
-- Three states need it and none of them is a defect:
--
--   * every session that already exists at the instant this file commits.
--     `20261209120030` fills those in from `users.org_id` — the organisation
--     each of them has been acting in all along — and says at length why
--     that backfill has to be in this release rather than in M3, which is
--     that M3 drops the column it reads from. This file leaves them null
--     only because a nullable column with no default is the catalogue-only
--     change, and a pass over the table is a different lock;
--   * a deployment behind a trusted proxy or with `FIRETOWER_AUTH=none`,
--     where there is no `user_sessions` row at all;
--   * an organisation that is deleted out from under a live session — see
--     `on delete set null` below.
--
-- M3 is what makes this column load-bearing. `20261209120030` sets out what
-- null means for it and why the column is not `not null`: in one line, it
-- is the same state as a session naming an organisation the person is no
-- longer a member of, which M3 needs a branch for anyway.
--
-- ── `on delete set null`, not `cascade` ─────────────────────────────────
--
-- Deleting an organisation must not sign anybody out. A person whose current
-- organisation goes away is still that person, still signed in, and still a
-- member of whatever else they belong to — so the session survives with no
-- current organisation and the next `/auth/me` says so. `cascade` would
-- delete the session row, which is a sign-out, which is a bigger thing than
-- what happened.
--
-- **No index on this column, deliberately**, and the question it decides is
-- that `on delete set null` has to find the referencing rows. Nothing in the
-- product deletes an `organizations` row — `create_first_admin` is the only
-- statement in the crate that writes that table and it only inserts — so the
-- scan this leaves unindexed is one the product never performs. `users.org_id`
-- is in the same position and has no index of its own either. If an
-- organisation ever does become deletable, the scan is over `user_sessions`,
-- which holds one row per signed-in browser, and an index is one migration.
--
-- ── no policy, for `installation`'s reason ──────────────────────────────
--
-- `user_sessions` carries no `org_id` and gains none here: `current_org_id`
-- is deliberately a different name, because it is not the organisation the
-- *row* belongs to — a session belongs to a person — it is the one the
-- person is looking at, and the two would be confused by a column called
-- `org_id` and then conflated by the catalogue-driven loop in
-- `20261206120000_row_level_security.sql`. A policy here would be the
-- `installation` mistake one table along: this is a row that *answers* which
-- organisation a request is for, so holding it to an organisation already
-- set would mean the answer could never be read. `isolation::inventory`
-- keeps `user_sessions` where it is, among the tables that reach an
-- organisation through a foreign key.
--
-- ── what this locks ─────────────────────────────────────────────────────
--
-- `ACCESS EXCLUSIVE` on `user_sessions` and `SHARE ROW EXCLUSIVE` on
-- `organizations`, both held to the commit of this file.
--
-- **The column is nullable with no default, which is the one thing that
-- keeps this instant** — the mistake `20261202090000` sets out, and the same
-- one here: a non-constant default rewrites the whole table under
-- `ACCESS EXCLUSIVE` on every PostgreSQL version. This is a catalogue write.
--
-- **The foreign key does not scan**, and that was measured rather than
-- assumed: PostgreSQL skips validation when the referencing column was
-- created by the same `ALTER TABLE`, because every existing row is null and
-- a null satisfies a foreign key. Against a `user_sessions` holding
-- **1,000,000 rows and 128 MB**, the whole file took **66 ms** and
-- `pg_constraint.convalidated` was already true — there is no `NOT VALID`
-- stage to come back for.
--
-- The window is therefore the catalogue write and nothing else. Measured on
-- PostgreSQL 17.11 with an ordinary reader and an ordinary writer on `users`
-- and a reader on `user_sessions` throughout, at a million users: the file
-- took **84 ms** and the longest any probe waited was **10 ms**, on the
-- `user_sessions` read — which is this lock, seen from the outside. At a
-- thousand users it was 62 ms and 3 ms. Steady state with nothing migrating
-- is 0.3 ms, so the window is small but it is real, and it is on the path
-- every authenticated request takes.
--
-- **One table's worth of concern, two tables' worth of lock**, which is the
-- `20261205130210` shape and wants the same answer. `ACCESS EXCLUSIVE` on
-- `user_sessions` blocks *reads* as well as writes — and a read of
-- `user_sessions` is `session_user`, which is every authenticated request on
-- the deployment. So the exposure here is the whole API, not a corner of it,
-- and the `lock_timeout` matters more than its two seconds suggest. The
-- locks are taken by one statement in column order, so `user_sessions`
-- first; nothing writes `organizations` after `create_first_admin`, so the
-- mirror image — holding `user_sessions` shut while waiting on
-- `organizations` — has nothing to arise from.
do $$
declare
    attempts int := 0;
begin
    -- Outside the loop: a `set local` inside the block would be rolled back
    -- with the subtransaction on every failed attempt, and every attempt
    -- after the first would wait for ever. `20261208120000`'s lesson.
    set local lock_timeout = '2s';
    loop
        begin
            alter table user_sessions
                add column if not exists current_org_id text
                    references organizations(id) on delete set null;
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
        message = 'Could not get a lock on user_sessions within 90 seconds. The column '
               || 'that records which organisation a session is looking at was not '
               || 'added and nothing was changed.',
        hint = 'Something is holding a long transaction on user_sessions or '
            || 'organizations. End it, or restart the control plane to try again.';
end
$$;
