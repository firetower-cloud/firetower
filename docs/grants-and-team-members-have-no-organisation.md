# `grants` and `team_members` carry no `org_id`

**Status: scoped, not built.** Written out of the security patch that fixed
`Access::remove_member`, where this was the root cause rather than the defect.

## If this gets trimmed, cut the column and keep the assertion

**The second assertion is the deliverable. The column is the smaller half.**
That is the opposite of how this will look to whoever estimates it, so it is
the first thing in the document.

Adding `org_id` to two tables makes **nine known writes** safe by
construction. An assertion that does not share the policy migration's premise
is what stops the **tenth table** — the one nobody has written yet, which will
be keyed by foreign keys exactly as these two are, and will land outside the
perimeter in exactly the same silence. One is a fix; the other is the only
thing that makes it the last time.

## Why it matters

`20261206120000_row_level_security.sql` does not list the tables it protects.
It **asks the catalogue** for every table with a column named `org_id` and puts
`ENABLE ROW LEVEL SECURITY` and one `org_isolation` policy on each. That is the
design, and it is a good one: a table added by a later migration is inside the
perimeter on the day it lands, and nobody has to remember anything.

Two tables are outside it, and not by decision:

| table | key |
|---|---|
| `grants` | `(directory_id, subject_kind, subject_id)` |
| `team_members` | `(team_id, user_id)` |

Neither has an `org_id`, so the loop never sees them, so they have **no
policy**. Every statement against them is held to one organisation only by
whatever the statement itself says — and nine statements write them.

**Being on a guarded pool buys nothing here, and that is the part most likely
to be misread.** `crate::db::Pool` defaults to `Guard::On` and sends
`set_config('role', 'firetower_tenant')` and
`set_config('firetower.org_id', …)` before every statement. For these two
tables the role is set, the organisation is set, and nothing happens —
because the guard is not a safety net, it is **the mechanism by which
policies apply**, and a table with no policy has nothing for it to act
through. So "it runs on the guarded pool" is not an argument that any of the
nine is safe, and the eight that *are* safe are safe for a different reason
each (a policed gate, or an organisation the caller had already proved).

One of those nine had nothing: `remove_member` was
`DELETE FROM team_members WHERE team_id = $1 AND user_id = $2`, reachable at
`DELETE /api/v1/teams/{id}/members/{person}` with both ids from the path. It
was fixed by resolving the team through `teams`, which is policed. Seven of the
other eight are stopped by a policed gate. **The ninth, `delete_team`, is
stopped by statement ordering and a rollback** — a security property that two
plausible tidy-ups would remove.

**Giving these two tables an `org_id` makes all nine safe by construction**,
because the catalogue loop would adopt them without anybody doing anything.
That is the difference between nine statements each needing to be right and a
perimeter that does not care.

## Why they were left without one, and why that reasoning still half-holds

`docs/org-scoping.md` argues it, and the argument is not wrong:

> A table whose key is a foreign key to an org-scoped parent carries the
> organisation through that parent, and adding `org_id` beside it would be a
> second copy of a fact that could then disagree.

`grants` references `directories(id)` and `principals(id)`; `team_members`
references `teams(id)` and `users(id)`. The organisation is reachable through
those parents, so a column here is redundant *as data*.

**It is not redundant as a perimeter.** The policy mechanism is a column, not a
join — a row-level security policy cannot follow a foreign key without a
subquery per row, and the loop that builds the policies looks for a column.
So "the organisation is derivable" and "the organisation is enforced" are
different claims, and this programme has been treating the first as if it
implied the second.

The disagreement risk is real and is what the work has to address:
`grants.org_id` could differ from `directories.org_id` for the same row.

## The shape

1. **`ALTER TABLE ... ADD COLUMN org_id text`** on both, nullable at first.
2. **Backfill from the parent.** `grants` from `directories`; `team_members`
   from `teams`. Both are small — one row per grant and per team membership.
3. **`SET NOT NULL`** and `references organizations(id)`.
4. **Stop them disagreeing**, which is the part that needs a decision rather
   than a statement. Options, in the order I would consider them:
   - a **composite foreign key** — `grants (directory_id, org_id) references
     directories (id, org_id)` — which needs a unique index on
     `directories (id, org_id)`, the shape `principals_id_org` already has and
     `teams_id_org_id_fkey` already uses. This is the one that cannot drift,
     and it is already the established pattern in this schema;
   - a trigger, which is greppable from nowhere and is what
     `20261208120100`'s mirror was removed for being;
   - a check constraint with a subquery, which PostgreSQL does not allow.
5. **Let `20261206120000`'s successor adopt them.** That migration already ran,
   so a new file has to create the policies, exactly as
   `20261208120000_memberships.sql` and `20261214120000_invitations.sql` both
   did for the same reason.
6. **Then simplify the nine writes.** Once there is a policy, the gates that
   are currently load-bearing become belt-and-braces — and `delete_team`'s
   ordering stops being a security property. That is the point of the ticket.

## What to measure

- **The lock profile**, per `migrations/README.md`, with a concurrent reader
  and writer. `ADD COLUMN` nullable is catalogue-only; the backfill rewrites
  every row; `SET NOT NULL` scans. Both tables are small, but measure rather
  than assert — the backfill in `20261215120000` was guessed at 1.4 s and
  measured at 16 s on a table nobody thought was large.
- **That the policies actually arrive**, off `pg_policy`, rather than trusting
  the migration ran. `isolation::rls::every_org_bearing_table_is_under_a_policy`
  is the existing assertion, and the reason it did not catch this is worth
  more than the fix.

  **It does not exclude these two tables. It cannot see them.** Its query is
  `WHERE ... a.attname = 'org_id'` — the *same selector the migration uses*.
  So the test and the code it checks are derived from one premise, and the
  premise is the defect: "a table that needs protecting has an `org_id`". A
  ratchet built on the same assumption as the thing it ratchets cannot fail
  when that assumption is wrong, and there is no exclusion list to delete —
  which is why this went unnoticed rather than red.

  Adding the column fixes both at once, and that is the easy half. The harder
  half is a second assertion that does **not** share the premise: something
  like *every table reachable by a foreign key from an org-bearing table is
  either policed or named with a reason*, in `DELIBERATELY_UNGUARDED`'s shape.
  Without it the next table keyed only by foreign keys lands outside the
  perimeter exactly as these two did.
- **That nothing crossed before the policies existed.** The backfill derives
  the organisation from the parent, so a row whose parent disagrees with its
  grant is a pre-existing inconsistency this would surface. Count them first.

## What the second assertion still cannot see

**Stated because an assertion that looks complete is how this happened.**
There are three ways a relationship to an organisation is expressed here, and
the ticket closes two of them:

| how it is expressed | what sees it | after this ticket |
|---|---|---|
| a column named `org_id` | the policy migration and the existing test | unchanged |
| a **foreign key** to an org-bearing table | nothing | the new assertion |
| a **string convention** | nothing | **still nothing** |

The third is live, not hypothetical. `access::filed_where` decides partly on
`extra_perms` keys — bare strings like `t/eng` and `u/ana` — and two
organisations that each have a team called `eng` both write the identical key.
**A JSONB key is not a foreign key.** No catalogue query describes that
relationship, because it is not in the schema at all: it exists only as a
convention agreed between whatever writes the key and whatever reads it.

That is where the multi-tenancy slice's team-clause leak came from — a person
in one organisation's `eng` team reaching another organisation's rows that
named `t/eng` — and it is why this list has three rows rather than two. Closing
it would mean either putting the organisation inside the key, or a guard that
reads string conventions out of the crate rather than relationships out of the
catalogue. Neither is proposed here. **It is a known limit, written down so
the next person does not read the new assertion as covering it.**

## Not this ticket

Making `filed_where`'s clauses pin the organisation per clause — that is the
multi-tenancy slice's step 2, and it is the reason those clauses were found to
be relying on the `principals` policy in the first place.
