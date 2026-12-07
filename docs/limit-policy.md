# Limit policy

What happens when a subscription runs out of allowance.

A limit policy is **a set of plans and a way of ordering them**. Everything else
follows from that.

- **Which plans** is the person's decision. Ticking a plan is what authorises
  spending it, so the selection is a boundary and not a preference.
- **Who orders them** is Firetower's, unless somebody wants it: `smart`,
  `manual` or `ask`.

The policy lives on the **workspace**. Sub-workspaces, teams, agent profiles and
spawned children have none of their own — they show the workspace's and say
where it comes from. `docs/delegation.md` is why: *a field is a commitment or a
question, never a default that something else may quietly outrank.* A value
inherited down and overridable in place is four more places it can be outranked
from.

## The boundary

**Work never runs on a plan outside the selection, including when every plan
inside it is spent.** This is the one thing the feature must never do, and it is
the reason the selection exists: somebody with subscriptions for two clients
needs one client's work never to land on the other's plan.

The boundary is enforced in one place and applied to every path that can cause a
turn — starting a session, pinning an account, switching by hand, relaunching,
adding an agent, scheduled launches, and credential issuance. Enforcing it only
where switching happens is not enough; that was the shape of an earlier defect.

A delegated tree resolves **one** governing policy through its ancestry, so a
child cannot have a wider selection than the lead it was spawned from.

## What counts as running out

Only an explicit provider refusal. A window reading 100% is a **measurement**,
and the server keeps running on it until the provider actually says no.
Throttling, 429s, sign-in failures and server errors are none of them limits.
`quota.rs` is the definition; clients read it rather than deciding for
themselves.

## Ordering

`smart` ranks the selection:

1. Plans currently refusing, and plans on an engine that cannot report a limit,
   are **excluded** — not ranked low.
2. Same provider as the current plan first.
3. Then most room left in the **binding** window, which is the fullest one.
4. Ties go to the plan whose binding window resets soonest.
5. A reading older than the window it describes ranks below a fresh one.
   Staleness is relative to the window — five hours for a five-hour window —
   never a fixed number of minutes.

`manual` runs the order somebody typed, with exclusions applied and no
re-sorting. `ask` orders nothing in advance and stops.

The server answers what the order would be; the clients render it. They do not
compute one of their own, because two implementations of a ranking disagree and
the menu then promises a plan the sweep will not take.

## Engines that cannot report

Kimi Code, Cursor Agent and pi raise no limit signal. Their plans are tickable,
usable and runnable. They can never be an automatic switch target, and the
interface says so rather than failing quietly. Kimi keeps its percentage,
because its poll is real; what that figure cannot do is become a refusal. A pi
connection has no percentage to keep — it is a key rather than a plan, and a
provider refusing it is not a window running out.

`ft_core::switching::can_report_limits` is the list, exhaustive over the
engine. A harness added without an answer there does not compile, which is why
this section names the engines for the reader rather than as the record.

## When a switch fails

A **transient** failure — an unreachable host, no capacity, a race — leaves
automatic switching on and leaves the plan eligible for a retry. Only a genuine
refusal consumes a plan's one attempt.

A **genuine** failure turns automatic switching off, records which plan failed
and when, and says so. It is reversible in one click. Switching off silently was
a real defect: somebody's safety net was removed and nothing told them.

## Crossing engines

A selection may span providers. An automatic continuation onto another engine
starts on **that engine's own documented defaults** and never inherits settings
remembered from an unrelated session. Ticking a plan is consent to spend it; it
is not consent to run under wider permissions. A limit event must never widen
filesystem or network authority.
