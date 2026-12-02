-- Which project an artifact was published from.
--
-- A stamp, written once at publication beside the pair already in this table,
-- and never updated. `20261023120000_artifacts.sql` explains why the existing
-- pair is text rather than a key: `reclaim.rs` deletes a workspace within a
-- minute of its last session ending and the cascade takes its sessions with
-- it, so `from_session_id` resolves to nothing for most rows and
-- `from_workspace_name` is what survives. Everything below follows from that.
--
-- **The live chain cannot answer this on its own.**
--
--     artifacts.from_session_id → sessions.id → sessions.workspace_id
--                                             → workspaces.project_id
--
-- `from_session_id` carries no foreign key and `sessions.workspace_id` is
-- `on delete cascade`, so that join silently drops every artifact whose
-- workspace has been ended — which is the long tail, and exactly the content
-- a project page exists to gather up. A stamp is the only thing that keeps
-- answering after the workspace is gone.
--
-- ## Two columns, and each is a different kind of fact
--
-- `from_project_id` is a **live relation**. `on delete set null` is the same
-- release rule `workspaces.project_id` already carries: deleting a project
-- frees what points at it rather than deleting it, enforced by the database
-- so no code path can forget. See D6 in `20261130120000_projects.sql`.
--
-- `from_project_name` is **Recorded** — §2 of `docs/paths-and-ownership.md`,
-- where "a record of the past does not change hands". An id alone would make
-- the artifact forget it was ever Acme's the moment Acme was deleted, and
-- artifacts outliving projects is the whole premise. The name is the
-- survivor, in the same shape `from_workspace_name` already is.
--
-- A project is Placed and an artifact is Placed, and neither grants through
-- the other. An artifact is born at its owner's own root rather than in the
-- workspace's directory, so a project's artifacts do **not** share the
-- project's audience: every read of these columns goes through
-- `access::filed_where` on the artifact's own path.
--
-- ## There is no backfill, and there will not be one
--
-- `from_project_id` means *the project this artifact was published from* — a
-- fact about a moment. A backfill cannot know that. It could only read where
-- the workspace sits **now** and write that down as history, so any workspace
-- that has changed project since would have its old artifacts relabelled with
-- a project they were never published from. That is not a gap being filled,
-- it is a fact being invented, and nothing downstream could tell a stamp from
-- a guess afterwards.
--
-- Null is the honest value for an artifact published before anything recorded
-- this. It says "not known", which is true; a backfilled id would say
-- "known", which would not be. So existing rows stay null permanently, and
-- the argument does not expire — it will be as wrong in six months.

alter table artifacts
    add column from_project_id   text references projects(id) on delete set null,
    add column from_project_name text;

-- "What did this project's workspaces make", which is the only question these
-- columns are asked. Mirrors `artifacts_by_session` beside it.
create index artifacts_by_project on artifacts (from_project_id);

comment on column artifacts.from_project_id is
  'The project the publishing workspace was in at the moment this was published. Released, not deleted, when that project goes: artifacts outlive projects. Null when it was published outside any project, or before this column existed.';

comment on column artifacts.from_project_name is
  'What that project was called when this was published. Recorded, so it still answers after the project is deleted. Never updated — a rename does not rewrite history.';
