/**
 * What a picker shows, and what tapping one should do.
 *
 * Split out of `Composer` for the reason the parse in `markdown.ts` is:
 * `react-native` is stubbed under the test runner, so a pure function is the
 * only part that can be checked without a renderer — and the ACP rules are
 * where the interesting questions are.
 *
 * The two agents differ in when a setting is true. Claude and Codex take one
 * on the next turn, so the label can move the moment it is tapped and be
 * right. An ACP session applies it by RPC and may refuse, so the label must
 * not claim anything the agent has not confirmed.
 *
 * What has since joined them is the handful of rules the app's **two** boxes
 * have to agree on — `Composer` in a workspace and `StartBox` on the home.
 * A number written into both files is one that can drift, and `putsAway` is
 * here because it already had.
 */
import type { Control, ControlKind } from "~/api/generated/model";

/**
 * The value a picker displays.
 *
 * `chosen` is the optimistic note of what was just tapped. An ACP session
 * ignores it: `current` is what the agent has actually confirmed, and until
 * that arrives the picker keeps showing the old value rather than a new one
 * that may yet be refused. The conversation's own model and mode are the last
 * resort, for a control the agent has not reported a value for yet.
 */
export function shownValue(opts: {
  acp: boolean;
  control: Pick<Control, "kind" | "current">;
  chosen: Partial<Record<string, string>>;
  model?: string;
  mode?: string;
}): string | undefined {
  const { acp, control, chosen, model, mode } = opts;
  return (
    (acp ? undefined : chosen[control.kind]) ??
    control.current ??
    (control.kind === "model" ? model : control.kind === "mode" ? mode : undefined) ??
    undefined
  );
}

/**
 * The settings that are a lasting preference rather than a one-off. Carried
 * as the kind itself rather than a flag, so that only these three can reach
 * the callback that stores them.
 */
export type Remembered = "model" | "mode" | "effort";

/** What tapping a choice should do. */
export type PickPlan =
  | { act: "ignore" }
  | { act: "send"; optimistic: boolean; remember: Remembered | null };

/**
 * ACP sends and waits: nothing is written down locally and nothing is kept as
 * a preference, because the agent owns its own configuration and is the only
 * thing that can say the change took.
 *
 * A change already in flight refuses the next one for either kind of agent.
 * The worker rejects a second configuration while the first is outstanding,
 * and two pickers disagreeing about which one won is worse than one that will
 * not move.
 */
export function planPick(opts: {
  acp: boolean;
  pending: boolean;
  kind: ControlKind;
}): PickPlan {
  if (opts.pending) return { act: "ignore" };
  if (opts.acp) return { act: "send", optimistic: false, remember: null };
  const { kind } = opts;
  return {
    act: "send",
    optimistic: true,
    remember: kind === "model" || kind === "mode" || kind === "effort" ? kind : null,
  };
}

/**
 * Which button the composer's one corner slot is showing.
 *
 * `mic` is the resting state rather than a disabled send: saying something is
 * the alternative to typing it, not an extra control competing for the corner.
 */
export type CornerAction = "stop" | "send" | "mic";

/**
 * What the corner does, given what the agent and the box are each doing.
 *
 * **Written text outranks a running agent.** The web app resolves this the
 * other way round — stop wins while `interruptible` — and pays nothing for it,
 * because `Enter` there calls the same `send_turn` the button would and so
 * there is always a way to get a second message to a working agent. A phone
 * has no such key: `⏎` is a newline by this composer's own convention, which
 * is the right call for the messages people actually write and which leaves
 * the corner as the *only* way out. Letting stop win there means a follow-up
 * costs you the turn you are trying to add to.
 *
 * So the corner answers the box first. Stop keeps the whole of its reach over
 * the state it is actually for — an agent working and nothing typed — and the
 * send it displaces is one that was not being offered.
 */
export function cornerAction(opts: { working: boolean; written: boolean }): CornerAction {
  if (opts.written) return "send";
  return opts.working ? "stop" : "mic";
}

/**
 * How far down a finger has to travel before the drag belongs to the box.
 *
 * Below this it belongs to whatever is under it — a scroller, a caret being
 * placed — and the same number negated gives an *upward* drag away outright,
 * so reaching up into the text is never read as putting the box away.
 */
export const STOW_SLOP = 12;

/**
 * Did that drag put the box away?
 *
 * Distance **or** speed, because they are two gestures with one intent: a
 * deliberate pull down past the first line, and a flick that is barely twenty
 * points long before the finger leaves. Requiring both refuses the flick,
 * which is the one people actually do.
 *
 * It is signed rather than absolute on purpose. An upward flick out of the
 * box is a fast gesture too, and `Math.abs` here would put the composer away
 * on the one movement that means the opposite.
 *
 * **Both boxes read this, and that is the point.** `Composer` inside a
 * workspace and `StartBox` on the home are the same control in two places;
 * a person moving between them must not have to learn a second behaviour,
 * and four numbers copied into two files is how that stops being true. The
 * home box had none of them at all — no gesture, no blur, no dismissal — so
 * once its keyboard was up it covered the tab bar, and the only way off that
 * screen was a tap on a patch of page that advertises nothing.
 */
export function putsAway(drag: { translationY: number; velocityY: number }): boolean {
  return drag.translationY > 28 || drag.velocityY > 500;
}
