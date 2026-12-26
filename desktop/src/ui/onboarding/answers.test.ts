/**
 * What the chrome says about what has been answered, as two tables.
 *
 * Both derivations are pure, so both can be asserted over the whole flow at
 * once — which is the only shape that catches a row appearing a step late or
 * a fact that stopped appearing at all. A single `expect(rows).toHaveLength(2)`
 * at one step is true of a great many wrong implementations.
 */
import { describe, expect, it } from "vitest";
import { factsFor, saidSoFar, NOTHING, type Answers } from "~/ui/onboarding/answers";
import { ORDER_CLOUD, ORDER_OWN, orderFor, type Step } from "~/ui/onboarding/steps";
import * as copy from "~/ui/onboarding/onboarding-copy";

/** Somebody who answered every step. */
const EVERYTHING: Answers = {
  ask: "Find and fix a failing test",
  own: false,
  size: "Small",
  shape: "small-2x4",
  org: "Kevin's Firetower",
  agent: copy.CLAUDE_CODE,
  agentKind: "claude-code",
  accountId: "acc_1",
  repo: "firetower-cloud/firetower",
  repoId: "r_1",
  noCode: false,
  address: "",
  hostId: "",
  seats: 1,
  orgId: "",
  up: false,
};

const rowsAt = (step: Step, a: Answers = EVERYTHING) =>
  saidSoFar(step, a, orderFor(a.own)).map((r) => `${r.step}: ${r.text}`);

describe("the collapsed rows", () => {
  /**
   * The whole walk, in one assertion.
   *
   * Each step shows every answer behind it and none of the ones in front.
   * A row that arrives a step late or early moves two rows of this table,
   * which is what makes it worth writing as a table.
   */
  it("shows every answer behind the live step and none in front of it", () => {
    expect(Object.fromEntries(ORDER_CLOUD.map((s) => [s, rowsAt(s)]))).toEqual({
      sign: [],
      task: [],
      where: ["task: Find and fix a failing test"],
      pay: ["task: Find and fix a failing test", "where: Small machine"],
      agent: [
        "task: Find and fix a failing test",
        "where: Small machine",
        "pay: Kevin's Firetower",
      ],
      code: [
        "task: Find and fix a failing test",
        "where: Small machine",
        "pay: Kevin's Firetower",
        "agent: Claude Code",
      ],
      ready: [
        "task: Find and fix a failing test",
        "where: Small machine",
        "pay: Kevin's Firetower",
        "agent: Claude Code",
        "code: firetower-cloud/firetower",
      ],
    });
  });

  /** The eight-step order shows the same rows, with the machine step in it. */
  it("walks the own-computer order too", () => {
    const own: Answers = { ...EVERYTHING, own: true, size: "", shape: "" };
    /* `pay` is behind `computer` in this order — the machine step is
       inserted *after* paying — so its row is there too. */
    expect(rowsAt("computer", own)).toEqual([
      "task: Find and fix a failing test",
      "where: My own computer",
      "pay: Kevin's Firetower",
    ]);
    expect(rowsAt("ready", own)).toContain("where: My own computer");
    /* And never the rented machine's row, which is the other branch. */
    expect(rowsAt("ready", own).join()).not.toContain("machine");
  });

  /**
   * **A step that was skipped leaves no row.**
   *
   * *I'll decide later* and *Do this later* are real answers and the thing
   * they answer is *nothing yet*. A row saying so would be the interface
   * narrating itself, and there would be nothing to change back to.
   *
   * Paired with the positive in the same test, because *no rows* is also
   * what a deleted function returns.
   */
  it("leaves nothing behind for a step that was skipped", () => {
    const skipped: Answers = { ...EVERYTHING, ask: "", agent: "" };
    const rows = rowsAt("ready", skipped);
    expect(rows.some((r) => r.startsWith("task:"))).toBe(false);
    expect(rows.some((r) => r.startsWith("agent:"))).toBe(false);
    /* The control: the ones that *were* answered are still there. */
    expect(rows).toContain("where: Small machine");
    expect(rows).toContain("pay: Kevin's Firetower");
    /* And with everything answered, both of the missing ones appear. */
    expect(rowsAt("ready").some((r) => r.startsWith("task:"))).toBe(true);
    expect(rowsAt("ready").some((r) => r.startsWith("agent:"))).toBe(true);
  });

  /**
   * `code` is the one step whose *no* is still an answer.
   *
   * *No code for this one* is a decision about the job rather than a step
   * left undone, and `ready` names it on the facts card, so the row says so.
   */
  it("records choosing no code at all", () => {
    expect(rowsAt("ready", { ...EVERYTHING, repo: "", noCode: true })).toContain(
      `code: ${copy.NO_CODE_NEEDED}`,
    );
    /* **And not merely from having no repository.** Somebody who has not
       answered `code` has no repository either, and reading that as a
       decision puts a row on the screen for a step they never saw. */
    expect(rowsAt("ready", { ...EVERYTHING, repo: "" }).join()).not.toContain("code:");
  });

  /** Whitespace is not an answer. */
  it("does not count a job of spaces", () => {
    expect(rowsAt("where", { ...EVERYTHING, ask: "   " })).toEqual([]);
  });

  /**
   * Nothing answered is no rows, at every step of both orders.
   *
   * `NOTHING` rather than `{ ...NOTHING, own: true }`: choosing a computer
   * of your own **is** an answer and does produce a row, which is what the
   * case above is for. This one is about somebody who has said nothing at
   * all, which is the state every flow starts in.
   */
  it("says nothing at all before anything has been answered", () => {
    for (const step of ORDER_CLOUD) expect(rowsAt(step, NOTHING)).toEqual([]);
    for (const step of ORDER_OWN) {
      expect(saidSoFar(step, NOTHING, ORDER_OWN)).toEqual([]);
    }
  });
});

describe("the facts card", () => {
  const factsAt = (step: Step, a: Answers = EVERYTHING) =>
    factsFor(step, a, orderFor(a.own)).map((f) => `${f.text}${f.wait ? " …" : f.ok ? " ✓" : ""}`);

  /**
   * The whole card, step by step.
   *
   * The machine appears at `pay` as a choice and becomes something being
   * waited for after it. The agent and the repository arrive at the two
   * steps that have them.
   */
  it("builds up over the flow", () => {
    expect(Object.fromEntries(ORDER_CLOUD.map((s) => [s, factsAt(s)]))).toEqual({
      sign: [],
      task: [],
      where: [],
      pay: ["Small machine ✓"],
      agent: ["Small machine, starting …"],
      code: ["Small machine, starting …", "Claude Code ✓"],
      ready: [
        "Small machine, starting …",
        "Claude Code ✓",
        "firetower-cloud/firetower ✓",
      ],
    });
  });

  /**
   * **A machine that has answered says so, and the pair is the test.**
   *
   * *starting* with dots and *ready* with a tick are the same row in two
   * states; asserting either alone passes against a card stuck in it.
   */
  it("settles the machine once it is up", () => {
    expect(factsAt("agent")).toEqual(["Small machine, starting …"]);
    expect(factsAt("agent", { ...EVERYTHING, up: true })).toEqual(["Small machine, ready ✓"]);
  });

  /** A computer of your own is never *starting*: it is theirs and it is on. */
  it("never says a computer of your own is starting", () => {
    const own: Answers = { ...EVERYTHING, own: true, size: "", shape: "" };
    for (const step of ORDER_OWN) {
      expect(factsAt(step, own).join()).not.toContain("starting");
    }
    expect(factsAt("agent", own)).toEqual([`${copy.YOUR_OWN_COMPUTER} ✓`]);
  });

  /** Finishing with no repository still says what was decided. */
  it("names the decision not to connect any code", () => {
    expect(factsAt("ready", { ...EVERYTHING, repo: "", noCode: true })).toContain(
      `${copy.NO_CODE_NEEDED} ✓`,
    );
    /* The control: no answer at all is no row, not a decision inferred. */
    expect(factsAt("ready", { ...EVERYTHING, repo: "" }).join()).not.toContain(
      copy.NO_CODE_NEEDED,
    );
  });

  /** No agent connected is no agent row, and the control beside it. */
  it("leaves the agent off where none was connected", () => {
    expect(factsAt("ready", { ...EVERYTHING, agent: "" }).join()).not.toContain("Claude");
    expect(factsAt("ready").join()).toContain("Claude Code");
  });
});
