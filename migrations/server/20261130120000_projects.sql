-- A project: what a workspace belongs *with*, as against who can reach it.
--
-- Firetower already answers one of those two questions. Every workspace carries
-- an `ltree` path, and that path *is* the access check — filing a workspace into
-- `d.backend` hands it to that directory and whoever holds a grant there. What
-- there has been no way to say is "these four workspaces are the same piece of
-- work", and the rail has been a flat pile because of it.
--
-- So the two nouns divide cleanly, and the division is the whole design:
--
--     directory   who can reach this      the path's first two labels
--     project     what this belongs with  `workspaces.project_id`
--
-- A workspace can be in a project **and** filed in a directory, and neither
-- fact moves the other. Joining a project leaves a workspace's `path`
-- byte-identical, which is the claim a reviewer should check first.
--
-- ## Placed, and filed under an existing root — never as a new one
--
-- §2 of `docs/paths-and-ownership.md` requires every new table to be classified
-- as Placed, Attached or Recorded, and calls getting that wrong the most common
-- mistake in this area. A project is **Placed**: it carries a path, so "may I
-- see this project" is answered by `access::filed_where` — the one blessed
-- predicate — rather than by a fourth access concept a future reviewer has to
-- notice is missing. It gets what every Placed row gets: `path ltree not null`,
-- a GiST index, a unique index on the path, `extra_perms`, and `created_by`
-- pointing at `principals` so the record of who made it survives them leaving.
--
-- **A project never creates a permission root and never appears in one.**
-- `u.kevin.acme` is three labels, so `subpath(path, 0, 2)` is `u.kevin` —
-- Kevin's own space, which is also the permission root of the workspaces in it.
-- The project occupies the free space the ADR describes below the root, where
-- extra labels are "a name with separators in it, for people to read" and buy
-- nothing and cost nothing. Nothing here grants anything; an access check
-- written *against a project* would be the bug §8 documents five times over.
--
-- ## The link is a foreign key, and deliberately not a path segment
--
-- The tree could have carried the grouping directly —
-- `u.kevin.acme.ledger_rounding` — and that was rejected for three reasons
-- worth writing down, because it is the obvious idea:
--
--   * a workspace's path is its identity and carries a unique index, so a
--     project rename would rewrite every path underneath it. That is exactly
--     what the ADR warns about for directory renames, and why a directory's
--     slug is derived once and never again;
--   * a project holding no workspaces would have no representation at all, and
--     an empty project has to exist — you make one first and fill it after;
--   * there would be nowhere to hang a description.
--
-- So the project is Placed and has a path; the workspace→project link is a
-- nullable foreign key. Both halves are load-bearing and they are not the same
-- mechanism.
--
-- ## D3 — a workspace may only join a project under its own permission root
--
-- `subpath(project.path, 0, 2) = subpath(workspace.path, 0, 2)`, enforced on
-- every assignment.
--
-- Without it a workspace filed in `d.backend` could carry a `project_id`
-- pointing at `u.kevin.acme`, and every Backend member reading that workspace
-- would be shown the name of a project they hold no grant on. A project's
-- visibility is therefore a subset of its workspaces' by construction, rather
-- than by a predicate somebody has to remember to paste in — and the same rule
-- is why `Access::transfer` clears `project_id` when a workspace's root
-- changes: leaving your space leaves your folders.
--
-- The database cannot express this. `ltree` equality between two tables is not
-- a check constraint, and a trigger would be a second place the rule lives.
-- It is one condition in one statement on the way in, and the test named for it
-- is what holds it.
--
-- ## D6 — a project may be deleted while it still holds workspaces
--
-- A directory may not. The difference is not a double standard and it is not
-- about how dangerous each is; it is about what can be left pointing at the
-- dead row.
--
-- **A directory refuses while anything is filed in it** because a directory
-- slug is *reusable*. `delete_directory` requiring emptiness is the whole of
-- what makes that safe: nothing can be pointing at `d.backend` at the moment it
-- dies, so the next `Backend` cannot inherit the last one's things. The ADR
-- says plainly that the exemption "rests entirely on `delete_directory`
-- requiring emptiness", and a force-delete added later would break it silently.
--
-- **A project is referenced by `id`, never by path.** `workspaces.project_id`
-- points at `projects.id`, which is a ULID and is never reused by anything. So
-- there is nothing to go stale, nothing to dangle, and no reason to make
-- somebody empty a folder before they may throw it away. `on delete set null`
-- below is the release rule itself: deleting a project frees its workspaces
-- rather than deleting them, and the database says so, so no code path can
-- forget it. Nothing in a workspace stops, and none of them move.
--
-- **This is load-bearing.** If a future change ever makes anything reference a
-- project *by path* — a worker reading `u.kevin.acme` out of a session, say —
-- D6 stops being true and project deletion has to be revisited before that
-- change lands.
--
-- ## Names are unique within a permission root
--
-- `directories_by_name` is `unique (org_id, lower(name))` with the written
-- argument that "two teams called `Backend` and `backend` are a mistake being
-- made, not a distinction being drawn". That reasoning applies here unchanged —
-- but it cannot be org-wide, because two people must each be able to have a
-- project called `Acme` in their own space. So uniqueness is per permission
-- root, which is `subpath(path, 0, 2)`: the same expression that answers who
-- can reach it answers which names it has to be unique among.
--
-- The slug in the path comes from `ft_core::slug`, because `'Q4 Launch'::ltree`
-- is a syntax error and not a slow query, and carries a discriminator on
-- collision exactly as the ADR prescribes.

create table projects (
    id          text primary key,
    org_id      text not null references organizations(id) on delete cascade,

    name        text not null,
    -- Directories have none, and the difference is the two nouns in miniature:
    -- a project is something you describe, a directory is a boundary you grant
    -- on. Also where a later phase's shared context grows from.
    description text,

    -- `ft_core::ResourcePath` is the only thing that writes one. Three labels
    -- or more: the first two are the permission root this project sits under,
    -- and the last is `ft_core::slug` of the name, with a discriminator if that
    -- was taken.
    path        ltree not null,
    -- Who made it. A fact, not a permission — nothing reads it to decide
    -- anything, and it survives the row changing hands.
    created_by  text references principals(id),
    -- A few named people on one project, on top of where it lives. Same shape
    -- and same meaning as a skill's; `filed_where` reads it.
    extra_perms jsonb not null default '{}',

    created_at  timestamptz not null default now(),
    updated_at  timestamptz not null default now()
);

-- "Everything under this root", which is the question the access check asks.
create index projects_by_path on projects using gist (path);
-- One project per path. What makes the slug need a discriminator.
create unique index projects_by_path_exact on projects (path);
-- The GIN index both `extra_perms` clauses of `filed_where` lead with.
create index projects_extra_perms on projects using gin (extra_perms);
-- Per permission root, case-insensitively. Not org-wide: two people each
-- having an `Acme` is the ordinary case, not a collision.
create unique index projects_by_name
    on projects (org_id, subpath(path, 0, 2), lower(name));
create index projects_by_creator on projects (created_by);

comment on table projects is
  'What a workspace belongs with, as against who can reach it. Placed, filed under an existing root, and never a permission root of its own.';

-- ── the link ──────────────────────────────────────────────────────────
--
-- Nullable, because being in a project is the exception rather than the rule:
-- a workspace is created at the top level and most stay there. Nothing writes
-- this column yet — assignment is its own change — and it lands now because a
-- feature gets one migration and the rail reads the column.
--
-- `on delete set null` is the release rule. See D6 above.
alter table workspaces
    add column project_id text references projects(id) on delete set null;

-- "What is in this project", for the list's count and the project's own page.
create index workspaces_by_project on workspaces (project_id);

comment on column workspaces.project_id is
  'Which project this workspace belongs with, if any. Orthogonal to path: joining or leaving a project never moves a workspace, and deleting a project releases its workspaces rather than deleting them.';
