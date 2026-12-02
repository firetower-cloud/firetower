-- The vault learns which organisation each secret belongs to.
--
-- `secrets` is the credential store — git tokens, agent credentials — and its
-- primary key is `(scope, name, owner)` with no organisation anywhere. Two
-- organisations both holding a `GITHUB_TOKEN` at the same scope and owner
-- would be one row, and whichever wrote last would own it. A missing filter
-- here is the worst bug this programme could ship, which is why the vault
-- goes first among the tables.
--
-- Small table, so this is one transaction that rolls back cleanly. The
-- batched treatment `events` and `agent_lines` got would be ceremony here.
--
-- ─────────────────────────────────────────────────────────────────────────
-- **The trap, and the whole reason for `sealed_with`.**
--
-- A secret is sealed with XChaCha20-Poly1305, and its *associated data* binds
-- the ciphertext to its identity: domain, layer, scope, name, owner, version.
-- Adding the organisation to that identity changes what decrypts. Every
-- secret already stored was sealed without it, so a build that simply starts
-- including the organisation can no longer open any of them — every git
-- token, every agent credential, unreadable.
--
-- The tempting shortcut is to key the decision off `org_id`: null means old,
-- present means new. **That is exactly backwards and would destroy the
-- vault.** This migration fills in `org_id` on every existing row. Under that
-- rule, each one would instantly be treated as new, its associated data
-- rebuilt with an organisation it was never sealed with, and fail to open.
-- The rows would look perfectly healthy in the table.
--
-- So which shape sealed a row is recorded explicitly, in a column nothing
-- else writes:
--
--   sealed_with = 1   associated data without the organisation (everything
--                     that exists today)
--   sealed_with = 2   associated data with it (everything written from here)
--
-- Nothing re-encrypts. Old rows keep opening under shape 1 for as long as
-- they live, and move to shape 2 the next time they are written — which for
-- an OAuth token is its next refresh, and for the rest is whenever somebody
-- changes it. There is no window in which a credential cannot be read.
-- ─────────────────────────────────────────────────────────────────────────

alter table secrets add column org_id text;
alter table secrets add column sealed_with smallint not null default 1;

update secrets
   set org_id = (select org_id from installation)
 where org_id is null;

-- Fail loudly and legibly rather than on a constraint violation.
--
-- The only way to be here is secrets existing with no `installation` row,
-- which should be impossible — the row is written when the first
-- administrator is created, and nothing can store a secret before there is
-- somebody to own it. If it ever happens, the message says what to look at.
do $$
begin
    if exists (select 1 from secrets where org_id is null) then
        raise exception 'there are secrets but no installation row to attribute them to; '
                        'this database is in a state the vault migration cannot interpret';
    end if;
end $$;

alter table secrets alter column org_id set not null;

-- The widening itself. A row was unique on `(scope, name, owner)`; it is now
-- unique within its organisation, which is as far as it ever had to be.
alter table secrets drop constraint secrets_pkey;
alter table secrets add primary key (org_id, scope, name, owner);

-- The audit chain is scoped the same way. It records *that* a secret was
-- touched and never its value, but "which organisation's secret" is part of
-- what an audit answer means — a chain that cannot say whose it was is not
-- much of an audit.
alter table secret_access add column org_id text;

update secret_access
   set org_id = (select org_id from installation)
 where org_id is null;

do $$
begin
    if exists (select 1 from secret_access where org_id is null) then
        raise exception 'there is secret-access history but no installation row to attribute it to';
    end if;
end $$;

alter table secret_access alter column org_id set not null;

drop index if exists secret_access_by_secret;
create index secret_access_by_secret on secret_access (org_id, scope, name, owner, id);
