# A session can start other sessions

**Status:** built, first slice. `20261028120000_lineage.sql`,
`crates/ft-server/src/delegate.rs`, the `spawn` and `children` tools in
`crates/ft-worker/src/approver.rs`.

A session can ask Firetower for another agent and hear back from it. The
session that asks is a *lead*; what it starts is a *child*. A child is an
ordinary session — its own conversation, its own row, its own transcript —
with one extra fact: which session asked for it. Everything in this document
hangs off that one fact.

## What it does

From inside any session, the agent has two more tools on the `firetower` MCP
server it already uses for permissions:

| Tool | Does |
| --- | --- |
| `spawn` | Starts a child. `placement: "here"` is another agent in this workspace, sharing its directory and branch — a reviewer, a second pair of eyes. `placement: "new"` is a workspace of its own, on its own branch, cut from the lead's first repository. `role` names one position under this session; `team` names a whole team it is not in, and starts that team's lead. Returns the child's id and name at once. |
| `children` | `list` what each child is doing and whether it is waiting on someone; `steer` sends a message into one child's conversation mid-run; `stop` ends the turn a child is in. |

When a child hands back, its last turn is delivered **into the lead's
conversation as a message**, between the lead's turns. Several children handing
back while the lead is mid-turn arrive together as one message. The lead's
*own* turn ending while children are still working leaves the lead `Working`,
not `HandedBack`: nothing is for the person yet.

The person's inbox stays what it was. A child's hand-back never notifies
anybody — that is the lead's to hear. A child that needs a **permission**
still reaches the person, because a lead may not approve on anybody's behalf.
A child **can** `spawn`, to whatever sits under its own position — that is what
gives a team depth. It cannot launch a whole team with `team`, and it cannot
ask the person. It is told both.

Ending a lead ends its children. A branch a child pushed stays on the remote.

### Profiles and teams

**Who a lead may hand work to is a team, not a profile.** A profile carries no
reach of its own — see [agent-teams.md](agent-teams.md), which is where that
whole question now lives. What a session may `spawn` is the positions directly
under the position it occupies.

**One session stands nowhere, and reaches every profile its owner can see.**
No position, no profile, nobody above it: "Just an agent", which is what a
person gets when they start a session and pick nothing. Drawing its reach from
a team it is not in leaves it able to hand work to nobody at all, which is not
a rule anybody chose. It is still a `role` spawn in every other respect — the
profile's pins win, and no card is raised. Carrying a profile does not grant
this, and neither does being somebody's child.

A lead names a saved profile with `role: "<name>"` and gets its instructions
and its skills rather than describing a child inline. A profile says
three things about where its children run — the engine, the placement, and the
machine when the placement is its own workspace — and **each of the three is
either a commitment or left open**. What it commits to is binding: the lead's
own argument does not override a pin, which is the point of pinning. What it
leaves open is the lead's to answer, through `spawn`'s `agent`, `placement` and
`machine` arguments, and when the lead names nothing the placement is `here`,
the machine is Firetower's pick, and the engine is the lead's own.

There is deliberately no third state. A field is a commitment or a question,
never a default that something else may quietly outrank.

The `@mention` half is not here: a person picks a profile from the composer, and
a lead picks one by name.

### Handing the whole task to a team

`spawn`'s `team` argument names a team this session is **not** in. The child
starts as that team's lead — its profile, standing on its lead position — so
from there it reaches everything under it, and the shape it leads is the shape
somebody drew.

This is a second verb, not a looser check. `role` still resolves strictly
against the positions under the position this session occupies, and a session
inside one team gains nothing but the ability to start another team's *lead*:
that team's individual members are still names it cannot pass as `role`. The
two arguments are a contradiction rather than a precedence — one says "a
position under me", the other "a whole team I am not in" — so a call carrying
both is refused in words instead of resolved in some order.

**Only from the top.** A child naming `team` is refused, and a scheduled run
is too. One team is bounded by `MAX_DEPTH` and `MAX_POSITIONS`; teams that
start teams are bounded by nothing, and relaxing that later adds something
where discovering it in production does not. A scheduled run is refused for a
different reason: nobody is watching it, so the card would wait until the run
timed out. Both refusals sit in the first leg, so **no card is ever raised for
a session that was going to be refused**. Neither touches what a child may
`spawn` within its own team.

**Nothing structural authorises starting a team you are not in, so a person
does.** The call takes the road `request_deletion` takes: the control plane
resolves the name and refuses there if it cannot (`plan_team_spawn`), the
worker puts one card to the person, and on a yes it comes back to start it from
the resolved ids (`commit_team_spawn`).

**What the person agreed to is a shape, not an id.** The commit carries the
plan's `profile_fingerprint` — the lead's profile and the team's whole tree —
and starts nothing if it no longer matches. The ids alone cannot carry this:
`AgentTeams::replace` keeps the lead's row and swaps the profile it
references, so a lead replaced between the card and the answer resolves to the
same position, still parentless, and would start a profile nobody was shown.
The count on the card goes stale the same way. It is the same mechanism a
schedule uses to pin a team at approval, reused rather than re-derived, so a
field added to `Role` or `Position` later is covered in both places at once.

**It asks every time.** The card never touches the worker's `settled` set and
writes no allow rule, so an existing "always allow spawn" does not reach it and
there is no "always" to press for it either. Starting a team starts an agent
that can start several more and spends real allowance doing it, which is worth
a card each time in a way a card per file edit is not. It also sidesteps
something that cannot be written down: an allow rule is a tool name and nothing
else, so "always allow spawn, but ask about teams" has no expressible form.

The card's **Always** button does not mean always here. The worker reads only
the decision, so Always allows this one call and the next one asks again —
`request_deletion`'s behaviour, which this follows rather than diverges from.
The button over-promises on both; the failure direction is a question too many
rather than one too few.

## How it travels

No new frame. A call to `spawn` goes down the road a permission question
already takes — the session's unix socket, then the worker's `AgentAsks` —
with its name prefixed `firetower:`. The fleet's connection loop recognises
the prefix and hands the call to `delegate::serve`, which has `AppState` and
starts the child through the same `create_session_as` the API uses, as the
lead's owner. The answer goes back down the same road, as the text of the
tool result. An older control plane shows the call as a permission card
instead; nothing disconnects.

Starting a child is exactly starting a session. The owner is the lead's
owner, read off the lead's row — no token is minted for a session to act with.
Every check a person starting a session meets, a lead meets.

## Where things are written down

- `sessions.parent_id` — the edge. Null for every session a person started,
  which is every session there was. `on delete set null`, because a child's
  branch may be work somebody wants.
- `sessions.spawn_reason` — what the lead said the child was for, shown on
  the child.
- `sessions.spawn_req` — the lead's id for the call that asked. A worker that
  reconnects re-announces every question its agent is blocked on, so a spawn
  can arrive twice; this is what answers the second arrival with the child the
  first one made.
- `deliveries` — a child's result, held while the lead's agent is mid-turn,
  sent the moment it is not. Kept after sending.

## Limits

**A child can spawn, where the team gives it somebody to hand to.** It was flat
— a child could not spawn at all — because reach was a property of a profile
and a child had nowhere to stand. It stands on a position now, so depth is a
property of the team that was drawn: at most six levels and fifty positions
(`agent_teams::MAX_DEPTH`, `MAX_POSITIONS`). A session started as a bare
profile still reaches nobody by `role`; a session started as no profile at all
reaches every profile its owner can see. `team` is the way either of them
hands out a whole shape, and the only one a person is asked about.

There is no cap on how many children a lead starts, nor on how many of them run
at once; the spawn tool says so, and asks the agent to dispatch what the work
needs rather than what it is allowed. A refusal is a sentence the agent reads:
which rule, and why.

Money and wall-clock caps are not here. Firetower shows a quota at 100% and
does not interrupt a running agent; a cap that interrupts is a new behaviour
and a new kind of failure.

## In the desktop

A child in a workspace of its own is drawn under its lead in the rail,
indented. A child started *in* the lead's workspace is another mark on the
lead's row, which is what it is. A lead's row shows `↳N` while N of its
children are at work. A child's conversation opens with who started it and
why, and links back.

`needsYou` — and so the inbox and the dock badge — does not count a child
that handed back to its lead.

## Trying it

```sh
just build-worker             # the worker from this checkout
just db && just dev           # control plane and web
cd desktop && pnpm app        # the Mac app, connected to http://localhost:4400
```

Add a machine first — Firetower runs nothing on itself, so a fresh database
has an empty fleet. Your own laptop over ssh is fine (see CONTRIBUTING), and
`just dev` installs the worker you just built onto it, so the new tools are
there without a release. Start a workspace on a repository with Claude Code,
and ask it something like:

> Add input validation to the API handlers. Then start a child in this
> workspace to review the diff and tell me what it finds.

The first `spawn` is a permission card — *start a child agent: …* — because
the agent has not been allowed that tool before; *Always* writes the rule.
Watch the rail: the child appears under the lead (or as a second mark on its
row), the lead's row says `↳1`, and when the child hands back its result lands
in the lead's conversation rather than in the inbox.

## Not yet

Each of these is a smaller change on top of what is here.

- **A child's questions routed to the lead.** A child's `AskUserQuestion` goes
  to the person, as any session's does.
- **Take over.** Detaching a child from its lead so its hand-backs come to
  you instead.
- **Who said what.** A user turn in a child's transcript does not yet carry
  whether the lead or a person typed it; the lead's turns are prefixed in
  words instead.
- **A child whose lead has ended** keeps its hand-back for a lead that will
  never read it. The rail still lists it; the inbox does not.
