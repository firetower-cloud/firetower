# Multiplayer sessions

Two or more people in one organisation talking to the same agent, in the same
conversation, with every turn attributed to whoever typed it — in the interface
and to the model.

`docs/permissions.md` §6 is where the *rule* now reads. This is the argument
for it, and the mechanism underneath.

---

## The one load-bearing fact

**The transcript is derived from the agent's own raw log.** `agent_lines`
stores raw agent output, `ft_core::normalise` turns it into `TurnEvent`s, and
the client folds those into items. A `UserMessage` item is the agent *echoing
back* what it was sent.

So there is no messages table with an `author_id` to add. Anything Firetower
wants to say about a turn travels either inside the turn's own text — the one
channel every engine shares — or in an event the control plane writes itself.
This feature uses both, and which one goes where is the whole design.

---

## What a writer can now do

`may_speak` was *writer on the workspace **and** the person who started the
session*. The second half is gone. A writer may now send a turn, answer the
agent's permission prompts, interrupt it, change its model and effort, and
commit, push and open a pull request — all of which run on the owner's
subscription, under the owner's git identity, through the owner's connector
authorizations.

That reads alarming and is the point. **A writer already had a shell in the
worktree** (`session_to_work_in` gates `/pty`), and through it everything an
agent could have done anyway; `docs/permissions.md` §8 already said that
sharing a workspace shares its secrets. The owner filter never stopped a
colleague acting as you. It stopped two people holding one conversation, which
is the only thing it really cost.

So the grant is the consent. Sharing at `writer` means "act as me in this
workspace", and somebody you are not prepared to hand that to gets `viewer` —
which is what `viewer` is for. The accountability is not a narrower permission;
it is the record of who did what.

**Two things did not widen**, and both are worth knowing before anybody
revisits this:

- **Ending one agent is still its owner's alone.** `destroy_as` compares the
  owner inline rather than going through the shared helper, so widening the
  helper did not widen this. An interrupt stops an agent and leaves everything;
  ending takes the context window with it, and a collaborator ending an agent
  mid-turn destroys work nobody has seen. There is a test pinning it, because
  an inline check beside a widened helper is exactly what a later tidy-up folds
  in "for consistency".
- **There is still no administrator bypass.** `access::filed_where` has four
  routes and `role = 'admin'` is in none of them, and an `extra_perms`
  exception can never be `admin`. An organisation administrator reaches
  somebody's personal root by being named on it, like anybody else. This was
  verified rather than assumed, and it is the first property to re-check if the
  permission model is ever touched again.

### `may_speak` stays on the wire

It is now the same predicate as `may_write`, and it is still its own field.
Every client reads it as `maySpeak !== false`, so removing it would make an
absent field read as *true* and put a composer in front of a **viewer** —
"never draw a control the server will refuse" (`docs/permissions.md` §9). Two
fields saying the same thing today is the price of the two questions staying
askable apart.

---

## How a turn says who sent it

A turn from somebody who is not the session's owner is prefixed with
`⟦ft:from:u/<slug>:<Name>⟧` — the same marker family a relayed hand-back uses,
with a principal's path where a relay puts a session id. The agent reads it
literally, because a turn reaches every engine as one `role: "user"` message
and there is no second channel for an author.

**An unmarked turn is the owner's.** That single rule is the whole of the
backward compatibility: every conversation written before this reads correctly,
with nothing backfilled and no migration.

Three things are done deliberately, and each is a defect done otherwise.

**The mark goes on before the optimistic echo is held.** `Fleet::send_turn`
keeps the text it sent so the composer can draw the message before the agent
echoes it, and `Fleet::echoed` clears that buffer by *exact string equality*
against what comes back. Mark the text any later and the two strings differ, so
the pending bubble never resolves.

**What a person typed is stripped of marks first.** The channel is the turn's
own text, so without this anybody could type a mark naming a colleague and have
the agent read their words as that colleague's. It covers every kind, not only
`from` — a forged `handback` is the same defect, and was reachable from the day
relays were written.

**Marks are removed server-side on the way out**, not by each client. There is
no client version negotiation, and `docs/updates.md` says an update is a button
somebody presses — so a client from last month keeps talking to an upgraded
control plane for as long as its owner likes. Stripping here means it shows
clean prose with no attribution rather than a raw sentinel in a bubble.
`handback`, `update` and `steer` are deliberately left in the text, because
`relay.ts` is still looking for them to draw the card from the other agent.

### What the interface draws

The author reaches the client as `TurnEvent::SpokenBy`, emitted just before the
text it describes so a client folding events in order has it by the time there
is anything to draw beside.

It is **the only variant in that enum the control plane writes**. Every other
one is something the normaliser read out of an agent's log, and the log records
what the agent was *sent*, not who asked for it.

A separate event rather than a field on `ContentDelta`: a field would have been
tidier and would have touched every construction site of the most common event
in the system. This is purely additive, and a client that predates it falls
through its `default` arm and draws the conversation exactly as before.

**People are marks, not colours.** `desktop/STYLE.md` says colour is fully
spent across four namespaces and anything new is told apart by shape, weight or
position — a per-person hue would be a fifth namespace and a second loud thing
beside ember, which answers one question and stops answering it the moment it
answers another. So a person is a monogram, the same decision `.server-mark`
already makes.

A colleague still gets a raised card on the right. Every person shares the one
human channel; putting a colleague on the left would make this the messaging
app `STYLE.md` refuses by name. The desk draws the name above the card and the
monogram in the gutter; the phone draws the name only, having no room for a
gutter. Both are absent on your own turns — the thing worth noticing is that
somebody *else* spoke.

---

## The queue

A turn sent while the agent is working is held, and goes when the turn ends.
Without it, widening `may_speak` puts two people's requests into one turn and
the agent reads them as one request — which is why the queue is part of
multiplayer rather than a refinement on it.

It is **the queue a child's hand-back already waits in**, not a second one
beside it. That queue is durable, refuses to send mid-turn, re-holds what a
host would not take, and is drained by the status change that ends a turn —
four properties a person's message wants for exactly the reasons a child's
result does. `deliveries.from_session` is null when a person sent it.

An interrupt does not flush it: stopping the agent is not unsaying what you
queued.

Two edges, stated rather than discovered:

- **Pictures go immediately.** The queue carries text, so a message with an
  image takes the direct path rather than losing the image in transit. Rare —
  a picture is attached to a fresh question, not thrown in mid-turn.
- **Two people queueing at once are joined into one message**, by the same
  composer that joins several children's hand-backs. The agent sees both marks
  and both names and reads it correctly; the interface attributes the combined
  message to the first speaker. Splitting one user message into several
  attributed items is what `relay.ts` does for relays, and is the honest fix.

---

## Who did what

`session_acts` records it: which session, which person, what kind of act, the
agent's own request id where there is one, and a word for what was decided.

Not derivable from anything that already exists. The transcript is folded out
of the agent's log, and the log holds what the agent was *sent* rather than who
asked for it; `consumption_events.ran_as` is the owner by definition, because
it means whose subscription was spent. Neither can answer "who told it to do
that".

**Writing it is best effort.** An audit row that could refuse an approval would
let a full disk stop somebody unblocking an agent. The write is logged and
carried past: a person has decided either way, and the agent is still stopped
waiting to hear it. It is idempotent per request, so a double submit records
one act rather than reporting two people approving where one did.

The record reaches the interface as `TurnEvent::AnsweredBy`, keyed by `req` —
the one identifier both ends hold, since the browser sends it when it answers
and the log carries it back on `RequestResolved`.

---

## Not built yet

Listed because a half-built feature that nobody wrote down reads as a finished
one.

- **Withdrawing a queued message** before it is delivered. Decided, not built:
  the agent's answer often makes a queued line obsolete.
- **Drawing who answered a prompt.** The record exists and reaches the client;
  nothing renders it, because a resolved approval is not an item in the
  transcript — `RequestResolved` only clears the live card — so there is no
  surface to put a name on without inventing one.
- **Recording turns, interrupts and control changes.** `session_acts` has the
  shape for all of them; only approvals are written so far.
- **The `joined` primer**: one sentence, sent once per session the first time
  somebody who is not the owner speaks, explaining the notation. "Once per
  session" needs durable state, so it wants the same migration.
- **The unread mark** on the workspace row. Decided shape: the server says who
  spoke last, the client keeps a local read cursor, and the dot is the two
  composed — `lastSpeaker !== me && localSeen[session] < session.lastSpokeAt`.
  Keyed off last-spoken, never `updated_at`, which bumps on agent activity and
  would fire the dot for the agent's own work. Never ember.
