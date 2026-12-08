/**
 * How much is left on a plan, which plan is next, and which plans are out of
 * the running — with no React in it.
 *
 * The drawing of all this is in the components beside this file; everything
 * that can be decided without a DOM is here, so it can be asserted directly
 * rather than read back out of markup. That is `usage-rules.ts`'s arrangement
 * and this is its neighbour, not its replacement: `tone()`, `windowSaid()`,
 * `fullness()`, `untilText()` and `resets()` are **imported** from it
 * unchanged. The severity bands are that file's — amber at 75% used, brick at
 * 90% — and the window vocabulary is that file's, which already reads Claude's
 * `five_hour`, Codex's `5_hour` and Kimi's three windows into one wording.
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
 * `reached` is a meter. See `exhausted()` in `~/api/accounts`, which is the
 * client predicate that used to disagree.
 */
import type { Account, Agent, Limit, RankedPlan } from "~/api/generated/model";
import { fullness, resets, tone, untilText, windowSaid } from "~/ui/config/usage-rules";

/**
 * An account, as this feature reads one.
 *
 * It was `Account` widened with `switchable` and `canReportLimits` while the
 * backend was landing them. They are on `Account` now, so this is the alias
 * that keeps every signature here reading as *a plan* rather than *an
 * account* — the two words mean the same object and only one of them is what
 * a person calls it.
 */
export type Plan = Account;

/** Smart, Manual, or stop and ask. The workspace's, and nowhere else's. */
export type LimitMode = "smart" | "manual" | "ask";

/** Why a plan cannot be an automatic target, or null if it can be. */
export type Excluded = "blocked" | "no-signal";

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
 * Ties go to the one that resets soonest, so two windows equally spent are
 * ordered by which comes back first. A window the provider gave no percentage
 * for is not a candidate — `fullness` counts a refusal as 100 and everything
 * else without a number as unknown, and unknown cannot be the fullest.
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

/** Shortest window first, always. Position is the window, in `.twin`. */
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
 * whole feature exists because two definitions of "spent" drifted apart —
 * `exhausted()` counted a 100%-used meter as exhaustion and `quota.rs` did
 * not, so the desk drew accounts as spent that the server would happily keep
 * running on, and offered a switch it would never make. Re-deriving
 * "switchable" here from the engine name and the status would be the same
 * mistake with a different field.
 *
 * So these two read the server's answer and do nothing else. They are
 * functions rather than bare field reads so that `excludedWhy` below — the
 * one place either is interpreted — has one name to call, and so that a
 * client-side derivation creeping back in has nowhere to hide.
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
 * Two causes, one vocabulary, and the row carries which as `data-excluded`.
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
 * **There is no client-side ranking, and there must never be one again.**
 *
 * A second implementation of `ft_core::switching::key()` lived here —
 * provider affinity, the binding window, the reset tie-break, staleness
 * relative to the window — and the two disagreed. QA put a fresh plan at 41%
 * beside one with no reading at all: the menu drew the fresh one
 * `data-next="true"` and the sweep took the other. The row labelled *next*
 * was a promise the server did not keep, in the one place somebody looks to
 * find out what will happen.
 *
 * That is the `exhausted()`-versus-`quota.rs` drift this feature exists to
 * delete, re-created inside the same change — the third client-side mirror
 * of a server rule here, after the engine list and the seeded default.
 *
 * So the chain comes down the wire from `accounts::ranked_chain`, which is
 * the same call the sweep picks its target from, and these three read it.
 * Nothing below sorts, and nothing below may.
 */

/** What the chain says about one plan, by id. */
export const rowFor = (chain: RankedPlan[], id: string): RankedPlan | undefined =>
  chain.find((r) => r.accountId === id);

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

/** Whatever `Startup plan (Damien)` is called when there is room for a word. */
export function shortName(a: Plan): string {
  const bracketed = a.name.match(/\(([^)]+)\)/);
  if (bracketed) return bracketed[1];
  const parts = a.name.split(" — ");
  return parts.length > 1 ? parts[1] : a.name;
}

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
   * the account in hand is the wrong one to name — see `PlanFace`.
   */
  movingTo?: string | null;
  /** The saved selection's name, for the tooltip. Never on the chip. */
  selectionLabel?: string | null;
};

/**
 * The one qualifier, which is also where the policy lives now that there is
 * one control instead of two.
 *
 * Highest urgency wins and the mode is always in it: whether this will move on
 * its own is a standing fact about the conversation rather than an event, so
 * it does not wait for something to go wrong.
 *
 * **One slot, and the mode owns it.** Two things outrank it and nothing else
 * may: `Switching off`, and the reset state of a plan that is refusing. Every
 * other path returns the bare mode — including a conversation that has been
 * switched, which the `⇆` already says and the tooltip still names. Each
 * prefix added here was individually reasonable and cost the one word the
 * chip exists to carry, so the rule is the slot, not the candidate.
 */
export function qualifier(a: Plan, st: ChipState, now: number): string {
  const b = binding(a);
  const mode = st.stopped ? "Switching off" : modeSaid(st.mode);
  /* **Switching off outranks the reset time.** A switch fails most often
     precisely when the current plan is refusing, and those were the two
     states competing for one slot: the chip read `Nothing left · 40m` and
     said nothing about the switcher having stopped — on the one reading
     where that is the thing somebody has to act on. The reset is on the
     gauge a click away; the switcher being off is nowhere else on the bar. */
  if (st.stopped) return mode;
  if (b && (b.status === "blocked" || b.status === "rejected")) {
    if (!b.resetsAt) return mode;
    const left = b.resetsAt * 1000 - now;
    /* **A deadline that has passed is not `under a minute`.** `untilText()`
       rounds to minutes and anything under one of them — including every
       negative number — is `under a minute`, which is right for a countdown
       and wrong the moment one runs out. A refusal only lifts when the
       provider says so, so an idle blocked plan sat on `Nothing left · under
       a minute` for twenty hours. `resets()` guards this already and says
       `due to reset`; this is the same state, said where the slot wants a
       capital. */
    return left <= 0 ? "Due to reset" : untilText(left);
  }
  /* **The age of the reading does not get the slot.** A stale figure is
     already drawn as one — `readout()` mutes it and `Twin` hollows the fill
     — so `2d ago` spent the chip's only qualifier saying a second time what
     the colour had said, and pushed the mode out of a chip whose subject is
     the mode. The menu a click away still reports the age, in words, on the
     row it belongs to. */
  return mode;
}

/** `Nothing moves on a limit here. Kimi Code never reports running out.` */
export const noSignalWhy = (a: Plan, label: string): string => `${label} never reports running out`;
export const noSignalLine = (a: Plan, label: string): string =>
  `Nothing moves on a limit here. ${noSignalWhy(a, label)}.`;
export const NO_READING_WHY = "No turn has run on it yet";

/**
 * The tooltip, which carries what the chip gave up: which window, whose plan,
 * how old the reading is, and what happens when it runs out.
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
     which v37 removed precisely so that nought is not read as a quantity.
     The face said `5-hour window full` while the tooltip under it said
     `0% left`. */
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

/* ── how much the bar gives up as it narrows ─────────────────────────── */

/**
 * What the composer bar drops at each width, and in what order.
 *
 * Measured on the bar itself rather than the viewport: the same composer is
 * drawn with a panel open beside it and with the window maximised, and what
 * decides whether a label fits is the room the label has.
 *
 * 0 — everything. 1 — the effort qualifier goes (`· Extra high`). 2 — the
 * context percentage goes, leaving the segments. 3 — the plan qualifier goes,
 * leaving the meter and the figure.
 *
 * The effort qualifier is first because it is the only thing here that
 * *qualifies something already on screen* — the model is still named. The
 * context figure is next because its shape survives it and the figure is in
 * the tooltip and the menu. The plan qualifier is last because it is the only
 * one of the three that is a standing fact somebody is relying on.
 */
export function compactLevel(width: number): 0 | 1 | 2 | 3 {
  if (width <= 374) return 3;
  if (width <= 520) return 2;
  if (width <= 620) return 1;
  return 0;
}

/* Re-exported so a component needs one import rather than two, and so the
   fact that these are the Usage pane's own helpers is visible here. */
export { fullness, resets, tone, untilText, windowSaid };
export type { Account, Agent, Limit, RankedPlan };

/* ── what choosing a model will cost ─────────────────────────────────── */

/**
 * The headroom of the best plan in the selection that can serve this model,
 * and how many plans that is.
 *
 * **Headroom, not runway.** Nothing in this product measures a burn rate, and
 * an estimate drawn from a rate we do not have is a confident lie about the
 * exact number somebody is deciding on. `about four hours at your pace` is
 * out of scope and stays out.
 *
 * Two models on one provider get the same figure, which is correct: allowance
 * is metered per plan and per window, not per model.
 *
 * **`null` where there is no allowance to report on**, which is not the same
 * as none reported yet. A pi connection is an API key: it is metered and
 * billed and has no window to run out of, so `canReportLimits` is false on it
 * for good. Without this every one of the 369 rows in its model picker was
 * stamped "No reading yet" — a reading that is never coming, about a limit
 * that does not exist. Saying nothing is the honest answer, and it is the
 * distinction that field was added to make.
 */
export function modelReach(
  engine: string,
  engineLabel: string,
  pool: Plan[],
  now: number,
): { note: string; tone: Tone | "mute" } | null {
  const serves = pool.filter((a) => a.kind === engine);
  if (!serves.length) return { note: `${engineLabel}. Not in this selection.`, tone: "mute" };
  if (!serves.some(canReportLimits)) return null;

  /* With room in it: not refusing, and not at the bottom of its binding
     window. A full meter is not a stop, but it is not headroom either. */
  const live = serves.filter((a) => {
    const b = binding(a);
    return !!b && !refusingNow(a) && (b.usedPercent ?? 100) < 100;
  });
  if (!live.length) {
    /* NOT A RANKING: the earliest reset among windows, to say when the
       next plan comes back. It chooses a time, not a plan to switch to. */
    const soonest = serves
      .map(binding)
      .filter((b): b is Limit => !!b && b.resetsAt != null)
      .sort((x, y) => (x.resetsAt ?? 0) - (y.resetsAt ?? 0))[0];
    if (!soonest) return { note: "No reading yet", tone: "mute" };
    const left = (soonest.resetsAt as number) * 1000 - now;
    /* The same passed deadline as the chip's, in a sentence. `Due to reset`
       will not drop in mid-clause, and nothing here may imply the plan is
       back: the reset time we were told has gone by and no reading has
       arrived to replace it, which is all we know. */
    return left <= 0
      ? { note: "No plan. Due to reset, with no reading since.", tone: "brick" }
      : { note: `No plan for another ${untilText(left)}`, tone: "brick" };
  }

  /* **The best plan is the one with the most room**, which is what the
     sentence says — not the one the sweep would take. Two different
     questions, and this one needs no ranking: a maximum over the plans that
     can serve this model. */
  const best = live.reduce((a, b) => ((headroom(b) ?? 0) > (headroom(a) ?? 0) ? b : a));
  const left = headroom(best) ?? 0;
  return {
    note:
      live.length === 1
        ? `${left}% left on your best plan, the one that runs it`
        : `${left}% left on your best plan, of ${live.length}`,
    tone: staleAccount(best, now) ? "mute" : tone(binding(best) as Limit),
  };
}

/**
 * The selection with one plan ticked or unticked.
 *
 * Here rather than inline in the sheet because it is the whole of what a tick
 * *does* — there is no draft, no staging and no Save step for the ticks, so
 * this function's answer is what goes to the server and is in force a moment
 * later. Order is not meaningful in a selection, so a plan comes back on the
 * end rather than where it was.
 */
export function toggled(selection: string[], id: string): string[] {
  return selection.includes(id) ? selection.filter((x) => x !== id) : [...selection, id];
}

/**
 * The full stored order after moving one plan a place in the list **as it is
 * displayed**.
 *
 * ## A view must not be able to delete what it is filtering out
 *
 * The on-limit list is a filtered view of the order: the plan the
 * conversation is already running on is deliberately not a row in it, because
 * the card's own heading is that plan three lines up. Writing the rendered
 * rows straight back therefore dropped it, and the chain re-derived a
 * position for it at the end — so under `Manual`, the mode whose entire
 * purpose is *tried in the order you set*, every reorder walked the plan in
 * use one step closer to the bottom with nothing on screen saying so.
 *
 * So the stored order is the authority for anything the view left out, and it
 * goes back at the index it already held. Two things are omitted and both are
 * reinstated: the plan in use, and any plan that is ticked but not currently
 * runnable — a disconnected one is still somebody's deliberate second choice.
 *
 * **Anything no longer ticked is dropped, and that is not the same bug.** The
 * order is a way of sorting the boundary and never a way past it; the server
 * refuses a write that orders a plan outside the selection, so an id that has
 * been unticked has to go.
 *
 * Returns `null` when the move would leave the list, so a press at an end
 * writes nothing rather than writing the same thing back.
 */
export function reorder(
  displayed: string[],
  id: string,
  to: "up" | "down",
  stored: string[],
  selection: string[],
): string[] | null {
  const from = displayed.indexOf(id);
  const at = to === "up" ? from - 1 : from + 1;
  if (from < 0 || at < 0 || at >= displayed.length) return null;

  const next = displayed.slice();
  [next[from], next[at]] = [next[at], next[from]];

  /* In stored order, so several omitted plans land in the same sequence they
     were already in relative to each other. */
  const omitted = stored.filter((x) => selection.includes(x) && !next.includes(x));
  for (const x of omitted) {
    const held = stored.indexOf(x);
    next.splice(Math.min(held, next.length), 0, x);
  }
  return next;
}
