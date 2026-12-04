-- `connectors` learns which organisation it belongs to.
--
-- **The key, not the value.** `secrets` has carried `org_id` since
-- `20261202140000_vault_per_org.sql` and is under a policy, so no stored
-- credential crosses an organisation today. What crosses is the *name* a
-- credential is filed under. `connectors::credential_key` resolves it with
--
--     SELECT min(o.skill_id)
--       FROM connectors c JOIN connectors o ON o.url = c.url
--      WHERE c.skill_id = $1
--
-- and `library.rs` asks the same question of the whole table. The sharing is
-- deliberate and has to stay: Anthropic's own catalogue has a `slack` plugin
-- and a `business` plugin that both point at `mcp.slack.com`, and keying the
-- vault on the bundle made that two authorizations and two tokens for one
-- account — adding the second showed "Connect" on a server you had just
-- connected. It was written when an installation had one organisation, and
-- `connectors` has no `org_id`, so the `min()` ranges over every
-- organisation's rows.
--
-- **The sharp end is data loss, not disclosure.** With two organisations both
-- holding a connector at `mcp.slack.com`, both file their tokens under the
-- lower of the two skill ids. Organisation A deleting its connector moves the
-- `min()` — and organisation B's vault entry, which is still there and still
-- theirs, is looked for under a name nothing wrote. Nothing announces it.
-- Scoping the `min()` to an organisation is a prerequisite for there ever
-- being a second one.
--
-- **On a single-organisation installation the key does not move**, which is
-- the property that makes this safe to land rather than a migration of every
-- stored connector credential. Every `connectors` row has the same `org_id`,
-- so `o.org_id = c.org_id` is true for exactly the pairs `o.url = c.url`
-- already matched and the `min()` is over the same set. Measured rather than
-- argued: `connectors::tests::the_key_is_unchanged_for_a_single_organisation`
-- runs the statement this replaces beside the one that replaces it, over a
-- fixture where bundles really do share addresses, and the two agree for
-- every bundle. So no vault entry needs moving and none is orphaned.
--
-- **Size.** One row per plugin that declares a server — tens on a large
-- installation, and bounded by the plugins somebody has imported rather than
-- by anything that grows with use. Column, backfill and `set not null` go in
-- one transaction that finishes in milliseconds on any installation that will
-- ever exist, which is what lets this follow the shape
-- `20261205120000_connector_pending_org.sql` took rather than the staged
-- backfill `events` and `agent_lines` needed.
--
-- The column still goes on **nullable with no default**, because that part is
-- true at any size: a column added with a non-constant default rewrites the
-- whole table under an ACCESS EXCLUSIVE lock, on every Postgres version.

alter table connectors add column org_id text;

-- One hop, through the bundle the connector hangs off.
--
-- `connectors.skill_id` is `primary key references skills(id) on delete
-- cascade`, and `skills.org_id` has been `not null` since that table was
-- created — so this cannot leave a row behind, which is what lets
-- `set not null` follow it immediately rather than waiting for a background
-- backfill.
--
-- Through `skills` rather than through the person who imported the bundle
-- because that is what the foreign key points at: a connector belongs to a
-- bundle, and resolving through a table the key does not name would be a
-- second answer waiting to disagree with the first.
update connectors c
   set org_id = k.org_id
  from skills k
 where k.id = c.skill_id;

-- Anything the join could not reach is a connector whose bundle is gone,
-- which nothing can read or authorize either. There is no such row — the
-- `skill_id` foreign key cascades — and deleting is still the right answer
-- for one, because the alternative is a `set not null` that fails an
-- unattended upgrade over a bundle somebody removed.
delete from connectors where org_id is null;

alter table connectors alter column org_id set not null;

-- The same foreign key every other org-bearing table carries, so that an
-- organisation cannot be deleted out from under a row that names it, and so
-- that nothing can be written naming an organisation that does not exist.
alter table connectors add constraint connectors_org_id_fkey
    foreign key (org_id) references organizations(id) on delete cascade;

-- ── and the policy, because the catalogue loop has already run ─────────
--
-- `20261206120000_row_level_security.sql` puts `enable row level security`
-- and the `org_isolation` policy on every table carrying `org_id`, found in
-- the catalogue rather than from a list — which makes the set total *at the
-- moment it runs*. A table that gains an organisation afterwards is not
-- covered by it and never will be, so every migration that adds an `org_id`
-- from here on carries this block. `isolation::rls::
-- every_org_bearing_table_is_under_a_policy` is the test that says so on the
-- day it is forgotten rather than on the day somebody notices.
--
-- Written out character for character the way that migration writes it,
-- including `nullif(…, '')`: a `set local` of a custom setting reverts to the
-- empty string at the commit rather than unsetting, so without it a
-- connection that had carried an organisation and then skipped the preamble
-- would be asking `org_id = ''`. That matches nothing only for as long as no
-- organisation is ever called that, and `organizations.id` is free text.
--
-- No `force row level security`, for the reason that migration gives at
-- length: the owner is the role in `DATABASE_URL`, which every
-- deployment-wide read in the product runs as.
alter table connectors enable row level security;

do $$
begin
    if not exists (
        select 1
          from pg_policy p
          join pg_class c on c.oid = p.polrelid
         where c.relname = 'connectors'
           and c.relnamespace = current_schema()::regnamespace
           and p.polname = 'org_isolation'
    ) then
        create policy org_isolation on connectors
            using (org_id = nullif(current_setting('firetower.org_id', true), ''));
    end if;
end
$$;

-- **No index on `org_id`, and that is deliberate rather than forgotten.**
-- This table is read by `skill_id`, which is its primary key, and scanned
-- whole by the two queries that resolve a shared credential key. It holds one
-- row per imported plugin that declares a server, so both of those are a scan
-- of tens of rows that an index would not improve and would only have to be
-- kept. The one query that gains a column in its join —
-- `connectors::credential_key` — joins `url` to `url`, which has no index
-- either and for the same reason.
