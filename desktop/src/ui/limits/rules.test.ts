/**
 * What the plan control says, and which plan is next — asserted directly.
 *
 * Every state in the prototype's `Plan readout` table is here by the string it
 * must read, because that table is the contract and a QA pass compares them
 * character by character. The ranking is table-driven for the same reason the
 * backend's is: it is pure given a set of readings, and every clause of it —
 * provider affinity, binding window, the reset tie-break, staleness relative
 * to the window — is a separate way to get it wrong.
 */
import { describe, expect, it } from "vitest";
import type { Account, Limit } from "~/api/generated/model";
import { makePlan } from "./plans.fixture";
import {
  binding,
  canTarget,
  cannotTarget,
  compactLevel,
  contextTone,
  excludedWhy,
  headroom,
  isStale,
  modelReach,
  qualifier,
  planTitle,
  readout,
  reorder,
  staleAccount,
  ticks,
  windowShort,
  type Plan,
} from "./rules";

const NOW = Date.parse("2026-12-03T12:00:00Z");
const minutes = (n: number) => new Date(NOW - n * 60_000).toISOString();
/** Unix seconds, `n` minutes from `NOW` — the shape `resetsAt` arrives in. */
const inMinutes = (n: number) => Math.round((NOW + n * 60_000) / 1000);

const limit = (over: Partial<Limit> & { scope: string }): Limit => ({
  status: "allowed",
  resetsAt: null,
  usedPercent: null,
  observedAt: minutes(4),
  ...over,
});

const plan = makePlan;

/** A healthy Claude plan: two windows, the short one fuller. */
const healthy = plan("kevin", "ClaudeCode", [
  limit({ scope: "five_hour", usedPercent: 63, resetsAt: inMinutes(72) }),
  limit({ scope: "seven_day", usedPercent: 21, resetsAt: inMinutes(6126) }),
]);

describe("which window answers for the plan", () => {
  it("is the fullest one, because that is the one about to stop you", () => {
    expect(binding(healthy)?.scope).toBe("five_hour");
    expect(headroom(healthy)).toBe(37);
  });

  it("breaks a tie on which comes back first", () => {
    const tied = plan("tied", "ClaudeCode", [
      limit({ scope: "seven_day", usedPercent: 80, resetsAt: inMinutes(5000) }),
      limit({ scope: "five_hour", usedPercent: 80, resetsAt: inMinutes(40) }),
    ]);
    expect(binding(tied)?.scope).toBe("five_hour");
  });

  it("ignores a window the provider gave no percentage for", () => {
    // "We do not know" must not come out as "the emptiest", which is what
    // treating a missing number as nought would do.
    const partial = plan("partial", "ClaudeCode", [
      limit({ scope: "five_hour", usedPercent: 10 }),
      limit({ scope: "month" }),
    ]);
    expect(binding(partial)?.scope).toBe("five_hour");
  });
});

describe("the plan readout, state by state", () => {
  const says = (a: Plan) => readout(a, NOW);

  it("plan/healthy — a figure and nothing else", () => {
    expect(says(healthy)).toEqual({ tone: "sage", fig: "37% left" });
  });

  it("plan/tight — amber from 75% used", () => {
    const tight = plan("t", "ClaudeCode", [limit({ scope: "five_hour", usedPercent: 81 })]);
    expect(says(tight)).toEqual({ tone: "amber", fig: "19% left" });
  });

  it("plan/critical — brick from 90%, and still nothing is stopped", () => {
    const critical = plan("c", "ClaudeCode", [limit({ scope: "five_hour", usedPercent: 96 })]);
    expect(says(critical)).toEqual({ tone: "brick", fig: "4% left" });
  });

  /* The whole point of the ticket. `reached` is a meter, not a refusal, and
     the words have to say the difference. */
  it("plan/window-full — a full meter names the window and is not a stop", () => {
    const full = plan("f", "ClaudeCode", [
      limit({ scope: "five_hour", usedPercent: 100, status: "reached" }),
    ]);
    expect(says(full)).toEqual({ tone: "brick", fig: "5-hour window full" });
  });

  it("a refusal says Nothing left, so nought is not read as a quantity", () => {
    const refused = plan("r", "ClaudeCode", [
      limit({ scope: "five_hour", usedPercent: 100, status: "blocked" }),
    ]);
    expect(says(refused)).toEqual({ tone: "brick", fig: "Nothing left" });
  });

  it("plan/stale — the number keeps its place and loses its colour", () => {
    const stale = plan("s", "ClaudeCode", [
      limit({ scope: "five_hour", usedPercent: 44, observedAt: minutes(60 * 48) }),
    ]);
    expect(says(stale)).toEqual({ tone: "stale", fig: "56% left" });
  });

  it("plan/no-reading — `yet`, because one is coming", () => {
    expect(says(plan("new", "ClaudeCode", []))).toEqual({ tone: "none", fig: "No reading yet" });
  });

  /* `yet` is a promise. On an engine that can never report it is a lie, and
     telling the two apart is the requirement. */
  it("plan/no-signal — no `yet` where no reading can ever arrive", () => {
    expect(says(plan("cursor", "CursorAgent", []))).toEqual({ tone: "none", fig: "No reading" });
  });

  it("keeps a real percentage on Kimi, whose poll is real", () => {
    const kimi = plan("kimi", "KimiCode", [limit({ scope: "five_hour", usedPercent: 71 })]);
    expect(says(kimi)).toEqual({ tone: "sage", fig: "29% left" });
  });
});

describe("the qualifier, which is where the policy lives", () => {
  it("names the mode at every value, so the chip and the menu agree", () => {
    expect(qualifier(healthy, { mode: "smart" }, NOW)).toBe("Smart");
    expect(qualifier(healthy, { mode: "manual" }, NOW)).toBe("Manual");
    expect(qualifier(healthy, { mode: "ask" }, NOW)).toBe("Ask me");
  });

  it("says Switching off whatever the mode underneath is", () => {
    expect(qualifier(healthy, { mode: "smart", stopped: true }, NOW)).toBe("Switching off");
  });

  /* Which plan is identity, not policy: the `⇆` on the chip says a switch
     happened and `planTitle()` still names the plan in the tooltip. The slot
     is the mode's on this path as on every other. */
  it("is the mode after a switch too, and not the plan's name", () => {
    const damien = plan("damien", "ClaudeCode", [limit({ scope: "five_hour", usedPercent: 59 })], {
      name: "Startup plan (Damien)",
    });
    expect(qualifier(damien, { mode: "smart", switched: true }, NOW)).toBe("Smart");
    expect(qualifier(damien, { mode: "manual", switched: true }, NOW)).toBe("Manual");
  });

  /* The staleness is still on the chip — `readout()` mutes the figure and
     `Twin` hollows the fill. What a stale reading does not get is the one
     qualifier, which the mode keeps. The age is in the menu, in words. */
  it("spends no qualifier on the age of a stale reading", () => {
    const stale = plan("s", "ClaudeCode", [
      limit({ scope: "five_hour", usedPercent: 44, observedAt: minutes(60 * 48) }),
    ]);
    expect(qualifier(stale, { mode: "smart" }, NOW)).toBe("Smart");
  });
});

describe("a reading older than the window it describes", () => {
  it("is stale relative to its own window and not to a fixed number of minutes", () => {
    const sixHours = limit({ scope: "five_hour", usedPercent: 10, observedAt: minutes(360) });
    const sameAge = limit({ scope: "seven_day", usedPercent: 10, observedAt: minutes(360) });
    expect(isStale(sixHours, NOW)).toBe(true);
    expect(isStale(sameAge, NOW)).toBe(false);
  });

  it("makes the whole account stale, because the short window is the one that stops you", () => {
    const mixed = plan("m", "ClaudeCode", [
      limit({ scope: "five_hour", usedPercent: 10, observedAt: minutes(400) }),
      limit({ scope: "seven_day", usedPercent: 10, observedAt: minutes(2) }),
    ]);
    expect(staleAccount(mixed, NOW)).toBe(true);
  });
});

describe("what is out of the running, and why", () => {
  const blocked = plan("alex", "ClaudeCode", [
    limit({ scope: "five_hour", usedPercent: 100, status: "blocked" }),
  ]);
  const kimi = plan("kimi", "KimiCode", [limit({ scope: "five_hour", usedPercent: 47 })]);
  const cursor = plan("cursor", "CursorAgent", []);

  it("names the two causes apart, because the row has to say which", () => {
    expect(excludedWhy(blocked)).toBe("blocked");
    expect(excludedWhy(kimi)).toBe("no-signal");
    expect(excludedWhy(cursor)).toBe("no-signal");
    expect(excludedWhy(healthy)).toBe(null);
  });

  /* A full window is not a refusal, so it is still a candidate. This is the
     same disagreement as `exhausted()`, in the place it would next appear. */
  it("keeps a plan whose window is merely full in the running", () => {
    const full = plan("f", "ClaudeCode", [
      limit({ scope: "five_hour", usedPercent: 100, status: "reached" }),
    ]);
    expect(excludedWhy(full)).toBe(null);
  });

  /**
   * **The client has no opinion of its own, and that is the point.**
   *
   * `excludedWhy` reads `switchable` and nothing else to decide *whether*;
   * it reads `canReportLimits` only to say *which reason*, because a refusal
   * comes back and an engine that cannot report never does. So a server that
   * says a Kimi plan is switchable gets a switchable Kimi plan, and one that
   * says a healthy Claude plan is not gets it out of the running — which is
   * how two definitions of "spent" stay one definition.
   */
  it("reads the server's answer and never second-guesses it", () => {
    expect(excludedWhy({ ...kimi, switchable: true, canReportLimits: true })).toBe(null);
    expect(excludedWhy({ ...healthy, switchable: false, canReportLimits: true })).toBe("blocked");
    // Unswitchable and unable to report is the other reason, on the same row.
    expect(excludedWhy({ ...healthy, switchable: false, canReportLimits: false })).toBe("no-signal");
  });

  it("splits a list into what can be a target and what cannot", () => {
    const list = [healthy, blocked, kimi];
    expect(canTarget(list).map((a) => a.id)).toEqual(["kevin"]);
    expect(cannotTarget(list).map((a) => a.id)).toEqual(["alex", "kimi"]);
  });
});

/**
 * **The ordering tests went with the ordering.**
 *
 * Smart's ranking and Manual's order were tested here against a second
 * implementation of `ft_core::switching::key()` — and a test of a mirror
 * proves the mirror consistent with itself, not with the thing it mirrors.
 * The two disagreed in front of QA while every one of these passed.
 *
 * The chain is the server's now, with `the_chain_the_menu_reads_is_the_one_
 * the_sweep_takes` asserting the plan marked `next` is the plan the switch
 * actually takes. What is left to test on this side is that the client reads
 * it and computes nothing — see `no-local-ranking.test.ts`.
 */

describe("the window's own name", () => {
  it("reads Claude's and Codex's spellings of five hours the same way", () => {
    expect(windowShort("five_hour")).toBe("5-hour window");
    expect(windowShort("5_hour")).toBe("5-hour window");
    expect(windowShort("seven_day")).toBe("7-day window");
    expect(windowShort("7_day")).toBe("7-day window");
  });

  it("leaves a window nobody anticipated to the shared helper", () => {
    expect(windowShort("month_code")).toBe("this month, coding");
  });
});

describe("the context window, which is a different quantity", () => {
  it("fills five segments left to right, part-filling the one in progress", () => {
    expect(ticks(0)).toEqual(["", "", "", "", ""]);
    expect(ticks(18)).toEqual(["part", "", "", "", ""]);
    expect(ticks(63)).toEqual(["full", "full", "full", "part", ""]);
    expect(ticks(100)).toEqual(["full", "full", "full", "full", "full"]);
  });

  it("uses the plan readout's own bands, so getting tight looks the same", () => {
    expect(contextTone(18)).toBe("none");
    expect(contextTone(74)).toBe("none");
    expect(contextTone(75)).toBe("amber");
    expect(contextTone(89)).toBe("amber");
    expect(contextTone(90)).toBe("brick");
  });
});

/**
 * The order the bar gives things up in, at the four widths the prototype
 * names. Cheap to pin and impossible to get back once it has drifted: at
 * each width exactly one more thing has gone, and which one is the point.
 */
describe("what the composer bar drops as it narrows", () => {
  it("keeps everything at 704", () => {
    expect(compactLevel(704)).toBe(0);
  });
  it("gives up the effort qualifier at 620", () => {
    expect(compactLevel(620)).toBe(1);
  });
  it("then the context figure at 520", () => {
    expect(compactLevel(520)).toBe(2);
  });
  it("then the plan qualifier at 374", () => {
    expect(compactLevel(374)).toBe(3);
  });
  it("moves at the width and not after it", () => {
    expect(compactLevel(621)).toBe(0);
    expect(compactLevel(521)).toBe(1);
    expect(compactLevel(375)).toBe(2);
  });
});

/** A `Plan` is an `Account` and the compiler has to keep agreeing. */
const _shape: Account = healthy;
void _shape;

/**
 * What choosing a model will cost — the figure the picker puts under it.
 *
 * **Headroom, never runway.** Nothing in this product measures a burn rate,
 * and the one thing this line must not do is turn a number we have into an
 * estimate we do not.
 */
describe("what a model's reach line says", () => {
  const roomy = plan("roomy", "ClaudeCode", [limit({ scope: "five_hour", usedPercent: 63 })]);
  const tight = plan("tight", "ClaudeCode", [limit({ scope: "five_hour", usedPercent: 81 })]);
  const codex = plan("codex", "Codex", [limit({ scope: "5_hour", usedPercent: 10 })]);

  /** The reach line, where there is one. `null` has its own test below. */
  const reach = (...args: Parameters<typeof modelReach>) => {
    const said = modelReach(...args);
    expect(said).not.toBeNull();
    return said!;
  };

  it("names the best plan's headroom and how many plans that is", () => {
    expect(reach("ClaudeCode", "Claude Code", [roomy, tight], NOW).note).toBe(
      "37% left on your best plan, of 2",
    );
  });

  it("says so differently when there is only one plan that runs it", () => {
    expect(reach("ClaudeCode", "Claude Code", [roomy, codex], NOW).note).toBe(
      "37% left on your best plan, the one that runs it",
    );
  });

  /* Allowance is metered per plan and per window, not per model, so two
     models on one provider get the same figure. The caller computes it once
     for the pane for exactly that reason. */
  it("is one figure for the provider, not one per model", () => {
    const once = reach("ClaudeCode", "Claude Code", [roomy, tight], NOW);
    const again = reach("ClaudeCode", "Claude Code", [roomy, tight], NOW);
    expect(once).toEqual(again);
  });

  it("estimates no runway, at any headroom", () => {
    for (const p of [roomy, tight, codex]) {
      const { note } = reach(p.kind, "Whatever", [p], NOW);
      expect(note).not.toMatch(/hour|minute|at your pace|about/);
    }
  });

  it("says a provider has no plan here rather than offering nothing", () => {
    expect(reach("Codex", "Codex", [roomy], NOW).note).toBe("Codex. Not in this selection.");
  });

  /* Still a sentence, and the row stays clickable. Greying it out is how an
     interface says you are being withheld from. */
  it("says when the nearest plan comes back, when every one of them is spent", () => {
    const spent = plan("spent", "ClaudeCode", [
      limit({ scope: "five_hour", usedPercent: 100, status: "blocked", resetsAt: inMinutes(72) }),
    ]);
    expect(reach("ClaudeCode", "Claude Code", [spent], NOW).note).toBe("No plan for another 1h 12m");
  });

  /* The same passed deadline as the chip's, in the sentence that cannot take
     `Due to reset` whole. It claims no duration and does not say the plan is
     back: the time we were told has gone by and nothing has reported since. */
  it("claims no duration once the nearest reset has gone by", () => {
    const stuck = plan("stuck", "ClaudeCode", [
      limit({ scope: "five_hour", usedPercent: 100, status: "blocked", resetsAt: inMinutes(-20 * 60) }),
    ]);
    const { note, tone } = reach("ClaudeCode", "Claude Code", [stuck], NOW);
    expect(note).toBe("No plan. Due to reset, with no reading since.");
    expect(note).not.toMatch(/under a minute|for another/);
    expect(tone).toBe("brick");
  });

  /* A window reading 100% has not refused anything, but it is not headroom
     either — so the plan is still a target and still has nothing to give. */
  it("counts a full window as no room, without calling it a refusal", () => {
    const full = plan("full", "ClaudeCode", [
      limit({ scope: "five_hour", usedPercent: 100, status: "reached", resetsAt: inMinutes(30) }),
    ]);
    expect(reach("ClaudeCode", "Claude Code", [full], NOW).note).toBe("No plan for another 30m");
    expect(excludedWhy(full)).toBe(null);
  });

  it("spends no colour on a plan that is fine", () => {
    expect(reach("ClaudeCode", "Claude Code", [roomy], NOW).tone).toBe("sage");
    expect(reach("ClaudeCode", "Claude Code", [tight], NOW).tone).toBe("amber");
  });

  /**
   * **Nothing at all for a connection that has no allowance.**
   *
   * Not "no reading yet", which says a reading is coming. A pi connection is
   * an API key: metered, billed, and with no window to run out of, which is
   * what `canReportLimits: false` says for good. The picker put "No reading
   * yet" under every one of the 369 models on one key — a sentence about a
   * limit that does not exist, 369 times.
   */
  it("says nothing where there is no allowance to report on", () => {
    const key = plan("key", "Pi", [], { canReportLimits: false });
    expect(modelReach("Pi", "pi", [key], NOW)).toBeNull();

    // And still says it where a plan simply has not reported yet, which is
    // the other thing entirely.
    const quiet = plan("quiet", "ClaudeCode", []);
    expect(modelReach("ClaudeCode", "Claude Code", [quiet], NOW)?.note).toBe("No reading yet");
  });
});

/**
 * Reordering, and **what the list is not allowed to lose while you do it.**
 *
 * Found by QA against the running stack, not by any assertion here: every
 * frontend check was static markup, and this only appears on the round trip
 * — the display was right and the write-back was wrong, so a screenshot of
 * any single frame looked correct.
 *
 * The on-limit list is a filtered view of the order. The plan the
 * conversation is running on is deliberately not a row in it. Writing the
 * rendered rows back dropped it, the chain re-derived a position at the end,
 * and under `Manual` — *tried in the order you set* — a plan somebody put
 * second walked to the bottom one press at a time with nothing saying so.
 */
describe("moving a plan in a list that is not the whole order", () => {
  const stored = ["a", "b", "c", "d"];
  const all = ["a", "b", "c", "d"];
  /** What the menu draws: everything but the plan in use, which is `b`. */
  const shown = ["a", "c", "d"];

  it("keeps the plan in use, at the place it already held", () => {
    expect(reorder(shown, "c", "up", stored, all)).toEqual(["c", "b", "a", "d"]);
  });

  /* The report, exactly: press up or down three times and the plan somebody
     put second has walked to the bottom. */
  it("does not walk the plan in use down the list, however many presses", () => {
    let order = stored;
    for (let press = 0; press < 3; press++) {
      const view = order.filter((id) => id !== "b");
      order = reorder(view, view[view.length - 1]!, "up", order, all)!;
      expect(order).toContain("b");
      expect(order.indexOf("b")).toBe(1);
    }
  });

  it("is stable: a move and its opposite come back to where they started", () => {
    const once = reorder(shown, "c", "up", stored, all)!;
    const view = once.filter((id) => id !== "b");
    expect(reorder(view, "c", "down", once, all)).toEqual(stored);
  });

  /* Excluded plans are rendered outside `limit-order-list` but are inside the
     sequence that gets written back, so they were never at risk — this is the
     check that says so rather than assuming it. */
  it("keeps a plan that is drawn below the Not switched to rule", () => {
    const next = reorder(["a", "c", "blocked"], "c", "up", ["a", "b", "c", "blocked"], [...all, "blocked"]);
    expect(next).toContain("blocked");
  });

  /* Ticked and temporarily not runnable is still somebody's deliberate
     second choice. No row is drawn for it, and it still survives. */
  it("keeps a ticked plan that is not runnable right now", () => {
    const next = reorder(["a", "c"], "c", "up", ["a", "offline", "c"], ["a", "offline", "c"]);
    expect(next).toEqual(["c", "offline", "a"]);
  });

  /**
   * **Dropping an unticked plan is not the same bug.** The order sorts the
   * boundary and is never a way past it: the server refuses a write that
   * orders a plan outside the selection, so an id that has been unticked has
   * to go rather than be preserved.
   */
  it("drops a plan that is no longer ticked", () => {
    expect(reorder(["a", "c"], "c", "up", ["a", "gone", "c"], ["a", "c"])).toEqual(["c", "a"]);
  });

  it("writes nothing when the move would leave the list", () => {
    expect(reorder(shown, "a", "up", stored, all)).toBe(null);
    expect(reorder(shown, "d", "down", stored, all)).toBe(null);
    expect(reorder(shown, "missing", "up", stored, all)).toBe(null);
  });

  /* A plan ticked after the order was last saved has no stored position, so
     there is nothing to put it back at — it stays where the view had it. */
  it("copes with a view holding a plan the stored order has never seen", () => {
    expect(reorder(["a", "new"], "new", "up", ["a", "b"], ["a", "b", "new"])).toEqual([
      "new",
      "b",
      "a",
    ]);
  });
});

/**
 * Four readings QA caught against the running stack, each of which had a
 * correct-looking neighbour hiding it.
 */
describe("what the chip and its tooltip say when things are bad", () => {
  const refusing = plan("alex", "ClaudeCode", [
    limit({ scope: "five_hour", usedPercent: 100, status: "blocked", resetsAt: inMinutes(40) }),
  ], { name: "Startup plan (Alex)" });

  /**
   * **Switching off outranks the reset time.**
   *
   * A switch fails most often precisely when the current plan is refusing,
   * so those two states were competing for one slot and the reset won: the
   * chip read `Nothing left · 40m` and said nothing about the switcher
   * having stopped, on the one reading where that is what somebody has to
   * act on. The reset is on the gauge a click away; this is nowhere else.
   */
  it("keeps Switching off even when the plan is refusing", () => {
    expect(qualifier(refusing, { mode: "smart", stopped: true }, NOW)).toBe("Switching off");
  });

  it("still gives the reset time when the switcher is fine", () => {
    expect(qualifier(refusing, { mode: "smart" }, NOW)).toBe("40m");
  });

  /**
   * **A countdown that has run out is not `under a minute`.**
   *
   * `untilText()` rounds to minutes, so every negative number satisfies its
   * `mins < 1` and comes back as `under a minute`. A refusal lifts only when
   * the provider reports again, so an idle blocked plan held that string for
   * the twenty hours this case is drawn from. The word is right for a
   * deadline about to arrive and wrong for one that already has.
   */
  it("says Due to reset once the reset time has gone by", () => {
    const passed = plan("alex", "ClaudeCode", [
      limit({ scope: "five_hour", usedPercent: 100, status: "blocked", resetsAt: inMinutes(-20 * 60) }),
    ]);
    expect(qualifier(passed, { mode: "smart" }, NOW)).toBe("Due to reset");
    expect(qualifier(passed, { mode: "smart" }, NOW)).not.toBe("under a minute");
  });

  /* The boundary belongs to the passed side, which is where `resets()` puts
     it: a reset due this instant is not a countdown with time on it. */
  it("treats the reset moment itself as passed", () => {
    const now = plan("alex", "ClaudeCode", [
      limit({ scope: "five_hour", usedPercent: 100, status: "rejected", resetsAt: inMinutes(0) }),
    ]);
    expect(qualifier(now, { mode: "smart" }, NOW)).toBe("Due to reset");
  });

  /* And `under a minute` survives where it is true, which is the reason the
     guard is here and not inside `untilText()`. */
  it("still says under a minute for a reset that really is imminent", () => {
    const soon = plan("alex", "ClaudeCode", [
      limit({ scope: "five_hour", usedPercent: 100, status: "blocked", resetsAt: inMinutes(0.3) }),
    ]);
    expect(qualifier(soon, { mode: "smart" }, NOW)).toBe("under a minute");
  });

  /* v37 removed `0% left` so that nought is not read as a quantity — and
     the tooltip put it back under a face correctly saying the window was
     full. */
  it("does not reintroduce 0% left in the tooltip", () => {
    const full = plan("full", "ClaudeCode", [
      limit({ scope: "five_hour", usedPercent: 100, status: "reached" }),
    ], { name: "Startup plan (Alex)" });
    const said = planTitle(full, { mode: "smart" }, "Claude Code", NOW);
    expect(said).not.toContain("0% left");
    expect(said).toContain("5-hour window, nothing left. Startup plan (Alex).");
  });

  it("says the ordinary figure when there is one", () => {
    expect(planTitle(healthy, { mode: "smart" }, "Claude Code", NOW)).toContain(
      "5-hour window, 37% left.",
    );
  });

  /* Kimi meters coding separately and says so, and the fullest of its three
     windows is the one the figure answers for. */
  it("names Kimi's coding window when that is the one that binds", () => {
    const kimi = plan("kimi", "KimiCode", [
      limit({ scope: "five_hour", usedPercent: 47 }),
      limit({ scope: "month", usedPercent: 66 }),
      limit({ scope: "month_code", usedPercent: 71 }),
    ]);
    expect(binding(kimi)?.scope).toBe("month_code");
    expect(planTitle(kimi, { mode: "smart" }, "Kimi Code", NOW)).toContain(
      "this month, coding, 29% left.",
    );
  });
});
