/**
 * Both orders, every step, as two tables.
 *
 * ## Why both orders, always
 *
 * Two of the three mutants the QA plan names are invisible to a test that
 * checks one order:
 *
 * - `order.length - 2` → `order.length - 1` in the counter reads *1 of 6* on
 *   the cloud path and *1 of 7* on the own path. Either table alone looks
 *   plausible; the pair does not.
 * - `at <= 5` → `at <= 6` in `hasBack` puts a Back button on `code` in the
 *   own-computer order, where the prototype has none. It changes **nothing**
 *   on the cloud order, so a cloud-only test is green over it.
 *
 * So every table below is written twice, side by side, and the asymmetry
 * between them is asserted in as many words rather than left to be noticed.
 *
 * ## The asymmetry is intended, and this file is where that is recorded
 *
 * `code` has a Back on the cloud path and none on the own path. That falls
 * out of the prototype's `at <= 5` meeting an eighth step, and it is almost
 * certainly an accident of how the condition was written. It is built as
 * drawn, on the rule that an approved prototype is a contract. [`THE
 * ASYMMETRY`] below pins it so QA reads it as intended rather than filing it
 * as a bug — and so that changing it is a deliberate edit to a named test
 * rather than a silent one.
 */
import { describe, expect, it } from "vitest";
import {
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
  it("renting a machine is seven steps", () => {
    expect(ORDER_CLOUD).toEqual(["sign", "task", "where", "pay", "agent", "code", "ready"]);
  });

  it("a computer of your own inserts an eighth, between pay and agent", () => {
    expect(ORDER_OWN).toEqual([
      "sign",
      "task",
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
   * `length - 1` reads *1 of 6* on the cloud path, which is the denominator
   * of the *other* order — so a test that only knew about the own path would
   * be green over it.
   */
  it("counts five on the cloud path and six on the own one", () => {
    expect(table(false, (s) => (counted(s, false) ? counter(s, false) : null))).toEqual({
      sign: null,
      task: "1 of 5",
      where: "2 of 5",
      pay: "3 of 5",
      agent: "4 of 5",
      code: "5 of 5",
      ready: null,
    });
    expect(table(true, (s) => (counted(s, true) ? counter(s, true) : null))).toEqual({
      sign: null,
      task: "1 of 6",
      where: "2 of 6",
      pay: "3 of 6",
      computer: "4 of 6",
      agent: "5 of 6",
      code: "6 of 6",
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
  it("appears on the same three steps in both orders, and on code only in one", () => {
    expect(table(false, (s) => hasBack(s, false))).toEqual({
      sign: false,
      task: true,
      where: true,
      pay: true,
      agent: false,
      code: true,
      ready: false,
    });
    expect(table(true, (s) => hasBack(s, true))).toEqual({
      sign: false,
      task: true,
      where: true,
      pay: true,
      computer: false,
      agent: false,
      code: false,
      ready: false,
    });
  });

  /**
   * THE ASYMMETRY — intended, recorded, and one character to change.
   *
   * `code` is index 5 on the cloud order and index 6 on the own order, and
   * the prototype's condition ends `at <= 5`. The owner was asked and said
   * "idk", so it is built as drawn. If it should be symmetric, this is the
   * test to edit and `steps.ts`'s `i <= 5` is the character.
   */
  it("is the one place the two orders disagree", () => {
    const differs = ORDER_CLOUD.filter((s) => hasBack(s, false) !== hasBack(s, true));
    expect(differs).toEqual(["code"]);
    expect(hasBack("code", false)).toBe(true);
    expect(hasBack("code", true)).toBe(false);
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

  it("walks back through the whole of either order", () => {
    for (const own of [false, true]) {
      const order = orderFor(own);
      expect(order.slice(1).map((s) => previous(s, own))).toEqual([...order.slice(0, -1)]);
    }
  });

  /** Neither end runs off the order; both are fixed points. */
  it("stops at both ends", () => {
    for (const own of [false, true]) {
      expect(previous("sign", own)).toBe("sign");
      expect(next("ready", own)).toBe("ready");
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
      "task",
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
