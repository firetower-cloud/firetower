-- The old, organisation-scoped claims go, and the new email index takes the
-- shipped name.
--
-- Three catalogue writes, in one transaction so there is no instant at
-- which an address or a username is unconstrained:
--
--   1. `unique (org_id, username)`, written in `20260825000001_init.sql`,
--      is dropped. `users_by_username` is strictly stronger — a username
--      unique across the installation is unique within every organisation
--      in it — so nothing this constraint refused becomes possible, and
--      keeping it would cost a second index write on every account created
--      for a claim already made;
--   2. `users_by_email (org_id, lower(email))` is dropped;
--   3. `users_by_email_global` is renamed to `users_by_email`, because
--      `accounts::is_duplicate_email` matches that name to turn a duplicate
--      address into a sentence rather than a database error. An index keeps
--      its name when it becomes a different claim —
--      `20261201121000_skills_path_per_org.sql` is where that convention is
--      written down, and this is the second time `users_by_email` has
--      followed it.
--
-- ── the constraint is found rather than named ───────────────────────────
--
-- `users_org_id_username_key` is a name PostgreSQL chose, not one this
-- repository wrote: `20260825000001_init.sql` declares an unnamed
-- `unique (org_id, username)` inside `create table`. Naming it here would
-- depend on a convention that is not ours to keep, and
-- `DROP CONSTRAINT IF EXISTS` on a guess fails silently — leaving the
-- constraint in place and this file reporting success. So it is looked up
-- by the columns it covers, which is the thing actually being removed, and
-- the file refuses to find nothing.
--
-- ── the ordering this depends on ────────────────────────────────────────
--
-- Everything this drops stays enforced until the statement that drops it,
-- and both replacements are already built. Run before them, this would open
-- a window with no uniqueness at all on a column people sign in with.
--
-- **The code that depends on this ships in the same binary.** `create_user`
-- says `ON CONFLICT (username)`, which needs `users_by_username` to exist
-- and does not need the pair constraint to be gone; `is_duplicate_email`
-- needs the name. Migrations run at start-up before the listener binds, so
-- neither build ever meets the other's schema.
--
-- ── what this locks ─────────────────────────────────────────────────────
--
-- `ACCESS EXCLUSIVE` on `users`, held to the commit, and it blocks
-- **reads** as well as writes — `session_user` reaches `users` on every
-- authenticated request, so the exposure is the whole API rather than a
-- corner of it. What bounds it is that all three statements are catalogue
-- writes with no scan, no rewrite and no dependence on the row count, and
-- the measurement says exactly that: **69 ms at a thousand users and 74 ms
-- at a million**. The longest any probe waited while it ran was 3 ms on a
-- read and 2 ms on a write, against a steady state of 0.3 ms.
--
-- `ALTER INDEX … RENAME TO` takes only `SHARE UPDATE EXCLUSIVE` on its own
-- account — it has not needed `ACCESS EXCLUSIVE` since PostgreSQL 12 — but
-- it shares a transaction with two drops that do, so what it costs is
-- nothing extra rather than nothing.
--
-- The `lock_timeout` and the retry are `20261205130210`'s lesson. If it
-- gives up, nothing is applied — all three statements go back together —
-- and sqlx leaves the version unrecorded, so the next start of the control
-- plane is the retry.
do $$
declare
    attempts int := 0;
    pair     text;
begin
    set local lock_timeout = '2s';
    loop
        begin
            select c.conname into pair
              from pg_constraint c
             where c.conrelid = to_regclass('users')
               and c.contype = 'u'
               and (select array_agg(a.attname::text order by a.attname)
                      from unnest(c.conkey) k
                      join pg_attribute a
                        on a.attrelid = c.conrelid and a.attnum = k)
                   = array['org_id', 'username'];

            if pair is null then
                raise exception using
                    errcode = 'undefined_object',
                    message = 'users has no unique constraint on (org_id, username). '
                           || 'This release upgrades from a schema that has one, so '
                           || 'nothing was changed.',
                    hint = 'That constraint has been on users since the first migration. '
                        || 'If it was removed by hand, put it back and restart the '
                        || 'control plane.';
            end if;

            execute format('alter table users drop constraint %I', pair);
            execute 'drop index users_by_email';
            execute 'alter index users_by_email_global rename to users_by_email';
            return;
        exception when lock_not_available then
            attempts := attempts + 1;
            exit when attempts >= 30;
            perform pg_sleep(1);
        end;
    end loop;

    raise exception using
        errcode = 'lock_not_available',
        message = 'Could not get a lock on users within 90 seconds. The '
               || 'organisation-scoped username and email constraints are still in '
               || 'place and nothing was changed.',
        hint = 'Something is holding a long transaction on users. End it, or restart '
            || 'the control plane to try again.';
end
$$;
