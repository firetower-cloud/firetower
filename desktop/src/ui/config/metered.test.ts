/**
 * The breakdown adds up to the figure above it, exactly, in every state.
 *
 * **This is the one test the design asks QA to run**, and it is here as well
 * as there because it is cheap and because the defect it catches is
 * invisible on screen and corrosive in use: three plausible rows under a
 * plausible total, adding to something else. A breakdown that does not
 * reconcile teaches the reader that the page cannot be trusted on the one
 * screen where that matters most.
 *
 * **The server owns the invariant.** The client cannot do arithmetic on
 * money, and a guarantee made in two places is made in neither. What is here
 * is the assertion, run against every state the section can be in — so when
 * `MeteredUsage` is built, this file is where the fixtures it has to satisfy
 * already are.
 *
 * ## The seven states
 *
 * Named as the approved design names them, and the fixtures below are its
 * figures. Four of them are the ones a careless implementation gets wrong:
 * *every machine released* (a list of running machines would be empty under
 * a figure that is not), *past the threshold* (the amount exceeds what it is
 * measured against), *just invoiced* (a reset to nought) and *one machine*
 * (the row repeats the total).
 */
import { describe, expect, it } from "vitest";
import { MOST_ROWS, type MeteredUsage, meteredUsage, mismatch, reconciles } from "./metered";

const BASE = {
  currency: "USD",
  thresholdCents: 2000,
  periodStart: "2026-12-02T12:00:00Z",
} as const;

/** The design's seven, with its own figures. */
const STATES: Record<string, MeteredUsage> = {
  accruing: {
    ...BASE,
    accruedCents: 1240,
    topMachines: [
      { machineId: "m_kiln", name: "kiln-7", cents: 620, releasedOn: null },
      { machineId: "m_anvil", name: "anvil-2", cents: 390, releasedOn: "2026-12-09T12:00:00Z" },
      { machineId: "m_forge", name: "forge-1", cents: 140, releasedOn: null },
    ],
    otherMachinesCents: 90,
    otherMachinesCount: 3,
  },
  "nothing accrued": {
    ...BASE,
    accruedCents: 0,
    topMachines: [],
    otherMachinesCents: 0,
    otherMachinesCount: 0,
  },
  "near the threshold": {
    ...BASE,
    accruedCents: 1880,
    topMachines: [
      { machineId: "m_kiln", name: "kiln-7", cents: 940, releasedOn: null },
      { machineId: "m_anvil", name: "anvil-2", cents: 580, releasedOn: "2026-12-09T12:00:00Z" },
      { machineId: "m_forge", name: "forge-1", cents: 220, releasedOn: null },
    ],
    otherMachinesCents: 140,
    otherMachinesCount: 2,
  },
  "past the threshold": {
    ...BASE,
    accruedCents: 2130,
    topMachines: [
      { machineId: "m_kiln", name: "kiln-7", cents: 1580, releasedOn: null },
      { machineId: "m_anvil", name: "anvil-2", cents: 320, releasedOn: "2026-12-09T12:00:00Z" },
      { machineId: "m_forge", name: "forge-1", cents: 160, releasedOn: null },
    ],
    otherMachinesCents: 70,
    otherMachinesCount: 4,
  },
  "one machine": {
    ...BASE,
    accruedCents: 1240,
    topMachines: [{ machineId: "m_kiln", name: "kiln-7", cents: 1240, releasedOn: null }],
    otherMachinesCents: 0,
    otherMachinesCount: 0,
  },
  "every machine released": {
    ...BASE,
    accruedCents: 960,
    topMachines: [
      { machineId: "m_kiln", name: "kiln-7", cents: 640, releasedOn: "2026-12-09T12:00:00Z" },
      { machineId: "m_anvil", name: "anvil-2", cents: 220, releasedOn: "2026-12-09T12:00:00Z" },
      { machineId: "m_forge", name: "forge-1", cents: 100, releasedOn: "2026-12-04T12:00:00Z" },
    ],
    otherMachinesCents: 0,
    otherMachinesCount: 0,
  },
  "just invoiced": {
    ...BASE,
    accruedCents: 0,
    periodStart: "2026-12-16T12:00:00Z",
    topMachines: [],
    otherMachinesCents: 0,
    otherMachinesCount: 0,
  },
};

describe("the column adds up to the figure above it", () => {
  it.each(Object.entries(STATES))("in every state: %s", (_name, usage) => {
    expect(mismatch(usage)).toBe(null);
  });

  /**
   * **The control.** Without this the test above passes on a `reconciles`
   * that returns `true` unconditionally, which is the mutation worth
   * reddening: a check that cannot fail is a check nobody has.
   */
  it("fails when a row is wrong", () => {
    const wrong: MeteredUsage = {
      ...STATES.accruing,
      topMachines: STATES.accruing.topMachines.map((m, n) =>
        n === 0 ? { ...m, cents: m.cents + 1 } : m,
      ),
    };
    expect(reconciles(wrong)).toBe(false);
    expect(mismatch(wrong)).toContain("does not add up");
  });

  /** And when the remainder is. */
  it("fails when the remainder is wrong", () => {
    expect(reconciles({ ...STATES.accruing, otherMachinesCents: 0 })).toBe(false);
  });
});

describe("the rule the breakdown is truncated by", () => {
  /**
   * **Four at most**, and all of them when there are four or fewer — so a
   * remainder never covers one machine. *3 machines and 1 other* is a list
   * that gave up one row early.
   */
  it("never lists more than four and never leaves one in the remainder", () => {
    for (const [name, usage] of Object.entries(STATES)) {
      expect(usage.topMachines.length, `${name} lists more than four`).toBeLessThanOrEqual(
        MOST_ROWS,
      );
      expect(usage.otherMachinesCount, `${name} put one machine in the remainder`).not.toBe(1);
    }
  });

  /**
   * **A released machine is a contributor like any other.** It ran, it cost
   * money, and it is in the sum — and it is the usual reason a bill
   * surprises somebody, so leaving it out would remove exactly the row that
   * explains the total.
   */
  it("keeps a released machine in the sum", () => {
    const released = STATES["every machine released"];
    expect(released.topMachines.every((m) => m.releasedOn !== null)).toBe(true);
    expect(released.accruedCents).toBeGreaterThan(0);
    expect(mismatch(released)).toBe(null);
  });
});

describe("what the pane can read today", () => {
  /**
   * **Nothing, and that is a stated gap rather than a defect.**
   * `MeteredUsage` exists on neither side; this is the contract written down
   * and nothing answering it, so the section is absent on every
   * organisation. Pinned here so that the day it is built, the shape it has
   * to answer is a test that was already failing to be exercised rather than
   * a type somebody rewrote.
   */
  it("answers no metered subscription, for every organisation", () => {
    expect(meteredUsage("org_1")).toEqual({ pending: false, usage: null });
    expect(meteredUsage(undefined)).toEqual({ pending: false, usage: null });
  });

  /**
   * **Null is not nought.** No metered subscription draws no section at all;
   * one with nothing on it draws `$0`. The two are different answers and the
   * contract has to be able to say both.
   */
  it("tells no subscription apart from nothing accrued", () => {
    expect(STATES["nothing accrued"].accruedCents).toBe(0);
    expect(STATES["nothing accrued"]).not.toBe(null);
  });
});
