# Spike: can Firetower's Postgres be schema-per-tenant?

**This is a throwaway spike on `agent/cloud-handoff-spike-schema-per-tenant`.
Nothing in it is production code and none of it should be built on.** The
deliverable is this document; the code exists only to make the document
trustworthy. Three test files were added under `crates/ft-server/tests/` and
they are the evidence, not a contribution:

| file | what it proves |
| --- | --- |
| `spike_schema_per_tenant.rs` | the `search_path` leak, and what closes it |
| `spike_rls_backstop.rs` | whether design R's RLS backstop exists at all |
| `spike_migrate_n_schemas.rs` | what migrating N tenant schemas costs |

All of them are `#[ignore]`d and need `DATABASE_URL`. They were run against
PostgreSQL 17.11 in Docker.

---

## Verdict

**S is viable — viable with caveats, and the caveats are smaller than the
ones design R carries.**

The single fact that decides it: **the repository already runs design S.**
`Db::open_for_test` (`crates/ft-server/src/db.rs:151-192`) gives every test
its own Postgres schema and binds it with `after_connect` + `SET search_path`.
Every one of the 556 production query sites that the test suite exercises is
already executing, today, in CI, against a non-`public` schema with no schema
qualification anywhere. The "no query changes" claim is not a prediction about
this codebase. It is a description of how its tests have run for months.

What that does **not** mean is that the obvious implementation is safe. The
obvious implementation — one shared pool, `SET search_path` per request —
leaks, and I have a test that proves it. The version that is sound is **a
connection pool per organisation**, where the schema is bound in
`after_connect` and nothing per-request sets anything.

And the thing I did not expect to find: **design R's safety backstop, as
specified, does not exist.** It is inert in this deployment for two
independent reasons, and the mechanism it is built on has the same hole as the
naive version of S — on the credential vault. That is in section 3.

### The six numbers

| | |
| --- | --- |
| the "no query changes" claim | **1,080 tests pass, 478 schemas, 0 failures** — the real suite, every test in its own schema |
| the leak, shared pool + per-request `SET` | **confirmed** — request for org B read org A's credential |
| `SET LOCAL` outside a transaction | **silent no-op**, and **72% of production query sites have no transaction** |
| design R's RLS backstop, as specified | **inert** — the control plane owns the tables and is superuser; 2 of 2 rows visible with the policy on |
| Postgres at 1,001 schemas | catalogue **1.4 GB**, per-backend memory **flat at 2.7 MB**, warm planning **0.17 ms** |
| deploy cost at 300 tenants | **+9 seconds** on every boot |


---

## 1. The query layer, as it actually is

`crates/ft-server/src/db.rs` is 10,351 lines (not 9,853 — it has moved).

* **sqlx 0.8.6**, `PgPool`, `max_connections(8)`, `acquire_timeout(10s)`
  (`db.rs:76-83`). One pool for the whole process.
* `Db` is `#[derive(Clone)]` over a single `pool: PgPool` field, built once in
  `lib.rs:166` and cloned into `AppState` and into nine other long-lived
  services — `Accounts`, `Vault`, `Access`, `Skills`, `Roles`, `AgentTeams`,
  `Updates`, `Connections`, `Fleet`. Every one of them holds its own clone of
  the same pool. **They are all process-global singletons built at start-up.**
* `Db::pool()` is public (`db.rs:104`); `.pool()` is called 301 times across the crate, handing the same `PgPool` to everything.
* Migrations are embedded (`sqlx::migrate!("../../migrations/server")`,
  `db.rs:109`) and run inside `Db::open`. **There is no separate migration
  step** — no job, no CLI, no `just migrate`. The control plane migrates
  itself on boot, which means migration time is deploy downtime.
* No `LISTEN`/`NOTIFY` anywhere. One fewer problem.
* Two advisory locks, and they are the interesting part — see §4.

### How queries are executed

| | production | inline `#[cfg(test)]` modules |
| --- | ---: | ---: |
| `sqlx::query*` call sites | **556** | 129 |
| executed on `&pool` (no transaction) | **404** | 122 |
| executed on `&mut *tx` | 153 | 14 |

**404 of 557 production executions — 72% — run outside any transaction.**
That number decides more than one thing below.

---

## 2. The leak test, stated plainly

`crates/ft-server/tests/spike_schema_per_tenant.rs`, seven tests, all passing
against PostgreSQL 17.11.

### The pool has no per-request hook, and that is the whole problem

sqlx 0.8 has `after_connect`, `before_acquire` and `after_release`
(`sqlx-core-0.8.6/src/pool/options.rs:380, 435, 492`). All three take a
`'static + Send + Sync` closure over `(&mut Connection, PoolConnectionMetadata)`.
**None of them can see the request.** There is no way to pass "this acquire is
for org X" through `Pool::acquire()`. So an on-acquire hook cannot set a
per-request `search_path` — it does not know which tenant to set it to.

That leaves three shapes, and the tests say what each is worth.

### Shape 1 — shared pool, `SET search_path` per request. **Leaks.**

```
LEAK CONFIRMED: request two, meant for spike_leak_2_b, read spike_leak_2_a's credential
```

One pool, one connection, two tenants, `secrets` in each. Request one sets its
path and reads its own credential. Request two does not set the path — a
handler that forgot, a path added later, a background task — and reads
**request one's credential**. Under this shape a missed `SET search_path` is
exactly as dangerous as a missed `WHERE org_id`, and there are fewer eyes on
it because it is not in the SQL.

### Shape 2 — `SET LOCAL` in a transaction. **Sound inside, silently useless outside.**

```
SET LOCAL is contained: after commit, search_path is "$user", public
SILENT NO-OP CONFIRMED: SET LOCAL returned Ok, changed nothing, and B read A
```

Inside a transaction `SET LOCAL` is undone at commit and cannot leak. Outside
one, Postgres raises a `WARNING`, **sqlx does not surface it, the statement
returns `Ok`, and nothing happens.** The query that follows runs on whatever
the connection was already carrying.

**This is the failure that would actually happen.** 72% of production query
sites have no transaction around them. Somebody copies the scoping helper into
one of those 404 sites; the test passes because the pool was clean; production
hands back the previous tenant.

### Shape 3 — bind the schema to the connection. **Cannot leak.**

```
POOL PER TENANT: 25 interleaved rounds, no crossing
```

One pool per organisation, `search_path` set in `after_connect`. A connection
can only ever belong to one tenant because it was born into one. Nothing
per-request sets anything, so no site can forget to.

### The repairs, for the record

```
RESET WORKS: the unscoped second read failed closed — relation "secrets" does not exist
CANCELLATION IS SAFE: the aborted handler's connection came back clean
```

A `RESET search_path` in `after_release` closes shape 1 and **fails closed** —
an unscoped query errors rather than reading the wrong tenant. It also
survives request cancellation: `after_release` runs from `PoolConnection::drop`
in a spawned task, *before* the connection re-enters the idle queue
(`sqlx-core-0.8.6/src/pool/connection.rs:273-290`), so an axum handler killed
when its client disconnects still returns a scrubbed connection. I tested this
specifically because it is the obvious hole, and it is not one.

### One more thing the tests found

```
FALL-THROUGH CONFIRMED: ..._a had no `secrets`, so the read landed in ..._b
```

With `search_path` set to `tenant, public` — which it must be, because `ltree`
lives in `public` (`migrations/server/20260929120000_people_teams_and_paths.sql:47`)
— a table **missing** from the tenant schema silently resolves in the next
schema on the path. A tenant whose migration failed halfway does not error; it
reads the fallback. Today every table is in `public`, so under a naive cutover
a half-migrated tenant would read the shared installation's data.

**The rule this implies:** under S, `public` must contain the `ltree`
extension and nothing else, and that must be asserted in a test. It is one
`SELECT count(*) FROM pg_tables WHERE schemaname='public'`.

---

## 3. Design R's RLS backstop does not exist

`crates/ft-server/tests/spike_rls_backstop.rs`, eleven tests, all passing.

You asked me to check this after the `SET LOCAL` finding. It is worse than the
hole you suspected, for reasons that have nothing to do with `SET LOCAL`.

### 3a. RLS is inert for the role the control plane connects as

```
connected as the DATABASE_URL role, superuser=true: saw 2 of 2 rows with RLS on and no org set
FORCE + superuser: still saw 2 of 2 rows. RLS is not a backstop for a superuser.
```

Two independent reasons, both true of this deployment today:

1. **`ENABLE ROW LEVEL SECURITY` does not apply to a table's owner.** The
   control plane runs the migrations, so it owns every table. `FORCE ROW LEVEL
   SECURITY` is required and is not mentioned in the plan.
2. **A superuser bypasses RLS even with `FORCE`.** `compose.yaml:34` and
   `deploy/firetower.yml:276` both default `POSTGRES_USER` to `firetower`,
   which the `postgres` image creates as the bootstrap superuser — and
   `DATABASE_URL` is that same role (`deploy/firetower.yml:87`).

So as specified, the policy would be written, deployed, reviewed, and admit
every row of every organisation. **Nothing would fail. No test would go red.**
It is the worst possible failure for a backstop: one that looks present.

Fixing it is not hard — a non-superuser application role that is not the table
owner, plus `FORCE` — but it is work that is not currently in the plan, and it
has to be right in every environment including the ones a self-hoster builds.

### 3b. `SET LOCAL` has the same hole on the GUC

```
GUC SILENT NO-OP CONFIRMED: after `SET LOCAL app.current_org='org-b'`, it is still org-a
```

Confirmed rather than assumed. `SET LOCAL` outside a transaction returns `Ok`
and changes nothing, for `app.current_org` exactly as for `search_path`.

### 3c. Fail open or fail closed depends on how the policy is written

| policy | GUC never set | verdict |
| --- | --- | --- |
| `USING (org_id = current_setting('app.current_org'))` | **errors** — `unrecognized configuration parameter` | safe, loud, takes the endpoint down |
| `USING (org_id = current_setting('app.current_org', true))` | **0 rows** | safe, silent |

Both fail closed. The `missing_ok` form is the one to write — but note what
"safe" means here: the endpoint returns an empty list, not an error. A reader
who forgot to set the org sees "you have no secrets", which is a bug that
looks like data loss rather than a bug that looks like a bug.

A third form fails **open** and is easy to reach for after the first two have
annoyed someone:
`USING (current_setting('app.current_org', true) IS NULL OR org_id = ...)`.
That one admits everything. It should be banned by name in review.

### 3d. The one that matters: a dirty GUC admits the previous tenant

```
RLS BACKSTOP BREACHED: a request for org-b read `org-a-github-token`
                        — through the policy, not around it
```

Pooled connection. Request one sets `app.current_org = 'org-a'` inside a
transaction, exactly as specified. Request two is for org B and runs at one of
the 404 sites with no transaction, so its `SET LOCAL` does nothing. The policy
then evaluates against **org A's** value and admits org A's credential.

This is a cross-tenant read of the credential vault, performed by the
mechanism chosen to prevent cross-tenant reads of the credential vault, with
no error anywhere.

### 3e. `DISCARD ALL` — the obvious fix — breaks sqlx

```
DISCARD ALL: next query failed — prepared statement "sqlx_s_1" does not exist
RESET ALL: next borrower saw 0 of 2 rows, connection still usable
RESET app.current_org: next borrower saw 0 of 2 rows
CANCELLED REQUEST + RESET ALL: next borrower saw 0 of 2 rows
```

`DISCARD ALL` deallocates every prepared statement server-side. sqlx's
per-connection statement cache does not know, and the next query that reuses a
cached statement name dies. I found this by writing the test with `DISCARD
ALL` and watching it fail.

**`RESET ALL` is the one to use.** It clears the GUC, leaves prepared
statements alone, and still runs when the request is cancelled.

### 3f. Is there a sound RLS formulation that does not need 404 transactions?

Yes, and it is the same shape as the schema fix:

```
ORG BOUND TO THE CONNECTION: 25 interleaved rounds, no transactions, no crossing
```

**Bind the org to the connection in `after_connect`, one pool per
organisation.** Then no site sets anything per request, nothing can be
forgotten, and no transaction is required.

A second sound formulation, if one pool is a hard requirement: session-level
`SET app.current_org` at the top of each request, plus `RESET ALL` in
`after_release`, plus the `missing_ok` policy so that a site that forgot sees
nothing rather than someone else's rows. That is three mechanisms that must
all stay correct, versus one.

**The conclusion I did not expect:** the sound version of design R and the
sound version of design S converge on the *same* mechanism — isolation bound
to the connection. Once you accept that, R's remaining distinguishing feature
is that it also requires `org_id` on 45 tables and a correct `WHERE` clause at
556 sites, and S does not.

---

## 4. What breaks the "no query changes" claim

### First, the evidence that it mostly holds

I ran the real suite against a real Postgres, every test in its own schema,
which is the existing harness and is design S's exact mechanism:

```
DATABASE_URL=postgres://…:55498/firetower cargo test -p ft-server --lib
test result: ok. 1080 passed; 0 failed; 0 ignored; finished in 328.98s
478 distinct schemas created in that one run
```

**1,080 tests, 478 schemas, zero failures, no schema qualification anywhere.**
That is a stronger proof than anything I could have constructed, and it was
already there.

The migrations are also already schema-clean. All 64 apply into a non-`public`
schema in under a second with no edits. Checked and found absent: `public.`
prefixes (none), `CREATE EXTENSION` outside the one that is explicitly
`with schema public` (none), enum types (none), `information_schema` or
`pg_catalog` references in DDL (none). One sequence,
`nextval('session_number_seq')`, unqualified — so it resolves per schema,
which is correct.

### Now the four places it breaks

**(1) `vault.rs:190` and `vault.rs:656` — the credential vault's audit lock is
global.**

```rust
const APPEND_LOCK: i64 = 0x_f13e_7043;          // vault.rs:190
sqlx::query("SELECT pg_advisory_xact_lock($1)") // vault.rs:656
```

`pg_advisory_xact_lock` is **per database, not per schema**. Every
organisation's credential-access audit chain would serialise on one global
lock, on the hottest security path in the product. The fix is one line and the
precedent is already in the repo — `db.rs:3970` does exactly this correctly:

```rust
"SELECT pg_try_advisory_lock(hashtext(current_schema() || $1)::bigint)"
```

with a comment at `db.rs:4350` explaining that an advisory lock is per
database and that two installations sharing one Postgres under different
schemas must not stop each other's clock. **Somebody already thought this
through for the scheduler and did not carry it to the vault.** This is a
design-R problem too: under R the same lock serialises all orgs, and
`vault.rs:662`'s `SELECT digest FROM secret_access ORDER BY id DESC LIMIT 1`
would chain one organisation's audit entries onto another's.

**(2) `auth.rs:360` → `accounts.rs:803` — authentication happens before the
org is known. This is the structural one.**

The request arrives with a bearer token. `authenticate()` calls
`Accounts::session_user(token)`, which does
`UPDATE user_sessions … WHERE token_hash = $1`. Under S, `user_sessions` lives
in a tenant schema — **but you cannot know which schema until you have looked
up the token.** The lookup that chooses the schema cannot itself live in a
schema.

There are two ways out and they differ enormously in cost:

* **Move identity to a shared schema.** `users`, `principals`,
  `user_sessions`, `organizations` become global. Measured cost: **52 of the
  107 foreign keys per schema point at those four tables** (19 → `principals`,
  18 → `users`, 15 → `organizations`). Cross-schema foreign keys are legal in
  Postgres, but every tenant schema would then be tied to the shared one, and
  "drop a tenant" and "move a tenant to its own database" both get much
  harder. **I do not recommend this.**

* **Resolve the org from the request before touching the database** — a
  subdomain, `acme.firetower.app`, mapped to a schema through one small global
  table. Then `user_sessions` stays in the tenant schema, every foreign key
  stays inside its schema, and **not one query changes.** The product already
  does hostname routing and already has wildcard DNS: `preview.rs` resolves
  `<session>-<port>-<signature>.firetower.team` out of the `Host` header
  (`preview.rs:161-200`). This is the cheap adjacent thing and it is the one I
  would build.

**(3) `preview.rs:166` — a preview hostname names a session, not an org.**

`Names::resolve` returns a session or artifact id with no organisation
attached, so serving a preview under S needs to know which schema holds that
session. Either put the org in the hostname — `<session>-<port>-<sig>.acme.…`
— or keep one global `session_id → org` index. The first is free if you are
doing subdomains anyway.

**(4) `db.rs:4038` — `sweep_test_schemas` reads `information_schema.schemata`.**
Test-only. Mentioned for completeness; it is correct as written.

### What does *not* break, despite looking like it should

* **`installation`** (`db.rs:203`, `SELECT org_id FROM installation`) is a
  singleton table holding this install's org. Under S each schema gets its own
  row and `Db::org()` returns the right answer **with no change at all** —
  `installation` is not an obstacle to S, it is S's natural anchor. Under R it
  is meaningless and every caller needs rewriting.
* **`sshkey.rs:31`, `SCOPE = "firetower"`.** Your brief says all orgs would
  share one ssh key. That is true under **R** and false under **S**. The key
  is stored via `Key::shared(SCOPE, NAME)` in the `secrets` table, whose
  primary key is `(scope, name, owner)` with `owner = ''`
  (`migrations/server/20260825000001_init.sql:220-230`). Under S each schema
  has its own `secrets`, so `sshkey::ensure` mints a distinct key per
  organisation **for free**. Under R, two organisations would contend for one
  row unless that primary key changes — which means a migration on the
  credential vault, and getting it wrong means one org's key silently
  overwriting another's.
* **`secret_access`**, the vault's hash chain, becomes per-organisation under
  S, which is better than one shared chain.

---

## 5. Migrations across N schemas

**There is no migration tooling to extend, because there is no migration
step.** `Db::open` runs `sqlx::migrate!` on boot (`db.rs:109`). Migration time
is deploy downtime, and under S it is multiplied by the number of tenants.

Measured with the real migrator —
`crates/ft-server/tests/spike_migrate_n_schemas.rs`, 50 schemas, 64
migrations, PostgreSQL 17.11 in Docker:

| | per schema | at 300 tenants | at 1,000 |
| --- | ---: | ---: | ---: |
| first boot / new tenant (creates 61 tables, 167 indexes) | 0.560 s | 168 s | 560 s |
| **every other boot — all schemas already current** | **0.030 s** | **9.0 s** | 30 s |
| cold, in parallel with `set_locking(false)` | 0.121 s | 36 s | 121 s |

**9 seconds added to every deploy at 300 tenants is the honest operational
cost, and it is fine.** A new tenant costs 0.56 s to provision. At 10,000
tenants the no-op case is 5 minutes of boot before the process serves
anything, and that is where this stops being acceptable.

### The tooling constraint worth knowing

**sqlx's migration lock is per database, not per schema.** `Migrator::lock`
takes `pg_advisory_lock(crc(current_database()))`
(`sqlx-postgres-0.8.6/src/migrate.rs:182`). N schemas therefore migrate
strictly one at a time however many tasks you start. `set_locking(false)`
exists and lifts it — measured at 4.6× faster across 50 schemas — and then
the per-schema lock is yours to take, for which `db.rs:3970` is the pattern.

You can also watch this today: the existing test suite serialises on exactly
this lock, which is part of why 1,080 tests take 329 s.

### When one schema fails halfway

```
SPLIT ESTATE: …_good has 2 of the new columns, …_bad has 1.
One process, one binary, two schema versions, and no transaction that spans them.
```

There is no transaction across schemas and there cannot be one. A failure at
tenant 173 of 300 leaves 172 migrated, 1 half-migrated and 127 not — with one
binary that has to run against all three. **This is the genuine operational
cost of S and the thing to design for**, not the catalogue size.

What it demands:

* Migrations must be **forward-compatible by policy** — add columns, never
  rename, never drop in the same release that stops using them. The codebase
  is already disciplined this way, but under S it stops being good manners and
  becomes load-bearing.
* Migration must move **out of boot** into its own step that can fail, be
  inspected, and be resumed per tenant. That is the one piece of real
  infrastructure S requires that does not exist today. Call it **two tickets**:
  one to lift `sqlx::migrate!` out of `Db::open` behind a per-tenant loop with
  its own advisory lock and a resumable cursor, one for the operator view of
  which tenants are on which version.
* A half-migrated tenant must **fail loudly**, which brings back §2's
  fall-through finding: with `public` on the search path, a missing table
  resolves in `public` instead of erroring. Keep `public` empty but for
  `ltree` and assert it.

---

## 6. What Postgres thinks of N schemas — measured

PostgreSQL 17.11 (`postgres:17-alpine`), one container, `shared_buffers=256MB`.
Each schema carries the full set: **61 tables, 167 indexes, 4 sequences, 107
foreign keys**. Tables are empty unless stated, so these are the *floor*.

| | 1 schema | 101 | 301 | 1,001 |
| --- | ---: | ---: | ---: | ---: |
| `pg_class` rows | 770 | 36,270 | 107,270 | 355,770 |
| `pg_attribute` rows | — | 193,628 | 570,828 | 1,891,028 |
| `pg_depend` rows | — | 176,079 | 520,079 | 1,724,079 |
| catalogue on disk | 12 MB | 151 MB | 433 MB | **1,422 MB** |
| database on disk | 11 MB | 299 MB | 877 MB | **2,901 MB** |
| relations autovacuum tracks | 232 | 36,830 | 36,830 | **122,230** |
| planning, cold backend (median) | 1.68 ms | 1.72 ms | 1.64 ms | **2.20 ms** |
| planning, warm backend | — | 0.13 ms | 0.14 ms | **0.17 ms** |
| `pg_dump` whole database | — | — | 6.6 s | **38.5 s** |
| `pg_dump` one schema | — | — | 0.85 s | **3.4 s** |

The query measured is the scheduler's real due-triggers statement from
`db.rs` — five relations, a correlated `EXISTS`, a `LEFT JOIN`.

### Per-connection memory does **not** grow with schema count

This was the number I most expected to be bad, and it is not.

| | per-backend private memory |
| --- | ---: |
| 1-schema database, backend warmed on the query | 2,882,880 B (2.75 MB) |
| **1,001-schema database**, 100 backends each pinned to a *different* schema | 2,865,136 B (2.73 MB) |

Container RSS went from 798 MiB idle to 1.057 GiB with 100 pinned backends
live — **267 MB for 100 connections, 2.7 MB each**, matching the per-backend
figure.

The reason is simple: a backend caches the relations it actually touches, and
under S a backend only ever touches one tenant's 61 tables. The catalogue
grows on disk; the resident set does not.

### What this means

* **At 300 tenants — the first-year target — Postgres does not care.** 433 MB
  of catalogue, planning indistinguishable from single-tenant, `pg_dump` of
  the whole estate in 7 seconds, one tenant's export in under a second. There
  is no scaling argument against S at this size.
* **At 1,000** it is still fine but the edges show: cold planning roughly
  doubles (1.7 ms → 2.2 ms median, with 5–10 ms outliers on the first query a
  fresh backend plans), a full `pg_dump` takes 38 s, and autovacuum is
  tracking 122,230 relations. Per-backend memory is still flat.
* **Where it hurts at 10,000**: the catalogue extrapolates to ~14 GB, `pg_dump`
  to ~6 minutes, autovacuum to ~1.2 M relations, and the no-op boot migration
  to 5 minutes. Autovacuum's per-pass relation scan is the first thing that
  would need tuning, and `pg_dump` stops being a viable whole-estate backup
  (you would back up per tenant, which S makes easy anyway). None of this is a
  cliff, but 10,000 tenants is a different operational posture and should be
  planned as a move to sharded databases, not as more schemas.
* **The real-data datapoint**: the 1,080-test run left 478 schemas with actual
  rows in them — 1,606 MB database, 728 MB catalogue, 172,022 `pg_class` rows.
  About 3.4 MB per lightly-used tenant.

### Two operational notes already learned in this repo

`justfile:284-293` drops test schemas one statement at a time with the
comment: *"a thousand schemas in a single transaction exhausts
max_locks_per_transaction and rolls the lot back."* And `just db-vacuum`
exists because catalogue bloat from churning schemas is already a known
annoyance. Both are real and both apply to tenant schemas: **never touch all
N schemas in one transaction**, and expect to want `VACUUM` on the catalogue
after mass tenant deletion.

---

## 7. What is shared regardless, and what S does not help

This is the part of the multi-tenancy job that exists under either design, and
it is larger than the database part.

### `Fleet` — 17 fields, 14 of them process-wide mutable state

`fleet.rs:1375-1494`. Twelve `HashMap`/`HashSet`s plus the `events` broadcast
and the `delegate` channel.

**S does not help, and R does not either.** But the shape is better than it
looks: every key is a ULID — `HostId`, session id, workspace id, `ReqId` —
which is globally unique, so **there is no key-collision risk between
organisations**. The exposure is lookup-without-authorisation: given a session
id, `Fleet` will hand you its terminal, its conversation broadcast, or its
worker channel without asking whose it is. That is an authorisation bug class,
identical under both designs, and it is not made better or worse by where the
rows live.

**One concrete leak that is live today**, found while looking:
`GET /api/v1/events/stream` (`api/events.rs:70-105`) subscribes to the
process-wide broadcast **with no filter at all**, and replays history through
`Db::events_since` (`db.rs:3010`), which is `WHERE id > $1` and nothing else.
Its sibling `list_events` uses the properly scoped `events_since_for`
(`db.rs:3026`), and the websocket path at `stream.rs:301-312` filters each
event with `owns(...)` and says in a comment why. The SSE path does neither.

Under **S** the database half fixes itself — `events` is per-schema — and the
broadcast half does not. Under **R** neither half fixes itself. Either way
this endpoint needs an owner filter before anybody else is on the box.

### The rest of the shared set

| thing | where | S helps? |
| --- | --- | --- |
| `events` broadcast channel, no message bus | `fleet.rs:1379` | **no** |
| `delegate` channel, one per process | `fleet.rs:1469` | **no** |
| one ssh connection per host, `supervised` map | `fleet.rs:1461` | **no** |
| root key signs every preview hostname | `preview.rs`, `vault::root` | **no** — one key, all orgs |
| preview hostname carries no org | `preview.rs:166` | **no** — needs org in the name or a global index |
| `AppState` + 9 services built once at boot | `lib.rs:242-272` | **no** — must become per-org or org-resolving |
| 5 background loops, one per process | `lib.rs:286-315` | **no** — each must iterate tenants |
| `sshkey.rs` `SCOPE = "firetower"` | `sshkey.rs:31` | **yes** — per-schema `secrets` gives each org its own key free |
| `installation` singleton | `db.rs:203` | **yes** — one row per schema, no code change |
| credential vault isolation | `vault.rs` | **yes** — structurally, not by predicate |

### The background loops are S's recurring tax

`reclaim` every 60 s (`reclaim.rs:32`), `schedules` on the same clock,
`telemetry` hourly (`telemetry.rs:780`), `updates::status` every 6 h
(`status.rs:14`), plus `watch_fallbacks` and `seed_builtin_skills`. Each runs
once per process today. Under S each must run once per tenant.

At 300 tenants that is 300 small queries a minute instead of one — 5/s, which
is nothing. At 10,000 it is 167/s of pure polling and the design wants a
proper queue. Worth saying plainly: **this is work S creates that R does not.**
Under R, `reclaim` keeps doing one unfiltered pass over everything. Budget
**one ticket** to make the loops tenant-aware, plus the per-tenant pool
registry they need.

### Cross-org reads

Only two places read across organisations today, and both already loop:
`skills.rs:2700` and `marketplace.rs:754`, both `SELECT id FROM organizations`
followed by per-org work. Under S they become "for each schema, connect and
do the work" — the same loop, a different connection.

**Aggregate views cost a UNION ALL across N schemas.** Measured:

| schemas | statement size | planning | execution | wall clock |
| ---: | ---: | ---: | ---: | ---: |
| 300 | 21 KB | 1.27 s | 76 ms | **0.30 s** |
| 1,000 | 71 KB | 2.67 s | 431 ms | **0.85 s** |

Fine for the nightly telemetry sweep. Not fine for anything interactive. If a
real cross-org admin console is wanted later, the answer is a small summary
table in the shared schema that each tenant writes to — not a 1,000-way union.

### A user in two organisations

**This does not exist today under either design.** `users` is
`unique (org_id, username)` with one row per person per organisation
(`migrations/server/20260825000001_init.sql:38-53`); `principals` is `unique (org_id, slug)`. A person in two
organisations is two rows, two identities, today. So "switching organisations"
is new work regardless, and under S with subdomain routing it is the natural
thing: two subdomains, two sessions, a switcher that changes hostname. Under R
it needs a new `memberships` table and an active-org concept threaded through
every request. **S is cheaper here, not more expensive.**

---

## 8. Reversibility, both directions

| move | cost | notes |
| --- | --- | --- |
| **S → a dedicated database per enterprise customer** | **nearly free** | `pg_dump --schema=org_x \| psql -d newdb`, measured at **0.85 s** per tenant at 301 schemas and **3.4 s** at 1,001, then point that org's pool at a different URL. **Not one line of application code changes**, because the code already has no idea which schema or database it is in. |
| **R → a dedicated database** | **hardest of the four** | 61 co-mingled tables, row-level export in foreign-key order, 107 FK constraints to satisfy per tenant, and `org_id` columns that are now meaningless but still filtered on. There is no `pg_dump` for "one tenant". |
| **R → S** | **moderate** | Data: per tenant, 61 `CREATE TABLE … AS SELECT` plus rebuilding 167 indexes and 107 constraints. Code: mostly *deletions*, and you can leave the `WHERE org_id` clauses in — redundant but correct — so the code side is benign. |
| **S → R** | **costs all of R, plus a data migration** | You would be doing every part of design R from scratch, and additionally merging N schemas into one. The only reason to make this move is scale past ~10,000 tenants, and at that point sharded databases (which S gives you cheaply) is the better answer anyway. |

**The asymmetry is the point.** S's cheap exit is toward *more* isolation,
which is the exit a hosted product actually takes — the first enterprise
customer who demands their own database, or their own region, or a different
backup schedule. R's cheap exit is toward *less*, which nobody asks for.

If reversibility is a real criterion, it favours S, and by more than the
build-cost difference.

---

## 9. Cost of S versus cost of R

Where "cost" is work to build, work to operate, and work to undo. Magnitudes
are in tickets, by which I mean a day or two of focused work each.

### To build

| | **S** | **R** |
| --- | --- | --- |
| add `org_id` to tables | 0 | **45 tables** (not 7 — see §10) |
| change query sites | 0 | **556**, of which 19 already have a `WHERE org_id` |
| pool/connection work | per-org pool registry, lazy, bounded — **2 tickets** | 1 ticket if you accept §3f's conclusion that R needs the same thing |
| org resolution per request | subdomain → schema middleware — **1 ticket** | the same middleware, for the same reason |
| auth bootstrap | included above | included above |
| migration step out of boot | **2 tickets** | 0 — one database, one migration |
| background loops per tenant | **1 ticket** | 0 |
| `vault.rs` advisory lock | 1 line | 1 line (same bug) |
| typed org-scoping wrapper | 0 | **3–5 tickets**, and it is the thing that has to be *perfect* |
| RLS backstop | 0 (unnecessary) | **2 tickets** and, as specified, **it does not work** (§3a) |
| preview hostname carries org | 1 ticket | 0 |
| **total** | **≈ 7 tickets** | **≈ 12–15 tickets** |

The ticket counts are close enough that they are not the argument. **The
argument is what happens when one of them is done imperfectly.**

* An imperfect ticket under S: a tenant's pool is misconfigured and that
  tenant's requests fail, loudly, for that tenant.
* An imperfect ticket under R: one query in 556 is missing `WHERE org_id` and
  one customer reads another customer's git tokens, silently, until somebody
  notices.

You told me to weigh this, so I am weighing it: **with one person reviewing
alone and agents writing the code, the 556-site version is the one I would not
ship.** Not because it cannot be done correctly, but because its correctness
is a property that has to be re-established on every pull request forever, by
the same person, against a file that grew by 100 query sites in the thirteen
days before I looked at it (§10). S's correctness is established once, in the
pool constructor, and new code inherits it.

### To operate

| | **S** | **R** |
| --- | --- | --- |
| deploy time added at 300 tenants | **+9 s** (measured) | 0 |
| provisioning a new tenant | 0.56 s | an `INSERT` |
| catalogue at 300 | 433 MB | 12 MB |
| per-connection memory | **flat** (2.7 MB, measured) | flat |
| a migration that fails partway | **leaves a split estate** — the real cost | all-or-nothing |
| noisy-neighbour blast radius | one schema | one table |
| per-tenant backup / restore / export | `pg_dump --schema`, **0.85 s** | does not exist |
| deleting a tenant | `DROP SCHEMA CASCADE` | 61 cascading deletes |
| cross-org aggregate | **0.30 s** at 300 (measured) | a `GROUP BY` |
| connection budget | needs care: N pools, bounded, lazy | one pool |

### To undo

See §8. S is cheap to leave toward more isolation; R is expensive to leave in
any direction.

### The connection budget is S's one genuine operational trap

The current pool is `max_connections(8)` for the whole process. N pools of 8
is 2,400 backends at 300 tenants, and Postgres defaults to 100. **This is
solvable and must be solved deliberately**: a bounded registry with
`min_connections(0)`, a small per-org `max_connections` (1–2), an idle timeout
that closes pools for quiet tenants, and an LRU cap on how many pools exist at
once. With a 2.7 MB per-backend cost, 200 live backends is 540 MB — fine. 2,400
is not. **Budget one ticket for the registry and treat its bounds as a
load-bearing decision, not a constant.**

If that bound turns out to be painful, PgBouncer in **session** mode in front
of it is the standard answer — but note it must be session mode, because
transaction pooling would hand a connection with one tenant's `search_path` to
another tenant's transaction, which is §2's leak with extra steps.

---

## 10. Reconciling 584 / 21 / 153

Your document's three numbers are **a coherent snapshot taken around
17–21 November 2026**, counted with line-based `grep` over
`crates/ft-server/src` without excluding inline `#[cfg(test)]` modules. I
reproduced all three from git history:

| your figure | my reproduction | at commit |
| ---: | --- | --- |
| **584** call sites | `git grep -h 'sqlx::query' -- crates/ft-server/src \| wc -l` = **585** | 2026-11-17 |
| **21** mention `org_id` | `… \| grep -icE 'where +org_id\|org_id *= *\$'` = **21** | 2026-11-17 |
| **153** direct `self.pool` | `git grep -h 'self\.pool' -- crates/ft-server/src/db.rs \| wc -l` = **153** | 2026-11-21 |

Today (HEAD `44f7a6c1`, 2026-11-30) the same commands give **685**, **19 /
28**, and **156**.

### How I counted, and which number to carry

I counted occurrences rather than lines, and split production from inline test
modules at the file's first **column-zero** `#[cfg(test)]` — an indented one
marks a single test-only helper, not the end of the production code. (My own
first pass got this wrong and truncated `db.rs` at line 124; the corrected
figures are below and are what the rest of this report uses.)

| | today |
| --- | ---: |
| `sqlx::query*` sites in `crates/ft-server/src`, all | 685 |
| — of which **production** | **556** |
| — of which inline `#[cfg(test)]` modules | 129 |
| production executions on `&pool`, no transaction | **404 (72%)** |
| production executions inside a transaction | 153 |
| production sites whose SQL mentions `org_id` at all | **56 (10%)** |

**Carry 556.** It is production-only, counts occurrences rather than lines,
and is the number of places that would need a correct `WHERE org_id` under
design R.

### Why the difference matters, and which way

The count grew from 585 to 685 in **thirteen days** — 233 commits touched
`crates/ft-server/src` in the last thirty. Tracing it back:

| date | `sqlx::query` lines |
| --- | ---: |
| 2026-10-10 | 353 |
| 2026-10-20 | 433 |
| 2026-11-01 | 488 |
| 2026-11-10 | 524 |
| 2026-11-17 | **585** |
| 2026-11-30 | **685** |

Roughly **+8 query sites a day, and accelerating.** The "too big to
hand-audit" argument does not merely survive the correction — it is stronger
than the document says, and it gets stronger every week the decision is
deferred. A scoping rule that has to be applied correctly to a population
growing at 8/day, reviewed by one person, is a different proposition from one
applied to a fixed 584.

### A bigger correction, in the same direction

Your document says seven tables have no org column. **Measured against the
live schema: 61 base tables, 15 carry `org_id`, 46 do not.**

The seven you named — `secrets`, `settings`, `sessions`, `events`,
`agent_lines`, `agents`, `workspaces` — are all in the list, along with 39
more: `agent_account_limits`, `agent_account_switches`, `agent_accounts`,
`agent_control_preferences`, `agent_fallbacks`, `agent_presence`,
`artifact_files`, `artifact_versions`, `blobs`, `component_off`,
`connector_clients`, `connector_pending`, `connector_tools`, `connectors`,
`deliveries`, `git_connections`, `git_identities`, `grants`,
`marketplace_entries`, `owed_teardowns`, `preview_annotations`,
`role_defaults`, `schedule_runs`, `schedule_triggers`, `secret_access`,
`session_controls`, `skill_defaults`, `skill_files`, `skill_pins`,
`skill_versions`, `team_members`, `team_positions`, `telemetry_digests`,
`update_checks`, `update_runs`, `update_steps`, `user_sessions`,
`workspace_repos` — plus `organizations`, which needs none.

**That is 45 tables needing a new column under design R, not 7.** A six-fold
difference in the largest single piece of R's migration work.

Two of them are worth naming individually:

* **`settings`** is `(key, value, updated_at)` with `key` as the primary key
  and no reference to anything. Under R its primary key has to change. Under
  S it is already correct.
* **`agent_lines`** reaches an organisation only via `sessions` → `users` —
  **two hops**. An RLS policy on it would either need `org_id` denormalised
  (backfilled, and kept right by application discipline forever) or a
  two-table subquery evaluated per row.

---

## 11. The cheaper adjacent thing

If I could say one sentence to the person making this decision:

> **The expensive half of design S is not the database — it is deciding which
> organisation a request belongs to before touching the database. Subdomain
> routing answers that in about a day, and the product already does hostname
> routing for previews.**

With `acme.firetower.app` → schema `org_acme` resolved in middleware from the
`Host` header:

* the auth bootstrap problem (§4.2) disappears — `user_sessions` stays in the
  tenant schema and **no query changes**;
* the preview-hostname problem (§4.3) disappears — put the org in the name;
* "a user in two organisations" becomes two subdomains and a switcher, which
  is how every hosted product people already use does it;
* the only global table is a tiny `orgs(subdomain → schema)` registry, and no
  foreign key crosses a schema boundary.

Without it, S needs identity in a shared schema and **52 of 107 foreign keys
per schema start crossing**, which costs most of S's advantage. With it, S is
roughly seven tickets.

---

## 12. What I could not determine

Named as such, because some of these matter.

1. **Behaviour under real concurrent multi-tenant load.** Every measurement
   here is a cold or lightly-loaded database with empty or test-sized tables.
   I did not run 300 tenants' worth of *traffic*. In particular I cannot tell
   you how a bounded pool registry behaves when 300 tenants are active at once
   and the LRU is thrashing — that needs a load test against the real handler
   stack, which is beyond a spike.
2. **Autovacuum behaviour over time.** I measured that it *tracks* 122,230
   relations at 1,001 schemas. I did not run a workload long enough to see
   whether autovacuum keeps up, or how `autovacuum_max_workers` and
   `autovacuum_naptime` need to change. This is the scaling risk I am least
   able to quantify from a spike, and it is the one I would test next.
3. **Whether `AppState` can be made per-org cheaply.** I read how it is built
   (`lib.rs:242-272`: nine services, each holding a pool clone, all
   constructed once) and I am confident the *shape* works — make the registry
   hand out a per-org `AppState` — but I did not build it. The 2-ticket
   estimate for the pool registry is my judgement, not a measurement.
4. **PgBouncer in session mode in front of N pools.** I reasoned about why
   transaction mode is unsafe here but did not test either mode.
5. **Disk growth with real tenant data.** All catalogue figures are for empty
   tables. The 478-schema suite run (1,606 MB, ~3.4 MB/tenant) is the closest
   I have to a real-data figure and it is still test-sized.
6. **Whether 1,080 tests actually exercise all 556 production query sites.**
   They pass under per-test schemas, which is strong evidence, but I did not
   measure SQL-level coverage. Some fraction of those 556 sites has never been
   run against a non-`public` schema. I would guess it is small, and I cannot
   prove it.
7. **`ft-worker`'s SQLite store** (`crates/ft-worker/src/store.rs`, 24 query
   sites) — out of scope here, and unaffected: it is a file on a worker
   machine, not the control plane's Postgres.

---

## 13. If you want to double-check me

```sh
# the spike database
docker compose -f spike/compose.yaml up -d

export DATABASE_URL=postgres://firetower:firetower@127.0.0.1:55499/firetower

# the leak, and what closes it
cargo test -p ft-server --test spike_schema_per_tenant  -- --ignored --nocapture --test-threads=1
# design R's backstop
cargo test -p ft-server --test spike_rls_backstop       -- --ignored --nocapture --test-threads=1
# what N schemas cost to migrate
SPIKE_SCHEMAS=50 \
cargo test -p ft-server --test spike_migrate_n_schemas  -- --ignored --nocapture --test-threads=1

# the "no query changes" proof — the real suite, every test in its own schema
cargo test -p ft-server --lib
```

The scaling figures in §6 come from `spike/` in this checkout:
`migrate_one.sh`, `clone.sh`, `measure.sql`, `plan_bench.sh`, `conn_mem.sh`,
`crossorg.sh`.

**Once more: this is a spike. Delete the branch.**
