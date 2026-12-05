# Triggers — pass one, as delivered

The delivery specification for the first of three passes. Its authority is
[`key-decisions.md`](key-decisions.md) beside it: where this document and that
one disagree, that one is right and this is a bug. What this adds is the part a
decision record deliberately does not carry — which files change, in what
order, and what each ticket has to prove before the next one starts.

**Pass one is not shippable to users.** There is no queue bound and no hook
health reading, so a merge landing during a run is lost silently and a hook an
organisation disables goes quiet with nothing on screen changing. It is built
for dogfooding on Firetower itself, where the people affected are the people
who wrote it. Pass two is what makes it real.

---

## What pass one is

Somebody with GitHub already connected makes a trigger on a repository they
administer, picks "a pull request is merged" and a base branch, writes a
prompt, and presses Create. Firetower registers a hook on github.com with that
person's own token, GitHub delivers a `ping`, and the row says `Listening.`
with the moment it heard. A merge into that branch starts exactly one session,
under the owner's identity and inside their plan selection. Every delivery
GitHub made is on one screen, with what it started or the reason it started
nothing.

One event. `pull_request` closed-and-merged, and nothing else — `push` and
`workflow_run` are pass three, as are filters beyond the base branch.

## Four places the prototype is stale

[`triggers-ux`](../../.firetower/artifacts/triggers-ux/index.html) was drawn
before four decisions that cut what it draws. The prototype wins on questions
of experience; the decision record wins on questions of behaviour, and all
four of these are behaviour. So all four are cut, and the screens they sat on
change shape rather than carrying a disabled control.

| The prototype draws | Pass one ships | Authority |
| --- | --- | --- |
| `Limit [6] runs an hour`, a `Limit` line in the facts rail, the decline `Nothing started. Six runs an hour is this trigger's limit.`, the row tag `Kept hitting its limit`, and the runaway sentence `Six runs an hour, every hour since 08:00.` | None of it. Prototype section 7 does not survive. | D11 — there is no spend cap, and the `paused_reason` variant went with it |
| The `Only when` block — `Branch`, `Opened by`, `Files it touched`, `+ Add a filter` — and the decline `Nothing started. It touched no file under crates/**.` | The base-branch choice only, which belongs to the event card (`any branch, or one you pick`) rather than to the filter rows | Filters are T10, pass three |
| `Opened by: anyone except Firetower`, and the decline `Nothing started. Firetower opened this one.` | Nothing | D10 — provenance suppression was cut |
| The redelivery banner, `Send it again`, `until Thursday`, and the row `Nothing answered. Firetower was not running.` | Nothing | T9, pass two |

The read-back sentence therefore shortens to `When a pull request is merged
into main of firetower-cloud/firetower`, with the prototype's `, touching
crates/**, unless Firetower opened it` clauses simply absent rather than empty.

Pass one needs five strings the prototype never drew — a merge arriving while a
run is still going, a merge into an unwatched branch, GitHub refusing to create
the hook, the repository being at GitHub's hook ceiling, and an empty state
whose gallery cannot offer five events that cannot yet be made. Those are in
the pass-one copy sheet, written through the copy pass. **No engineer writes a
customer-facing string that is not in that sheet.**

## One thing pass one inherits that is wrong, and says so

A delivery arriving while a run of the same trigger is still going is
`skipped`, which is what a schedule does. D24 is explicit that this is the
wrong answer for a trigger — a cron occurrence is fungible and a merge is not —
and that inheriting it silently is "the exact failure the `skipped` / `missed`
vocabulary exists to make legible". Pass one inherits it because the bounded
queue is T7, and makes it legible with a row rather than hiding it. That row is
the strongest argument in the product for building T7.

---

## T1 — migration and core types

`schedule_triggers.kind` is `check (kind in ('cron'))` today and
`schedule_runs` is claimed by `create unique index schedule_runs_occurrence on
schedule_runs (schedule_id, fire_at)`, whose own comment reads: *"**Not for
reading.** It is the claim — the `on conflict` target, and the only thing
standing between one fire time and two agents. If one line of this migration
has to be right, it is this one."* T1 changes that line. It is the most
dangerous ticket in the pass and the least visible.

**The claim becomes two claims, and exactly one applies per row.** A delivery
has no fire time (D6), so:

- `fire_at` becomes nullable. Cron keeps writing it.
- `dedupe_key text` is added. A trigger writes it and writes no `fire_at`.
- A check constraint makes exactly one of the two present — `num_nonnulls(fire_at, dedupe_key) = 1`. Without it the pair is two nullable columns and the claim is unenforceable for a row that sets neither.
- `schedule_runs_occurrence` becomes partial — `where fire_at is not null` — and a second partial unique index `schedule_runs_delivery on (schedule_id, dedupe_key) where dedupe_key is not null` is the trigger's claim.

Two partial indexes rather than one over `coalesce` — a cron expression and a
merge commit sha share no namespace, and a single index would let one collide
with the other on a value nobody chose.

`kind` gains `'github'`. Not `'webhook'` and not `'git_host'`: D22 shapes this
for three hosts with GitHub implemented, and GitLab and Gitea slot in as
further kinds beside it rather than as a parameter inside one. GitLab verifies
with a shared-secret header rather than an HMAC over the body, so verification
is a per-kind arm — the shape `oauth/mod.rs` already uses — and a single
`'webhook'` kind would have to carry both verification models in one config.

`schedule_runs.source` gains `'github'`. It is `text not null` with no check
constraint, so this is a Rust-side change and a migration comment, not a
constraint change.

The config is host-neutral in shape, validated on write by that kind's own
validator and never read as a bag, exactly as the cron config is. It carries
the repository identity, the event, and the base branch.

**The repository is identified by GitHub's numeric id, not by `owner/name`.**
A repository can be renamed, and prototype section 8 is explicit that a rename
is not a failure and must not be drawn as one: GitHub addresses a hook by
repository id, so delivery survives a rename and the row updates its name
silently. A config keyed on `owner/name` makes a rename look like the
repository was deleted. The display name is carried too, and is the thing a
rename updates.

### Two further tables, and why neither folds into an existing one

**`trigger_deliveries`** — one row per delivery GitHub made. This is what the
what-arrived screen reads, and it is not the run history: the prototype counts
214 deliveries against 10 runs, with filters for `All` / `Started` /
`Nothing started`.

It cannot be folded into `schedule_runs`, and the reason is the sharp one: a
**redelivery** carries the same derived key as the delivery that already ran,
so writing it as a run row would collide with the unique index T1 is building.
The prototype has a row for exactly that case — `Nothing started. Already
handled at 14:40.` — and says that without it "pressing Send it again looks
like it did nothing". A duplicate that cannot be recorded is a duplicate the
screen cannot explain.

So the two carry two different questions, and both are needed:
`schedule_runs.dedupe_key` is **the claim**, which is why D6 puts it on the runs
table, and `trigger_deliveries` is **the record of what arrived**.

**`schedule_trigger_hooks`** — the registration, one row per trigger that has
one. GitHub's numeric hook id, the listening proof, and a handle for the
secret; the secret itself is in the vault. Because registration happens on
first activation, a trigger can exist with no row here, and that is a correct
resting state rather than a missing row.

**`trigger_deliveries` stores the derived key, the delivery id, the outcome and
a timestamp. It does not store the payload.** Not even "for debugging", which
is the obvious thing to reach for and which nothing else here forbids. A
payload carries branch names, pull request titles, author logins and repository
metadata, and the decisions record already settled what keeping it would make
us: "discarding plaintext after receiving it is retention, not
confidentiality." That was written to reject a relay. It applies to us
unchanged the moment we keep a column it would fit in.

Neither goes on `schedule_triggers` as nullable columns. The header being
matched says why in its own words: "four nullable columns for a kind this row
does not have is how a table stops being readable."

### What a migration and a table cost besides themselves

Both are enforced, and the suite goes red rather than warning:

- A migration version ≥ `20261201121000` must be in `THE_PROGRAMME` at `upgrade.rs:51` **and** in `UNPUBLISHED` at `upgrade.rs:2266` against the current `version.txt`.
- Every new table must be in exactly one of `EXCUSED` / `INHERITED` / `UNREACHED` in `isolation/inventory.rs`, or `a_table_is_in_exactly_one_inventory` fails. The classification is a statement about reachability, not a formality.
- A table carrying `org_id` has an RLS policy planted on it automatically from the catalogue by `20261206120000_row_level_security.sql`.

### Tolerant at the boundary, exhaustive in logic

Deserialising a `kind` out of the database must tolerate an unknown one, or a
downgrade reading rows written by a newer version strands somebody.
`providers.rs` is the precedent — an unknown `git_connections.kind` is skipped
with a log line rather than refused — and `schedules::paused_reason`
(`schedules/mod.rs:723-736`) already does it. `kind_name` and `trigger_of` do
not, and that gap is worth closing.

Matches that make a decision stay exhaustive. That is what makes the next host
kind cheap to add correctly, and it is where a catch-all hides a missing
decision instead of a missing row.

**Do not widen the RLS gap.** Schedules are the one documented gap in the
schema; the deployment-wide sweep that fires every organisation's schedules is
named in `20261206120000_row_level_security.sql` as a reason it stands. Pass
one adds rows to that gap's tables and must add no new path around RLS.

The migration carries a header comment in the house style of the file it
amends — the reasoning, not the change. `20261111120000_schedules.sql`'s own
header reserved this room ("the trigger is a cron today and must not be the
only kind this can express"), and T1's header is the other half of that
sentence.

**Proves:** `just test` green, with new tests that the two claims cannot be
violated — two deliveries with one derived key insert once, two cron
occurrences at one fire time insert once, and a row setting both or neither is
refused by the database rather than by Rust.

## T3 — the receiver

One route, and the whole of the trust boundary.

**GitHub's HMAC covers the request body and nothing else.** Not
`X-GitHub-Event`, not `X-GitHub-Delivery`, not the delivery time, not any
routing header. Three things follow, and taking any of them from a header is a
defect that reads as working code:

- **The event kind comes from the signed body.** Mutating `X-GitHub-Event` on an otherwise genuine delivery made a receiver that trusted it dispatch the wrong trigger. Proven against a running stack.
- **The idempotency key comes from the signed body**, never from `X-GitHub-Delivery`. A genuine delivery replayed under a mutated delivery id made a receiver keyed on that header launch twice — proven, not theorised. For a merged pull request the key is `pull_request.number` with `merge_commit_sha`. The delivery id is still recorded, because a *redelivery* reuses it and that is how a catch-up tells itself apart from a duplicate, but it is evidence and not the key.
- **Freshness comes from `repository.pushed_at` or `merged_at`.** The delivery timestamp is unsigned, so a withheld delivery can be released much later and still verify — in the spike three pushes were held and one doorbell released, and the control plane launched at the wrong commit. `head_commit.timestamp` is the committer's own clock and rejects legitimate work as stale; it is the obvious field and the wrong one.

**`repository.pushed_at` is a unix integer in `push` payloads and an ISO-8601
string in `pull_request` payloads**, in GitHub's own examples. One
`DateTime<Utc>` field deserialises one of them and fails the other. It needs a
deserialiser that takes both, and a test that feeds it both shapes — pass one
only reads `pull_request`, so the integer arm is the one with no production
caller and therefore the one that will rot without a test.

### Where the route lives, and why there is no new hole in the gate

`auth::require` is an allowlist of five exact paths. The receiver adds none.

`api::router()` is the utoipa-generated contract, and `auth::require` is
layered on **that router only**, in `lib.rs`. `posters(...)` and
`operational(...)` are merged outside it. So the receiver is mounted by a
`hooks(state)` router merged beside `operational(state)`:

- It is outside the gate without widening the gate. The five-path allowlist is untouched — no prefix match is added to it, and a prefix match on an allowlist is exactly the kind of thing that goes wrong later.
- It is outside the generated contract, so **neither generated client gains an operation**. Correct: no client ever calls the receiver. `the_document_describes_every_route` spot-checks four named paths rather than asserting exhaustiveness, so nothing requires it to be in the document.

**The handler file lives under `src/api/`** even though it is not part of the
API, for one reason: the ratchet at `isolation/resolution.rs` scans `src/api.rs`
and `src/api/**`, and the receiver must be scanned by it. Putting the handler
somewhere the ratchet cannot see would dodge it by file layout, which is the
same evasion as editing the test and quieter. Filing it where the scan reaches
costs one surprising path and buys a test that fails if the exception is ever
removed.

### The exception, which is reasoned and not a test edit

The receiver does organisation-scoped work with no principal: nobody is signed
in, and the organisation comes off the trigger row found by the hook id in the
path. So it takes `State<AppState>` and reaches `state.acting_in(&org)`.

`api/connectors.rs::connector_callback` is the exact precedent and already on
the list, with the reasoning that applies here almost word for word — *"it does
organisation-scoped work … and it has no principal to key a state from … Its
organisation comes off `connector_pending.org_id` … which is the same seam the
extractor uses, reached the one way available here."* The receiver's
organisation comes off the trigger row, matched by a hook id GitHub knows and a
signature only the holder of that hook's secret can produce.

So: **one new entry in `WITHOUT_AN_ORGANISATION`**, with its reason in prose
beside the other seven, and a named test asserting the receiver acts in the
organisation it claimed — the counterpart of
`a_callback_does_its_work_through_the_organisation_it_claimed`.

**Nothing else in that test changes.** Not the scan, not the assertions. The
one other line that moves is the doc comment's ordinal — it opens "**An eighth
handler taking `State<AppState>` is a failing test.**" and a ninth is now the
failing one. Changing a count in prose so it stays true is not loosening the
ratchet; leaving it stale would be.

### What the handler does, in order

1. **Cap the body.** `DefaultBodyLimit::max(BIGGEST_BODY)` — 128 MiB — is layered on the whole app for base64 attachments, and merging the receiver there inherits it: five times GitHub's own 25 MB ceiling, on the one route anybody on the internet can post to. The hooks router carries its own tighter `DefaultBodyLimit`. The route-local limit **does** win — the outer layer sets a request extension and the inner one replaces it, which was verified against the pinned axum source rather than assumed. No decompression: a `Content-Encoding` the receiver did not ask for is refused rather than inflated, and refused before the body is read.

   **What that limit does not do**, stated because an earlier draft of this document claimed it did: it bounds the bytes a supported extractor will collect. It does not reject before any bytes arrive, and it does not bound a slow upload. With no rate limiter in front of the route in pass one, a trickled body and a flood of genuine-looking requests are both unmitigated. The decisions record already concedes the shape of this — a relay "loses to a tunnel with a rate limiter in front" — and pass one has neither. It is acceptable only because pass one is for dogfooding on Firetower itself, and it is the first thing to fix if that stops being true.
2. **Find the hook id from the path and look up the trigger.** A hook id the receiver does not recognise is **refused** (D9). GitHub never auto-disables a hook for failing, so an orphan posts forever, and refusing is what makes a best-effort delete safe rather than merely tidy.

   This lookup happens before verification and has to, because the secret needed to verify is on the row being looked up. Two consequences. **The refusal must not be an enumeration oracle**: an unknown hook id and a known hook id with a bad signature return one generic refusal, with nothing in the status or body that distinguishes them. And **constant-time comparison of the HMAC does not equalise the lookup that preceded it** — a database and vault read for a known id takes longer than a miss, so nothing here may be described as timing-safe on the strength of the comparison alone. Security of this route rests on the secret, never on a hook id being hard to guess.
3. **Verify the HMAC over the raw bytes, in constant time.** Before parsing. The bytes that were signed, not a re-serialisation of a parsed value.
4. **Parse the verified body.** Event kind, idempotency key and freshness all from inside it. Check the payload's repository id against the trigger's configured one: a signature proves the sender holds that hook's secret, not that the payload describes that hook's repository.
5. **Admit atomically.** Two simultaneous deliveries carrying *different* signed keys — two merges landing together — both read `schedule_runs_live`, both see no live run, and both launch. That index is a non-unique read index and answering a question with it is not a claim. The same-key replay case is closed by the unique index T1 builds; **this case is not, and it is a different bug.**

   It matters more in pass one than it would later, because D11 names serialisation as one of the four things already bounding a trigger — and pass one has no spend cap, no loop bound and no queue. If serialisation is a read rather than a claim, pass one has *no* bound at all, which is not what it says about itself. So admission is one conditional statement that both writes the run row and proves no live run of that schedule exists, in the shape the schedules migration already describes for the teardown claim: "the same shape as the claim and the approval. Winning it is what gives one sweep the right to delete; losing it means somebody is working, and that is not a race, it is an answer."
6. **Work, and only then record the delivery as seen.** **Mark a delivery seen only after the work commits.** Doing it first turns a transient failure into permanent loss that logs as successful deduplication — the worst available failure, because it is invisible and reads as correct.
7. **Answer 2xx inside ten seconds**, and never work in the request. GitHub's timeout is ten seconds and it never retries.

**Proves, against a running stack rather than on paper** — this is the ticket
the user named specifically, and the spike's three findings all came from doing
it rather than arguing about it:

- A genuine signed delivery starts one run.
- The same delivery replayed under a **fresh** `X-GitHub-Delivery` starts none. This is the assertion that fails on a delivery-id dedupe and the reason the key comes from the body.
- A delivery with `X-GitHub-Event` mutated to another event dispatches nothing.
- A delivery with a bad signature, a missing signature, and a signature valid for a *different* hook's secret are each refused.
- A delivery for an unknown hook id is refused.
- A body over the receiver's cap is refused without being buffered.
- A withheld delivery released late is refused on freshness.
- `repository.pushed_at` parses from both an integer and an ISO-8601 string.
- A delivery whose work fails leaves the delivery **not** marked seen, and the same delivery arriving again is processed rather than deduplicated away.

## T4 — hook registration and removal

Firetower creates the hook with the owner's token and keeps the secret. Nobody
ever sees either (D8) — the `repo` scope already grants full administration of
repository hooks, so no new scope is asked for and no address is ever copied.
The secret is generated per hook and independent of every other.

### Registration happens on activation, and that is the only seam

Not on create. The prototype draws `Create and turn on` and "Setting up on
GitHub." as one act, which is true for a person and false for an agent, and the
seam has to be the same for both.

D15 says an agent may propose a trigger and only a person activates it. D8 says
the hook is created with the owner's token. Registering at create time breaks
both at once: an agent's proposal would cause a write of access to github.com,
on somebody else's token, before any person had approved it. So **the hook is
registered when a trigger is first turned on**, whoever turns it on, and
deleted when it is turned off or deleted.

Three consequences:

- A trigger that exists and has never been turned on has no hook and is not listening. That is a correct resting state, not a failure — the switch being off is the whole of it, and it carries no tag.
- `Setting up on GitHub.` → `Listening.` / `Not listening.` follow the turn-on. Better than the prototype had it: the proof arrives when the thing starts listening rather than when the row is written.
- A person's `Create and turn on` is create-then-activate through that one seam. One registration path, two acts behind one button.

The hook is bound to the repository identity the trigger config names, and the
receiver checks the delivery's repository against it: a secret that verifies
proves the sender holds that hook's secret, not that the payload describes that
hook's repository.

`ping` is the listening proof (D12's companion). GitHub sends one the moment a
hook is created, and with no polling behind the webhook it is the only thing
that will ever say a trigger is alive. A trigger created and never pinged is a
different state from one listening and waiting, and collapsing them into one
grey row is the failure the state exists to prevent.

Deleting a trigger deletes the hook, **best effort and outside any
transaction** (D9). `offboarding.md` insists its own deletion is one
transaction and a call to a third party cannot be inside one. What makes that
safe rather than untidy is T3 step 2: the receiver refuses hook ids it does not
recognise. The reconciliation sweep is T9.

Triggers are deleted with their owner (D23 — the user's own call). No successor
is offered, and the consequence is named rather than mitigated: a team's
release trigger dies when one person leaves, and the next merge does nothing.

### Offboarding can make a hook permanently undeletable, and pass two cannot fix it

The ordering is real and it is the worst thing found in this design:

1. Offboarding deletes the owner's secrets — `accounts::delete_user_in`, inside the transaction `api/users.rs::offboard_user` commits.
2. The same cascade takes their schedules and triggers, because `schedules.owner_id` is `on delete cascade`.
3. It commits.
4. Deleting the hook now needs a credential **and** a registration record, and neither exists.

Reading the token into memory before committing only narrows the window; a
crash after commit, a GitHub request that fails, or a token revoked during
offboarding all land in the same place. And the reconciliation sweep that is
T9's job **cannot repair this by existing**: if the hook row cascaded away with
everything else, there is no inventory left to sweep and no token left to sweep
with. A hook nobody holds a credential for is removable only by another
repository administrator, by hand, on github.com.

So pass one owes two things even though the sweep is pass two's:

- **Delete the hook before the transaction, while the token is still alive.** The best-effort delete moves ahead of the destruction rather than after it.
- **When that fails, leave a tombstone the cascade does not take** — the hook id, the repository identity and which person's hook it was — outside the owner's cascade, so pass two's sweep has an inventory and a person can be told exactly what to remove. This is the part that cannot be deferred, because it is the only thing that survives the deletion.

The receiver refusing unknown hook ids is what keeps an orphan harmless in the
meantime: it posts forever and is answered with a generic refusal forever. That
is tolerable; a hook nobody can account for is not.

### The secret and the hook id must never meet in a log

Registration assembles the payload URL and the generated secret in one outbound
request. Anything that logs that request, instruments its arguments, or
captures decrypted vault data is a **single** compromise that yields both
halves — not two independent discoveries. The request body, its headers and the
secret are redacted at the point of construction, and no trace span, error
message or metric label carries either.

Hook creation can fail — a revoked token, no admin on the repository, GitHub's
ceiling of 20 hooks per event per repository. Each reports inline and **creates
no trigger**: prototype section 10 is explicit that "GitHub refused to create
the hook" and "GitHub created it and never used it" are different states and
that the first never produces a trigger at all.

## T5 — launch wiring

Delivery to claim to `launch::spawn` to `create_session_as`. A triggered run is
a session exactly as a scheduled one is (D21 — the user's own call): a profile
or a team, a machine, a fresh workspace, the whole approved `NewSession` in
`spec`, the same `pins`, approval, `revision`, streak, `max_runtime` and
teardown. There is no job-specific mode, and nothing about what the agent
*does* belongs in the trigger.

**Re-read the owner's authority and plan selection at the gate immediately
before the vault, as cron does.** A trigger is a durable authorization and the
world moves under it.

**Do not inherit `schedules/launch.rs`'s use of the installation
organisation.** It is at `schedules/launch.rs:385` and `:612`, and it is
already written up as owed work in `isolation/inventory.rs:236-248`. A launch
path that resolves the installation's organisation rather than the owner's is
wrong in a way that works perfectly in a single-organisation test.

Write one `org_of_schedule(state, &schedule)` and route the trigger path
through it. One helper now is cheaper than three call sites later, and it gives
the owed cron fix somewhere to land — but fixing the two cron call sites is not
this ticket. Leave them, and say in the hand-back that the seam now exists.

**The prompt carries identifiers, not prose** (D14). This is the injection
control and it is a shape rather than a warning. A pull request title is
attacker-influenced text: anyone who can open a request controls strings that
would otherwise land in front of an agent holding a `repo` token and a shell,
and interpolating one into somebody's own instructions makes the untrusted
string indistinguishable from the instruction. So the fact block is composed
from references only — number, repository, base sha, author login, url — and an
agent that wants the title fetches it from GitHub itself, where it arrives as
data it went and got rather than as part of its brief.

**The list is exactly those five, and the prototype breaks it.** Its preview
reads `Read #4821 "Narrow the worker's retry window" by @ana, merged into main
from ana/retry-window` — which interpolates a pull request title into somebody
else's instructions, the precise thing D14 exists to prevent. It is stale and
it is a security defect rather than a copy one. Two exclusions are worth
stating because both look harmless:

- **`title` and `body` are out.** Free text, authored by anyone who can open a request.
- **The head branch name is out too**, which is the subtle half. The decisions record names the three things an attacker controls as "open a pull request, comment on a public repository or **name a branch**", so `ana/retry-window` is attacker-chosen text exactly as the title is. The prototype offers a `branch` chip and that chip cannot exist.

The **base** branch stays, and is a different thing: `into main` comes from the
trigger's own config, which the person typed. So the rule is five
*payload-derived* identifiers plus one value the person authored themselves —
and the config's branch must never become the excuse for inserting the
payload's.

### Each of the five needs a defined provenance, not just a name

"Use the url" is not a specification, and two of the five are wrong in the
obvious reading:

- **Repository** — the **configured** numeric id and its validated canonical name, never the payload's text. Specifically **never `head.repo.full_name`**, which on a fork-origin request names the contributor's own fork. Compare the payload's repository id against the configured one and refuse a mismatch.
- **Url** — constructed from a fixed `https://github.com`, the validated target repository and the pull request number. Not interpolated from a payload field called `url`. A repository owner influences the path of their own canonical URL through naming and renaming, so "it is a GitHub URL" is not the same as "it is a string we chose the shape of".
- **Number** — parsed as a positive integer, not copied as text.
- **Base sha** — validated as a commit identifier.
- **Author login** — bounded identifier data, which is a reduction in surface rather than a proof of safety. **And my stated reason for it was wrong**: GitHub logins are not merely alphanumerics and hyphens — `dependabot[bot]` is a real login with brackets in it. The conclusion survives, because a login still cannot carry newlines or prose, but it is bounded-and-validated that makes it safe, not a charset I misremembered.

Fixed labels, bounded values, explicit encoding. And fetching the title later
keeps it out of the opening brief without eliminating prompt injection
downstream — an agent that goes and gets a title is holding attacker text
either way, which is the trade D14 makes knowingly rather than a risk it
removes.

The prototype offers two framings for this and recommends shipping both: chips
the person places in their own prompt, and the fixed labelled block underneath
for what they did not name. Pass one ships both, because D14 requires the fixed
block and the chips are what stop "the agent did not know which branch". No
template syntax, in any form — `{{pr.number}}` is a template language the
moment it appears, with escaping rules somebody has to learn.

## T2 — Trigger becomes a tagged union

`Trigger` is cron-shaped: `cadence`, `timezone`, `expr`, `reads` and
`next_fires` are all non-optional, which is only true of a cron. It becomes a
tagged union (D7).

### D7 calls this a breaking change. The repository forbids one, and both can be true

This is the one place the decision record is contradicted by code, so it is
recorded rather than quietly worked around.

`.github/workflows/contract.yml` runs an `additive` job over
`.github/scripts/additive-only.mjs`, which diffs `api/openapi.json` against the
**merge base** and fails on a removed response field — *"the response field is
gone. A client reading it gets undefined."* There is no allowlist, no override
flag and no `continue-on-error`. A contract-breaking change cannot land here at
all, so T2 as D7 describes it would simply not merge.

It does not have to. `fields()` flattens across `oneOf` / `anyOf` / `allOf` on
the same prefix, so **a tagged union whose `cron` arm still carries every field
at its current path reports every one of those paths as present**: `cadence`,
`timezone`, `expr`, `reads`, `nextFires`, `nextFireAt`, `id`, `enabled`. The
union is survivable; dropping or renaming a field *inside the cron arm* is not.

So the shape is: **additive at the contract, with the cron arm frozen.** Add
nothing to the cron arm's requirements, take nothing away, and put every new
field on the `github` arm.

### It is still breaking for TypeScript, and that is the actual work

The contract gate passing is not the clients compiling. A discriminated union
means `trigger.cadence` no longer type-checks without narrowing on `kind`
first, and both clients read that field today. `contract.yml` and `mobile.yml`
each run `pnpm tsc --noEmit`.

**T2 must leave desktop *and* mobile typechecking.** Mobile is in scope for
that and only that: `mobile/app/schedules.tsx`,
`mobile/app/schedule/[id].tsx`, `mobile/src/ui/schedules.tsx` and
`mobile/src/ui/ScheduleDetail.tsx` read the regenerated type and will stop
compiling. Narrowing them is T2's job. Mobile's trigger *UI* is T11 and stays
out — a phone shows nothing new in pass one, it just has to build.

Regenerate, run both typechecks, and let what fails tell you the real surface.
It lands with T6 or ahead of it.

The desktop deliberately left the trigger-kind cell out, calling it a deferral
rather than a reversal, so the UI change is additive rather than a rewrite.

`reads` stays, and stays server-written: it is already "what the cadence means,
in words, written by the server", and for a trigger it is the same sentence the
row and the read-back both show. One string, one author, so the sheet and the
list cannot disagree.

## T6 — desktop

The trigger section in the existing list, authoring, the what-arrived screen,
and the reachability dead end met **before** anything is configured.

One list, two sections — `On GitHub` and `On a clock` (D16). A trigger is a
second kind on an object that exists, not a parallel feature. The repository
page is a second way in, not the home, because the run history has to be in one
place.

**The first column is `Last heard`** (D17), not `Listening`. A timestamp is
proof — a real moment GitHub spoke — where `Yes` is an assertion, and the same
assertion whether the last proof was four minutes or four months old. A column
of `Yes` stops being read within a week.

**Only two row tags survive pass one: `Not listening` and `Paused`.** The
prototype draws three more — `Signed out of GitHub`, `GitHub turned it off`,
`Repository gone` — and nothing in pass one can set any of them, because each
needs the periodic health read that is T8. They are not drawn. A tag describing
a failure the system cannot detect is worse than a missing tag: it reads as
coverage that does not exist.

For the same reason, `Check again` is kept but has nothing periodic behind it.
**Pass one's health story is entirely manual** — somebody has to press it —
and that is the single most important fact for anyone deciding whether to leave
a trigger switched on unattended.

**The destination is not renamed.** The prototype flags this as the one thing
it could not settle and names the cost: the rename reaches `propose_schedule`,
`list_schedules`, `pause_schedule`, the MCP surface and every sentence in the
product that says schedule. That is a second product-wide breaking change on
top of T2's and it is not in pass one. The awkwardness is real and is flagged
for a reviewer rather than fixed.

The reachability dead end is a dead end and is drawn as one: no `Try anyway`,
no `Advanced`, no form behind it. A trigger created there would be a row that
never fires. It is met on the way in rather than at Create, because at Create
the person has already written a prompt, chosen a repository and picked a
machine. **No webhook address is shown anywhere, in any state** — including the
unreachable one, where showing it with a Copy button is the one honest-looking
escape hatch and reintroduces exactly what the design exists to avoid.

Strings come from the pass-one copy sheet verbatim. Invented copy is a finding.

---

## Order, and why it is a line rather than a fan

T1 → T3 → T4 → T5 → T2 → T6. T1 and T3 land first.

All six land on one branch as one pull request, each a verified commit. They
run sequentially rather than in parallel because they share one working tree:
T4 and T6 touch nearly disjoint files, but two agents committing to one index
is a collision that costs more than the wall clock it saves.

## What pass one cannot prove here, and what that means

The receiver, the dedupe, the freshness bound and the launch are provable
locally and are proven that way — locally-minted signed deliveries are
indistinguishable from GitHub's to everything downstream of the signature
check.

One correction to the decision record while reading it: its "eight containers"
is the *spike's* throwaway stack, not this repository's. Here `compose.yaml` is
two services and `deploy/firetower.yml` is four. Nobody should go looking for
eight.

**Hook registration against real github.com is not provable from here**, and
neither is the full loop. GitHub refuses `localhost` and `127.0.0.1` as payload
URLs outright, so a workspace on a laptop can never receive a delivery — that
is the same fact the reachability dead end exists to tell users, and it applies
to the people building it too. T4 is verified against a faked GitHub API, and
the first real hook is created when this is deployed somewhere GitHub can
reach. That is what dogfooding pass one means, and it is the honest limit of
the evidence in the pull request.

---

## Rulings the copy sheet asked for

Six things it left open rather than guessing at, and one it found that nobody
had named.

**An agent may propose a GitHub trigger.** D15 says the approval rule is
unchanged "because it is one", and the registration seam already makes it safe:
a proposal creates without activating, and the person turning it on is what
spends the token against github.com. So `Proposed by an agent` and the Review
screen are live. **Inherited, not rebuilt** — Review renders the new kind's
server-written `reads` sentence and nothing else new. No new approval UI.

**A failed turn-on from a list row routes to the trigger's page.** The sheet and
the page both have somewhere to put a message and a row does not. The
recommendation is taken as drawn.

**`Run now` is not offered on a GitHub trigger.** On a cron schedule it replays
the spec at a fire time; a trigger has no event, so there is no delivery to
compose a fact block from — and a fabricated identifier block is precisely what
D14 forbids. Offering it would mean inventing the facts or sending an empty
block. Pass two's `Retry this delivery` is the real answer to this want,
because it replays a delivery that actually happened.

**`Waiting for you` becomes two sections with their own column heads**, which is
the shape the page already uses — the prototype notes that `Waiting for you`
and `Your schedules` each call `ColumnHeads` today. One set of heads cannot say
`Next run` over a GitHub row.

**`merge_commit_sha` is added to the identifier list, and `base sha` stays.**
The copy sheet is right that a prompt about a merge wants the commit that
merged, and D4 already derives it. It is admissible for the same reason the
other five are: it is a GitHub-generated hash, not authored text, so it is the
same safety class as `base sha`.

The rule D14 states is prose versus references, not a count of five. Keeping
the list artificially short here would have the opposite of D14's effect —
somebody who cannot name what merged reaches for the title, which is the one
thing the control exists to keep out. So the list is six, and the test for a
seventh is unchanged: GitHub generates it, a person cannot author it, and it
carries no prose.

**The watched repository defaults the checked-out one, and they may diverge.**
Defaulting is the obvious kindness and costs nothing. Divergence is allowed
because it is legitimate — a release trigger can watch the product repository
and do its work in the docs one — so the two controls are labelled for which is
which rather than collapsed into one.

### The finding: auto-merge removes the gate D10 rests on

D10 cut loop protection on the grounds that a merged-pull-request loop is
human-gated — "somebody merges the agent's request each lap, so it is a person
choosing to start runs rather than a runaway". That reasoning holds exactly as
long as a person merges.

**On a repository with auto-merge enabled for the agent's own requests, there is
no person in the lap.** The trigger fires, the agent opens a request, the
request merges itself, and the trigger fires again — at CI speed, with no cap,
no loop bound and no queue, because pass one has none of the three by design.

This is not a reason to reopen D10, which weighed a cost and chose. It is a
reason pass one must not be switched on against a repository that auto-merges
what Firetower opens, and it is the clearest statement available of what "not
shippable to users" means here. T10's branch validation — a trigger's watched
ref may not be where its own runs push — is what closes it, and it is pass
three. Anyone dogfooding this should read that sentence twice.

---

## Corrections, after T3

Five things this document asserted that building the receiver disproved. They
are corrected here rather than quietly diverged from, because the next two
tickets and whoever reviews this read it as the specification.

**The claim shape was wrong, and it is the one that mattered.** This document
told T3 that admission should be "one conditional statement that both writes
the run row and proves no live run exists", in the shape the schedules
migration describes for its teardown claim. That shape does not transfer. **The
teardown claim works because it is an `UPDATE`, which takes a row lock on a row
that already exists. An `INSERT` has no row to lock**, so a `NOT EXISTS` inside
it is a read in a statement's clothing and two concurrent inserts both pass it.

A partial unique index is the only thing that closes it, which is what T3
built: `where dedupe_key is not null and state in ('claimed','running')`. And
it is narrow by construction rather than by care — T1's
`num_nonnulls(fire_at, dedupe_key) = 1` makes "a cron row has no `dedupe_key`"
a schema property, so the clock can never enter that index and keeps its
graceful `skipped`. `launch::run_now` claims a live run with no serialisation
check at all, so an index over *all* live rows would have started refusing
manual runs.

**"A mutated `X-GitHub-Event` dispatches nothing" is false, and asserting it
would have been a defect.** On a genuine merge body a correct receiver acts on
**the body** — that is the whole of D3. A receiver that dispatched nothing when
the header disagreed would be cross-checking the header, which is exactly what
D3 forbids. The honest pair of assertions is what T3 wrote: the body decides,
and a header naming a merge over some other payload dispatches nothing.

**"The body-size cap is enforced before buffering" contradicts this document's
own next paragraph.** `DefaultBodyLimit` bounds what an extractor collects; it
does not reject before bytes arrive. The paragraph that says so is right and
the phrase was left over from an earlier draft. With no rate limiter in front
of the route in pass one, a trickled body is unmitigated.

**The ratchet ordinals were stale before this feature touched them.**
`WITHOUT_AN_ORGANISATION` held nine at the merge base while its doc comment
said "an eighth", and `org.rs` said "seven". With the receiver they are
eleventh and ten. Keeping a count true is not loosening a ratchet; leaving it
stale is how a reader learns to stop believing the prose.

**The organisation join is defence in depth, not the primary control.**
`schedules.org_id` references `organizations`, so a dangling id is unwritable
and the join cannot fail while the foreign key holds. The reachable case is a
blank, which the receiver refuses beside it. Worth having, worth not
overstating.

### Two numbers and one copy gap that pass one chose rather than inherited

- **Freshness is one hour.** Nothing specified it; the decisions record left the bound's shape decided and its number open. T3 chose it.
- **`ping` handling and the hook row write live in T3**, not T4, because the receiver is the only thing that can ever see a `ping` — so T4 would have had no way to write `listening_at`.
- **Three states share one sentence.** A trigger that is off, one whose approval was cleared, and one on a superseded revision all show the sheet's `paused` line, because it is the only one that exists. That is a copy gap rather than a behaviour one, and it is worth a reviewer's eye.

---

## The copy gap, closed — and a behaviour hole behind it

T3's receiver collapses three states into one `NotLive` outcome and shows the
sheet's `paused` sentence for all of them, because it was the only one that
existed. Saying "paused" for the other two names a cause the person did not
create and points at a remedy that is right for only one of the three. Two
strings now exist, and **T6 is where they become visible** — which means the
receiver has to carry the reason through rather than flatten it.

| State | String | `data-testid` |
| --- | --- | --- |
| A person turned it off | `Nothing started. This trigger was paused.` | `trg-run-paused` |
| Nobody has approved what it says now | `Nothing started. This trigger is waiting for you to turn it on.` | `trg-run-notapproved` |
| The approved revision is superseded | `Nothing started. This trigger was edited while this merge was waiting to run.` | `trg-run-superseded` |

The second is present tense with no actor in it, which is what tells it apart
from `was paused`: the trigger is waiting, nobody did anything to it, and the
remedy is the last four words — which are the menu item's own words. The third
names the edit, because naming the edit is what sends somebody to look at what
changed, and it avoids *revision*, a word nobody has met in the UI. One rail
label widened with them: `If this trigger is paused` → `If this trigger is not
on`, because a trigger waiting for approval loses merges exactly the way a
paused one does.

### The hole: `Waiting for you` cannot see a self-made trigger that was edited

`Waiting for you` filters on `made.byAgent && !approvedAt`. So a trigger
somebody **made themselves** and then edited falls outside it: the edit cleared
the approval, the hook is still registered and GitHub is still delivering, and
every merge is declined — while the list says nothing about a person being
needed. The new history row says it; the place somebody actually looks does
not.

That is behaviour, not copy, and it defeats the one thing pass one claims to
do: it fires, once, and **you can watch it**.

**T6 widens that filter** so a trigger needing a person appears there whoever
made it. If the filter is shared with schedules and cannot be scoped without
duplicating it, fix it for both and say so prominently in the commit: an edit
clearing the approval with nothing on screen saying so is the same defect for a
clock as for an event, and duplicating a filter to keep a known hole open on
the cron side is worse than fixing it. This is not the index case — nothing
breaks here, something hidden becomes visible.
