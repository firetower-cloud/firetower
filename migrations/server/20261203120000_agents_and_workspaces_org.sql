-- `workspaces`, `agents`, `agent_accounts` and their satellites learn which
-- organisation they belong to.
--
-- **Why this is one migration and C2 was two.** `20261202090000` split
-- `events` and `agent_lines` across two releases because they are
-- append-heavy and nobody could say how much they weigh on a long-running
-- installation. These nine tables are the other case: one row per workspace,
-- per subscription, per person-and-agent. The largest of them is bounded by
-- how many worktrees a team has ever cut, which is thousands, not millions.
-- So the whole job — column, backfill, `SET NOT NULL` — fits in one
-- transaction that finishes in milliseconds, and the batched machinery in
-- `crates/ft-server/src/backfill.rs` would be ceremony over an `UPDATE` that
-- touches nothing.
--
-- **The one thing that is the same at any size**, and the reason the columns
-- below are added bare: a column added with a *non-constant* default rewrites
-- the whole table under an ACCESS EXCLUSIVE lock, on every Postgres version.
-- Nullable with no default is a catalogue-only change. The three steps stay
-- in that order here because the order is what makes it safe, not because
-- these tables need it to be.

-- ── 1. the columns ──────────────────────────────────────────────────────

alter table workspaces                add column org_id text;
alter table workspace_repos           add column org_id text;
alter table agents                    add column org_id text;
alter table agent_presence            add column org_id text;
alter table agent_accounts            add column org_id text;
alter table agent_account_limits      add column org_id text;
alter table agent_account_switches    add column org_id text;
alter table agent_control_preferences add column org_id text;
alter table agent_fallbacks           add column org_id text;

-- ── 2. where each one's organisation comes from ─────────────────────────
--
-- Each route is the shortest one that is **not null**, which is the whole of
-- the choice. A nullable route needs a second answer for the rows it misses,
-- and a backfill with a fallback is a backfill with a branch nobody tests.
--
--   workspaces                → hosts                  via host_id
--   workspace_repos           → workspaces             via workspace_id
--   agents                    → users                  via user_id
--   agent_presence            → hosts                  via host_id
--   agent_accounts            → users                  via user_id
--   agent_account_limits      → agent_accounts         via account_id
--   agent_account_switches    → sessions → users       via session_id
--   agent_control_preferences → users                  via user_id
--   agent_fallbacks           → sessions → users       via session_id
--
-- **`workspaces` goes through its host, not through `created_by`.**
-- `docs/global-uniques.md` named `created_by → principals.org_id` as "the
-- obvious backfill source" and then noted it is nullable for rows predating
-- that column, so it "needs a second answer for those". That is true of
-- `created_by` and avoidable: `workspaces.host_id` has been `not null
-- references hosts(id)` since the table was split out of `sessions`, and
-- `hosts.org_id` has been `not null` since the schema began. One join, no
-- fallback, no rows left behind. That paragraph is corrected in the document.
--
-- The two that go through `sessions` take two hops because `sessions` does
-- not carry `org_id` yet — ticket C1 adds it, and these lose a level when it
-- lands. They are correct as written either way.

update workspaces w
   set org_id = h.org_id
  from hosts h
 where h.id = w.host_id;

update workspace_repos r
   set org_id = w.org_id
  from workspaces w
 where w.id = r.workspace_id;

update agents a
   set org_id = u.org_id
  from users u
 where u.id = a.user_id;

update agent_presence p
   set org_id = h.org_id
  from hosts h
 where h.id = p.host_id;

update agent_accounts a
   set org_id = u.org_id
  from users u
 where u.id = a.user_id;

update agent_account_limits l
   set org_id = a.org_id
  from agent_accounts a
 where a.id = l.account_id;

update agent_account_switches x
   set org_id = u.org_id
  from sessions s
  join users u on u.id = s.user_id
 where s.id = x.session_id;

update agent_control_preferences c
   set org_id = u.org_id
  from users u
 where u.id = c.user_id;

update agent_fallbacks f
   set org_id = u.org_id
  from sessions s
  join users u on u.id = s.user_id
 where s.id = f.session_id;

-- ── 3. and then it is required ──────────────────────────────────────────
--
-- `SET NOT NULL` scans the table to prove there is nothing left. That is why
-- it is here rather than in a second release: the scan is the cost, the
-- tables are small, and a column that is only *usually* filled in is a filter
-- that only usually filters.

alter table workspaces                alter column org_id set not null;
alter table workspace_repos           alter column org_id set not null;
alter table agents                    alter column org_id set not null;
alter table agent_presence            alter column org_id set not null;
alter table agent_accounts            alter column org_id set not null;
alter table agent_account_limits      alter column org_id set not null;
alter table agent_account_switches    alter column org_id set not null;
alter table agent_control_preferences alter column org_id set not null;
alter table agent_fallbacks           alter column org_id set not null;

-- The same foreign key every other org-bearing table carries, so that an
-- organisation cannot be deleted out from under a row that names it, and so
-- that nothing can be written naming an organisation that does not exist.
-- `on delete cascade` matches `hosts`, `users`, `skills` and `projects`:
-- removing an organisation removes what belongs to it.

alter table workspaces                add constraint workspaces_org_id_fkey
    foreign key (org_id) references organizations(id) on delete cascade;
alter table workspace_repos           add constraint workspace_repos_org_id_fkey
    foreign key (org_id) references organizations(id) on delete cascade;
alter table agents                    add constraint agents_org_id_fkey
    foreign key (org_id) references organizations(id) on delete cascade;
alter table agent_presence            add constraint agent_presence_org_id_fkey
    foreign key (org_id) references organizations(id) on delete cascade;
alter table agent_accounts            add constraint agent_accounts_org_id_fkey
    foreign key (org_id) references organizations(id) on delete cascade;
alter table agent_account_limits      add constraint agent_account_limits_org_id_fkey
    foreign key (org_id) references organizations(id) on delete cascade;
alter table agent_account_switches    add constraint agent_account_switches_org_id_fkey
    foreign key (org_id) references organizations(id) on delete cascade;
alter table agent_control_preferences add constraint agent_control_preferences_org_id_fkey
    foreign key (org_id) references organizations(id) on delete cascade;
alter table agent_fallbacks           add constraint agent_fallbacks_org_id_fkey
    foreign key (org_id) references organizations(id) on delete cascade;

-- ── 4. the two keys that meant "per organisation" and did not say so ────
--
-- These are §3 of `docs/global-uniques.md`, the half that was waiting on a
-- column. Both are a *path*, and a path is built from slugs that are only
-- unique within an organisation — `principals_by_slug` and
-- `directories_by_slug` are both `(org_id, slug)`. So `u.kevin.ledger` is a
-- path two organisations can each legitimately have, and a bare `unique
-- (path)` means whichever organisation files one there first wins and the
-- second gets a failed insert on an ordinary act.
--
-- Widening a unique index cannot conflict with the rows already under it:
-- anything unique on `(path)` is unique on `(org_id, path)` by construction.
-- The names are kept, because this is the same claim made properly rather
-- than a different claim — as `skills_by_path` kept its name in
-- `20261201121000_skills_path_per_org.sql`.
--
-- `org_id` leads for that migration's reason: every read that tests a path
-- for equality now carries the organisation, so the pair is the prefix those
-- queries ask for, and the index doubles as an org-wide scan that
-- `(path, org_id)` could not serve.

drop index workspaces_path_unique;
create unique index workspaces_path_unique on workspaces (org_id, path);

drop index agent_accounts_path_unique;
create unique index agent_accounts_path_unique on agent_accounts (org_id, path);

-- ── 5. and the keys that are deliberately left alone ────────────────────
--
-- Listed so nobody works out a second time whether they are bugs. Each is
-- already org-scoped by construction, under the rule in
-- `docs/global-uniques.md` §1 — a ULID, a sequence, or a leading foreign key
-- to a row that is itself org-scoped. Widening one would add a column that
-- refuses nothing and makes every lookup spell out a value it already knows.
--
--   workspaces                 id                            ULID
--   agent_accounts             id                            ULID
--   agent_accounts             (user_id, kind, name)         leads with user_id
--   agent_accounts             (user_id, kind, fingerprint)  leads with user_id
--   agent_accounts_default     (user_id, kind) where default leads with user_id
--   agents                     (user_id, kind)               leads with user_id
--   agent_control_preferences  (user_id, agent, kind)        leads with user_id
--   agent_presence             (host_id, kind)               leads with host_id
--   workspace_repos            (workspace_id, position)      leads with workspace_id
--   agent_account_limits       (account_id, scope)           leads with account_id
--   agent_fallbacks            session_id                    FK to sessions
--   agent_account_switches     id                            bigserial
--   one_account_switch_at_a_time (session_id) where switching leads with session_id
--
-- The GiST path indexes — `workspaces_by_path`, `agent_accounts_by_path` —
-- are not uniqueness claims and keep their shape. They are what `filed_where`
-- reads with `<@`, and putting `org_id` in front would change the plan of
-- every list in the product to buy nothing: the organisation is a filter
-- applied to the handful of rows a subtree match returns, not a way to find
-- them.
--
-- **No new covering indexes.** Every read this ticket scopes already has a
-- selective predicate of its own — an id, a path, a user, a host, a session —
-- and `org_id` narrows what that returns rather than finding it. On every
-- installation that exists today one organisation's rows *are* the table, so
-- an index leading with `org_id` would be a second copy of the heap that
-- never improves a plan. The two widened uniques above are the exception
-- because they are a correctness fix, not a read path.
