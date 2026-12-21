/**
 * The conversation.
 *
 * Four rules taken from the desk rather than re-derived, because they are what
 * makes a long turn readable:
 *
 * - **The agent speaks onto the ground.** No container, no avatar, no bubble —
 *   its turn is long and it is the thing you came to read. **You** get a raised
 *   card. Two facing bubbles is a messaging app; this is not one. A turn that
 *   is not yours but *arrived* as yours — a child's hand-back, a lead's steer —
 *   gets neither: see `Relayed`.
 * - **Tool calls hang off a hairline** to the left, so a turn that touched
 *   fourteen files still reads as one paragraph with work attached.
 * - **Runs of scaffolding fold**, and an edit never does.
 * - **Thinking is collapsed** to a single line. It is context, not the answer.
 *
 * And one rule of its own, because the desk has no rail to fit it to: **an
 * artifact's card goes where it was published**, which inline makes it the
 * fifth thing a turn can have hanging off that hairline. See `Poster`, and
 * `place` for which of three positions each card gets.
 */
import { Fragment, useState } from "react";
import { Image, Pressable, Text, View } from "react-native";
import { ChevronDown, ChevronRight, CornerDownLeft, CornerUpRight, FileDiff, FileText, Search, Terminal, Users } from "lucide-react-native";
import type { Item, Task } from "~/api/conversation";
import { relays, type Relay } from "~/api/relay";
import type { Artifact } from "~/api/generated/model";
import { delegated, fold, mainline, place, type Row } from "~/api/steps";
import { ArtifactCard } from "~/ui/ArtifactCard";
import { Code, Prose } from "~/ui/Prose";
import { useTheme } from "~/design/theme";

const GLYPH = {
  CommandExecution: Terminal,
  FileRead: FileText,
  FileChange: FileDiff,
  WebSearch: Search,
} as const;

/** A verb and an argument. What a tool call is, in one line. */
function Tool({ item }: { item: Item }) {
  const { color } = useTheme();
  const Icon = GLYPH[item.kind as keyof typeof GLYPH] ?? Terminal;
  const pictures = item.images ?? [];
  return (
    <View className="py-1">
      <View className="flex-row items-center gap-2">
        <Icon color={color.mute} size={12} />
        <Text numberOfLines={1} className="flex-1 font-mono text-meta text-dim">
          {item.title}
        </Text>
      </View>
      {/* What the step handed back, when it handed back a picture. Shown
          whole rather than cropped — a screenshot is captured to be read,
          and a square of the middle of one says nothing. */}
      {pictures.length > 0 ? (
        <View className="mt-1.5 gap-1.5">
          {pictures.map((picture, i) => (
            <Image
              key={i}
              source={{ uri: `data:${picture.mediaType};base64,${picture.data}` }}
              resizeMode="contain"
              className="w-full rounded-md border border-line"
              style={{ height: 200 }}
            />
          ))}
        </View>
      ) : null}
    </View>
  );
}

/** Everything hangs off one hairline, so the work reads as attached to the turn. */
function Rail({ children }: { children: React.ReactNode }) {
  const { color } = useTheme();
  return (
    <View className="my-1 border-l pl-3" style={{ borderColor: color["line-soft"] }}>
      {children}
    </View>
  );
}

function Group({ items }: { items: Item[] }) {
  const { color } = useTheme();
  const [open, setOpen] = useState(false);
  return (
    <Rail>
      <Pressable onPress={() => setOpen((o) => !o)} className="flex-row items-center gap-2 py-1.5" hitSlop={6}>
        {open ? <ChevronDown color={color.mute} size={12} /> : <ChevronRight color={color.mute} size={12} />}
        <Text className="font-sans text-meta text-mute">{items.length} steps</Text>
      </Pressable>
      {open ? <View className="pb-1">{items.map((i) => <Tool key={i.id} item={i} />)}</View> : null}
    </Rail>
  );
}

function Thought({ item }: { item: Item }) {
  const [open, setOpen] = useState(false);
  return (
    <Pressable onPress={() => setOpen((o) => !o)} className="py-1.5">
      {open ? (
        <Text className="font-sans text-meta italic leading-[20px] text-mute">{item.text}</Text>
      ) : (
        <Text numberOfLines={1} className="font-sans text-meta italic text-mute">
          Thought for a moment
        </Text>
      )}
    </Pressable>
  );
}

function Edit({ item }: { item: Item }) {
  const { color } = useTheme();
  return (
    <Rail>
      <View className="flex-row items-center gap-2 py-1">
        <FileDiff color={color["kind-source"]} size={12} />
        <Text numberOfLines={1} className="flex-1 font-mono text-meta text-text">
          {item.title}
        </Text>
      </View>
      {item.output ? (
        <View className="mt-1">
          <Code text={item.output} tint />
        </View>
      ) : null}
    </Rail>
  );
}

function Said({ item }: { item: Item }) {
  const pictures = item.images ?? [];
  /* A raised card, and it does not run the full width — a message that fills
     the column reads as the agent's, which is the one thing this has to avoid. */
  return (
    <View className="my-2 items-end">
      {/* Who, when it was not the session's owner. A name and nothing else:
          the desk has room for a monogram in the gutter beside the card and a
          phone does not, so the one that survives the narrower column is the
          one that can be read. Absent on your own turns — the thing worth
          noticing is that somebody else spoke. */}
      {item.by ? <Text className="mb-1 mr-1 text-meta text-bone">{item.by.name}</Text> : null}
      <View className="max-w-[86%] rounded-said bg-raise px-3.5 py-2.5">
        {/* The fold has carried these since the beginning and nothing drew
            them: a screenshot sent from this app appeared on the desk and
            nowhere in the app that sent it. `base64` straight into `Image`,
            which is where they already are — there is no URL to fetch. */}
        {pictures.length > 0 ? (
          /* One picture gets the width and is shown whole — a screenshot is
             sent to be read, and cropping it to a square is the one thing
             that makes it useless. Several share the row as thumbnails,
             where the point is which ones rather than what is in them. */
          <View className={`flex-row flex-wrap gap-1.5 ${item.text ? "mb-2" : ""}`}>
            {pictures.map((picture, i) => (
              <Image
                key={i}
                source={{ uri: `data:${picture.mediaType};base64,${picture.data}` }}
                resizeMode={pictures.length === 1 ? "contain" : "cover"}
                className="rounded-md border border-line"
                style={pictures.length === 1 ? { width: "100%", height: 240 } : { width: 132, height: 132 }}
              />
            ))}
          </View>
        ) : null}
        {item.text ? <Text className="font-sans text-read text-bone">{item.text}</Text> : null}
      </View>
    </View>
  );
}

/**
 * Work handed to a subagent: its own rail, one level in.
 *
 * The phone used to draw the spawning call as a dead one-line step and then
 * interleave the subagent's own tool calls into the main rail, where they read
 * as though the agent you are talking to had made them — the exact thing the
 * `task` tag exists to prevent. Everything it did is in here now, with what it
 * came back with.
 */
function Delegated({
  item,
  items,
  tasks,
  onOpenSession,
}: {
  item: Item;
  items: Item[];
  tasks: Task[];
  /* Carried through to the card's own rows: a subagent that delegated in turn
     has its grandchildren's hand-backs in there, and they are relayed turns
     like any other. */
  onOpenSession: (id: string) => void;
}) {
  const { color } = useTheme();
  const [open, setOpen] = useState(false);
  const task = tasks.find((t) => t.item === item.id);
  const mine = task ? delegated(items, task.id) : [];
  const input = item.input as Record<string, unknown> | undefined;
  const description =
    task?.description ??
    (typeof input?.description === "string" ? input.description : undefined) ??
    "a subagent";
  const failed = task?.status === "Failed" || item.status === "Failed";
  const running = !task?.status && !item.status;

  return (
    <Rail>
      <Pressable onPress={() => setOpen((o) => !o)} className="py-1.5" hitSlop={6}>
        <View className="flex-row items-center gap-2">
          <Users color={failed ? color.brick : color.mute} size={12} />
          <Text className="font-sans text-meta text-mute">sent</Text>
          <Text
            numberOfLines={1}
            className={`flex-1 font-mono text-meta ${failed ? "text-brick" : "text-dim"}`}
          >
            {description}
          </Text>
          {open ? <ChevronDown color={color.mute} size={12} /> : <ChevronRight color={color.mute} size={12} />}
        </View>
        {/* What it is doing now, while it is still doing it. The card is shut
            by default, so this line is the only sign of life it has. */}
        {running && task?.progress ? (
          <Text numberOfLines={1} className="mt-0.5 pl-5 font-sans text-meta text-mute">
            {task.progress}
          </Text>
        ) : null}
      </Pressable>
      {open ? (
        <View className="pb-1 pl-1">
          {mine.length > 0 ? (
            fold(mine).map((row) => (
              <Line
                key={row.type === "group" ? row.id : row.item.id}
                row={row}
                onOpenSession={onOpenSession}
              />
            ))
          ) : null}
          {task?.summary ? (
            <View className="mt-1.5 border-l pl-2.5" style={{ borderColor: color["line-soft"] }}>
              <Prose text={task.summary} />
            </View>
          ) : null}
          {mine.length === 0 && !task?.summary ? (
            <Text className="font-sans text-meta text-mute">Nothing back yet.</Text>
          ) : null}
        </View>
      ) : null}
    </Rail>
  );
}

/**
 * A message from another agent, which arrived as a message from you.
 *
 * A child's hand-back, a child's check-in and a lead's steer all reach an
 * agent as a *user* turn, because that is the only thing an agent reads as
 * input. So without this they draw as `Said` — your own raised card — with the
 * control plane's `⟦ft:handback:…⟧` mark as their first line: the wrong author,
 * over a line of punctuation nobody can read. The desk has drawn them as cards
 * from the other agent since they existed; this is that card.
 *
 * Shut by default, like `Delegated` and for the same reason: a hand-back is
 * somebody's whole report and three of them at full height is a screen of
 * another workspace's conversation. The name is a way into that workspace.
 *
 * **The preview is on its own line, which is where this parts company with the
 * desk.** There it sits in the row, after the name and the label, because a
 * window has the width for all three. At 390 the name alone is most of the
 * row — `truncate` on everything only means three things are unreadable
 * instead of one — so the first line of the body goes underneath, the way
 * `Delegated` draws what a subagent is doing now.
 */
function Relayed({ relay, onOpenSession }: { relay: Relay; onOpenSession: (id: string) => void }) {
  const { color } = useTheme();
  const [open, setOpen] = useState(false);
  // A hand-back and a check-in both come *in* from a child; a steer goes out.
  const incoming = relay.kind === "handback" || relay.kind === "update";
  const tone =
    relay.kind === "handback"
      ? { border: "border-sage-deep", icon: color.sage, label: "handed back" }
      : relay.kind === "update"
        ? { border: "border-slate-deep", icon: color.slate, label: "checked in" }
        : { border: "border-slate-deep", icon: color.slate, label: "steered" };
  const preview = relay.body.split("\n").find((l) => l.trim())?.trim() ?? "";
  const Direction = incoming ? CornerDownLeft : CornerUpRight;

  return (
    <View className={`my-2 border-l-2 pl-3 ${tone.border}`}>
      <Pressable onPress={() => setOpen((o) => !o)} className="flex-row items-center gap-2 py-2" hitSlop={6}>
        {open ? <ChevronDown color={color.mute} size={12} /> : <ChevronRight color={color.mute} size={12} />}
        <Direction color={tone.icon} size={13} />
        {/* The other workspace, and a way into it. Its own tap target inside
            the row's — allowed, and the inner one wins — which is the one
            place this needs more care than the desk: a mis-aimed tap on a
            phone should fold the card, never navigate away from the
            conversation you are reading. So the name is kept to what it
            needs and the rest of the row is the fold. */}
        <Pressable onPress={() => onOpenSession(relay.id)} className="shrink" hitSlop={8}>
          <Text numberOfLines={1} className="font-mono text-meta text-bone underline">
            {relay.name}
          </Text>
        </Pressable>
        <Text className="shrink-0 font-sans text-meta text-mute">{tone.label}</Text>
      </Pressable>
      {open ? (
        <View className="pb-1">
          <Prose text={relay.body} />
        </View>
      ) : preview ? (
        <Text numberOfLines={1} className="pb-2 pl-5 font-sans text-meta text-dim">
          {preview}
        </Text>
      ) : null}
    </View>
  );
}

function Line({
  row,
  items,
  tasks,
  onOpenSession,
}: {
  row: Row;
  items?: Item[];
  tasks?: Task[];
  onOpenSession: (id: string) => void;
}) {
  if (row.type === "group") return <Group items={row.items} />;
  const item = row.item;
  switch (item.kind) {
    case "SubagentCall":
      return <Delegated item={item} items={items ?? []} tasks={tasks ?? []} onOpenSession={onOpenSession} />;
    case "UserMessage": {
      /* A result a child handed back, a child's check-in, or a steer from a
         lead. All three arrive as a user turn — the only thing an agent reads
         as input — so without this they draw as a card from you. Usually one;
         a lead that was mid-turn when several children reported gets them
         joined into a single turn, so there can be more. Each is its own
         subview, which the fragment is what keeps true — see `Transcript`. */
      const relayed = relays(item.text);
      if (relayed.length > 0) {
        return (
          <>
            {relayed.map((r, i) => (
              <Relayed key={`${r.id}:${i}`} relay={r} onOpenSession={onOpenSession} />
            ))}
          </>
        );
      }
      return <Said item={item} />;
    }
    case "AssistantMessage":
      return (
        <View className="my-2">
          <Prose text={item.text} />
        </View>
      );
    case "Reasoning":
      return <Thought item={item} />;
    case "FileChange":
      return <Edit item={item} />;
    default:
      return (
        <Rail>
          <Tool item={item} />
        </Rail>
      );
  }
}

/**
 * The rhythm each of the three positions asks for.
 *
 * `ArtifactCard` carries no vertical margin of its own — the library's grid
 * sets its own gaps and these three set theirs, which is the only way one
 * component fits both. Inline it is 12pt each side, which with the 4pt a rail
 * row carries is 16pt clear: more than the 8pt between steps, less than the
 * gap between turns, so the card belongs to the work above it instead of
 * detaching from it.
 *
 * Only `before` has no top margin of its own: the line above it carries that,
 * and the line is drawn once however many cards are up there.
 */
const ROOM = {
  inline: "my-3 border-l pl-3",
  before: "mb-5",
  end: "mt-4",
} as const;

/**
 * An artifact's card, in whichever of the three places `place` sent it.
 *
 * **Inline, it hangs off the hairline rail**, like the rest of what a turn
 * did. This is where the phone parts company with the desk deliberately: the
 * desk draws tool work at the gutter, so it has no rail for a card to cut.
 * Drawn plain at this width the poster runs out to both edges, crosses the
 * hairline that the edit above and the folded run below both hang from, and
 * the group under it reads as attached to the card rather than to the turn.
 * On the rail it takes the same 12pt indent as everything else that turn did —
 * and it cannot be read as the agent's own illustration, because the agent's
 * prose and the screenshots it pastes both start at the gutter.
 *
 * **416pt wide at most**, which is the desk's own `max-w-[26rem]`. Nothing
 * changes at phone width; it stops a poster being 316pt tall — a third of the
 * screen, for one card — on the Duo's inner display at 951.
 */
function Poster({
  artifact,
  where,
  onOpen,
}: {
  artifact: Artifact;
  where: keyof typeof ROOM;
  onOpen: (id: string) => void;
}) {
  const { color } = useTheme();
  return (
    <View
      className={ROOM[where]}
      style={where === "inline" ? { borderColor: color["line-soft"] } : undefined}
    >
      <View className="max-w-[416px]">
        <ArtifactCard artifact={artifact} onOpen={() => onOpen(artifact.id)} />
      </View>
    </View>
  );
}

/**
 * The rows are flat subviews, and everything above them is exactly one.
 *
 * The transcript grows at the top as well as the bottom, and the scroller
 * above it keeps somebody's place through that with
 * `maintainVisibleContentPosition` — which anchors on a *direct subview* of
 * the scroll content and shifts the offset by however far that same view
 * moved. Two halves of the bargain, and both are kept here:
 *
 * - **Every row is its own subview.** Wrapped in a `View`, the rows were one
 *   subview's children rather than subviews, so prepending moved everything
 *   inside a box whose own origin never changed: nothing to anchor on. Hence
 *   the fragment, and the `Fragment` around each row — which pairs a row with
 *   whatever card was published at it without putting a box around either.
 * - **Everything above the first row is one subview**, so the scroller can be
 *   told never to anchor there. History is inserted *below* all of it, so a
 *   leading view never moves, and anchoring on one computes a correction of
 *   zero — the reader keeps the offset and the whole page lands on top of
 *   them. Measured: a card above the window, which is tall and sits exactly
 *   where somebody scrolls to ask for history, threw the rows down by 6,800pt
 *   and cascaded five more pages in. The branch line, the bring-up and the
 *   history spinner are all the same hazard, smaller. So they go in the one
 *   box with the cards, the caller passes them as `lead`, and the scroller
 *   says `minIndexForVisible: 1`: never anchor above the transcript, always
 *   anchor on a row. Keeping it to one box is what keeps that index true
 *   whichever of those leading things is on screen.
 */
export function Transcript({
  items,
  tasks = [],
  artifacts,
  lead,
  onOpenArtifact,
  onOpenSession,
}: {
  items: Item[];
  tasks?: Task[];
  /**
   * The artifacts this session published — not its family's.
   *
   * Required rather than defaulted, and the caller narrows the set: a
   * subagent's `firstSeenLine` is a position in a different log, and a
   * transcript handed the whole family would anchor it somewhere arbitrary
   * and confident. See the filter in `app/workspace/[id].tsx`.
   */
  artifacts: Artifact[];
  /**
   * Whatever the screen draws above the transcript — the branch, the bring-up,
   * the history spinner, why there is nothing to read. Passed in rather than
   * drawn by the caller so it lands in the same box as the cards above the
   * window: one leading subview, which is what `minIndexForVisible: 1` on the
   * scroller means. See above.
   */
  lead?: React.ReactNode;
  onOpenArtifact: (id: string) => void;
  /**
   * Opening the workspace a relayed message came from — the child that handed
   * back, or the lead that steered. The same route the Workspaces list and the
   * Overview's team rows push, addressed by session rather than by workspace.
   */
  onOpenSession: (id: string) => void;
}) {
  /* The main rail only: a subagent's work belongs to the card that owns it,
     and drawing it here as well put the same command on the screen twice. */
  const rows = fold(mainline(items));
  const placed = place(rows, artifacts);

  return (
    <>
      {/* The one leading subview. `collapsable={false}` because a `View` that
          only lays its children out is flattened away, and a flattened box is
          four subviews again and the wrong index to start counting from. */}
      <View testID="transcript-lead" collapsable={false}>
        {lead}

        {/* Published before anything on screen, so above the transcript rather
            than below it: the window is the last few exchanges, and an artifact
            older than all of them is not the newest thing that happened.

            With one line to say so. Above the oldest message and under the
            request for earlier history, a poster with no word on it reads as
            pinned — or as the newest thing at the top of a reversed list. Said
            once rather than per card, and only for this position: once a card
            moves inline the position says it. */}
        {placed.before.length > 0 ? (
          <Text className="mb-2 mt-4 font-sans text-meta text-mute">
            Published before the messages below.
          </Text>
        ) : null}
        {placed.before.map((artifact) => (
          <Poster key={artifact.id} artifact={artifact} where="before" onOpen={onOpenArtifact} />
        ))}
      </View>

      {rows.map((row, i) => (
        <Fragment key={row.type === "group" ? row.id : row.item.id}>
          <Line row={row} items={items} tasks={tasks} onOpenSession={onOpenSession} />
          {(placed.at.get(i) ?? []).map((artifact) => (
            <Poster key={artifact.id} artifact={artifact} where="inline" onOpen={onOpenArtifact} />
          ))}
        </Fragment>
      ))}

      {/* The ones with nowhere to go: no line on the row, or no transcript to
          anchor against. The second of those is why this component is drawn
          even when `items` is empty — an artifact outlives the workspace that
          made it, so a session whose conversation has gone, or has not
          arrived, still has its cards to show. */}
      {placed.loose.map((artifact) => (
        <Poster key={artifact.id} artifact={artifact} where="end" onOpen={onOpenArtifact} />
      ))}
    </>
  );
}
