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
| `hosts` | `hosts_path_unique` | ~~`(path)`~~ → `(org_id, path)` | **Done** — `20261204120000_sessions_org.sql` (ticket C1). Widened alongside scoping `Db::host_by_name`, because the two are one fix: the lookup was `WHERE h.name = $1` against `unique (org_id, name)`, and the test for that could not be written while this index refused the second organisation a `build-server` at `u.admin.build-server`. |
| `roles` | `roles_by_path` | `(path)` | **Widen.** Placed, `roles.org_id` exists. A profile can arrive by import (`crates/ft-server/src/roles/import.rs`), so two organisations importing the same one and landing on the same path is a thing that happens rather than a thing to imagine. |
| `roles` | `roles_author_key` | `(subpath(path, 0, nlevel(path) - 1), author_key)` where `author_key is not null` | **Widen.** Not a path equality, but the leading expression is a path prefix, so it collides exactly where `roles_by_path` does. Becomes `(org_id, subpath(…), author_key)`. |
| `agent_teams` | `agent_teams_by_path` | `(path)` | **Widen.** Placed, `agent_teams.org_id` exists. `agent_teams_slug` beside it is already `(org_id, slug)` — the same mismatch skills had. |
| `projects` | `projects_by_path_exact` | `(path)` | **Widen.** Placed, `projects.org_id` exists. `projects_by_name` beside it is already `(org_id, subpath(path, 0, 2), lower(name))` — the same mismatch again, in a table added the day before this list was written. That is the argument for amending the written contract and not only the index. |

Five indexes across four tables. They did not go in alongside the skills one
because they are four more tables' worth of review for a risk that is identical
in every one of them — and because a list is what makes them schedulable as one
later change rather than five separate surprises.

`artifacts_by_path` was the sixth and is in §2c.

## 2c. Done: widened by the artifacts-on-cloud fix

`migrations/server/20261230120000_an_artifact_is_filed_per_organisation.sql`.

| Table | Index | Was | Is |
| --- | --- | --- | --- |
| `artifacts` | `artifacts_by_path` | `(path)` | `(org_id, path)` |

**Widened by the ticket that could not test its own fix without it**, which
is `hosts_path_unique`'s precedent in §2b and the same situation. An artifact
is filed at `u.<their slug>.<folder>`, so one person who belongs to two
organisations and whose agent writes `.firetower/artifacts/notes/` in each has
two legitimate claims on `u.kevin.notes`. Whichever organisation published
first took the name; the second got a constraint violation on an ordinary act,
reported to the browser as a 500 and discarded by the client's publishing
watcher. The artifact was then nowhere and nothing said why.

It was one of two defects in that path. The other is
`Db::publish_artifact`'s `SELECT slug FROM principals WHERE id = $3`, where
`$3` is a `users.id` — true of a person's *first* principal and of nothing
else, so the `path` this index is on came back null for anybody acting
outside the organisation their account was created in.
`isolation::publishing` is both, asserted.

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

## 2b. Done: widened by ticket C1

`migrations/server/20261204120000_sessions_org.sql` gave `sessions` an
`org_id`, along with the five tables keyed by a session that had no other
route to one — `session_controls`, `skill_pins`, `preview_annotations`,
`deliveries` and `owed_teardowns`. Two claims moved.

| Table | Index | Was | Is |
| --- | --- | --- | --- |
| `sessions` | `sessions_number_key` → `sessions_number_per_org` | `(number)` | `(org_id, number)` |
| `hosts` | `hosts_path_unique` | `(path)` | `(org_id, path)` |

`sessions.number` had to move: the global sequence it came from is gone, two
organisations counting separately both have a `#1`, and the old constraint
refused the second one. §3 had it as "decide, probably leave"; the decision
and its reasons are in that row.

`hosts_path_unique` is §2's first row, and it was widened here rather than by
the ticket that owns `hosts` because the ticket that owns `Db::host_by_name`
could not test its own fix without it. Both halves are in the migration's §5.

Everything else in those six tables is already org-scoped by construction —
a ULID, or a leading foreign key to an org-scoped parent — and the migration
lists each with its reason rather than widening it to refuse nothing.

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
| `sessions` | `number` | ~~`(number)`~~ → `(org_id, number)` | **Decided, and it went the other way** — `20261204120000_sessions_org.sql` (ticket C1). The sequence is gone and each organisation has a counter row seeded at its own maximum, so existing numbers are unchanged and each organisation is gapless from its own point of view. The judgement here was "probably leave, nothing breaks"; what moved it was that the number is in the rail, in the name a bare agent falls back to (`Agent 4817`), and in what people call a session to each other — so a counter that visibly skips is both a disclosure of the volume next door and a thing a customer reports as a bug. The replacement is a row, not a sequence, so it is `UPDATE … SET n = n + 1 … RETURNING n` in one statement: see `Db::claim_session_number` for why that shape and not the two-statement one. |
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

## 4a. Two that were narrowed and have been widened back, on purpose

**The only entries in this document that moved in the other direction**, and
they are here so that the next reader does not file them as gaps. Ticket M2
replaced `unique (org_id, username)` on `users` and
`users_by_email (org_id, lower(email))` with `users_by_username (username)`
and `users_by_email (lower(email))`, in
`migrations/server/20261210120400_a_username_is_a_persons.sql`.

| Table | Claim | Why it is global |
| --- | --- | --- |
| `users` | `users_by_username` | **Signing in no longer names an organisation.** You sign in as a person and then you are in an organisation and can switch, so a username has to identify one account on this installation — otherwise `admin` resolves to whichever `admin` the planner returned first, which is cross-tenant authentication. The scoped version existed because the column allowed several; the global one is the stronger claim and makes that class of defect structurally impossible rather than filtered away. |
| `users` | `users_by_email` | The same, one act along. An address that reaches two accounts cannot say which person it is for, and every path that would resolve one — a password reset, an invitation — has to pick. Case-folded, as it already was. |

**It changed nothing on real data**, which is what made it safe to do rather
than something to stage. `create_first_admin` was the only statement in the
crate that wrote `organizations` and it is gated on `users` being empty, so
every installation held exactly one organisation — and
`unique (org_id, username)` over one organisation already *is*
`unique (username)`.

**Slice E adds the second such statement**, `accounts::create_organization`,
and these two indexes are what it has to satisfy rather than what it
threatens: a new organisation's first administrator is refused a username or
an address somebody already has, anywhere on the installation. That refusal
is the product of this table rather than a check somebody remembered —
`copy::ADDRESS_IS_TAKEN` says so to whoever asked. The claim above is about
the moment the migration ran, which is unaffected: nothing could create a
second organisation before this release, and this release adds no migration.

**That refusal used to have a mirror and no longer does.** This paragraph
said it was *the same limitation `invitations::copy::FILED_SOMEWHERE_ELSE`
states from the other direction*, which was true until the
principal-per-membership slice: `api::invitations::invite` refused an address
whose account was filed in another organisation, because a person held one
`principals` row. That refusal is gone and the constant is deleted. What
survives here is narrower and is about the *endpoint* rather than about what a
person may be — `POST /api/v1/organizations` mints an administrator, so it
has nothing to mint at an address that already has an account, and
`POST /api/v1/organizations/for-existing-account` is the door for one that
does. `docs/org-scoping.md`'s "One person, many organisations" has the whole
of it.

### The two indexes are not case-symmetric, and something depends on that

Read off `pg_indexes` on 17.11 rather than from the migration, because the
difference is easy to miss in the file and it has already cost a test:

```
users_by_email    UNIQUE (lower(email))
users_by_username UNIQUE (username)
```

**The address is case-folded and the username is not.** So `Ana` and `ana`
are two accounts that this installation will happily hold — and
`ft_core::slug` lowercases, so **they share a slug**. Two people with one
`u/ana` in two organisations is therefore reachable through
`accounts::create_user` and `create_organization`, with nothing planted by
hand.

That is not hypothetical: it is the fixture
`vault::tests::a_newcomers_secret_does_not_land_under_somebody_elses_root`
needs, and the first version of that test tried to make the collision with
two accounts both called `ana` and was refused by the index above. The
asymmetry is what made the case constructible through supported paths rather
than requiring the direct write `isolation::surfaces::refile` does.

**And the precondition is ordinary, not exotic.** This was first described as
needing "a slug collision", which sounds like something somebody would have
to arrange. It is two people whose names differ only in case — `Ana` and
`ana`, `Jo` and `jo` — signing up normally, which is a thing that happens in
a real organisation. A severity was reported on the exotic reading and
corrected on this one.

**Asymmetries are where latent defects live**, because a reader checks one
direction and generalises. This is the second one this programme has found
behind a defect: the first was `users.id` referencing `principals(id)` and not
conversely, which hid an invitation from nobody. `docs/org-scoping.md` has it
as a principle beside the ones about instruments. When a relationship looks
symmetric, say which direction was checked.

Whether usernames *should* be case-folded is a separate question and is **not
proposed here**: folding them is a migration with a real possibility of
existing `Ana`/`ana` pairs on somebody's installation, so it needs its own
upgrade story rather than a line in a security change. It is its own ticket.
What is recorded is that they are not folded, and that a slug collision
across organisations follows from it.
`migrations/server/20261210120100_identity_is_already_a_persons.sql` checks
that on every installation before anything is built, and refuses with the
accounts named rather than letting the index build fail two files later.

**What it cost is worth recording beside what it bought.** `principals_by_slug`
is still `(org_id, slug)` and is not proposed for widening: a slug is what a
*path* is built from, and `access::filed_where` matches on the path — so two
organisations filing somebody at `u.admin` is still a collision the product
has to defend against, and the tests for it still plant one. Before M2 those
tests reached that collision through the username, because a slug is derived
from one. They now plant it directly. Two tests in `accounts.rs` whose
subject was the *username* collision itself are deleted, because the two rows
they need can no longer both exist — see `docs/org-scoping.md`.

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

## 6. A claim that is made and then defeated

`workspaces_path_unique` is correct — C3 widened it to `(org_id, path)` — and
`Db::insert_session` cannot reliably satisfy it.

The path it builds is `u.<slug>.<name>_<tail>`, and the comment above it says
the tail is there because "two agents on the same branch is the ordinary case,
not a corner one". But the tail is `&id.as_str()[2..10]`, which on a session id
of `s_<ULID>` is the ULID's **first eight characters** — and the first ten
characters of a ULID are its millisecond timestamp, not its randomness. Eight
of them are the top 40 bits of that timestamp, so the slice changes once every
256 ms and is otherwise identical for every session started in that window.

So two workspaces of one name, started in one organisation within a quarter of
a second, collide on the index and the second insert is refused. It is a real
failure on an ordinary act — the thing a uniqueness claim is supposed to
prevent is two *different* things sharing a name, not one person starting two
agents quickly.

Found by ticket C1 while writing a test that started two sessions in a row, and
reported rather than fixed: it predates that ticket, and how a workspace path is
built is visible to people — it is what a directory is called and what
`filed_where` matches on — so changing it is a product decision rather than a
repair. The fix is likely one character: the ULID's tail is its randomness, so
`[len - 8..]` would do what the comment already claims.

---

## 7. Keeping this honest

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
