# Spike: making row-per-tenant actually sound

**This is a throwaway spike on `agent/cloud-handoff-spike-design-r`. Nothing
in it is production code and none of it should be built on.** The deliverable
is this document. The code exists only to make it trustworthy, and it lives in
a crate called `spike-r` that depends on nothing in the product so that it
builds in seconds rather than minutes.

| file | what it proves |
| --- | --- |
| `crates/spike-r/tests/session_guc.rs` | 21 tests — whether session-scoped GUC works, and every way I tried to break it |
| `crates/spike-r/tests/rls_privileges.rs` | 14 tests — the privilege arrangement, fail-closed versus fail-open, writes, and the channels RLS does not close |
| `crates/spike-r/tests/acl_paths.rs` | 5 tests — the `access.rs` cross-tenant reach, against the real migrations |
| `spike-r/output.txt` | the full output of all 40 |

**40 tests, 0 failures**, against PostgreSQL 17 in Docker (`spike-r/compose.yaml`,
port 55601). The row-per-tenant decision is taken as given; none of this
revisits it.

```sh
docker compose -f spike-r/compose.yaml up -d
export DATABASE_URL=postgres://postgres:postgres@127.0.0.1:55601/firetower
for t in session_guc rls_privileges acl_paths; do
  cargo test -p spike-r --test $t -- --ignored --nocapture --test-threads=1
done
cargo test -p spike-r --test acl_paths the_copy_above   # not ignored: a drift check on access.rs
```

---

## The six answers, before the detail

| | |
| --- | --- |
| session-scoped GUC on checkout | **sound** — works outside a transaction, survived every leak I could build |
| the fact that decides it | `set_config(x, v, false)` is a **real session `SET`**, so unlike `SET LOCAL` it is not silently discarded outside a transaction — and `RESET` in `after_release` ran in every path including panic and cancellation |
| what it costs | **+0.12 to +0.18 ms median per checkout** over four runs — 0.20–0.25 ms becomes 0.35–0.38 ms on a trivial query. Two extra round trips |
| the failure mode you must name | **`before_acquire` never runs on a freshly-opened connection** (`sqlx-core-0.8.6/src/pool/inner.rs:355` vs `:481`). Measured: the first-ever read returned 0 rows |
| RLS as specified | still inert. `FORCE` + a non-owner, non-superuser, non-`BYPASSRLS` application role + a separate owner role is the minimum, and all three are required |
| `access.rs` | **defect confirmed.** Alice of org-a reached **four** of org-b's machines through four independent clauses |

And one finding nobody asked for, which I think is the most expensive thing in
this document: **eight unique indexes on `path` have no organisation in them**,
so today two organisations cannot both file a machine, a skill, a role, a
workspace, an artifact, an agent team, an agent account or a secret at the same
path. That is not an authorisation bug, it is a functional one, and it has to be
fixed before two tenants share a database at all.

---

# Question 1 — the mechanism, and whether the 276 sites must change

## 1.1 The verdict

**Sound. The 395 production query sites that run outside a transaction do not
have to change.**

The single fact that decides it: `SET LOCAL` is discarded outside a transaction
because it is *defined* as transaction-local, and Postgres only warns. A
session-level `set_config(…, false)` has no such qualifier — it is the same
thing as `SET`, it takes effect immediately, and it persists on the connection
until the session ends or something resets it. There is no silent-no-op case to
find, because there is no transaction for the setting to be scoped to.

```
OUTSIDE A TRANSACTION: org-a saw ["org-a-github-token"], org-b saw ["org-b-github-token"]
INSIDE A TRANSACTION: ["org-b-github-token"] — `begin()` acquires, so the hook has already run
```

Both hold. `Pool::begin()` acquires a connection and then sends `BEGIN`, so the
hook has already set the org by the time the transaction opens; the setting
therefore sits *outside* the transaction and a rollback cannot touch it.

```
ROLLBACK, ORG SET BEFORE BEGIN: still ["org-a-github-token"] afterwards
```

## 1.2 The exact pool configuration

```rust
// The ambient organisation for the current unit of work. Set by middleware,
// read by the pool. Nothing per-query sets anything.
tokio::task_local! {
    static CURRENT_ORG: Option<String>;
}

fn ambient_org() -> Option<String> {
    CURRENT_ORG.try_with(|o| o.clone()).ok().flatten()
}

async fn scope(conn: &mut PgConnection) -> Result<(), sqlx::Error> {
    // No ambient org → set nothing. The connection arrives reset, so the
    // policy admits nothing. Fail closed, never fall back to a default.
    if let Some(org) = ambient_org() {
        sqlx::query("SELECT set_config('app.current_org', $1, false)")
            .bind(org)
            .execute(conn)
            .await?;
    }
    Ok(())
}

PgPoolOptions::new()
    .max_connections(8)
    .min_connections(0)                      // see §1.4
    .acquire_timeout(Duration::from_secs(10))
    // Both hooks, not one. `before_acquire` is skipped for a connection the
    // pool has just opened; `after_connect` is the only hook that runs on
    // that path, and it runs on the acquiring task, so the task-local is
    // visible there.
    .after_connect(|c, _| Box::pin(scope(c)))
    .before_acquire(|c, _| Box::pin(async move { scope(c).await.map(|_| true) }))
    // Narrow. Not `RESET ALL` (§1.5), not `DISCARD ALL` (breaks sqlx).
    .after_release(|c, _| Box::pin(async move {
        c.execute("RESET app.current_org").await?;
        Ok(true)
    }))
    .connect(url)
```

Three things in that are load-bearing and each has a test:

1. **Both `after_connect` and `before_acquire`.** With `before_acquire` alone
   the first-ever checkout is unscoped.
2. **`min_connections(0)`.** Connections opened to reach a floor are created on
   a background task with no request behind them, and sqlx explicitly skips
   `after_release` for them (`inner.rs:411`).
3. **`RESET app.current_org`, narrow.** `RESET ALL` returns *every* setting to
   its session default, which destroys anything `after_connect` set.

## 1.3 The leak test, and everything that failed to break it

The previous spike's leak test, run against this arrangement:

```
LEAK TEST, SESSION SCOPE: a=["org-a-github-token"] b=["org-b-github-token"] unscoped=[]
800 INTERLEAVED READS, 4 CONNECTIONS: 0 crossings (before_acquire 796, after_connect 4, after_release 800)
```

Everything I tried, and what it did:

| what I did | result |
| --- | --- |
| org-a then org-b on the same pooled connection, no transaction | **no leak** — org-b read org-b |
| 800 interleaved reads, 2 orgs, 4 connections, 100 rounds | **0 crossings** |
| a read with no ambient org at all (a background loop) | **0 rows** — fails closed |
| handler **panics** with a connection checked out | next unscoped borrower saw `[]` |
| request **cancelled mid-flight** (`abort()` on the task) | next unscoped borrower saw `[]` |
| a query that **errors** (`SELECT 1/0`) | next unscoped borrower saw `[]` |
| a **transaction left aborted** and dropped without rollback | next unscoped borrower saw `[]` |
| `ROLLBACK` of a transaction opened after the hook ran | org survives, correctly |
| **savepoint rollback** of a transaction opened after the hook ran | org survives, correctly |
| a **`LISTEN` connection** (`PgListener`) | holds one `PoolConnection` for life; pinned to whichever org was ambient when built |

`after_release` runs from `PoolConnection::drop` on a spawned task *before* the
connection re-enters the idle queue, which is why the panic and cancellation
cases are safe. That is the same mechanism the previous spike found for
`search_path`, re-confirmed here on the GUC.

## 1.4 Where the hook does not run, or runs with the wrong org — named

**Five of them. One is a leak risk only if somebody "fixes" it badly; the other
four are liveness bugs that look like data loss.**

**(a) A freshly-opened connection skips `before_acquire`.** This is the one the
brief asked for by name.

```
FRESH CONNECTION SKIPS before_acquire: first read saw [] (hook ran 0 times),
                                       second saw ["org-a-github-token"] (hook ran 1 times)
```

`PoolInner::connect` calls `after_connect` and nothing else
(`sqlx-core-0.8.6/src/pool/inner.rs:355`); `before_acquire` only exists in
`check_idle_conn` (`:481`). So a pool scoped only in `before_acquire` hands out
an unscoped connection **every time it grows** — which is under load, which is
when nobody is watching. Repaired by setting in `after_connect` too:

```
after_connect ON THE ACQUIRING TASK: first-ever read saw ["org-a-github-token"]
```

**(b) `min_connections` opens connections with nobody behind them.**

```
min_connections: 4 connections opened, 4 of them with no ambient org
```

Harmless with `min_connections(0)`; a silent floor of unscoped connections
without it. sqlx also skips `after_release` for these (`inner.rs:411`), so they
never get scrubbed either — they are simply born clean and stay clean, which is
fine, but it means the floor is a population of connections the hooks have
never touched.

**(c) A held connection keeps the org it was checked out with.**

```
A HELD CONNECTION: work claiming to be org-b, on a connection checked out for
org-a, read ["org-a-github-token"]. The GUC follows the checkout, not the caller.
```

Only 3 production executions run on a held `PoolConnection` today, but this is
the shape that will grow, and it is the one case where the arrangement returns
*the wrong tenant's row* rather than none.

**(d) Work the handler spawns loses the ambient org.** This is the decay
surface, and it is large: **57 `tokio::spawn` sites in `crates/ft-server/src`**
plus 8 long-lived background tasks started in `lib.rs:273-315`.

```
SPAWNED WORK: in the handler ["org-a-github-token"]; in a task it spawned []
A LAZILY-PRODUCED BODY: read [] after the request scope ended
```

A `tokio::task_local` is per task. A spawned task, or a stream body produced
after the handler returned, starts with no ambient org. The result is zero rows
— fail-closed, which is the right failure — but it is a failure, and the repair
somebody will reach for when it bites is a default org or a last-known org,
which converts it straight back into the leak this whole arrangement exists to
prevent. **Ban that by name in review, the way `USING (… IS NULL OR …)` should
be banned.**

**(e) `PgListener` pins one connection to one org for its life.** Firetower has
no `LISTEN`/`NOTIFY` today. Adding one means adding a connection that is outside
the per-request scoping entirely.

## 1.5 What the reset breaks if you get it wrong

```
after_release `RESET ALL`           → next borrower's search_path is `"$user", public`
after_release `RESET app.current_org` → next borrower's search_path is `pg_catalog, public`
```

`RESET` returns a setting to its **session default**, not to whatever a previous
`SET` in the session gave it. `RESET ALL` therefore wipes anything
`after_connect` established — including the `search_path` that
`Db::open_for_test` binds at `db.rs:172`, which is how the entire 1,080-test
suite isolates itself. Use `RESET app.current_org`, the narrow form. (The
previous spike recommended `RESET ALL`; it is right that it is safe for the GUC
and wrong that it is safe in this codebase.)

`DISCARD ALL` remains out — it deallocates sqlx's prepared statements, as the
previous spike measured.

## 1.6 The trap that is specific to transactions

```
SET INSIDE A TRANSACTION, THEN ROLLBACK: was org-b inside, org-a after
SAVEPOINT ROLLBACK: was org-b, reverted to org-a
```

A session-scoped `set_config` issued **inside** a transaction is rolled back
with it, to whatever the connection carried before — which on a pooled
connection is the previous tenant. This is why the scoping has to live in the
acquire hook and not at the top of a handler that may already have opened a
transaction. It is also why `Db::pool()` being public and called **301 times**
matters: any of those 301 call sites could grow a "set the org here" line, and
a third of them are inside transactions.

## 1.7 What it costs

500 sequential round trips each, 8 connections, same query, same table. Four
runs, so the spread is visible rather than hidden:

| | median | p99 |
| --- | ---: | ---: |
| today — no hooks, no policy | 0.201 – 0.251 ms | 0.350 – 1.064 ms |
| `set_config` on acquire, no reset, no policy | 0.342 – 0.361 ms | 0.487 – 1.346 ms |
| `set_config` + `RESET` + the RLS policy | 0.346 – 0.382 ms | 0.516 – 1.987 ms |

**+0.12 to +0.18 ms median**, which is two extra round trips on a loopback
socket plus the policy's predicate. The reset's own share is small — the middle
row and the bottom row are within noise of each other — so the cost is
essentially the one `set_config`. On a query that does real work — and the scheduler's
due-triggers statement planned at 1.7 ms in the previous spike — it is noise.
Over a network link to a managed Postgres it is two RTTs, so budget ~1 ms
rather than ~0.125 ms, and note that it is paid **per checkout, not per
query**: a handler that runs six queries on one `PoolConnection` pays once.

## 1.8 Where this relies on per-site discipline — said plainly

Two places, and only two:

1. **Every unit of work must establish the ambient org.** Requests get it from
   middleware, once. Everything else — 57 spawn sites, 8 background loops, the
   delegate channel, any future `LISTEN` — must do it explicitly. The failure
   is zero rows, not a leak, so it is loud in testing and quiet in production.
2. **Nobody may add a fallback.** `ambient_org()` returning `None` must mean
   "set nothing". The moment it means "use the last one" or "use the only one",
   the leak is back.

Everything else — all 556 production query sites, all 301 `.pool()` handles —
inherits the scoping without knowing it exists. That is the property the brief
asked for, and it holds.

## 1.9 The honest alternative, for the record

Session scope is sound, so the 276-site rewrite is not needed. But if it ever
were: wrapping 395 pool-executed sites in transactions is not a mechanical
change. It converts 395 independent statements into 395 transactions on a pool
of 8 connections, serialises work that is currently concurrent, and introduces
a lock-ordering surface the codebase does not have today. I would cost it at
**6–10 tickets and a performance regression of unknown size** — and it would
still not fix the 57 spawn sites, because those have no transaction either.

---

# Question 2 — making RLS not inert

## 2.1 What the previous spike measured, re-measured without a superuser

The previous spike showed a superuser walks through `FORCE`. The sharper
finding is that **you do not need a superuser for RLS to be inert** — merely
owning the table is enough, and `db.rs:108` makes the application the owner of
every table by running `sqlx::migrate!` through its own pool.

```
ENABLE, non-superuser OWNER, no org set: 2 of 2 rows. RLS is inert.
FORCE,  non-superuser OWNER, no org set: 0 of 2 rows. Fails closed.
APP ROLE: no org → 0 rows; org-a → 1 row. Deny by default holds.
SUPERUSER saw 2 of 2; BYPASSRLS saw 2 of 2. Neither is bound by FORCE.
```

So all three are required, and each closes a different hole:

* **`FORCE ROW LEVEL SECURITY`** — or the owner is exempt.
* **a non-owner application role** — or the application *is* the owner.
* **not superuser, not `BYPASSRLS`** — or `FORCE` is irrelevant.

## 2.2 The working arrangement, as SQL

```sql
-- ── roles ──────────────────────────────────────────────────────────────
-- The owner. Runs migrations. Never serves a request.
CREATE ROLE firetower_owner LOGIN PASSWORD :'owner_password'
    NOSUPERUSER NOBYPASSRLS NOCREATEROLE;

-- The application. Serves every request. Owns nothing.
CREATE ROLE firetower_app   LOGIN PASSWORD :'app_password'
    NOSUPERUSER NOBYPASSRLS NOCREATEROLE;

-- ── the schema ─────────────────────────────────────────────────────────
ALTER SCHEMA public OWNER TO firetower_owner;
REVOKE CREATE ON SCHEMA public FROM PUBLIC, firetower_app;
GRANT  USAGE  ON SCHEMA public TO firetower_app;

-- ── per table, for every one of the 61 ─────────────────────────────────
ALTER TABLE secrets OWNER TO firetower_owner;
ALTER TABLE secrets ENABLE  ROW LEVEL SECURITY;
ALTER TABLE secrets FORCE   ROW LEVEL SECURITY;   -- without this, nothing

-- The one to write. `nullif` is not decoration: see §2.4.
CREATE POLICY one_org ON secrets
    USING      (org_id = nullif(current_setting('app.current_org', true), ''))
    WITH CHECK (org_id = nullif(current_setting('app.current_org', true), ''));

GRANT SELECT, INSERT, UPDATE, DELETE ON secrets TO firetower_app;

-- ── so a table added next spring is readable without a new GRANT ───────
ALTER DEFAULT PRIVILEGES FOR ROLE firetower_owner IN SCHEMA public
    GRANT SELECT, INSERT, UPDATE, DELETE ON TABLES    TO firetower_app;
ALTER DEFAULT PRIVILEGES FOR ROLE firetower_owner IN SCHEMA public
    GRANT USAGE                        ON SEQUENCES  TO firetower_app;
```

Measured: `ALTER DEFAULT PRIVILEGES` works — a table created afterwards was
readable by the app role with no new `GRANT`. **Note the asymmetry and treat it
as the main operational risk of this whole design: the grants are inherited
automatically, the policies are not.** A table added by a later migration is
readable by everyone and protected by nothing. §2.6 has the check.

What the application role cannot do, measured:

```
ALTER TABLE … DISABLE ROW LEVEL SECURITY    must be owner of table
ALTER TABLE … NO FORCE ROW LEVEL SECURITY   must be owner of table
DROP POLICY one_org ON …                    must be owner of relation
CREATE POLICY mine ON …                     must be owner of table
ALTER TABLE … OWNER TO firetower_app        must be owner of table
CREATE TABLE …                              permission denied for schema public
TRUNCATE …                                  permission denied for table
```

`TRUNCATE` is worth noticing: **RLS policies do not apply to `TRUNCATE` at
all**, so the only thing that stops it is the missing privilege. Never grant
`TRUNCATE` to the application role.

## 2.3 What `db.rs:108` has to become

Today:

```rust
async fn migrated(pool: PgPool) -> Result<Self> {
    sqlx::migrate!("../../migrations/server").run(&pool).await
}
```

One pool, used for migrations and then for every request. **That cannot carry
into an RLS deployment**, for three independent reasons:

1. The role that runs the migrations owns the tables, and the owner is exempt
   unless `FORCE` is set — and `FORCE` would then break the migrations, because
   a migration that backfills or copies rows would be filtered by a policy
   against a GUC nobody set.
2. The migration role needs `CREATE` on the schema; the application role must
   not have it.
3. The `after_release` reset and the acquire hooks are wrong for migrations.

It has to become **two connection strings and two pools**:

```rust
pub async fn open(app_url: &str, migrate_url: &str) -> Result<Self> {
    // A pool of 1, opened for the migration and closed after it. No hooks.
    let migrator = PgPoolOptions::new().max_connections(1).connect(migrate_url).await?;
    sqlx::migrate!("../../migrations/server").run(&migrator).await?;
    migrator.close().await;

    // And the one every request uses, which can neither migrate nor see
    // across organisations.
    let pool = scoped_pool(app_url)?;          // §1.2
    Ok(Self { pool })
}
```

Cost: **one ticket**, plus an environment variable (`DATABASE_MIGRATE_URL`),
plus the compose file and `deploy/firetower.yml` creating two roles instead of
one. The self-hosted single-tenant installation can point both at the same
superuser and lose nothing, which is what keeps this from being a breaking
change for existing deployments — but say so explicitly in the deploy docs,
because an installation that does that has no RLS backstop, and that should be
a stated property rather than an accident.

## 2.4 Fail closed next to fail open

Five policy bodies, one table holding three rows — org-a's, org-b's, and one
whose `org_id` is the empty string (a half-finished backfill, a deleted tenant's
leftovers, a default that fired):

```
  strict         | GUC never set: ERROR: unrecognized configuration parameter | GUC = '': 1 rows
  missing_ok     | GUC never set: 0 rows                                      | GUC = '': 1 rows
  nullif + ok    | GUC never set: 0 rows                                      | GUC = '': 0 rows
  coalesce-self  | GUC never set: 3 rows                                      | GUC = '': 1 rows
  or-is-null     | GUC never set: 3 rows                                      | GUC = '': 1 rows
```

```sql
-- ✅ WRITE THIS. Zero rows when unset, zero rows when empty.
USING (org_id = nullif(current_setting('app.current_org', true), ''))

-- ⚠️  Safe but loud. Every unscoped query becomes a 500.
USING (org_id = current_setting('app.current_org'))

-- ⚠️  Safe when unset; admits the orphan row when the GUC is the empty string.
USING (org_id = current_setting('app.current_org', true))

-- ❌ FAILS OPEN. Admits every organisation. Ban both by name in review.
USING (org_id = coalesce(current_setting('app.current_org', true), org_id))
USING (current_setting('app.current_org', true) IS NULL OR org_id = current_setting('app.current_org', true))
```

The empty-string case is not hypothetical. Measured end to end:

```
EMPTY-STRING ORG: `set_config(..., '')` with the naive policy read ["a-row-with-no-org"]
```

A middleware that resolves "no organisation" to `""` rather than to "set
nothing" turns the `missing_ok` policy into a reader of every orphaned row in
the database. `nullif` costs nothing and closes it.

## 2.5 Writes

```
WRITES AS org-a, TARGETING org-b:
  FOR ALL USING only                   INSERT: refused   UPDATE→org-b: refused   rows planted: 0
  FOR ALL USING + WITH CHECK           INSERT: refused   UPDATE→org-b: refused   rows planted: 0
  split, FOR INSERT WITH CHECK (true)  INSERT: ACCEPTED  UPDATE→org-b: 0 moved   rows planted: 1
```

* A `FOR ALL` policy with only `USING` **reuses `USING` as the `WITH CHECK`**,
  so it already refuses the cross-tenant insert and refuses to move a row out of
  its org. Good default.
* Writing `WITH CHECK` explicitly changes nothing and is still worth doing,
  because it survives somebody later splitting the policy by command.
* The split form is where it breaks. A separate `FOR INSERT WITH CHECK (true)`
  — which is exactly what somebody writes when an insert is being refused and
  they want it to stop — lets org-a **plant a row inside org-b**, and the policy
  then hides it from org-a, so the only person who ever sees it is the victim.

## 2.6 The channels RLS does not close

**(a) A table nobody enabled it on.**

```
A TABLE WITH NO POLICY: org-a saw 2 of 2 rows. The catalogue query names it: ["rp_forgot_3"]
```

This is the likeliest way this design fails in year one: a migration adds a
table, inherits the `GRANT` from `ALTER DEFAULT PRIVILEGES`, and nobody writes
the three `ALTER`/`CREATE POLICY` lines. The check is one query and belongs in
the test suite as a hard assertion:

```sql
SELECT c.relname
  FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace
 WHERE n.nspname = current_schema() AND c.relkind = 'r'
   AND c.relname <> '_sqlx_migrations'
   AND NOT (c.relrowsecurity AND c.relforcerowsecurity);
-- must return zero rows
```

Add a second assertion that every such table has at least one policy in
`pg_policy`, because `FORCE` with no policy denies everything and would be
caught by a failing test rather than a leaking one — still worth a clear
message.

**(b) A view runs as its owner.**

```
A VIEW OWNED BY THE TABLE OWNER, READ BY THE APP ROLE AS org-a (2 rows in the table):
  ENABLE only        direct 1 | plain view 2 | security_invoker view 1
  ENABLE + FORCE     direct 1 | plain view 1 | security_invoker view 1
```

Without `FORCE`, a view owned by the table owner hands over **every
organisation's rows**, because the policies under it are evaluated as the view
owner, who is exempt. This matters here because `directory_access`
(`20260929120000_people_teams_and_paths.sql`) is a view over `grants`, `users`,
`teams` and `team_members`, and `access.rs` joins it in **every authorisation
predicate in the product**.

With `FORCE` it is safe — because the policy keys on a session GUC rather than
on `current_user`, so the view owner evaluates the same predicate the caller
would. That is a happy accident of this policy shape, not a general property.
**If any policy is ever written against `current_user`, every view becomes a
bypass.** Create views `WITH (security_invoker = true)` anyway; it costs nothing
and it removes the dependency on that accident.

**(c) Unique violations are a yes/no oracle.**

```
UNIQUE LEAK: org-a sees 0 rows of that table.
    code    23505
    message duplicate key value violates unique constraint "…_slug_key"
    detail  (suppressed)
    same table with NO policy: detail  Key (slug)=(acme-production) already exists.
```

Two halves, and the good news is the larger one. **Postgres suppresses the
`DETAIL` when RLS is active for the querying role**, so the colliding *value* is
not echoed back — confirmed by running the identical insert against the same
table with the policy removed, where the value is quoted in full. What survives
is the SQLSTATE and the constraint name, which is still a perfect existence
oracle: "is there an organisation out there with a workspace called X" is one
failed insert away.

The fix is not to hide the error. It is to put `org_id` in the index:

```
UNIQUE (org_id, slug): the same slug inserts cleanly. No channel.
```

Every unique index that does not carry `org_id` is both an oracle and a
functional collision. §2.7 lists them.

**(d) Foreign keys bypass row security by design.**

```
FK ORACLE: org-a sees 0 parent rows. Referencing org-b's id: ACCEPTED.
           Referencing an id that does not exist: violates foreign key constraint
```

Postgres performs referential-integrity checks with row security off, by
specification. So a tenant can distinguish "that id exists" from "that id does
not" by trying to reference it — and, worse, **the reference succeeds**, leaving
a row in org-a's table pointing at a row in org-b's. The application will later
join across it. With ULID keys the ids are not guessable, so this is a
confirmation oracle rather than an enumeration one; but `sessions`,
`workspaces`, `skill_versions` and `artifact_versions` all take ids from
request bodies, so "not guessable" is doing work that should be done by a check.

Mitigation is a composite foreign key — the repo already has the pattern:
`principals_id_org` exists precisely so `users (id, org_id)` can reference
`principals (id, org_id)` and the two can never disagree
(`20260929120000_people_teams_and_paths.sql:124-131`). Doing that for every
cross-tenant-reachable FK is **the single largest piece of migration work this
design implies** — 107 foreign keys, of which most would want the org in them.

**(e) A sequence has no policy.**

```
SHARED SEQUENCE: org-a drew 1 then 11. The gap of 10 is exactly what org-b did in between.
```

`sessions.number` comes from `session_number_seq`. Under row-per-tenant every
organisation draws from it, so session numbers are globally increasing and
**each tenant can measure every other tenant's throughput by watching its own
numbers**. It is also a product bug — a customer's first session is numbered
4,812. `sessions_number_key` is unique on `number` alone, so the fix is
`(org_id, number)` plus a per-org counter, which is a real migration rather than
a one-liner.

**(f) Not measured, flagged:** `pg_stats` and `EXPLAIN (ANALYZE)` row estimates
expose cross-tenant cardinality to anybody who can reach them. Neither is
reachable from the application role as configured, but `EXPLAIN` is a tempting
thing to add to a debug endpoint.

## 2.7 The unique indexes that have no organisation in them

Measured against the real migrations:

| index | on | consequence |
| --- | --- | --- |
| `hosts_path_unique` | `hosts (path)` | two orgs cannot both have `d.shared.builder` |
| `workspaces_path_unique` | `workspaces (path)` | same |
| `skills_by_path` | `skills (path)` | same |
| `roles_by_path` | `roles (path)` | same |
| `artifacts_by_path` | `artifacts (path)` | same |
| `agent_teams_by_path` | `agent_teams (path)` | same |
| `agent_accounts_path_unique` | `agent_accounts (path)` | same |
| `secrets_path_unique` | `secrets (path) WHERE path IS NOT NULL` | same |
| `roles_author_key` | `roles (subpath(path,0,nlevel-1), author_key)` | same, on a prefix |
| `sessions_number_key` | `sessions (number)` | §2.6(e) |
| `settings_pkey` | `settings (key)` | one row per installation, not per org |
| `secrets_pkey` | `secrets (scope, name, owner)` | two orgs' `firetower`/`ssh` key contend for one row |
| `git_connections_kind_git_host_label_key` | `(kind, git_host, label)` | two orgs cannot both add a GitHub Enterprise called "Internal" |
| `connector_pending_pkey` | `(state)` | a PKCE state collision across orgs |
| `telemetry_digests_pkey` | `(day)` | one digest for the installation |
| `blobs_pkey` | `(hash)` | deliberate dedup — see §3 |
| `update_checks_pkey` | `(singleton)` | platform-owned, correct as is |
| `installation_pkey` | `(singleton)` | platform-owned, meaningless under multi-tenant |

```
PATH COLLISION ACROSS TENANTS: duplicate key value violates unique constraint "hosts_path_unique"
```

**This is a blocker, not a finding.** Before two organisations share a database,
the eight path indexes have to become `(org_id, path)` — or the path format has
to carry the org, which is §4.4's option and fixes the ACL defect at the same
time.

---

# Question 3 — which tables actually need policies

## 3.1 The count

**61 base tables. 15 carry `org_id`. 46 do not, of which `organizations` needs
none — so 45.** The four buckets below are 32 + 21 + 6 + 2 = 61. The previous spike's number is confirmed exactly.

The fifteen that have it: `agent_teams`, `artifacts`, `consumption_events`,
`consumption_tasks`, `directories`, `hosts`, `installation`, `marketplaces`,
`principals`, `repos`, `roles`, `schedules`, `skills`, `teams`, `users`.

**The four the handoff proposed — `secrets`, `sessions`, `events`,
`agent_lines` — are all in the 45**, and none of the fifteen that already carry
`org_id` is among them. That is the shape of the security review's objection:
the proposal protects four payload tables and leaves every table that decides
*who may do what* out of scope.

## 3.2 The classification

**Legend.** `org_id?` — does it need the column. `RLS?` — does it need a policy.
**T** tenant data, **A** authority/control, **P** platform-owned, **I**
indifferent. "hops" is how far the nearest `org_id` is today.

### Authority / control data — 32 tables

These decide who may do what, or where work and credentials are sent. A wrong
row here makes the service act on an attacker's behalf with a correctly
encrypted credential.

| table | org_id? | RLS? | hops | note |
| --- | --- | --- | --- | --- |
| `users` | has | **yes** | 0 | identity |
| `principals` | has | **yes** | 0 | every grant subject |
| `teams` | has | **yes** | 0 | |
| `team_members` | **add** | **yes** | 1 | membership is a grant |
| `agent_teams` | has | **yes** | 0 | |
| `team_positions` | **add** | **yes** | 1 | who in a team runs which role |
| `directories` | has | **yes** | 0 | the grant target |
| `grants` | **add** | **yes** | 1 | the grant itself |
| `hosts` | has | **yes** | 0 | where work runs |
| `repos` | has | **yes** | 0 | remote, `setup`, `env_file`, `connection_id` |
| `roles` | has | **yes** | 0 | pins a host, an agent account, a delegate scope |
| `role_defaults` | **add** | **yes** | 1 | what you start as without choosing |
| `skills` | has | **yes** | 0 | instructions that run |
| `skill_versions` | **add** | **yes** | 1 | the body that runs |
| `skill_pins` | **add** | **yes** | 1–2 | what a live session is running |
| `skill_defaults` | **add** | **yes** | 1 | ticked when you start work |
| `component_off` | **add** | **yes** | 1 | turning a tool off |
| `agent_accounts` | **add** | **yes** | 1 | whose subscription work spends |
| `agent_fallbacks` | **add** | **yes** | 2 | which account it falls back to |
| `agents` | **add** | **yes** | 1 | mode: accept edits without asking |
| `agent_control_preferences` | **add** | **yes** | 1 | |
| `session_controls` | **add** | **yes** | 2 | approval policy, sandbox |
| `schedules` | has | **yes** | 0 | start an agent with nobody present |
| `schedule_triggers` | **add** | **yes** | 1 | when it fires |
| `connectors` | **add** | **yes** | 1 | where credentials are sent |
| `connector_clients` | **add** | **yes** | 1 | authorize/token/register URLs |
| `connector_pending` | **add** | **yes** | 1 | the PKCE verifier, in flight |
| `git_identities` | **add** | **yes** | 1 | what signs a commit |
| `git_connections` | **add** | **yes** | — | `base_url`, `api_base`, `client_id` — where OAuth goes. See §3.4; the worst row here |
| `marketplaces` | has | **yes** | 0 | where plugins and skills come from |
| `marketplace_entries` | **add** | **yes** | 1 | what the catalogue offers to install |
| `secret_access` | **add** | **yes** | — | the vault audit chain. See §3.4 |

### Tenant data — 21 tables

Payload. A leak here is a disclosure; it does not make the service act.

| table | org_id? | RLS? | hops |
| --- | --- | --- | --- |
| `secrets` | **add** | **yes** | 1 (via `created_by`, nullable) |
| `sessions` | **add** | **yes** | 1 |
| `agent_lines` | **add** | **yes** | 3 |
| `events` | **add** | **yes** | 1 via `hosts`, 3 via `sessions` |
| `workspaces` | **add** | **yes** | 1 |
| `workspace_repos` | **add** | **yes** | 2 |
| `artifacts` | has | **yes** | 0 |
| `artifact_versions` | **add** | **yes** | 1 |
| `artifact_files` | **add** | **yes** | 2 |
| `preview_annotations` | **add** | **yes** | 3 |
| `deliveries` | **add** | **yes** | 2 |
| `consumption_events` | has | **yes** | 0 |
| `consumption_tasks` | has | **yes** | 0 |
| `schedule_runs` | **add** | **yes** | 1 |
| `agent_account_limits` | **add** | **yes** | 3 |
| `agent_account_switches` | **add** | **yes** | 2 |
| `agent_presence` | **add** | **yes** | 1 |
| `owed_teardowns` | **add** | **yes** | 1 |
| `connector_tools` | **add** | **yes** | 1 |
| `skill_files` | **add** | **yes** | 2 |
| `user_sessions` | **add** | **see §3.3** | 1 |

### Platform-owned — 6 tables

Installation-wide. **A tenant must not be able to write to any of these.**

| table | org_id? | RLS? | what stops a tenant writing |
| --- | --- | --- | --- |
| `organizations` | n/a | **yes, read-only** | `REVOKE INSERT, UPDATE, DELETE … FROM firetower_app` + a `FOR SELECT` policy on `id = current org` |
| `installation` | has | **yes, read-only** | same. Meaningless under multi-tenant; §3.5 |
| `settings` | — | **no — revoke instead** | `GRANT SELECT` only. PK is `key`; adding `org_id` means deciding which settings are per-org, and today's two (`setup.completed`, the OAuth client id) are not |
| `update_checks` | — | **no — revoke instead** | `GRANT SELECT` only |
| `telemetry_digests` | — | **no — revoke all** | the app role needs neither read nor write; a separate platform job owns it |
| `blobs` | — | **no — see §3.4** | `GRANT SELECT, INSERT` only; never `DELETE` |

Revoking is stronger than a policy here, and simpler: a policy that must be
right is a thing to get wrong, a missing `GRANT` is not. Say it in the migration
as a comment, because the `ALTER DEFAULT PRIVILEGES` in §2.2 will otherwise hand
these back the next time one of them is recreated.

### Indifferent — 2 tables

| table | note |
| --- | --- |
| `update_runs` | see §3.4 — genuinely ambiguous, half platform and half tenant |
| `update_steps` | child of `update_runs` |

(`_sqlx_migrations` is the 62nd table in a real deployment. It is owned by the
migration role and the application role needs no grant on it at all — revoke,
do not police.)

## 3.3 `user_sessions` is special and needs saying

`user_sessions` is how the request's organisation is *discovered*
(`auth.rs:362` → `accounts.rs:803`, `UPDATE user_sessions … WHERE token_hash =
$1`). It is looked up **before** any organisation is known, so a policy on it
would deny the lookup that establishes the org, every time.

Three ways out:

1. **Resolve the org from the request first** — a subdomain, as the previous
   spike recommended for design S. Then `user_sessions` can carry `org_id` and
   a policy, and the lookup runs with the org already set. Cheapest, and it is
   the same ticket either design needs.
2. **Leave `user_sessions` without a policy** and rely on the token being a
   256-bit secret. Defensible, and it is what the token is for — but it makes
   the authentication table the one table with no backstop, which is an
   uncomfortable sentence to have in a security review.
3. **Make the token self-describing** — prefix it with the org id, so the
   lookup can set the GUC before it runs. Cheap, and it changes the token
   format, which means every stored session is invalidated once.

I would do (1) and treat (3) as the fallback. **This is the one structural
decision in question 3 that cannot be deferred**, because every other table's
policy depends on the org being known, and this is where it becomes known.

## 3.4 The ambiguous ones — name them now

These are the arguments that will happen later. Nine of them.

**`blobs`.** Content-addressed bytes, `ON CONFLICT DO NOTHING`
(`skills.rs:3927`), deduplicated across every skill in the installation. Under
row-per-tenant that means **org A's and org B's identical file are one row**.
Adding `org_id` means either duplicating bytes per tenant or a junction table
`(org_id, hash)` — and the dedup is itself an oracle, because inserting a blob
that already exists is measurably different from inserting one that does not.
My recommendation: a junction table, `GRANT SELECT, INSERT` only on `blobs`
itself, and accept the dedup oracle as a documented residual. But it is a
decision, not a detail.

**`git_connections`.** No `org_id`, holds `base_url`, `api_base` and
`client_id` — *where OAuth flows are sent*. One row is the built-in GitHub;
`providers.rs:868` lets a signed-in person add more. Under row-per-tenant,
**org A adding a GitHub Enterprise connection makes it visible to org B**, and
`repos.connection_id` points at it. A tenant who adds a connection whose
`base_url` is theirs, and who gets another tenant's user to pick it, receives
that tenant's device-flow authorisation. This is the single worst row in the
classification and it is currently platform-shaped and tenant-writable. It needs
`org_id`, a policy, **and** a rule that `builtin` rows are not tenant-writable.

**`marketplaces` and `marketplace_entries`.** `marketplaces` has `org_id` and a
`builtin` flag; `marketplace_entries` is a catalogue synced from it. A built-in
marketplace is installation-wide; a tenant-added one is not. Derived rows under
a shared parent are the ambiguity. Simplest honest answer: give every
organisation its own row for the built-in marketplace, as `seed_builtin_skills`
(`lib.rs:341`) already does for skills, and lose the sharing.

**`settings`.** `(key, value)`, primary key `key`. Two keys today —
`setup.completed` and an OAuth client id — and both are genuinely
installation-wide. Under multi-tenant, `setup.completed` becomes per-org and the
client id does not. The primary key has to change to `(org_id, key)` with
`org_id = ''` meaning the platform, or the table has to split in two. **Split
it**; a magic empty string in a primary key is how §2.4's empty-org bug gets
into production.

**`update_runs` / `update_steps`.** One row holds
`{"controlPlane": bool, "hostIds": [...]}`. The control plane is the platform's;
the hosts are a tenant's. In a hosted deployment a tenant must not be able to
upgrade the control plane at all, so the row has two owners. Either split
control-plane runs from host runs, or make the whole table platform-owned and
remove host upgrades from the tenant-facing product. I would do the latter in a
hosted deployment and keep the current behaviour for self-hosters, which means
the table is platform-owned and the API is gated, not the row.

**`secret_access`.** The vault's hash chain, plus a **global** advisory lock:
`APPEND_LOCK` is a constant (`vault.rs:190`) and `pg_advisory_xact_lock` is per
database (`vault.rs:656`). Under row-per-tenant every organisation's
credential-access audit serialises on one lock, on the hottest security path in
the product, and `SELECT digest FROM secret_access ORDER BY id DESC LIMIT 1`
chains one organisation's entries onto another's. The repo already has the right
pattern at `db.rs:3970` and did not carry it to the vault. **Worse under RLS:**
once `secret_access` has a policy, that `ORDER BY id DESC LIMIT 1` returns the
org's own last digest — correct — but a background path with no ambient org gets
`NULL` and silently starts a *new* chain. An audit chain that breaks quietly is
the one thing an audit chain must not do. Make it fail loudly.

**`agent_lines`.** Three hops to an organisation (`sessions` → `users` →
`org_id`). A policy would be a three-table subquery per row on the transcript
table, which is the highest-volume table in the product. `org_id` has to be
denormalised and backfilled, and then kept right by application discipline
forever — which is exactly the kind of control this design was chosen to avoid.
Same shape, less volume: `agent_account_limits`, `preview_annotations`,
`update_steps`.

**`secrets`.** Primary key `(scope, name, owner)` with `owner = ''` meaning the
installation itself. `sshkey.rs:31` uses `SCOPE = "firetower"` with
`Key::shared`, so **under row-per-tenant every organisation contends for one
row** and one org's ssh key silently overwrites another's. The primary key has
to become `(org_id, scope, name, owner)`. This is a migration on the credential
vault and getting it wrong is unrecoverable.

**`events`.** Reaches an org two ways — `host_id` (1 hop) and `session_id` (3
hops) — and they can disagree. Also the live leak the previous spike found:
`GET /api/v1/events/stream` (`api/events.rs:70-90`) subscribes to the
process-wide broadcast with no filter and replays through `Db::events_since`
(`db.rs:3010`), which is `WHERE id > $1` and nothing else. RLS would close the
database half once `events` has `org_id`; the broadcast half is in `Fleet` and
is not a database problem at all.

## 3.5 What RLS cannot reach

Worth one paragraph so it is not forgotten: `Fleet` (`fleet.rs:1375-1494`) is
twelve `HashMap`s, a broadcast channel and a delegate channel, all process-wide,
all keyed by globally-unique ULIDs. No database policy touches any of it. Given
a session id, `Fleet` hands over its terminal, its conversation broadcast or its
worker channel without asking whose it is. That is an authorisation bug class
RLS does not address and the design should not be presented as addressing.

---

# Question 4 — the ACL defect

## 4.1 Confirmed

`access.rs:104` (`reachable`), `access.rs:127` (`filed_within`) and
`access.rs:137` (`filed_where`) contain no
organisation qualifier. Asserted against the source so this cannot drift:

```
CONFIRMED IN SOURCE: neither `reachable` nor `filed_where` mentions org_id.
```

Meanwhile `principals_by_slug` is `(org_id, slug)` and `directories_by_slug` is
`(org_id, slug)` — both at
`20260929120000_people_teams_and_paths.sql:118,180`. Slugs are unique *per
organisation*, and the predicate compares them *globally*.

## 4.2 The measurement

Real migrations, real `directory_access` view, two organisations each with a
person slugged `alice`, a directory slugged `shared` and a team slugged
`platform`. Alice of org-a holds a viewer grant on **her own** org's `shared`.

```
ALICE OF org-a, `filed_where` as written:    ["org-a/a-builder", "org-b/b-builder",
                                              "org-b/b-named", "org-b/b-personal", "org-b/b-team"]
ALICE OF org-a, with one org conjunct added: ["org-a/a-builder"]
```

**Four of org-b's machines, through four independent clauses:**

| clause | how it crosses |
| --- | --- |
| directory grant | org-b's host at `d.shared.b_builder` matches alice's grant on **org-a's** `shared` |
| personal root | org-b's host at `u.alice.b_personal` matches `'u.' \|\| me.slug` for org-a's alice |
| named exception | org-b's host with `extra_perms {"u/alice": "admin"}` matches org-a's alice's key |
| team exception | org-b's host with `extra_perms {"t/platform": "admin"}` matches org-a's `platform` team |

A control host filed at `d.finance.b_private` was correctly not reached, so the
predicate is working exactly as designed — the design just has no concept of an
organisation in it.

The resolved-once form crosses identically:

```
`reachable` + `filed_within`: ["org-a/a-builder", "org-b/b-builder", "org-b/b-named"]
```

The query used is `hosts_for` (`db.rs:991`) verbatim: `WHERE {filed_where} AND
{in_the_fleet}` and nothing else. **`hosts` already has `org_id` and the query
does not use it.** `one_session` (`db.rs:2209`) is the same shape through an
unscoped `JOIN workspaces w ON w.id = s.workspace_id`; there the session id is a
ULID so it is a confirmation rather than an enumeration, but `hosts_for`,
`list_skills`, `list_roles`, `list_accounts` and the rest are plain lists with
no id to guess.

## 4.3 The cost of the one-conjunct fix

```rust
pub fn filed_where(alias: &str, person: usize, at_least: Level) -> String {
    format!(
        "({alias}.org_id = (SELECT me.org_id FROM principals me WHERE me.id = ${person}) \
          AND {})", /* …the existing body… */
    )
}
```

Measured: this reduces alice's five results to one. The signature does not
change, so **the 48 call sites that paste `filed_where` and `filed_within` do
not change either** — the predicate threads cleanly, the extra subquery is a
primary-key lookup, and the asker's org is resolved once per query.

The cost is not in the predicate. It is that **half the tables it is pasted
against cannot answer it**:

```
TABLES WITH AN ACL `path`, AND WHETHER THEY COULD ANSWER `org_id = $me`:
  agent_accounts         NO      agent_teams          yes
  artifact_files         NO      artifacts            yes
  component_off          NO      consumption_events   yes
  hosts                  yes     repos                yes
  roles                  yes     secrets              NO
  skill_files            NO      skills               yes
  workspace_repos        NO      workspaces           NO
```

**Six of the fourteen ACL-bearing tables have no `org_id` — including
`workspaces` and `secrets`**, which are the two the predicate is pasted against
most. So the fix is:

| | |
| --- | --- |
| change `reachable` and `filed_where` | **2 functions, ~15 lines** |
| change their call sites | **0** |
| add `org_id` to 6 ACL-bearing tables, backfilled, not null | part of the 45 |
| add `org_id` to the 8 unique path indexes (§2.7) | **a blocker regardless** |
| a test that asserts the predicate cannot be pasted against a table without `org_id` | 1 |

**Roughly one ticket for the predicate, and it is strictly inside the 45-table
column migration that design R needs anyway.** The predicate does not need the
path format to change.

## 4.4 The cheaper adjacent thing

There is a second fix, and it is worth weighing because it closes two problems
with one migration.

**Put the organisation in the path**: `o.<org>.d.<directory>.…` and
`o.<org>.u.<person>.…`. Then:

* `filed_where` needs no change at all — `path <@ ('d.' || dd.slug)` becomes
  org-safe because `dd` resolves to the asker's org and the prefix carries it;
* the eight globally-unique `path` indexes stop colliding **for free**, which is
  the §2.7 blocker;
* the six ACL-bearing tables with no `org_id` do not need one *for this purpose*
  (they still need one for RLS);
* `ltree` depth goes from two deciding labels to three. `access.rs:69-71` says
  depth beyond the first two labels is free; it does not say a third deciding
  label is, and I did not measure it.

What it costs: every place that constructs or parses a path. That is the ltree
literals in `access.rs` and `db.rs`, the `DIRECTORY_COLUMNS` subqueries
(`access.rs:182`), `roles_author_key`'s `subpath(path, 0, nlevel(path) - 1)`,
`skills_one_name_per_owner`'s `subpath(path, 0, 2)`, `component_off.path`, and a
data migration that rewrites every `path` column in eight tables. **I would cost
that at two to three tickets**, against one for the conjunct — but it also
discharges a blocker that otherwise needs its own ticket, and it leaves one
mechanism instead of two.

**My recommendation: do both.** The org prefix for the indexes and the
structural guarantee; the conjunct as a belt-and-braces that a reviewer can
`grep` for. They do not conflict.

---

# What I could not determine

Named as such.

1. **Whether the 1,080-test suite would still pass under the RLS arrangement.**
   I did not run it. The suite uses `Db::open_for_test`, which connects as the
   `DATABASE_URL` role and runs migrations through the same pool — the exact
   arrangement §2.3 says has to change. Converting the harness is itself part
   of the work and I have not sized it. **This is the largest unmeasured thing
   in the document** and I would do it first, because if the test harness cannot
   express a non-owner application role then no test can ever prove a policy
   works.

2. **Behaviour under real concurrent load.** 800 interleaved reads on four
   connections is not 300 tenants' traffic. In particular I cannot tell you how
   often the pool grows under real load, and therefore how often the
   `after_connect` path (rather than `before_acquire`) is the one carrying the
   org. In my runs it was 4 of 800.

3. **The cost over a network.** Every timing here is a loopback Unix-ish socket
   to a container on the same machine. The two extra round trips are the whole
   cost, so against a managed Postgres with 0.5 ms RTT expect ~1 ms per checkout
   rather than 0.125 ms. I did not measure it.

4. **Whether the task-local survives every path in the real handler stack.** I
   measured `tokio::spawn`, a deferred future, and a pooled `PoolConnection`
   held across scopes. I did not measure axum's own machinery — `tower` layers,
   `Extension` extraction, the websocket upgrade in `stream.rs`, the SSE body in
   `api/events.rs`. Those are exactly the paths most likely to produce a body
   that outlives the request scope, and §1.4(d) says what happens when one does.

5. **Whether `nullif(current_setting(…), '')` is free in the planner.** It is a
   stable function over a GUC, so it should be folded once per query, and the
   policy predicate then compares a column to a constant. I did not look at a
   plan. On `consumption_events`, where the previous spike measured a 2.0 s
   versus 29 ms difference from re-evaluating an access predicate per row, this
   is worth checking before it is relied on.

6. **The composite-foreign-key migration.** §2.6(d) says the mitigation for the
   FK oracle is `(id, org_id)` composite keys, and the repo has the pattern. I
   did not count how many of the 107 foreign keys would need it, nor whether any
   of them cross a boundary where the org is genuinely different by design.

7. **`ft-worker`'s SQLite store.** Out of scope, unaffected — a file on a worker
   machine, not the control plane's Postgres.

---

# Costs, as magnitudes

A ticket is a day or two of focused work.

| | |
| --- | --- |
| the pool arrangement in §1.2, plus middleware to set the ambient org | **1** |
| splitting migration from the application pool (§2.3), two roles, compose and deploy | **1** |
| converting the test harness to a non-owner application role (§ *could not determine* 1) | **1–3, unmeasured** |
| `org_id` on 45 tables, backfilled, not null, with the FK and index work | **4–6** |
| `ENABLE` + `FORCE` + policy on ~55 tables, plus the catalogue assertion | **2** |
| the eight unique `path` indexes, or the org-prefixed path (§4.4) | **2–3** |
| `access.rs` org qualifier (§4.3) | **1** |
| `secrets` primary key, `sessions.number`, `settings` split, `git_connections` (§3.4) | **2** |
| `vault.rs` advisory lock and the audit chain under RLS (§3.4) | **1** |
| the ambient org for 57 spawn sites and 8 background loops | **1–2** |
| **total** | **≈ 16–22** |

The previous spike costed design R at 12–15 tickets with the RLS backstop
counted as 2 and marked "does not work". This is what it costs once the backstop
actually works, and the difference is mostly the 45-table column migration and
the index work that was not visible before.

**The cheaper adjacent thing**, if that number is too large: the pool
arrangement in §1.2 plus `FORCE` plus two roles — items one, two and three — is
**three tickets, and it is the whole of the containment**. With those done and
*no* `org_id` columns anywhere, every table without a policy is still wide open;
but the moment any table gets a policy, that policy is real rather than
decorative. Everything after it is incremental and can be done table by table,
highest-value first, with a test that proves each one. I would ship those three
before writing a single `org_id` column, because they are what makes every later
ticket verifiable.

---

**Once more: this is a spike. Delete the branch. `crates/spike-r` is not a
crate and must not survive.**
