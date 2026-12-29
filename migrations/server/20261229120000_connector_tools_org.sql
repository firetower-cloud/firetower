-- `connector_tools` learns which organisation it belongs to.
--
-- **What was wrong, and it is a missing check rather than a leak of
-- anything.** `api::library::connector_tools` answered its cached half with
--
--     SELECT tools, fetched_at FROM connector_tools WHERE skill_id = $1
--
-- against a table with no `org_id`, no policy, and no join to `skills`.
-- Every other route in the connector flow resolves the bundle through
-- `Skills::connector_of` first, which is `WHERE k.id = $1 AND k.org_id = $2`
-- on a scoped handle — so a bundle id from somewhere else is a 404 at the
-- first step. The cached read ran *before* that resolution, deliberately, so
-- that a detail screen does not wait on a round trip to somebody else's
-- server. It therefore skipped the only check in the flow.
--
-- **The content is weak and the oracle is the point.** What comes back is a
-- public MCP server's own published tool list — the same list it gives
-- everybody who connects to it, and nothing a tenant wrote. What a caller
-- could learn from it is whether a given `skills` id **exists in somebody
-- else's organisation**: a bundle next door that somebody had fetched the
-- tools of answered with a list, and an id naming nothing answered with the
-- miss. Two different answers to a question that has to have one.
--
-- The read is fixed in `Skills::tools_of`, which joins `skills` and binds
-- the caller's organisation the way `connector_of` does. This migration is
-- the layer underneath: `org_isolation` on the row itself, so that the
-- backstop's claim — *a statement running as `firetower_tenant` cannot read
-- another organisation's rows* — has one fewer exception nobody wrote down.
--
-- **Why this one and not every inherited table.** `isolation::inventory`
-- enumerates the nineteen tables that reach an organisation only through a
-- foreign key and deliberately does not give them policies in bulk. This one
-- is its org-bearing neighbour's twin and is treated as one:
-- `connector_tools.skill_id` and `connectors.skill_id` are both
-- `primary key references skills (id) on delete cascade`, both hold one row
-- per bundle, and `20261207120000_connectors_org.sql` already made this
-- decision for the other. `connector_clients` is **not** the same shape and
-- is deliberately left alone — its row is filed under the *shared credential
-- key*, which is one row for several bundles and moves with
-- `connectors::credential_key`, so an organisation on it would be a column
-- with two answers.
--
-- **No regression for a single-organisation installation**, which is the
-- standing constraint on this programme. Every `connector_tools` row gets
-- the one organisation every `skills` row already has, the policy then
-- matches on every read, and the statements bind that same organisation.
-- Nothing a self-hoster can observe changes.
--
-- **Size.** One row per connector somebody has pressed into fetching a tool
-- list — tens on a large installation, bounded by the plugins that have been
-- imported rather than by anything that grows with use. Column, backfill and
-- `set not null` go in one transaction that finishes in milliseconds on any
-- installation that will ever exist, which is what lets this follow
-- `20261207120000_connectors_org.sql` rather than the staged backfill
-- `events` and `agent_lines` needed.
--
-- The column still goes on nullable with no default, because that part is
-- true at any size: a column added with a non-constant default rewrites the
-- whole table under an ACCESS EXCLUSIVE lock, on every Postgres version.

alter table connector_tools add column org_id text;

-- One hop, through the bundle the cache hangs off.
--
-- `connector_tools.skill_id` is `primary key references skills (id) on
-- delete cascade`, and `skills.org_id` has been `not null` since that table
-- was created — so this cannot leave a row behind, which is what lets
-- `set not null` follow it immediately rather than waiting for a background
-- backfill. A nullable column here would be worse than none: `org_id =
-- nullif(current_setting(…), '')` is NULL for a null row, which is not true,
-- so such a row would be readable by nobody and removable by nothing —
-- and the first reader to work around that would widen the policy for
-- everybody.
update connector_tools t
   set org_id = k.org_id
  from skills k
 where k.id = t.skill_id;

-- Anything the join could not reach is a cached tool list for a bundle that
-- is gone, which nothing can read or refresh either. There is no such row —
-- the `skill_id` foreign key cascades — and deleting is still the right
-- answer for one, because the alternative is a `set not null` that fails an
-- unattended upgrade.
delete from connector_tools where org_id is null;

alter table connector_tools alter column org_id set not null;

-- The same foreign key every other org-bearing table carries, so that an
-- organisation cannot be deleted out from under a row that names it, and so
-- that nothing can be written naming an organisation that does not exist.
alter table connector_tools add constraint connector_tools_org_id_fkey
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
alter table connector_tools enable row level security;

do $$
begin
    if not exists (
        select 1
          from pg_policy p
          join pg_class c on c.oid = p.polrelid
         where c.relname = 'connector_tools'
           and c.relnamespace = current_schema()::regnamespace
           and p.polname = 'org_isolation'
    ) then
        create policy org_isolation on connector_tools
            using (org_id = nullif(current_setting('firetower.org_id', true), ''));
    end if;
end
$$;

-- **No index on `org_id`, and that is deliberate rather than forgotten.**
-- The same argument `20261207120000_connectors_org.sql` makes for
-- `connectors`: this table is read by `skill_id`, which is its primary key,
-- and the organisation is a second predicate on a lookup that has already
-- found at most one row. An index here would improve nothing and would only
-- have to be kept.
