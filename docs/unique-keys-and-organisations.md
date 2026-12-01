# Unique keys, and which of them know about organisations

Every unique index and primary key in `migrations/server`, sorted by whether a
second organisation would break it.

Written for ticket A4, whose code change is one line of SQL — `skills_by_path`
from `(path)` to `(org_id, path)` — and whose more useful half is this: the
same omission is on six other indexes, and nobody had counted them.

**Why this list is worth having before the org column lands.** A unique index
that is missing an organisation is not a bug today and is a hard, user-visible
failure the day a second organisation exists: two customers creating the same
thing, and the second one simply cannot. It fails at the database, after the
request has been authorised, so it surfaces as a 500 rather than as anything a
person can act on. Every entry below is cheap to fix *before* that and awkward
to find afterwards.

**Widening a unique index can never introduce a conflict.** Anything unique on
`path` is still unique on `(org_id, path)`, so no existing row can fail the new
index and nothing is rewritten. That is why group 1 is risk-free work that can
land at any time, independently of the rest of multi-tenancy.

---

## 1. Global, on a table that already has `org_id` — fixable today

These are the exact shape of the A4 bug: the table carries `org_id`, a sibling
index beside it is already org-scoped, and this one was missed. No dependency
on anything in slices B–F.

| index | table | key today | should be | the sibling that proves it was an omission |
|---|---|---|---|---|
| `skills_by_path` | `skills` | `(path)` | `(org_id, path)` | `skills_slug` is `(org_id, slug)` — **fixed by A4** |
| `roles_by_path` | `roles` | `(path)` | `(org_id, path)` | `roles_slug` is `(org_id, slug)` |
| `agent_teams_by_path` | `agent_teams` | `(path)` | `(org_id, path)` | `agent_teams_slug` is `(org_id, slug)` |
| `projects_by_path_exact` | `projects` | `(path)` | `(org_id, path)` | `projects_by_name` is `(org_id, subpath(path,0,2), lower(name))` |
| `artifacts_by_path` | `artifacts` | `(path)` | `(org_id, path)` | `artifacts` carries `org_id`; `artifacts_slug` is owner-scoped only |
| `hosts_path_unique` | `hosts` | `(path)` | `(org_id, path)` | `hosts` has `unique (org_id, name)` |
| `roles_author_key` | `roles` | `(subpath(path, 0, nlevel(path) - 1), author_key)` | prefix with `org_id` | its own comment says "unique within the parent path, never globally" |

**The collision is not exotic.** A path is `u/<slug>/<thing>`, and
`principals_by_slug` is `(org_id, slug)` — slugs are unique *per organisation*.
So two organisations that each have a `kevin` generate the same `u.kevin.*`
paths, and every index in this table refuses the second one. The first two
customers who share a common first name are enough.

`roles_author_key` is the subtle one: it is keyed on a *derived* path prefix
rather than on `path`, so a sweep that greps for `(path)` misses it.

## 2. Global, on a table with no `org_id` yet — blocked on B and C

Nothing to do here until the column exists. Listed so that whoever adds the
column widens the key in the same migration rather than discovering this later.

| index / key | table | key today | note |
|---|---|---|---|
| primary key | `secrets` | `(scope, name, owner)` | **The highest-value one.** The vault. Two organisations with a secret of the same name in the same scope are one row. Slice C. |
| `secrets_path_unique` | `secrets` | `(path) where path is not null` | same table, same migration |
| primary key | `settings` | `(key)` | install-wide settings are a single global namespace. Slice B. |
| `workspaces_path_unique` | `workspaces` | `(path)` | slice C |
| `agent_accounts_path_unique` | `agent_accounts` | `(path)` | slice C |
| `unique (kind, git_host, label)` | `git_connections` | `(kind, git_host, label)` | two organisations each adding `github.com` labelled `work` collide. Also: the `builtin` row is seeded once by migration and would need to be per-organisation. |

`git_connections` is the one worth deciding deliberately rather than
mechanically, because of that seeded `builtin` row — widening the key means
either one built-in row per organisation or a null org meaning "everyone's".

## 3. Safe as they are — keyed on something that is already scoped

No change needed, now or later. Each of these is keyed on a parent id that is
itself either org-scoped or person-scoped, so the key cannot repeat across
organisations without the parent repeating first.

`events (host_id, seq)` · `agent_presence (host_id, kind)` ·
`owed_teardowns (host_id, session_id)` · `session_repos (session_id, position)` ·
`agent_lines (session_id, line_no)` · `session_controls (session_id, kind)` ·
`skill_pins (session_id, skill_id)` · `consumption_events (session_id, turn_id, model)` ·
`one_account_switch_at_a_time (session_id)` · `sessions_spawn_req (parent_id, spawn_req)` ·
`agents (user_id, kind)` · `git_identities (user_id, provider)` ·
`agent_control_preferences (user_id, agent, kind)` · `agent_accounts_default (user_id, kind)` ·
`skill_defaults_one (user_id, skill_id, coalesce(repo_id, ''))` ·
`team_members (team_id, user_id)` · `agent_teams_one_lead (team_id) where parent_id is null` ·
`grants (directory_id, subject_kind, subject_id)` ·
`skill_versions (skill_id, version)` · `skill_files (version_id, path)` ·
`component_off (skill_id, person_id, path)` ·
`artifact_versions (artifact_id, n)` · `artifact_files (version_id, path)` ·
`update_steps (run_id, position)` · `schedule_runs_occurrence (schedule_id, fire_at)` ·
`marketplace_entries (marketplace_id, slug)`

**"Safe" here means the key cannot collide. It does not mean the table can be
queried without an organisation filter.** Those are different problems: this
document is about uniqueness, and the 584 call sites are about visibility. A
row in `agent_lines` cannot collide across organisations and can absolutely be
*read* by the wrong one. That is slices B through D, not this list.

## 4. Already correct

For completeness, the ones that already carry the organisation:
`users_by_email (org_id, lower(email))` · `users unique (org_id, username)` ·
`principals_by_slug (org_id, slug)` · `principals_id_org (id, org_id)` ·
`teams_by_name (org_id, lower(name))` · `teams_everyone (org_id) where everyone` ·
`directories_by_name (org_id, lower(name))` · `directories_by_slug (org_id, slug)` ·
`hosts unique (org_id, name)` · `repos unique (org_id, remote)` ·
`repos_org_id_remote_path_key (org_id, remote, path)` · `skills_slug (org_id, slug)` ·
`skills_one_name_per_owner (org_id, subpath(path, 0, 2), name)` ·
`roles_slug (org_id, slug)` · `agent_teams_slug (org_id, slug)` ·
`projects_by_name (org_id, subpath(path, 0, 2), lower(name))` ·
`marketplaces unique (org_id, url)` · `consumption_tasks (org_id, task_key)`

## A note on the GiST indexes

There are eleven `using gist (path)` indexes — `skills_path_tree`,
`roles_path_tree`, `agent_teams_path_tree`, `artifacts_path_tree`,
`workspaces_by_path`, `hosts_by_path`, `agent_accounts_by_path`,
`secrets_by_path`, `repos_by_path`, `projects_by_path` and
`consumption_by_path`. They are tree-query indexes supporting the `<@`
containment check that *is* the access check. They are not uniqueness
constraints and must be left alone.
Adding `org_id` to them would change query plans for the one check that has to
be fast, and buy nothing: containment is already bounded by the path root.
