/**
 * Both orders, every step, as two tables.
 *
 * ## Why both orders, always
 *
 * Two of the three mutants the QA plan names are invisible to a test that
 * checks one order:
 *
 * - `order.length - 2` → `order.length - 1` in the counter reads *1 of 5* on
 *   the cloud path and *1 of 6* on the own path. Either table alone looks
 *   plausible; the pair does not.
 * - a step dropped from one order and not the other moves every index after
 *   it, and the counter and the Back table both read off indices.
 *
 * So every table below is written twice, side by side, and what the two
 * orders do and do not agree about is asserted in as many words rather than
 * left to be noticed.
 *
 * ## Back is gone from the first step, and this file is where that is recorded
 *
 * `where` drew a chevron that went to `sign` — a step `Flow` has no body
 * for, so the screen was blank and had nothing on it to leave by. That was
 * true of `task` while `task` was first and nobody reported it; `where` is
 * the first thing a customer sees. [`FIRST`] is what the Back table and the
 * walk below are now written against, so the front of the flow is one name
 * rather than an index repeated in three places.
 *
 * ## The asymmetry is gone, and this file is where that is recorded
 *
 * `code` used to have a Back on the cloud path and none on the own path.
 * That fell out of the prototype's `at <= 5` meeting an eighth step, the
 * owner was asked and said "idk", and it was built as drawn. Deleting
 * `task` made both orders one shorter, which put `code` at 4 and 5 — inside
 * the ceiling on both — so the clause had stopped doing anything and was
 * removed rather than re-tuned to `at <= 4` to preserve an accident.
 * [`THE SYMMETRY`] below pins the new answer, so this is a deliberate edit
 * to a named test rather than a silent drift.
 */
import { describe, expect, it } from "vitest";
import {
  FIRST,
  ORDER_CLOUD,
  ORDER_OWN,
  at,
  counted,
  counter,
  hasBack,
  next,
  orderFor,
  previous,
  type Step,
} from "~/ui/onboarding/steps";

/** Every step either order can be on, in the order the tables are written. */
const BOTH = ORDER_OWN;

const table = (own: boolean, f: (s: Step) => unknown) =>
  Object.fromEntries(orderFor(own).map((s) => [s, f(s)]));

describe("the two orders", () => {
  it("renting a machine is six steps", () => {
    expect(ORDER_CLOUD).toEqual(["sign", "where", "pay", "agent", "code", "ready"]);
  });

  /**
   * **`task` is in neither, and that is the deletion's own assertion.**
   *
   * A step removed from the union but left in an order is a type error; a
   * step removed from an order and left in the union is not, and would be a
   * step nothing can reach with every table still complete.
   */
  it("never offers to ask for a job", () => {
    expect([...ORDER_CLOUD, ...ORDER_OWN]).not.toContain("task");
  });

  it("a computer of your own inserts a seventh, between pay and agent", () => {
    expect(ORDER_OWN).toEqual([
      "sign",
      "where",
      "pay",
      "computer",
      "agent",
      "code",
      "ready",
    ]);
    expect(ORDER_OWN.filter((s) => s !== "computer")).toEqual([...ORDER_CLOUD]);
  });

  it("puts landed in neither", () => {
    expect(at("landed", false)).toBe(-1);
    expect(at("landed", true)).toBe(-1);
  });
});

describe("the counter", () => {
  /**
   * **Both tables, because one of them is right under the mutant.**
   * `length - 1` reads *1 of 5* on the cloud path, which is the denominator
   * of the *other* order — so a test that only knew about the own path would
   * be green over it.
   */
  it("counts four on the cloud path and five on the own one", () => {
    expect(table(false, (s) => (counted(s, false) ? counter(s, false) : null))).toEqual({
      sign: null,
      where: "1 of 4",
      pay: "2 of 4",
      agent: "3 of 4",
      code: "4 of 4",
      ready: null,
    });
    expect(table(true, (s) => (counted(s, true) ? counter(s, true) : null))).toEqual({
      sign: null,
      where: "1 of 5",
      pay: "2 of 5",
      computer: "3 of 5",
      agent: "4 of 5",
      code: "5 of 5",
      ready: null,
    });
  });

  /** The two ends are not steps: nobody is partway through before signing in. */
  it("does not count the door or the finish", () => {
    for (const own of [false, true]) {
      expect(counted("sign", own)).toBe(false);
      expect(counted("ready", own)).toBe(false);
    }
  });

  /**
   * The last counted step is the denominator, in both orders.
   *
   * This is the arithmetic the mutant breaks, stated as a property: whatever
   * the count says there are, that is how many there actually are.
   */
  it("ends on its own denominator", () => {
    for (const own of [false, true]) {
      const counting = orderFor(own).filter((s) => counted(s, own));
      expect(counter(counting[counting.length - 1], own)).toBe(
        `${counting.length} of ${counting.length}`,
      );
    }
  });
});

describe("the Back chevron", () => {
  /** Both tables in full, which is the only thing that sees the mutant. */
  it("appears on the same steps in both orders", () => {
    expect(table(false, (s) => hasBack(s, false))).toEqual({
      sign: false,
      where: false,
      pay: true,
      agent: false,
      code: true,
      ready: false,
    });
    expect(table(true, (s) => hasBack(s, true))).toEqual({
      sign: false,
      where: false,
      pay: true,
      computer: false,
      agent: false,
      code: true,
      ready: false,
    });
  });

  /**
   * **THE FIRST STEP — the one a customer can actually press, and the
   * reason this table changed.**
   *
   * `where` had a chevron and it went to `sign`, which `Flow` draws no body
   * for: a blank card with no control on it and no way off. It was true of
   * `task` before the step was deleted and nobody reached it; `where` is
   * the first thing on screen, so everybody does.
   *
   * Asserted against [`FIRST`] rather than against the name, so that moving
   * the front of the flow moves this with it rather than leaving a number
   * behind. Mutation: restore `at(step, own) > 0` in `hasBack` and this
   * reddens on both orders.
   */
  it("never draws one on the first step this flow draws", () => {
    for (const own of [false, true]) {
      expect([own, FIRST, hasBack(FIRST, own)]).toEqual([own, FIRST, false]);
      /* And the step after it does, so the mutation above is the only thing
         this can be reading — a `hasBack` that answered false everywhere
         would pass the line above on its own. */
      expect(hasBack(next(FIRST, own), own)).toBe(true);
    }
  });

  /**
   * THE SYMMETRY — a behaviour change, recorded here.
   *
   * `code` had a Back on the cloud order and none on the own one, because
   * the prototype's condition ends `at <= 5` and `code` was index 5 and 6.
   * It is 4 and 5 now, so that clause had stopped excluding anything.
   *
   * It was removed rather than re-tuned. Keeping it would be a dead clause
   * that reads like a rule; writing `at <= 4` would be a number picked to
   * reproduce an accident the owner had already shrugged at. If the
   * asymmetry is wanted back, this is the test to edit and `i <= 4` is the
   * clause to restore.
   */
  it("treats the two orders the same, which it did not before", () => {
    const differs = ORDER_CLOUD.filter((s) => hasBack(s, false) !== hasBack(s, true));
    expect(differs).toEqual([]);
    expect(hasBack("code", false)).toBe(true);
    expect(hasBack("code", true)).toBe(true);
  });

  /**
   * Three steps never go back, and the reason is the same for all three:
   * something has been bought, connected or started, and a chevron would be
   * a claim about undoing it.
   */
  it("never offers a way back out of agent, computer or ready", () => {
    for (const own of [false, true]) {
      for (const step of ["agent", "computer", "ready"] as const) {
        expect(hasBack(step, own)).toBe(false);
      }
    }
    expect(hasBack("sign", false)).toBe(false);
  });
});

describe("moving between steps", () => {
  it("walks forward through the whole of either order", () => {
    for (const own of [false, true]) {
      const order = orderFor(own);
      expect(order.slice(0, -1).map((s) => next(s, own))).toEqual([...order.slice(1)]);
    }
  });

  /**
   * **Back through the steps this flow draws, which starts at [`FIRST`] and
   * not at `sign`.**
   *
   * `sign` is `Connect`'s, on the far side of authentication, so it is a
   * step this walk can never arrive at — the slice below starts one later
   * than it used to for exactly that reason.
   */
  it("walks back through every step this flow draws", () => {
    for (const own of [false, true]) {
      const order = orderFor(own).slice(at(FIRST, own));
      expect(order.slice(1).map((s) => previous(s, own))).toEqual([...order.slice(0, -1)]);
    }
  });

  /**
   * **Nothing this flow draws goes back to `sign`.**
   *
   * The property behind the walk above, and the one that holds whatever the
   * orders become: `Flow` has no body for `sign`, so answering it from
   * anywhere is a blank screen. Mutation: restore `Math.max(0, …)` in
   * `previous` and `where` answers `sign` again.
   */
  it("never answers a step this flow draws no body for", () => {
    for (const own of [false, true]) {
      for (const step of orderFor(own).slice(at(FIRST, own))) {
        expect([step, previous(step, own)]).toEqual([step, expect.not.stringMatching(/^sign$/)]);
      }
    }
  });

  /** Neither end runs off the flow; both are fixed points. */
  it("stops at both ends", () => {
    for (const own of [false, true]) {
      expect(previous(FIRST, own)).toBe(FIRST);
      expect(next("ready", own)).toBe("ready");
      /* `sign` and `landed` are outside the walk rather than at its edges,
         and both answer themselves rather than stepping into it. */
      expect(previous("sign", own)).toBe("sign");
      expect(previous("landed", own)).toBe("landed");
    }
  });

  /**
   * **Back from `agent` skips `computer` on the cloud path and lands on it
   * on the own path**, which is the whole of what choosing your own computer
   * does to the shape of the flow.
   */
  it("puts the own-computer step behind agent only where it exists", () => {
    expect(previous("agent", false)).toBe("pay");
    expect(previous("agent", true)).toBe("computer");
    expect(next("pay", false)).toBe("agent");
    expect(next("pay", true)).toBe("computer");
  });
});

describe("the union and the orders agree", () => {
  /**
   * Every step except `landed` is in the longer order.
   *
   * A step added to the union and to nothing else is a step the chrome
   * cannot count, cannot go back from and cannot reach — and that is a
   * compile-time hole in `scene.ts`'s tables but a silent one here.
   */
  it("reaches every step of the flow from the own order", () => {
    const union: Step[] = [
      "sign",
      "where",
      "pay",
      "computer",
      "agent",
      "code",
      "ready",
      "landed",
    ];
    expect(union.filter((s) => s !== "landed")).toEqual([...BOTH]);
  });
});
