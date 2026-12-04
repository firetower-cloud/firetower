-- An email address reaches one person on this installation.
--
-- The same change `20261209120200` made to the username, for the same
-- reason: `users_by_email` has been `(org_id, lower(email))` since
-- `20260929120000_people_teams_and_paths.sql`, which says one address per
-- organisation. With sign-in no longer naming an organisation, an address
-- that reaches two accounts cannot say which person it is for.
--
-- **Built under a second name, and `20261209120400` renames it back.** The
-- shipped name has to be `users_by_email` on the far side of this release,
-- and not for tidiness: `accounts::is_duplicate_email` reads the constraint
-- name out of the database error to turn a duplicate address into a
-- sentence somebody can act on, rather than the "that didn't work" an
-- untranslated error reads as. Two indexes cannot share a name, and
-- dropping the old one first would leave a window — however short — with no
-- index enforcing an address at all. So: build beside it, then swap in one
-- transaction, which is three catalogue writes.
--
-- `lower(email)`, matching the index it replaces, so `Kevin@acme.test` and
-- `kevin@acme.test` are one address. Not partial, also matching: a null is
-- distinct from every other null in a unique index, so accounts with no
-- address need no `WHERE` clause to coexist.
--
-- Not `concurrently`, and `20261209120200` has the whole of why —
-- `CREATE INDEX CONCURRENTLY` waits on the virtual transaction of a second
-- process blocked on sqlx's migration advisory lock, which waits on the
-- first process, which PostgreSQL resolves by killing one of them. Same
-- `SHARE` lock on `users` as that file, same reads-never-blocked, same
-- `lock_timeout` and retry for `20261205130210`'s reason.
--
-- A file of its own rather than a second statement in that one, so each
-- build is its own `SHARE` window with a gap between them rather than one
-- window twice as long.
--
-- Measured the same way: **69 ms at a thousand users and 899 ms at a
-- million**, with the worst writer wait 817 ms at a million and none at a
-- thousand. No read waited longer than 1 ms at either size. It is half again
-- as long as the username index for the same row count, which is the
-- `lower(email)` expression being evaluated per row rather than a column
-- being read.
do $$
declare
    attempts int := 0;
begin
    set local lock_timeout = '2s';
    loop
        begin
            create unique index users_by_email_global on users (lower(email));
            return;
        exception when lock_not_available then
            attempts := attempts + 1;
            exit when attempts >= 30;
            perform pg_sleep(1);
        end;
    end loop;

    raise exception using
        errcode = 'lock_not_available',
        message = 'Could not get a lock on users within 90 seconds. The index that '
               || 'makes an email address reach one person was not created and nothing '
               || 'was changed.',
        hint = 'Something is holding a long transaction on users. End it, or restart '
            || 'the control plane to try again.';
end
$$;
