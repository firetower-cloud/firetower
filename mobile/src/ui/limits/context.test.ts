/**
 * What the context strip draws, and when it draws nothing.
 *
 * **The figure is a decision, not a division.** The desk computes it inline
 * inside `ContextStrip` and guards on `usage?.contextWindow` at the call
 * site, so the arithmetic and the choice not to draw sit in two places and
 * neither can be asserted without a DOM. There is no renderer in this
 * client's suite at all — `vitest.config.ts` stubs `react-native` — so the
 * same arrangement here would be a figure with nothing watching it. That is
 * why `contextFigure` exists and why this file is about it.
 *
 * The bands and the segments come over from the desk unchanged, so the cases
 * below are the desk's: 75 and 90 are `tone()`'s own numbers, which is what
 * makes "getting tight" read the same on the plan control beside it.
 */
import { describe, expect, it } from "vitest";
import type { Usage } from "~/api/generated/model";
import { contextFigure, contextTone, ticks } from "~/ui/limits/rules";

const usage = (over: Partial<Usage> = {}): Usage =>
  ({ inputTokens: 0, outputTokens: 0, ...over }) as Usage;

describe("whether there is a context window to draw at all", () => {
  /* Three different reasons for nothing, and all three have to be nothing
     rather than `0%`: a strip reading nought is a claim about a window
     somebody has measured. No turn has finished, or the agent reports no
     window, or it reported a window of nought. */
  it("draws nothing before a turn has reported one", () => {
    expect(contextFigure(undefined)).toBeNull();
    expect(contextFigure(null)).toBeNull();
    expect(contextFigure(usage())).toBeNull();
  });

  it("draws nothing for a window of nought rather than dividing by it", () => {
    expect(contextFigure(usage({ contextWindow: 0, contextUsed: 10 }))).toBeNull();
  });

  /* The start of a conversation: a window is known and nothing is in it. */
  it("counts an unreported used as nought, which is where a turn starts", () => {
    expect(contextFigure(usage({ contextWindow: 200_000 }))).toEqual({
      used: 0,
      window: 200_000,
      pct: 0,
    });
  });
});

describe("the figure", () => {
  it("is the share of the window, rounded", () => {
    expect(contextFigure(usage({ contextUsed: 126_000, contextWindow: 200_000 }))?.pct).toBe(63);
    /* 0.5 rounds up, which is `Math.round`'s own answer and the desk's. */
    expect(contextFigure(usage({ contextUsed: 1, contextWindow: 200 }))?.pct).toBe(1);
  });

  /* A provider that reports more used than the window it also reported would
     otherwise draw six segments out of five. */
  it("is clamped to the window at both ends", () => {
    expect(contextFigure(usage({ contextUsed: 300_000, contextWindow: 200_000 }))?.pct).toBe(100);
    expect(contextFigure(usage({ contextUsed: -5, contextWindow: 200_000 }))?.pct).toBe(0);
  });

  /* The counts are the reason to open the sheet, so they are what was
     reported and not what was drawn from them. */
  it("hands back the raw counts, not the percentage twice", () => {
    expect(contextFigure(usage({ contextUsed: 126_345, contextWindow: 200_000 }))).toEqual({
      used: 126_345,
      window: 200_000,
      pct: 63,
    });
  });
});

describe("how full it looks", () => {
  /* `tone()`'s two numbers, which is the whole point: the plan control beside
     this one turns amber at the same place. */
  it("turns amber at 75 and brick at 90, and not before", () => {
    expect(contextTone(74)).toBe("none");
    expect(contextTone(75)).toBe("amber");
    expect(contextTone(89)).toBe("amber");
    expect(contextTone(90)).toBe("brick");
  });

  it("fills five segments left to right, with a part-filled one at the edge", () => {
    expect(ticks(0)).toEqual(["", "", "", "", ""]);
    expect(ticks(1)).toEqual(["part", "", "", "", ""]);
    expect(ticks(20)).toEqual(["full", "", "", "", ""]);
    expect(ticks(63)).toEqual(["full", "full", "full", "part", ""]);
    expect(ticks(100)).toEqual(["full", "full", "full", "full", "full"]);
  });
});
