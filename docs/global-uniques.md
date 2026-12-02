# Global uniques

Every uniqueness claim in `migrations/server/` that does **not** carry an
organisation, with a judgement on each.

Firetower is single-org in practice, so none of these is wrong today. They are
listed because the day there is a second organisation, each one is a decision
somebody has to have already made — and finding them a table at a time, under a
customer's failed insert, is the expensive way to make it.

This is the list that `skills_by_path` came off
(`migrations/server/20261201121000_skills_path_per_org.sql`). It is also the
input to planning the wider org-scoping work: §2 is the schedulable set, §2a
is what has since been done, §3 is blocked behind a column or a product
decision, and §4 needs nothing done to it ever.

Worker migrations (`migrations/worker/`, SQLite) are out of scope. A worker
holds one session's state on one machine and has no concept of an organisation
to scope anything to.

---

## 1. How each one was judged

A uniqueness claim is **already scoped** if any of these holds:

- it names `org_id` directly;
- its key is a ULID (`id text primary key`) or another value unique by
  construction — a token hash, a content hash, a random OAuth state. Nothing to
  widen: two organisations cannot collide on a value neither of them chooses;
- its leading column is a foreign key to a row that is itself org-scoped —
  `skill_id`, `session_id`, `user_id`, `team_id`, `directory_id`, `host_id`,
  `artifact_id`, `marketplace_id`, `schedule_id`, `version_id`. The organisation
  is carried by the parent, and adding `org_id` beside it would be a second copy
  of a fact that could then disagree.

Everything else is on one of the three lists below.

The long tail of scoped-by-parent keys is deliberately not enumerated here.
There are about forty of them, they are all correct, and a list of correct
things is a list nobody rereads. The rule above is how to check a new one.

---

## 2. Global, and the table already has `org_id`

**The schedulable set.** Each of these is the same change as the skills one: a
new migration, `drop index` then `create unique index` on `(org_id, …)`, no
code, no data movement. Widening a unique index cannot conflict with the rows
already under it, so each is independently safe and independently revertible.

| Table | Index | Columns today | Judgement |
| --- | --- | --- | --- |
| `hosts` | `hosts_path_unique` | `(path)` | **Widen.** Placed, and `hosts.org_id` exists. Two organisations filing a machine at `d.shared.ci_01` is the ordinary case, not a collision. |
| `roles` | `roles_by_path` | `(path)` | **Widen.** Placed, `roles.org_id` exists. A profile can arrive by import (`crates/ft-server/src/roles/import.rs`), so two organisations importing the same one and landing on the same path is a thing that happens rather than a thing to imagine. |
| `roles` | `roles_author_key` | `(subpath(path, 0, nlevel(path) - 1), author_key)` where `author_key is not null` | **Widen.** Not a path equality, but the leading expression is a path prefix, so it collides exactly where `roles_by_path` does. Becomes `(org_id, subpath(…), author_key)`. |
| `agent_teams` | `agent_teams_by_path` | `(path)` | **Widen.** Placed, `agent_teams.org_id` exists. `agent_teams_slug` beside it is already `(org_id, slug)` — the same mismatch skills had. |
| `artifacts` | `artifacts_by_path` | `(path)` | **Widen.** Placed, `artifacts.org_id` exists. |
| `projects` | `projects_by_path_exact` | `(path)` | **Widen.** Placed, `projects.org_id` exists. `projects_by_name` beside it is already `(org_id, subpath(path, 0, 2), lower(name))` — the same mismatch again, in a table added the day before this list was written. That is the argument for amending the written contract and not only the index. |

Six indexes across five tables. They did not go in alongside the skills one
because they are five more tables' worth of review for a risk that is identical
in every one of them — and because a list is what makes them schedulable as one
later change rather than six separate surprises.

## 2a. Done: widened by ticket C3

`migrations/server/20261203120000_agents_and_workspaces_org.sql` gave nine
tables an `org_id` and widened the two uniqueness claims among them that meant
"one per organisation" without saying so.

| Table | Index | Was | Is |
| --- | --- | --- | --- |
| `workspaces` | `workspaces_path_unique` | `(path)` | `(org_id, path)` |
| `agent_accounts` | `agent_accounts_path_unique` | `(path)` | `(org_id, path)` |

Both are a *path*, and a path is built from slugs that `principals_by_slug`
and `directories_by_slug` make unique **per organisation** — so `u.kevin.ledger`
is a path two organisations can each legitimately want, and the narrow index
refused the second of them with a constraint violation on an ordinary act.

Nothing else in those nine tables was widened, and the migration lists each
one with its reason: every remaining key is a ULID, a sequence, or leads with
a foreign key to an org-scoped parent, which is the rule in §1.

## 3. Global, and the table has no organisation at all

These could not be widened without first adding `org_id`, which is a data
migration and a backfill, not an index swap. They belong to the wider
org-scoping programme, not to a free index widening — and as that programme
lands, rows here are answered rather than deleted, so what was decided stays
readable.

Two rows have left this table. `workspaces_path_unique` and
`agent_accounts_path_unique` got their column in
`migrations/server/20261203120000_agents_and_workspaces_org.sql` (ticket C3)
and are both `(org_id, path)` now — see §2a. A third answer arrived with
`migrations/server/20261202140000_vault_per_org.sql` (ticket B3): `secrets`
and `secret_access` both carry `org_id`, so the two rows below are no longer
waiting on a column.

**And one judgement in the row that left was wrong, which is worth keeping.**
This list said `workspaces` would have to be backfilled from
`created_by → principals.org_id`, and that because `created_by` is nullable
for rows predating it, the backfill "needs a second answer for those rather
than a single `update … from`". `created_by` was never the only route:
`workspaces.host_id` has been `not null references hosts(id)` since the table
was split out of `sessions`, and `hosts.org_id` has been `not null` since the
schema began. One join, no fallback, nothing left behind. The lesson is the
one this document is for: **look for the route that cannot be null**, rather
than the one that names a person.

| Table | Claim | Columns | Judgement |
| --- | --- | --- | --- |
| `secrets` | `secrets_path_unique` | `(path)` where `path is not null` | **Still to widen, and the column is there now.** Ticket B3 added `org_id` and moved the primary key; it left this partial index alone, so two organisations still cannot file a secret at the same path. Not a disclosure — the queries that read a filed secret all carry the organisation — but an ordinary act in one organisation that a row in another refuses, which is the §2 failure. `(org_id, path)` where `path is not null`, as a one-line index swap. |
| `secrets` | primary key | `(scope, name, owner)` | **Answered by ticket B3.** `migrations/server/20261202140000_vault_per_org.sql` widened it to `(org_id, scope, name, owner)`, and the product question the old entry was waiting on is answered the same way: `owner = ''` is *an organisation's* shared secret, not the installation's. The organisation is on `vault::Key` so the compiler finds every site reaching for one, and `sealed_with` records per row which shape sealed it — the column is load-bearing, because the migration fills `org_id` in on every existing row and inferring the shape from it would reopen each one with an organisation it was never sealed with. |
| `sessions` | `number` (inline `unique`, `nextval('session_number_seq')`) | `(number)` | **Decide, probably leave.** One global counter across organisations, so org B's first session might be `#4817`. Nothing breaks; it leaks an order-of-magnitude of another organisation's volume and reads oddly. A per-org sequence is a real change — the number appears in URLs and in what people call a session to each other — so this is a product decision rather than a defect. |
| `settings` | `key text primary key` | `(key)` | **Answered, and it stays.** `20261201130000_settings_per_org.sql` (ticket B4) split the question instead of widening the index: `org_settings` is `(org_id, key)` and holds what belongs to an organisation, and `settings` keeps its narrow key because what is left in it — the telemetry salt, the courier, whether telemetry is on at all — belongs to the deployment. Three of the four keys in use were the installation's, so widening would have made N copies of values that must agree. |

## 4. Global on purpose — leave alone

Listed so that nobody has to work out a second time whether they are bugs.

| Table | Claim | Why it stays |
| --- | --- | --- |
| `blobs` | `hash text primary key` | Content-addressed, and the deduplication is the point: 11 MB of skill files is 8.9 MB of distinct bytes on one import. The key *is* the content, so two organisations sharing a row means they uploaded identical bytes. Scoping it per organisation would buy nothing and cost the saving. |
| `installation` | `singleton boolean primary key` | One row by construction, and it is the row that names which organisation this installation is. If an installation ever holds two, this table is what changes shape first — it is the definition, not a victim. |
| `update_checks` | `singleton boolean primary key` | The installation's own update state. Upgrading the binary is not something an organisation does. |
| `telemetry_digests` | `day date primary key` | One digest per day for the installation, sent to the gateway whose own key is `(install_id, day)`. Per-organisation telemetry would be a different product, not a wider index. |
| `user_sessions` | `token_hash text primary key` | A hash of a random token. Unique by construction. |
| `connector_pending` | `state text primary key` | A random OAuth state parameter. Unique by construction, and must stay globally unique — it is matched on the way back from a provider that knows nothing about organisations. |
| `git_connections` | `unique (kind, git_host, label)` | The git hosts this installation can reach, with the built-in row compiled in. Configuring them is an installation-level act. Worth revisiting only if two organisations on one installation should be able to reach different Enterprise instances — which is a feature, not a fix. |
| every `id text primary key` | ULIDs | Unique by construction across every organisation that will ever exist. |

---

## 5. One thing that is missing rather than too wide

`organizations` has no unique index on `name`. Every other nameable thing in
the schema has one — `teams`, `directories` and `projects` on
`(org_id, lower(name))`, `hosts` on `(org_id, name)` — and the three
case-insensitive ones carry the written argument that two things called
`Backend` and `backend` are a mistake being made rather than a distinction
being drawn. That applies to organisation names too, and there is nowhere to
put `org_id` in it, so it would be `unique (lower(name))`.

Out of scope here, because this document is about claims that are too narrow
and that one is about a claim that was never made. Noted so the next person
reading this list for multi-org planning does not have to find it separately.

---

## 6. Keeping this honest

The sweep behind this list is three greps over `migrations/server/`:

```sh
grep -rniE 'create unique index' migrations/server/
grep -rniE '^[[:space:]]*(constraint [a-z_]+ )?unique[[:space:]]*\(' migrations/server/
grep -rniE 'primary key' migrations/server/
```

Run them when adding a table. If a new claim is not already scoped by the rule
in §1, it belongs on one of these lists before it is merged — the point of
having the list is that the next one is a line of markdown rather than an
archaeology session.

| | |
| --- | --- |
| `docs/paths-and-ownership.md` §2 | what a Placed table gets, including the org-scoped unique |
| `migrations/server/20261201121000_skills_path_per_org.sql` | the first widening, with the reasoning |
| `migrations/server/20261203120000_agents_and_workspaces_org.sql` | C3: nine columns, two widenings, and the keys left alone |
| `migrations/server/20260929120000_people_teams_and_paths.sql` | where most of §3 was created |
