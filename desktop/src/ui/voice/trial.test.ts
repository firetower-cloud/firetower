import { describe, expect, it } from "vitest";
import { foldEvents, nothingHeard, pieces, transcript, withoutCutoff } from "./engine";
import type { AsrEvent, Word } from "./asr.worker";

const w = (text: string, join = false): Word => ({ text, join });
const run = (events: AsrEvent[]) => transcript(foldEvents(nothingHeard, events));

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

describe("the words handed to the composer's run", () => {
  const heard = (frozen: string[], open: string[] = [], tail: string[] = []) => ({
    frozen: frozen.map((t) => w(t)),
    open: open.map((t) => w(t)),
    tail: tail.map((t) => w(t)),
  });

  it("settles what is final and leaves the rest live", () => {
    expect(pieces(heard(["Hello,", "world."], ["and"], ["then..."]))).toEqual({
      settled: "Hello, world.",
      live: "and then...",
    });
  });

  /* The library reports cumulative text. After the person edits inside the words,
     the run starts fresh, and the words already on screen must not come back when
     the next commit repeats them. Bait: the same four words reported again. */
  it("leaves out the words the person has already taken over", () => {
    const later = heard(["one", "two", "three", "four", "five"]);
    expect(pieces(later, 3)).toEqual({ settled: "four five", live: "" });
  });

  it("counts the skip into the open words when it runs past the final ones", () => {
    expect(pieces(heard(["one"], ["two", "three"], ["four"]), 2)).toEqual({ settled: "", live: "three four" });
  });

  it("is empty before anything is heard", () => {
    expect(pieces(nothingHeard)).toEqual({ settled: "", live: "" });
  });
});

describe("the mark for a word cut off", () => {
  const h = (frozen: string[], open: string[] = []) => ({
    frozen: frozen.map((t) => w(t)),
    open: open.map((t) => w(t)),
    tail: [] as Word[],
  });

  it("is taken off the last word when dictation stops", () => {
    expect(transcript(withoutCutoff(h(["turning", "away..."])))).toBe("turning away");
  });

  it("is taken off the open words when those are last", () => {
    expect(transcript(withoutCutoff(h(["Well,"], ["I", "think..."])))).toBe("Well, I think");
  });

  it("drops a word that was nothing but the mark", () => {
    expect(transcript(withoutCutoff(h(["done."], ["..."])))).toBe("done.");
  });

  /* Bait for a version that strips every `...`: one the speaker said, in the
     middle, which is theirs. Only the very last word is the library's mark. */
  it("leaves a mark in the middle of what was said", () => {
    expect(transcript(withoutCutoff(h(["so...", "anyway", "right"])))).toBe("so... anyway right");
  });
});
