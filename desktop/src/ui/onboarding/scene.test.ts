/**
 * The tower, every step of it, as one table.
 *
 * ## Why a table and not ten assertions
 *
 * The scene is ten opacities and most of them are 0 most of the time.
 * `expect(oLamp).toBe(0)` at `code` passes against a module that returns
 * zero for everything, against one that returns `undefined`, and against one
 * that was deleted — so an absence asserted on its own is not an assertion.
 * Every row of [`TABLE`] is checked at once, which pairs every 0 with the
 * step where the same part is 1, and [`moves`] below makes that pairing a
 * rule rather than a habit: a part that stops changing fails even if the
 * table were ever written without its other half.
 *
 * The table is the specification's, copied from it rather than read off the
 * implementation. The first row is the one to read twice: at `sign` the
 * tower is **finished** — `done: 6`, lit, beam sweeping, deepest night — and
 * at `where` it drops to a pair of legs and builds back up.
 *
 * **`task` had a row and does not any more.** It was the collapse, `done: 0`
 * on bare ground, and the step is deleted. The drop still happens, one step
 * later and one rung further up: `sign` is 6 and `where` is 1.
 *
 * ## The three mutants this is written to catch
 *
 * Named in the QA plan, and each was run against this file before it was
 * committed:
 *
 * - `done >= 4` → `done > 4` in `oPerson`: the person and the stairs arrive
 *   one step late. Caught by the `code` row, and only by a test that asserts
 *   the whole table.
 * - A palette index off by one anywhere: caught by `t`, which is its own
 *   column.
 * - A part wired to a constant: caught by [`moves`].
 */
import { describe, expect, it } from "vitest";
import { SKY, sceneValues } from "~/ui/onboarding/scene";
import { ORDER_OWN, type Step } from "~/ui/onboarding/steps";

/**
 * The specification's table, verbatim.
 *
 * `person` covers `oPerson` and `oStairs`, which are the same expression and
 * arrive together; both are asserted below.
 */
const TABLE: Record<
  Step,
  {
    done: number;
    t: number;
    legs: number;
    brace: number;
    cabin: number;
    person: number;
    lamp: number;
    beam: number;
    stars: number;
    moon: number;
    sun: number;
  }
> = {
  // prettier-ignore
  sign:     { done: 6, t: 0, legs: 1, brace: 1, cabin: 1, person: 1, lamp: 1, beam: 1, stars: 1,    moon: 1,    sun: 0 },
  // prettier-ignore
  where:    { done: 1, t: 1, legs: 1, brace: 0, cabin: 0, person: 0, lamp: 0, beam: 0, stars: 0.9,  moon: 1,    sun: 0 },
  // prettier-ignore
  pay:      { done: 2, t: 2, legs: 1, brace: 1, cabin: 0, person: 0, lamp: 0, beam: 0, stars: 0.7,  moon: 0.85, sun: 0 },
  // prettier-ignore
  computer: { done: 3, t: 3, legs: 1, brace: 1, cabin: 1, person: 0, lamp: 0, beam: 0, stars: 0.3,  moon: 0.5,  sun: 0 },
  // prettier-ignore
  agent:    { done: 3, t: 3, legs: 1, brace: 1, cabin: 1, person: 0, lamp: 0, beam: 0, stars: 0.3,  moon: 0.5,  sun: 0 },
  // prettier-ignore
  code:     { done: 4, t: 4, legs: 1, brace: 1, cabin: 1, person: 1, lamp: 0, beam: 0, stars: 0,    moon: 0,    sun: 1 },
  // prettier-ignore
  ready:    { done: 6, t: 5, legs: 1, brace: 1, cabin: 1, person: 1, lamp: 1, beam: 0, stars: 0,    moon: 0,    sun: 1 },
  /* Not a step of the flow — it is what the flow becomes once *Open it* has
     been pressed — but the scene is still drawn for the instant before the
     hand-off completes, and it must look like `ready` rather than crash. */
  // prettier-ignore
  landed:   { done: 6, t: 5, legs: 1, brace: 1, cabin: 1, person: 1, lamp: 1, beam: 0, stars: 0,    moon: 0,    sun: 1 },
};

const STEPS = Object.keys(TABLE) as Step[];

/** The table, flattened the way `sceneValues` answers it. */
const read = (step: Step) => {
  const v = sceneValues(step);
  return {
    done: v.done,
    t: v.t,
    legs: v.oLegs,
    brace: v.oBrace,
    cabin: v.oCabin,
    person: v.oPerson,
    lamp: v.oLamp,
    beam: v.oBeam,
    stars: v.oStars,
    moon: v.oMoon,
    sun: v.oSun,
  };
};

describe("the tower, step by step", () => {
  it("draws the whole table", () => {
    expect(Object.fromEntries(STEPS.map((s) => [s, read(s)]))).toEqual(TABLE);
  });

  /**
   * **Every part moves at least once, except the legs.**
   *
   * This is the guard the QA plan calls Rule 1, made structural. A scene
   * module that answered 0 for everything, or `undefined` for everything,
   * satisfies most of the table's cells; it cannot satisfy this. Each column
   * is required to take more than one value across the steps, so a part
   * wired to a constant fails here even if somebody later rewrites the table
   * around it.
   *
   * **`legs` is the exception, and it became one when `task` was deleted.**
   * That was the only step with `done: 0`, so it was the only step where the
   * legs were a ghost outline rather than a part. Every step the flow can
   * now be on has `done >= 1`, so `oLegs` is 1 throughout and `gLegs` is
   * drawn nowhere.
   *
   * Nothing is broken by that — the tower still drops from six parts at
   * `sign` to one at `where` and builds back up — but a piece of the artwork
   * is now unreachable, and the honest way to say so is to name it here
   * rather than to drop the property. If the ghosted legs are wanted back,
   * `DONE.where` is the `0` to write and this list is the line to empty.
   */
  const ALWAYS_BUILT = ["legs"] as const;

  it("moves every part at least once across the flow", () => {
    const columns = Object.keys(TABLE.sign) as (keyof (typeof TABLE)["sign"])[];
    const flat = STEPS.map((s) => read(s));
    const stuck = columns.filter((k) => new Set(flat.map((v) => v[k])).size < 2);
    expect(stuck).toEqual([...ALWAYS_BUILT]);
  });

  /** And the one that does not move is built, rather than missing everywhere. */
  it("has the legs up on every step the flow can reach", () => {
    expect(STEPS.map((s) => sceneValues(s).oLegs)).toEqual(STEPS.map(() => 1));
    expect(STEPS.map((s) => sceneValues(s).gLegs)).toEqual(STEPS.map(() => 0));
  });

  /** `oStairs` is `oPerson`'s expression, and they arrive together or not at all. */
  it("raises the stairs with the person", () => {
    expect(STEPS.map((s) => sceneValues(s).oStairs)).toEqual(STEPS.map((s) => TABLE[s].person));
  });
});

describe("the sky", () => {
  /**
   * Six palettes, and the index is total over the step union.
   *
   * The prototype reads the palette through a numeric map with **no key for
   * 5**, which is correct today and a crash the day a ninth step produces
   * `done: 5`. This asserts the property that replaced it: every step in the
   * union resolves to a real palette, with every colour present.
   */
  it("gives every step a palette, with no hole", () => {
    for (const step of STEPS) {
      const v = sceneValues(step);
      expect(SKY).toContain(v.c);
      expect(v.t).toBeGreaterThanOrEqual(0);
      expect(v.t).toBeLessThan(SKY.length);
      expect(Object.values(v.c).every((hex) => /^#[0-9a-f]{6}$/.test(hex))).toBe(true);
    }
  });

  it("has six palettes of twenty-two colours", () => {
    expect(SKY).toHaveLength(6);
    for (const p of SKY) expect(Object.keys(p)).toHaveLength(22);
  });

  /** Night is `sign` alone; it is what keeps the beam sweeping over a finished tower. */
  it("is night only at the door", () => {
    expect(STEPS.filter((s) => sceneValues(s).night)).toEqual(["sign"]);
    expect(STEPS.filter((s) => sceneValues(s).oBeam === 1)).toEqual(["sign"]);
  });

  /**
   * The moon sets and the sun rises, and both are asserted as whole
   * sequences — a single step's offset is the mutant a spot check misses.
   */
  it("sets the moon and raises the sun over the six skies", () => {
    const byT = [0, 1, 2, 3, 4, 5].map((t) => STEPS.find((s) => sceneValues(s).t === t)!);
    expect(byT.map((s) => sceneValues(s).moonAt)).toEqual([
      "translateY(0px)",
      "translateY(20px)",
      "translateY(60px)",
      "translateY(110px)",
      "translateY(150px)",
      "translateY(170px)",
    ]);
    expect(byT.map((s) => sceneValues(s).sunAt)).toEqual([
      "translateY(190px)",
      "translateY(170px)",
      "translateY(150px)",
      "translateY(120px)",
      "translateY(74px)",
      "translateY(0px)",
    ]);
    expect(byT.map((s) => sceneValues(s).oCloud)).toEqual([0, 0, 0.12, 0.4, 0.75, 1]);
  });
});

describe("what is not built yet", () => {
  /**
   * The ghost outlines are the exact complement of the parts.
   *
   * Asserted as a relationship rather than as three more rows, because that
   * is the thing that is actually true: a ghost is drawn precisely where its
   * part is not. A mutant that shifts one of the six by a step breaks the
   * pairing on the step between them.
   */
  it("ghosts exactly what the tower is missing", () => {
    for (const step of STEPS) {
      const v = sceneValues(step);
      expect([v.gLegs, v.gBrace, v.gCabin]).toEqual([1 - v.oLegs, 1 - v.oBrace, 1 - v.oCabin]);
    }
  });

  /** Materials on the ground until the cabin goes up, and the hoist only while bracing. */
  it("clears the pile and runs the hoist at the right moments", () => {
    expect(STEPS.map((s) => sceneValues(s).oPile)).toEqual([0, 1, 1, 0, 0, 0, 0, 0]);
    expect(STEPS.filter((s) => sceneValues(s).oHoist === 1)).toEqual(["pay"]);
  });

  /**
   * The parts slide in from where they came from, and are settled once
   * built. `none` is the settled state, so a part that still has a transform
   * is one that never arrived.
   */
  it("slides each part into place exactly when it is built", () => {
    for (const step of STEPS) {
      const v = sceneValues(step);
      expect(v.mLegs).toBe(v.oLegs ? "none" : "translateY(60px)");
      expect(v.mBrace).toBe(v.oBrace ? "none" : "translateY(-26px)");
      expect(v.mCabin).toBe(v.oCabin ? "none" : "translateY(-70px)");
      /* The roof rides with the cabin — same threshold, further to fall. */
      expect(v.mRoof).toBe(v.oCabin ? "none" : "translateY(-130px)");
    }
  });

  /** The windows light when somebody is up there, which is the same test as the person. */
  it("lights the windows with the person", () => {
    for (const step of STEPS) {
      const v = sceneValues(step);
      expect([v.glass, v.glass2]).toEqual(
        v.oPerson ? ["#ffd08f", "#f2b56c"] : ["#2c3a4a", "#223040"],
      );
    }
  });
});

describe("the step union", () => {
  /**
   * Nothing in the flow can reach a step the scene has no answer for.
   *
   * The longer of the two orders plus `landed` is every step that exists, so
   * a step added to the union without a row here fails — which is the same
   * property `Record<Step, …>` gives at compile time, asserted once at run
   * time so the table above cannot quietly fall behind the union.
   */
  it("covers every step both orders can reach", () => {
    expect(new Set(STEPS)).toEqual(new Set([...ORDER_OWN, "landed"]));
  });
});
