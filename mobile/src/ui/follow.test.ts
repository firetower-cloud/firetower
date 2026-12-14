/**
 * When the way back is offered, and when offering it would be noise.
 *
 * Every case here is written against a mistake somebody could actually make in
 * `follow.ts`, and each one is checked to redden a different mutation — a pair
 * of assertions no single change can tell apart is one assertion written
 * twice. The mutation each case is for is named in the test, because a guard
 * whose red is unexplained is a guard the next person deletes.
 */
import { describe, expect, it } from "vitest";
import { BACK, below, reachedEnd, STICK, wayBack, type Scroll } from "~/ui/follow";

/**
 * A 390×844 phone's transcript pane, measured off what the screen spends: the
 * status bar, the header, the changes strip, the composer and the home
 * indicator leave the conversation about 590 pt.
 */
const PANE = 590;

/** Somebody `d` points above the last line of a transcript `content` long. */
const up = (d: number, content = 4000): Scroll => ({
  offset: content - PANE - d,
  viewport: PANE,
  content,
});

describe("how far below the fold the rest of it runs", () => {
  it("is zero at the last line, where the pane and the offset make up the whole", () => {
    // Mutation: dropping `viewport` from the arithmetic. `content − offset` at
    // a genuine arrival is a whole pane — 590 — so the screen would believe
    // somebody standing on the last line was 590 pt from it, stop sticking,
    // and raise the pill over an end they are already looking at.
    expect(below(up(0))).toBe(0);
  });

  it("reads one point short as one point, with no band in it", () => {
    // A different mutation from the one above, which is the only reason this
    // is a second case: an epsilon anywhere in here — `d < 2 ? 0 : d`, a
    // `Math.floor`, a clamp that rounds a near-arrival down — leaves the line
    // above green and reddens this one. The band belongs to `reachedEnd`; the
    // distance is just the distance.
    expect(below(up(1))).toBe(1);
  });

  it("counts what is actually below the pane", () => {
    expect(below(up(300))).toBe(300);
    expect(below({ offset: 0, viewport: 590, content: 4000 })).toBe(3410);
  });

  it("is zero on a transcript shorter than its pane, rather than negative", () => {
    // Mutation: dropping `Math.max(0, …)`. Nothing below the fold has to read
    // as nothing below the fold; a negative distance is a number that will be
    // compared against a threshold one day and quietly mean the wrong thing.
    expect(below({ offset: 0, viewport: 590, content: 120 })).toBe(0);
    // And a rubber-banded overscroll on iOS, which reports an offset past the
    // end and is the other way the subtraction goes negative.
    expect(below({ offset: 3500, viewport: 590, content: 4000 })).toBe(0);
  });
});

describe("whether growth carries the pane along", () => {
  it("holds inside the band and lets go one point outside it", () => {
    // Mutation: moving STICK, or writing `<` for `<=`. The band is what makes
    // a transcript follow a working agent; both edges of it are a decision.
    expect(STICK).toBe(80);
    expect(reachedEnd(up(STICK))).toBe(true);
    expect(reachedEnd(up(STICK + 1))).toBe(false);
  });

  it("is true on a transcript with nothing below the fold", () => {
    expect(reachedEnd({ offset: 0, viewport: 590, content: 120 })).toBe(true);
  });
});

describe("whether the pill is drawn", () => {
  it("is not drawn while the end is still being followed, however much arrives", () => {
    // Mutation: dropping the `!following` clause and deciding on distance
    // alone. This is the case that would flash a pill over every turn the
    // agent writes: growth puts thousands of points below the fold for as long
    // as the scroller takes to catch up with it, and the person it is offered
    // to never left the end.
    expect(wayBack(true, up(3000))).toBe(false);
    expect(wayBack(true, up(240_000, 400_000))).toBe(false);
  });

  it("is not drawn for a trip two flicks would make", () => {
    // Mutation: `>` to `>=`, or lowering BACK. Nearer than this the last line
    // is a flick away and the pill is noise over the conversation.
    expect(BACK).toBe(240);
    expect(wayBack(false, up(BACK))).toBe(false);
    expect(wayBack(false, up(BACK + 1))).toBe(true);
  });

  it("is not drawn on a transcript shorter than its pane", () => {
    // Mutation: anything that lets a clamped-to-zero distance through. There
    // is nothing below the fold to go back to, so there is nothing to offer.
    expect(wayBack(false, { offset: 0, viewport: 590, content: 120 })).toBe(false);
    expect(wayBack(true, { offset: 0, viewport: 590, content: 120 })).toBe(false);
  });

  it("is drawn to somebody who scrolled up and stayed there", () => {
    expect(wayBack(false, up(1200))).toBe(true);
  });
});

/**
 * **The scene the pill was written for, which no scroll event reports.**
 *
 * Somebody flicks up a little way to re-read something — not far, so no pill,
 * which is the whole point of {@link BACK}. Then they stop touching the
 * screen, and the agent writes two thousand points of transcript. The three
 * numbers change without a finger moving, and the only thing that can see it
 * is the content size.
 *
 * A standing known-positive rather than a one-off: the screen wires
 * `onContentSizeChange` to this rule precisely so this case is reachable, and
 * a rule that stopped answering it would leave somebody exactly as stranded as
 * they were before any of this existed, while every scroll-driven case above
 * still passed.
 */
describe("growth, which is the second way the end gets away from somebody", () => {
  it("says nothing while the agent is quiet and they are only a little way up", () => {
    expect(wayBack(false, up(100))).toBe(false);
  });

  it("offers the way back once the agent has written past them", () => {
    const read = up(100);
    // The finger has not moved: same offset, same pane, a longer transcript.
    const grown: Scroll = { ...read, content: read.content + 2000 };
    expect(below(grown)).toBe(2100);
    expect(wayBack(false, grown)).toBe(true);
  });

  it("still says nothing when the growth happened to somebody at the end", () => {
    // They are being carried along by it, so there is nothing to go back to.
    const at = up(0);
    expect(wayBack(reachedEnd(at), { ...at, content: at.content + 2000 })).toBe(false);
  });
});

/**
 * **The one relationship between the two constants, asserted as a relationship
 * rather than as the two numbers.**
 *
 * A pill offered from inside the stick band would be offering a trip that the
 * next line of agent output makes for you — and it would appear and vanish as
 * it did, which is the shape of a control nobody trusts. Written as a sweep
 * over distances so it stays true if either number moves for a good reason and
 * goes red the moment they cross, which is what pinning `240 > 80` on its own
 * would not do for the case that matters.
 */
describe("the pill is never offered from inside the band that would undo it", () => {
  it("has no distance at which the pane sticks and the pill is drawn", () => {
    let stuck = 0;
    for (let d = 0; d <= 1200; d++) {
      const s = up(d);
      if (!reachedEnd(s)) continue;
      stuck++;
      expect(wayBack(false, s)).toBe(false);
    }
    // **The sweep has to say it entered the band it claims to cover.** Without
    // this it is green on a `reachedEnd` that never fires — the assertion is
    // inside the condition, so nothing runs and nothing fails. That is a guard
    // sharing a premise with the thing it guards, which is `AGENTS.md`'s own
    // standing example, and QA defeated the earlier version exactly there: it
    // stayed green while its neighbours went red.
    //
    // `STICK + 1` and not `> 0`: the band is every distance from 0 to `STICK`
    // inclusive, so the count is the shape of the band and not merely proof
    // that the loop body ran once.
    expect(stuck).toBe(STICK + 1);
  });

  it("leaves a quiet stretch in between, where you are detached and told nothing", () => {
    const quiet = [...Array(BACK - STICK).keys()].map((i) => up(STICK + 1 + i));
    expect(quiet.length).toBeGreaterThan(0);
    for (const s of quiet) {
      expect(reachedEnd(s)).toBe(false);
      expect(wayBack(false, s)).toBe(false);
    }
  });
});
