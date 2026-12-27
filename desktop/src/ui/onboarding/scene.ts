/**
 * Everything the tower scene draws, as a pure function of one step name.
 *
 * No React, no state, no clock. The scene is 223 plain shapes and every one
 * of them reads a value from here, so this module is the whole of the
 * animation's logic and `Scene.tsx` is the whole of its markup. That split
 * is what makes the table in `scene.test.ts` possible: a part arriving one
 * step late is a row of a table rather than a pixel nobody looked at.
 *
 * ## It is the prototype's, transplanted rather than reinterpreted
 *
 * The values below are copied from `.firetower/scratch/onboarding-prototype-source.jsx`
 * and the six palettes from the same file, unchanged. Two repairs were made
 * on the way in and they are the only differences:
 *
 * 1. The extractor de-camelCased `viewBox` and `preserveAspectRatio` into
 *    `sc-camel-view-box` and `sc-camel-preserve-aspect-ratio`. Restored in
 *    `Scene.tsx`, where without them the scene has no coordinate system and
 *    draws at 800×860 device pixels in the corner.
 *
 * 2. **The palette lookup had a hole, and it is the one line here that is
 *    not verbatim.** The prototype reads the palette through
 *    `{0:0, 1:1, 2:2, 3:3, 4:4, 6:5}[done]` — a numeric map with no key for
 *    `5`. No step produces `done: 5` today, so it is correct today and
 *    silently fatal tomorrow: a ninth step with `done: 5` yields
 *    `undefined`, and `SKY[undefined]` is a crash on the first paint of the
 *    onboarding. [`PALETTE_AT`] is a `Record<Step, PaletteIndex>` instead, so
 *    a new step does not compile until it has said which sky it is under.
 *    It costs nothing and it removes the gap rather than documenting it.
 *
 * ## Read [`DONE`] before building anything from it
 *
 * `done` is **how much tower is built**, not how far through the flow
 * somebody is, and the two run opposite ways at the start. `sign` is
 * `done: 6` — the finished tower, lit, against the deepest night, with the
 * beam sweeping — and `task` is `done: 0`, bare ground. The tower collapses
 * the moment you sign in and builds back up as you answer. An implementer
 * who reads *legs at 1* as *legs at step 1 of the flow* builds it backwards:
 * legs arrive at `where`, bracing at `pay`, the cabin at
 * `computer`/`agent`, the person and stairs at `code`, the lamp at `ready`.
 */
import type { Step } from "~/ui/onboarding/steps";

/** One sky. Twenty-two colours, every one of them read by name from the SVG. */
export type Palette = {
  sky: string;
  h1: string;
  h2: string;
  h3: string;
  sun: string;
  far: string;
  farL: string;
  mid: string;
  midL: string;
  hill: string;
  trees: string;
  lake: string;
  shine: string;
  shore: string;
  ground: string;
  rim: string;
  fore: string;
  wl: string;
  wm: string;
  wd: string;
  rl: string;
  rd: string;
};

/**
 * Night to day in six steps, verbatim from the prototype.
 *
 * **Not theme tokens, and that is on purpose.** These are a picture of a sky
 * at six times of night, not surfaces of the application — `--color-panel`
 * has no opinion about what colour a lake is at dawn. The chrome around the
 * scene uses tokens and follows the theme; the scene is a painting and does
 * not.
 */
export const SKY: readonly Palette[] = [
  {
    sky: "#101a2c",
    h1: "#142137",
    h2: "#1a2a43",
    h3: "#21344f",
    sun: "#f4ead2",
    far: "#263a56",
    farL: "#3a5070",
    mid: "#1d2e47",
    midL: "#263a57",
    hill: "#172539",
    trees: "#111d2e",
    lake: "#22364f",
    shine: "#4b6382",
    shore: "#0e1827",
    ground: "#131f2f",
    rim: "#22334a",
    fore: "#0a111c",
    wl: "#8a6a50",
    wm: "#6b513f",
    wd: "#463730",
    rl: "#7b5445",
    rd: "#54392f",
  },
  {
    sky: "#1d2b48",
    h1: "#253555",
    h2: "#344264",
    h3: "#4b5173",
    sun: "#f6e2c4",
    far: "#37496c",
    farL: "#586688",
    mid: "#2a3b5a",
    midL: "#374a6b",
    hill: "#20304c",
    trees: "#17243b",
    lake: "#364869",
    shine: "#737c9a",
    shore: "#131e32",
    ground: "#19263a",
    rim: "#30405b",
    fore: "#0d1625",
    wl: "#926f53",
    wm: "#715541",
    wd: "#493932",
    rl: "#845747",
    rd: "#5a3c32",
  },
  {
    sky: "#25365a",
    h1: "#30426a",
    h2: "#44527c",
    h3: "#63658d",
    sun: "#f7d9b4",
    far: "#44557d",
    farL: "#6d779c",
    mid: "#344569",
    midL: "#44567c",
    hill: "#27385a",
    trees: "#1c2a45",
    lake: "#43557d",
    shine: "#8f90ae",
    shore: "#17233a",
    ground: "#1d2b43",
    rim: "#3a4a68",
    fore: "#101a2c",
    wl: "#9a7355",
    wm: "#775843",
    wd: "#4c3a34",
    rl: "#8c5a49",
    rd: "#5f3e35",
  },
  {
    sky: "#466285",
    h1: "#667c95",
    h2: "#8e8f9a",
    h3: "#b59d97",
    sun: "#fbe5c4",
    far: "#677695",
    farL: "#a093a0",
    mid: "#4c5f7e",
    midL: "#70778e",
    hill: "#384f6b",
    trees: "#273b54",
    lake: "#7c8ca1",
    shine: "#c7b3ae",
    shore: "#203146",
    ground: "#2a3c50",
    rim: "#646976",
    fore: "#162435",
    wl: "#aa7c5b",
    wm: "#815d46",
    wd: "#513d36",
    rl: "#9a5e4b",
    rd: "#674137",
  },
  {
    sky: "#5b7ea3",
    h1: "#86a0b5",
    h2: "#b9b7b3",
    h3: "#e8c3a0",
    sun: "#fff0d2",
    far: "#7f8fa9",
    farL: "#c4a9a4",
    mid: "#5d7390",
    midL: "#8d8f9e",
    hill: "#44607a",
    trees: "#2f4860",
    lake: "#9fb0bd",
    shine: "#f0cfae",
    shore: "#263c50",
    ground: "#33495a",
    rim: "#7f7f82",
    fore: "#1b2c3c",
    wl: "#b98560",
    wm: "#8b6148",
    wd: "#563f38",
    rl: "#a7624c",
    rd: "#6f4339",
  },
  {
    sky: "#f0a873",
    h1: "#f5bb82",
    h2: "#f9cf98",
    h3: "#fce2b3",
    sun: "#fffaea",
    far: "#b98a8b",
    farL: "#f3b993",
    mid: "#8a6f7f",
    midL: "#c38f86",
    hill: "#5f5b70",
    trees: "#40485b",
    lake: "#e7ad8b",
    shine: "#fff0cf",
    shore: "#2f3b4b",
    ground: "#3f4a50",
    rim: "#b98a68",
    fore: "#1e2a36",
    wl: "#cf8f60",
    wm: "#96623f",
    wd: "#57392f",
    rl: "#b85f43",
    rd: "#743f33",
  },
];

/**
 * How much tower is built at each step.
 *
 * `sign` and `ready` are both 6 — finished — and everything between is the
 * build. `computer` and `agent` share 3 because they are the same moment in
 * the story: the cabin is up and nobody is in it yet.
 *
 * A `Record<Step, …>` rather than an object literal, so adding a step to the
 * union is a type error here until it has an answer.
 */
const DONE: Record<Step, number> = {
  sign: 6,
  task: 0,
  where: 1,
  pay: 2,
  computer: 3,
  agent: 3,
  code: 4,
  ready: 6,
  landed: 6,
};

/** An index into [`SKY`], and the type is the point — see the header. */
type PaletteIndex = 0 | 1 | 2 | 3 | 4 | 5;

/**
 * Which sky each step is under.
 *
 * The prototype derives this from `done` through a numeric map with no key
 * for `5`; this is the same answer written as a total function. The values
 * are unchanged: `sign` is 0 because it is night whatever the tower is
 * doing, `ready` is 5 because `done: 6` mapped to 5, and the rest follow
 * `done`.
 */
const PALETTE_AT: Record<Step, PaletteIndex> = {
  sign: 0,
  task: 0,
  where: 1,
  pay: 2,
  computer: 3,
  agent: 3,
  code: 4,
  ready: 5,
  landed: 5,
};

/** The prototype's `show()`: an opacity of 1 or 0, never a boolean. */
const show = (on: boolean): number => (on ? 1 : 0);

/** Every value the SVG interpolates, for one step. */
export type SceneValues = {
  /** The palette, read as `c.sky`, `c.h1` and so on throughout the SVG. */
  c: Palette;
  /** How much tower is built, 0 to 6. Exposed because the tests assert it. */
  done: number;
  /** Which sky, 0 to 5. Exposed for the same reason. */
  t: PaletteIndex;
  /** Night is `sign` alone, and it is what keeps the beam sweeping. */
  night: boolean;
  oStars: number;
  oMoon: number;
  moonAt: string;
  sunAt: string;
  oCloud: number;
  oSun: number;
  oLegs: number;
  oBrace: number;
  oCabin: number;
  oPerson: number;
  oStairs: number;
  oLamp: number;
  oBeam: number;
  /** The ghost outlines: what is not built yet, drawn as a dashed hint. */
  gLegs: number;
  gBrace: number;
  gCabin: number;
  /** The pile of materials on the ground, gone once the cabin is up. */
  oPile: number;
  /** The hoist, up only while the bracing is going on. */
  oHoist: number;
  mLegs: string;
  mBrace: string;
  mCabin: string;
  mRoof: string;
  glass: string;
  glass2: string;
};

/**
 * The whole scene, for one step.
 *
 * Pure, cheap and called once per render. `Scene.tsx` memoises on the step
 * name, so typing in the `task` textarea does not touch 223 elements.
 */
export function sceneValues(step: Step): SceneValues {
  const done = DONE[step];
  const t = PALETTE_AT[step];
  const night = step === "sign";
  return {
    c: SKY[t],
    done,
    t,
    night,
    oStars: [1, 0.9, 0.7, 0.3, 0, 0][t],
    oMoon: [1, 1, 0.85, 0.5, 0, 0][t],
    moonAt: `translateY(${[0, 20, 60, 110, 150, 170][t]}px)`,
    sunAt: `translateY(${[190, 170, 150, 120, 74, 0][t]}px)`,
    oCloud: [0, 0, 0.12, 0.4, 0.75, 1][t],
    oSun: show(t > 3),
    oLegs: show(done >= 1),
    oBrace: show(done >= 2),
    oCabin: show(done >= 3),
    oPerson: show(done >= 4),
    oStairs: show(done >= 4),
    oLamp: show(done >= 6),
    oBeam: show(night),
    gLegs: show(done < 1),
    gBrace: show(done < 2),
    gCabin: show(done < 3),
    oPile: [1, 1, 1, 0, 0, 0, 0][done],
    oHoist: show(done === 2),
    mLegs: done >= 1 ? "none" : "translateY(60px)",
    mBrace: done >= 2 ? "none" : "translateY(-26px)",
    mCabin: done >= 3 ? "none" : "translateY(-70px)",
    mRoof: done >= 3 ? "none" : "translateY(-130px)",
    /* The cabin's windows: lit once somebody is up there. */
    glass: done >= 4 ? "#ffd08f" : "#2c3a4a",
    glass2: done >= 4 ? "#f2b56c" : "#223040",
  };
}
