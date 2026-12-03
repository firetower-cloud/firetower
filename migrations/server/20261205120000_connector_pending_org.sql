-- `connector_pending` learns which organisation the authorization is for.
--
-- **The callback is unauthenticated by construction.** A person arrives back
-- from GitHub having been somewhere else entirely: no session cookie, no
-- bearer token, no principal. So the one route in this product that finishes
-- a connection had no way to say which organisation it was finishing it for,
-- and resolved the installation's instead — correct while there is one
-- organisation, and silently wrong the moment there are two. The failure mode
-- is a customer's GitHub credential sealed into somebody else's vault.
--
-- The organisation is available, just not there: `connector_pending` already
-- records `owner`, and that row is written by `POST /connectors/{id}/connect`,
-- which *does* have a principal. This carries it across the gap the browser
-- opens.
--
-- **Not a second way to resolve an organisation.** `docs/org-scoping.md` is
-- explicit that there is one, and this is not another — it is the answer that
-- resolver already gave, written down at the moment it was proven and read
-- back a few seconds later. The alternative is resolving it again on the far
-- side with nothing to resolve it from.
--
-- **Size.** One row per press of Connect that has not come back yet, and they
-- are swept by age. Column, backfill and `SET NOT NULL` go in one transaction
-- that finishes in milliseconds on any installation that will ever exist.
--
-- The column still goes on **nullable with no default**, because that part is
-- true at any size: a column added with a non-constant default rewrites the
-- whole table under an ACCESS EXCLUSIVE lock, on every Postgres version.

alter table connector_pending add column org_id text;

-- One hop, through the person who pressed Connect.
--
-- `owner` is `not null references principals(id)`, and `principals.org_id`
-- has been `not null` since that table was created — so this cannot leave a
-- row behind, which is what lets `set not null` follow it immediately rather
-- than waiting for a background backfill the way `events` and `agent_lines`
-- must.
--
-- Through `principals` rather than `users` because that is what the column
-- points at: a connector is authorized by a person today, and resolving
-- through a table the foreign key does not name would be a second answer
-- waiting to disagree with the first.
update connector_pending p
   set org_id = pr.org_id
  from principals pr
 where pr.id = p.owner;

-- Anything the join could not reach is an authorization whose owner is gone,
-- which the callback could not finish either. There is no such row — the
-- `owner` foreign key cascades — and deleting is still the right answer for
-- one, because the alternative is a `set not null` that fails a migration
-- over a half-finished browser redirect.
delete from connector_pending where org_id is null;

alter table connector_pending alter column org_id set not null;

-- The same foreign key every other org-bearing table carries, so that an
-- organisation cannot be deleted out from under a row that names it, and so
-- that nothing can be written naming an organisation that does not exist.
alter table connector_pending add constraint connector_pending_org_id_fkey
    foreign key (org_id) references organizations(id) on delete cascade;

-- No index on `org_id`, and that is deliberate rather than forgotten. This
-- table is read by `state`, which is its primary key, and swept by `at`,
-- which has one. Nothing filters it by organisation — the callback knows the
-- state and reads the organisation *off* the row rather than narrowing to it.
-- `connector_pending.state` stays globally unique for the reason
-- `docs/global-uniques.md` gives: it is matched on the way back from a
-- provider that knows nothing about organisations.
