# Agent accounts and quota recovery

Connect multiple named accounts from **Agents → Connect account**. The engines
are Claude Code, Codex, Kimi Code, Cursor Agent and pi. Claude Code uses its
existing setup-token flow, Codex and Cursor Agent use browser sign-in, Kimi
Code takes a pasted credential, and pi takes a provider key and optionally a
base URL — see [`pi.md`](pi.md). A connection's name is a Firetower label.
Account identity is shown only when the authentication response supplies one.

*No count here, deliberately.* This line said "Four engines are supported" for
as long as there were five, because a count and the list beside it rot
separately and only the count rots invisibly. The list is
`ft_core::Agent::all()`.

**An engine that cannot report a usage limit says so on every account it
holds.** `canReportLimits` is that answer, and it is permanent rather than "no
reading yet". Claude Code and Codex can report. Kimi Code and Cursor Agent are
read through a protocol that emits no limit event, and Kimi's polled readings
are hard-coded to `allowed`, so neither can ever report being refused whatever
percentage it shows. A pi connection is a key rather than a plan: it has no
window to run out of, and a provider refusing it is not a window. A plan that
cannot report is never chosen as an automatic switch target. It can still be
selected, started on and switched to by hand.

The engines that can are `ft_core::switching::can_report_limits`, which is
exhaustive over the engine, so a harness cannot be added without answering it.
Read that for the list and this for the reasons.

Choose a default for new tasks, or select an account when creating a workspace.
Existing runs stay pinned to their account. Rename, reconnect, change the default,
or disable a connection from the agent's account list. Disabling prevents new
selections; it does not interrupt runs already using the account.

In a conversation, **Switch account** continues in the existing workspace. It
does not require stopping the turn or answering a pending approval first: the
switch stops the agent as its first step, and a question that agent was waiting
on goes with the process it was addressed to — the continuation tells the
relaunched agent to ask again for anything it still needs. Only an ended
workspace refuses. Switching within the same agent resumes the native
conversation; Codex uses `thread/resume`, and a rejected resume is surfaced as a
failure rather than silently starting a new thread. Switching agents creates a
new conversation tab with the original request and recorded progress. Files,
checkouts and branches remain in place. The destination must inspect current
changes and test results; internal reasoning is not copied. Cross-agent handoffs
require accepting the destination's default permissions.

## The workspace's limit policy

**One setting, on the workspace, and nowhere else.** It holds which plans work
may run on (the *selection*), how they are ordered (`smart`, `manual` or
`ask`), and under `manual` the order somebody typed. A session resolves it from
its workspace; a child resolves its lead's workspace policy rather than a copy
of it. There is no per-session, per-team or per-profile override, and none is
to be added — `docs/delegation.md` rules out an inherited-and-overridable
value.

**Ticking a plan is the consent.** It authorises spending that subscription,
the destination engine's default permissions if it runs a different one, and
metered charges if it is an API-key connection. That consent, given in advance,
is what lets Firetower move work without asking. It is also why **nothing
outside the selection is ever reached for, including when every plan inside it
is spent**. An empty selection is a valid state and means work cannot start.

Under `smart`, Firetower orders the plans: a plan currently refusing and a plan
on an engine that cannot report a limit are excluded outright rather than
ranked low; what is left is sorted by same engine first, then most room left in
the window nearest running out, ties to the soonest reset, and a reading older
than the window it describes below any fresh one. Under `manual` the order is
the one somebody typed, with the same two exclusions applied to it. Under `ask`
nothing moves on its own.

The server performs recovery even when no browser is open, and does not wait
for a running turn or an unanswered approval to clear first. Each plan is
attempted at most once per policy; editing the policy starts the chain again.

**A failed switch no longer disables recovery for good.** A transient failure —
the machine is not answering, the fleet is full, a switch somebody started in a
browser moved first — leaves automatic switching on and is retried by the next
sweep. A genuine one turns it off, records which plan failed and when, and is
reversed in one click from the notice above the composer.

## A lead moving a child

Recovery above is the server acting for a person who is not there. It is not
the only party that can act: a child started by a Manager died on a limit, and
the Manager is a separate session on a separate allowance that is still
running and is told what happened. It can read every subscription's remaining
allowance with `list_compute` and move the child onto one with `children`'s
`switch`, at the moment of the failure rather than from a list written in
advance.

**What a lead may do is the workspace's selection, and nothing else.** It used
to be two per-profile fields — `on_usage_limit` on the child and
`on_child_limit` on the lead — which asked the same question from both ends of
one event, could be set to contradict each other with nothing to resolve it,
and defaulted to nobody-moves-anybody on every profile that existed. Both are
gone. A lead moving a child onto a plan outside the selection is refused, and a
plan inside it is allowed whatever the child was started as, including a child
started with no profile at all.

A plan on a different engine in the selection is what authorises a cross-engine
hand-off: a destination agent's default permissions are acknowledged by a
person ticking it, in advance, which is the acknowledgement a lead cannot give
itself.

A move within one engine continues the child's own conversation, and its lead
is told. A move to another engine starts a new conversation in the same
workspace, as a hand-off between agents always has — and that continuation is
still the same lead's child, so the lead can steer it and is told when it hands
back.

**A child that runs out hands back saying so.** The limit is stated first and
whatever the child managed to say follows it. The reason used to be a fallback
for the child's last words, so a child that said anything at all reached its
lead with no mention of having run out — and the lead, which has its own
allowance and a tool for moving a child onto it, was never told there was
anything to move.

## Limits

Claude Code's structured `rate_limit_event` and Codex's
`account/rateLimits/updated` events are recorded per connection and per window;
Kimi Code's are polled from its own `/usages` endpoint. Claude Code reports a
`utilization` per window in `unifiedWindows`, so its rows carry percentages
like everyone else's.

**Only an explicit provider refusal stops an agent.** `crates/ft-core/src/quota.rs`
is the definition and matches `rejected` and `blocked` and nothing else. A
window reading 100% is `reached`, which is a measurement: the session keeps
running and is not switched. Generic 429s, throttling, authentication failures,
network failures and arbitrary assistant text do not trigger account switching.
A missing remaining balance is displayed as unknown, and elapsed reset
timestamps only make an account eligible to retry.

A session stopped by a refusal rests in its own status, `Limited`, distinct
from a session that finished its turn. Nothing downstream could react to a
limit before that existed, because there was nothing to name.

An idle connection's quota may be stale, especially if it is used outside
Firetower. There is no estimated balance based on token counts.

## Upgrade

A workspace with a saved fallback list becomes a policy over exactly those
plans: an enabled list becomes `manual` in the order it was typed, a disabled
one becomes `ask` over the same plans. Where several sessions in one workspace
disagreed, the most recently updated wins. **A workspace with no saved
fallback gets `smart` over every account already usable in it**, which turns
automatic switching on for everybody — a deliberate behaviour change, bounded
by the selection.

The earlier additive migration creates a default named connection for each
existing agent configuration and pins existing sessions to it. It retains the original
vault key names and ciphertext, including host-local authentication with no
portable credential. No reauthentication is required by the migration.

Worker protocol 13 is required for acknowledged launches and isolated Codex
homes. Deploy the updated control plane and workers together. Each run gets its
own mutable authentication directory. Existing workspace-level Codex history is
copied on first use; the old directory is preserved for running legacy sessions.

## Verification

Database tests exercise the previous schema with existing encrypted credentials,
owner isolation, pinned defaults, duplicate credentials, and independent quota
windows. Worker tests check separate credentials and preserved legacy history.
Quota classification tests reject ambiguous errors.

The ranking is table-driven over a set of readings and a clock
(`crates/ft-core/src/switching.rs`), covering each rule and each tie-break.
Migration fixtures assert the policy each pre-existing fallback shape folds
into. The switcher itself is driven end to end against a stubbed provider
refusal — **it had no test at all before, which is how a permanent
self-disable on any error shipped and then survived use.**

Provider sign-in and native resume across real subscriptions still require
valid provider accounts to test; synthetic quota fixtures cannot establish
provider entitlement or availability.
