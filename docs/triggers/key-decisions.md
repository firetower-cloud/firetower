# Triggers — key decisions

What was decided while scoping GitHub triggers, and what each one turned on.
Not a specification: the reasoning, so that somebody reopening a question later
knows what was already weighed and does not re-derive it differently.

GitHub's behaviour was checked against the live API and the current OpenAPI
description rather than against documentation prose, and the claims about
signatures and deduplication were checked against a running stack — eight
containers, both relay shapes, a control plane publishing no ports. Where
something is unverified it says so.

The head of [`20261111120000_schedules.sql`](../../migrations/server/20261111120000_schedules.sql)
is the decision record this one continues. It called webhooks stated future
work and reserved the shape; read it first.

---

## What the signature actually covers

**GitHub's HMAC covers the request body and nothing else.** Not
`X-GitHub-Event`, not `X-GitHub-Delivery`, not routing headers, not the
delivery time. This one fact decides three things, and getting any of them
from a header instead is a defect that looks like working code.

**The event kind comes from the signed body.** A header is attacker-mutable,
so it cannot authorise a dispatch. Mutating `X-GitHub-Event` on an otherwise
genuine delivery made a receiver that trusted it dispatch the wrong trigger.

**The idempotency key comes from the signed body too, never from
`X-GitHub-Delivery`.** A genuine delivery replayed under a mutated delivery id
made a receiver launch twice. Use `pull_request.number` with
`merge_commit_sha`, or `head_commit.id`. The delivery id is still worth
recording — a *redelivery* reuses it, which is how a catch-up tells itself
apart from a duplicate — but it is evidence, not the key.

**Freshness comes from `repository.pushed_at` or `merged_at`.** The delivery
timestamp is unsigned, so a withheld delivery can be released much later and
still verify. Two traps measured rather than reasoned about:

* **`head_commit.timestamp` is the committer's own clock.** A commit authored
  an hour ago and pushed now reads as stale and gets rejected. It is the
  obvious field and it is the wrong one.
* **`repository.pushed_at` is a unix integer in `push` payloads and an
  ISO-8601 string in `pull_request` payloads** — in GitHub's own examples. One
  `DateTime<Utc>` field deserialises one of them and fails the other.

## The trust boundary

**A signature proves GitHub sent it. It does not make the contents
trustworthy.** Anyone who can open a pull request, comment on a public
repository or name a branch controls strings that would otherwise land in
front of an agent holding a `repo` token and a shell.

So **only write-gated transitions fire a trigger**: `pull_request`
closed-and-merged, `push`, and `workflow_run` completed-with-failure. Each one
requires commit access to cause. The other 73 event types are reachable later;
the ones authored by anybody — `issue_comment`, a fork-origin `pull_request`
opened — are out until there is an authorisation model for untrusted authors,
which is a feature and not a filter.

**The prompt carries identifiers, not prose.** A pull request title is
attacker-influenced text, and interpolating it into somebody's own
instructions makes the untrusted string indistinguishable from the
instruction. So the controls offer *references* — number, repository, base sha,
author login, url — Firetower prepends them as a fixed labelled block, and an
agent that wants the title fetches it from GitHub itself, where it arrives as
data it went and got rather than as part of its brief. This is the injection
control, and it is a shape rather than a warning.

## Transport

**Webhooks only. No polling, and no relay.** A trigger needs a Firetower that
GitHub can reach, and where there is not one the screen says so and names what
would change it — `localhost` and `127.0.0.1` are refused by GitHub as payload
URLs, so a laptop install can never have this.

Two alternatives were costed and rejected, and both rejections are worth
keeping because both will be proposed again.

**Polling was rejected on latency, not on cost.** It is about half the work of
any webhook shape — measured at roughly five tickets against eleven — needs no
inbound anything, and works identically on a laptop. It notices in about thirty
seconds instead of about one millisecond. The decision was that thirty seconds
is not what anybody means by a trigger.

**A Firetower-operated relay was rejected because it cannot clear our own
bar.** [`mobile.md`](../mobile.md) sets it: *an opt-in relay, run by us, that
cannot read the notification*. A hooks relay cannot be blind, because GitHub
sends webhook payloads in plaintext and there is no key we could withhold —
the push relay works because *we* encrypt before handing over. A variant that
forwards only "a hook fired" and discards the body was built and attacked, and
it fails too: discarding plaintext after receiving it is retention, not
confidentiality. It also loses events. Three pushes were held, one doorbell
released, and the control plane launched at the wrong commit — three pushes,
three rings, one launch, two events unrecoverable from current state.

**And a relay structurally cannot validate its own input.** The mirror of "the
relay holds no secret, so it cannot forge" is "the relay holds no secret, so it
cannot reject". Anybody who learns a hook URL can flood genuine-looking
deliveries through its retention cap. On the one axis a relay was supposed to
win it loses to a tunnel with a rate limiter in front, which is documented
instead.

What survives is a docs page, and it is the most dangerous prose in the
feature: a tunnel forwards to a port, and the control plane's port is the whole
control plane. The recipe must be **path-scoped in its first example** — only
`POST /hooks/github/*` reaches through — not path-scoped in a hardening note
underneath. `deploy/Caddyfile` explains why in its own words.

## Registration, and what Firetower owns on github.com

**Nobody ever sees a URL or a secret.** The `repo` scope Firetower already
asks for grants full administration of repository hooks, so no new scope is
needed and no address is ever copied. Firetower creates the hook with the
owner's token, generates the secret, and keeps both.

**Listening is proven, not asserted.** GitHub sends a `ping` the moment a hook
is created. A trigger that was created and never pinged is not the same as one
that is listening and waiting, and collapsing those two into one grey row is
the failure the state exists to prevent.

**Health is re-read on Firetower's own initiative.**
`GET /repos/{owner}/{repo}/hooks/{id}` returns GitHub's own `last_response`.
One cheap call, and it asks *is my hook alive* rather than *what happened*, so
it is not the polling that was rejected. With no poll behind the webhook it is
the only thing that can make a silent death visible — and a repository or
organisation hook **is automatically disabled if the organisation restricts
OAuth app access**, so a trigger can die from a decision made somewhere else
entirely.

**Deleting a trigger must delete the hook, and cannot be trusted to.** The call
is to a third party and can fail, and [`offboarding.md`](../offboarding.md)
insists its own deletion is one transaction, which a network call cannot be
inside. So: best-effort delete, a reconciliation sweep, and — the part that
makes it safe rather than tidy — **a receiver that refuses hook ids it does not
recognise**. GitHub never auto-disables a hook for failing, so an orphan posts
forever.

**Catch-up rides GitHub's 3-day redelivery window.** GitHub never retries, so a
control plane that was down has lost the event outright. A failed or refused
run offers to redeliver, and a startup sweep uses the same reader. It is worth
building whatever the transport turns out to be, because nothing else recovers
an event.

**Triggers are deleted with their owner.** `offboarding.md` lists everything at
a person's own root and decides nothing, because there is only one thing it can
do — a workspace, a subscription, a secret and a machine all go. A trigger
joins them, and no successor is offered. The consequence is named rather than
mitigated, in the house style: a team's release trigger dies when one person
leaves, and the next merge does nothing.

## What a trigger is, and is not

**A trigger models the cause and nothing else.** A triggered run is a session
exactly as a scheduled one is: a profile or a team, a machine, a fresh
workspace, the whole approved `NewSession` in `spec`, the same `pins`,
approval, `revision`, streak, `max_runtime` and teardown. There is no
job-specific mode, and nothing about what the agent *does* belongs in the
trigger. This is why the feature is small on the model side and large on the
ingress side.

**An agent may propose one; only a person activates it.** Unchanged from a
schedule, because it is one. An edit bumps the revision and clears the
approval.

**Shaped for three git hosts, GitHub implemented.** The config, the vocabulary
and the event names are designed so GitLab and Gitea slot in as kinds, because
retrofitting host-neutrality costs a migration and a second breaking change to
both generated clients. One thing to know before designing the config: GitLab
verifies with a shared-secret header rather than an HMAC over the body, so
verification is a per-kind arm — the shape `oauth/mod.rs` already uses — and
not a parameter on one implementation.

## Restraint, and what was cut

Two controls were scoped as must-haves and then cut. Both cuts are the house
position in [`permissions.md`](../permissions.md) §8 applied honestly: name a
risk no permission level fixes, rather than build a partial mitigation.

**Loop protection is one validation, not a workstream.** A merged-pull-request
loop is human-gated — somebody merges the agent's request each lap — so it is a
person choosing to start runs rather than a runaway. A `push` loop is prevented
by the branch filter every useful push trigger already has, plus one rule: a
trigger's watched ref may not be where its own runs push. Only `workflow_run`
completed-with-failure cycles with nobody in it, at CI speed. **Provenance
suppression was cut** — recording every commit and request Firetower authored
so an arriving event can be matched and ignored is real work that the
serialisation below already makes mostly pointless.

**There is no spend cap, and a cron schedule has none either.** Four things
bound a trigger already: the plan selection, which `limit-policy.md` makes an
authorisation rather than a preference; provider refusal, the only thing that
counts as running out; the three-failures / five-runs streak, inherited; and
**serialisation** — `schedule_runs_live` already answers *is a run of this
schedule still going*, and `skipped` means the previous one was. Two hundred
pushes cannot become two hundred runs.

**But a trigger queues where a schedule skips.** The one place a trigger
deliberately departs from the schedule it otherwise is, and the reason is that
the occurrences are not the same kind of thing. A cron occurrence is fungible:
miss 09:00 and 09:15 is coming, so `skipped` costs nothing. **A merge is not
fungible.** Inheriting `skipped` means four of five merges that land during a
run get no follow-up, ever, invisibly — which is the exact failure the
`skipped` / `missed` vocabulary exists to make legible. So the queue is
bounded, and its depth is what the deleted cap became.

## The words

Three are new. The rest already exist and must not be redefined.

| Word | What it means here |
| --- | --- |
| **delivery** | GitHub's unit of transmission, with its own id. One delivery may be redelivered, and two deliveries may describe one event — which is exactly why it is not the key. |
| **hook** | The registration on github.com, created with the owner's token. Distinct from the **trigger**, which is the row here. One of each, and either can outlive the other wrongly. |
| **listening** | A trigger whose hook GitHub has confirmed by delivering a `ping`. Not a synonym for enabled, and the distinction is the whole of the health story. |

## What is not decided

Five things, left open deliberately, none of which touches the data model or
the trust boundary — which is the test for whether an assumption is safe to
hand on:

* **The filter set.** Branch, label, author and paths, taken from what the
  events carry rather than from anybody saying so. If a query language is
  wanted, this is wrong.
* **The queue depth**, and the `ping` timeout. Shapes decided, numbers not.
* **Whether three days of redelivery covers a real outage.** True for a
  reboot; there is no recovery past it.
* **Whether self-hosted operators will accept a tunnel recipe.** Never tested
  with a real one. If they will not, the dead end is the whole self-hosted
  story and the relay comes back — with the objections above still standing.
* **Two people with the same repository connected** each get their own trigger
  and their own hook, so a merge starts two runs. That follows from the token
  being per person per host, and nobody has said whether it is wanted.
