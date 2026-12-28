/**
 * The composer on the home, and the shelf of decisions above it.
 *
 * **This is what `/new` used to be.** The desk merged its new-workspace form
 * into the home composer and the phone follows: the screen the `+` opened is
 * the screen you are already on, so the `+` goes with it. A six-field form was
 * the wrong shape for the thing it was asking — *what should we work on* — and
 * on a phone it was a page of pickers between you and a sentence.
 *
 * What is left is the sentence, and a **shelf** carrying only the decisions
 * that are genuinely unmade: which repository, which machine, and which
 * project the work is filed into. They sit on the page *above* the card, which
 * is where the desk puts them, and they scroll — three chips do not fit 390
 * and which three is the server's business. There is no shelf inside a workspace: those choices are settled
 * there, and furniture repeating them implies they are still open.
 *
 * `/new` is still a route, because a task seeds it with a key and a URL and
 * the shelf has nowhere to put those. **Nothing links to it from here**, and
 * that sentence was aspirational for a release: the `host` chip, the two picks
 * and the send button all pushed the form, so the modal was not an edge case
 * — it was the whole start flow wearing a composer as a façade. Every control
 * on this box now resolves in place and the send button creates the session.
 *
 * **Nothing links to it from anywhere now.** `(tabs)/tasks.tsx` was the one
 * thing that still opened the form, and the Tasks tab has gone — the task
 * tracker was taken out of view on every client, which `(tabs)/_layout.tsx`
 * carries in full. The form is kept rather than deleted, like the tab's own
 * screen and like the desk's: this is a removal of doors, and the route still
 * answers for an address somebody typed or a notification somebody kept. What
 * it is *for* is the question the tracker's full removal settles, and that is
 * specified separately.
 *
 * ## Where the shelf ends and the picks begin
 *
 * The shelf carries **where** the work happens — a repository, a machine, and
 * the project it is filed under. The picks, inside the card, carry **what does
 * it** — the team or profile, then the run: engine, account, model, effort,
 * permissions. That lines up one for one with the desk's footer bar, and it is
 * why a persona is a pick rather than a chip: a persona is not a place, and
 * putting it on the shelf would separate it from the engine it pins.
 *
 * A **project** is a place, which is why it is the third chip rather than a
 * third pick, and it is the case the scrolling was already for.
 *
 * ## It moves with the keyboard, not after it
 *
 * `KeyboardStickyView` reads the keyboard's real frame every frame on the UI
 * thread, which is what `Composer` already does inside a workspace. **This box
 * did not, and that was a defect rather than an omission of polish**: on the
 * Duo's front panel the keyboard's top edge is at 376 and this sat at 578–672,
 * so it was completely covered and you could not see what you were typing.
 * Not a space problem — there was room at 280–376, which is where it goes now.
 *
 * `offset={{ closed: 0, opened: 0 }}`, the same as `Composer`, because the
 * composer **sits on the keyboard rather than on the home indicator**: the
 * bottom inset belongs to the indicator and the keyboard covers it, so holding
 * that 34pt open once the keys are up leaves a band of nothing between the box
 * and the keyboard — which `STYLE.md` names as the clearest tell that a layout
 * was written for a browser.
 *
 * ## The send control is whatever comes next
 *
 * Empty, it is the microphone — saying something is the alternative to typing
 * it, not an extra control competing for the same corner. With words in it,
 * send. That rule is `Composer`'s and this keeps it, because a person moving
 * between the two boxes should not have to learn a second one.
 *
 * ## Drag it down to put it away
 *
 * `Composer`'s header calls its three ways out — sending, blurring, dragging
 * it down — *because a card you cannot put away is a trap*. This box had two
 * of them. It sends, and a tap on the page behind it blurs the field, because
 * the home's scroller carries `keyboardShouldPersistTaps="handled"`.
 *
 * The missing one is the one that matters, and the reason is the tab bar.
 * It is the system's, at the foot of the screen, and the keyboard covers it
 * whole — so with the keys up, the only way off the home is a tap on a patch
 * of page that advertises nothing. Somebody who reaches for the gesture
 * instead, which is what people do, finds a screen they cannot leave. That is
 * how this was reported: not as a control misbehaving, as the app being
 * stuck.
 *
 * So the drag is `Composer`'s, down to the numbers — they live in
 * `controls.ts` so the two boxes cannot drift apart, which is what happened
 * the first time they were written out in one file only.
 *
 * **A dismissal and not a mode.** What you typed is kept: the draft belongs
 * to the home screen rather than to this component, so putting the keyboard
 * away does not touch it and touching the box again carries on. `Composer`
 * needs a `stowed` flag to say the same thing, because there the draft is
 * what holds the card open; **the home's box is the card always** — see
 * below — so there is nothing for a flag to gate and the blur is the whole
 * of it.
 *
 * **And it sends.** The box used to hand what you typed to `/new` as a title;
 * it now creates the workspace and the sentence travels with it as the first
 * prompt, which is what the desk does. A filled ↑ that does not send is the
 * single most surprising control a phone can draw, and this was the only
 * place in the app that drew one. See the head of `app/new.tsx`, which
 * carries the rest of that argument and the half of it that did not change.
 */
import { useMemo, useRef, useState } from "react";
import { ActivityIndicator, Keyboard, Pressable, ScrollView, Text, TextInput, View } from "react-native";
/* See the note in `app/workspace/[id].tsx`: 0.88 wants the instance type on a ref. */
import type { TextInputInstance } from "react-native";
import {
  ArrowUp,
  ChevronDown,
  FolderGit2,
  Layers,
  Mic,
  Monitor,
  Paperclip,
  Sparkles,
  UserRound,
} from "lucide-react-native";
import { Gesture, GestureDetector } from "react-native-gesture-handler";
import { KeyboardStickyView } from "react-native-keyboard-controller";
import * as Haptics from "expo-haptics";
import type { Agent } from "~/api/generated/model";
import { AgentMark } from "~/ui/AgentMark";
import { STOW_SLOP, dragBelongsToBox, putsAway } from "~/ui/controls";
import { useTheme } from "~/design/theme";
import { size } from "~/design/tokens.generated";

/**
 * One still-open choice about what will run.
 *
 * It was `{ id: "agent" | "model" }` with a bare `onPress`, which is as much
 * as a control that pushed a form needed to know. A control that resolves in
 * place has to say what it resolved *to*: hence the glyph, which carries an
 * engine's mark when there is one, and `set`, which is how *a profile is in
 * force* is legible without opening anything.
 */
export type Pick_ = {
  id: string;
  /**
   * The mark on the left. An `Agent` draws that engine's own mark; `person` is
   * the unset profile, which is a choice rather than a blank; `none` is a
   * control whose subject this server has not named yet.
   */
  glyph: Agent | "person" | "none";
  label: string;
  /**
   * Chosen rather than resolved. `bone` against `dim` — the desk's `data-set`
   * said in weight, which is the only way a phone has to say it.
   */
  set?: boolean;
  /**
   * Shown, not chosen: something upstream decided it. No chevron and no
   * press, because a control that looks like one and refuses is worse than a
   * sentence.
   *
   * Nothing on the home sets this yet — the lock that exists today is the
   * Agent row *inside* `RunSheet`, where a profile's pinned engine lands. The
   * slot is here because whether a pick is a control is a property of the
   * pick, not of the sheet behind it.
   */
  locked?: boolean;
  onPress: () => void;
};

/**
 * Why the composer cannot send, said once, between the shelf and the card.
 *
 * Which is where the desk puts `create.isError`. **Brick for a failure and
 * dim for an absence** — a machine that is not there has not failed, and
 * `STYLE.md` makes that distinction load-bearing. Neither is ember: ember
 * answers *is an agent waiting on you*, and this is a thing you have not done
 * yet.
 *
 * Nothing goes *under* the box. The bottom of the screen belongs to the
 * message.
 */
export type Notice = { tone: "brick" | "dim"; say: string };

export type Chip = {
  id: string;
  label: string;
  icon: "repo" | "host" | "project";
  /** Nothing chosen yet, and choosing is the point. Outlined, not filled. */
  want?: boolean;
  onPress: () => void;
};

export function Shelf({ chips }: { chips: Chip[] }) {
  const { color } = useTheme();
  if (chips.length === 0) return null;
  return (
    <ScrollView
      horizontal
      showsHorizontalScrollIndicator={false}
      keyboardShouldPersistTaps="handled"
      contentContainerStyle={{ paddingHorizontal: 14, gap: 8, paddingBottom: 10 }}
    >
      {chips.map((c) => {
        /* `Layers` for a project, which is the desk's own glyph for it: the
           one that means a group of things and not the one that means
           people. */
        const Icon = c.icon === "repo" ? FolderGit2 : c.icon === "host" ? Monitor : Layers;
        return (
          <Pressable
            key={c.id}
            testID={`shelf-${c.id}`}
            onPress={c.onPress}
            className={`h-10 flex-row items-center gap-2 rounded-full px-3.5 ${
              c.want ? "border border-line" : "bg-raise"
            }`}
            android_ripple={{ color: color.overlay }}
          >
            <Icon color={c.want ? color.dim : color.text} size={15} />
            <Text
              numberOfLines={1}
              className={`font-sans ${c.want ? "text-dim" : "text-text"}`}
              style={{ fontSize: size.body }}
            >
              {c.label}
            </Text>
            <ChevronDown color={color.mute} size={13} />
          </Pressable>
        );
      })}
    </ScrollView>
  );
}

export function StartBox({
  value,
  onChange,
  onStart,
  starting,
  ready,
  chips,
  picks,
  notice,
  onDictate,
  onAttach,
}: {
  value: string;
  onChange: (next: string) => void;
  onStart: () => void;
  starting?: boolean;
  /**
   * Whether the workspace could actually be made.
   *
   * The ↑ appears as soon as there are words — that rule is the composer's and
   * it does not bend — but it is live only when there is a machine, an agent
   * it can run and an account to spend. Otherwise it is `overlay` and the
   * notice above says which of the three is missing, so a dead button is
   * never the only thing on screen explaining itself.
   */
  ready?: boolean;
  chips: Chip[];
  /** What the session will run, while that is still unsettled. */
  picks: Pick_[];
  /** Why it will not send, when it will not. */
  notice?: Notice | null;
  onDictate?: () => void;
  onAttach?: () => void;
}) {
  const { color } = useTheme();
  const typed = value.trim().length > 0;
  const live = ready !== false;
  const field = useRef<TextInputInstance>(null);

  /**
   * Put it away, with the words still in it.
   *
   * Both halves are needed and neither is redundant: `blur` lets the field
   * know it lost focus, and `Keyboard.dismiss` is what actually takes the
   * keys down on Android, where blurring a field does not.
   *
   * Nothing else closes, unlike `Composer` — the sheets this box opens are
   * root-level `Modal`s drawn by the home screen, and the card is behind
   * them, so a drag cannot reach this while one is up.
   *
   * **Whatever this does, it must read nothing that changes.** The gesture
   * that calls it is `useMemo`'d over `[scrolling, dragWins]`, so it closes
   * over the `put` that existed when the drag was last built — correct only
   * while this touches refs and state *setters*, both stable for the life of
   * the component. Add a read of a state *value* here and the drag keeps the
   * first one it ever saw: a stale closure `tsc` cannot see, that every rule
   * in `put-away-wiring.test.ts` passes over, and that surfaces as a drag
   * doing something subtly out of date. If this has to read changing state,
   * hold the current one in a ref rather than adding `put` to that list — an
   * inline arrow is a new function every render and would rebuild the gesture
   * on each one.
   */
  const put = () => {
    field.current?.blur();
    Keyboard.dismiss();
  };

  /**
   * The field's own scrolling, named so the drag can outrank it.
   *
   * A `multiline` `TextInput` is a `UITextView`, which is a `UIScrollView`,
   * and once it has anything to scroll its pan claims a downward drag about
   * fourteen points in and cancels ours. That is not a theory: with the
   * gesture traced, a drag begun on the field reported two touch-moves, 14pt
   * of travel and a cancel; the identical drag begun 34pt lower — on the
   * controls row, off the field — reported twenty-nine moves, 266pt, and put
   * the box away.
   *
   * This box's field is in that state from the first character, because it
   * has no padding of its own and sits exactly as tall as its text. So the
   * drag did not merely misbehave here, it could not be started from the one
   * part of the box a thumb is already on.
   */
  const scrolling = useMemo(() => Gesture.Native(), []);

  /**
   * Whether the drag outranks the field right now.
   *
   * `true` until the draft is scrolled, which is every draft that fits —
   * `onScroll` does not fire on a field with nothing to scroll. Held as the
   * answer rather than as the offset so that scrolling a long draft is one
   * re-render at the moment the answer changes, not one per frame.
   */
  const [dragWins, setDragWins] = useState(true);

  const drag = useMemo(() => {
    const pan = Gesture.Pan()
    .activeOffsetY(STOW_SLOP)
    .failOffsetY(-STOW_SLOP)
    .onEnd((e) => {
      if (!putsAway(e)) return;
      Haptics.selectionAsync();
      put();
    })
    /**
     * **A downward drag on the box is the box's.** The field waits for this
     * to fail before it scrolls, which is what makes the way out work at any
     * length of draft rather than only while the box is small enough.
     *
     * What it costs, which is real: with more than six lines written, pulling
     * *down* inside the text puts the box away instead of scrolling back up
     * to the top of it. Pulling up still scrolls — `failOffsetY` gives an
     * upward drag away before this ever claims it — and the draft is kept, so
     * touching the box again brings all of it back. A way out that stops
     * working once you have written a lot is the trap this change is about.
     */
    .runOnJS(true);
    /**
     * **At the top of the draft the drag is the box's; below it, the
     * draft's.** `dragBelongsToBox` has the argument and the test.
     *
     * The relation has to be set before the finger lands, which is why it is
     * a rebuild rather than a check inside `onEnd`: by the time the gesture
     * could ask, the field has already taken the touch. `dragWins` only
     * changes when a draft is scrolled, so this never rebuilds under a
     * gesture that is already running.
     */
    return dragWins ? pan.blocksExternalGesture(scrolling) : pan;
    /* The list holds no `put`. See `put` itself for what that assumes and
       what to do instead if it stops being true. */
  }, [scrolling, dragWins]);

  return (
    /* `flex:none` under a `flex:1` scroller is the whole mechanism: the
       sections take what is left and the box does not move. It is pinned, so
       it is outside the scroller and its height does not reflow at any pose. */
    <KeyboardStickyView offset={{ closed: 0, opened: 0 }}>
      <View
        className="pb-1.5"
        style={{
          flexShrink: 0,
          /* The drawing gives the composer `z-index: 20`, and on the Duo's
             front panel it is load-bearing rather than cosmetic: the system's
             floating tab bar declares a container the full size of the screen,
             and without a stacking order of its own the composer and its shelf
             fall behind it — they draw correctly and then cannot be reached, by
             a finger or by VoiceOver. */
          zIndex: 20,
        }}
      >
        <Shelf chips={chips} />

        {/* Between the shelf and the card, and only once there is something
            to send: it answers *why can't I send this* rather than
            announcing itself at rest. */}
        {notice && typed ? (
          <Text
            testID="start-notice"
            className={`pb-2 font-sans ${notice.tone === "brick" ? "text-brick" : "text-dim"}`}
            /* 18, between the shelf's 14 and the card's 24, so the line sits
               under the chips and over the box rather than with either. */
            style={{ paddingHorizontal: 18, fontSize: size.meta, lineHeight: size.meta * 1.5 }}
          >
            {notice.say}
          </Text>
        ) : null}

        {/* The card is what the drag is on, and the shelf above it is not —
            the chips scroll sideways and `Composer` keeps whatever it hangs
            above itself outside the detector for the same reason. */}
        <GestureDetector gesture={drag}>
        <View
          /**
           * **The home's box is the card, always.** The workspace composer is a
           * pill at rest and a card to write in, because there a conversation is
           * the screen and the box is furniture until you reach for it. Here the
           * box *is* the screen's purpose — the drawing has it open at every one
           * of the seven home states — so it does not morph and there is nothing
           * to morph from.
           */
          className="mx-3 gap-3 rounded-box bg-float px-3 pb-2.5 pt-4"
          style={{
            /* Lit from above. React Native has no inset shadow, so per-side
               border colours say the same thing in one hairline — the box reads
               as raised rather than as a rectangle of a slightly different
               grey, with no gradient and no new native module. */
            borderTopWidth: 1,
            borderTopColor: color.line,
            borderLeftWidth: 1,
            borderRightWidth: 1,
            borderBottomWidth: 1,
            borderLeftColor: color["line-soft"],
            borderRightColor: color["line-soft"],
            borderBottomColor: color["line-soft"],
            shadowColor: "#000",
            shadowOpacity: 0.18,
            shadowRadius: 20,
            shadowOffset: { width: 0, height: 10 },
          }}
        >
          {/* The field is wrapped so the drag above can name what it
              outranks. Nothing else about it changes. */}
          <GestureDetector gesture={scrolling}>
          <TextInput
            testID="start-text"
            ref={field}
            value={value}
            onChangeText={onChange}
            /* Where the draft is scrolled to, which decides whose drag it is.
               Both platforms report `contentOffset`; Android omits
               `contentSize` from the event and nothing here wants it. */
            onScroll={(e) => setDragWins(dragBelongsToBox({ offsetY: e.nativeEvent.contentOffset.y }))}
            placeholder="Start something new…"
            placeholderTextColor={color.mute}
            /* `⏎` is a newline and the button sends. Inverting that on a phone
               loses half the messages people write. */
            multiline
            className="px-1.5 font-sans text-bone"
            style={{ fontSize: size.read, maxHeight: size.read * 1.6 * 6, paddingTop: 0, paddingBottom: 0 }}
          />
          </GestureDetector>

          <View className="flex-row items-center gap-1.5">
            <Pressable
              testID="start-attach"
              onPress={onAttach}
              className="h-10 w-10 items-center justify-center rounded-full"
              hitSlop={6}
            >
              <Paperclip color={color.mute} size={19} />
            </Pressable>

            {/* The decisions that are still open, and **the row scrolls**: two
                pickers do not fit beside a paperclip and a send button at 390,
                and which pickers exist is not ours to fix at two. They open a
                sheet each and resolve in place — drawn as what they are rather
                than as a control that does nothing, which is what these were
                on the desk for a while and what they were here until the
                sheets existed. */}
            <ScrollView
              horizontal
              showsHorizontalScrollIndicator={false}
              keyboardShouldPersistTaps="handled"
              className="min-w-0 flex-1"
              contentContainerStyle={{ gap: 2, alignItems: "center" }}
            >
              {picks.map((pick) => (
                <Pressable
                  key={pick.id}
                  testID={`start-pick-${pick.id}`}
                  disabled={pick.locked}
                  onPress={pick.onPress}
                  className="h-[34px] max-w-[190px] flex-row items-center gap-1.5 px-1.5"
                >
                  {pick.glyph === "person" ? (
                    <UserRound color={pick.set ? color.bone : color.mute} size={14} />
                  ) : pick.glyph === "none" ? (
                    <Sparkles color={color.mute} size={14} />
                  ) : (
                    <AgentMark agent={pick.glyph} size={14} tone={pick.set ? color.bone : color.mute} />
                  )}
                  <Text
                    numberOfLines={1}
                    className={`font-sans ${pick.set ? "text-bone" : "text-dim"}`}
                    style={{ fontSize: size.ui }}
                  >
                    {pick.label}
                  </Text>
                  {pick.locked ? null : <ChevronDown color={color.mute} size={13} />}
                </Pressable>
              ))}
            </ScrollView>

            {starting ? (
              <View className="h-10 w-10 items-center justify-center">
                <ActivityIndicator color={color.mute} />
              </View>
            ) : typed ? (
              <Pressable
                testID="start-send"
                disabled={!live}
                onPress={() => {
                  Haptics.impactAsync(Haptics.ImpactFeedbackStyle.Medium);
                  onStart();
                }}
                className={`h-10 w-10 items-center justify-center rounded-full ${live ? "bg-bone" : "bg-overlay"}`}
                hitSlop={6}
              >
                <ArrowUp color={live ? color.ground : color.mute} size={20} />
              </Pressable>
            ) : (
              <Pressable
                testID="start-dictate"
                onPress={onDictate}
                className="h-10 w-10 items-center justify-center rounded-full"
                hitSlop={6}
              >
                <Mic color={color.mute} size={19} />
              </Pressable>
            )}
          </View>
        </View>
        </GestureDetector>
      </View>
    </KeyboardStickyView>
  );
}
