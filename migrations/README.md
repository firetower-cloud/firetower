# Writing a migration here

Four rules that are not obvious from the files, each of which has cost an
engineer a day. The first has cost several, and goes first for that reason.

## Pick the version last, not first

**Choose a version strictly greater than the highest already on `main`, and
check it again immediately before you push.** Not when you start the ticket —
the gap between those two moments is the whole of the problem.

It keeps happening. Three that can be pointed at in this repository:

- **A4 and `artifact_project`**, on 2026-12-02 — the earliest, and the one
  that is hardest to find because the commit says *move* rather than
  *renumber*. `skills_path_per_org` was written as
  `20261201120000_skills_path_per_org.sql` (added in `f6a4b284`), which is
  the version `4c0987b7` had already taken for `artifact_project` the day
  before. `884b01b5`, "move A4's migration past a version that main now
  uses", is the fix, and `20261201121000` is where it landed;
- **M1 and P2**, on 2026-12-03. `memberships` and `connectors_org` were
  written from the same `main` on the same day; the renumbering is why
  `20261207120000` and `20261208120000` are a day apart in a set where
  everything else is minutes apart;
- **M2 and the mail layer**, on 2026-12-04. `user_sessions_current_org` and
  `identity_is_already_a_persons` were written as `20261209120000` and
  `20261209120100`, which is exactly what `mail_settings` and `mail_proven`
  landed on while M2 was in progress. Both of M2's moved to `20261210*`.

Every time, the shape is identical: two people branch from the same `main`,
both reach for the obvious timestamp — tomorrow's date at noon — and neither
can see the other, because an unpushed branch is invisible. **Nobody did
anything careless.** Picking a plausible version is the first thing you do
and pushing is the last, so a version chosen at the start has had the whole
ticket's length to go stale.

So:

```sh
git fetch origin
git ls-tree --name-only origin/main migrations/server/ | sort | tail -3
```

right before you push, and renumber if anything has arrived. Renaming an
unpublished migration is free — sqlx has never seen it, so there is no
checksum to invalidate — and `grep -rn <old-version>` finds the references
to move with it. The cost of *not* doing it is a merge where two files claim
one version and the migrator applies whichever it finds.

**One collision cannot be resolved by renumbering**, which is worth knowing
before you are in one: a version that has shipped. `main` carrying your
number is an inconvenience; a *tag* carrying it is a migration you may not
touch at all.

## A published migration is never edited

sqlx records a checksum per migration. Changing one byte of a file an
installation has already applied makes its next upgrade fail, and the control
plane refuses to start. That includes comments.

`git cat-file -e firetower-v<version>:migrations/server/<file>` says whether
a file has shipped, and `upgrade::a_published_migration_is_never_edited`
holds every shipped file to the digest it shipped with. Add a new file;
never edit a published one.

**That test was itself wrong for five releases**, and the shape of the
mistake is worth more than the correction. It holds two lists that must add
up: `PUBLISHED`, with a digest each, and `UNPUBLISHED`, "not shipped, still
editable". A migration joins the second the day it is merged — true then —
and is moved across when a release carries it, *by somebody who remembers*.
Five releases went out and nobody did, so twenty files that were in
`firetower-v0.71.0` through `v0.75.0` sat on the editable list. The guard
against the one failure that bricks an installation was covering 24 of 44
files, and nothing said so.

The twenty are pinned now, and the list no longer depends on anybody
remembering: **each `UNPUBLISHED` entry records the version it was written
against, and the test fails when `version.txt` has moved past it.**
`release-please` bumps `version.txt` in the release pull request and the tag
is cut from that commit, so the moment the list goes stale is the moment that
pull request's CI turns red, naming the files.

Deriving the set from the tags instead would be better and is not available:
`actions/checkout` defaults to a depth-one clone with no tags, and the job
that runs this test takes that default — so a test shelling out to `git tag`
would either fail every pull request or treat "no tags" as "nothing
published", which is the same defect with more machinery. A CI step with
`fetch-depth: 0` checking the list against the real tags is the right
follow-up and is written up as its own ticket.

## `CREATE INDEX CONCURRENTLY` cannot be used in this repository

Not a style preference, and not about the index. **It deadlocks against
sqlx's own migration lock**, and the deadlock fires in exactly the case that
lock exists to make safe.

sqlx takes a session-level advisory lock, keyed on the database name, before
applying anything, so two processes cannot migrate over each other. A second
process arriving mid-upgrade therefore sits inside
`SELECT pg_advisory_lock($1)` — a *running statement*, which means a live
virtual transaction. `CREATE INDEX CONCURRENTLY` waits for every live virtual
transaction in the database, including that one, which is waiting for the
advisory lock the builder is holding. PostgreSQL resolves the cycle by
killing one of them.

Read off `pg_locks` on 17.11:

```
Process 579 waits for ExclusiveLock on advisory lock […]; blocked by process 581.
Process 581 waits for ShareLock on virtual transaction 202/9; blocked by process 579.
Process 579: SELECT pg_advisory_lock($1)
Process 581: CREATE INDEX CONCURRENTLY …
```

In the test suite, where every test migrates its own schema against one
database, that is every test at once — 96 deadlocks in a single run. In
production it is a failed unattended upgrade whenever two control-plane
processes overlap.

**Nothing inside a migration can work around it.** The other process holds a
virtual transaction while it waits, there is nothing this side can do about
that, and `lock_timeout` does not apply to a deadlock. Turning the advisory
lock off under `#[cfg(test)]` was tried on an earlier branch and produced a
second defect: parallel tests then raced on
`create extension if not exists ltree`, which is global rather than
per-schema and is not concurrency-safe, and a fresh CI database failed 11
tests while a pre-warmed local one passed.

### The supported shape

An ordinary `CREATE INDEX` inside a `lock_timeout` and a retry loop:

```sql
do $$
declare
    attempts int := 0;
begin
    -- Outside the loop: a `set local` inside the block would be rolled back
    -- with the subtransaction on every failed attempt, and every attempt
    -- after the first would wait for ever.
    set local lock_timeout = '2s';
    loop
        begin
            create unique index <name> on <table> (<columns>);
            return;
        exception when lock_not_available then
            attempts := attempts + 1;
            exit when attempts >= 30;
            perform pg_sleep(1);
        end;
    end loop;

    raise exception using
        errcode = 'lock_not_available',
        message = '…and nothing was changed.',
        hint    = '…End it, or restart the control plane to try again.';
end
$$;
```

`migrations/server/20261210120200_users_by_username.sql` is the worked
example, and `20261208120000_memberships.sql` is where the retry loop came
from.

What it costs is a `SHARE` lock on the table for the length of the build.
**Readers are never blocked**; writers wait, and the wait is the row count.
Measure it rather than guessing, and write the figure in the file.

**Measure before you go looking for a way round it.** On `users` that cost
is 527 ms at a million rows and nothing at a thousand — which is to say the
form that cannot be used here was also the form that was not needed.

What it buys, besides not deadlocking:

- **it rolls back.** A failed `CREATE INDEX CONCURRENTLY` leaves the index
  behind marked invalid — not used by the planner, possibly still enforced on
  writes, and silently skipped by the `IF NOT EXISTS` of any retry — so it
  needs a guard file whose whole job is to notice and rebuild. The ordinary
  form needs none. That absence is a simplification, not an omission;
- **it is atomic with sqlx's record of the version**, because both are in one
  transaction. There is no window in which the index exists and the migration
  is unrecorded.

A table large enough that a `SHARE` lock on it is genuinely unaffordable is a
real problem and this answer does not solve it. It has not arisen — the
largest tables here, `events` and `agent_lines`, took their indexes while the
column was entirely null and there was nothing to scan
(`20261202090000_high_volume_org_release_1.sql` says so in full). Raise it as
its own ticket if it does, rather than reaching for `concurrently` and
meeting the above.

## Dropping a column: never `cascade`, and look in the catalogue first

Two rules, from M3b, which dropped `users.org_id` and `users.role`.

### `DROP COLUMN ... CASCADE` is never the answer here

PostgreSQL refuses to drop a column something depends on, and it names what:

```
ERROR:  cannot drop column org_id of table users because other objects depend on it
DETAIL:  view directory_access depends on column org_id of table users
         policy org_isolation on table users depends on column org_id
         trigger users_mirror_membership on table users depends on column org_id
```

**That refusal is the good outcome.** It is loud, it is specific, and an
unattended upgrade that stops on it is an installation that has not silently
lost anything — sqlx leaves the version unrecorded and the next start tries
again.

`cascade` turns it into a success that takes the dependent object with it. In
M3b's case that was `directory_access`, the view every directory read in the
product selects from: the migration would have reported success and the
product would have started failing queries at run time, with nothing to say
when it broke. One word, in a file nobody would have looked at again.

So deal with each dependency in a statement of its own, before the drop, and
leave the drop able to refuse.
`upgrade::nothing_in_this_release_drops_a_dependent_object_by_cascade` is the
ratchet: no migration in the programme may carry `cascade` on a `drop
column`, `drop view` or `drop table`.

**And if you drop a policy, switch row-level security off with it.** RLS
*enabled* with no policy denies every row to anybody who is not the table's
owner, and the tenant path runs as `firetower_tenant`, which is not. Half the
job is an upgrade that reports success and locks everybody out.

### A `grep` of `crates/` is not an audit of the schema

M3a's engineer reported that the only remaining mention of `users.org_id` in
product code was a string inside a SQL comment. That was true, and it was a
search of Rust. Two readers were not in Rust:

- **`directory_access`**, a view. It lives in the schema, so no search of the
  crate at any level of thoroughness could have found it;
- **`telemetry::registered`**, which was in Rust but read `FROM users WHERE
  org_id = $1` — a **bare** column name. A search for `u.org_id` or
  `users.org_id` goes straight past it.

Both were found by the migration refusing and by a test failing, which is the
system working. Neither had to be. Before dropping a column, ask the
catalogue:

```sql
-- everything that depends on it: views, policies, triggers, constraints,
-- defaults, indexes
SELECT DISTINCT d.classid::regclass::text AS kind, c.relname, a.attname
  FROM pg_depend d
  JOIN pg_class c ON c.oid = d.refobjid
  JOIN pg_attribute a ON a.attrelid = c.oid AND a.attnum = d.refobjsubid
 WHERE c.relname = '<table>' AND a.attname = '<column>';

-- and the function bodies, which `pg_depend` does not track
SELECT proname FROM pg_proc p JOIN pg_namespace n ON n.oid = p.pronamespace
 WHERE n.nspname = current_schema() AND p.prosrc ~ '<column>';
```

That second query is not pedantry.
`ft_fill_org_in_batches`, from `20261205130000`, reads `u.org_id` in its
`events` arm and `pg_depend` knows nothing about it, because a plpgsql body is
an opaque string to PostgreSQL. It is harmless in production — sqlx applies in
version order, so every caller of it runs releases before the drop — but it is
the shape of thing that is harmless until it is not.

For the Rust half, search by **statement** rather than by alias: every string
literal in the crate that mentions the table, printed whole. An alias is a
choice the author made and a search for one is a search for their habits.

## The rest

`crates/ft-server/src/upgrade.rs` holds the audit: every migration in the
multi-tenancy programme, with whether it can refuse, what it locks, and
whether it may share a transaction. A file that joins the set without joining
that list is a failing test.
