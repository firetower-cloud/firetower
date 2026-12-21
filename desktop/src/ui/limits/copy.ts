/**
 * Every word the limit switcher puts on screen, in one place.
 *
 * **Taken verbatim from the approved prototype's Copy table** (v37), which is
 * the contract this was built against. They are here rather than inline in the
 * components so the set can be read, reviewed and replaced as a set, and so
 * the pass that checks them against that table is reading one file.
 *
 * ## What is not the prototype's
 *
 * Four things, each marked `INVENTED` below, because the Copy table gives the
 * sentence but not the fragment that goes in it, or gives the plural and not
 * the singular. Each was written through `human-ui-copy`:
 *
 * 1. `at(…)` and `on(…)` — the prototype writes *"It resets at 18:40"* and
 *    *"Damien resets on Friday"* and does not say where the switch between
 *    them is. Same calendar day gets a clock time, the rest of the week gets
 *    a day name, beyond that a date.
 * 2. `reach.one` — the Copy table has the line for four teams and not for one,
 *    where *"the 1 teams that use it"* is wrong and *"the one team"* answers a
 *    question nobody asked. It says the useful thing instead: this team is the
 *    only one, so nothing leaves the drawer.
 * 3. `settingValue` / `settingSub` — numerals where the prototype's fixture
 *    spells the count out (*"Three plans."*). Numerals scan, and the rest of
 *    this feature already counts in them (*"4 of 6 ticked"*, *"2 more"*).
 * 4. `spentSub` — the prototype gives the sentence with its fixture's names in
 *    it; this is the rule that produces it for any set of plans.
 *
 * Nothing here defines a term, justifies a number, or reassures about what
 * happens next. Where the interface can show it, it shows it.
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
const DAYS = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];

/**
 * When a window comes back, in the unit somebody would use out loud.
 *
 * INVENTED, in the shape the Copy table's two sentences need: a clock time
 * for today, a day name for the rest of the week, a date beyond it. The
 * caller supplies `at` or `on`, because the preposition belongs to the
 * sentence and not to the time.
 */
export function resetSaid(resetsAt: number | null | undefined, now: number): string | null {
  if (!resetsAt) return null;
  const at = new Date(resetsAt * 1000);
  const then = new Date(now);
  if (at.getTime() <= now) return "due to reset";
  const sameDay =
    at.getFullYear() === then.getFullYear() &&
    at.getMonth() === then.getMonth() &&
    at.getDate() === then.getDate();
  if (sameDay) return `at ${clock(at)}`;
  if (at.getTime() - now < 7 * 24 * 3_600_000) return `on ${DAYS[at.getDay()]}`;
  return `on ${at.toLocaleDateString(undefined, { day: "numeric", month: "long" })}`;
}

/**
 * `four`, not `4`.
 *
 * The Copy table writes *"Changes here apply to the four teams that use
 * it."* and counts in words read better inside a sentence, where a numeral
 * reads as data dropped into prose. Elsewhere in this feature the counts are
 * numerals and stay that way — `4 of 6 ticked`, `2 more`, `3 plans` are
 * labels and readouts, not sentences.
 *
 * Past twelve a numeral is clearer than the word, which is the usual rule
 * and the point at which nobody is reading the sentence for its rhythm.
 */
const WORDS = [
  "zero", "one", "two", "three", "four", "five", "six",
  "seven", "eight", "nine", "ten", "eleven", "twelve",
];
export const inWords = (n: number): string => WORDS[n] ?? String(n);

/** `Kevin and Alex`, `Kevin, Alex and Damien`. The product's own list voice. */
export function andList(names: string[]): string {
  if (names.length <= 1) return names[0] ?? "";
  return `${names.slice(0, -1).join(", ")} and ${names[names.length - 1]}`;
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

  /* ── the account pane and the model picker ────────────────────────── */
  accounts: {
    outsideNote: "Only the plans you ticked are offered.",
    back: "Account",
  },
  models: {
    back: "Model",
    /** Headroom, never runway: nothing here measures a burn rate. */
    best: (pct: number, n: number) => `${pct}% left on your best plan, of ${n}`,
    bestOfOne: (pct: number) => `${pct}% left on your best plan, the one that runs it`,
    outside: (engine: string) => `${engine}. Not in this selection.`,
    none: (until: string) => `No plan for another ${until}`,
    noReading: "No reading yet",
  },

  /* ── the selection sheet ──────────────────────────────────────────── */
  selection: {
    title: "Which plans this can use",
    /** Ticking is the consent, and the sheet says so once. */
    helper: "Only ticked plans are used, including when they all run out.",
    empty: "No plan ticked · Work cannot start until one is.",
    ticked: (n: number, of: number) => `${n} of ${of} ticked`,
    save: "Save these plans",
    nameLabel: "Name",
    namePlaceholder: "the client or the project",
    all: "All plans",
    close: "Close",
  },

  /* ── the notices above the composer ───────────────────────────────── */
  notice: {
    /* The middle sentence goes when the provider reported no reset time. An
       `It resets .` is worse than not saying when, and the two sentences
       around it still answer what happened and what it means. */
    windowFull: (name: string, window: string, reset: string | null) =>
      `${name} has used its ${window}.${reset ? ` It resets ${reset}.` : ""} Work carries on until the provider refuses.`,
    /** The one fact that survived the cut: people are afraid of losing the work. */
    spent: "No plan left. The workspace is kept.",
    /** INVENTED shape, the prototype's sentence: `Kevin and Alex reset at
     *  18:40. Damien resets on Friday.` One clause per distinct reset time. */
    spentSub: (groups: { names: string[]; reset: string }[]) =>
      groups
        .map((g) => `${andList(g.names)} ${g.names.length > 1 ? "reset" : "resets"} ${g.reset}.`)
        .join(" "),
    stopped: (name: string, time: string) =>
      `Automatic switching is off. Moving to ${name} failed ${time}.`,
    /** `before any plan was tried` is the clause that was argued over and
     *  kept: a person only ever sees one of the two readings, so the absence
     *  of a name is visible to us and invisible to them. */
    stoppedNoPlan: (time: string) =>
      `Automatic switching is off. A switch failed ${time} before any plan was tried.`,
    stoppedSub: "Nothing moves on a limit until you turn it back on.",
    resume: "Turn it back on",
  },

  /* ── the settings rows, and the reach line ────────────────────────── */
  settings: {
    row: "On limit",
    change: "Change",
    /** INVENTED: numerals where the prototype's fixture spells the count. */
    value: (mode: string, where: string) => `${mode}, across ${where}`,
    plans: (n: number) => (n === 1 ? "1 plan" : `${n} plans`),
    /**
     * The whole answer, on the one row that can change it.
     *
     * The count follows the name because the name alone does not say how big
     * the boundary is, and an unnamed selection has already said it.
     */
    sub: (mode: string, where: string, named: boolean, n: number) =>
      named ? `${mode}, across ${where}. ${n === 1 ? "1 plan" : `${n} plans`}.` : `${mode}, across ${where}.`,
    from: (workspace: string) => `from ${workspace}`,
    /** On a profile there is no one workspace, which is why this is not `from`. */
    onProfile: "Set on the workspace the agent runs in",
  },
  reach: {
    /** INVENTED for one team: `the 1 teams` is wrong and `the one team` answers
     *  a question nobody asked. What matters is whether the change leaves the
     *  drawer, and with one team it does not. */
    one: (name: string) => `This is the ${name} profile. This team is the only one that uses it.`,
    many: (name: string, teams: number) =>
      `This is the ${name} profile. Changes here apply to the ${inWords(teams)} teams that use it.`,
    where: "See where",
  },
} as const;
