import { describe, expect, it } from "vitest";
import { foldEvents, transcript } from "./useTrial";
import type { AsrEvent, Word } from "./asr.worker";

const w = (text: string, join = false): Word => ({ text, join });
const empty = { frozen: [] as Word[], open: [] as Word[], tail: [] as Word[] };
const run = (events: AsrEvent[]) => transcript(foldEvents(empty, events));

describe("what the library's events add up to", () => {
  it("writes committed words, then the words still open, then the tail", () => {
    expect(
      run([
        { type: "commit", words: [w("Hello,"), w("world.")] },
        { type: "partial", open: [w("and")], tail: [w("then...")] },
      ]),
    ).toBe("Hello, world. and then...");
  });

  it("replaces the previous partial rather than appending to it", () => {
    expect(
      run([
        { type: "partial", open: [w("wel")], tail: [] },
        { type: "partial", open: [w("well")], tail: [] },
      ]),
    ).toBe("well");
  });

  /* The bug this file exists for: `eou` has no `open` or `tail`, and was read
     as a partial, so the transcript became `undefined.map` on the next render.
     Bait: an eou *between* two partials, which the broken build turned into an
     empty transcript and then a crash. */
  it("ignores an end-of-turn event instead of reading it as words", () => {
    expect(
      run([
        { type: "partial", open: [w("Done")], tail: [] },
        { type: "eou", at: 3.1, p: 0.93 },
      ]),
    ).toBe("Done");
  });

  it("does not crash on a commit or partial that omits its lists", () => {
    const odd = [{ type: "commit" }, { type: "partial" }] as unknown as AsrEvent[];
    expect(run(odd)).toBe("");
  });

  it("a replace at finish swaps everything committed", () => {
    expect(
      run([
        { type: "commit", words: [w("old")] },
        { type: "replace", words: [w("New"), w("paragraph.")] },
      ]),
    ).toBe("New paragraph.");
  });

  it("joins syllables with no space where the library says so", () => {
    expect(run([{ type: "commit", words: [w("ក"), w("ខ", true)] }])).toBe("ក" + "ខ");
  });
});
