# Firetower on macOS — style guideline

The token system lives in `desktop/src/globals.css` and is enforced by `just
check-style`. Nothing else redefines it. This covers what the tokens cannot:
density, native surfaces, and the two things a multi-server client has to
express that a single-server web app never did.

**`desktop/src/globals.css` is the source, for every client.** It used to be a
copy of `web/app/globals.css`, diffed against it by `just check-style` after the
copy quietly drifted — it was missing `--color-amber`, so `text-amber` in
`config/Skills.tsx` compiled to nothing and the *needs review* tag shipped with
no colour at all. With `web/` deleted there is one sheet and nothing to drift
from. The phone's tokens are generated from it (`mobile/scripts/tokens.mjs`,
run by `just gen`), so **a change here is a change to the phone too** — and
`just gen-check` fails until the generated tokens are committed with it.
Anything the desk alone needs — the syntax palette, the chrome geometry, the
vibrant surfaces — belongs in `desktop/src/styles.css`, which is where the rest
of the native layer is.

## The rule everything else serves

**Ember is the only loud thing on screen.** It answers one question — is something
waiting on you — and it stops answering it the moment it answers anything else.
Every decision below is downstream of protecting that.

## Colour is fully spent

Four namespaces exist and there is no room for a fifth. The fourth is an
exception, and it is granted on the containment rules below rather than on
anybody's good intentions:

| namespace | what it means | where |
|---|---|---|
| signals | ember, sage, brick, slate | state, anywhere |
| file kinds | seven categories, deliberately desaturated | the tree, and nowhere else |
| ground | six surfaces, neutral by design | everything |
| series | four hues and a folded tail — *which of these*, never *how it is going* | inside one chart's plotted frame and the key that reads it, and nowhere else |

So anything new is identified by **shape, weight, or position** — never by a new hue.

### Servers are marks, not colours

A monogram in `--color-dim` → `--color-bone`, on `--color-raise`. Selected state is
a bar and a brightness step, not a tint. See `.server-mark`.

This is the single most load-bearing decision in the native client: with N servers
the temptation to colour-code them is constant, and taking it would put a second
loud thing next to ember.

### Reachability is dimmed, never red

`brick` means something failed. A server behind a VPN that is off has not failed —
it is not there. Unreachable is a dashed border, `--color-mute`, no shadow. Its
rows stay visible at 45% with saturation pulled back (`.stale`).

Rows from a dark server **do not disappear**. A list that empties itself when the
network drops reads as work being lost.

### A chart is the second exception, and it is contained differently

`--color-series-1` to `-4` have been in `globals.css` since the consumption
screen was written. They are in the table above because that screen came into
the renderer and nobody had said what governed them.

**Syntax earns its exception by where it is — never on the page level.** A
chart cannot earn it that way. A chart *is* on the page level, at the top of
a pane, in a window whose rail can carry an ember dot at the same moment. So
it earns it by four rules instead, and each of them is checkable:

1. **One frame.** The hues appear inside the plotted area of one chart and in
   the key directly beneath it. Not on the rows of the table under it, not in
   a figure, not on a chip, not in a row's meter. A mapping a reader has to
   carry further than a glance has stopped being a chart's and become the
   page's.

2. **Category, never state.** A series hue means *which of these*. It never
   means good, bad, waiting or failed, and it never shares an object with a
   signal. One screen may hold both — Usage draws sage, amber and brick on
   its quota meters and the series in its chart — and they are told apart by
   position and shape, never by hue alone.

3. **Below ember, measured.** The loudest series hue is **76% of ember's
   chroma** in dark (`--color-series-4`, OKLCh C 0.149 against ember's 0.195)
   and **72%** in light. Ember is absent from the set by construction. A
   fifth hue is added only if it clears the same gate — and past four the
   tail folds into `--color-mute`, because a fold is a shape decision and a
   fifth hue would be a new hue.

   They are *not* below the file kinds, and that is deliberate: the kinds top
   out at C 0.099 and a 7px stacked segment cannot carry that little. Quieter
   than ember, louder than the tree.

4. **Flat, still, unfilled.** The series never pulse, never tint a surface
   behind text, and never appear as a dot on a glyph. Those three shapes stay
   ember's, and they are most of why an 8px ember dot still reads from across
   the room with four hundred data points on screen.

Rule 1 is the one that is asserted rather than remembered. `SERIES_FRAMES` in
`ui/config/usage-rules.ts` names the three elements that may carry a hue —
`usage-chart`, `usage-key` and `usage-tip` — and `usage.test.tsx` renders the
pane and asserts the string `--color-series-` appears inside none of anything
else. That check is why Usage's ledger meter is one neutral length where the
web console's was a four-hue stack on every one of twenty-five rows.

## Density

The web console this was drawn against (`web/`, since deleted) carried a 44px
floor on anything tappable below `md`. The Mac app is mouse-only and tighter:

| | web console | mac |
|---|---|---|
| chrome row | 44px | **32px** (`--row-tight`, which `.row` uses) |
| content row | 44px | **40px** (`--row`), 46px for a row you read |
| title bar | 48px | **40px** (`--chrome-title`) |
| rail | — | **62px** (`--rail`), 42px targets |
| panel | — | **252px** (`--panel`) |
| tab / control | 36px | **30px** (`--control`) |
| status strip | — | **22px** |

**This table said 34px three times and no window row has ever been 34.**
`styles.css` defines `--row: 40px` and `--row-tight: 32px`, `.row` uses
`min-height: var(--row-tight)`, and the only literal 34 in `desktop/src` is an
`h-[34px]` in `island/Island.tsx`, which is the menu-bar pill and not a list
row at all. Anybody measuring against the old number was measuring against one
that is not in the code.

The pair that matters is **32 for chrome and 40–46 for what you read**: a rail
row and a panel row are furniture and can be tight, a row carrying a sentence
cannot. Change either and re-check the tree, the palette and the tab strip
together.

## Native chrome

- **Title bar spans the window.** Traffic lights need 78px (`--chrome-lights`) and
  the rail is 62px, so reserving the gutter inside the rail pushes the
  overlap one column right instead of solving it. One full-width bar, everything
  below it starts at a clean edge.
- **Drag regions.** `.drag` on chrome, `.no-drag` on every control inside it. A
  control in a drag region that forgets this becomes furniture you cannot click.
- **Vibrancy.** `--color-panel-vibrant` and `--color-strip` are the same values as
  their opaque tokens at reduced alpha, over `NSVisualEffectMaterial::Sidebar`.
  Off macOS — a browser tab included — they resolve to the opaque tokens.

## Motion

`--dur-native: 140ms` on `--ease-swift`, where the web console used 200ms. Native
is quicker; the curve is the same.

`ember-pulse` is unchanged. It is the one thing allowed to be slow, because it is
the one thing meant to catch your eye from across the room.

## Type

Archivo, Archivo Narrow, JetBrains Mono — unchanged. The system face would be more
native and less Firetower, and the six-size scale is deliberate. Not relitigated
here.

**`.eyebrow` is retired on the desk.** Tracked-out capitals were used as section
headings in eighteen places; they read as shouting and they are *harder* to scan
than sentence case, which is the opposite of what a legend is for. A section
label is a sentence now — `--text-meta` in `--color-dim`, in the words you would
say out loud.

The class itself stays in `desktop/src/globals.css`, from when the sheet was
shared with a web client that had eighteen of its own. Four call sites are
left in `desktop/src` and each goes with the screen that carries it: the column
headers in `Dashboard.tsx` and `TasksPage.tsx`, the *Missing* label in
`HostReadiness.tsx`, and `components/ui/Panel.tsx`'s `PageHead`, whose
`eyebrow` **prop** is the shape that made them spread in the first place — a
component that takes one asks every caller to supply one.

The menu-bar island has one too. It is deliberately outside this design — its
own window, no chrome, and rules that contradict this one on purpose — and it
wants its own document rather than a line here.

## Where the rules live

- Tokens and components: `desktop/src/globals.css`
- The native layer: `desktop/src/styles.css`
- Rendered, with every state: run the app and open `#/style`

The style page is also the prototype's remote — drop a server, fire an ember,
stall a request — because these states are otherwise only reachable by waiting.

## What this client kept from the web build

Patterns and vocabulary, not layout.

**Kept, and this client's own now rather than resolved out of `../web`:**
`group()` for repositories and workspaces, `doing()` for what a place is up to,
`Signal`, `AgentMark`, `elapsed()`, the `ui/` primitives, every token.

**Not kept:** the screens. A window gets 32px chrome rows, a title bar that is
part of the app, ⌘-numbered destinations and no drawer.

Two rules fall out of the kept half and are worth stating, because both were
violated on the first pass:

- **`Icon` takes 12, 14, 16 or 20.** Not 11, not 13. The scale is deliberate and
  the type enforces it.
- **A workspace row is a name and one timestamp.** Nothing else at rest: no
  branch, no repository, no machine, no state, no agent marks. It used to be
  two lines with the branch in mono under the name, and that is what made every
  row a paragraph and every list unscannable — and it is most of what made the
  product read as a tool for people who already know what a worktree is.

  **Telling two workspaces on one repository apart is a real need**, and it is
  answered where it is asked rather than on four hundred rows that are not:
  the workspace's own name is the first answer, the right rail carries the
  branch as a sentence, and the workbench's header carries it where you are
  actually looking at the code. Mono is for a path, a branch, a code, a key or
  a diff — things where the individual characters carry meaning — **in the
  place that is about them**, never as a subtitle on a row that is about
  something else.


---

# Making it read as a Mac app, not a web page

Six things account for almost all of the difference. They are listed in the
order they pay off.

## 1. Reading gets its own size

The web scale is tuned for a phone that has to fit a workbench into 390px. The
thing people do here longest is read a conversation, so reading is sized for
prose and the chrome around it stays small:

| | value | where |
|---|---|---|
| `--text-lede` | 17px / 1.5 | the question an agent is asking |
| `--text-read` | **15px / 1.7** | the conversation |
| `--text-ui` | 13.5px | controls, rows, labels |
| `--text-meta` | 12px | secondary facts |
| `--text-micro` | 11px | counts, keycaps |
| `--text-code` | 13px / 1.65 | diffs, paths, branches |

Raising everything uniformly just makes a dense screen bigger. What works is
*widening the gap* between what you read and what you operate.

## 2. Rows and controls get room

`--row: 40px`, `--row-tight: 32px`, `--control: 30px`. One control height
everywhere, so a toolbar reads as a row of instruments rather than as whatever
each control happened to need.

## 3. Selection fills; it does not mark an edge

A sidebar row on this platform is a **full-width rounded rect that fills**
(`.row[data-on]` → `--color-overlay` plus the raise shadow). The 2px coloured
bar in the left margin is a web convention and is the single clearest tell.

## 4. Segmented controls are recessed, not flat

`.track` is an inset track with a raised knob — the platform's shape. Two flat
buttons that swap colour is a web tab bar wearing a different hat.

## 5. The window says what it can do

`.keycap` renders a shortcut inline, next to the thing it operates: `⏎ send`,
`⇧⏎ new line`, `⌘N` on *New workspace*, `⌘,` on Settings, `⌘J` on the terminal.
Desk software tells you its shortcuts where you use them. A web app hides them
in a help page.

**⌘ is the window's; the other modifier is one pane's.** The rail's six
destinations took `⌘1`–`⌘6` and `⌘\` toggles its panel, so the inspector's
tabs — which held `⌘1`–`⌘3` — moved to `⌃1`–`⌃3`, and `⌘\` inside a workspace
is still the inspector's because that is the width being argued over there. Off
a Mac, Ctrl *is* ⌘, so the local modifier there is Alt: `platform.ts` has
`localKey` and `isLocalMod` and nothing should work it out for itself.

## 6. Code scrolls; it never wraps

A line broken mid-identifier is harder to read than one you scroll to. Every
diff and every path is `whitespace-pre` inside its own `overflow-x-auto`.

---

## The chat surface

- **One column, ~46rem.** Under 80 characters at 15px.
- **The agent speaks onto the ground.** No container, no avatar, no bubble — its
  turn is long and it is the thing you came to read. **You** get a raised card,
  right-aligned. Two facing bubbles is a messaging app; this is not one.
- **Tool calls hang off a hairline** to the left of the text, so a turn that
  touched fourteen files still reads as one paragraph with work attached.
- **Thinking is collapsed** to a single line. It is context, not the answer.
- **The composer is the second-heaviest object on the screen** — rounded 2xl,
  floating shadow, attachments as chips, model and mode as menus that open
  upward, and a context meter that answers *am I near the edge* with a shape
  rather than a token count.

## What the boldness is spent on

One thing: **an agent is waiting on you.** It gets the ember, the pulse, the
only saturated surface in the window, and a `--text-lede` question. Everything
else on screen is built to stay quiet so that this reads from across the room.

Nothing else may use ember. Not a badge, not a hover, not a chart.

## Three habits to avoid

These are what make a generated interface look generated, and the first draft of
this client did all three:

- **An ALL-CAPS eyebrow, anywhere.** Not above a heading, not over a column, not
  as a legend. Tracked-out capitals are a decoration that reads as shouting and
  they are harder to scan than the sentence case they replaced. See *Type*: the
  class is retired on the desk and a section label is a short sentence.
- **Meta strings joined with middle dots** (`repo · branch · 4m`). Use real
  layout: separate spans, honest spacing, or a labelled row.
- **A rounded card around everything.** One radius on every object flattens the
  hierarchy it was supposed to express. The conversation has no card; the
  composer does.


---

# Files

## Syntax is the first allowed exception to "colour is spent"

A fifth namespace, `--color-syn-*`, and it earns the exception for one reason:
**it never appears outside a file or a diff.** It cannot compete with the
signals at the page level because it is never on the page level.

That reason is its own, and it does not generalise. The series hues are the
second exception and they are contained by four rules instead — see *A chart
is the second exception, and it is contained differently* above, which exists
because a chart cannot borrow this argument.

| | | |
|---|---|---|
| comment | `#6a6a74` | below everything; it is the thing you skip |
| string | `#8fb99a` | |
| keyword | `#9a8cc4` | |
| type | `#7d95b0` | |
| number | `#c2ab63` | |
| fn | `#b8845f` | |
| attr | `#8a8a94` | |

All of it sits below the signals in saturation, for the same reason the file
kinds do: four hundred lines of code must not out-shout the one thing on screen
that means an agent is waiting on you.

The highlighter is ordered regexes, not a parser. A parser is right for an
editor and wrong for a viewer — what a reader needs is for strings, comments and
keywords to stop looking like identifiers.

## Tabs behave like an editor's

- **The conversation is pinned first and cannot be closed.** It is what a
  workspace *is*, and a strip you can empty is one you can get lost in.
- **Single click previews** — the tab opens in italic and the next preview
  replaces it. Skimming six files while reading a diff should leave one tab, not
  six. **Double click keeps it.**
- The active tab is marked **along its top edge**, where an editor marks it.
- A tab's dot takes the file-kind colour the tree already uses.

## The gutter carries the diff

A line this session wrote gets a sage number cell and a tinted row, so "what did
it change in here" is answered without leaving for the diff. The count in the
header is clamped to the file — a header reading "33 lines, 40 touched" is the
kind of small lie that makes a reader stop trusting the rest of the screen.

## Selecting code starts a note, **where you selected**

The popover opens on top of the selection, anchored to its bounding rect and
clamped to the window — below it by default, above when there is no room. The
whole point of annotating rather than typing into the composer is that the note
is attached to a specific piece of text, and a panel at the foot of the window
loses the connection the gesture just made.

A kept note becomes a marker in the gutter, and the only summary is a floating
pill with the count and one way to send. Listing the notes again in a tray would
repeat what the markers already say.

## The flexbox rule that broke scrolling once

A flex child defaults to `min-height: auto` and **refuses to shrink below its
content**, so a column without `min-h-0` grows past the window and the scroller
inside it never scrolls — while reporting a perfectly healthy `overflow: auto`.

Every flex column between the window and a scroll container needs `min-h-0`.
Two were missing and the file viewer simply would not scroll.

## A menu is positioned by `Pop`, never by a constant

`src/ui/Pop.tsx` reads the gap between the trigger and the window edge at
render, opens on whichever side has more of it, and caps the card at exactly
that. Use it for anything that opens over the page.

A hand-rolled `absolute bottom-full` with a `max-h` is the alternative, and it
has now failed four times in the same way. The last one capped the run
picker's model pane at `min(26rem,60vh)` — 416px on an 800px window — and the
pane wanted 387, so the cap never fired: the card hung off a trigger 358px
down the page and rendered at `top: -35`. The rows past the edge could not be
reached, and `overflow-y-auto` had nothing to scroll because nothing had been
taken away from it. A smaller constant does not fix that; it changes which
window it breaks on.

Two rules fall out of it. **The height is the room, not a guess** — which is
`Pop`'s `Spot.room`, and why a long list inside needs `min-h-0` to give way to
it. And **a pane of panes is keyed by its pane**, because `Pop` measures once
and the front pane's height is the wrong input for deciding where a list of
369 models goes.

`scripts/pane.mjs` measures it in a browser at two window sizes, which is the
only thing that settled it.

## Ways into a file

Four, because wanting the file under discussion is the commonest thing anybody
does here: the tree, the diff list's open-file control, a `read` in the
transcript, and `⌘P`.

## Two quantities on the composer bar

Plan headroom and the context window sit on the same row and must never read as
the same thing. Headroom drains on the provider's clock and is shared with
everything else running on that plan; the context window fills inside one
conversation and resets when it ends. They are drawn with different geometry,
different direction and different granularity, because they are not siblings.

**The context window is a shape, not a figure.** Five upright segments filling
left to right (`.ctxbar`), which is the only use of that shape in the product.
It answers *am I near the edge* without anybody reading a token count. A bare
percentage on this bar is what started the work that replaced it: nobody could
tell the number was the context rather than the plan.

**Plan headroom is two lying-down bars in a fixed order**, shortest window on
top, the binding one a pixel taller. Position is the window and height is the
answer, so the control spends no word naming which window it is talking about.

### Amber, widened by one use

Rule 2 above says Usage draws amber on its **quota meters**. The context
segments now take amber at 75% used and brick at 90% — the same two thresholds
`tone()` already uses for plan headroom — so *getting tight* looks the same
wherever the product says it.

This is a deliberate widening of amber beyond quota meters and it contradicts
the comment that previously sat on the old context meter. It was taken
knowingly: amber is not a new hue, and it exists to say *still working, but not
for much longer*, which is exactly what this is.

**It has never been machine-checked**, and the reason is deeper than a missing
route. `assert:design` is the ember-budget and contrast gate; five separate
things in `desktop/scripts/mock-server.mjs` keep these states unreachable, so
they are undrawn rather than merely unchecked:

- Accounts carry `state: "ready"`. The server emits `"connected"`, which is what
  `usable()` tests, so the pool is empty and the plan control draws its no-plan
  face in every scene.
- No account carries `switchable` or `canReportLimits`, and none is a Kimi
  account, so `plan-no-signal` has nothing that could raise it.
- Every `observedAt` is a frozen past timestamp, so a reading is permanently
  stale and the *fresh* half of `plan-observed` has never rendered.
- The session-account route returns no `chain`, nothing answers `/limit-policy`
  at all, and the `limit-hit` scene sends `status: "exhausted"`, which is not a
  value the server emits.
- Every mock `TurnCompleted` carries `usage: null`, and the context strip reads
  `conversation.usage.contextWindow` — so the strip itself has never rendered in
  any state, which is why the amber on it is unreachable rather than untested.

`assert-design.mjs` takes `ONLY=` to filter to named states, so these can be
proven without first repairing the gate's unrelated pre-existing failures. These
are the first states to put through it.
