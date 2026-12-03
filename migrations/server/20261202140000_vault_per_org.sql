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

alter table secrets       add column org_id text;
alter table secrets       add column sealed_with smallint not null default 1;
alter table secret_access add column org_id text;

-- ── Whose these are ─────────────────────────────────────────────────────
--
-- **This used to raise instead of resolving**, on both tables, if a secret
-- was left with no `installation` row to attribute it to. The comment beside
-- it said that "should be impossible": the row is written in the same
-- transaction as the first administrator, and nothing can store a secret
-- before there is somebody to own it.
--
-- That is a true statement about this build's call ordering and it is not a
-- statement the database makes. Neither `secrets` nor `secret_access` has a
-- foreign key to `organizations` or to `installation`, nothing ties their
-- lifetime to that row, and `installation` is itself `on delete cascade` from
-- `organizations` — so the schema permits exactly the state the comment ruled
-- out. "Should be impossible" is not "cannot happen", and what it cost was a
-- failed upgrade on somebody's installation: unattended, mid-restart, with
-- the fleet already stopped and nobody reading the message.
--
-- So it resolves rather than refusing, in two steps and never a guess:
--
--   1. the `installation` row's organisation, which is the answer on every
--      installation that has one;
--   2. failing that, the **oldest** organisation. That is the same answer
--      arrived at differently rather than a fallback: `create_first_admin`
--      creates the bootstrap organisation and writes the `installation` row
--      naming it in one transaction, so the oldest organisation *is* the one
--      that row would have named. And every row this touches was written by
--      a build in which an installation had exactly one organisation, since
--      `org_id` is the column being added here.
--
-- If there is no organisation at all, there is nothing to name. Those rows
-- go, because from this release on every read of the vault is
-- `where org_id = $1` and the organisation comes from the resolver in
-- `crates/ft-server/src/org.rs`, which has nothing to resolve: a row with no
-- organisation cannot be opened by anything, ever again. Keeping it would
-- mean inventing an owner for a credential, which is the failure this whole
-- programme is about. `20261205120000_connector_pending_org.sql` makes the
-- same call for the same reason.
do $$
declare
    home    text;
    secrets_dropped bigint;
    access_dropped  bigint;
begin
    select coalesce(
             (select i.org_id from installation i),
             (select o.id from organizations o order by o.created_at, o.id limit 1)
           )
      into home;

    if home is not null then
        update secrets       set org_id = home where org_id is null;
        update secret_access set org_id = home where org_id is null;
        return;
    end if;

    delete from secrets       where org_id is null;
    get diagnostics secrets_dropped = row_count;
    delete from secret_access where org_id is null;
    get diagnostics access_dropped = row_count;

    if secrets_dropped > 0 or access_dropped > 0 then
        raise warning 'Removed % secret(s) and % audit row(s): this database holds no '
                      'organisation to attribute them to. The vault is read by organisation '
                      'from this release on, so they could not have been opened again.',
                      secrets_dropped, access_dropped;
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
alter table secret_access alter column org_id set not null;

drop index if exists secret_access_by_secret;
create index secret_access_by_secret on secret_access (org_id, scope, name, owner, id);
