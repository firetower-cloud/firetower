# An unguarded transaction has no inner constraint

**Status: scoped, not built.** Found by an independent security review of
`POST /api/v1/organizations/for-existing-account`, as a gap the endpoint sits
inside rather than one it created.

## The finding, in one sentence

Inside `Accounts::adopt_organization`'s transaction — which runs on
`Pool::unguarded()` — a statement could promote anybody in any organisation
on the deployment and **no database refusal would stop it**. The reviewer
measured this rather than argued it.

That is not a defect in the method as written. It writes three statements,
all against an organisation it minted itself, and
`api::organizations::tests::adopting_writes_no_row_of_users` now holds the
whole database to `before ⊆ after` across it. The gap is that **nothing in
the schema is holding it** — only the code, and only this review.

## Why the existing ratchet does not cover it

`isolation::rls::the_guard_is_only_turned_off_where_it_is_meant_to_be` counts
`Pool::unguarded()` call sites per file and holds each to a written reason.
It is a good ratchet and it answers a different question:

| | |
|---|---|
| what the ratchet asks | **how many** opt-outs exist, and is each one written down |
| what nothing asks | what the statements **inside** an opt-out are allowed to touch |

So the perimeter is per *table* (row-level security) and the opt-out is per
*call site*, and between them is a region with no rule: a transaction that
has legitimately turned the guard off, inside which every table on the
deployment is reachable for the duration. Thirteen such regions exist in
`accounts.rs` alone.

**This is the "being on a guarded pool buys nothing here" argument's mirror
image.** `docs/grants-and-team-members-have-no-organisation.md` records that a
table outside the perimeter gets nothing from the guard being *on*. This
records that a statement inside an opt-out gets nothing from the perimeter
existing at all.

## What makes it worth a ticket rather than a note

Every one of the thirteen is correct today, and each is correct *because
somebody reasoned about it* — not because anything would refuse it. That is
the condition this programme has repeatedly found to be one careless commit
from a defect, and the three it has already shipped had exactly this shape:

- `Access::remove_member`, a `DELETE` with both ids from the request path and
  no organisation anywhere, against a table with no policy;
- `vault::WHERE_A_NEW_SECRET_LANDS`, which resolved a slug by account id and
  would have filed a credential under another person's root;
- `accounts::create_organization`'s own transaction, which is the largest
  unguarded region in the crate and writes five policed tables.

A reviewer caught the third kind here. A reviewer will not be present for the
fourteenth.

## Shapes worth considering, in the order I would consider them

1. **A declared table set per opt-out.** `DELIBERATELY_UNGUARDED` already
   carries `(file, count, reason)`; it could carry the tables each region may
   touch, checked by capturing the statements a test run actually issues —
   `pg_stat_statements`, or a `sqlx` logging layer — and failing when one
   reaches a table its region did not declare. Catalogue-driven in the sense
   this programme means: the *observed* set comes from the database and only
   the judgement is written down.

2. **`SET LOCAL` inside the transaction rather than a different pool.** The
   reason these regions exist is that the organisation does not exist when
   the transaction opens. A statement could set the role and organisation
   *after* the row that creates it, so only the first statements run
   unguarded. This narrows the region to its real need; it does not close it.

3. **A narrower handle than `unguarded()`.** The opt-out is binary today. A
   handle that disabled the policy on exactly the tables named, rather than
   all of them, would make each region's reach a type rather than a comment.
   This is the largest change and the only one that makes the next case safe
   by construction.

**Do not start with the ratchet extension.** Of the three, (1) is the
cheapest and is the one that would have caught all three shipped defects —
but it is also an instrument, and every instrument this programme has built
needed a standing known-positive before it could be trusted
(`docs/org-scoping.md`). Whichever is chosen, it needs a synthetic region
that reaches a table it did not declare, failing on every build.

## What to measure

- **How many of the thirteen reach a table they have no business in**, as of
  today. If the answer is zero the ticket is about the fourteenth, which is a
  different argument from the one above and a weaker one; if it is non-zero
  the argument makes itself.
- **The cost of (2)**, which is a round trip per transaction and may be free
  beside the ones already there — `db::tx_overhead` prices exactly this shape
  and the harness exists.

## Not this ticket

Making `adopt_organization` or `create_organization` guarded. Neither can be:
every row they write belongs to an organisation that does not exist when
their transaction opens, so the `WITH CHECK` on `principals`, `memberships`,
`teams`, `directories` and `grants` has nothing to admit them under.
`isolation::rls::creating_an_organisation_needs_the_guard_off` holds both of
them to failing through a guarded handle, which is the measurement behind
that sentence.
