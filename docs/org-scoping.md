# Org scoping

How a query knows which organisation it is allowed to see, and why it is a
type rather than a convention.

## The rule

> **A query against a table that carries `org_id` goes through a `Scoped`.
> Reaching for the pool directly to run one is a review failure.**

Not a style preference. The reason is in the shape of the failure: a missing
`WHERE org_id = $1` looks exactly like a query that did not need one. There is
nothing on the line to notice. Review cannot be the control for a defect whose
whole character is an absence, and in this product that absence is one
customer reading another's git tokens.

So the organisation is carried by a type. `crate::org::Scoped` cannot be built
without an `Org`, and an `Org` cannot be built from a bare string outside the
resolution paths. A query reached through a `Scoped` has the organisation
available to it by construction.

## The two types

```rust
/// An organisation's id — proven, not asserted.
pub struct Org(Arc<str>);

/// A pool and the organisation every query through it belongs to.
pub struct Scoped { pool: Pool, org: Org }
```

`Org` has **no public constructor**. There is no `Org::new`, no
`From<&str>`, no `Deserialize`. It is produced only by:

| Source | When |
|---|---|
| `org::of_installation(pool)` | today — the `installation` row, the bootstrap seed |
| a membership check | later — the organisation named in the URL, once a person can belong to several |

If you find yourself wanting to mint an `Org` from a string in a handler, the
organisation you have has not been checked against anything. That is the bug
this type exists to prevent, and the compiler is the thing stopping you.

`Scoped` deliberately has **no `Deref` to the pool**. Dereferencing would put
the unscoped query surface back within reach of everybody holding a `Scoped`,
which is the thing being prevented. Use `scoped.pool()` — named so that it
reads as a deliberate act, and so that `grep -n '\.pool()'` finds every one.

## Writing a scoped query

```rust
pub async fn thing_by_name(&self, scoped: &Scoped, name: &str) -> Result<Option<Thing>> {
    let row = sqlx::query("SELECT * FROM things WHERE org_id = $1 AND name = $2")
        .bind(scoped.org_id())
        .bind(name)
        .fetch_optional(scoped.pool())
        .await?;
    Ok(row.map(thing_from_row))
}
```

Two things are happening, and both matter:

1. **The query filters** on `org_id`, so it cannot see another tenant's rows.
2. **The pool is keyed** to that organisation, so this tenant's queries are
   rationed against its own share of the connection pool and cannot starve
   another's. `Scoped::new` does this for you — see `db::pool`.

## When a query genuinely does not need scoping

Some do not. A lookup by a globally-unique id — a ULID, a token hash, a
content hash — cannot collide across organisations, so there is nothing to
filter. A table whose key is a foreign key to an org-scoped parent carries the
organisation through that parent, and adding `org_id` beside it would be a
second copy of a fact that could then disagree.

**Say so in a comment.** The standard that makes this reviewable is:

> every query against an org-bearing table either filters by organisation or
> carries a written reason it does not

A reviewer can check that. A reviewer cannot check for a `WHERE` clause that
was never written.

`docs/global-uniques.md` lists every uniqueness claim that has no organisation
component, with a judgement on each. It is the companion to this document: the
same question asked of the schema rather than of the queries.

## Guarding a write by id

An id is unguessable, so a write keyed by one is not *exploitable* today. It
is still worth an `AND org_id = $n`, because an id that leaks — in a log, a
screenshot, a support ticket — should not by itself be enough to modify
another tenant's row. Defence in depth, and it costs one bound parameter.

## What the token does not do

A session token answers **identity only**. It is globally unique, so there is
no collision to filter away, and it deliberately does not carry an
organisation.

This matters later. When a person can belong to several organisations, the
token will prove who they are and the URL will say which organisation they are
acting in — checked against membership. Binding an organisation onto the token
now would have to be undone at that point, and it would mean rebuilding the
membership work on top of it.

## Where the organisation comes from on a request

`Principal::org`, set in `auth::admit` once per request. Read it from there
rather than calling `of_installation` again:

- it is one lookup instead of one per query;
- and when the organisation starts coming from the URL, every reader keeps
  working without being touched. That is the whole reason it is on the
  principal now rather than resolved where it is needed.

`Principal::org` is `Option` for exactly one reason: first boot, between the
migrations running and the first administrator being created, there is
genuinely no organisation to act in. It is not optional in the sense of
"sometimes we did not bother".

## One code path

There is no single-tenant fast path, and there will not be one. Every
installation — including every self-hoster who will never have a second
organisation — goes through this. A fast path would hide bugs in the path
tenants depend on, and double the test surface for ever.

The practical consequence is pleasant: with one organisation, filtering by it
changes nothing. Every existing install has exactly one, so every query that
gains a filter is behaviourally identical for every current user. It lands, it
ships, nobody notices.
