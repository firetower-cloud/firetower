/**
 * Every word the phone's plan control and context strip put on screen.
 *
 * **A port of `desktop/src/ui/limits/copy.ts`, and it has to stay one.**
 * `limits-copy-port.test.ts` holds the four sections below to that file
 * character for character, in both suites, because there is no package the
 * two clients share and a person moves between the two surfaces. A sentence
 * that drifts here is the phone and the desk disagreeing about how much
 * allowance is left, which is the one thing this feature exists to say.
 *
 * ## What is not here
 *
 * Six of the desk's ten sections, each because the surface it belongs to does
 * not exist on a phone. Listed so that taking one of them is a decision
 * somebody writes down rather than a drift nobody sees:
 *
 * * `accounts` — the account pane. The phone's sheet reports which plan is in
 *   use and does not offer to leave it; switching by hand needs the
 *   cross-engine permission confirmation, which is its own piece of work.
 * * `selection` — the selection sheet. Ticking is the consent, and the one
 *   place the boundary is set stays on the desk and the web console.
 * * `notice` — the notices above the composer.
 * * `models` — the model picker's reach note.
 * * `settings` — the settings rows, which are a Config screen the phone has
 *   no equivalent of.
 * * `reach` — the profile reach line.
 *
 * Everything inside the four that are here is declared whole, including the
 * handful the phone does not draw — `moveUp`, `moveDown`, `keptForNew`,
 * `switchNow`, `choosePlans`, `back`, `onLimitTitle`, `orderLabel` and
 * `manualHint`. `org-copy-port.test.ts` makes the same call in the other
 * direction and has the reasoning: the two copy modules are one set, so a
 * name in a section one client has is a name in the other's.
 */

/**
 * `18:40`, on a 24-hour clock.
 *
 * Not `toLocaleTimeString`, which gives `6:40 PM` on an `en-US` machine. The
 * Copy table writes `14:32` and `18:40`, the product is a desk tool read by
 * people who are also reading logs, and two clock formats on one screen —
 * one here and one in the notice above — would be the worse answer whichever
 * of them is right.
 */
const clock = (d: Date) => `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`;

/** `at 14:32`, from the instant the server recorded. Empty if it sent none. */
export function clockSaid(at: string | undefined | null): string {
  if (!at) return "";
  const when = new Date(at);
  return Number.isNaN(when.getTime()) ? "" : `at ${clock(when)}`;
}

export const COPY = {
  /* ── the plan control ─────────────────────────────────────────────── */
  plan: {
    /** `37% left`. Built by `readout()`; the words it can say are here. */
    left: (pct: number) => `${pct}% left`,
    windowFull: (window: string) => `${window} full`,
    /** A provider refusing. The chip's own word, so nought is not read as a quantity. */
    nothingLeft: "Nothing left",
    /** No turn has run on it yet, and one will. */
    noReadingYet: "No reading yet",
    /** On an engine that can never report. No `yet`, because that is a promise. */
    noReading: "No reading",
    switchingTo: (name: string) => `Moving to ${name}`,
    /** Nothing is ticked, so there is no plan and no figure. */
    noneTicked: "No plan ticked",
    /**
     * Why the composer will not take a message.
     *
     * The sheet says the same thing in its own words where it can be undone;
     * this says it where somebody is about to try. A promise of a constraint
     * that is not enforced is worse than no promise — it is the interface
     * telling somebody they are safe when they are not.
     */
    cannotStart: "Work cannot start until a plan is ticked.",
    /* The same state, read by somebody who cannot act on it. Says who must,
       rather than naming a control they do not have. */
    ownerHasNone: "This workspace has no plan. Its owner has to add one.",
  },

  /**
   * The mode, as the segmented control offers it.
   *
   * **The switch and the readouts are allowed to differ, and do.** This names
   * the thing being turned on — `Smart switch` — because that is what somebody
   * is choosing between at the moment they are in the control. Everywhere the
   * mode is *reported* rather than chosen — the composer chip's qualifier, the
   * collapsed `On limit` summary, the settings rows — goes through
   * `modeSaid()` in `rules.ts`, which says `Smart`. A name for the choice and
   * a name for the state, on purpose; `modeSaid()` is not downstream of this.
   *
   * `manual` is here with no segment offering it: Manual is off the control
   * for now, and everything behind it still works. See `PlanMenu`.
   */
  mode: { smart: "Smart switch", manual: "Manual", ask: "Ask me", stopped: "Switching off" },

  /* ── the context window ───────────────────────────────────────────── */
  context: {
    title: "Context window",
    tokens: (used: string, window: string) => `${used} of ${window} tokens`,
    full: (pct: number) => `${pct}% full`,
    figure: (pct: number) => `${pct}%`,
    tip: (pct: number, used: string, window: string) =>
      `Context window ${pct}% full. ${used} of ${window} tokens.`,
  },

  /* ── the plan menu ────────────────────────────────────────────────── */
  menu: {
    inUse: "in use",
    isDefault: "default",
    /** The reading's age, in the heading and under the gauges. */
    checked: (ago: string) => `Checked ${ago}`,
    checkedStale: (ago: string, window: string) =>
      `Checked ${ago}, longer ago than its ${window}`,
    noReadingWhy: "No turn has run on it yet",
    /** Consequence first: somebody reading a healthy Kimi gauge is about to
     *  believe something false and has four words in which to be stopped. */
    noSignalWhy: (engine: string) => `${engine} never reports running out`,
    noSignalLine: (engine: string) => `Nothing moves on a limit here. ${engine} never reports running out.`,
    noPercentage: "no percentage",
    noResetTime: "no reset time reported",
    history: (from: string, time: string, window: string) =>
      `Moved here from ${from} ${time}, when its ${window} filled.`,

    onLimit: "On limit",
    /** What the on-limit half is about, on the row that opens it. */
    onLimitTitle: "Which plans this can switch to, and in what order",
    orderLabel: "Who orders the plans",
    smartHint: "Most room left first, same provider first.",
    manualHint: "Tried in the order you set.",
    askHint: "Stops and asks you.",
    /** Ask me orders nothing in advance; the list is still what it would offer. */
    askList: "Stops and asks you. These are what it would offer.",
    more: (n: number) => `${n} more`,
    moveUp: "Move up",
    moveDown: "Move down",

    /** A rule, a label, and the plans that cannot be an automatic target. */
    excluded: "Not switched to",

    /**
     * The one line in either menu that changes with where it was opened from.
     *
     * It survives the cut that took the rest of the scope note because it is
     * not labelling the room it stands in: it says that **this** change
     * outlives the thing being started, which nothing else on the bar can
     * show. A running conversation's menu says nothing, because there the
     * surface is the scope.
     */
    keptForNew: "Kept for new workspaces",

    switchNow: "Switch now",
    choosePlans: "Which plans this can use",
    back: "Account",
  },
} as const;
