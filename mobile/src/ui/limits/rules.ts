/**
 * How much is left on a plan, which plan is next, and which plans are out of
 * the running — with no renderer in it.
 *
 * **A port of `desktop/src/ui/limits/rules.ts`**, together with the five
 * helpers that file imports from `desktop/src/ui/config/usage-rules.ts`
 * (`fullness`, `tone`, `windowSaid`, `untilText`, `resets`) and the token
 * formatter the context menu wants (`count`). The desk's own head is the
 * argument for all of it and is not repeated; three things in it decide what
 * this file may and may not do, and they are worth having in front of you:
 *
 * ## Two words that are not the same word
 *
 * **Headroom** is how much of an allowance is left, now. It is a number the
 * provider reported. **Runway** is how long that will last, which needs a burn
 * rate, which nothing in this product measures. Every figure here is headroom.
 *
 * ## A full window is not a stop
 *
 * `quota.rs` is explicit that only an explicit provider refusal halts an
 * agent; a meter at 100% is not one. `blocked`/`rejected` is a refusal,
 * `reached` is a meter. `exhausted()` in `~/api/accounts` is the client
 * predicate that used to disagree, on both clients.
 *
 * ## There is no client-side ranking and there must never be one
 *
 * A second implementation of `ft_core::switching::key()` lived on the desk,
 * and the two disagreed: the menu drew one plan as next and the sweep took
 * another, in the one place somebody looks to find out what will happen. So
 * the chain comes down the wire from `accounts::ranked_chain`, which is the
 * same call the sweep picks its target from, and `chainTargets` and
 * `chainExcluded` only read it. **Nothing below sorts a plan against another
 * plan, and nothing below may.** Every sort in this file is one plan's own
 * windows against each other, and each says so.
 *
 * ## What is not ported, and why
 *
 * `modelReach`, `toggled`, `reorder`, `shortName` and `compactLevel` belong
 * to the model picker, the selection sheet, Manual's reorder buttons and the
 * desk's resizable bar. None of those is a surface this client has, and a
 * rule with no caller is one the next person has to decide about.
 */
import type { Account, Limit, RankedPlan, Usage } from "~/api/generated/model";

/**
 * An account, as this feature reads one.
 *
 * The two words mean the same object and only one of them is what a person
 * calls it, so every signature here reads as *a plan*.
 */
export type Plan = Account;

/** Smart, Manual, or stop and ask. The workspace's, and nowhere else's. */
export type LimitMode = "smart" | "manual" | "ask";

/** Why a plan cannot be an automatic target, or null if it can be. */
export type Excluded = "blocked" | "no-signal";

/* ── the five helpers the desk takes from its Usage pane ─────────────── */

/**
 * How full a window is, for ordering.
 *
 * A blocked window with no percentage is counted as full, because it is: the
 * provider has stopped answering. Anything else without a number has none —
 * Claude Code reports no percentage at all — and sorts last either way rather
 * than being called empty, which would put "we do not know" at the top of
 * "least used".
 */
export function fullness(l: Limit): number | null {
  if (l.usedPercent != null) return l.usedPercent;
  return l.status === "blocked" || l.status === "rejected" ? 100 : null;
}

/**
 * What colour a window is, and why it is the percentage that decides.
 *
 * A provider says `allowed` right up until it says `blocked` — that is what
 * the word means — so colouring by status drew a bar at 94% in green and one
 * at 79% in red. Where there is a number, the number decides, because the
 * number is what is on screen. The word only gets a say when it is the only
 * thing we were told.
 */
export function tone(l: Limit): "sage" | "amber" | "brick" {
  if (l.status === "blocked" || l.status === "rejected") return "brick";
  if (l.usedPercent != null) {
    return l.usedPercent >= 90 ? "brick" : l.usedPercent >= 75 ? "amber" : "sage";
  }
  return l.status === "allowed" ? "sage" : "amber";
}

/**
 * Every spelling providers actually use for a window, mapped to one wording.
 *
 * Claude says `five_hour` and Codex says `5_hour` for the same five hours,
 * which read as "5-hour window" and "5 hour" side by side on one screen.
 */
const WINDOWS: Record<string, string> = {
  five_hour: "5-hour window",
  "5_hour": "5-hour window",
  seven_day: "7-day window",
  "7_day": "7-day window",
  month: "this month",
  // Kimi meters coding separately from the rest of the plan, and says so.
  month_code: "this month, coding",
  account: "this account",
};

/**
 * What a window is called, including ones nobody has seen yet.
 *
 * Providers meter per model as well as per period, so a known period with
 * something after it keeps the period's wording and says what the rest is,
 * and a key nobody anticipated at all still loses its underscores.
 */
export function windowSaid(scope: string): string {
  const known = WINDOWS[scope];
  if (known) return known;
  /* **Longest first, not declaration order.** `month` and `month_code` are
     both prefixes of `month_code_opus`, and taking the first match made that
     read "this month, code opus" — a wording that depends on which key
     happens to be written higher up an object literal. */
  const prefixes = Object.keys(WINDOWS).sort((a, b) => b.length - a.length);
  for (const prefix of prefixes) {
    if (scope.startsWith(`${prefix}_`)) {
      return `${WINDOWS[prefix]}, ${scope.slice(prefix.length + 1).replace(/_/g, " ")}`;
    }
  }
  return scope.replace(/_/g, " ");
}

/**
 * How long until something, in the units a person would use.
 *
 * A monthly quota is a fortnight away and was being shown as `364 h 15 m`,
 * which nobody reads as two weeks. Zero parts are left out rather than
 * printed: `15d 4h` and not `15d 4h 0m`.
 */
export function untilText(ms: number): string {
  const mins = Math.round(ms / 60_000);
  if (mins < 1) return "under a minute";
  const parts: string[] = [];
  const days = Math.floor(mins / 1440);
  const hours = Math.floor((mins % 1440) / 60);
  const rest = mins % 60;
  if (days) parts.push(`${days}d`);
  if (hours) parts.push(`${hours}h`);
  if (rest) parts.push(`${rest}m`);
  return parts.join(" ");
}

/** "resets in 1h 12m", from the unix second an agent reported. */
export function resets(at: number | null | undefined, now: number): string | null {
  if (!at) return null;
  const left = at * 1000 - now;
  if (left <= 0) return "due to reset";
  return `resets in ${untilText(left)}`;
}

/** `29,176`. The token counts in the context sheet, grouped the web's way. */
export const count = (n: number) => n.toLocaleString("en-US");

/* ── the clock ────────────────────────────────────────────────────────── */

/**
 * How long each window covers, which is what makes a reading of it stale.
 *
 * Staleness is relative to the window and not a fixed number of minutes: a
 * two-hour-old reading of a 5-hour window is current, and the same reading of
 * nothing else is. Unknown scopes are treated as five hours, which is the
 * shortest thing any provider meters and therefore the safest guess — it
 * calls a reading stale sooner rather than later.
 */
const HOUR = 3_600_000;
const WINDOW_MS: Record<string, number> = {
  five_hour: 5 * HOUR,
  "5_hour": 5 * HOUR,
  seven_day: 7 * 24 * HOUR,
  "7_day": 7 * 24 * HOUR,
  month: 30 * 24 * HOUR,
  month_code: 30 * 24 * HOUR,
};

export const windowMs = (scope: string): number => WINDOW_MS[scope] ?? 5 * HOUR;

/** `five_hour` → `5-hour window`, for a line with room for the noun. */
export const windowShort = (scope: string): string =>
  windowMs(scope) === 5 * HOUR
    ? "5-hour window"
    : windowMs(scope) === 7 * 24 * HOUR
      ? "7-day window"
      : windowSaid(scope);

/**
 * The same words with the noun dropped, for a row that already has four other
 * things on it. One source of truth, one deletion.
 */
export const windowTight = (scope: string): string => windowSaid(scope).replace(/ window$/, "");

/** When a reading was taken, in epoch ms, or null if it is unparseable. */
export function readAt(l: Limit): number | null {
  const at = Date.parse(l.observedAt);
  return Number.isNaN(at) ? null : at;
}

/**
 * How old a reading is, in ms. A reading with no usable timestamp is treated
 * as infinitely old: the one thing that must not happen is a figure nobody
 * can date being drawn at full strength beside one somebody can.
 */
export function age(l: Limit, now: number): number {
  const at = readAt(l);
  return at == null ? Number.POSITIVE_INFINITY : Math.max(0, now - at);
}

/** A reading older than the window it describes, which cannot speak for it. */
export const isStale = (l: Limit, now: number): boolean => age(l, now) > windowMs(l.scope);

/**
 * An account is stale when **any** of its windows has outlived its reading.
 *
 * A fresh 7-day figure beside a two-day-old 5-hour one is not a current
 * picture: the short window is the one that stops you and it is the one we
 * have lost.
 */
export const staleAccount = (a: Plan, now: number): boolean =>
  (a.limits ?? []).some((l) => isStale(l, now));

/** The window whose own reading has outlived it, for the line that says so. */
export const staleWindow = (a: Plan, now: number): Limit | undefined =>
  (a.limits ?? []).find((l) => isStale(l, now));

/** When this account was last heard from at all. Null if it never has been. */
export function checkedAt(a: Plan): number | null {
  const times = (a.limits ?? []).map(readAt).filter((n): n is number => n != null);
  return times.length ? Math.max(...times) : null;
}

/** `4 minutes ago`, in the units somebody would use out loud. */
export function ageText(ms: number): string {
  const mins = Math.round(ms / 60_000);
  if (mins < 1) return "just now";
  if (mins < 60) return `${mins} minutes ago`;
  if (mins < 1440) return `${Math.round(mins / 60)} hours ago`;
  return `${Math.round(mins / 1440)} days ago`;
}

/** The same thing where there is no room for it: `9h ago`. */
export function ageShort(ms: number): string {
  const mins = Math.round(ms / 60_000);
  if (mins < 60) return `${mins}m ago`;
  if (mins < 1440) return `${Math.round(mins / 60)}h ago`;
  return `${Math.round(mins / 1440)}d ago`;
}

/* ── which window answers for the plan ───────────────────────────────── */

/**
 * The binding window: the fullest one, which is the one about to stop you.
 *
 * Ties go to the one that resets soonest. A window the provider gave no
 * percentage for is not a candidate — `fullness` counts a refusal as 100 and
 * everything else without a number as unknown, and unknown cannot be the
 * fullest.
 */
export function binding(a: Plan): Limit | null {
  const live = (a.limits ?? []).filter((l) => fullness(l) != null);
  if (!live.length) return null;
  /* NOT A RANKING: one plan's own windows against each other. */
  return live
    .slice()
    .sort(
      (x, y) =>
        (fullness(y) ?? 0) - (fullness(x) ?? 0) ||
        (x.resetsAt ?? Number.MAX_SAFE_INTEGER) - (y.resetsAt ?? Number.MAX_SAFE_INTEGER),
    )[0];
}

/** Every other window this account reports, for the lines under the gauge. */
export function others(a: Plan): Limit[] {
  const b = binding(a);
  return (a.limits ?? []).filter((l) => l !== b);
}

/** Shortest window first, always. Position is the window, in the meter. */
export const byWindow = (a: Plan): Limit[] =>
  /* NOT A RANKING: one plan's own windows, shortest first. */
  (a.limits ?? []).slice().sort((x, y) => windowMs(x.scope) - windowMs(y.scope));

/** How much of the binding window is left, as a whole percent. */
export function headroom(a: Plan): number | null {
  const b = binding(a);
  return b?.usedPercent == null ? null : Math.round(100 - b.usedPercent);
}

/* ── the one predicate ───────────────────────────────────────────────── */

/**
 * Whether a switch may land on this plan.
 *
 * **This is the server's answer and the client must not have its own.** The
 * whole feature exists because two definitions of "spent" drifted apart.
 * Re-deriving "switchable" here from the engine name and the status would be
 * the same mistake with a different field, so these two read the server's
 * answer and do nothing else.
 */
export const canReportLimits = (a: Plan): boolean => a.canReportLimits;

export const switchable = (a: Plan): boolean => a.switchable;

/**
 * Refusing right now — and only that.
 *
 * `blocked` and `rejected` are a provider saying no. `reached` is a meter
 * reading 100%, which is not a refusal and does not stop anything.
 */
export function refusingNow(a: Plan): boolean {
  const b = binding(a);
  return !!b && (b.status === "blocked" || b.status === "rejected");
}

/**
 * Why a plan is out of the running, or null if it is not.
 *
 * `switchable` decides *whether*; `canReportLimits` decides *which reason*,
 * because the difference is what the row's sub-line has to say — a refusal
 * comes back and an engine that cannot report never does.
 */
export function excludedWhy(a: Plan): Excluded | null {
  if (switchable(a)) return null;
  return canReportLimits(a) ? "blocked" : "no-signal";
}

export const canTarget = (list: Plan[]): Plan[] => list.filter((a) => !excludedWhy(a));
export const cannotTarget = (list: Plan[]): Plan[] => list.filter((a) => excludedWhy(a));

/* ── the order, which is the server's and not ours ───────────────────── */

/**
 * The numbered part, in the server's order.
 *
 * `position` counts from nought and is absent on an excluded row, because an
 * excluded plan has no position — that is the whole point of drawing it
 * below a rule rather than last in a list. Never synthesise one.
 */
export const chainTargets = (chain: RankedPlan[]): RankedPlan[] => chain.filter((r) => !r.excluded);

/** The part below the rule, in the server's order. */
export const chainExcluded = (chain: RankedPlan[]): RankedPlan[] => chain.filter((r) => !!r.excluded);

/* ── what the chip says ──────────────────────────────────────────────── */

/** The tone of the figure, which is not always `tone()`'s three. */
export type Tone = "sage" | "amber" | "brick" | "stale" | "none";

/**
 * The figure on the plan control, or the thing that replaces a figure.
 *
 * `No reading yet` and `No reading` are different sentences on purpose.
 * *Yet* is a promise that one is coming; on an engine that can never report,
 * it is a lie, and telling the two apart is the whole requirement.
 */
export function readout(a: Plan, now: number): { tone: Tone; fig: string } {
  const b = binding(a);
  if (!b) return { tone: "none", fig: canReportLimits(a) ? "No reading yet" : "No reading" };
  if (b.status === "blocked" || b.status === "rejected") return { tone: "brick", fig: "Nothing left" };
  const used = b.usedPercent ?? 100;
  if (used >= 100 || b.status === "reached") return { tone: "brick", fig: `${windowShort(b.scope)} full` };
  const left = Math.round(100 - used);
  if (staleAccount(a, now)) return { tone: "stale", fig: `${left}% left` };
  if (used >= 90) return { tone: "brick", fig: `${left}% left` };
  if (used >= 75) return { tone: "amber", fig: `${left}% left` };
  return { tone: "sage", fig: `${left}% left` };
}

/** What the mode is called, in the segmented control's own words. */
export const modeSaid = (mode: LimitMode): string =>
  mode === "manual" ? "Manual" : mode === "ask" ? "Ask me" : "Smart";

/** What the plan control knows about this conversation, beyond the account. */
export type ChipState = {
  mode: LimitMode;
  /** A switch failed; the pip and the words stay until it is turned back on. */
  stopped?: boolean;
  /** A switch moved this conversation here, and the name stays for the rest. */
  switched?: boolean;
  /** A switch is in flight. Seconds, not minutes. */
  switching?: boolean;
  /**
   * Where it is going, while it is going there.
   *
   * The session still holds the plan it is leaving until the move lands, so
   * the account in hand is the wrong one to name.
   */
  movingTo?: string | null;
  /** The saved selection's name, for the readout. Never on the chip. */
  selectionLabel?: string | null;
};

/**
 * The one qualifier, which is also where the policy lives.
 *
 * Highest urgency wins and the mode is always in it: whether this will move
 * on its own is a standing fact about the conversation rather than an event,
 * so it does not wait for something to go wrong.
 *
 * **One slot, and the mode owns it.** Two things outrank it and nothing else
 * may: `Switching off`, and the reset state of a plan that is refusing. Each
 * prefix added here was individually reasonable and cost the one word the
 * chip exists to carry, so the rule is the slot, not the candidate.
 */
export function qualifier(a: Plan, st: ChipState, now: number): string {
  const b = binding(a);
  const mode = st.stopped ? "Switching off" : modeSaid(st.mode);
  /* **Switching off outranks the reset time.** A switch fails most often
     precisely when the current plan is refusing, and those were the two
     states competing for one slot: the chip read `Nothing left · 40m` and
     said nothing about the switcher having stopped. */
  if (st.stopped) return mode;
  if (b && (b.status === "blocked" || b.status === "rejected")) {
    if (!b.resetsAt) return mode;
    const left = b.resetsAt * 1000 - now;
    /* **A deadline that has passed is not `under a minute`.** `untilText()`
       rounds to minutes and anything under one of them — including every
       negative number — is `under a minute`, which is right for a countdown
       and wrong the moment one runs out. */
    return left <= 0 ? "Due to reset" : untilText(left);
  }
  /* **The age of the reading does not get the slot.** A stale figure is
     already drawn as one — `readout()` mutes it and the meter hollows the
     fill — so `2d ago` spent the chip's only qualifier saying a second time
     what the colour had said. The sheet a tap away reports the age in words,
     on the row it belongs to. */
  return mode;
}

/** `Nothing moves on a limit here. Kimi Code never reports running out.` */
export const noSignalWhy = (a: Plan, label: string): string => `${label} never reports running out`;
export const noSignalLine = (a: Plan, label: string): string =>
  `Nothing moves on a limit here. ${noSignalWhy(a, label)}.`;
export const NO_READING_WHY = "No turn has run on it yet";

/**
 * What the chip gave up: which window, whose plan, how old the reading is,
 * and what happens when it runs out.
 *
 * The desk puts this in a `title`. A phone has no hover, and an
 * `accessibilityLabel` is the same job for the one reader who still needs it.
 */
export function planTitle(a: Plan, st: ChipState, label: string, now: number): string {
  /* On an engine that can never raise a limit, naming the mode here is the one
     sentence that would mislead: the setting is real and it will not fire. */
  const tail = !canReportLimits(a)
    ? ` ${noSignalLine(a, label)}`
    : ` On limit: ${modeSaid(st.mode)}${st.selectionLabel ? `, across ${st.selectionLabel}` : ""}.`;
  const b = binding(a);
  if (!b) {
    const why = canReportLimits(a) ? `. No reading yet — ${NO_READING_WHY.toLowerCase()}.` : ". No reading.";
    return `${a.name}${why}${tail}`;
  }
  const checked = checkedAt(a);
  const when = checked == null ? "" : ` Checked ${ageText(now - checked)}.`;
  /* The window is already named, so the quantity is the bare half of it —
     and on a spent one it is the chip's own word rather than `0% left`,
     which v37 removed precisely so that nought is not read as a quantity. */
  const left = Math.round(100 - (b.usedPercent ?? 100));
  const spent = b.status === "blocked" || b.status === "rejected" || left <= 0;
  const said = spent ? "nothing left" : `${left}% left`;
  return `${windowSaid(b.scope)}, ${said}. ${a.name}.${when}${tail}`;
}

/* ── the context window, which is a different quantity entirely ──────── */

/** The same two numbers `tone()` uses, so "getting tight" reads the same. */
export const contextTone = (pct: number): "amber" | "brick" | "none" =>
  pct >= 90 ? "brick" : pct >= 75 ? "amber" : "none";

/** Five segments, filling left to right. `full`, `part`, or empty. */
export function ticks(pct: number): ("full" | "part" | "")[] {
  return [0, 1, 2, 3, 4].map((i) => (pct >= (i + 1) * 20 ? "full" : pct > i * 20 ? "part" : ""));
}

/**
 * What the strip draws, from the turn the agent last reported — or nothing.
 *
 * **Here rather than inside the component**, which is the one place this file
 * is more than the desk's: the desk computes the percentage inline in
 * `ContextStrip` and guards on `usage?.contextWindow` at the call site, so
 * the arithmetic and the decision not to draw are in two places and neither
 * can be asserted without a DOM. There is no renderer in this client's suite
 * at all, so a figure that is wrong would have nothing watching it.
 *
 * **Null is a real answer and the strip draws nothing for it.** No turn has
 * finished, or the agent reports no window — and a strip that showed `0%`
 * there would be stating a fact about a window nobody has measured. A window
 * of nought is the same answer rather than a division by zero.
 *
 * `contextUsed` absent with a window present is nought used, which is what
 * the start of a conversation is.
 */
export function contextFigure(
  usage: Usage | undefined | null,
): { used: number; window: number; pct: number } | null {
  const window = usage?.contextWindow;
  if (!window) return null;
  const used = usage?.contextUsed ?? 0;
  /* Clamped, because a provider that reports more used than the window it
     also reported would otherwise draw six segments out of five. */
  const pct = Math.max(0, Math.min(100, Math.round((used / window) * 100)));
  return { used, window, pct };
}

export type { Account, Limit, RankedPlan, Usage };
