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
| `org::of_installation(pool)` | the `installation` row, the bootstrap seed |
| `org::of_membership(pool, who, wanted)` | the organisation a request named, checked against `memberships`. **Every authenticated request goes through this**, from `auth::admit`, with the id off `user_sessions.current_org_id` |
| `org::at_home(pool, who)` | the oldest of a person's memberships, where nothing named an organisation: signing in, and the handful of reads keyed by a user id alone. Added by M3a, and it is what `users.org_id` held until M3b dropped it |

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

`migrations/README.md` is the companion on the other side — what this
programme has learned about writing a migration that applies unattended. Read
it before you write one. The short version of the part that has now cost two
engineers a day: **`CREATE INDEX CONCURRENTLY` cannot be used here.** It
deadlocks against sqlx's migration advisory lock, because a second process
waiting on that lock is a live virtual transaction and `concurrently` waits
for every live virtual transaction in the database. The ordinary form inside
a `lock_timeout` and a retry is the supported shape, and it also rolls back
cleanly, so it needs none of the invalid-index handling the concurrent form
does.

## Guarding a write by id

An id is unguessable, so a write keyed by one is not *exploitable* today. It
is still worth an `AND org_id = $n`, because an id that leaks — in a log, a
screenshot, a support ticket — should not by itself be enough to modify
another tenant's row. Defence in depth, and it costs one bound parameter.

## What the token does not do

A session token answers **identity only**. It is globally unique, so there is
no collision to filter away, and it deliberately does not carry an
organisation.

**The organisation a session is looking at is a column on the row**, not a
claim inside the token: `user_sessions.current_org_id`, added by M2 in
`20261210120000_user_sessions_current_org.sql`. Three things decided that. It
survives a reload without the client storing anything. Two browsers signed in
as the same person can sit in different organisations at once, which a fact
about the *account* could not express. And the client never names an
organisation on an ordinary request — the server reads it — where a token
carrying one would be a claim its holder could edit, and re-checking that
claim against membership on every request would make the claim decorative.

`POST /auth/org/switch` is an `UPDATE` of that column, and the only thing it
takes from the caller is an organisation id that `org::of_membership` turns
into an `Org` or into nothing.

**One statement writes that column for somebody other than its holder**, and
it is bounded so tightly that it cannot move a session anybody is using:
`Accounts::adopt_organization`, in the transaction that gives an account its
first organisation, runs
`UPDATE user_sessions SET current_org_id = $org WHERE user_id = $who AND
current_org_id IS NULL`. Without it somebody who signed up, chose a password
and then paid came back to `organizations: [theirs]` and `current: null` —
state 3 below — which the client draws because the list is not empty and in
which every read is refused. `WHERE current_org_id IS NULL` is the bound: a
session already looking at something stays there. Every other writer is a
sign-in (`open_session`, `set_password`'s re-mint) or a switch.

**M3 is what reads that column.** `auth::admit` resolves it through
`org::of_membership` on every request and puts the answer on
`Principal::org`, so switching changes what a query returns from the next
request onward. The fields that must *not* move are `/auth/me`'s
`organization` and `/bootstrap`'s `serverId` and `installationId`: all three
are read from the `installation` row, and
`execution_tests::switching_moves_current_and_leaves_the_server_where_it_was`
holds them byte-identical across a switch.

### The installation has an identity of its own

`/bootstrap`'s **`serverId` is `installation.org_id`** — the id of the
organisation this Firetower was seeded with — and it is what both clients
file their token, their cache and their registry row under. That was a
correct answer to *which Firetower is this* for exactly as long as an
installation had one organisation to be confused with. With two,
"which Firetower am I connected to" and "which organisation am I looking at"
are different questions sharing one value.

So `installation` carries an **`installation_id`** as of
`20261211120000_the_installation_has_an_identity.sql`: `ft_` and 32 hex
characters, minted by a column default, **not derived from any
organisation**. `/bootstrap` answers it as `installationId` and the clients
read it. `serverId` is unchanged and deprecated in its own documentation,
because the API is additive-only and a client out there is keying local state
on it.

`execution_tests::bootstrap_names_the_installation_rather_than_its_organisation`
is what stops it being a rename: it asserts the value is not any
organisation's id and is not built out of one.

## Signing in names a person, not an organisation

`users.username` and `lower(users.email)` are unique across the installation
(`users_by_username` and `users_by_email`), not within an organisation.
`unique (org_id, username)` and `users_by_email (org_id, lower(email))` are
gone, in `20261210120400_a_username_is_a_persons.sql`.

It is the stronger claim, and the one the product needs: sign-in cannot name
an organisation, so a username has to name a person. `accounts::authenticate_person`
is the sign-in lookup and it has no organisation in it — what makes that safe
is the index, which allows at most one row, where the filter it replaced
existed because the column allowed several and "whichever the planner
returned first" is cross-tenant authentication.

**On real data it changed nothing.** `create_first_admin` was the only
statement in the crate that wrote `organizations` and it is gated on `users`
being empty, so every installation held exactly one organisation and both
columns were already globally unique.
`20261210120100_identity_is_already_a_persons.sql` checks that rather than
assuming it, before anything is built.

**Slice E adds the second such statement** — `accounts::create_organization`,
below — and that does not weaken any of this. What the migration needed was
true *at the moment it ran*, and it still is: an installation arriving at that
file has one organisation, because nothing could give it two until this
release and this release adds no migration. What a second organisation lands
*on* is a schema whose indexes are already global, which is the claim these
two sentences were making about the future.

**What it cost is a test, and it is worth naming.** `user_by_name` is
organisation-scoped precisely because a username could collide across
organisations, and a leaked user id reaching another organisation was a real
defect in this programme. Global usernames make that collision structurally
impossible, which is a strengthening — and it also makes any test that
existed to prove organisation-scoped *name* lookup a tautology, because the
two rows it needs cannot both exist. Two such tests in `accounts.rs` were
deleted rather than left unable to fail. What survives, and still bites, is
the half about a name only the *other* organisation has:
`isolation::surfaces`'s `SOLO` assertions.

## The membership, which is where this fact now lives

`memberships` is `(user_id, org_id, role)`, one row per person per
organisation, added by `migrations/server/20261208120000_memberships.sql`
(ticket M1). **It is the only copy as of M3b.**

**`users.org_id` was the user's *original* organisation** — the one their
account was created in — and nothing more. M3a moved every reader of it: the
ones that took an organisation now take the request's, and the raw SQL that
derived one from `u.org_id` asks `memberships` instead, which is the same set
of rows (`20261208120100`'s trigger and `20261208120200`'s backfill are why)
and the right question when somebody is in two. **M3b dropped the column**,
in `20261213120200_users_carry_no_organisation.sql`, along with
`users_org_matches_principal` and the `org_isolation` policy that depended on
it.

`Accounts::member_of` is the fragment that replaced `u.org_id = $n`, and
`org::at_home` is what replaced reading the column to answer "which
organisation is this person's".

**Two readers were in the schema rather than in the crate, and a `grep` of
`crates/` could not see either.** They are worth naming because the method is
the lesson, not the two files:

- **`directory_access`**, the view sixty-odd call sites reach through
  `access::filed_where`. Its everyone-team arm found its people with
  `join users u on u.org_id = t.org_id`.
  `20261213120100_everyone_is_the_memberships.sql` rewrites that arm to join
  `memberships`, and has to run *before* the column is dropped — a view is a
  dependency PostgreSQL refuses the drop on, and the only way past that
  refusal is `cascade`, which would have dropped the view and left every
  directory read selecting from nothing;
- **`telemetry::registered`**, which counted seats with
  `FROM users WHERE org_id = $1`. A **bare** `org_id`, with no alias, which
  is why a search for `u.org_id` or `users.org_id` went straight past it.

The audit that closed the list was by *SQL statement* rather than by alias —
every string literal in the crate mentioning `users` and either column,
printed whole — plus a catalogue sweep of `pg_depend`, `pg_policy`,
`pg_rewrite`, `pg_trigger`, `pg_constraint` and `pg_attrdef` for everything
depending on the two columns. **An audit of the crate is not an audit of the
schema**, and this programme has now paid for that twice in one ticket.

**`role` is on the membership, not on `users`,** because it is a fact about a
person *in an organisation*. Somebody can run one organisation and be an
ordinary member of another, and a column on `users` has nowhere to put the
second answer. **M3b dropped `users.role`**, and this is the one place in the
programme where the contract half changes an *answer* rather than a spelling:

- `accounts::role_in(n)` is the projection that replaced `u.role` — a scalar
  subquery against `memberships`, pinned to the organisation the row is being
  read in, beside the `member_of(n)` that filters on the same pair. It cannot
  fan out: `memberships` is `primary key (user_id, org_id)` and both are
  pinned;
- **the role on a `User` is the role in the organisation it was read in**,
  which makes it the same kind of field as `User::viewed_in`. Every
  `me.role == "admin"` in `api/` therefore asks about the organisation the
  request is acting in, which is what they all meant;
- `active_admins` and `set_role` moved with it, and for them it is not a
  rename. "The last administrator" is a question about an *organisation*, and
  somebody who administers a different one is not cover for this one being
  left with nobody;
- `roles.rs`, `skills.rs` and `agent_teams.rs` each hold a copy of
  `shareable`, whose last clause was `uu.role = 'admin'`. All three now ask
  `memberships`, with no organisation bound and the `org_isolation` policy
  holding them — which is exactly what the `users` form relied on, one table
  along.

For the length of M1, M2 and M3a there were **two copies of one fact**, and
which was the truth was written down rather than inferred: `users` was, and
`memberships` was kept in step with it by a trigger, `ft_mirror_membership`
in `20261208120100_memberships_mirrored.sql`. That trigger was the one piece
of this convention not greppable from Rust, which was a real cost — paid for
by covering the raw-SQL inserts the test fixtures are full of, so the new
shape was true of every row in the suite rather than only of rows that went
through `Accounts`. **`20261213120000_the_mirror_comes_down.sql` removed
it**, following the instruction its own file wrote for M3b, and
`create_user` and `create_first_admin` now write the membership themselves.

**One question about this table did not fit the three shapes in the
row-level-security section below, and M2 answered it with a fourth.** "Which
organisations is this person in" is a read *across* organisations, so the
`org_isolation` policy on `memberships` — which is
`org_id = current_setting('firetower.org_id')`, like every other one —
answers it with at most one row. That is not a narrower answer, it is a wrong
one: a switcher built on it would offer a list of exactly one organisation
for ever.

So there is a fourth shape, and it is **a question about a person**:

| shape | why | where |
|---|---|---|
| a question about a *person* | the answer is the organisations that are **not** the one the connection is set to, and the filter is something the request *proved* rather than anything a caller typed | `accounts::memberships_of`, `org::of_membership`, `org::at_home`, `invitations::complete_for` |

All four are `unguarded()`. The filter is not weaker than a policy here, it
is a different axis: the policy holds a statement to one organisation, and
these are about one *person* across several. Nothing any of them returns was
reached by naming an organisation — `of_membership` takes the id a caller
sent and gives back an `Org` only if a membership row pairs it with that
person, which is the second resolution source the table above has been
promising since slice C.

**Three filter on a user id and the fourth does not, which is the part to
read.** `complete_for` is filtered by an **address**, and specifically by one
the request has just demonstrated control of: the code went to it and came
back, in the same transaction that stamps `users.email_proven_at`. That is a
stronger thing than a user id, not a weaker one — an id is proved by holding
a session, and an address is proved by holding the mailbox — and it is why
"the filter is a user id" has been widened above rather than left as the
rule with one exception beside it. What the shape actually requires is that
**the request proved the thing it is filtered by**.

**Asking one organisation at a time was the alternative and it is
circular.** Keying a handle to an organisation needs an `Org`, and the list
is what says which ones this person may have. Enumerating `organizations`
first to find the candidates would be a genuine question about the
*deployment* asked in order to answer one about a person — the broader read,
not the narrower one.

Those four are the whole of the fourth shape. If what you are writing is a
question about a person, it is filtered by something *that request* proved —
the id their session carries, or an address a code reached. If it is filtered
by anything else, it is one of the other three shapes or it belongs on the
default path.

**This paragraph used to say "the two of them" and name a user id as the
rule.** Both halves were already wrong when they were written: `org::at_home`
had joined the set in M3 without the sentence moving, and M4's
`complete_for` filters by an address. A count in prose goes stale the way
`docs/org-scoping.md` records elsewhere — the list is `DELIBERATELY_UNGUARDED`
in `isolation/rls.rs`, which a failing test holds, and that is the one to
read.

## Where the organisation comes from on a request

`Principal::org`, set in `auth::admit` once per request, and `api::access::acting_in`
is how a handler picks it up. Read it from there rather than calling
`of_installation` again.

**It comes off the session and is checked against membership on every
request.** `user_sessions.current_org_id` says which organisation a browser
is looking at; `org::of_membership` turns that into an `Org` only if
`memberships` still pairs it with the person asking. Doing it per request
rather than once at sign-in is the whole point: a membership revoked while
somebody is signed in stops working on their next request, not at their next
sign-in, and a session lives thirty days.

Two paths have no session and fall back to the installation's own
organisation, which is the only answer available to them:

- **a trusted proxy.** There is no `user_sessions` row — `POST /auth/org/switch`
  says so and refuses — so nothing could have moved. `user_by_name` still
  checks that the person the header names is a member of it;
- **`FIRETOWER_AUTH=none`**, which names no person at all.

`Principal::org` is `Option`, and after M3 there are four ways to reach
`None`. Every one of them is refused by `acting_in`, which is the one place
the refusal is worded:

1. first boot, between the migrations running and the first administrator
   being created;
2. the session names an organisation this person is no longer a member of;
3. `current_org_id` is null, which is the same state reached another way —
   `20261210120030_sessions_remember_where_they_were.sql` argues that at
   length, and filled in every session that predates it so that no upgrade
   lands anybody here;
4. a trusted proxy naming somebody who is not a member of the installation's
   organisation.

A request in state 2 or 3 is still **admitted**. It has to be: `/auth/me`
and `/auth/logout` are how somebody finds out and gets out of it, and
refusing outright would be a sign-out dressed as a 401.

### The pool key has to follow the same answer

**A filter is only half of it.** `db::pool::Key` is also what the
row-level-security policies are set from, so a statement filtered on
organisation B running through a handle that resolved the installation's A is
held to A by the database:

- a query that *does* filter intersects to nothing and answers empty. Safe,
  and it reads as the switcher being broken;
- a query that does **not** filter gets A's rows handed back to somebody
  acting in B. That is the leak direction, and `Key::Installation` has
  carried the warning since slice D.

So every component method that is *handed* an organisation runs through a
`Scoped` keyed to it — `Accounts::acting_in`, `Access::acting_in`,
`Skills::acting_in`, `Projects::acting_in`, and `marketplace::acting` are the
same four lines each. Binding the id into the `WHERE` and reaching for
`self.pool` is the shape that fails, and it is the shape every one of them
had before M3.

`isolation::resolution::an_unfiltered_read_through_the_resolved_handle_sees_one_organisation`
is the assertion, and it is deliberately the only test in that file with no
filter in its statement: every other one would pass with the policies
dropped.

## How a request's organisation reaches a handler

**The section this replaces said it did not, and that was the gap.** A
handler reaches the request's organisation when the method it calls takes
one. **127 call sites in `api/` reach `state.db.…`** outside the test
modules, `Db` resolves through `org::Home::of_installation`, and so did the
`Access`, `Skills`, `Projects` and `Limits` methods that take no organisation
— every one of them acting as the *installation* whatever the request had
resolved. Counting every component a handler reaches that way rather than
`Db` alone, it is **279**.

Nothing was wrong on any installation that exists, because no supported path
creates a second organisation. It had to close before slice E, and it has.

### The door

`AppState::acting_in(&Org)` returns the same state with every component keyed
to that organisation, and `api::Acting` is the extractor that calls it:

```rust
// before — resolves the installation, whatever this request is acting in
async fn list_sessions(State(state): State<AppState>, …) { state.db.sessions_for(…) }

// after — the same line, the right organisation
async fn list_sessions(Acting(state): Acting<AppState>, …) { state.db.sessions_for(…) }
```

**The call sites did not change.** That is the whole of why this is worth
doing structurally: fixing 279 sites closes 279 holes and leaves the 280th,
written next year by somebody reaching for the obvious constructor. Keyed at
the door, **forgetting is safe** — which is what this document has been
asking for since slice B.

**Both halves move in every `as_org`.** The `org::Home` decides the `WHERE
org_id = $1`; the pool key decides which organisation the policies are set
to. A handle with one and not the other is the failure described above: filter
B through key A answers nothing, no filter through key A answers **A's rows**.

Nine components move: `db`, `fleet`, `accounts`, `access`, `skills`, `roles`,
`agent_teams`, `projects`, `limits`. Three deliberately do not, and say so on
the line in `acting_in`:

| | why |
|---|---|
| `vault` | the organisation is on the `Key`, not on the handle, and one caller names the **installation's** on purpose — `mail::where_the_secret_is_filed`. Keying the pool to the caller would make the database refuse that write |
| `names` | the preview signing key is derived for one organisation at start-up. The field's own documentation already names it as a site slice E revisits; this does not change what signs a hostname already in flight |
| `connections` | `git_connections` carries no `org_id`. A registered OAuth application is the deployment's |

**`AppState::acting_in` names every field explicitly — no `..self.clone()`.**
A component added to `AppState` later is a compile error there until somebody
decides whether a request's organisation reaches it. That is the control that
makes the rest of this true, and it costs nothing.

### Where `State<AppState>` survives, and why

Seven handlers keep it, and `isolation::resolution::WITHOUT_AN_ORGANISATION`
carries a sentence for each with a ratchet beside it, in `Pool::unguarded`'s
shape. Six are the same reason — they do no organisation-scoped work, or must
answer when there is none to do it in: `/bootstrap` and `login` are outside
the gate and name nobody; `/auth/me`, `/auth/logout` and
`POST /auth/org/switch` are how somebody whose organisation went away finds
out, gets out of it, or moves to another; `/setup` answers before the first
administrator exists, and an extractor that refused would make first boot a
locked door.

**The seventh is different in kind and should not be skimmed.** The connector
callback *does* organisation-scoped work — it seals a customer's credential
into the vault — and it is on the list because it has no *principal*, not
because it has no organisation. Its organisation comes off
`connector_pending.org_id`, written by the authenticated request that pressed
Connect and matched by a 192-bit random primary key deleted as it is read.
`finish` keys its own state from that row, through the same `acting_in` seam.
Before it did, two things were wrong at once: `Skills::connector_of` resolved
the installation and found no connector (fail-closed, visible), and
`credential_key`'s `min()` intersected to nothing so the token was filed under
the bundle's own id rather than the name both bundles at one address share —
**fail-open in the direction that loses data**, with nothing to announce it.

**And it was broken one line earlier than that**, which is the part worth
carrying away. `claim_pending` has always said in as many words that it is
deliberately not filtered by organisation — true, and only half of it.
`connector_pending` gained `org_id` in a later migration and with it the
`org_isolation` policy, and the policy is set from the pool key rather than
from anything on the line: the callback could not see a second organisation's
pending row **at all**, and answered "that authorization has already been
used". It is unguarded now, for `org::of_installation`'s reason in a smaller
place — the row is what answers which organisation this is.

`api::connectors::tests::a_callback_does_its_work_through_the_organisation_it_claimed`
holds every one of those. Its end-to-end half drives `finish` itself, because
the first version of it asserted that `acting_in` *works* rather than that the
callback *calls* it — and a mutation run said MISSED, which is how it was
found rather than by anybody noticing.

### What is pinned

Three ratchets, each asserting one thing:

- `every_component_that_can_be_installation_keyed_is_named` — the set of
  components that may resolve the installation at all, five files, counted per
  file with a reason each. It counts `Home::default()` and
  `Home::of_installation()` and **no longer counts `Home::fixed(`**: every
  component now has one, in its `as_org`, so counting it would raise each
  number by one as a reward for closing the gap. A ratchet whose number goes
  up when the code gets better is one nobody can read, and what it was pinning
  is held by the type — `Home::fixed` takes an `Org`, which has no public
  constructor;
- `every_installation_keyed_component_is_moved_by_acting_in` — **the new
  invariant.** A component may resolve the installation, so long as
  `acting_in` hands a request a copy that does not. It checks that each of the
  five defines `as_org`, that `acting_in` names its field, and that
  `AppState::handles` reaches its pool so the assertion below actually asks
  about it;
- `the_handlers_that_take_no_organisation_are_named` — an eighth
  `State<AppState>` handler is a failing test.

And one assertion, which is the only one that distinguishes this from the
status quo:
`isolation::resolution::an_unfiltered_read_through_a_handlers_state_sees_one_organisation`
runs `SELECT org_id FROM teams` — no filter — through every handle in the
state a handler is handed, for a request acting next door, with the state the
*process* holds asserted to answer with the installation's beside it. Every
other test in that file would pass with the gap wide open.

## Where the organisation comes from when there is no request

Half of what reaches these tables is not a request handler. A worker
reconnecting replays events; a workspace sweep runs on a timer; a session
start-up writes checkouts; the fleet asks whether an account switch is in
flight. None of them has a `Principal`, and a resolution path that existed
only on the handler side would leave all of that unfiltered — which is the
half-fix this whole programme is about not shipping.

So every component that owns an org-bearing table holds a `crate::org::Home`
and asks it:

```rust
let scoped = self.scoped().await?;     // on Db, Access, Projects, Skills
sqlx::query("… WHERE org_id = $1 …")
    .bind(scoped.org_id())
    .fetch_all(scoped.pool())
```

`Home` answers the `installation` row — the same source `Accounts::org` uses,
and the established one — and remembers the answer, because a control plane
belongs to one organisation for the life of its database. **There is no second
way.** If you find yourself resolving an organisation some other way in a
handler, a sweep or a worker callback, that is the thing this is here to stop.

`Db::as_org(org)` is the seam for when there is a second answer: it returns
the same database read and written as an organisation somebody has already
resolved. It takes an `Org`, which has no public constructor, so it grants
nothing. Today its callers are the cross-tenant tests — deliberately, so that
"two organisations" in a test is the mechanism production will use rather than
a test-only shape that could drift from it. `db::pool::Pool::as_org` is the
same idea for the connection limit, and landed with B1.

## A number that is a tenant's, not the deployment's

`sessions.number` came from `nextval('session_number_seq')` — one counter for
the whole installation. With two organisations, the second one's sessions are
`#1`, `#7`, `#23`: gaps that leak the order of magnitude of somebody else's
activity and that read as broken. Ticket C1 replaced it with one counter row
per organisation, seeded at that organisation's current maximum so nothing
that already exists is renumbered.

**The trade is worth stating, because it is the one thing a sequence was
better at.** A Postgres sequence is atomic and never blocks: `nextval` could
not produce a duplicate however many sessions were created at once, and it is
explicitly exempt from rollback. A counter row is neither of those for free.
So:

- the claim is `INSERT … ON CONFLICT (org_id) DO UPDATE SET last_number =
  session_numbers.last_number + 1 … RETURNING last_number` — **one** statement,
  so there is no instant at which two callers hold the same value, and the
  `ON CONFLICT` arm is also what creates the row for an organisation made
  after the migration ran;
- it happens **inside** the caller's transaction, so a launch that fails puts
  the number back — which is what `nextval` would not have done;
- and the cost of both is that the row lock is held to the commit, so two
  sessions starting at once in one organisation serialise over two inserts.

`SELECT … FOR UPDATE` then `UPDATE` would also be correct. Reading,
incrementing in Rust and writing back is **wrong**, and would pass every
sequential test in the crate — which is why
`db::numbers_under_load` starts eight at once on a multi-threaded runtime and
asserts the exact run `1..=8`. A test that creates sessions one after another
proves nothing here.

## A key that is a tenant's, not the deployment's — half done, and say which half

**Not every tenant boundary is a `WHERE` clause.** A preview is reached at
`<session>-<port>-<signature>.<domain>`, and the hostname *is* the
credential — an eighty-bit HMAC is the whole of what gets somebody to a port
on a workspace. That signature came from a key derived once per process from
one purpose string, so one key signed every organisation's preview hostnames,
artifact hostnames and poster paths. No query was wrong. There was no query.

`vault::Vault::derive` now takes an `Org`, for the reason `vault::Key` does:
the compiler finds every call site, and a parameter that *could* be left off
would be. The organisation is mixed into what the root key is asked for —
length-prefixed, so no two purpose-and-organisation pairs can write the same
string — rather than into the name, so nothing a caller does afterwards can
make two organisations agree. Ticket B6.

**It invalidated every hostname in flight, deliberately.** Changing the
derivation is the only revocation this design has. A grace period would have
meant keeping the un-scoped key alive, which is the thing being removed; an
open preview tab gets one failure and opening it again from the session
gives a working address.

### What this section claimed, and what is actually true

The paragraphs above read as a finished boundary and they are not one. **The
derivation is per organisation; the product derives exactly one, and it is
the installation's.** `preview::Names::from_vault` is called once at
start-up with the organisation `org::Home` answers, and `AppState::acting_in`
clones the result rather than re-deriving it — so one key still signs every
hostname on the deployment, which is the thing the first paragraph describes
as the defect.

That is worth being blunt about, because this page is where the next person
checks whether a boundary is done. The machinery landed and the call site did
not, and nothing failed, because `isolation::surfaces`' `signing_keys` block
asks `Names::for_org` for two organisations and gets two signers — a true
answer about a function nothing reaches with a second organisation.

**Whose *rows* a signed name reaches is a different question and it is
answered.** `org::of_artifact` and `org::of_session` read the organisation
off the row the verified name points at, after the signature has been
checked, and the state is keyed to that before anything is read. Until that
landed, the door served every request as the installation — so every
artifact, preview and poster on a multi-tenant deployment but the
installation's own answered "That artifact is not here any more." about a row
that was sitting there. `isolation::door` is the suite.

**Why the key was not moved with it**, in one line each, with the argument in
full on `preview::Names::from_vault`: choosing a key per tenant means knowing
the tenant *before* the signature can be checked, which inverts the order the
unguarded resolution depends on; the organisation cannot go in the name
instead because a DNS label is 63 characters and it would take the two shapes
to 70 and 76; and minting and verification have to move in one commit or
every address 404s.

The general form is worth carrying: **anything derived from the root key is a
tenant's.** Ask of the next one what this asked — whose is it, and what does
one leak reach? And then ask the question this section had to be corrected
for: *does anything in the product actually call it that way?*

## A name that is a tenant's, not the deployment's

The third of these, and the one that reached the most queries.
`access::filed_where` is the only definition of "may this person see this",
pasted into around sixty query sites across effectively every screen. It
answered on the **path** and on two `extra_perms` **keys**, and all three are
built from a slug — `principals_by_slug` and `directories_by_slug` are both
`(org_id, slug)`. So two organisations that each have an `admin` both file at
`u.admin` and both write the key `u/admin`, and every row under either
satisfied the other's predicate. No query was missing a `WHERE org_id`: the
filter was never in the predicate to leave off.

**One equality settles all four clauses, and that was the question worth
asking rather than assuming.** Each clause decides by a name — a principal's
slug, a directory's slug, a person's slug as a jsonb key, a team's slug as a
jsonb key — so it is one collision appearing four times. Pin the *row* to the
asker's organisation and a name resolved in one organisation can only ever be
matched against a row in that one:

```sql
{alias}.org_id = (SELECT me.org_id FROM principals me WHERE me.id = $person)
AND ( … the four clauses, unchanged … )
```

It is **stronger** than an equality written into each clause, which would be
`= dd.org_id` in the second and `= p.org_id` in the fourth. Those hold only so
long as a grant and a team membership never cross an organisation, and nothing
in the schema says they cannot — `grants` references `directories(id)` and
`principals(id)` separately, `team_members` references `teams(id)` and
`users(id)`, and neither pair is tied together by an organisation.

**It costs nothing per row.** The subquery names only `$person`, so it is
uncorrelated and Postgres hoists it to an `InitPlan` evaluated once per
statement; what is left against the row is `org_id = <constant>`. On `hosts`
that measured as `Seq Scan … Filter` becoming `Index Scan using
hosts_path_unique (org_id, path), Index Cond: (org_id = (InitPlan 1).col1)`.
The one place to watch is `consumption_events`, where the planner cannot
estimate an `InitPlan`'s selectivity and may choose a bitmap heap scan over a
sequential one — see the ticket that landed this.

`access::filed_within`, which is the same question asked once per query
instead of once per row for the consumption reads, carries the same equality
for the same reason. There are two forms of this predicate and there must
never be a third.

## A name a credential is filed under, which is a tenant's too

The third kind after a number and a key, and it reached no query at all —
`connectors::credential_key` is a name, and the thing that was wrong was the
set it was chosen from.

A connector's credential is **deliberately shared between the bundles naming
one address**. Anthropic's own catalogue has a `slack` plugin and a `business`
plugin both pointing at `mcp.slack.com`, and keying the vault on the bundle
made that two authorizations, two registered OAuth clients and two tokens for
one account — adding the second one showed "Connect" on a server you had just
connected. So everything that reads or writes one resolves through the lowest
skill id among the connectors at that address. `connectors` carried no
`org_id`, so that `min()` ranged over every organisation's.

**The sharp end is data loss, not disclosure, and the distinction is worth
holding.** `secrets` carries `org_id` and is under a policy, so no stored
credential ever crossed. What crossed is the name. Two organisations with a
connector at one address file their tokens under whichever skill id is lower
across both; the one holding the lower id removing its plugin moves the
`min()`, and the other's token — still in the vault, still theirs — is looked
for under a name nothing ever wrote. Nothing announces it, and nothing short
of knowing the old key gets it back.

**The property that made it safe to change is that it does not change
anything.** With one organisation every `connectors` row has the same
`org_id`, so `o.org_id = c.org_id` holds for exactly the pairs `o.url = c.url`
already matched and the `min()` is over the same set — the key is identical,
every stored credential stays reachable and no secret is moved. That is a
claim about two queries agreeing, so it is measured rather than argued:
`connectors::key_tests::the_key_is_unchanged_for_a_single_organisation` runs
the statement that was replaced beside the one that replaced it, over a
fixture where two bundles really do share an address, and holds them to the
same answer. The control beside it is that the sharing actually happened —
without it the two statements would agree about a question neither had to
answer.

`library.rs` asked the same `min()` of the whole table to decide which
connectors read as connected, and carries the same equality now. The two have
to agree or a connector somebody has authorized reads as unconnected on the
one screen that offers to connect it.

The general form, after the signing key and the filing name:
**anything a tenant's data is addressed by is a tenant's, whether or not a
`WHERE` clause is involved.** Ask of the next one what this asked — whose is
it, and what moves if somebody else's row goes away?

## The clock, which is also the deployment's

Six queries in `db.rs` are the clock's and do not filter: `schedules_due`,
`forget_purged_workspaces`, `claim_teardown`, `live_runs_everywhere`,
`runs_awaiting_a_summary` and `runs_awaiting_teardown`. All six are the
scheduler, all six carry the reason above them, and the reason is the same
one: the clock fires every organisation's schedules, so narrowing it to one
would stop the others running.

Be exact about what is available there, because **a written reason that is
wrong is worse than none** — B3 found `vault::names()` claiming it was "never
reachable from a request" when two handlers called it. `schedule_runs` and
`schedule_triggers` carry no `org_id`. `schedules` **does**. What those
queries ask of `sessions` is a status or an existence collapsed into a
boolean, and no session row leaves any of them.

### What this section said, and what it cost

It said `schedules` carried `org_id` and **nothing in the crate filtered on
it** — *that surface is unscoped end to end and is a ticket of its own*. That
was true when it was written and it was the whole of a defect that had been
shipping since the feature did.

`schedules_due` is unguarded and listed here. The tick then read each schedule
back through `Db::schedule` on the **installation's** handle, where the
`org_isolation` policy answered a tenant's row with nothing — so every cloud
customer's trigger was skipped, and skipped *before* `set_next_fire_at`, so
the clock never moved either. No tenant's schedule had ever fired. The same
join to `schedules` inside `RUN_WORK` hid every tenant's runs from the
reconciler and the three settle phases, which is why a run that did start
would never have been settled.

What fixed it is **not** a filter on the sweep, and that is the point worth
keeping. The sweep must stay deployment-wide. What changed is that `s.org_id`
is now *selected* out of it and carried — `DueTrigger::org`, `LiveRun::org`,
`ScheduleRow::org`, all three through `org::of_schedule_row` — and
`AppState::acting_in` moves the whole state onto it before anything is read,
claimed, launched or settled. The organisation comes off the schedule's own
row; resolving it with `installation_org()` would have made every read
succeed and filed each tenant's session in the control plane's organisation,
which is the worse half of this defect family.

The **surface** is still the ticket this section described: the request path's
reads of `schedules` go by `owner_id` or by the schedule's own id, held to an
organisation by slice D's policy rather than by a `WHERE`, and
`isolation::inventory` still carries `schedules` as `Why::Unproven` for that
reason. The clock is no longer part of it.

## Sweeps that are the deployment's, not a tenant's

There is one query in the crate that touches an org-bearing table, does not
filter, and is not a lookup by a globally-unique key: the start-up sweep in
`lib.rs` that fails every `agent_account_switches` row left saying
`switching`. The process has just restarted, so every switch that was in
flight died with it, in every organisation — and leaving another tenant's row
behind would wedge their task behind `ensure_not_switching` with nothing left
to finish it. Nothing crosses a boundary: it reads no row out, returns none to
anybody, and writes one state that was already untrue.

The comment above it says so. That is the whole bar — *filter, or write down
why not* — and one unexplained exception is one too many.

**That sentence used to read "exactly one query", unqualified, and it was not
true.** `accounts::user_by_id` reads `users` by a ULID and has never
filtered; neither has the check inside `create_first_admin`, nor
`accounts::deployment_claimed` beside it. Every one of them is deliberate and
every one now carries its reason, which is the bar being asked for — what was
wrong was a *count*, which invited the next reader to treat anything else they
found as a defect, or to assume somebody had already been through it. Fixed
in B2. The lesson is the one `vault::names` taught: a written reason has to be
checked against the code, and that includes the reasons in this document.

### `User.orgId` and `User.role`, which are both read-in-an-organisation

`User` carries `orgId`, and after M3b there is no column behind it. It is kept
because the API is **additive-only** (`.github/scripts/additive-only.mjs`):
removing a field a client may read is a breach, and the two generated clients
declare it.

**`role` is the same shape and is not deprecated.** `users.role` is gone too,
and what answers now is `memberships.role` for the pair — so `role` is *the
role in the organisation this record was read in*, exactly as `orgId` is the
organisation it was read in. The difference is that `role` is still the right
question and still read everywhere: `me.role == "admin"` appears in a dozen
handlers, and each one is now asking about the organisation the request is
acting in rather than about the account. Nothing on the wire changed shape;
one of the two values it can hold started depending on where you ask.

So it is defined rather than dropped, and the definition is **the
organisation this record was read in**:

- a lookup that named an organisation answers with that one. `users_of`,
  `user_by_name`, `user_of`, `authenticate` and every write keyed by an id
  are handed the request's `Org`, and that is what comes back on the row;
- the three that name none — by id, by session, and signing in — answer with
  the organisation the session is looking at, and fall back to `org::at_home`,
  which is deterministic: `ORDER BY created_at, org_id`, the same order
  `memberships_of` lists them in.

**Treat it as deprecated.** Nothing in either client reads it. `Me::current`
is which organisation a session is looking at, `Me::organizations` is the
ones a person belongs to, and `Me::organization` is the installation's —
three organisation-shaped fields on one body, which is why `Me`'s field
documentation says in full which is which.

`accounts::sweep_sessions` is a second sweep of the same deployment-wide
shape, and deliberately so — an expired session is refused everywhere, and
scoping the delete would leave another organisation's dead rows with nothing
left to remove them. It is not an exception to the rule above, because
`user_sessions` carries no `org_id`: a session belongs to a user and the user
carries the organisation. Its reason is written on it either way.

## The layer underneath: row-level security

Everything above is a *discipline*. There are around 857 `sqlx::query`
runtime strings in `ft-server`, not one `sqlx::query!` macro and no
`QueryBuilder`, so nothing in the compiler catches a missing `WHERE org_id =
$1`. `Scoped` makes the organisation *available* by construction; it cannot
make it *used*. Slice D adds the layer that holds when the discipline slips.

**It needs no operator action, and that was the requirement rather than a
nicety.** Firetower upgrades itself, so a design that asked every installation
to change its `DATABASE_URL` would be enforced only on the installations whose
operator happened to do it — and silently absent on the rest, which is worse
than not shipping. So:

- a migration creates `firetower_tenant`: no password, `NOLOGIN`, neither
  `SUPERUSER` nor `BYPASSRLS`. Nothing connects as it;
- every table carrying `org_id` gets `ENABLE ROW LEVEL SECURITY` and one
  policy, `org_id = nullif(current_setting('firetower.org_id', true), '')`.
  The list comes from the catalogue, not from a list in the file, so a table
  that gains an organisation later cannot be forgotten — **and one that loses
  an organisation leaves the set the same way**, which is what happened to
  `users` in M3b and is covered below;
- the server keeps its existing connection, and **every statement runs inside
  a transaction that first issues `SET LOCAL ROLE firetower_tenant` and the
  organisation.** Both are undone by the commit, so nothing rides a pooled
  connection into the next request.

The keystone is that **`SET ROLE` to a non-superuser drops superuser for the
duration** — PostgreSQL decides whether to apply a policy from the *current*
user, not the session user. That is what lets the policies bite on an
installation connecting as the cluster's bootstrap superuser, which is every
installation. It is measured rather than cited:
`isolation::rls::the_tenant_path_runs_as_a_role_the_policies_apply_to`.

### Guarded by default; seeing across organisations takes an act

**Every handle in the product is guarded.** `db::pool::Pool` is created with
the guard on, and the only way to a handle without it is `Pool::unguarded`.
So the rule at the top of this document gains a second clause:

> a query against a table that carries `org_id` goes through a `Scoped` — and
> *any* query, through any handle, is held to its organisation by the database
> whether or not somebody remembered to

That is the whole value of the layer, and it was nearly got wrong. The first
version of slice D guarded only handles reached through `Scoped`, which
sounds tidy and protects nothing: a query that forgets `WHERE org_id = $1`
has usually also forgotten `Scoped`, so the typed scoping and the policy would
have failed together, against exactly the failure the second one is for. It
would have read as defence in depth in every review from then on.

So **forgetting is safe, and looking at the whole deployment is the thing you
have to write down.** `grep -n 'unguarded()'` finds every one, and
`DELIBERATELY_UNGUARDED` in `isolation/rls.rs` is the list of them, per file
and per statement, with each one's reason recorded there as well as at the
call site. One more than that list is a failing test
(`isolation::rls::the_guard_is_only_turned_off_where_it_is_meant_to_be`),
because the way a default dies is that its opt-out becomes the cheapest way to
make a test pass, one reasonable call site at a time.

**Read the count off that list rather than off this paragraph, which
deliberately no longer states one.** It said "eighteen" for several releases
while the list it describes had grown well past it, because the list is what a
failing test holds and a figure in prose is not — M2's and M3's additions
moved one and not the other, and nothing could notice. Correcting the figure
only resets a counter that drifts again at the next opt-out: two engineers
corrected it on the same day, from different vantages, and got different
totals, because they counted at different moments with different additions in
flight. So there is no figure here. The list is one `grep` away and it is
enforced.

The entries are per statement rather than per table, because "it is
deployment-wide" is weaker than saying what each statement is for. Three are
worth reading as worked examples. `mail_settings`' `read`, `write` and
`mark_proven` are the easy shape — a singleton row holding how this
*deployment* hands a message to a mail server, and `read` in particular is
answerable before an installation has claimed itself, which is the state the
guard refuses. `auth_policy` is the second singleton of that pair, below.
`api::connectors::claim_pending` is the instructive one, because it shows
*why the `WHERE` clause is only half*:

> `connector_pending` carries `org_id`, so the catalogue loop gave it the
> `org_isolation` policy along with every other org-bearing table — and the
> statement that reads it has **no organisation in it at all**, which its own
> comment said out loud and treated as the end of the matter. It was not: the
> policy is set from the pool key rather than from anything on the line, so
> the read was held to the installation's organisation and a second
> organisation's pending row simply was not there. The row is what *answers*
> which organisation the authorization belongs to, so a read of it that
> already had to know could never work. It discloses nothing: the key is 192
> random bits and the delete consumes the row. The *write* beside it needs no
> opt-out, because the request that presses Connect knows its own
> organisation — only the read has to find out.

The sign-in policy added two more, for the same reason read twice:
`auth_policy` is the second singleton of that pair —
`mail_settings` is the operator's plumbing and this is the administrator's
policy — so `auth::policy::SignIn`'s `read` and `apply` are two more
statements with no organisation to be held to. **One door lets everybody into
one installation**, so the table carries no `org_id` and the policy loop
skipped it. `read` is the one worth naming: it is answered at start-up before
an installation has claimed itself, and again from the door, which has no
principal at all — so a guard that refuses what it cannot resolve would mean a
brand-new deployment could not be told how to sign in to itself.

Three shapes qualify and nothing else should:

| shape | why | examples |
|---|---|---|
| a sweep that is the clock's | narrowing it stops the other organisations' work running | `schedules_due`, `forget_purged_workspaces`, `claim_teardown`, `live_runs_everywhere`, `runs_awaiting_a_summary`, `runs_awaiting_teardown`, the start-up sweep over `agent_account_switches`. Each of the clock's carries its organisation out on the row and the sweep acts in it — see *The clock, which is also the deployment's* |
| a question *about* the deployment | the answer is only meaningful across organisations, or is asked before there is one | `deployment_claimed`, `create_first_admin`, `accounts::organization`, `deployment_setting`, `Db::ping`, `org::of_installation`, `backfill`'s `WHERE org_id IS NULL` |
| a deliberate look at another organisation | the filter is the inverse of the policy | `Db::machine_held_elsewhere`, whose `WHERE h.org_id <> $1` and the policy together match nothing |
| a question about a **person** | the answer is the organisations that are *not* the one the connection is set to, and the filter is something the request proved — the user id on their session, or an address a code has just reached | `accounts::memberships_of`, `org::of_membership`, `org::at_home`, `invitations::complete_for` — added by M2 and M4, argued in full above |

`installation` carries no policy for the mirror-image reason: it is the row
that *answers* which organisation this is, so one needing the organisation
already set would mean nothing could ever resolve one.

**If you are reaching for `unguarded()` and your query is none of those three,
it is a tenant's query and it belongs on the default path.** It will work
there. The guard costs it a transaction, not a filter it has to write.

### `users` left the perimeter in M3b, and `memberships` holds it

**The one table this programme has taken *out* of row-level security**, so it
is worth being exact about what moved and what did not.
`20261213120200_users_carry_no_organisation.sql` drops `users.org_id`, which
takes the `org_isolation` policy with it — a policy cannot survive the column
it is written on — and **disables row-level security on the table in the same
statement**. That second half is not tidying: RLS *enabled* with no policy
denies every row to anybody who is not the table's owner, and the tenant path
runs as `firetower_tenant`, which is not. Dropping the policy and leaving the
switch on is an upgrade that reports success and locks everybody out.
`isolation::rls::users_left_the_perimeter_and_memberships_holds_it` is that
asserted rather than hoped for.

**The question moved rather than disappearing.** "Which organisation is this
person in" is `memberships`, which carries `org_id`, keeps its policy, and is
what `accounts::member_of` puts into every user read in `accounts.rs`. So the
two layers are still two layers — they are one hop further out. A read of
`users` that forgets its filter is no longer caught by the database; a read
that uses `member_of` is held by the policy on the table that subquery hits.

**It is also what sign-in requires**, which is the part that makes this a
decision rather than a loss. `users_by_username` is unique across the
installation and `accounts::authenticate_person` matches on it naming no
organisation, because signing in names a person. With the policy still on,
somebody whose only membership is in a second organisation could not sign in
at all — and that is precisely the state invitations create.

`isolation::rls`'s own fixture moved with it: `PLANTED_HERE` names
`memberships` where it named `users`, because a statement selecting `org_id`
from `users` no longer compiles against the schema.

### An organisation it cannot work out refuses the query

The guard needs to know which organisation a statement is for. When it cannot
find out — the `installation` row not read yet, or a lookup that failed — the
query is **refused**, not run.

It used to run, unguarded. That is the owner, who bypasses every policy, and
the window was not the first-boot sliver it was documented as: a cold cache
at process start and any transient failure reading the `installation` row
both land in it. A security review proved by execution that a concurrent
burst against a cold handle returned every organisation's rows.

Two things make refusing safe rather than a first-boot outage:

- the handful of calls that genuinely run before there is an organisation —
  `create_first_admin`, `deployment_claimed`, `accounts::organization`,
  `Db::ping`, `org::of_installation` — say so by name through
  `Pool::unguarded`;
- and the 500 ms negative cache can no longer cause a refusal. Concurrent
  lookups coalesce onto one answer instead of the losers being told
  "unresolved", and a caller that is about to hold a statement to an
  organisation never trusts a stale negative stamp. Without that second half,
  the unguarded bootstrap stamps the throttle and the first guarded query
  after an installation claims itself would be refused.

There is no sentinel string. `Pool::org` answers `Option`, because
`const UNKNOWN: &str = "unknown"` shared a namespace with real organisation
ids — an installation whose organisation was called `unknown` was treated as
having none, for ever. That is `org::Org`'s reasoning applied one layer down:
a value that decides what you may see does not get to be a string that
happened to be in scope.

### `FORCE ROW LEVEL SECURITY` is deliberately not used

`FORCE` makes a policy apply to the table's *owner*, which is whoever ran the
migrations — the role in `DATABASE_URL`, the one every deployment-wide query
above runs as. On the installations Firetower ships it would change nothing,
because that role is a superuser and a superuser bypasses a forced policy
exactly as it bypasses an unforced one. On an installation pointed at an
unprivileged role it would turn all of those reads into "no rows", silently.
And it buys nothing on the tenant path, which runs as `firetower_tenant` —
not the owner, and subject to the policy either way.
`isolation::rls::forcing_row_level_security_would_break_the_deployment_wide_reads`
is that reason executed rather than written down.

### What the layer does *not* cover, stated accurately

**The tenant role can read and write every table that has no policy, and the
database contributes nothing to holding those to an organisation.** This is a
sharper statement than the inventory originally carried, and it was measured
rather than inferred — found while adding `mail_settings`, which is a table
created several releases *after* the row-level-security migration ran.

The migration's grants are deliberately broad, and the half that is easy to
miss is `alter default privileges`: every table created in that schema
afterwards gets `select, insert, update, delete` to `firetower_tenant` with
nobody having to remember. That is what makes the layer need no operator
action — a migration that adds a table cannot forget the grant. The
consequence is the thing to write down:

> A table with no `org_id` gets no `ENABLE ROW LEVEL SECURITY` and no policy,
> because the policy loop is driven by the catalogue's `org_id` column. It
> *does* get the grant. So for every such table the tenant role has
> unfiltered `SELECT`, `INSERT`, `UPDATE` and `DELETE`, and the only thing
> standing between one organisation and another's rows is that every query
> against it happens to join a filtered parent or be keyed by something
> unguessable.

Asked of the catalogue on a freshly migrated schema, that is **29 tables**,
every one of them `relrowsecurity = false` with zero policies and both
`has_table_privilege(…, 'SELECT')` and `has_table_privilege(…, 'UPDATE')`
true: the nineteen in `INHERITED` and the ten in `UNREACHED`.

So the gap P1 recorded is **not** "those tables are unreachable from the
tenant role". It is "those tables are fully reachable by it, and their
protection is entirely the query discipline above". For the nine in
`UNREACHED` that is correct and there is nothing to protect — `blobs` is
shared on purpose, `settings` and `mail_settings` are the operator's,
`auth_policy` is the administrator's, `_sqlx_migrations` is sqlx's. For the
nineteen in `INHERITED` it is the real
statement of the risk, and `user_sessions`, `grants`, `team_members`,
`skill_files` and `git_identities` are the ones to look at first.

**Nothing is being fixed here**, deliberately: adding policies to inherited
tables is a decision to take with the list in front of you, which is what
`inventory` exists to produce. What is being fixed is the *description*, so
the next person reading "row-level security is on" does not read it as
covering more than it does.

### What it costs

Four round trips where there was one — which is to say, on every query that
is not on `DELIBERATELY_UNGUARDED`: `BEGIN`, the one statement that sets the
role and the organisation, the query, `COMMIT`.
`db::tx_overhead` prices it — ticket D0 measured it before any of this was
written, and the arms are still there.

### Testing it

**An RLS test that passes because the typed scoping already filtered the query
proves nothing.** Every assertion in `isolation/surfaces.rs` would pass with
every policy dropped; it has to, because the filter in the query is what
answers it. The only statement that tells the two layers apart is one with no
filter in it — `SELECT org_id FROM sessions` — run on the path a careless
query actually takes. That is `isolation/rls.rs`.

**And "the default path" is a claim that has to be checked, not asserted.**
The first version of that test was built on `isolation::World`, whose tenants
are made with `Db::as_org` — a pool somebody has already *keyed*. It never
reached the code that has to go and *look up* the organisation, which is where
a fail-open was later found by a security review. So `rls.rs` has a fixture,
`an_installation_with_a_neighbour`, that uses no `Db::as_org` anywhere, and
four controls that were each confirmed to fail against the restored bug: an
unfiltered read on the default handle, the same with the cache cold and
sixteen callers at once, the same with the `installation` row unreadable, and
an organisation genuinely called `unknown`.

`surfaces.rs` runs with the policies switched off, for the mirror-image
reason: with them on, the database would answer every negative assertion in
that file whether or not the query filtered, and the suite would go green on a
build with slices B and C reverted. One layer each.

### The rule all of that is an instance of

> **A fixture for a test about mechanism X must not reach for a path that
> switches X off.** If the only convenient setup does, the test needs a
> *control* that proves the mechanism was live at the moment the assertion
> ran.

This programme has produced the same failure three times, and every one of
them was the fixture rather than the test:

1. `an_unfiltered_read_on_the_default_path_sees_one_organisation` was built on
   `World`, whose tenants are made with `Db::as_org` — a pool somebody has
   already *keyed*. It never reached installation resolution, which is where a
   security review later found a fail-open returning every organisation's
   rows. The test was specified as the proof that the backstop was real;
2. `World` itself, for the same reason, which is why the first one could not
   have caught it;
3. M2's `a_second_membership_for_the_same_person_is_reachable`, built on
   `accounts_across_organisations()` — which hands out an already-`unguarded`
   handle — for a claim about the one `unguarded()` inside
   `memberships_of`. Deleting that `unguarded()` changed nothing and the test
   passed against the broken build. A mutation run caught it; nothing else
   would have.

**It is not carelessness, which is why a rule is needed rather than more
care.** The bypassing path is genuinely the easiest way to stand up two
organisations from one installation — that is what it is *for* — so it keeps
winning on the merits at the moment somebody writes a fixture, and the cost
only appears later in a test that cannot fail.

Two shapes of control satisfy the rule:

- **count what you planted, outside the mechanism.** `World::audit` reaches
  straight at the pool — no `Scoped`, no guard — and refuses to run unless
  organisation B actually holds rows in every table a surface claims to
  cover. It is the difference between "A cannot see B's secret" and "there is
  no secret";
- **assert the mechanism bites before asserting it is bypassed.**
  `in_two_organisations` in `accounts.rs` counts the planted membership
  through the *guarded* handle and requires zero, so a later read seeing it is
  evidence of the deliberate opt-out and not of a policy that was never
  there.

If you cannot write either, the fixture is wrong and the convenient
constructor is why.

## A guard must not share a premise with the thing it guards

**The rule.** This document already says elsewhere that *a count in prose goes
stale*, so this does not carry one — but the species it names has been found
repeatedly in this programme, and the instance below is the only one so far
that had a **passing test** in front of it:

> A guard must not derive its subject from the same premise as the thing it
> guards. The test for whether it does is **what would make this red?** If the
> answer is "nothing the implementation could get wrong", it is not a guard.

`isolation::rls::every_org_bearing_table_is_under_a_policy` is the worked
example, and it is this document's own recommendation turned against it.
It asks the catalogue for every table with an `org_id` and insists each has a
policy. `20261206120000_row_level_security.sql` creates those policies by
asking the catalogue for every table with an `org_id` — the identical
selector, `a.attname = 'org_id'`, in both.

So the assertion does not check that the perimeter is complete. It checks that
the migration did what the migration does. **It is a tautology wearing a
test's name**, and that is worse than having no test: no test leaves a visible
gap, and this one fills the gap with a green tick.

What it cannot see is a table that needs protecting and has no `org_id`.
`grants` and `team_members` are both keyed only by foreign keys, both have no
such column, and both therefore have no policy — which is how
`Access::remove_member` came to be a cross-tenant write with nothing beneath
it. The test was green throughout.
`docs/grants-and-team-members-have-no-organisation.md` is the ticket.

**There are three classes of relationship here and a guard has to say which
it covers**, because an assertion that looks complete is how the above
happened:

| how the relationship is expressed | what sees it |
|---|---|
| a column named `org_id` | the policy migration, and the existing test |
| a **foreign key** to an org-bearing table | nothing yet — the assertion that ticket asks for |
| a **string convention** | nothing, and nothing proposed |

The third is not hypothetical. `access::filed_where` decides partly on
`extra_perms` keys — bare strings like `t/eng` and `u/ana` — and two
organisations that each have a team called `eng` both write the identical key.
**A JSONB key is not a foreign key**, so no catalogue query describes that
relationship at all: it exists only in a string convention agreed between the
writer and the reader. That is where step 2's team-clause leak came from, and
it is why the list above has three rows rather than two.

## A negative assertion needs bait

**The companion to the rule above, found by asking the same question of a
test rather than of a guard:**

> A test that something **cannot** be seen must plant something that **would**
> be seen if the code were wrong. Without it the assertion is not weak — it is
> not an assertion.

`access::tests::an_unknown_person_and_a_stranger_reach_nothing` is the worked
example and it was worthless twice before it was worth anything.

**The first version asserted through the guarded pool.** Removing
`AND me.org_id = ${org}` from `filed_where`'s first clause left it passing,
because the `org_isolation` policy on `principals` hides the other
organisation's row before the clause can match it. Measured on 17.11 rather
than reasoned:

| | clause 1 unpinned | clause 1 pinned |
|---|---|---|
| **guarded** read | nothing | nothing |
| **unguarded** read | **the row leaks** | nothing |

So **the clause pinning is only observable with the policies off**, and a
guarded assertion about it pins the policy — which `isolation::rls` already
pins — rather than the predicate.

**The second version read unguarded and was still worthless**, because there
was nothing in the fixture the stranger would have reached. The assertion held
for any predicate at all, including none. What fixed it is a **bait row**: one
of *this* organisation's rows, filed under the stranger's slug and naming
their `extra_perms` key, so an unpinned clause has something to wrongly match.
With the bait, removing the pin from either `filed_where` or `reachable` makes
the test red and names which path broke.

## Knowing is not enforcing

**Read this first. Every principle in this section is an instance of it, and
none of them would need writing down if it were obvious.**

A thing can be known in a place where it does not act. When that happens the
knowledge is not merely useless — it is *worse* than absent, because its
presence is what stops anybody looking again. Three substrates, all three hit
in a single day:

| where the knowledge sat | what it knew | what it stopped |
|---|---|---|
| **in the code** | `org-copy.ts`'s header: that a parity check proves agreement rather than correctness | nothing |
| **in the instrument** | `every_org_bearing_table_is_under_a_policy`: the set of tables needing a policy | nothing — it asked the same question the migration answered |
| **in the person** | that `VACUUM FULL` is what reclaims disk, measured by hand an hour earlier: 1.7 GB → 2 MB | nothing — the sweep that was then written only dropped schemas, and four runs died on disk |

The third is the one worth dwelling on, because it is the one nobody writes a
principle about. The knowledge was correct, recent, measured, and belonged to
the same person who then built the instrument that needed it. Proximity is not
the mechanism. **Placement is.**

> **Put the knowledge where it acts, not where it reads.** A test instead of a
> comment. A probe instead of a document. A `VACUUM FULL` in the sweep instead
> of in your shell history.

Everything below is that move applied to a specific shape of mistake. If a new
one belongs here, the question to ask of it is: *what did somebody already
know, and where was it sitting instead of acting?*

## Your instrument inherits your assumptions

**The three principles above and below are one meta-failure in three
costumes**, and they are collected here because three worked examples in one
place is worth more than three notes in three files:

| the instrument | what it could not see | why |
|---|---|---|
| `every_org_bearing_table_is_under_a_policy` | two tables with no `org_id` | it selects on `a.attname = 'org_id'` — **the migration's own selector** |
| `an_unknown_person_and_a_stranger_reach_nothing` | an unpinned clause | nothing in the fixture the stranger **would** have reached |
| a grep for `FROM principals WHERE id = $n` | `vault::WHERE_A_NEW_SECRET_LANDS` | that statement is **aliased** — `FROM principals u WHERE u.id = $3` |

> **Searching by the shape you expect finds the shapes you expected.**

The third is the one worth dwelling on, because the first two were caught by
asking *what would make this red?* and the third was not caught by asking
anything — it fell out of a bind-count check written for an unrelated reason.
What found it was a **different instrument**, not a better version of the same
one.

So: when a sweep comes back clean, the question is not "did I search
carefully" but "what shape would this search have missed". The three
instruments this programme now has — a catalogue audit over declared foreign
keys, a bind-count check over `$n` placeholders, and prose searches by
statement — have three different blind spots, and each has caught something
the other two could not:

- the **catalogue audit** found `invitations::outstanding`, which no grep for
  `created_by` would reach because the column is `invited_by`;
- the **bind-count check** found `consumption_totals` and `consumption_series`
  binding six parameters where the SQL named seven — invisible to the
  compiler, because a wrong `$n` compiles and fails at run time;
- a **statement search** found the eight `JOIN principals p ON p.id = u.id`,
  which carry no foreign key to audit and no placeholder to count.

Keep all three. The argument for each is that it caught what the others
could not.

**Two of the three are gates now**, which is the only part of this that
needed building rather than writing down: `isolation::joins` and
`isolation::binds`. The third is a habit and cannot be one.

And the bind-count check earned its promotion the hard way. Step 2 moved
**64** predicate call sites and a sweep by hand reported them all moved; the
rule, run afterwards, found **four that were not**. One of the four —
`skills::first_of_that_name`'s `JOIN principals me ON me.id = $1` — was
invisible to *both* of the other two instruments, because the right-hand side
is a placeholder rather than a column, so there is no foreign key to audit,
and because a grep for the id equality finds the shape you thought of
(`p.id = u.id`) rather than the one in the code.

### A relationship has a direction, and reading it backwards is silent

**Two different tools made the same mistake in one afternoon**, which is what
makes it a principle rather than a slip:

| the tool | what it got backwards | what it reported |
|---|---|---|
| the join audit | "both columns reference the same table" treated as safe — but `users.id` references `principals(id)` and not the reverse | **zero findings** on a tree holding the defect it was written for |
| the bind-count check | a predicate is interpolated into the statement *before* it in one shape and *after* it in the other | four correct sites wrong searching one way, twenty-nine the other |

Neither failed loudly. The first was reassuring, which is worse than wrong.
The second was noisy enough to be read, and reading one flagged site and
finding nothing wrong with it is the only reason either was caught.

> **A check whose rule has a direction must be run against a case you already
> know the answer to, in both directions.**

#### Asymmetries in the schema are where latent defects live

Not about checks at all, and it is the generalisation the two above are
instances of. **A reader checks one direction and generalises.** Twice now
this programme has found a defect sitting behind an asymmetry nobody had
written down:

| the asymmetry | what it hid |
|---|---|
| `users.id` references `principals(id)`, **not conversely** — every user id is a principal id and not every principal id is a user id | `invitations::outstanding`'s `LEFT JOIN users u ON u.id = i.invited_by`, an invitation from nobody, and a join audit that called it legitimate |
| `users_by_email` is `UNIQUE (lower(email))`; `users_by_username` is `UNIQUE (username)` — the address is case-folded and the username is **not** | `vault::WHERE_A_NEW_SECRET_LANDS` filing a credential under somebody else's personal root. `Ana` and `ana` are two accounts and `ft_core::slug` lowercases, so they share a slug |

The second changed a severity after it was reported. The precondition had
been described as needing a slug collision, with the implication that one is
exotic; it is **two people whose names differ only in case**, which is an
ordinary thing in a real organisation. `docs/global-uniques.md` records the
pair, measured off `pg_indexes` rather than read off the migration, because
in the migration the difference is one `lower(` and easy to pass over.

So when a relationship looks symmetric, say which direction you checked.
Writing down "A implies B" where the converse is false is a fact; writing
down "A and B correspond" is the defect waiting to be found.

Both now carry one: `joins::the_rule_still_finds_the_defect_it_was_written_for`
and `binds::the_rule_still_finds_a_short_bind`. The second holds **both**
statement shapes, because a rule that handles one and not the other is the
mistake it was written after.

### A test checks what runs; a rule checks what exists

**The complete answer to "do these rules not just duplicate the suite".** They
do not, and the proof is the fourth thing `isolation::binds` found.

`db::tx_overhead::query_for` was binding one parameter for a statement that
names two. It is in a benchmark marked `#[ignore = "benchmark"]`, so **no
suite runs it** — which means no amount of test coverage could ever have
reached that statement. Not a better fixture, not another assertion, not the
two-organisation surfaces fixture, not a hundred percent line coverage of
everything CI executes. A test can only check code it executes. A static rule
reads code whether anybody runs it or not.

That is the region the suite cannot enter by construction, and it is larger
than one benchmark: ignored tests, branches nothing reaches, code behind a
feature nobody enables in CI, and the statement somebody adds next spring with
no test beside it. Every one of those is invisible to the best test suite
anybody could write and plainly visible to a rule that reads the source.

So the two kinds of check are not redundant and neither replaces the other.
Keep both, and when somebody proposes deleting `isolation::joins` or
`isolation::binds` as covered by the tests, this is the paragraph to read
them.

### A no-change assertion needs state that a change would alter

The bait principle's harder case, and it earned its own entry by defeating a
test that had already been praised by name.

**Bait indistinguishable from the attack.** "A negative assertion needs bait"
says a test that something *cannot be seen* must plant something that would be
seen if the code were wrong. This is the other shape: a test that something
*does not change* must plant state whose change would be **visible**. A row
already sitting at the default value cannot show you an update to that
default. The comparison is satisfied by the very build it exists to refuse.

The worked example is `adopting_writes_no_row_of_users`, which holds the
claim that creating an organisation for an existing person writes no row of
`users` — so the provisioning credential cannot reach into an account that
already exists. It compared `row_to_json(u)` before and after, which is the
right instrument: a column added next year is covered with nobody
remembering. **And comparing the whole row made it look more thorough rather
than less.** The fixture built its person with `create_user`, which leaves
`must_change_password` at `true` and `email_proven_at` null — so the obvious
bad change, `UPDATE users SET must_change_password = TRUE` with a plausible
"make them set a password for their new organisation" justification, changed
nothing and **left the test green**.

The fix is an *established* account: her own password chosen through
`set_password`, her address proven through `prove_email`.

> **And both asserted before the call**, which is the clause most people
> would leave out. Without it the bait can stop being planted — a fixture
> refactor, a changed default — and the test silently returns to passing for
> the wrong reason with nothing to say so.

### Mutate the security assertions first

Not "mutate your tests". The actionable half, and it comes from where these
keep concentrating: **three times in two days a test asserting a security
property was vacuous until it was mutated.**

| the assertion | why it could not fail |
|---|---|
| a clause pinned to the acting organisation | run guarded, so the `org_isolation` policy answered before the clause could |
| a stranger reaches nothing | nothing planted that they would have reached |
| adopting changes no row of `users` | the row already held the values an attacking write would set |

The pattern is not a coincidence. **A security property is almost always an
assertion about absence** — nothing leaked, nothing escalated, nothing
changed — and absence is exactly where a test passes for the wrong reason.
A functional assertion says *this value is 7*, and a build that computes
nothing says `None` and fails. A security assertion says *this list is
empty*, and a build that computes nothing agrees.

So: when the budget for mutation testing is finite, spend it on the
assertions that would be cited in a security review. They are the ones whose
failure mode is silence.

### A retry needs a hypothesis, not hope

The rule that separates the two things people call "run it again":

> **A retry is legitimate when you can say what changed and why it would
> change the outcome.**

*"The disk was full and now it is not"* is not that. *"`DROP SCHEMA` frees
pages to the free space map without shrinking the file, so every bucket
re-extended `pg_attribute` and the sweep could never reclaim — the sweep now
vacuums"* is. The first is hope. The second is a hypothesis with a test
attached, and running it is how you find out whether you were right.

The practical consequence is that the **third** run deserves different
treatment from the second. If a change you can name and measure does not
produce the outcome you predicted, the mechanism is not what you think it is,
and the next step is a fresh theory rather than a third attempt.

### Make the machine quiet before you call a failure a finding

The practical half of the entry below, and it cuts the other way.

A loaded machine produces failures that are about the machine. This
repository has two measured examples, and they look identical in a log:

- **`ft_worker::agents::version_of`** wraps its subprocess in a three-second
  timeout and maps the timeout to `None`, which the caller reads as *not on
  the path*. Two tests fail under load and pass quiet. Reproduced
  deliberately: 36 spinners on 12 CPUs, both red with the same messages;
- **the test database with 2,041 leftover schemas on it.** Every test here
  works in a schema of its own and a run leaves one behind, so `pg_attribute`
  and `pg_constraint` bloat until `DROP SCHEMA` takes minutes and autovacuum
  never finishes. A suite that ran in 1,645 s took 2,211 s on the same tree.
  `just db-clean` is the sweep.

> **So: quiet the machine, then re-run the failure. If it survives a quiet
> run it is a finding; if it does not, the finding is about the environment —
> and may still be a real one.**

That last clause is the part worth keeping. The `version_of` timeout *is* a
product defect: on a busy worker host — which is to say a host doing agent
work — an installed agent reads as missing, because a timeout and "not
installed" return the same value. The environment explained the failure
without excusing it.

**The two directions together are the whole rule.** Do not mistake load for a
finding, and do not mistake "it was load" for "there is nothing here".

### Discard a superseded run's greens, keep its reds

The tenth, and the one most people get wrong by default — including by
instinct, which is why it is written down rather than assumed.

A test run against a tree you have since rebased past looks superseded, and
the reflex is to discard it whole: the tree moved, so the result does not
apply. **That reflex is right about the passes and wrong about the
failures**, and the asymmetry is the principle:

| | what a superseded run tells you |
|---|---|
| a **pass** | nothing. It is a claim about *absence* and it inherits every assumption in that run, including that the tree was the tree |
| a **failure** | usually still true. It is a claim about a **specific thing that happened**, and the commits you rebased past rarely unmake it |

**The worked example cost nothing only by luck.** A full-suite run was started,
`origin/main` moved, the branch was rebased, and everything was re-verified
green on the new tree — and then the *old* run's result arrived carrying one
failure: `isolation::rls::the_guard_is_only_turned_off_where_it_is_meant_to_be`
at 13 where its list said 12, because the change had added a
`Pool::unguarded()` call. Nothing about the rebase had any bearing on it. Had
the stale run been dismissed as superseded, the branch would have been pushed
with that ratchet red, after its author had reported everything passing.

> **A failure is evidence about a thing. A pass is a claim about everything
> else.** So read a superseded run's failures and ignore its successes.

### An assertion earns its place only by reddening alone

The parity principle from the other side, and it corrects the opposite
instinct to most of this document's. Everything above is about assertions
that cannot fail; this is about assertions that are *duplicates wearing
different words*.

**Two assertions no single mutation can distinguish are not two assertions.**
They are one, written twice, with twice the maintenance and none of the
coverage — and the second one makes a reviewer more confident rather than
less, which is the cost that is easy to miss.

The worked example is `creating_an_organisation_needs_the_guard_off`, which
holds two methods that each need the row-level-security guard off. It asserts
the *refused* half **once**: both would be refused by the same `WITH CHECK`
on the same table, so no mutation could redden a second copy without
reddening the first. What it asserts per method is the **control** — each
really writes the rows the guarded handle refused — because those two *are*
distinguishable: removing either method's `unguarded()` reddens one and not
the other.

> **The test for whether an assertion earns its place is whether some
> mutation reddens it and not its neighbour.** If none does, delete it and
> keep the neighbour.

This is the same reason `api::organizations::furnish` carries no
`state.skills.as_org(&resolved)`: a mutation run removing it changed nothing,
because the callees were already keyed. "Add another assert to be safe" is
the instinct both of these correct.

### Cite the thing, not its position

The ninth, and the cheapest to act on. **A line number is an instrument that
inherits your assumption about a file somebody else may be changing**, which
makes it the same failure as every other entry here in one more costume.

It happened four times in one session — `access.rs:121`, `copy.rs:69`,
`policy.rs:575`, `org-scoping.md:1611` — and the last one is the worked
example. A section was cited by coordinate for rewriting. Between the citation
being written and the file being opened, an unrelated change had inserted
**eighty-four lines** above it, so the coordinate pointed at a different
section entirely.

**It was caught by luck, and the luck was that the drift was large.** Eighty
lines announces itself: the heading at the coordinate was obviously not the
one described, so the reference was questioned. A **two-line** drift does not
announce anything. The wrong paragraph gets rewritten with complete
confidence and no signal, which is this document's whole subject.

> **Cite anchor text — a heading, a constant name, a function signature — and
> give the line number only as a hint beside it.**

`the section titled "One person, one organisation"` cannot drift. `line 1611`
can, and did. The anchor is a claim about content that a reader can verify
against what they are looking at; a coordinate is a claim about a file's
length that nothing verifies.

And the corollary for whoever receives one: **if the thing at a cited
coordinate is not what the citation described, assume the coordinate is stale
rather than that you are in the wrong place** — then say so, because the
person who wrote it is reading a version you are not.

### A detector needs a standing known-positive, not a one-off validation

The bait principle, one level up, and it is the conclusion rather than a
fourth example.

**A healthy tree and a broken detector report the same thing: nothing.** That
is not a weakness of a particular rule, it is the shape of every detector
whose findings go to zero when the code is fixed — which is every detector
worth having. The defect the join audit was written for was fixed in the
release before the audit landed, so on the day it became a gate it reported
zero, and would have gone on reporting zero through any rewrite of its rules.

Checking a detector once, by hand, against a case you know, is **not
sufficient**, because the check does not survive the next edit to the rule.
Both detectors here were validated that way and both then had their rules
changed — the bind check three times — and each change was checked against
nothing until the known positive was made part of the suite.

> **Build the case the detector must still flag, and run it on every build.**

The shape is a synthetic input with the answer written down: a catalogue the
rule must call a finding, a statement it must call short. It costs one test
and it is the only thing standing between a rule and a silent zero.

This generalises the earlier three rather than sitting beside them. "A
negative assertion needs bait" is about a test that cannot fail; this is about
a *detector* that cannot find. "A guard must not share a premise with the
thing it guards" is why the premise has to come from outside; this is where
that outside case lives.

### Where a test runs decides whether it can fail

The same lesson arrived three times in one day wearing three costumes, and
they are worth listing together because only the third is written down
anywhere:

| | |
|---|---|
| as the database **owner** | row-level security is inert — `relforcerowsecurity` is false by design, so a measurement taken as the owner says nothing about the product |
| through the **guarded** pool | the policy hides the row before the predicate can judge it, so a wrong predicate is invisible |
| in `isolation::surfaces` | policies are **off on purpose** — which is this codebase having already learned the first two |

The third is the resolution of the other two. An assertion about typed
scoping belongs where the policies are off; an assertion about the policies
belongs in `isolation::rls`; and one written in the wrong place is green
either way.

### Two implementations agreeing is not either of them being right

**A parity check answers a different question than the green tick suggests**,
and the gap between the two is invisible until somebody changes both copies
at once.

`desktop/src/ui/signin-copy.ts` and `mobile/src/ui/signin-copy.ts` are held
character for character by `signin-copy-port.test.ts`. That check is real and
it earns its place: there is no shared package between the two clients, and a
person moves between the two surfaces, so a sentence that drifts on one of
them is a product defect nothing else would catch.

What it cannot do is notice that both are wrong. `codeMaybeSent` read *If
**that address** has an account waiting, a code is on its way* on both
clients, and the demonstrative had no referent — the field it points at is a
screen behind by the time anybody reads the sentence. The two modules agreed
perfectly about a sentence that could not do its job, and a reword in both
would have shipped green.

> **A test that compares two implementations proves they agree. Something has
> to assert against the world.**

`org-copy.ts`'s header had already said so, in as many words, and said it
about itself: *"nothing anchors either to what was designed: a word changed in
both stays green while both have moved."* The codebase knew. The knowledge was
in a comment rather than in a check, so it stopped nothing — which is the
argument for this file existing at all, and the argument against this file
being the last word on anything it can instead make executable.

Which is the honest limit here. The anchor that file wanted — the approved
prototype — is a session artefact and not in the repository, so a test reading
it would pass on one machine and fail everywhere else. Where there is no
anchor, the parity check plus a sentence saying what it does **not** cover is
the whole of what is available, and writing that sentence is not a
consolation prize: it is what stops the next reader taking the tick for more
than it is.

Where there *is* an anchor, use it. The three kinds in this repository:

| anchor | example |
|---|---|
| the other side of the wire | `invite-copy-port.test.ts` reads `invitations/copy.rs`, so a client sentence that drifts from the server's is red |
| the real thing, driven | `first-signin.test.tsx` runs the real sequencer against a scripted control plane and mounts the real card at the door it returned |
| a value with a reason | `binds::the_rule_still_finds_a_short_bind` — a case whose answer was decided before the rule existed |

The middle one is what the parity check could not be. The address on the
screen is the one the request carried, so the two mutations that matter both
go red: hard-coding an address in the card instead of reading `door.email`,
and the screen saying something extra for an address the server knows. Neither
is reachable by comparing two copies of a string to each other.

### A check that cannot pass is the same mistake as a check that cannot fail

Everything above is about checks that cannot go red. This is the mirror
image, and it belongs here because the root is identical.

The first version of the check that holds both clients' *First time here? Set
up your account* to the same weight sliced a few hundred characters either
side of the line and asserted the word `underline` was not among them. It went
red on the commit that **fixed** the drift — because the comment explaining
the fix names the two things it removed.

> **A check a correct implementation cannot satisfy is the same error as one
> a broken implementation cannot fail: the check measured the wrong thing.**

Here it measured prose near the code rather than the code. It reads the class
attribute on the element now, which is the thing the claim is actually about,
and the three mutations that should break it do — slate, underlined, and the
colour dropped — while the comment is free to say whatever it needs to.

**The two failure modes are not equally dangerous, and not in the direction
you would guess.** A check that cannot fail hides until somebody asks *what
would make this red?*, which is a habit this programme now has. A check that
cannot pass announces itself on the first run, so it cannot hide at all — but
the pressure in that moment is to weaken the assertion until the suite goes
green, and a weakened assertion is how you arrive at a check that cannot fail.
**One failure mode converts into the other under time pressure, and the
conversion looks like progress.**

So the rule when a check goes red on work you believe is correct is the same
rule as when it goes green on work you have not verified: ask what the check
is measuring. If the answer is not the claim, the fix is to measure the claim
— never to measure less of the wrong thing.

## The inventory, and why it is derived rather than written

Everything above is about *a query*. This is about *the set of tables*, which
is a different question and went unasked for three slices.

`crates/ft-server/src/isolation/surfaces.rs` is the suite that proves one
organisation cannot reach another's rows, and it was also, by default, the
only statement of which tables that claim covered. It is a list of surfaces
somebody wrote a block for. Nothing made it a list of the surfaces that
*exist* — and it declared **23** tables while the schema carried **37** with
an `org_id` on them. Every isolation claim this programme had made was scoped
to about 62% of its surface, `schedules` among the missing, which this
document already recorded as unscoped end to end. No file was wrong. There
was no file whose job was the whole set.

`isolation::inventory` is that file, and it works the way the
row-level-security migration already works: **the set comes from the
catalogue, and what is written down is only the judgement on each member.**

> every table that carries `org_id` is planted in by a surface, or is named
> as an exception with the reason written beside it

`inventory::every_org_bearing_table_is_covered_or_excused` asks `pg_attribute`
rather than a list, so a table that gains an organisation in a later migration
and gets neither is a failing test on the day it lands.
`a_table_that_gains_an_organisation_is_noticed` creates one inside a test's
own schema and checks the inventory sees it — because a coverage test built on
a hand-written list passes for ever, and this programme has shipped more than
ten checks that could not fail.

### Scoped and proven are not the same thing

Most of the excused tables *do* filter on `org_id` in every statement that
touches them. What they have not got is anything that would notice if one
stopped. Flattening those two into "covered" is how a gap comes to read as a
decision, so the exceptions are typed:

| | means |
|---|---|
| `ByUniqueKey` | every read is by a key that cannot collide, and the organisation is read off the row |
| `Carried` | it is only reached from a covered table, whose assertions answer for it |
| `Elsewhere` | a cross-organisation test exists and is named |
| `Unproven` | **a gap.** Nothing asserts about it and something should |

`Unproven` is the honest answer for nine of the fourteen. It is also the
cheapest way to make the file go green, so the count has a ceiling, and
raising it takes a pull request that says which table and why.

### `users` is in this inventory now, and that is the entry to read

M3b moved it out of the org-bearing set and into `INHERITED`, reaching
`principals` in one hop — `users.id references principals(id)`, and a
principal is still filed in one organisation. Its entry is the longest in the
file on purpose: it is the only table that has ever *left* the perimeter, and
somebody reading the inventory in a year should find the argument rather than
an unexplained line.

Four tables that named `users` as their org-bearing parent moved with it and
now name `principals`: `git_identities`, `update_runs`, `update_steps` and
`user_sessions`. Three of those were already `Reached::Deployment` or
`Reached::ByOwnKey` and the parent was incidental. The fourth,
`git_identities`, carried the sentence *a person belongs to one organisation,
so the id carries it* — which stopped being true the moment `memberships`
could hold two rows, and has been replaced rather than reworded.

### The tables that carry no organisation

Twenty-nine of them, and until the inventory landed nothing had looked at
them at all. `inventory` holds them with the same catalogue-derived check, in
both directions:

- **nineteen inherit one through a foreign key.** Each is assessed on the
  question that decides what the parent's filter is actually worth: *does
  anything read it without joining the org-bearing parent?* A child whose
  every read goes through a filtered parent is held by that filter. One read
  directly by its parent's id is held only by the id being unguessable. One
  read with no key at all is held by nothing — `connectors` was that one,
  which is the defect the ticket beside this fixed.
- **ten reach none**, each with a reason: `blobs` is content-addressed and
  shared between organisations on purpose; `settings` is the operator's and is
  the deliberate twin of `org_settings`; `git_connections`,
  `telemetry_digests`, `update_checks`, `mail_settings`, `auth_policy` and
  `org_backfill_progress` are the deployment's; `organizations` is keyed by
  `id`; `_sqlx_migrations` is sqlx's.

  `auth_policy` is the newest and is the twin of `mail_settings`: the two
  halves of configuring a deployment, one singleton row each. **Plumbing is
  the operator's** — how a message is handed to a mail server — and **policy
  is the administrator's**: which ways in are permitted, and whether an
  address has to have been proven. Neither is a tenant's, because a
  deployment has one relay and one door. Nothing sensitive is on the policy
  row: names of ways, two booleans, and `updated_by` so a change has an
  author.

  `mail_settings` is the newest of them and the one worth reading as a worked
  example, because it has both halves of this question in one place. The row
  is the deployment's — one relay sends for every organisation, so an `org_id`
  on it would be a column that is always the same value — and the *password*
  is not on the row at all. That lives in `secrets`, which does carry an
  organisation and is under a policy, filed under the **installation's**
  organisation rather than the caller's. Keying it to whoever happened to be
  signed in would give two administrators two different rows behind one shared
  settings row, and the symptom is mail that works for whoever configured it
  last and silently stops for everybody else.
  `mail::where_the_secret_is_filed` carries that argument, and says plainly
  that the installation's organisation is a *stand-in* for the deployment —
  the vault seals an organisation into every secret's associated data and
  `secrets.org_id` is `not null`, so there is no slot for a secret that
  belongs to no tenant.
- and the inherited list records two shapes this document already flagged:
  `grants` references `directories(id)` and `principals(id)` separately, and
  `team_members` references `teams(id)` and `users(id)` separately, with
  nothing in the schema tying either pair to one organisation.

**No policies were added to the inherited tables.** Enumerating them and
deciding what to do about them are two decisions, and the second is worth
making with the list in front of you —
`cargo test -p ft-server --lib inventory::tests::the_inventory -- --nocapture`
prints it.

## Who may create an organisation

Everything above is about a query, a key, a name or a sweep. This is the
ticket that made any of it reachable: until slice E **nothing in the product
created a second organisation**, so `org::Home`, `Scoped`, the policies and
all 237 keyed handlers were correct by vacuity and every isolation guarantee
was proven against a hand-planted row.

`accounts::create_organization` is the path, and
`POST /api/v1/organizations` is the request. The question the ticket turned
on is who may make it, and the answer is **somebody holding a credential this
deployment's operator put in the environment**:

```
FIRETOWER_PROVISIONING_TOKEN=<32+ random characters>
```

presented as `X-Firetower-Provisioning`. **Unset is the default and means
off**, so an installation that upgrades into this release creates no
organisations for anybody until somebody who can restart the container acts.

`crates/ft-server/src/provisioning.rs` holds the argument in full. The short
version of each alternative:

| | why not |
|---|---|
| an administrator of an existing organisation | every tenant could mint tenants. There is no quota in this product and nothing in the schema to hang one on, so one customer creating a thousand organisations is a supported sequence of requests. It is also the wrong shape: on a hosted deployment the first organisation is a *customer*, which is the distinction `installation_id` was added to make |
| a setting in `settings`, off by default | right instinct, wrong storage. `settings` is a table the product writes — `api::telemetry::set_telemetry_settings` reaches `set_deployment_setting` from an organisation administrator's request — so the boundary would sit one `INSERT` away from a tenant-facing handler for ever. `auth::policy` settled the general question: *a floor folded into storage would survive a restart that removed it from the environment* |

The variable chosen is **both halves at once** — the switch and the
credential — so there is one thing to get right rather than two that can
disagree, and the off state is the absence of a value rather than a flag
somebody has to set correctly.

**It is not a way in.** It opens no session, names no person and reaches no
organisation's rows. A request carrying it can do one thing. So it is not a
`Way`, `FIRETOWER_AUTH_METHODS` says nothing about it, and `auth::require`
lists its path beside `connectors/callback`'s — authorized by a credential
rather than by a session, which is the shape that already existed.

### What an organisation is made of

The same six rows a first boot writes, in one transaction, because an
organisation missing any of them is a shape production never has:

| | |
|---|---|
| `organizations` | the row, with the name given |
| `principals` | the first administrator's identity, which every path of theirs is built from |
| `users` | the account, with a minted password and `must_change_password` |
| `memberships` | `admin`, so the one account in it can administer it |
| `teams` | the everyone team |
| `directories` + `grants` | the shared directory, open to everybody |

And three things afterwards, best effort and outside the transaction, because
a boot sweep already does them for every organisation and a failure is a
shelf that fills at the next restart: the built-in skills
(`skills::seed_builtins_for`), those skills turned on for the one person in
it, and the default marketplace (`marketplace::ensure_default_for`).

**`installation` is not touched.** That row is which organisation *this
Firetower* is — `/bootstrap`'s `serverId`, and what every component's
`org::Home` resolves — so a second organisation moving it would repoint the
whole deployment at a tenant that had just been created.

**And the gate is the mirror image of `create_first_admin`'s.** That one
refuses once anybody exists; this refuses *until* the `installation` row
does. Leaving it out looks harmless and is the sharpest failure in the
ticket: on an unclaimed deployment it would write a user, `deployment_claimed`
would answer `true` for ever, `ensure_admin` would never create the first
administrator, and `installation` would never be written at all — a control
plane that comes up unable to resolve an organisation for anything, with no
error at the moment the damage was done.

### One person, many organisations — and why one refusal survived it

**This section asserted the opposite until the principal-per-membership slice
landed, and it is the acute case of the thing this document is otherwise
about.** It read *"One person, one organisation"*, and a reader scanning
headings would have taken the wrong conclusion without reading a word of the
body. Everything below the rule is what it used to say and what replaced it,
kept rather than deleted for the reason the converted tests are: a claim with
its own history attached is worth more than a claim.

> **It said:** the first administrator of a new organisation is a new person,
> and that is a constraint rather than a choice. A person holds exactly one
> `principals` row; giving them one per organisation is a primary-key change
> on a table sixteen others reference, **and it is its own ticket**. So an
> address that already has an account anywhere on the installation is refused
> — `provisioning::copy::ADDRESS_IS_TAKEN` — which is the same limitation
> `invitations::copy::FILED_SOMEWHERE_ELSE` refuses from the other direction.
> The two agree by construction.

**That ticket shipped.** `20261215120000_a_principal_is_a_membership.sql` gave
`principals` a `user_id` and a partial unique index on `(user_id, org_id)`, so
a person holds **one principal per organisation**; the release after it moved
every read onto the pair. The primary-key change the paragraph above was
deferring never happened — the id stayed, a second column was added beside it,
and every existing row kept `user_id = id`. `docs/a-principal-per-membership.md`
is the design.

So, point by point:

| the old claim | what is true now |
|---|---|
| a person holds exactly one `principals` row | one per `(person, organisation)` |
| invitations refuse an address filed elsewhere | **the refusal is gone.** `api::invitations::invite` lifted it, and `invitations::copy::FILED_SOMEWHERE_ELSE` was **deleted** with the branch that said it |
| the two refusals agree by construction | there is one refusal left, and it rests on something else entirely |

**The surviving refusal is `provisioning::copy::ADDRESS_IS_TAKEN`, and its
reason is not the one above.** It is not about what a person may be. It is
about what `POST /api/v1/organizations` *does*: that endpoint **mints** an
administrator — it creates an account and returns a temporary password said
once — so an address that already has an account has no account to mint and
no password to say. The refusal would survive the removal of every constraint
named in this section, because it is a fact about the endpoint.

**Which is exactly why there is a second endpoint.**
`POST /api/v1/organizations/for-existing-account` adopts an account that
already exists and answers with no password — a separate response type rather
than a nullable field, for `.github/scripts/additive-only.mjs`'s reason.
`ADDRESS_IS_TAKEN` names it, so the pair is exhaustive: one address with no
account goes to the first door, one with an account goes to the second, and
each refusal points at the other.

**What has not changed** is `users_by_email` being unique across the
installation, which `docs/global-uniques.md` records and which this section
used to lean on for a different conclusion. It is still true and still
case-folded. It is now what makes an *address* a usable way to identify the
person being adopted, rather than what makes adoption impossible.

**An address is required**, where `create_first_admin`'s is not. The reason is
in `auth::policy::SignIn::would_not_prove`, which rests on
`create_first_admin` being *the only path in the product that can produce an
addressless account*. An organisation whose administrator had no address
would make that written claim false and would be an organisation nobody can
sign in to on a deployment configured for `password+code`.

**An address is required**, where `create_first_admin`'s is not. The reason is
in `auth::policy::SignIn::would_not_prove`, which rests on
`create_first_admin` being *the only path in the product that can produce an
addressless account*. An organisation whose administrator had no address
would make that written claim false and would be an organisation nobody can
sign in to on a deployment configured for `password+code`.

### What this made reachable, which is the point of it

Three defects existed in shipped code and none of them could fire while an
installation held one organisation. All three were found by writing the
creation path and trying to use it.

1. **`accounts::user_row_by_id`** reads a person's row and joins `principals`
   for their slug. `users` left the perimeter in M3b; `principals` did not.
   Running through the installation-keyed handle, the handle's organisation
   decided whether somebody's own identity row was visible — so a new
   organisation's administrator was refused at the door, refused on every
   request once signed in, and read as an ordinary `member` rather than an
   administrator. It is the fourth shape now: a question about a person,
   filtered by the id their session or their password proved, with the role's
   organisation bound into `role_in`'s subquery.

   **Keying the handle to the request's organisation instead is wrong in the
   other direction** and is worth knowing, because it looks right: it refuses
   the person acting in an organisation their *identity* is not filed in, who
   is precisely the person `/auth/me` and `/auth/logout` exist for. Both
   mutations are held by a test.

2. **`skills::seed_builtins`** looked every organisation up and then wrote
   through `self.pool`, which resolves the installation's — the shape this
   document names as *binding the id into the `WHERE` and reaching for
   `self.pool`*. A second organisation's shelf stayed empty, with the first
   refusal swallowed by a `warn` at boot and the rest of the sweep abandoned.
   `offer_builtins_once` had the same shape one method along.

3. **`/api/v1/setup`'s `organization`** was the installation's, and the
   clients draw *"&lt;name&gt; is set up"* from it — so the first screen a
   second organisation's administrator ever saw carried the *first*
   organisation's name. It is the request's organisation now.
   `needs_organization` stays the installation's, because naming *it* is what
   finishing the first boot's wizard means and a created organisation is named
   when it is made.

### What a second organisation can and cannot do

**"Isolated" and "usable" are different claims and this programme has
conflated them before**, so they are written out separately.

A second organisation created through the supported path is **isolated** —
`isolation/` proves it over every table carrying `org_id`, now against an
organisation that arrived the way production makes one. It is **not yet usable
for agent work**, and the list below is shorter than it was: the credential
store has moved from the second table to the first.

**What works**

- signing in, and every request on the session (slice E fixed the three
  statements that refused them);
- the organisation's own name, people, teams, directories, grants, projects
  and settings;
- the built-in skills and the Firetower marketplace, on the shelf from the
  moment it is created;
- inviting somebody, **any** address — the *subject to* clause that used to
  qualify this bullet ("only an address nobody on the installation has") went
  when `api::invitations::invite`'s refusal did. A person holds a principal
  per organisation, and `invitations::seat` mints one beside the membership;
- **the credential store.** A git token, an agent credential, a tracker key,
  a connector authorization and an SSH identity can all be stored and read
  back, because `Vault` opens each statement from the organisation on the
  `Key`. See below;
- **the organisation switcher**, as of the principal-per-membership slice: a
  person can be a member of several organisations, each with its own identity,
  root, people list and role, and a session moves between them.
  `invitations::tests::an_organisation_you_can_use` walks all four supported
  steps — invited, proven, switched, acting;
- **being made the administrator of a new organisation without a new
  account**, through `POST /api/v1/organizations/for-existing-account`;
- isolation from every other organisation, in both layers.

**What does not**

| | |
|---|---|
| ~~background work on its sessions~~ | **this moved to "what works", in three steps, and the row is struck through rather than deleted for the switcher's reason one line down.** It said `delegate`, `schedules::launch` and `schedules::settle` resolve `installation_org()` from the process's state, and each was fixed by the defect it caused. `delegate::acting_for` resolves from the machine the call arrived on (`org::of_host`); the schedule tick and both settle phases resolve from the schedule's own row (`org::of_schedule_row`) and move the state onto it. What is left **of this row's three** is the upgrade run, which has no tenant to be wrong about. The sentence stops there deliberately: the row below is still open, and after the signed-hostname door landed it is open in a narrower way than it reads — the *rows* a verified name reaches are resolved per organisation now (`org::of_artifact`, `org::of_session`), and what is still the installation's is the **key that signs the name**. See the section above, which that work had to correct for the same reason this row is being corrected here |
| preview hostnames | `preview::Names` derives one key at start-up, for the installation's organisation. `AppState::acting_in` has carried that note since M3 and slice E deliberately did not move it: changing the derivation invalidates every hostname in flight |
| ~~the organisation switcher~~ | **this moved to "what works".** It drew nothing while one person was in one organisation; `desktop/src/ui/orgs.tsx` hides it below two, and a person can now be in several. Left in the table struck through rather than deleted, because a reader who remembers this limitation should find out it is gone rather than find the row missing |

**It fails closed**, and that is the difference between *wait for the next
ticket* and *do not turn this on*: every one of those is a refused write or
an empty read with an error, not a row filed in the wrong organisation and
not a cross-tenant read.

### The boundary the vault ticket needed, and what it cost

**Landed.** `Vault` opens each statement from a handle keyed to the
organisation it already has in hand — `Vault::keyed`, which is
`self.pool.as_org(org)` and nothing more. Of the thirteen statements in
`vault.rs` that reached `self.pool`:

| | the organisation | what happened |
|---|---|---|
| `put`, `hand_over`, `open`, `holds`, `forget`, `record` | on the `Key<'_>` — `key.org` | keyed from it |
| `forget_all`, `names_for`, `owner_for`, `names_in`, `access` | an `&Org` parameter | the same |
| `names`, `verify` | **none, and correctly** | `Pool::unguarded()`, with a reason each, and an entry on `DELIBERATELY_UNGUARDED` |

**The boundary was enumerated by scope rather than by call site, and it held
when it was checked.** `mail::secret_key` is the only caller that must stay on
the installation's organisation, and it needs no special case because it names
that organisation *on the key* — `where_the_secret_is_filed` is
`org::of_installation`, and keying from the key is therefore right for mail
too. `GIT`, `AGENT`, `TRACKER` and `CONNECTOR` are per person per
organisation; `CONNECTOR_CLIENT`'s *owned by the installation* is about its
empty **owner** column and both call sites pass the caller's organisation —
the write from `acting_in`, the callback from what `connector_pending.org_id`
wrote down; `firetower/ssh-identity` is a tenant's and `sshkey`'s own
documentation says why. One rule, applied consistently, which is what turns
`AppState::acting_in`'s sentence — *the vault's organisation is on the key,
not on the handle* — from a convention into something the database enforces.

#### What the enumeration missed, which is the part worth reading

**Counting the statements that reach `self.pool` was the right question and an
incomplete one.** Keying a *transaction* changes what every statement inside
it sees, including the ones that never mentioned `self.pool`:

> `Vault::append` writes the audit log, inside the transaction `put`,
> `forget`, `hand_over` and `record` open. The statement it took the previous
> digest from — `SELECT digest FROM secret_access ORDER BY id DESC LIMIT 1` —
> had **no organisation in it at all**, and a comment above it saying that was
> deliberate: the chain was one chain across the installation, so taking the
> previous digest from one organisation's entries alone would build a chain
> `verify` could not walk. Both halves of that were true. The moment the
> transaction was keyed to `key.org`, the `org_isolation` policy on
> `secret_access` started answering that statement per organisation anyway —
> and `verify`, now `unguarded`, still walked every row as one chain.

Measured rather than argued: with one organisation's entry, then another's,
then the first's again, `verify` answered `Broken { at: 2 }`. `GET
/api/v1/secrets` fills `VaultView::intact` from that, so every administrator
on every two-organisation installation would have been told the audit log of
their credential store had been tampered with — permanently, and correctly as
far as the code could tell.

**The resolution is that the chain is per organisation and both ends say so.**
`append` carries an explicit `WHERE org_id = $1` — which is not what changed
the answer but what makes the answer visible on the line, the whole thesis of
this document — and `verify` keeps one running digest per organisation. It
still reads every row in `id` order, so `Broken` is still the first entry in
the installation that does not follow from the one before it in its own chain.
**On one organisation it is the same walk it always was**, down to the reported
id, because every row carries the same `org_id` and the map holds one key.
That is the owner's standing standard, and
`the_chain_an_installation_already_has_verifies_unchanged` plants a chain
before `vault_per_org` runs and holds both the verdict and the id.

The general form, which is the third time this document has had to write one:
**a written reason for an unfiltered statement is only half of it, and the
other half is the handle.** `api::connectors::claim_pending` is the same
lesson from the other direction — a statement with no organisation in it that
was nonetheless held to one, by the pool key, with its own comment treating
the absence of a filter as the end of the matter.

#### Two corrections to what was written here

- **`vault::names` has no callers.** Its doc comment claimed "re-sealing every
  secret when the root key rotates, and the start-up sweep"; there is no
  re-sealing pass and no start-up sweep over the vault anywhere in the crate,
  and `grep -rn '\.names()'` over `crates/` answers nothing. It is the third
  wrong sentence about that one method — B3 found it claiming it was "never
  reachable from a request" while two handlers called it, and this is the same
  sentence failing the other way once they stopped. It keeps its opt-out and
  its entry, with the truth written on it, and
  `the_deployment_wide_listing_sees_every_organisation` is now the only thing
  exercising it. **An opt-out from the default with no caller behind it guards
  nothing**, and taking a `pub` method out of the credential store is a
  decision for its own ticket.
- **`vault::verify` is reached from a request.** Its doc said it was
  "something you run, not something a page calls"; `GET /api/v1/secrets` has
  called it for as long as that handler has existed. Nothing of a secret
  leaves it — a boolean and an entry id — so it is a cost question rather than
  a disclosure one, but the sentence was wrong and is now right.

#### The test that proved it, and the one that was deleted

`api::organizations::tests::a_second_organisation_cannot_hold_a_credential_yet`
held the limitation and failed the day it was fixed, exactly as it was written
to. It is replaced by
`a_second_organisation_can_hold_a_credential`, which stores a credential in an
organisation created through the supported path **and reads it back** — the
half a refused-write assertion could never reach — with the installation's own
organisation succeeding beside it as the control and a cross-organisation row
count proving they are two rows and not one.

The isolation property is
`isolation::rls::a_credential_next_door_is_not_reachable_on_the_default_path`:
`SELECT org_id FROM secrets`, no filter, on the default handle, as
`firetower_tenant`, with both secrets planted by `Vault::put` rather than by a
hand-rolled insert — which is itself something this ticket made possible. It
is the only assertion about the vault in this programme that would fail with
the policies dropped, and it carries its own policy-off control to prove that.

`vault.rs`'s own test fixture stopped reaching for `db.pool().unguarded()`,
which is the cheapest proof the change landed: all twenty-nine tests in that
module now run through a keyed handle under the real policy, with no
`installation` row to resolve, and putting `self.pool` back into any one of
the eleven statements fails the test that exercises it.

`tools/mutation/vault_keying.py` is the eleven-arm harness over all of it:
eleven caught, none missed, none inconclusive. It has no arm for `append`'s
`WHERE org_id = $1`, deliberately and with the reason written in its header —
removing that clause is a mutation nothing can catch, because the policy
already holds the statement, and the two are kept as genuinely different
layers rather than one being removed.

### The fixture, which is worth more than the endpoint

`isolation::World::next_door` planted its second organisation with a raw
`INSERT INTO organizations` **because there was no other way**, and the
module documentation said so for three slices. It calls
`accounts::create_organization` now — the same method the endpoint calls — so
the whole suite is a test of the product rather than a test of SQL: anything
a later ticket adds to what an organisation *is* arrives in the fixture
without anybody remembering to copy it, and anything it forgets shows up as
an organisation these tests cannot stand up.

`isolation::resolution::Standing` and `api::execution_tests::in_two_organisations`
moved the same way. Both keep **one** raw insert, and it is the same one: a
second `memberships` row for a person who already has a principal elsewhere.
That is the state this release deliberately refuses to create, and both
fixtures need it because they are about a session *moving*. It is written on
the line in each, as the ticket after this one rather than as an omission.

Three fixtures still plant an organisation by hand and each has a reason that
is not laziness:

| | why |
|---|---|
| `isolation::rls::an_installation_with_a_neighbour` | it writes the `installation` row itself, so that it can name the installation's organisation something awkward — `an_organisation_called_unknown_is_an_organisation`. The supported path requires that row to be there already. It is also what `a_credential_next_door_is_not_reachable_on_the_default_path` is built on, for the reason that test gives |
| `accounts::tests::an_organisation_with_nobody_in_it` | an organisation with no members, which the supported path cannot produce and which those tests are about |
| `accounts::tests::a_second_organisation_with` and the component fixtures in `invitations`, `skills`, `connectors`, `backfill` | they name their organisation with a greppable literal and are about one component's queries. Converting them is mechanical and changes no claim |

## One code path

There is no single-tenant fast path, and there will not be one. Every
installation — including every self-hoster who will never have a second
organisation — goes through this. A fast path would hide bugs in the path
tenants depend on, and double the test surface for ever.

The practical consequence is pleasant: with one organisation, filtering by it
changes nothing. Every existing install has exactly one, so every query that
gains a filter is behaviourally identical for every current user. It lands, it
ships, nobody notices.
