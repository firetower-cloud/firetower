-- Before anything is changed: is a username already a person's here?
--
-- The three files after this one make `users.username` and `lower(email)`
-- unique across the whole installation rather than within an organisation.
-- **On every installation that exists, both already are**, and this file is
-- that claim checked rather than asserted.
--
-- ── why it is already true ──────────────────────────────────────────────
--
-- `create_first_admin` is the only statement in the product that writes
-- `organizations`, and it refuses once *any* user exists anywhere —
-- deliberately, because "first" is a property of the installation and a
-- second unclaimed organisation would be a second way in. Nothing else
-- creates one: the second organisation in `isolation.rs`, `db.rs`,
-- `skills.rs` and the benchmarks is a raw insert each of them explains as
-- the thing no request can do. So every real installation holds exactly one
-- organisation, `unique (org_id, username)` over one organisation is
-- `unique (username)`, and `users_by_email (org_id, lower(email))` is
-- `unique (lower(email))`.
--
-- ── so why check ────────────────────────────────────────────────────────
--
-- Because the argument above is about the *product*, and a database is not
-- only reached through the product. An operator who inserted a second
-- organisation by hand, a restore that merged two databases, a fork that
-- added an organisation path of its own: none is supported and all are
-- possible, and the failure without this file is a `CREATE UNIQUE INDEX
-- CONCURRENTLY` raising `could not create unique index … Key (username)=(…)
-- is duplicated` two files later, having already taken the time to scan the
-- table twice.
--
-- **This refuses, and refusing is the right outcome here even though
-- Firetower upgrades unattended.** The usual rule is that an upgrade which
-- stops with a hint nobody is there to read is a failed upgrade; the reason
-- it does not apply is that there is no other branch. Carrying on would
-- leave an installation whose code believes a username identifies a person
-- and whose database does not — `create_user` would fail on every call,
-- because `ON CONFLICT (username)` has no unique index to name, and two
-- people would share a sign-in. A control plane that will not start, with a
-- message saying exactly which two accounts to merge, is better than one
-- that starts and lets the wrong person in. Nothing has been changed when it
-- raises, so the fix is a `UPDATE`/`DELETE` and a restart.
--
-- Read-only: `ACCESS SHARE` on `users`, which blocks nothing at all. Two
-- aggregates over a table that holds one row per person.
--
-- It is the slowest file in this release and the only one that blocks
-- nothing, which is the right way round. Measured on PostgreSQL 17.11 with
-- an ordinary reader and an ordinary writer on `users` throughout:
-- **1.70 s at a million users**, 71 ms at a thousand — two sequential scans,
-- so it is the row count — and the longest any probe waited while it ran was
-- **1 ms**, which is steady state.
do $$
declare
    clashing text;
begin
    select string_agg(format('%L (%s accounts)', username, n), ', ' order by username)
      into clashing
      from (select username, count(*) as n
              from users
             group by username
            having count(*) > 1) duplicated;

    if clashing is not null then
        raise exception using
            errcode = 'unique_violation',
            message = 'More than one account shares a username: ' || clashing
                   || '. A username has to name one person.',
            hint = 'Two accounts can only share a username here if a second organisation '
                || 'was added outside the product. Merge or rename them, then restart the '
                || 'control plane. Nothing has been changed.';
    end if;

    select string_agg(format('%L (%s accounts)', address, n), ', ' order by address)
      into clashing
      from (select lower(email) as address, count(*) as n
              from users
             where email is not null
             group by lower(email)
            having count(*) > 1) duplicated;

    if clashing is not null then
        raise exception using
            errcode = 'unique_violation',
            message = 'More than one account shares an email address: ' || clashing
                   || '. An address has to reach one person.',
            hint = 'Clear the address on all but one of those accounts, then restart the '
                || 'control plane. Nothing has been changed.';
    end if;
end
$$;
