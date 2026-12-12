# The first sign-in, and the one case where a code may come first

Written for somebody trying to break it.

An invited account used to be created with a password the server minted and
the administrator read out. This replaces that: the account is created with
**no password at all**, and the person types their address, reads a code out
of their own mailbox, and chooses their own password. No credential passes
through a third person at any point.

The way in is `code+password` — `auth::policy::Way::CodeThenPassword`, steps
`[Step::Code, Step::SetPassword]`.

## The rule it breaks, and the exception

`auth::policy::Step::Code` used to say, in as many words:

> Never the first step of anything. *No link and no code ever signs anybody
> in on its own* — signing in is a password and then a code, or Google — so
> there is no `Way` whose first step is this one.

That is now false, and the doc comment says so rather than having been edited
into agreement. The exception is narrow and the reasoning is the whole
ticket:

**The rule is about downgrades, not about codes.** A code that signs somebody
in on its own turns mailbox access into account access, which is weaker than
the password it skipped. An account that has **never had a password** has
nothing to skip. There is no weaker credential being stood in front of, and
the way does not end in a session — it ends in the person choosing the
password that was missing, which leaves the account stronger than it was.

## What keeps it narrow

Four things, and only the first is a line of Rust anybody could forget.

| | |
|---|---|
| the `Way` | `Way::only_without_a_password` is read off the steps, so a way whose first step is a code can never be counted as one an account with a password may walk |
| the account | `users.has_had_a_password` is `true` from the moment any `password_hash` is written, **by a database trigger**, and the same trigger refuses it back to `false` |
| the statement | `accounts::set_first_password` carries `WHERE NOT has_had_a_password`, so two people walking at once resolve in the database rather than in a read-then-write window |
| the upgrade | the column is `not null default true`, so every account that already exists reads as *has had one* with no backfill to forget |

### Why a boolean and not a nullable `*_at`

Everything else in this schema that records whether something happened is a
nullable timestamp — `email_proven_at`, `accepted_at`, `revoked_at` — and
`20261214120000_invitations.sql` argues for that shape at length. This column
goes the other way on purpose.

The first draft was `password_set_at timestamptz`. **Its default was the open
direction**: null means *never had a password*, which means *this door is
open*, so a row that reaches the table without the column being thought about
— a backfill somebody forgets, an `INSERT` written against an older mental
model, a restore from a dump taken mid-upgrade — is a row somebody can walk
into. The entire risk sat on a value nobody set.

`boolean not null default true` removes the failure mode rather than
defending it. There is no null state, the default is *has had a password*,
and every way of omitting the column lands on the door being **shut**. Being
wrong that way round costs somebody a sign-in and a support request; being
wrong the other way round is account takeover for everybody who can read a
mailbox.

It also costs nothing to apply: `ADD COLUMN ... NOT NULL DEFAULT` with a
non-volatile default is catalogue-only on PostgreSQL 11 and later, so the
whole migration is **63–97 ms at a million accounts**. The timestamp draft
needed `UPDATE users SET password_set_at = created_at`, which rewrites every
row and measured **15.9 s** at the same size. Both figures are in
`20261217120000_a_password_once_set_is_never_unset.sql`.

What it gives up is *when*. Nothing reads that.

## The three endpoints

```
POST /api/v1/auth/first-signin           { email }            → { expiresInSeconds }
POST /api/v1/auth/first-signin/answer    { email, code }      → { setup, expiresInSeconds }
POST /api/v1/auth/first-signin/password  { setup, password }  → SignedIn
```

All three are holes in the gate, for `POST /auth/login`'s reason: signing in
cannot require being signed in. Forgetting one of them is **fail-closed** —
nobody can set up an account — which is why the list is read rather than
counted.

**No session opens until a password has been chosen.** Answering the code
earns a handle and nothing else, so there is no half-walked state in which an
account with no password has a live session.

### The code is `challenge.rs`'s code

Eight digits, five wrong guesses, five codes per fifteen-minute window, ten
minutes to live, consumed on success, and the counters are the **account's**
rather than the attempt's — so asking for another code does not buy another
five guesses. None of those numbers is chosen here; `challenge::answer_as` is
a second way into the same store and the same `answer_held`.

### No handle at the first step, and that is deliberate

`password+code` hands back a challenge id because the password step has
already happened and the id is what proves it did. Here there is nothing
before the code, so a handle would be minted for whoever typed an address —
which is whoever is guessing — and would protect nothing while giving the
response something account-shaped to vary on.

## The enumeration surface

`POST /auth/first-signin` is unauthenticated and keyed by an email address,
so it is an oracle by construction unless the answer is uniform. It is:

* **the first step answers 200 with one body** for an address with an invited
  account, an address whose account has a password, and an address this
  Firetower has never heard of. Including when the account is over its
  five-codes-per-window allowance, and including when the relay refuses;
* **the second step collapses all four of `challenge::Refused`** into
  `NOT_THE_FIRST_CODE`. A wrong code against a live challenge and a code
  against an address with no account are the same sentence.

`api::auth::tests::the_first_step_says_the_same_thing_about_every_address`
drives all four corners of that square, with a control asserting that exactly
one message went and it went to the one address that has an account waiting.

### The residual, stated rather than discovered

**Timing.** The eligible path does a relay handshake and a send; the
ineligible path returns after one indexed read. That difference is
measurable across a network by somebody who already knows the address they
are asking about. It is not closed here, and the two ways of closing it both
cost something: sending in a spawned task makes the failure invisible to
everything including tests, and sleeping to a fixed budget makes the endpoint
a denial-of-service lever against its own relay.

**Onboarding for one address can be delayed by anybody who knows it.** The
code budget is `challenge.rs`'s and is keyed on the **account**, which is
right when the caller has proved a password — they are spending their own
allowance — and wrong when the caller is anonymous, because then one person
spends another's. Five sends and five guesses inside a window is enough to
kill a live code and stop a new one being issued, for up to fifteen minutes,
repeatably. It cannot be used to get *in*; it delays, and a patient attacker
could push an administrator into resetting a password by hand, which is the
hand-over this feature removes.

**Not fixed here, and the number is not the fix.** The counters are shared
with `password+code`, so changing them changes the existing door; and the
right change is the *key* rather than the value — a budget in front of the
first-sign-in path keyed on the caller's source address, as `auth::require`
already resolves it, so one caller cannot spend an account's allowance. That
needs the address plumbed through, a store of its own, and a decision about
trusted proxies, which is its own ticket. Done hastily behind a reverse proxy
it counts every user as one caller and denies everybody, which is a worse
failure than the one it fixes. The guess counter has to stay per account
whatever happens, or brute force becomes cheap per source address.

**The plumbing exists now, and the budget that uses it is somewhere else.**
`auth::Caller` is the address, read off the connection the way
`auth::require` reads it, with one rule for a request that arrived without
connection information. `auth::signups` is the first store keyed on it, and
it sits in front of `POST /auth/signup` rather than here — because a budget
on *this* path is reached by every invited person on every installation, and
an office of six completing their accounts inside a window would start being
refused by a change made for a door they cannot see. Signup is the path
where the caller has no account and no invitation, so a budget there costs
nobody who was invited anything.

**And now a second budget is here as well, but only where signup is on.**
`auth::signups` bounds the rate accounts are manufactured; it does not bound
the **stock**, and a password-less account stays a five-codes-per-window
faucet at this endpoint for as long as it has no password. A day of signing
up at the permitted rate is roughly 480 of them, harvestable from one address
in one window through a door that counted nothing. `auth::first_signins`
closes that: a hundred and fifty codes per source address per window,
answered as `TooManyFirstCodes`.

**It is consulted only where `billing.is_on()`**, which is what makes it
affordable on a door every installation uses. The paragraph above was right
that an office completing their accounts must not be refused by a change made
for a door they cannot see — so on an installation that has not set
`FIRETOWER_BILLING_URL`, the budget is not reached at all and this path is
byte-for-byte what it was.
`api::auth::tests::a_deployment_that_invites_rather_than_sells_spends_nobodys_allowance`
is what holds that. On a deployment that *does* sign people up, the bound is
set from the onboarding it has to serve rather than from an office: a company
buying twenty seats, inviting everybody, and the whole team accepting the
same afternoon from one office network.

**The paragraph above still stands, and the new budget does not touch it.**
The *account's* allowance is still `challenge.rs`'s and still keyed on the
account, so one anonymous caller can still burn another's five sends and five
guesses and delay their onboarding for a window. Nothing here changes that:
on a self-hosted installation the new budget is inert, and on a cloud one it
is a hundred and fifty, thirty times what exhausting a single account costs.
Closing *that* is still its own ticket, with the reverse-proxy decision still
in it.


**A broken relay is silent to the person at the door.** The way is gated on
`mail::available` — configured *and* proved — so reaching this means the
relay stopped working since it was last proved. The person is told a code is
on its way and never gets one; the failure is in the log at `error` with the
relay's own answer. Saying `COULD_NOT_SEND` instead would be an oracle
wearing a helpful sentence, because it is only ever reachable for an address
that *does* have an account waiting.

## What this does not change, and the decisions behind that

**`POST /api/v1/users` still mints a password and hands it over.** That is
what it is for: it is the answer on a deployment that cannot send email at
all, and relaying the credential is its whole purpose. The consequence is
that the code-first door is shut, for ever, for anybody added that way —
which is correct, and is driven in
`accounts::tests::adding_somebody_directly_hands_over_a_password_and_shuts_the_door`
rather than left as something nobody noticed.

**`POST /api/v1/users/{id}/password` still resets a password**, and is the
documented rescue when a relay is not delivering: it writes a hash, which
shuts the code-first door for that account. An administrator takes that
decision once and cannot take it by accident.

**`Invited.password` is still a field on the response** — always absent.
Removing it would be a response narrowing, which `additive-only.mjs` refuses,
and both clients were already written to open their credential hand-over
panel on a password being *present* rather than on the outcome being named
`accountCreated`. So the panel stops appearing with nothing redrawn.

## The default, which is the one visible change on upgrade

`code+password` is **on by default** where an administrator has said nothing
(`auth::policy::on_by_default`). The alternative — off until somebody turns
it on — makes inviting a brand-new person produce an account nobody can ever
get into, on every deployment that has not changed a setting, and there is no
pane in either client to change it with.

What that costs: a deployment with a **proved** relay now lists
`code+password` in `/bootstrap`'s `authModes` and draws one more entry under
the password form. It costs nothing anywhere else, because the way can only
be walked by an account whose `has_had_a_password` is false, and on every
installation that upgrades into this release that set is empty.

An operator who narrows `FIRETOWER_AUTH_METHODS` to `code+password` alone is
**refused at boot**: it is implemented, so the existing check passes, and
every account that has ever had a password would be locked out of a
deployment that comes up looking fine.

## Where the proofs are

| claim | test |
|---|---|
| no account survives the upgrade with the door open | `upgrade::an_upgrade_shuts_the_code_first_door_on_every_account_that_has_a_password` |
| a reset, a replacement, a cleared hash and raw SQL all fail to reopen it | `accounts::tests::a_password_once_had_can_never_be_unhad` |
| a row cannot hold a password with the door open, trigger or no trigger | `accounts::tests::a_row_cannot_hold_a_password_with_the_door_open` |
| an invited account has no hash at all | `accounts::tests::an_invited_account_has_no_password_and_the_door_is_open_for_it` |
| invitation to signed-in, with no credential through anybody else | `api::invitations::tests::an_invited_person_gets_in_with_no_credential_through_anybody_else` |
| the first step says the same thing about every address | `api::auth::tests::the_first_step_says_the_same_thing_about_every_address` |
| the code's limits are `challenge.rs`'s | `api::auth::tests::a_first_sign_in_code_gets_five_guesses_and_no_more`, `…asking_for_another_first_code_does_not_buy_more_guesses` |

`tools/mutation/first_signin.py` is the mutation harness: eighteen edits that
should each turn one of those red, with `--audit` and `--selftest` beside it.
