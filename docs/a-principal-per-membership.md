# A principal per membership

How a person comes to belong to more than one organisation, what blocks it,
and where the three releases divide.

**Status: step 1 of three is written, in
`20261215120000_a_principal_is_a_membership.sql`.** The schema can hold a
principal per `(person, organisation)`; nothing reads the column, no supported
path mints a second row, and both refusals are still in place with their tests
green. Steps 2 and 3 are specified below and are each their own release.

Nothing in the product behaves differently as a result of step 1. That is the
point of it: a release whose only job is to put the shape in place and prove
it changed nothing.

## The thing that blocks it, which is one line of SQL

A principal is **you**. It should be **you, in this organisation**.

`principals.id` *is* `users.id` — `users_are_principals` is `foreign key (id)
references principals(id)` — so a person has exactly one principal, in one
organisation. `principals_by_slug` was already `(org_id, slug)`, so the
*table* could always have held one row per person per organisation. What
stopped it was the id.

But the id is not what makes the second membership unusable. **This is:**

```rust
// crates/ft-server/src/access.rs
fn org_of(person: usize) -> String {
    format!("(SELECT me.org_id FROM principals me WHERE me.id = ${person})")
}
```

`access::filed_where` is the only definition of *may this person see this*,
pasted into around sixty query sites across effectively every screen, and its
first conjunct is `{alias}.org_id = org_of(person)`. **The organisation a
query is held to is derived from the asker's principal**, and that principal
names one organisation.

So a membership of a second organisation gives somebody a switcher entry and
nothing else: `filed_where` pins every candidate row to the *other*
organisation, `access::personal_root` reads a slug that exists only there, and
`accounts::users_of` joins `principals` on `p.id = u.id` and does not find
them — so the administrator who invited them never sees them arrive.
`invitations::tests::a_membership_without_a_principal_is_an_organisation_you_cannot_use`
measures all four.

**That is the same shape as the `state.db` gap `#641` closed**, one layer
down. A handler reaching `state.db` resolved the *installation* rather than
the request's organisation: correct on an installation with one organisation,
silently wrong after. `org_of` derives the organisation from the *person*
rather than from the *request*: correct while a person has one organisation,
silently wrong after. Step 2 is not a refactor for its own sake — it is the
same defect, and the reason it has not bitten is that nothing could give
anybody a second membership.

## The design, and why this one

**A principal per `(user, org)`, linked by `principals.user_id`, with the
existing principal keeping the person's id.**

```
principals (id, org_id, kind, slug, name, retired_at, created_at, user_id)
            unique (org_id, slug)                     -- already there
            unique (user_id, org_id) where user_id is not null  -- new
            user_id references users(id) on delete set null deferrable
```

The alternative considered was **keeping one principal and moving what is
organisation-specific out of it** — a `principal_names (principal_id, org_id,
slug, …)` table. It was rejected for one reason: **it does not avoid the
seam.** `filed_where` still has to be *given* the organisation, because it
still cannot derive one from a person who has two. Whatever shape the rows
take, the access predicate has to take the organisation as an input. The seam
is forced by the predicate, not by the schema, and that is the single most
useful thing to know before starting step 2.

Given that, the column is simpler: one table, one index, and
`principals_id_org` — `unique (id, org_id)` — already exists for composite
foreign keys.

### What it costs

Four things, stated plainly, because somebody has to live with them.

1. **`principals.id = users.id` becomes an artefact.** It will mean *the
   organisation this account was created in*, which is a fact nothing should
   read and which looks exactly like a fact you can read. The backfill being
   the identity function is what makes this release invisible; it is also what
   leaves the asymmetry behind. Step 3 removes it, and buys only uniformity.
2. **Two ways to name a person in SQL.** Their `users.id` and their principal
   id in an organisation. `grants.subject_id` carries the second;
   `team_members.user_id` and `directory_access.user_id` carry the first.
   Both are `text`, so nothing but care distinguishes them. The mitigation in
   step 2 is to change `filed_where`'s *signature* rather than what callers
   bind to it: a signature change is 24 compile errors, and changing what is
   bound is 64 silent ones.
3. **The circular foreign key.** `users.id → principals.id` and
   `principals.user_id → users.id` are a cycle, settled with `DEFERRABLE
   INITIALLY DEFERRED`. Every production path already writes both in one
   transaction, so it costs nothing there — but **raw SQL that writes the two
   as separate statements is refused**, because under autocommit the deferred
   check fires at the end of each statement. That bites test fixtures, not
   the product. Measured on 17.11.
4. **Sixteen "who did this" columns become "the principal in the
   organisation this was done in".** That is the right answer and it is a
   change of meaning for a multi-organisation person. Every one of the
   sixteen references `principals(id)`, read off `pg_constraint`, and nine
   readers in the crate join them back to `principals` — which is why this is
   a widening rather than a break.

   **With one exception, which step 2 has to fix.**
   `invitations::outstanding` reads
   `LEFT JOIN users u ON u.id = i.invited_by` — a column that references
   `principals(id)` joined to `users`. It is correct today because the two ids
   coincide. Once an administrator of a second organisation can invite
   somebody, their `invited_by` is a principal id that is no `users` row, the
   `LEFT JOIN` yields null, and the Invitations list shows an outstanding
   invitation from nobody. It is a `LEFT JOIN`, so it fails quietly: no error,
   just a blank name.

   **It was found by grepping for the join rather than for the column**, and
   that is the method to repeat: an audit of `created_by` would not have
   found it, because the column is called `invited_by`. The query to ask is
   "what joins a principal-id column to `users`", not "what reads
   `created_by`".

### What the migration costs to apply

The whole file holds `AccessExclusiveLock` on `principals` from its first
statement to its last, because a migration is one implicit transaction. The
file carries the measured table — 35 ms at ten principals, 16.0 s at a
million — and the reason that is a slower restart rather than an outage:
**nothing serves while a migration runs.** A process migrates in `Db::open`
and binds its listener 250 lines later, there is only ever one container, and
the updater recreates rather than rolls.

**Step 2 does write a migration**, and this sentence used to say it did not.
The `directory_access` rewrite below is `CREATE OR REPLACE VIEW` — DDL, so it
is a migration file, exactly as
`20261213120100_everyone_is_the_memberships.sql` was for the same view. It
touches no rows, so its lock profile is that file's rather than this one's:
`ACCESS EXCLUSIVE` on a view, measured there at 5.2 ms idle and 25.8 ms under
load at a million users.

**Anybody planning work alongside step 2 needs to know that**, because a
version chosen on the assumption that step 2 writes nothing is the collision
`migrations/README.md` records three of.

Step 3 drops `users_are_principals` and will need its own measurement.

## The blast radius, measured

Three greps of the crate missed things the catalogue knew, so this was taken
from `pg_constraint`, `pg_attribute`, `pg_views`, `pg_proc` and `pg_trigger`
against a fully migrated schema.

| | |
|---|---|
| foreign keys referencing `principals(id)` | **21** — five structural (`grants.subject_id`, `grants.granted_by`, `teams.id`, `teams.(id, org_id)`, `users.id`) and **16** *who did this* columns on 16 tables, eleven of them spelled `created_by` and the rest `ran_as`, `owner`, `added_by`, `invited_by`, `updated_by` |
| `ON DELETE CASCADE` off `users` | **16**, which is `docs/offboarding.md`'s figure confirmed |
| views mentioning `principals` | **1** — `directory_access`, and it is the reader no grep of `crates/` can find |
| functions whose body mentions a principal | **0** (`pg_proc.prosrc` swept; `ft_fill_org_in_batches` reads `u.org_id`, not principals) |
| triggers | **0** on `principals`; the only non-internal trigger in the schema is `pin_agent_account` on `sessions` |

### `access::filed_where`, `filed_within` and `reachable`

**64 call sites outside test modules.** A raw `grep -c` says 71 + 42 + 2,
which double-counts doc comments and `format!` named arguments; attribute each
to its enclosing function and the figure is 64, in **51 distinct methods**.

`db/tx_overhead.rs` is declared `#[cfg(test)] mod tx_overhead;` in `db.rs`, so
the whole file is benchmark code. Its four entries are listed below and
excluded from the product counts.

Two numbers get quoted for this and they answer different questions. Both are
here so nobody has to guess which:

| | |
|---|---|
| methods with **nothing in hand** to pass to the predicate | **20** in product code |
| methods whose statement has **no `org_id` filter at all**, so `org_of` is their only scoping | **24** |

They overlap heavily and neither is a superset: a method can hold a `Scoped`
and still not filter on it.

#### Already hold the request's organisation — 24 methods, mechanical

The change is to pass what is already there. One extra `$n`, and usually not
even a new `.bind`.

| file | methods |
|---|---|
| `api/accounts.rs` | `list_accounts`, `nameable`, `selected`, `spendable`, `usable` |
| `db.rs` | `events_since_for`, `live_runs_beside`, `one_session`, `sessions_page`, `workspace_for` |
| `library.rs` | `items` |
| `limits.rs` | `invisible_to`, `may` |
| `projects.rs` | `assign`, `columns`, `fetch`, `release`, `visible`, `workspace_root` |
| `skills.rs` | `pin_versions`, `set_for_session`, `versions` |
| `vault.rs` | `names_for`, `owner_for` |

#### SQL-fragment builders — 3 in product, 3 in the benchmark

These return `String` and their caller decides, so they inherit rather than
being a decision of their own.

| file | methods |
|---|---|
| `db.rs` | `session_columns`, `visible_project_id` |
| `roles/import.rs` | `filed_where` (a local wrapper of the same name) |
| `db/tx_overhead.rs` *(benchmark)* | `events_since_sql`, `hosts_for_sql`, `sessions_page_sql` |

#### Nothing in hand — 20 in product, and the real work

| file | methods | what they need |
|---|---|---|
| `skills.rs` | `visible`, `one`, `detail`, `review`, `first_of_that_name`, `deliverable`, `undeliverable` | `self.scoped().await?` — `Skills` holds an `org::Home` already |
| `db.rs` | `hosts_for`, `host_named`, `retired_hosts` | the same; `Db` holds one |
| `projects.rs` | `delete` | the same; `Projects` holds one |
| `agent_teams.rs` | `visible`, `positions_in`, `holding`, `standing_on`, `may_write_in` | **an `org::Home` on `AgentTeams`**, which it does not have |
| `roles.rs` | `visible`, `one`, `may_write_in` | **an `org::Home` on `Roles`**, which it does not have |
| `roles/import.rs` | `classify` | inherits from its caller |
| `db/tx_overhead.rs` *(benchmark)* | `the_benchmarked_sql_matches_sessions_page` | moves with `db.rs` |

**So eleven of the twenty are one `self.scoped().await?` line each** — the move
`docs/org-scoping.md` already prescribes — and eight need a `Home` on two
components. That is the whole of it.

**`Roles` and `AgentTeams` are the only genuinely structural piece**, and both
say in a doc comment why they have no `org::Home`:

> There is no `crate::org::Home` here — every org-bearing statement in this
> module either takes an organisation **or decides by a path whose slugs are
> an organisation's**.

That last clause *is* `org_of`. Both comments become wrong in step 2 and have
to be rewritten with the `Home` that replaces them. Both already have
`as_org`, so the `acting_in` half is done.

## Step 2: the reads move

**It writes one migration** — the `directory_access` rewrite at item 3, which
is `CREATE OR REPLACE VIEW` and therefore DDL. Everything else is Rust.

**Its version is `20261216120000`, assigned rather than chosen.** Do not
re-derive it from the highest version on `main` at push time, and do not
renumber it: the collision mode `migrations/README.md` records three of is two
people independently reaching for the obvious number, and the fix for that is
for neither of them to pick. `20261215120000` is this release; `20261217120000`
is assigned to an auth ticket running alongside, and merge order follows
version order. If a different number ever looks necessary, that is a
conversation rather than an edit.

**It touches no rows**, so its lock profile is
`20261213120100_everyone_is_the_memberships.sql`'s and not this release's:
`ACCESS EXCLUSIVE` on a view for a catalogue write, measured there at 5.2 ms
with nothing else running and 25.8 ms under a reader and a writer at a million
users. There is no backfill and nothing to batch — the whole upgrade story for
step 2's migration is those two numbers.

**It is two function signatures and a mechanical pass, not 64 decisions.**
That is the conclusion of the measurement above and it is the thing to know
before estimating this: the call count is what makes it look worse than it is,
exactly as 237 `state.db` call sites did for `#641` and thirteen statements did
for the vault keying. In both of those the mechanism did the work and the call
sites did not change.

1. `filed_where`, `filed_within` and `reachable` take the organisation as a
   parameter index. `org_of` goes.
2. Every person-principal lookup resolves by `(user_id, org)` instead of
   `id`. Counted outside test modules, with doc comments excluded:

   - the `JOIN principals p ON p.id = u.id` that `accounts.rs` carries **8**
     times, in `users_of`, `set_role`, `set_disabled`, `delete_user_in`,
     `user_by_name`, `user_of`, `user_row_by_id` and `authenticate`. (A ninth
     match is inside `user_by_id`'s doc comment, which is why a raw `grep -c`
     says nine.)
   - the `(SELECT slug FROM principals WHERE id = $n)` subquery **12** times:
     8 in `db.rs`, 2 in `access.rs`, 2 in `accounts.rs`.
   - `org_of` and `filed_where`'s own two `FROM principals me WHERE me.id`
     lookups, **3**, all in `access.rs`.
   - `access::personal_root` and `access::is_filed_in`, which are the two
     whose whole purpose is this question.
3. **`directory_access`'s person arm.** It is `join users u on u.id =
   g.subject_id` and emits `g.subject_id AS user_id`, which holds only while
   every `subject_id` is a user id. It becomes:

   ```sql
   select g.directory_id, p.user_id, level_rank(g.level)
     from grants g join principals p on p.id = g.subject_id and p.kind = 'user'
    where g.subject_kind = 'person' and p.user_id is not null
   ```

   **`20261213120100_everyone_is_the_memberships.sql` considered exactly this
   and rejected it**, for *existence, not organisation*: a grant whose subject
   no longer has an account must not reach anybody, and `principals` outlives
   a deleted user on purpose. That objection is answered by step 1's
   `ON DELETE SET NULL` — and only by it. Measured while that migration was
   written: against a fixture holding a grant to a deleted person, the two
   definitions disagree by exactly that row, and the `principals` form hands
   a departed colleague's access back. **The `and p.user_id is not null` is
   not belt-and-braces; it is the existence check the `users` join was.**
4. `Roles` and `AgentTeams` get an `org::Home`.
5. The two refusals come out — `api/invitations.rs`'s `Access::is_filed_in`
   branch and `accounts::create_organization`'s address check — and
   `a_membership_without_a_principal_is_an_organisation_you_cannot_use` is
   rewritten to assert the four properties *hold*.
6. A second principal is minted where a membership is: `invitations::seat`
   and `accounts::create_organization`'s existing-address path. `Whose` gains
   a third variant, which is a compile error at `provision_principal`'s
   `match` until the column it needs is written.
7. **`invitations::outstanding`'s `LEFT JOIN users u ON u.id =
   i.invited_by`** — already fixed ahead of step 2, in its own change, since
   it needs no schema and is user-visible on its own.
8. **Port the join audit to a Rust test**, beside `isolation::rls` and
   `isolation::inventory`, which already ask `pg_constraint` on every pull
   request. `tools/audit/joined_to_the_wrong_table.py` is the rule and the
   allowlist; what it lacks is a runner, and CI has no Python and no `psql`.
   **It belongs in step 2 rather than after it**: step 2 is where the two ids
   actually diverge, so a gate against *a column joined to a table it does not
   reference* is a live instrument there rather than a regression test, and
   the tool's second bucket — the joins that hold only while a declared
   foreign key exists — is step 2 and 3's own hazard list. Red-to-green inside
   the change that fixes those joins is worth more than green afterwards.

   **Done: `isolation::joins`.** 94 joins parsed, 9 judged, **0 findings**,
   3 in the declared-chain bucket, pinned in `DECLARED_CHAIN`. All three are
   in `access.rs` and they are **two** chains, which is the distinction this
   step owes step 3 and which the first version of the comment got wrong:

   | the join | the chain it rests on | after step 3 |
   |---|---|---|
   | `agent_accounts.user_id` | → `users`, and `users.id` → `principals` | **breaks** |
   | `repos.added_by` | → `users`, and `users.id` → `principals` | **breaks** |
   | `team_members.team_id` | → `teams`, and `teams.id` → `principals` | holds |

   Step 3 drops `users_are_principals`. Two of these stop being guaranteed
   that day; the third rests on `teams.id`, which nothing proposes removing.

   The port needed one thing this document did not anticipate. The real
   defect it was written for was fixed in the release before this one, so a
   healthy tree reports **zero** — which is also what a broken scanner
   reports, and this rule had already produced a confident zero twice from
   two different causes. So the gate carries a synthetic catalogue holding the
   historic join and asserts the rule still flags it, plus two floors: one on
   how many joins the parser matched at all (the parser's health) and one on
   how many the rule judged (the catalogue's). **The first number written
   there was a guess and failed the first run** — 40 against a real 94 — for
   flooring the wrong quantity.

9. **And a second gate nobody asked for, because the sweep by hand was
   wrong.** `isolation::binds` asks whether every statement binds as many
   parameters as its SQL names. Step 2 moved **64** predicate call sites; a
   sweep by hand reported them all moved; the rule found **four that were
   not**:

   | | what was missing |
   |---|---|
   | `skills::inside` | the organisation bind — found at run time by one surface |
   | `skills::review` | the same, found by nothing |
   | `skills::first_of_that_name` | the same, **and** `JOIN principals me ON me.id = $1` resolving a person by account id |
   | `db::tx_overhead::query_for` | one bind for a statement that now names two, in a `#[ignore]`d benchmark nothing runs |

   The third is the one worth keeping. It was invisible to every other
   instrument here: no foreign key for the join audit to read, because the
   right-hand side is a **placeholder** rather than a column; and a `grep` for
   the id equality finds `p.id = u.id`, which is the shape somebody thought
   of, and not `me.id = $1`.

   It needs no database, so it is cheaper than every other gate in this
   programme. `tools/audit/binds_and_placeholders.py` is the prototype.
10. **`accounts::delete_user_in`'s grant delete.** It is
    `DELETE FROM grants WHERE subject_kind = 'person' AND subject_id = $1`
    bound to the user id, which is right while that is also their only
    principal id. With two it leaves the second organisation's grants naming a
    principal whose account is gone — a row with no name on the list of who
    can reach a directory, which is the exact defect the line was added to
    fix. It becomes a delete over *their principals*, and
    `retire_principal` has to retire all of them rather than one.

**The acceptance test is the ticket's:** one person, two organisations,
reached entirely through supported paths — invited, proven, switched — and in
each they have a root, appear in the People list, and see that organisation's
machines and nothing of the other's. `isolation::World::next_door` creates its
neighbour through `Accounts::create_organization`, so the fixture can do it
honestly.

### How much of the suite depends on the coincidence

`principals.id == users.id` is preserved by step 1, deliberately, so **every
query that depends on it stays correct on every installation that exists and
wakes up only in the multi-organisation case** — which is the case the hosted
product is built on. A defect invisible in all current deployments and certain
in the target one is the worst distribution available, so it was measured
rather than left to grep.

**It is not freely breakable, which bounds it.** `principals_person_per_org`
refuses a second live principal for one person in one organisation, so inside
one organisation the only way to separate the two ids is a vestigial
`id = <user id>, user_id = NULL` principal beside a freshly-ided real one.
That is exactly the state step 3 produces, and it is the fixture to build.

### Measured: 61 of 1 542 tests

`provision_principal` was patched to mint a **fresh** principal id for every
person, with a vestigial `id = <user id>, user_id = NULL` row beside it to keep
`users_are_principals` true, and the whole lib suite run with
`--no-fail-fast`. **1 476 passed, 61 failed.**

The 61 decompose, and the decomposition is the useful part:

| | |
|---|---|
| **23** | `isolation::surfaces::*::nothing_of_the_organisation_next_door`, every one of them failing at **one** assertion — `surfaces.rs:207`, the fixture's own control that the two organisations' administrators slug the same. One site, counted once per surface |
| **10** | `isolation::rls::*`, the same fixture one layer down |
| **2** | this release's own new tests, which assert the equality on purpose |
| **26** | product reads that resolve a **slug or a path** from a principal — `everybody_has_a_root_of_their_own_and_one_they_share`, `two_people_never_share_a_root`, `where_it_is_filed_is_who_can_reach_it`, `a_slug_is_never_issued_twice`, and the repos, skills, projects and profiles path tests |

**Nothing outside that set.** No sign-in failure, no `authenticate`, no
surprise module — which is the reassuring half, and it confirms the 24-method
list above rather than adding to it.

**What the 61 do not cover, which matters more than the number.** The
vestigial row keeps `p.id = u.id` satisfiable, so every join that needs only
*a row* still finds one — it finds the vestigial principal, whose slug is
wrong. So what this measured is **who depends on the slug being the person's**,
which is step 2's surface. The other class — who depends on a principal id
*existing in `users`* — stays masked, because the vestigial row is exactly
what masks it, and removing it is impossible while `users_are_principals`
exists. **61 is a floor on step 2 and says nothing about step 3.**

`invitations::outstanding` is in that masked class and was found by the
catalogue audit instead, which is the argument for having the audit at all.

### The dependency is structural rather than scattered

The eight `JOIN principals p ON p.id = u.id` statements in `accounts.rs` are
the whole account-read layer — `users_of`, `user_by_name`, `user_of`,
`user_row_by_id`, `authenticate`, `set_role`, `set_disabled`,
`delete_user_in`. They all kept working under the experiment, because the
vestigial row answers them; what they would return is the wrong *slug*. That
is the layer to move in step 2's item 2, and it is enumerable.

### The shape of test that will look fine and prove nothing

Step 2's headline claim is *every access-enforcing read now scopes by the
request's organisation rather than by the person's*. **That claim has one
failure mode and it is not a bug in the code — it is a fixture in which the
two candidate behaviours give the same answer.**

Ask of every assertion written there: **what mutation makes this red?** If
the answer is none, the assertion is decoration, however much it looks like a
test. Concretely, in step 2:

- **a fixture where the request's organisation and the person's organisation
  are the same value cannot distinguish the old behaviour from the new one.**
  `org_of` and the request's organisation agree for everybody with one
  membership, which is everybody today — so a test with one organisation, or
  with a person who is only in one of two, passes identically against `org_of`
  and against its replacement. The fixture has to be a person with a
  principal in **both**, acting in the one that is *not* the organisation
  their `users` row was created in;
- **a before-and-after comparison can be made vacuous by a cache.**
  `org::Home` remembers its answer, and this programme has already shipped one
  comparison that compared a value to itself for that reason;
- **two redundant guards read as one working guard.** A mutation that removes
  either reports MISSED, and the correct reading is that the test is fine and
  one of the guards is dead — not that the test is weak.

This release's own two headline claims — `identities_before == after` and
`reach_before == after` — had no mutation that could break them when they were
first written, because nothing in the migration touches a slug or a grant.
Arms 9 and 10 of `tools/mutation/principal_per_org.py` exist for that reason
and are the pattern to copy: **if the product cannot break the claim, mutate
the product until it can, and keep the arm.**

**And expect latent cross-tenant defects.** Creating an organisation surfaced
five, each correct on a single-organisation installation. Step 2 makes a
second *membership* reachable, and everything written when a person had
exactly one organisation is a candidate — `users.disabled` being global,
`vault::names` having no callers, and `accounts::delete_user_in`'s refusal
(which step 2 makes reachable for the first time) are the three already known.

## The one defect behind all of this, and whose ticket it is

Everything above is one defect wearing several hats:

> **A principal id and a user id are different things that currently hold
> equal values, and nothing in Rust can tell them apart.**

Both are `text` in the schema and `&str` in the crate. Every instance, in
either direction, is a `String` passed where a different `String` was meant:

- `invitations::outstanding` joins a **principal-id** column to `users`;
- `access::filed_under` joins two **user-id** columns —
  `agent_accounts.user_id` and `repos.added_by` — to `principals.id`, in the
  same `SELECT` as four columns that really do reference `principals`.

**The catalogue audit finds today's instances and does nothing about next
spring's.** That is the argument that produced `crate::org::Org` as an
entitlement with no public constructor rather than a documented convention,
and `AppState::acting_in` naming every field so a new component cannot compile
without a decision.

### It is two classes, and they want different answers

The first version of this section proposed newtypes as the answer and that was
wrong. **None of the three instances involves a parameter.** They are two
table names inside a SQL string — no `.bind()`, no function signature, nothing
a type could reach. The crate has 1 148 `sqlx::query` runtime strings and not
one `sqlx::query!` macro (the only mention of the macro is a comment saying
so), so `.bind()` takes anything that encodes.

| | catches | |
|---|---|---|
| **class 2** — the wrong *table* joined inside a query string | all three found instances | **no permanent guard today** |
| **class 1** — the wrong *id* passed between Rust functions | 126 signatures | a newtype catches this |

**Class 2 first, because it is the one that produced a user-visible defect and
the one with nothing standing in its way.** The only thing that has caught any
of it is a catalogue audit run by hand, once.

#### Ticket A — "a column joined to a table it does not reference" (first)

**Tractable, and there is a working prototype:
`tools/audit/joined_to_the_wrong_table.py`.** Not wired into CI, deliberately
— it is the measurement, kept so whoever takes this starts from an instrument
rather than from a claim.

It takes the foreign-key and primary-key map from the catalogue, finds every
`JOIN <t> <a> ON <x>.<c1> = <y>.<c2>` in the crate's SQL, and asks a subset
question: the join lands iff every row of the *referenced* table is also a row
of the *joined* one.

Against this tree it reports **4 flagged** and **3 in a second bucket**:

| | |
|---|---|
| `invitations::outstanding` | **the real defect** |
| `access::filed_under` ×2 (`g.subject_id` → `teams`) and one duplicate in a test | intentional — `WHERE g.subject_kind = 'team'` is what makes it safe. One allowlist line each |
| `api/accounts.rs` (`workspace_limit_policies`) | intentional — not every workspace has a policy |
| the 3-join second bucket | joins that land **only while a declared foreign key exists**, which is the hazard list for step 3 |

So the signal is **one real defect to two allowlist entries**, which is well
inside `DELIBERATELY_UNGUARDED`'s shape — a list with a written reason each and
a failure on anything new.

**Its limits, stated rather than discovered later.** It skips what it cannot
judge and counts each kind: joins where the joined column is not a primary key,
where the other column declares no foreign key (`secrets.owner`, view
columns), and where an alias cannot be resolved. The alias parser understands
this codebase's consistent `FROM <table> <alias>` style and nothing more
general, and the catalogue map is currently read from a file rather than
queried — making that self-contained is part of turning it into a test.

**The direction is the whole of the difficulty**, and it is worth knowing
before starting: `users.id` references `principals(id)`, so every user id is a
principal id but not conversely, and that asymmetry *is* the defect. A version
of this check that treated "both columns reference the same table" as safe
reported nothing at all.

#### Ticket B — distinct newtypes for a principal id and a user id (second)

Still worth doing, and **between steps 2 and 3**: after step 2 the two ids
genuinely diverge so the type has something to protect, and before step 3
removes the last structural guard. Not step 2 — that release already changes
the predicate 64 call sites paste in, and a newtype migration on top would
hide its failures. Not step 3 — that is one `DROP CONSTRAINT`.

| | |
|---|---|
| columns referencing `principals(id)` | **20** |
| columns referencing `users(id)` | **22** |
| column names on **both** sides | **`created_by`, `added_by`** — the name does not say which family it is in |
| bare `&str` parameters in the person-id family | **126** — `person` ×108, `who` ×11, `subject` ×4, `principal` ×3, plus 5 spelled `added_by`/`created_by` |

**What it buys, stated honestly, because it is less than it looks.** It types
the plumbing: 126 signatures that say `&str` would say which id they take, and
a value threaded from the wrong source would not compile. It does **not** make
a wrong `.bind()` a compile error, and it would not have caught any of the
three instances above. That should be the ticket's scope on the tin, not a
surprise in review.

**`owner: &str` is deliberately excluded.** It appears 120 times and is a
fourth thing again — `vault`'s owner is a principal, *or* a directory, *or*
the empty string for what the install itself owns. That is not a missing type;
it is a sum type wearing a `&str`, and a newtype forced onto it would make the
signature lie. Its own analysis, if anybody wants it.

## Step 3: the contract

Drop `users_are_principals` so `users.id` is no longer a principal id, and
mint every principal's id fresh. **It changes no behaviour** — it removes the
artefact described above, so that nothing *can* come to depend on a person's
principal id in their first organisation being their account id.

Its own release, because that is the only way the two halves are separable: an
installation that has applied step 2 is fully working, and step 3 is a
tidy-up it can take whenever.

## Why it ships in three

`migrations/README.md` and every ticket in this programme that worked: expand,
prove, contract. The specific reason here is that **step 2 cannot be made
inert.** It changes the predicate sixty queries run through, and the failure
direction is *somebody cannot see their own work* — so it needs a release
where the only thing being judged is that predicate, with the schema already
in place and proven, rather than one where a schema change and a predicate
change are being told apart from each other after the fact.
