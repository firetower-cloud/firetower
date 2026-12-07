# Offboarding somebody

**Status: scoped, not built.** This is the design to build against.

Removing a person is the one destructive action in Firetower that cannot be
undone and cannot be partially done. Today it is a single `DELETE` behind a
warning written in the abstract — *their workspaces go too, and their
credentials* — true of anybody, silent about this person. What follows replaces
that with: see what is theirs, decide about each of it, and have all of it
happen or none of it.

## The rule it rests on

> **What is filed at `u/<them>/…` is theirs, and nobody else can ever be given
> it — including an administrator.**

Removing the account destroys what is there, and that is unavoidable: the
account is going either way. What is *not* allowed is passing it on. Handing
somebody's private work to a third party is the one outcome its owner never
agreed to, and "they left" does not make it agreed. The only way out of a
personal root is the owner moving it themselves, before they go.

Enforced in `may_share`, which is the one definition of who may move a thing —
the administrator bypass there now applies to directories and not to somebody
else's root — and mirrored in `mayMove` on both clients so the control is never
drawn.

It does not depend on the kind. A workspace, a machine, a subscription and a
secret are all equally theirs, and the earlier draft that let an administrator
hand over "a thing" but not "an identity" needed a judgement per scope that
nobody should have to make twice.

The cost, stated plainly: **work left in a personal root dies with the person.**
`u/kevin/ledger_rounding` is destroyed when kevin goes, and the only way to keep
it is kevin filing it into a directory first. That is the price of the rule and
it is worth it, but it means "file your work somewhere shared" has to be
something people are told rather than something they discover.

## What is decided

One thing, and it is not about property.

### Directories where they were the last administrator

A directory is the organisation's, so this is a job to hand on rather than a
possession to take. The screen offers a successor for each; leaving it empty is
allowed, because `may_administer` returns early for an organisation
administrator and so a directory is never unreachable.

### Everything at their own root

Listed, counted, and not decided — because there is only one thing it can do.
Each row says what going actually means for *that* kind: a workspace, a
subscription or a secret is deleted, and so is a machine. Machines used to be
swept into `Shared` on the grounds that compute is real; that is an unconsented
transfer and it is gone. The server itself is untouched — the row is what
disappears, and whoever wants it back adds it again.

## What happens with no decision

Their grants, their team memberships and every exception naming them are
revoked. Those need no choice — they are access, not property, and access to
somebody who no longer exists is a row that resolves to nothing. `principals`
keeps their slug and name forever so that nothing can ever reuse it.

## The shape

```
GET  /api/v1/users/{id}/reach        — already built; needs two fields added
POST /api/v1/users/{id}/offboard     — new
```

`reach` grows:

| field | why |
|---|---|
| `administers: [{ directory, alone: bool }]` | bucket 2, and `alone` is what blocks |
| `created: [Filed]` | bucket 3, shown and not decided |

`offboard` takes the decisions and does the work:

```jsonc
{
  "hand_over": [ { "kind": "workspace", "id": "…", "to": "u/bob" } ],
  "delete":    [ { "kind": "secret",    "id": "git/github/u_…" } ],
  "administrators": [ { "directory": "d_…", "person": "u_…" } ],
  "then": "disable" | "remove"
}
```

Every item in `reach().owns` must appear in exactly one of `hand_over` or
`delete`. The server checks that and refuses the lot otherwise — a
half-specified offboarding is the thing this exists to prevent. `administrators`
is optional, because a directory left without one is recoverable by an
organisation administrator.

## One transaction, which is the real work

`Access::transfer` and `Vault::hand_over` each open their own
(`self.pool.begin()`), so twelve transfers are twelve transactions and a failure
on the seventh leaves five done. Both have to take an existing
`&mut Transaction` instead, along with `delete_user`, and offboarding opens one
and threads it through everything.

That refactor is most of the cost of this feature. It is also worth having on
its own: the same gap means a transfer that fails half way through an
agent account — row moved, credential not re-sealed — is possible today.

Re-sealing is CPU work inside the transaction. For the sizes involved
(tens of rows, not thousands) that is fine, and correctness is worth more here
than lock duration.

## Order

**Disable before remove.** Somebody who can still sign in can make more while
you are deciding about what they have. `disabled` already exists and already
stops a sign-in; offboarding requires it first.

## Where it lives

The app's Organisation panes (`desktop/src/ui/config/Offboard.tsx`), by
`docs/which-surface.md`: who exists is the organisation's. It is the
user-centric view of permissions — *ana → what she reaches, what is hers* —
which is the mirror of the resource-centric view on everybody's own side of
the app, *this workspace → who reaches it*. Both touch access; neither
duplicates the other.

## What this does not do

**No undo.** A handover is a real transfer and a deletion is real. The
protection is that nothing happens until every row has an answer, and then it
all happens at once.

**No scheduling.** No "remove in 30 days". Disable does that job already, and a
queue of pending deletions is a second source of truth about who exists.

## And what a second organisation does to all of it

**Everything above assumes removing somebody from *the* organisation is the
same act as removing their account.** That was true for as long as a person
belonged to one. M4 ends it: an invitation makes a membership, and somebody
can now hold two.

**Slice E is where that stops being hypothetical.** Until it, there was one
organisation on every installation, so an invitation had nowhere to invite
anybody *from* and the two acts below could not come apart in practice.
`POST /api/v1/organizations` creates a second organisation, and from that
moment an installation can hold somebody whose work is in one organisation
and an administrator of another who can reach `DELETE /api/v1/users/{id}`.

**That day has come, and this paragraph used to say it had not.** It read:
*a person holds exactly one `principals` row, so slice E makes the first
administrator of a new organisation a new person and invitations refuse an
address filed elsewhere. Nobody is in two organisations, so the cascade below
cannot cross one.* Both halves are now false —
`20261215120000_a_principal_is_a_membership.sql` gave a person a principal
per organisation, the invitation refusal lifted, and
`POST /api/v1/organizations/for-existing-account` makes an existing person
the administrator of a new organisation directly.

**What stands between the cascade and a cross-organisation deletion is the
count, not the constraint.** `accounts::delete_user_in` refuses to remove an
account belonging to more than one organisation, and it was written for
exactly this moment —
`invitations::tests::an_account_in_two_organisations_cannot_be_removed` is
the assertion, with a person in one organisation as its control so a build
that refuses everybody fails too. That refusal is now load-bearing rather
than belt-and-braces: it is the only thing stopping an administrator of one
organisation destroying somebody's work in another.

So the gap below is unchanged in shape and sharper in consequence: there is
still no way to *leave* one organisation, and the way to remove an account
now refuses whenever leaving is what was meant. **A person in two
organisations cannot be removed from either**, which is a closed door rather
than a wrong answer, and it is the next ticket's subject.

So there are two acts where this document describes one, and only the second
exists:

| | what it means | what there is |
|---|---|---|
| **leaving one organisation** | the membership goes; the account, and every other organisation they are in, does not | **nothing** |
| **removing the account** | the person is gone from this installation | `DELETE /api/v1/users/{id}` and the offboarding flow above |

**The gap is not symmetric, and the sharp end is the second act and not the
first.** A membership that cannot be taken away is half a feature. A removal
that takes away *more than the organisation asking for it* is worse than
half: `DELETE FROM users` cascades to sixteen tables — `memberships`,
`sessions`, `agent_accounts`, `artifacts`, `schedules`, `team_members`,
`repos` and the rest — and **none of those cascades is filtered by
organisation, because a foreign key cannot be.** An administrator of one
organisation removing somebody who is also in another destroys that person's
work in the other one, silently, from a screen that says nothing about it.

The sixteen were read off `pg_constraint` rather than counted by eye, which
is the method `migrations/README.md` asks for and the third thing this
programme has found that way.

`accounts::delete_user_in` checks that the person is a member of the asking
organisation, and that check is doing its job — it stops a stranger's id
being enough. What it cannot do is narrow the delete, because the delete is
of the row the other organisation's rows hang off.

**M4 refuses it rather than fixing it**, which is the smallest honest answer:
`delete_user_in` counts the person's memberships and refuses when there is
more than one. It changes nothing on any installation that exists, because
nobody on one is in two organisations. It leaves somebody in two
organisations removable from neither, which is the half-feature stated out
loud rather than a quiet data loss.

### Switching somebody off is the same reach, and is not the way round it

**`users.disabled` is a column on `users`, so it is the account's and not the
membership's.** Switching somebody off in one organisation signs them out of
every organisation they are in and keeps them out. It is reversible where a
delete is not, so it is a smaller harm — but it is the same cross-organisation
reach, through the control an administrator would try next.

So the refusal above deliberately **does not recommend it**. A message that
said *switch them off instead* would be sending somebody to lock a person out
of a different company's Firetower, which is a worse surprise than being told
no.

Narrowing it belongs with the ticket below. It is a smaller question than the
delete — a disabled membership is a column on `memberships`, nothing cascades
— but it is the same product decision about what an existing control means.

### What the real ticket should do, which is smaller than it looks

**Removing somebody from an organisation is deleting their `memberships` row,
not their `users` row.** Two facts make that cheaper than the rest of this
document, and both were read off the catalogue rather than assumed:

- **nothing in the product deletes a membership today.** The only
  `DELETE FROM memberships` statements in the crate are in tests;
- **a membership cascades to nothing.** No foreign key anywhere references
  `memberships`, so removing one takes away their access here and touches
  nothing of theirs anywhere.

And the half that usually costs the most is already designed and already
tested: **what happens to a session afterwards.** A session whose
`current_org_id` names an organisation the person has left resolves to no
`Org` and is refused at `api::access::acting_in`, with `/auth/me` and the
switcher as the way out — `docs/org-scoping.md` argues it as state 2, and
`isolation::resolution` already deletes a membership to prove it.

What is left is the part that is a **product decision and not a patch**, which
is why M4 did not do it:

- **what the existing control means.** `DELETE /api/v1/users/{id}` is the
  *Remove* button on People and has always meant "this person is gone".
  Pointing it at a membership changes what a button has always done. The two
  acts probably want two controls, and which one is the dangerous one wants
  saying on the screen;
- **what happens to their work here.** Everything above — their root, the
  directories they were the last administrator of, their machines and secrets
  — has to be asked again, of one organisation, for somebody whose account
  continues to exist. "Destroy it" is not obviously right when the person is
  not going;
- **their principal.** `principals.id` is the primary key and a person has
  exactly one row, in one organisation. Somebody invited into a second
  organisation has no principal there, so no personal root, no slug and no
  `filed_where` match — which means today they are a member who can see
  nothing. That is the seam `20261208120000_memberships.sql` named for M4 and
  the one piece of it M4 could not close: a second principal per person is a
  change to the primary key of a table sixteen others reference, not a branch
  in a handler. Until it is closed, "what happens to their work here" has no
  work to be about, because there is none;
- **the last administrator.** Already per organisation
  (`accounts::active_admins`), and already the right question.
