/**
 * Saying something to the agent.
 *
 * The thing an app is judged on in the first ten seconds, so the behaviour is
 * spelled out rather than left to a library's defaults.
 *
 * ## It is two shapes, not one
 *
 * **At rest it is a pill** — one row, compact. It is furniture; the
 * conversation is the screen and the composer should not take a sixth of it to
 * say nothing.
 *
 * **Writing in it, it is a card** — the text gets lines of its own and the
 * controls drop to a second row. The desk says *the composer is the
 * second-heaviest object on the screen*; it is only the second-heaviest while
 * you are using it.
 *
 * The morph is one layout transition on the UI thread, not two components
 * swapped — the `TextInput` holds the same slot in the tree throughout, so
 * focus, selection and the keyboard never notice it happened. It keeps the
 * same inset from both edges in both shapes: sliding the card outward on focus
 * put two things in motion where one would do, and the extra 8pt bought
 * nothing you could read.
 *
 * ## Three ways out, because a card you cannot put away is a trap
 *
 * Sending, blurring, and **dragging it down**. The drag is the one people
 * reach for without being told, and it works with a draft in the box: the
 * words are kept and shown in the pill, and tapping brings them back.
 *
 * ## The rest
 *
 * - **It moves with the keyboard, not after it.** `KeyboardStickyView` reads
 *   the keyboard's real frame every frame on the UI thread.
 * - **It grows with the text**, smoothly — the measured content height drives
 *   an animated wrapper rather than the field itself, so the box eases open a
 *   line at a time without the caret ever jumping.
 * - **Six lines, then it scrolls.**
 * - **Enter is a newline; the button sends.** `⏎ send` is a hardware-keyboard
 *   convention and inverting it on a phone loses half the messages people
 *   write. `⌘⏎` sends when a hardware keyboard is attached.
 * - **The corner is stop while the agent works and the box is empty**, and
 *   send the moment there is something to send — the same button in the same
 *   place, because reaching for a different one while something is running is
 *   the wrong moment to make somebody aim. Written text outranking the
 *   running agent is where this parts company with the desk, which resolves
 *   it the other way: `⏎` is a newline here, so the corner is the only way a
 *   second message reaches a working agent. `cornerAction` in `controls.ts`
 *   has the whole of it.
 * - **Dictating replaces the controls with a wave**, and the words appear
 *   above it as they are heard. See `Waveform`.
 */
import { useEffect, useMemo, useRef, useState } from "react";
import { ActivityIndicator, Alert, Image, Keyboard, Platform, Pressable, ScrollView, Text, TextInput, View } from "react-native";
/* See the note in `app/workspace/[id].tsx`: 0.88 wants the instance type on a ref. */
import type { TextInputInstance } from "react-native";
import Animated, {
  Easing,
  LinearTransition,
  useAnimatedStyle,
  useSharedValue,
  withTiming,
} from "react-native-reanimated";
import { Gesture, GestureDetector } from "react-native-gesture-handler";
import { KeyboardStickyView, useReanimatedKeyboardAnimation } from "react-native-keyboard-controller";
import { useSafeAreaInsets } from "react-native-safe-area-context";
import * as Haptics from "expo-haptics";
import { ArrowUp, ChevronDown, Diamond, Mic, Paperclip, Plus, Square, X } from "lucide-react-native";
import type { Agent, Attached, Control, ControlKind, Usage } from "~/api/generated/model";
import { getSessionControlsQueryKey, useChooseControl, useSessionControls } from "~/api/generated/conversation/conversation";
import { Picker } from "~/ui/Picker";
import { ContextChip, ContextSheet } from "~/ui/limits/ContextStrip";
import { PlanChip, PlanSheet } from "~/ui/limits/PlanControl";
import { SkillSheet } from "~/ui/SkillSheet";
import { STOW_SLOP, cornerAction, dragBelongsToBox, planPick, putsAway, shownValue } from "~/ui/controls";
import { useSessionSkillIds } from "~/data";
import { chipLabel, chipShows } from "~/skills";
import { useQueryClient } from "@tanstack/react-query";
import { megabytes, type Picked } from "~/ui/attach";
import { AttachMenu } from "~/ui/AttachMenu";
import { Waveform } from "~/ui/Waveform";
import { useDictation } from "~/ui/useDictation";
import { takeDraft } from "~/workspace/draft";
import { radius, size } from "~/design/tokens.generated";
import { useTheme } from "~/design/theme";

/**
 * One line at rest, six before it scrolls.
 *
 * `--text-read` is 17px on a 1.6 lead; 26 is that, rounded to an even number
 * so six of them is a whole box. A chat box is the one place in the app that
 * is pure reading.
 */
const LINE = 26;
const LINES = 6;

/** What a multiline field needs above and below its text, per platform. */
const PAD = Platform.OS === "ios" ? 14 : 18;

/** `--ease-swift`, and the web build's duration — in-content motion. */
const SWIFT = { duration: 200, easing: Easing.bezier(0.16, 1, 0.3, 1) };

/* 26 at rest and 22 open, which is `--radius-pill` and `--radius-box`. These
   were 28 and 26 — a point and four points off the drawing, and off the only
   other composer in the app, because they were written here before the phone
   had a radius vocabulary to name them with. Read from the tokens rather than
   restated, so the two boxes cannot drift apart again. */
const PILL = radius.pill;
const CARD = radius.box;

/**
 * How far it sits from the edges, at rest and open.
 *
 * At rest it draws back and becomes an object on the page; writing in it, it
 * comes forward to meet the edges. That change is most of why the morph reads
 * as the box *stepping toward you* rather than merely growing — and it costs
 * nothing, because it rides the same shared value as the corner radius.
 */
const INSET_PILL = 30;
const INSET_CARD = 12;

/**
 * Big enough to hit without looking — and a size smaller at rest.
 *
 * The pill is furniture and should not be as tall as the card. Its height is
 * set by these buttons rather than by the text, so shrinking them by four
 * points is the only thing that actually shortens it.
 */
const TAP = "h-10 w-10 items-center justify-center rounded-full";
const TAP_REST = "h-9 w-9 items-center justify-center rounded-full";

export function Composer({
  sessionId,
  workspaceId,
  agent,
  acp = false,
  working,
  model,
  mode,
  usage,
  above,
  onRemember,
  onSend,
  onAttach,
  onInterrupt,
}: {
  /** Whose composer this is — the key a seeded draft was left under. */
  sessionId: string;
  /**
   * Which workspace's limit policy governs this conversation.
   *
   * **Its workspace's, never its own.** The two ids are the same string for a
   * workspace's own agent and different for a child started into its lead's
   * workspace, which is exactly the case the plan control exists for: a
   * delegated agent running out of allowance. Passed in rather than resolved
   * here, because this component holds a session id and the screen above it
   * holds the session.
   */
  workspaceId?: string | null;
  /**
   * Which agent is in there.
   *
   * Only the skills sheet reads it, and only to know which token budget the
   * meter is drawn against — `BUDGET` is per agent and a session metered
   * against the wrong one is told a selection fits that the agent will drop
   * whole. Not derived from `acp`, which is a different question about the
   * same field.
   */
  agent: Agent;
  acp?: boolean;
  working: boolean;
  /**
   * What the agent has said it is running.
   *
   * Absent until it says so, and drawn as absent rather than as a default:
   * "Opus 5" under a session running something else is a lie the picker tells
   * for as long as nobody speaks.
   */
  model?: string;
  mode?: string;
  /**
   * What the last finished turn reported about the model's own window.
   *
   * Absent until a turn has finished, and drawn as absent: see
   * `contextFigure`, which is where the decision not to draw lives.
   */
  usage?: Usage;
  /** What rides up with the composer — the approval card. */
  above?: React.ReactNode;
  /** Show a setting as chosen before the agent confirms it. */
  onRemember?: (of: "model" | "mode" | "effort", value: string) => void;
  onSend: (text: string, images: Attached[]) => void;
  /** A file for the workspace. Named in the message, not carried in it. */
  onAttach: (name: string, data: string) => Promise<void>;
  onInterrupt: () => void;
}) {
  const { color } = useTheme();
  const insets = useSafeAreaInsets();
  /* How far the keyboard is up, 0 to 1, on the UI thread. The composer's own
     bottom padding is the home indicator's — but only while the home
     indicator is visible. Once the keyboard covers it, holding the space open
     leaves a 34pt band of nothing between the box and the keys. */
  const { progress } = useReanimatedKeyboardAnimation();
  const rest = Math.max(insets.bottom, 8);
  const skirt = useAnimatedStyle(() => ({
    paddingBottom: rest - (rest - 8) * progress.value,
  }));
  const [text, setText] = useState("");
  const [focused, setFocused] = useState(false);
  /* Put away on purpose, with words still in the box. Cleared by touching it
     again, so the drag is a dismissal and not a mode. */
  const [stowed, setStowed] = useState(false);
  const [chips, setChips] = useState<Picked[]>([]);
  const [busy, setBusy] = useState(false);
  const [more, setMore] = useState(false);
  const field = useRef<TextInputInstance>(null);
  /** The draft dictation is sitting on top of, in case you cancel. */
  const before = useRef("");

  /**
   * The pickers, from the session rather than from a list kept here.
   *
   * Which settings exist is the agent's business — a Codex session offers
   * different ones from a Claude session, and an agent that has not said yet
   * offers none. The desk reads `session_controls` for exactly this reason
   * and so does this; the two rows were hard-coded `Pressable`s with no
   * `onPress` at all, which is to say they were a picture of a control.
   */
  const cache = useQueryClient();
  const controls = useSessionControls(sessionId, { query: { refetchInterval: acp ? 2000 : false } });
  const choose = useChooseControl();
  const [picking, setPicking] = useState<ControlKind | null>(null);
  /* What was just chosen, until the list is refetched and agrees. */
  const [chosen, setChosen] = useState<Partial<Record<string, string>>>({});

  /**
   * How many skills this session is reading, and the sheet that changes them.
   *
   * The chip is an indicator and the sheet is the control — the desk's words
   * for the same pair. The count is read from the server rather than kept
   * here, so a phone and a desk open on one session agree, and the chip is
   * **absent** until it has arrived rather than reading zero.
   */
  const [choosing, setChoosing] = useState(false);
  const skills = useSessionSkillIds(sessionId);

  /**
   * The two readings' sheets, opened from the strip and mounted at the root.
   *
   * **A `Modal` inside the control strip is clipped by it.** The strip is a
   * horizontal `ScrollView`, and a modal presented from inside one comes up
   * bounded by the scroller rather than by the screen: the plan sheet lost
   * everything after its first block and the context sheet opened to its
   * heading with the counts missing. Held here for the same reason
   * `choosing` is — `SkillSheet` has always been mounted out here while its
   * chip sits in the strip, and these two now follow it.
   */
  const [planOpen, setPlanOpen] = useState(false);
  const [contextOpen, setContextOpen] = useState(false);

  const offered: Control[] = controls.data ?? [];
  const inForce = (c: Control) => shownValue({ acp, control: c, chosen, model, mode });

  const pick = (kind: ControlKind, value: string) => {
    const plan = planPick({ acp, pending: choose.isPending, kind });
    if (plan.act === "ignore") return;
    if (acp) {
      Haptics.selectionAsync();
      setPicking(null);
      choose.mutate({ id: sessionId, data: { kind, value } }, {
        onError: (e) => Alert.alert("Setting not confirmed", e?.message ?? "Refresh the current configuration before retrying."),
        onSettled: () => cache.invalidateQueries({ queryKey: getSessionControlsQueryKey(sessionId) }),
      });
      return;
    }
    Haptics.selectionAsync();
    if (plan.optimistic) setChosen((was) => ({ ...was, [kind]: value }));
    if (plan.remember) onRemember?.(plan.remember, value);
    setPicking(null);
    choose.mutate(
      { id: sessionId, data: { kind, value } },
      {
        onSuccess: () => cache.invalidateQueries({ queryKey: getSessionControlsQueryKey(sessionId) }),
        onError: (e) => {
          // Put the label back rather than leave it claiming something the
          // agent never agreed to.
          setChosen((was) => ({ ...was, [kind]: undefined }));
          Alert.alert("That didn't change", e?.message ?? "The agent refused it.");
        },
      },
    );
  };

  const dictation = useDictation();
  const { listening } = dictation;

  const open = !stowed && (focused || text.length > 0 || chips.length > 0);

  const shape = useSharedValue(0);
  const skin = useAnimatedStyle(() => ({
    borderRadius: PILL + (CARD - PILL) * shape.value,
    marginHorizontal: INSET_PILL + (INSET_CARD - INSET_PILL) * shape.value,
  }));
  useEffect(() => {
    shape.value = withTiming(open ? 1 : 0, SWIFT);
  }, [open]);

  /* A workspace started from a task arrives with its issue waiting. Taken
     once, so coming back does not put it on top of what has since been
     typed. */
  useEffect(() => {
    const seeded = takeDraft(sessionId);
    if (seeded) setText(seeded);
  }, [sessionId]);

  /* What is being dictated goes into the box as it is heard, so it reads as
     writing rather than as waiting. */
  useEffect(() => {
    if (listening && dictation.heard) setText(dictation.heard);
  }, [listening, dictation.heard]);

  useEffect(() => {
    if (dictation.trouble) Alert.alert("Dictation", dictation.trouble);
  }, [dictation.trouble]);

  /**
   * Put it away, with the words still in it.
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
    setStowed(true);
    // Putting the composer away puts everything hanging off it away too.
    setMore(false);
  };

  /**
   * Drag it down to put it away.
   *
   * The gesture people reach for without being told. It keeps whatever is in
   * the box — a draft truncated into the pill is still there when you tap it.
   *
   * The thresholds are `controls.ts`'s rather than this file's, because the
   * home's `StartBox` is the same control somewhere else and has to answer a
   * finger the same way. They were spelled out here and nowhere else, which
   * is most of why that box shipped with no way out at all.
   */
  const scrolling = useMemo(() => Gesture.Native(), []);

  /** Whether the drag outranks the field. See `StartBox`, which says why. */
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
     * **A downward drag on the box is the box's**, and the field waits for
     * this to fail before it scrolls.
     *
     * Without that line this worked right up to the moment somebody wrote
     * six lines, and then stopped: a `multiline` `TextInput` is a
     * `UITextView`, which is a `UIScrollView`, and the instant it has
     * anything to scroll its own pan claims the drag about fourteen points
     * in. Measured, not assumed — a long draft and a pull downward left the
     * card open with the keyboard up, which is the trap this file's header
     * says it does not have. The home's `StartBox` was in that state from the
     * first character, which is how this was found.
     *
     * The cost is that pulling *down* through a long draft puts the composer
     * away rather than scrolling back to the top of it. Pulling up still
     * scrolls, because `failOffsetY` gives an upward drag away before this
     * claims it, and the words are kept either way.
     */
    .runOnJS(true);
    /**
     * **At the top of the draft the drag is the composer's; below it, the
     * draft's.** `dragBelongsToBox` has the argument and the test.
     *
     * Without the relation at all this stopped working the moment somebody
     * wrote six lines: a `multiline` `TextInput` is a `UITextView`, which is
     * a `UIScrollView`, and the instant it has anything to scroll its own pan
     * claims the drag about fourteen points in. Measured, not assumed — a
     * long draft and a pull downward left the card open with the keyboard up,
     * under a header that says this file has three ways out. With the
     * relation always on, the opposite went wrong: the pull-down somebody
     * uses to re-read the top of a long draft put the composer away instead.
     */
    return dragWins ? pan.blocksExternalGesture(scrolling) : pan;
    /* The list holds no `put`. See `put` itself for what that assumes and
       what to do instead if it stops being true. */
  }, [scrolling, dragWins]);

  const send = () => {
    const said = text.trim();
    const images: Attached[] = chips
      .filter((c): c is Extract<Picked, { kind: "image" }> => c.kind === "image")
      .map((c) => ({ data: c.data, mediaType: c.mediaType }));
    if (!said && images.length === 0) return;

    /* Stop listening before emptying the box, or the final transcript lands
       in a composer you have already sent. */
    if (listening) dictation.cancel();

    Haptics.impactAsync(Haptics.ImpactFeedbackStyle.Light);
    onSend(said, images);
    setText("");
    setChips([]);
    /* Sending is the end of your turn, so the composer goes back to being
       furniture rather than sitting open with a keyboard over the reply. */
    field.current?.blur();
    Keyboard.dismiss();
    setStowed(false);
  };

  const listen = () => {
    before.current = text;
    setStowed(false);
    setMore(false);
    /* The keyboard is in the way of a wave and of nothing else. */
    field.current?.blur();
    Keyboard.dismiss();
    Haptics.impactAsync(Haptics.ImpactFeedbackStyle.Light);
    void dictation.start();
  };

  const drop = () => {
    dictation.cancel();
    setText(before.current);
  };

  /** A file goes to the workspace now and is only named in the message. */
  const carry = async (run: () => Promise<Picked[]>) => {
    setBusy(true);
    try {
      const picked = await run();
      if (picked.length === 0) return;
      for (const one of picked) {
        if (one.kind === "file") await onAttach(one.name, one.data);
      }
      setChips((held) => [...held, ...picked]);
    } catch (e) {
      Alert.alert("That didn't attach", (e as Error)?.message ?? "It could not be read.");
    } finally {
      setBusy(false);
    }
  };

  /**
   * Rendered by calling these, not as `<Action />`.
   *
   * A component declared inside another component is a *new type* on every
   * render, so React unmounts and remounts its whole subtree. For a button
   * that is invisible waste; for the wave, whose trail and timer live in the
   * subtree, it would wipe the history ten times a second.
   */
  const fit = open ? TAP : TAP_REST;

  /* Decided in `controls.ts`, where it can be checked without a renderer and
     where the reason a phone answers the box before the agent is written
     down. An attached picture counts as written: it is a message with
     nothing typed, and send is what posts it. */
  const corner = cornerAction({ working, written: !!text.trim() || chips.length > 0 });

  const Action = () =>
    corner === "stop" ? (
      <Pressable testID="stop" onPress={onInterrupt} className={`${fit} bg-bone`} hitSlop={6}>
        <Square color={color.ground} size={13} fill={color.ground} />
      </Pressable>
    ) : corner === "send" ? (
      <Pressable testID="send" onPress={send} className={`${fit} bg-bone`} hitSlop={6}>
        <ArrowUp color={color.ground} size={20} />
      </Pressable>
    ) : (
      /* Nothing written and nothing running: the microphone is what the
         button is for. Saying something is the alternative to typing it, not
         an extra control competing for the same corner. */
      <Pressable testID="mic" onPress={listen} className={`${fit} bg-overlay`} hitSlop={6}>
        <Mic color={color.dim} size={19} />
      </Pressable>
    );

  const Attach = () => (
    <Pressable
      testID="attach"
      onPress={() => {
        Haptics.selectionAsync();
        setMore((m) => !m);
      }}
      className={fit}
      hitSlop={6}
      disabled={busy}
    >
      {busy ? <ActivityIndicator color={color.dim} size="small" /> : <Plus color={color.dim} size={22} />}
    </Pressable>
  );

  /** While it is listening, the controls are the wave and the two ways out. */
  const Hearing = () => (
    <View className="flex-row items-center gap-2">
      <Pressable testID="dictate-cancel" onPress={drop} className={`${TAP} bg-overlay`} hitSlop={6}>
        <X color={color.dim} size={18} />
      </Pressable>
      <Waveform level={dictation.level} />
      <Pressable testID="dictate-stop" onPress={dictation.stop} className={`${TAP} bg-overlay`} hitSlop={6}>
        <Square color={color.bone} size={13} fill={color.bone} />
      </Pressable>
      {text.trim() ? (
        <Pressable testID="send" onPress={send} className={`${TAP} bg-bone`} hitSlop={6}>
          <ArrowUp color={color.ground} size={20} />
        </Pressable>
      ) : null}
    </View>
  );

  return (
    <KeyboardStickyView offset={{ closed: 0, opened: 0 }}>
      {/* `z-index: 20`, as the drawing gives it. The system's floating tab
          bar declares a container the size of the whole screen on the Duo,
          and a composer with no stacking order of its own ends up behind it:
          it draws correctly and then cannot be reached, by a finger or by
          VoiceOver. The same line is on the home's `StartBox`. */}
      <Animated.View style={[{ paddingTop: 6, zIndex: 20 }, skirt]}>
        {above}

        {more ? <AttachMenu onPick={carry} onClose={() => setMore(false)} /> : null}

        <GestureDetector gesture={drag}>
          <Animated.View
            layout={LinearTransition.duration(200)}
            style={[
              {
                /* `--color-float`, not `--color-ground` and not `--color-raise`.
                   A floating surface's fill is the thing that separates it
                   from the page, and in dark it has to be: the shadow below
                   is `rgb(0 0 0 / .7)` over a 0.337%-luminance page, which
                   renders nothing. Filled with the page's own colour this
                   measured ΔE 0.00 against it — the most-used control in the
                   app, with an invisible edge. `float` is L* 11.42 against
                   the page's 3.04, a 1.18x jump in light.

                   In light it is the page's own white and the shadow does the
                   work, which is what a shadow is for. One token, both
                   answers. */
                backgroundColor: color.float,
                paddingHorizontal: 8,
                /* Roomier at rest, tighter once you are writing in it. The
                   card grows and the padding gives way at the same time,
                   which is most of what the morph actually feels like —
                   `LinearTransition` carries both on the UI thread. */
                paddingVertical: 8,
                /* Lit from above. The desk does this with
                   `--shadow-raise`'s `inset 0 1px 0 rgb(255 255 255 / 0.04)`;
                   React Native has no inset shadow, and per-side border
                   colours say the same thing in one hairline — `--color-line`
                   on top, `--color-line-soft` around the rest, so the edge
                   catches the light and the box reads as raised rather than
                   as a rectangle of a different grey. */
                borderWidth: 1,
                borderColor: color["line-soft"],
                borderTopColor: color.line,
                shadowColor: "#000",
                shadowOpacity: open ? 0.5 : 0,
                shadowRadius: 20,
                shadowOffset: { width: 0, height: 10 },
              },
              skin,
            ]}
          >
            {/* What is going with the message. A chip appears the moment you
                pick, so ten files read as ten things happening. */}
            {chips.length > 0 ? (
              <ScrollView horizontal showsHorizontalScrollIndicator={false} className="mb-2 px-1">
                <View className="flex-row gap-2">
                  {chips.map((c, i) => (
                    <View key={`${c.name}-${i}`} className="flex-row items-center gap-2 rounded-xl bg-overlay py-1.5 pl-1.5 pr-2.5">
                      {c.kind === "image" ? (
                        <Image source={{ uri: c.uri }} className="h-8 w-8 rounded-lg" />
                      ) : (
                        <View className="h-8 w-8 items-center justify-center rounded-lg bg-raise">
                          <Paperclip color={color.mute} size={14} />
                        </View>
                      )}
                      <View>
                        <Text numberOfLines={1} className="max-w-[120px] font-sans text-ui text-text">
                          {c.name}
                        </Text>
                        <Text className="font-sans text-micro text-mute">
                          {c.kind === "file" ? "in the workspace" : megabytes(c.bytes)}
                        </Text>
                      </View>
                      <Pressable onPress={() => setChips(chips.filter((_, j) => j !== i))} hitSlop={8}>
                        <X color={color.mute} size={14} />
                      </Pressable>
                    </View>
                  ))}
                </View>
              </ScrollView>
            ) : null}

            {listening ? (
              <>
                {/* The words so far, above the wave. Read-only: editing what
                    is still being revised would fight the recogniser. */}
                {text ? (
                  <Text
                    numberOfLines={6}
                    className="px-2.5 pb-2 font-sans text-bone"
                    style={{ fontSize: size.read, lineHeight: LINE }}
                  >
                    {text}
                  </Text>
                ) : null}
                {Hearing()}
              </>
            ) : (
              <>
                {/* Slot order never changes: the input is always the middle
                    child, so React keeps the same instance and focus survives
                    the morph. */}
                <View className={`flex-row ${open ? "items-end" : "items-center"}`}>
                  {!open ? Attach() : null}

                  {/* The field sizes itself.
                      It measured its own content and fed the answer back into
                      its own height until today, which deadlocks: once a
                      `TextInput` has an explicit height, iOS reports that
                      height as its `contentSize`, the measurement can never
                      exceed the box, and the event stops firing entirely. The
                      box stays two lines and everything past that scrolls out
                      of sight. Bounds do the same job with no feedback in
                      them at all — and the wrapper holds `flex` so the field
                      itself is free to be exactly as tall as its text. */}
                  <View style={{ flex: 1 }}>
                  {/* Wrapped so the drag above can name what it outranks.
                      Nothing else about the field changes. */}
                  <GestureDetector gesture={scrolling}>
                  <TextInput
                    testID="composer"
                    ref={field}
                    multiline
                    value={text}
                    onChangeText={setText}
                    /* Where the draft is scrolled to, which decides whose
                       drag it is. Both platforms report `contentOffset`;
                       Android omits `contentSize` and nothing here wants it. */
                    onScroll={(e) => setDragWins(dragBelongsToBox({ offsetY: e.nativeEvent.contentOffset.y }))}
                    onFocus={() => {
                      setStowed(false);
                      setFocused(true);
                    }}
                    onBlur={() => setFocused(false)}
                    placeholder="Answer the agent"
                    placeholderTextColor={color.mute}
                    selectionColor={color.ember}
                    className="font-sans text-bone"
                    style={{
                      ...(open
                        ? { minHeight: LINE + PAD, maxHeight: LINE * LINES + PAD }
                        : { height: LINE + 6 }),
                      paddingHorizontal: 10,
                      paddingTop: open ? (Platform.OS === "ios" ? 8 : 4) : 0,
                      paddingBottom: open ? (Platform.OS === "ios" ? 6 : 4) : 0,
                      fontSize: size.read,
                      lineHeight: LINE,
                      /* Centred in the pill, where one line has room to sit
                         low; top-aligned in the card, where the second line
                         has to land under the first. */
                      textAlignVertical: open ? "top" : "center",
                    }}
                    onKeyPress={(e) => {
                      const native = e.nativeEvent as unknown as { key: string; metaKey?: boolean };
                      if (native.key === "Enter" && native.metaKey) send();
                    }}
                  />
                  </GestureDetector>
                  </View>

                  {!open ? Action() : null}
                </View>

                {open ? (
                  <Animated.View
                    layout={LinearTransition.duration(200)}
                    className="flex-row items-center gap-1 pt-1"
                  >
                    {Attach()}
                    {/* Scrolls, because a Claude session offers four of these
                        and a phone has room for about two. Fixed controls
                        stay put on either side of it. */}
                    <ScrollView
                      horizontal
                      showsHorizontalScrollIndicator={false}
                      keyboardShouldPersistTaps="handled"
                      className="flex-1"
                      contentContainerStyle={{ alignItems: "center", paddingRight: 4 }}
                    >
                      {/* **The two readings lead, and the controls follow.**
                          Inside the scroller rather than pinned beside it,
                          for the skills chip's reason — a fifth fixed object
                          in the most crowded row on the phone is how that row
                          stops fitting at 390 — but *first* in it, which is
                          where the phone parts company with the desk's
                          left-to-right order. A bar that scrolls makes
                          position a priority rather than a layout: the
                          pickers are things you go looking for and open, and
                          these two are things you glance at. A reading that
                          has to be scrolled to is a reading nobody takes, and
                          *how much is left* is the whole question this
                          control exists to answer.

                          How much allowance is left and what happens when it
                          is gone, on one control, said where the account is
                          chosen rather than in a hint row underneath. */}
                      <PlanChip session={{ id: sessionId, workspaceId }} onOpen={() => setPlanOpen(true)} />

                      {/* A different quantity entirely, and drawn so it
                          cannot be read as the same one: the plan drains on
                          the provider's clock and is shared with everything
                          else running on it; this fills inside one
                          conversation and resets when it ends. Upright
                          segments against the plan's lying-down bars. */}
                      <ContextChip usage={usage} onOpen={() => setContextOpen(true)} />

                      {/* Before the session's own controls, and inside the
                          scroller rather than beside it, for the same reason.
                          It is the same kind of object as the model and the
                          mode — a thing that decides how the next turn is
                          answered. */}
                      {!chipShows(skills) ? null : (
                        <Pressable
                          testID="skills"
                          accessibilityLabel="Skills this agent is reading"
                          onPress={() => {
                            Haptics.selectionAsync();
                            setChoosing(true);
                          }}
                          className="flex-row items-center gap-1 px-2 py-2"
                          hitSlop={4}
                        >
                          <Diamond color={color.mute} size={14} />
                          <Text
                            numberOfLines={1}
                            className="max-w-[150px] font-medium text-ui text-dim"
                            /* Tabular, so the number does not jiggle when the
                               set changes under you. */
                            style={{ fontVariant: ["tabular-nums"] }}
                          >
                            {chipLabel(skills.data.length)}
                          </Text>
                        </Pressable>
                      )}
                      {offered.map((c) => (
                        <Pressable
                          key={c.kind}
                          testID={`control-${c.kind}`}
                          onPress={() => setPicking(c.kind)}
                          className="flex-row items-center gap-1 px-2 py-2"
                          hitSlop={4}
                        >
                          <Text numberOfLines={1} className="max-w-[150px] font-medium text-ui text-dim">
                            {(inForce(c) ?? c.fallback).replace(/^claude-/, "")}
                          </Text>
                          <ChevronDown color={color.mute} size={13} />
                        </Pressable>
                      ))}
                    </ScrollView>
                    {/* Dictating from the card, where the send button is
                        already spoken for by the draft. */}
                    {!text.trim() && !chips.length ? null : (
                      <Pressable testID="mic-card" onPress={listen} className={TAP} hitSlop={6}>
                        <Mic color={color.dim} size={19} />
                      </Pressable>
                    )}
                    {Action()}
                  </Animated.View>
                ) : null}
              </>
            )}
          </Animated.View>
        </GestureDetector>

        {/* Mounted only once it is open, so a conversation nobody asked about
            skills in never reads the library. */}
        {choosing ? <SkillSheet session={{ id: sessionId, agent }} onClose={() => setChoosing(false)} /> : null}

        {/* Out here with `SkillSheet`, not in the strip their chips live in:
            a modal presented from inside that horizontal scroller is clipped
            by it — which left the plan sheet's `On limit` row an empty band,
            inert to taps, and opened the context sheet on its heading with
            the counts missing. Mounted only while open, so a conversation
            nobody asked about its plan in reads no policy. */}
        {planOpen ? (
          <PlanSheet session={{ id: sessionId, workspaceId }} onClose={() => setPlanOpen(false)} />
        ) : null}
        {contextOpen ? <ContextSheet usage={usage} onClose={() => setContextOpen(false)} /> : null}

        {/* The same sheet the repository picker uses — one shape for "choose
            one of these" everywhere in the app. */}
        {offered.map((c) => (
          <Picker
            key={c.kind}
            open={picking === c.kind}
            title={c.kind}
            choices={c.choices.map((k) => ({
              id: k.value,
              label: k.label,
              detail: k.note ?? undefined,
              caution: k.caution,
            }))}
            chosen={inForce(c)}
            onPick={(id) => pick(c.kind, id)}
            onClose={() => setPicking(null)}
          />
        ))}
      </Animated.View>
    </KeyboardStickyView>
  );
}
