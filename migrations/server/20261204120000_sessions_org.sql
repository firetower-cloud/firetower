-- `sessions` learns which organisation it belongs to, and its number starts
-- counting per organisation instead of off one global sequence.
--
-- **Two jobs, one migration, because the second needs the first.** A session
-- reached an organisation only through `user_id`, so every scoped read had to
-- join `users` or `workspaces` to find out whose it was. Denormalising the
-- column is the ordinary half. The numbering is the half with a product
-- consequence: `number` came from `nextval('session_number_seq')`, one counter
-- for the whole installation, so the second organisation to start work would
-- see `#1`, `#7`, `#23` — gaps that read as broken and that leak the order of
-- magnitude of somebody else's activity.
--
-- **Size.** One row per agent run, alongside one `workspaces` row per
-- worktree — the same shape C3's nine tables are, not the append-heavy shape
-- `events` and `agent_lines` are. So column, backfill and `SET NOT NULL` go
-- in one transaction that finishes in milliseconds, and the batched machinery
-- in `crates/ft-server/src/backfill.rs` would be ceremony over an `UPDATE`
-- that touches nothing on every installation that exists.
--
-- The columns still go on **nullable with no default**, because that part is
-- true at any size: a column added with a non-constant default rewrites the
-- whole table under an ACCESS EXCLUSIVE lock, on every Postgres version.

-- ── 1. the columns ──────────────────────────────────────────────────────

alter table sessions            add column org_id text;
alter table session_controls    add column org_id text;
alter table skill_pins          add column org_id text;
alter table preview_annotations add column org_id text;
alter table deliveries          add column org_id text;
alter table owed_teardowns      add column org_id text;

-- ── 2. where each one's organisation comes from ─────────────────────────
--
-- Each route is the shortest one that cannot be null, which is the whole of
-- the choice — a backfill with a fallback is a backfill with a branch nobody
-- tests.
--
--   sessions            → users     via user_id      (not null since the schema began)
--   session_controls    → sessions  via session_id
--   skill_pins          → sessions  via session_id
--   preview_annotations → sessions  via session_id
--   deliveries          → sessions  via to_session
--   owed_teardowns      → hosts     via host_id
--
-- **`sessions` goes through `user_id`, not through `workspace_id`.** Both are
-- `not null` and both now reach an organisation in one hop, so either would
-- fill every row. `user_id` is the one that has always been there — the
-- workspace was split out of `sessions` in `20260828120000_workspaces.sql`,
-- and `workspaces.org_id` is itself a fortnight old — and it is the route the
-- rest of the schema already took: `20261202090000` backfills `agent_lines`
-- through `sessions → users`, and `20261203120000` does the same for
-- `agent_account_switches` and `agent_fallbacks`. One answer, arrived at the
-- same way everywhere, is worth more than the shorter join.
--
-- The two agree by construction in any case: `Db::insert_session` refuses to
-- file a workspace on a host outside the caller's organisation, so a session
-- cannot be owned by a person in one organisation and run in another's
-- worktree.
--
-- **`owed_teardowns` goes through its host**, because it has no session to go
-- through. It deliberately outlives the `sessions` row — that is the whole
-- reason it exists, so a machine that was away when a workspace was purged is
-- still told to destroy the directory — and its `session_id` is therefore not
-- a foreign key. `host_id` is, and `hosts.org_id` has never been nullable.

update sessions s
   set org_id = u.org_id
  from users u
 where u.id = s.user_id;

update session_controls c
   set org_id = s.org_id
  from sessions s
 where s.id = c.session_id;

update skill_pins p
   set org_id = s.org_id
  from sessions s
 where s.id = p.session_id;

update preview_annotations a
   set org_id = s.org_id
  from sessions s
 where s.id = a.session_id;

update deliveries d
   set org_id = s.org_id
  from sessions s
 where s.id = d.to_session;

update owed_teardowns t
   set org_id = h.org_id
  from hosts h
 where h.id = t.host_id;

-- ── 3. and then it is required ──────────────────────────────────────────
--
-- `SET NOT NULL` scans the table to prove there is nothing left. The scan is
-- the cost, these tables are small, and a column that is only *usually*
-- filled in is a filter that only usually filters.

alter table sessions            alter column org_id set not null;
alter table session_controls    alter column org_id set not null;
alter table skill_pins          alter column org_id set not null;
alter table preview_annotations alter column org_id set not null;
alter table deliveries          alter column org_id set not null;
alter table owed_teardowns      alter column org_id set not null;

-- The same foreign key every other org-bearing table carries, so that an
-- organisation cannot be deleted out from under a row that names it, and so
-- that nothing can be written naming an organisation that does not exist.
-- `on delete cascade` matches `hosts`, `users`, `skills`, `projects` and the
-- nine tables C3 scoped.

alter table sessions            add constraint sessions_org_id_fkey
    foreign key (org_id) references organizations(id) on delete cascade;
alter table session_controls    add constraint session_controls_org_id_fkey
    foreign key (org_id) references organizations(id) on delete cascade;
alter table skill_pins          add constraint skill_pins_org_id_fkey
    foreign key (org_id) references organizations(id) on delete cascade;
alter table preview_annotations add constraint preview_annotations_org_id_fkey
    foreign key (org_id) references organizations(id) on delete cascade;
alter table deliveries          add constraint deliveries_org_id_fkey
    foreign key (org_id) references organizations(id) on delete cascade;
alter table owed_teardowns      add constraint owed_teardowns_org_id_fkey
    foreign key (org_id) references organizations(id) on delete cascade;

-- ── 4. the number counts per organisation ───────────────────────────────
--
-- `docs/global-uniques.md` listed `sessions.number` as "decide, probably
-- leave", on the grounds that nothing *breaks* when organisation B's first
-- session is `#4817`. The decision went the other way: the number is in the
-- rail, in the workspace name a bare agent falls back to (`Agent 4817`), and
-- in what people call a session to each other. A counter that visibly skips
-- is both a disclosure — the size of the gap is the volume next door — and a
-- thing a customer reasonably reports as a bug.
--
-- One row per organisation, holding the last number handed out. Seeded from
-- each organisation's **current maximum**, so every session that already
-- exists keeps the number it has and the next one continues from there. An
-- organisation with no sessions seeds at zero and its first session is `#1`.
--
-- `left join` rather than an inner one: an organisation that has never
-- started a session still gets a row, and `coalesce` turns its absent maximum
-- into zero. An organisation created *after* this migration has no row at
-- all, which is the case `Db::claim_session_number` upserts.

create table session_numbers (
    org_id      text primary key references organizations(id) on delete cascade,
    -- The last number handed out, not the next one to hand out. The
    -- incrementing statement is `last_number + 1 … RETURNING last_number`, so
    -- what is stored is always a number that has been issued — which makes
    -- the seed below `max(number)` and not `max(number) + 1`, and makes an
    -- empty organisation's zero mean "none issued" rather than "zero issued".
    last_number bigint      not null,
    updated_at  timestamptz not null default now()
);

insert into session_numbers (org_id, last_number)
select o.id, coalesce(max(s.number), 0)
  from organizations o
  left join sessions s on s.org_id = o.id
 group by o.id;

-- The sequence goes, and with it the default that read from it. Nothing may
-- insert a `sessions` row without claiming a number through the counter: a
-- default would be a second way to get one, and the second way is the one
-- that is global.
--
-- `drop sequence` would fail while the default still references it, which is
-- why the default is dropped first rather than relying on `cascade` — the
-- cascade would silently drop anything else that had come to depend on it.

alter table sessions alter column number drop default;
drop sequence session_number_seq;

-- `unique (number)` was the global claim and has to go: two organisations
-- counting separately both have a `#1`, and the old constraint refuses the
-- second one on an ordinary act.
--
-- Widening it cannot conflict with the rows already under it — anything
-- unique on `(number)` is unique on `(org_id, number)` by construction — and
-- the pair is still a uniqueness claim worth keeping, because a number that
-- repeats inside one organisation is the failure this ticket is about.
--
-- `org_id` leads for the reason `20261203120000` gives: every read carries
-- the organisation now, so the pair is the prefix those queries ask for, and
-- the index doubles as the org-wide scan `(number, org_id)` could not serve.

alter table sessions drop constraint sessions_number_key;
create unique index sessions_number_per_org on sessions (org_id, number);

-- ── 5. the machine path key, which meant "per organisation" and did not ─
--
-- **Not strictly this ticket, and here because the ticket's own fix cannot
-- be tested without it.** C1 was asked to scope `Db::host_by_name`, which
-- was `WHERE h.name = $1` against a table whose uniqueness claim is
-- `unique (org_id, name)` — so two organisations each with a `build-server`
-- got each other's row. Writing the test for that found that the scenario
-- cannot be created at all: a machine is filed at `u.<slug>.<name>`, both
-- organisations' administrators slug to `admin`, and `hosts_path_unique` is
-- `(path)` with no organisation in it. The second `build-server` is refused
-- by an index before `host_by_name` is ever reached.
--
-- So the scoped lookup and the widened index are one fix in two halves, and
-- shipping the first without the second would be a filter guarding a case
-- the schema still refuses.
--
-- `docs/global-uniques.md` §3 already judged this one **"Widen."** — "Placed,
-- and `hosts.org_id` exists. Two organisations filing a machine at
-- `d.shared.ci_01` is the ordinary case, not a collision." C3 widened the two
-- it needed, `workspaces_path_unique` and `agent_accounts_path_unique`, and
-- left this one; nobody owned it.
--
-- Widening cannot conflict with the rows already under it: anything unique on
-- `(path)` is unique on `(org_id, path)` by construction. The name is kept,
-- for `20261203120000`'s reason — this is the same claim made properly rather
-- than a different claim.

drop index hosts_path_unique;
create unique index hosts_path_unique on hosts (org_id, path);

-- ── 6. and the keys that are deliberately left alone ────────────────────
--
-- Listed so nobody works out a second time whether they are bugs. Each is
-- already org-scoped by construction, under `docs/global-uniques.md` §1 — a
-- ULID, or a leading foreign key to a row that is itself org-scoped.
--
--   sessions             id                        ULID
--   sessions             (parent_id, spawn_req)    leads with a sessions id
--   session_controls     (session_id, kind)        leads with a sessions id
--   skill_pins           (session_id, skill_id)    leads with a sessions id
--   preview_annotations  id                        ULID
--   deliveries           id                        ULID
--   owed_teardowns       (host_id, session_id)     leads with a hosts id
--
-- **No new covering indexes** beyond the widened unique above, for C3's
-- reason: every read this ticket scopes already has a selective predicate of
-- its own — an id, a workspace, a parent, an owner — and `org_id` narrows
-- what that returns rather than finding it. On every installation that exists
-- today one organisation's rows *are* the table, so an index leading with
-- `org_id` would be a second copy of the heap that never improves a plan.
