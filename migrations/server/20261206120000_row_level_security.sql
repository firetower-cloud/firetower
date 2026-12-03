-- Row-level security: the backstop for the query that forgets.
--
-- Slices B and C made every query carry an organisation by construction —
-- `org::Scoped` cannot be built without an `Org`, and an `Org` has no public
-- constructor. That is a discipline, not a compiler guarantee: there are some
-- 857 `sqlx::query` runtime strings in `ft-server` and not one `sqlx::query!`
-- macro, so nothing statically catches a missing `WHERE org_id = $1`. This
-- programme has already closed 33 cross-tenant defects that were exactly that
-- absence. RLS is the layer that holds when the discipline slips. Both
-- layers, not one instead of the other.
--
-- ─────────────────────────────────────────────────────────────────────────
-- **No operator action, and that is the whole shape of this.**
--
-- Firetower upgrades itself: somebody clicks update, the control plane
-- applies every outstanding migration before it answers anything, and nobody
-- is there to read a hint. So there is no new `DATABASE_URL` here, no new
-- password to distribute and no manual step. The server keeps connecting
-- exactly as it does today.
--
-- Instead this migration creates an unprivileged role, and the server issues
-- `SET LOCAL ROLE` to it per transaction on the tenant query path
-- (`crates/ft-server/src/db/pool.rs`). The keystone is that **`SET ROLE` to a
-- non-superuser drops superuser for the duration**: `check_enable_rls` asks
-- `GetUserId()`, which `SET ROLE` moves, rather than the session user. So the
-- policies below bite even though every shipped installation connects as the
-- cluster's bootstrap superuser — `deploy/firetower.yml` builds
-- `DATABASE_URL` from `POSTGRES_USER`, which is what `initdb` created.
--
-- Measured on PostgreSQL 17.11 rather than read about: the owner saw all
-- rows through a policy that forbade it, the same connection after
-- `set_config('role', …, true)` saw only its own, and the role reverted at
-- `COMMIT`. `db::pool::tests` and `isolation::rls` pin all three.
-- ─────────────────────────────────────────────────────────────────────────

-- ── 1. the role ─────────────────────────────────────────────────────────
--
-- `nologin`, because nothing ever connects as it — it is reached only by
-- `SET ROLE` from the session the server already has. That is what makes "no
-- new password" true rather than nearly true: there is no password, so there
-- is nothing to put in a `DATABASE_URL`, nothing to rotate and nothing to
-- leak.
--
-- `nosuperuser nobypassrls` are the two attributes that would make every
-- policy below do nothing, and they are named explicitly rather than left to
-- the default so that a reader can see them refused.
--
-- **The `exception` arm is not decoration, and it catches two codes for a
-- measured reason.** A role is cluster-wide while the rest of this migration
-- is per-schema, and the test suite migrates hundreds of private schemas
-- inside one database — concurrently, and far more so once the migration
-- advisory lock stops serialising them. PostgreSQL has no
-- `CREATE ROLE IF NOT EXISTS`, so every one of those sessions tries to create
-- the same role.
--
-- Twenty-four concurrent sessions against a fresh cluster: twelve succeeded
-- and twelve failed with **`unique_violation`** on `pg_authid_rolname_index`,
-- not with `duplicate_object`. The friendly "role already exists" is raised
-- by `CREATE ROLE`'s own look-up, which only sees a role that was already
-- committed; a role being created *right now* is caught by the unique index
-- instead, and the error code is different. Catching only `duplicate_object`
-- passes on any database that has run this before — including every
-- developer's — and fails half the time on a fresh one.
--
-- An `if not exists (select 1 from pg_roles …)` guard has the same hole and
-- hides it better. An advisory lock would close it and would serialise every
-- concurrent migration behind this one statement, which is the thing the
-- suite is trying to stop doing.
do $$
begin
    create role firetower_tenant
        nologin nosuperuser nobypassrls nocreatedb nocreaterole noreplication;
exception
    -- Sequential: the role was already there. Concurrent: somebody else
    -- committed it while this statement was waiting on the index. Either way
    -- the role this migration wants now exists, which the gate below checks
    -- rather than assumes.
    when duplicate_object or unique_violation then null;
end
$$;

-- That the role is actually there, whichever arm ran.
--
-- A swallowed exception that left nothing behind would surface three
-- statements later as `role "firetower_tenant" does not exist` on a `GRANT`,
-- which names the symptom and not the cause.
do $$
begin
    if not exists (select 1 from pg_roles where rolname = 'firetower_tenant') then
        raise exception using
            errcode = 'undefined_object',
            message = 'The upgrade stopped. The role firetower_tenant could not be '
                   || 'created and does not exist. Nothing was changed.',
            hint    = 'Firetower needs to create one unprivileged role once per '
                   || 'PostgreSQL cluster. Check that the role Firetower connects '
                   || 'as may create roles, then upgrade again.';
    end if;
end
$$;

-- A role that already existed and is privileged would make every policy here
-- inert, and inert security is worse than none because it reads as present.
-- Refuse, loudly, rather than apply it.
do $$
begin
    if exists (
        select 1 from pg_roles
         where rolname = 'firetower_tenant' and (rolsuper or rolbypassrls)
    ) then
        raise exception using
            errcode = 'insufficient_privilege',
            message = 'The upgrade stopped. A role called firetower_tenant already '
                   || 'exists in this PostgreSQL cluster and is a superuser or has '
                   || 'BYPASSRLS, so the tenant isolation this release adds would '
                   || 'not be enforced. Nothing was changed.',
            hint    = 'Remove SUPERUSER and BYPASSRLS from that role, or rename it, '
                   || 'then upgrade again.';
    end if;
end
$$;

-- Permission to `SET ROLE` to it.
--
-- A superuser may `SET ROLE` to anything, which covers every installation
-- that exists today. Membership is what makes the design keep working if an
-- operator later points `DATABASE_URL` at a role of their own — without it
-- the server's `SET LOCAL ROLE` would be refused and nothing would start.
-- `pg_has_role` already answers true for a superuser, so this grants only
-- where it is actually needed.
do $$
begin
    if not pg_has_role(current_user, 'firetower_tenant', 'MEMBER') then
        execute format('grant firetower_tenant to %I', current_user);
    end if;
exception
    -- Role membership is cluster-wide, like the role itself, so two
    -- connections applying this at once can both find no membership and both
    -- insert one. The loser sees a unique violation and has nothing left to
    -- do: the membership it wanted is there.
    when unique_violation or duplicate_object then null;
    when insufficient_privilege then
        raise exception using
            errcode = 'insufficient_privilege',
            message = format(
                'The upgrade stopped. %I cannot be made a member of firetower_tenant, '
                || 'so Firetower could not switch to it and tenant isolation would '
                || 'not be enforced. Nothing was changed.', current_user),
            hint = format(
                'firetower_tenant already existed and %I has no ADMIN option on it. '
                || 'Run GRANT firetower_tenant TO %I as a superuser, then upgrade '
                || 'again.', current_user, current_user);
end
$$;

-- ── 2. the grants ───────────────────────────────────────────────────────
--
-- Broad on purpose. The constraint on this role is RLS, not a thin privilege
-- list: every tenant query in the product runs through it, against tables
-- that carry no organisation as well as ones that do, and a grant missed here
-- surfaces as `permission denied` on an installation after an upgrade rather
-- than as a defence. The attributes in step 1 are what make it unprivileged.
--
-- `current_schema()` rather than `public` because the test suite gives every
-- test a schema of its own and migrates into it; in a deployment the two are
-- the same thing. `public` itself is not granted: PostgreSQL grants `USAGE`
-- on it to `PUBLIC` already, which is what makes `ltree` — installed once,
-- there — reachable from a test's own schema.
--
-- `alter default privileges` is the half that is easy to leave out and
-- expensive to leave out. Every migration after this one creates its tables
-- with no grant to this role, and the failure would land on a self-upgrading
-- installation rather than here. `db::pool::tests::the_tenant_role_can_reach_
-- every_table` is the check that it held.
do $$
declare
    here text := current_schema();
begin
    execute format('grant usage on schema %I to firetower_tenant', here);
    execute format(
        'grant select, insert, update, delete on all tables in schema %I '
        || 'to firetower_tenant', here);
    execute format(
        'grant usage, select on all sequences in schema %I to firetower_tenant', here);
    execute format(
        'alter default privileges for role %I in schema %I '
        || 'grant select, insert, update, delete on tables to firetower_tenant',
        current_user, here);
    execute format(
        'alter default privileges for role %I in schema %I '
        || 'grant usage, select on sequences to firetower_tenant',
        current_user, here);
end
$$;

-- ── 3. the policies ─────────────────────────────────────────────────────
--
-- **Every table carrying `org_id`, found in the catalogue rather than listed
-- here.** A list in this file is a list that drifts: the next table to gain
-- an organisation would have to be added in two places, and the one that is
-- forgotten is the one with no policy on it. Asking the catalogue makes the
-- set total by construction. `isolation::rls::every_org_bearing_table_has_a_
-- policy` asks the same question from Rust, so a table that somehow escapes
-- is a failing test rather than a quiet hole.
--
-- `installation` is the one exclusion and it is deliberate. It is the single
-- row that *answers* "which organisation is this", so a policy requiring the
-- organisation to already be set would make it unreadable and nothing could
-- ever resolve one — a control plane that cannot start. `organizations` needs
-- no exclusion: its key is `id`, not `org_id`, so it is not in this set.
--
-- `current_setting(…, true)` returns NULL when the setting was never written,
-- and `org_id = NULL` is NULL rather than true. **A connection that skipped
-- the preamble sees nothing**, which is the direction to fail in, and is why
-- the server sets the role and the organisation in one statement.
--
-- `nullif(…, '')` is the second half of that and it is not belt and braces.
-- A `SET LOCAL` of a custom setting does not *unset* it at the commit: it
-- reverts to the empty string, because the setting now exists on the session
-- with no value. Without this, a connection that had carried an organisation
-- earlier and then skipped the preamble would be asking
-- `org_id = ''` — which matches nothing only for as long as no organisation
-- is ever called that, and `organizations.id` is free text. With it, fail-
-- closed is a property of the policy rather than of the ids people choose.
-- `isolation::rls::the_role_and_the_organisation_do_not_outlive_the_
-- transaction` is where that empty string is pinned.
--
-- No `with check` clause, so the `using` expression is also what a write is
-- checked against: this role cannot insert a row into another organisation,
-- or move one into it. The read half is the point; the write half is free.
--
-- **`force row level security` is deliberately not used**, and the reason is
-- worth stating because the obvious reading is that it is missing. `FORCE`
-- makes a policy apply to the *table owner*, and the owner here is whoever
-- ran the migrations — which is the role in `DATABASE_URL`, the one every
-- deployment-wide query in the product runs as: the scheduler sweeps that
-- fire every organisation's schedules, `accounts::deployment_claimed`,
-- `backfill::rows_without_an_organisation`, the start-up sweep over
-- `agent_account_switches`. Those are correct as they are and must keep
-- seeing every row.
--
-- On the installations Firetower actually ships, `FORCE` would change
-- nothing at all: `DATABASE_URL` carries `POSTGRES_USER`, a superuser, and a
-- superuser bypasses RLS forced or not. On an installation whose operator had
-- pointed it at an unprivileged role of their own it would break every one of
-- those reads, silently, by returning no rows. So it is inert where it is
-- harmless and harmful where it is not — and it buys nothing on the path
-- under test, because the tenant path runs as `firetower_tenant`, which does
-- not own these tables and is subject to the policy either way. Measured, not
-- assumed: `isolation::rls::forcing_row_level_security_would_break_the_
-- deployment_wide_reads`.
do $$
declare
    one record;
begin
    for one in
        select c.relname
          from pg_class c
          join pg_namespace n on n.oid = c.relnamespace
          join pg_attribute a on a.attrelid = c.oid
         where n.nspname = current_schema()
           and c.relkind = 'r'
           and a.attname = 'org_id'
           and a.attnum > 0
           and not a.attisdropped
           and c.relname <> 'installation'
         order by c.relname
    loop
        execute format('alter table %I enable row level security', one.relname);
        if not exists (
            select 1
              from pg_policy p
              join pg_class c on c.oid = p.polrelid
             where c.relname = one.relname
               and c.relnamespace = current_schema()::regnamespace
               and p.polname = 'org_isolation'
        ) then
            execute format(
                'create policy org_isolation on %I '
                || 'using (org_id = nullif(current_setting(''firetower.org_id'', true), ''''))',
                one.relname);
        end if;
    end loop;
end
$$;

-- ── 4. the view, which would otherwise be a hole ─────────────────────────
--
-- A view runs with the privileges of **its owner** unless it says otherwise,
-- and `directory_access` is owned by whoever ran the migrations — so a tenant
-- query joining it would have had RLS evaluated as the owner and bypassed on
-- `users` and `teams` underneath. Measured on 17.11: through the view, two
-- organisations' rows; the same question asked of the table directly, one.
--
-- Nothing leaks today, because the outer row always comes from a table that
-- does carry a policy and `access::filed_where` already pins the organisation
-- itself. What it would cost is this layer's whole claim — "a statement
-- running as this role cannot read another organisation's rows" — having an
-- exception nobody wrote down. `security_invoker` makes the view ask the
-- question as the caller, which is what the sixty-odd call sites pasting
-- `filed_where` assume it already does.
alter view directory_access set (security_invoker = true);

-- ── 5. the gate ─────────────────────────────────────────────────────────
--
-- Everything above is inert if the one thing the design rests on does not
-- work here, and "the policies applied cleanly" is not evidence that it does.
-- So the migration performs the switch itself before it finishes. A failure
-- is an upgrade that stops with this message, which is the right outcome:
-- the alternative is a control plane that starts and whose every tenant query
-- fails one request at a time.
do $$
declare
    switched name;
    privileged boolean;
begin
    set local role firetower_tenant;
    switched := current_user;
    reset role;

    select rolsuper or rolbypassrls into privileged
      from pg_roles where rolname = switched;

    if switched <> 'firetower_tenant' or privileged then
        raise exception using
            errcode = 'insufficient_privilege',
            message = format(
                'The upgrade stopped. Switching to firetower_tenant left this '
                || 'connection as %I, which the isolation policies do not apply to. '
                || 'Nothing was changed.', switched),
            hint = 'Firetower keeps one organisation''s data from another by '
                || 'switching to that role for each transaction. Check that '
                || 'firetower_tenant exists and is not a superuser, then upgrade '
                || 'again.';
    end if;
end
$$;
