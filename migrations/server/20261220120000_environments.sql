-- An environment: what a session starts *with*, as against what it is and who
-- can reach it.
--
-- Three nouns now, and the division is the whole design:
--
--     directory     who can reach this      the path's first two labels
--     project       what this belongs with  `workspaces.project_id`
--     environment   what this starts with   `projects.environment_id`
--
-- Today the only answer to "what does a session start with" is the repository
-- it was cut from: `repos.setup`, `repos.env_file` and the variables at
-- `repo:<id>` in the vault. That answer is one person's — `repos` is the one
-- Placed kind that never moves, always `u/<slug>`, because what opens a
-- repository is the token of whoever connected it — so two people working on
-- one codebase have two rows, two setup scripts and two sets of variables that
-- drift. There has been no way to say "this is how *we* start", and
-- repository-level variables are on a deprecation path because of it.
--
-- So an environment is a standalone object: named, persisted, reusable, and
-- **pointed at** by a project rather than owned by one. Many projects may
-- point at one — that is the point of the object, and it is why there is no
-- unique constraint on `projects.environment_id` below.
--
-- ## Placed, and filed under an existing root — never as a new one
--
-- §2 of `docs/paths-and-ownership.md` requires every new table to be
-- classified as Placed, Attached or Recorded, and calls getting that wrong the
-- most common mistake in this area. An environment is **Placed**: it is a
-- thing somebody makes, names, lists, shares with a team and files in a
-- directory, so "may I see this environment" is answered by
-- `access::filed_where` — the one blessed predicate — rather than by a fourth
-- access concept a future reviewer has to notice is missing.
--
-- It is not Attached, though it is tempting: it hangs off nothing. A project
-- points at it and so may twenty others, so there is no parent to move with,
-- and a thing with several referrers and no owner is exactly what a path is
-- for. It is not Recorded: it is edited, and a record of the past is not.
--
-- It gets what every Placed row gets: `path ltree not null`, a GiST index,
-- `extra_perms`, and `created_by` pointing at `principals` so the record of
-- who made it survives them leaving.
--
-- **The unique index is `(org_id, path)` and not `(path)`.** The ADR lists
-- eight tables still carrying the narrower one and says plainly not to copy
-- them: a path is unique *within an organisation*, which is as far as it ever
-- has to be, and `unique (path)` refuses the second organisation's
-- `d.shared.ci` as a hard failure on an ordinary act. Widening costs nothing
-- and can never conflict, because anything unique on `(path)` is unique on
-- `(org_id, path)` by construction. The **GiST index stays on `path` alone**:
-- it enforces nothing, it is what `filed_where` reads with `<@`, and putting a
-- column in front of a subtree test would change the plan of every list in the
-- product to buy nothing.
--
-- **An environment never creates a permission root and never appears in one.**
-- `u.kevin.acme_ci` is three labels, so `subpath(path, 0, 2)` is `u.kevin`.
-- Nothing here grants anything; an access check written *against an
-- environment* would be the bug §8 documents five times over.
--
-- ## Why the link from a project is a foreign key and not a path segment
--
-- The tree could have carried it — `u.kevin.acme_ci.ledger_rounding` — and
-- that is rejected for the three reasons `20261130120000_projects.sql` gives
-- for the same question, plus one of this object's own:
--
--   * a project's path is its identity and carries a unique index, so
--     renaming an environment would rewrite every path underneath it;
--   * an environment holding no projects would have no representation at all,
--     and an empty one has to exist — you make one first and point at it
--     after;
--   * there would be nowhere to hang a setup script;
--   * and the one that is specific to this object: **a path segment is a
--     tree and this is a many-to-many-shaped fact flattened to many-to-one.**
--     Twenty projects point at one environment. A path can express a project
--     being *inside* an environment; it cannot express twenty of them being
--     inside one without putting the environment above the permission root,
--     which there is no room for — the first two labels are the whole of the
--     permission and nothing may sit above them.
--
-- ## `on delete set null`, and what it is instead of
--
-- Deleting an environment **releases** the projects pointing at it. The three
-- candidates and why this one:
--
--   * `on delete restrict` would make somebody unpick twenty projects before
--     they may throw away a thing none of them has to have. A project with no
--     environment is the ordinary state — it is what every project is today —
--     so there is nothing to protect;
--   * `on delete cascade` would delete the projects, which is absurd: an
--     environment is configuration a project *refers to*, not a container it
--     lives in. Nobody deleting a stale CI environment means to delete the
--     work;
--   * `on delete set null` says the release rule in the database, where no
--     code path can forget it. Nothing in those projects stops, and none of
--     them move; their next session starts the way it did before the
--     environment existed.
--
-- This rests on the same load-bearing fact `20261130120000_projects.sql`
-- records for D6: **an environment is referenced by `id`, never by path.** A
-- ULID is never reused by anything, so there is nothing to go stale and
-- nothing to dangle. **If a future change ever makes anything reference an
-- environment by path** — a worker reading `d.backend.acme_ci` out of a
-- session frame, say — that stops being true and deletion has to be revisited
-- before the change lands.
--
-- ## D3 — a project may only point at an environment under its own root
--
-- `subpath(environment.path, 0, 2) = subpath(project.path, 0, 2)`, enforced on
-- every assignment.
--
-- Without it a project filed in `d.backend` could carry an `environment_id`
-- pointing at `u.kevin.acme_ci`, and every Backend member reading that project
-- would be shown the name of an environment they hold no grant on — and worse
-- than shown: every session in that project would run Kevin's setup script and
-- Kevin's variables, under a name nobody there can open, audit or change. An
-- environment's audience is a superset of the projects that point at it **by
-- construction** rather than by a predicate somebody has to remember to paste
-- in.
--
-- The database cannot express this. `ltree` equality between two tables is not
-- a check constraint, and a trigger would be a second place the rule lives. It
-- is one condition in one statement on the way in — `Environments::select` —
-- and the test named for it is what holds it.
--
-- **Both ends of the rule move**, which is the half that is easy to leave out.
-- `Access::transfer` already clears `workspaces.project_id` when a workspace's
-- root changes (D4); it now also clears `projects.environment_id` when a
-- *project's* root changes, and clears it on the projects left behind when an
-- *environment* moves. Either one left out leaves a live pointer across two
-- roots, which is D3 broken by a move rather than by an assignment.
--
-- ## Names are unique within a permission root
--
-- `unique (org_id, subpath(path, 0, 2), lower(name))`, which is the projects
-- precedent unchanged. Not org-wide, because two people must each be able to
-- have an `Acme` in their own space; case-insensitive, because two
-- environments called `Staging` and `staging` are a mistake being made rather
-- than a distinction being drawn. The same expression that answers who can
-- reach it answers which names it has to be unique among.
--
-- The slug in the path comes from `ft_core::slug`, because `'Acme CI'::ltree`
-- is a syntax error and not a slow query, and carries a discriminator on
-- collision exactly as the ADR prescribes.
--
-- ## The variables are not here
--
-- **The secret is never in the table; the table holds a vault key.** An
-- environment's variables are *Attached* vault secrets at scope
-- `environment:<id>`, `path IS NULL`, which is what attached looks like in the
-- schema — the same shape a repository's variables have at `repo:<id>` today.
-- There is no column for them below and there must never be one.
--
-- They differ from a repository's in one way, and it follows from this object
-- being filable where a repository is not: they are sealed against the
-- **holder** — the person whose root it is, or the directory it is filed in —
-- the way an agent account's credential is, and not against the organisation
-- the way a repository's are. `FiledKind::Repository` is refused by
-- `may_share` by name, so a repository's variables can never change hands and
-- an owner of `''` costs nothing there. An environment's can, so the owner is
-- read back from the row and `Access::transfer` re-seals it. Two things fall
-- out that are worth having: a personal environment's variables are destroyed
-- with their owner by `delete_user`'s `owner = $1`, and a team's are not; and
-- neither appears in the organisation administrator's list of the
-- installation's own credentials, which is where every `owner = ''` secret
-- lands and where a private team's variable names have no business being.
--
-- ## Row-level security is written out here rather than inherited
--
-- `20261206120000_row_level_security.sql` enables RLS and writes
-- `org_isolation` on every table in the schema carrying an `org_id`, chosen by
-- reading the catalogue. That loop ran once, at that version. A table created
-- *after* it is silently outside the perimeter unless it says so itself — so
-- both tables below do, in the shape `20261214120000_invitations.sql` uses.

create table environments (
    id          text primary key,
    org_id      text not null references organizations(id) on delete cascade,

    name        text not null,
    -- What it is for, in a line the list can read. Same field and same limit
    -- as a project's, for the same reason: this is something you describe.
    description text,

    -- **The executable half, and why every write to this table that goes
    -- through `Environments` is gated at `admin` on the directory — and the
    -- one write path that is not.**
    --
    -- The worker runs this under `sh -lc` — a login shell. A shared
    -- environment whose author can set it runs their command in a teammate's
    -- session, and `ft_core::dotenv::check` validates a variable *name* for
    -- syntax only, with no denylist anywhere: `BASH_ENV`, `NODE_OPTIONS`,
    -- `LD_PRELOAD`, `DYLD_INSERT_LIBRARIES`, `PYTHONSTARTUP` and
    -- `GIT_SSH_COMMAND` each execute somebody's code with no setup script
    -- involved at all. So the name of a variable, this script, and the
    -- default repositories below are the same kind of thing as a grant, and
    -- are written at the same level. Values may be written lower down; names
    -- may not. `crates/ft-server/src/environments.rs` is where that is
    -- enforced and says so again.
    setup       text,
    -- Where to write the variables inside the workspace, or null for no file.
    -- A relative path with no `..`, checked where it is written, exactly as
    -- `repos.env_file` is — the worker joins it onto the worktree and would
    -- join `../../.ssh/authorized_keys` just as happily.
    --
    -- Nothing writes the file yet. The column lands now because a feature gets
    -- one migration and the resolver that reads it is the next ticket.
    env_file    text,

    -- `ft_core::ResourcePath` is the only thing that writes one. Three labels
    -- or more: the first two are the permission root this environment sits
    -- under, and the last is `ft_core::slug` of the name, with a discriminator
    -- if that was taken.
    path        ltree not null,
    -- Who made it. A fact, not a permission — nothing reads it to decide
    -- anything, and it survives the row changing hands.
    created_by  text references principals(id),
    -- A few named people on one environment, on top of where it lives.
    -- `filed_where` reads it, and `set_exception` caps it at writer — so an
    -- exception can never reach the `admin` the executable half is written at.
    --
    -- **The gap, stated because the sentence above is otherwise read as a
    -- guarantee.** `api::access::file_items` requires only `Level::Writer` on
    -- the destination — `api/access.rs:996`, one line shared by every filable
    -- kind — so a writer in a directory can create an environment in their own
    -- space, where no directory check applies, and file it in. The `admin` in
    -- `Environments::create` is therefore one door of two, and closing the
    -- other needs a per-kind requirement in the shared filing path rather than
    -- anything in this file. It is not reachable today: no endpoint creates an
    -- environment and none returns an id. `crates/ft-server/src/environments.rs`
    -- carries the full note, including the generic secrets endpoint, which
    -- accepts an arbitrary scope string on `main` as well as here.
    -- That is the right answer rather than a gap: being named on one
    -- environment lets you see it and point a project of your own at it; it
    -- does not let you change what runs in everybody else's.
    extra_perms jsonb not null default '{}',

    created_at  timestamptz not null default now(),
    updated_at  timestamptz not null default now()
);

-- "Everything under this root", which is the question the access check asks.
create index environments_by_path on environments using gist (path);
-- One environment per path, per organisation. What makes the slug need a
-- discriminator. See the header for why this is not `(path)`.
create unique index environments_by_path_exact on environments (org_id, path);
-- The GIN index both `extra_perms` clauses of `filed_where` lead with.
create index environments_extra_perms on environments using gin (extra_perms);
-- Per permission root, case-insensitively. Not org-wide: two people each
-- having an `Acme` is the ordinary case, not a collision.
create unique index environments_by_name
    on environments (org_id, subpath(path, 0, 2), lower(name));
create index environments_by_creator on environments (created_by);

alter table environments enable row level security;
create policy org_isolation on environments
    using (org_id = nullif(current_setting('firetower.org_id', true), ''));

comment on table environments is
  'What a session starts with, as against what it is and who can reach it. Placed, filed under an existing root, never a permission root of its own, and never holding a secret — the variables are vault rows at scope environment:<id>.';

-- ── the repositories an environment brings ──────────────────────────────
--
-- A child table rather than a `jsonb` array of ids, for the reason
-- `workspace_repos` is one: the order matters (the first checkout is the one
-- the agent starts in), and a foreign key is what makes a disconnected
-- repository leave rather than linger as an id nothing resolves.
--
-- **`repo_id`, which is what a checkout is named by** — `ft_core::NewCheckout`
-- and `workspace_repos.repo_id` both. It is also the part of this feature with
-- a known seam, and it is written here rather than designed around: `repos` is
-- personal and `unique (org_id, remote, path)`, so two people on one codebase
-- hold two rows for one remote. An environment shared through a directory
-- therefore names *somebody's* row. The resolver that turns this into a
-- session's checkouts has to go through `repos.remote` to find the asker's own
-- row, and that is its ticket rather than this one — but a later change that
-- makes this column mean "the exact row to clone" would be wrong, and this
-- comment is what should stop it.
create table environment_repos (
    environment_id text not null references environments(id) on delete cascade,
    -- First is the one the agent starts in, as in `workspace_repos`.
    position       integer not null,
    repo_id        text not null references repos(id) on delete cascade,
    -- Carried rather than inherited through the parent, so this table is
    -- inside the row-level-security perimeter in its own right. `org_id` is
    -- what `20261206120000_row_level_security.sql`'s loop looks for, and a
    -- child with no column of its own gets no policy at all.
    org_id         text not null references organizations(id) on delete cascade,

    primary key (environment_id, position)
);

-- One row per repository per environment: a list that holds the same
-- repository twice is a mistake, and two checkouts of one remote in one
-- workspace is not a thing a worktree can do.
create unique index environment_repos_once on environment_repos (environment_id, repo_id);
-- "Which environments bring this repository", for the delete above and for
-- telling somebody what disconnecting one would change.
create index environment_repos_by_repo on environment_repos (repo_id);

alter table environment_repos enable row level security;
create policy org_isolation on environment_repos
    using (org_id = nullif(current_setting('firetower.org_id', true), ''));

comment on table environment_repos is
  'The repositories an environment brings, in order. Named by repos.id, which is one person''s row for a remote — see the migration for the seam that leaves.';

-- ── the link ──────────────────────────────────────────────────────────
--
-- Nullable, because having an environment is the exception rather than the
-- rule: every project today has none and most will keep none. Nothing writes
-- this column from a handler yet — the picker is its own change — and it lands
-- now because a feature gets one migration and the resolver reads the column.
--
-- **No unique constraint, deliberately.** Many projects may point at one
-- environment; that is what the object is for. A unique index here would turn
-- a shared environment into a per-project one with extra steps.
--
-- `on delete set null` is the release rule. See the header.
alter table projects
    add column environment_id text references environments(id) on delete set null;

-- "Which projects would change if this environment did", for the count on an
-- environment's page and for the release above.
create index projects_by_environment on projects (environment_id);

comment on column projects.environment_id is
  'Which environment every session started in this project begins with, if any. Orthogonal to path: pointing at one never moves a project, and deleting an environment releases the projects pointing at it rather than deleting them. Only ever an environment under the project''s own permission root — D3, enforced on assignment.';
