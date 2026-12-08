import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { fromInside, place } from "./Pop";

/**
 * The two things a portalled menu has to get right, both reported as the same
 * bug — "when I try to scroll it it stops".
 *
 * **Scrolling it must not close it.** The listener that closes on an ancestor
 * scroll has to capture at the window, because `scroll` does not bubble, and
 * capturing hears the menu's own list as well. Telling the two apart is the
 * whole fix, and the case that broke was the commonest gesture there is.
 *
 * **It must be entirely on screen.** The repository menu flipped above its
 * pill and ran off the top of the window, with nothing capping its height —
 * so the rows past the edge could not be reached at all. Flipping alone does
 * not fix that; the cap is what fixes it.
 */

const VIEW = { width: 1280, height: 900 };
/** The repository pill on the New page, roughly where the composer puts it. */
const PILL = { top: 420, bottom: 448, right: 700 };
/** A menu with more rows than its `max-h-80` shows. */
const TALL = { width: 340, height: 320 };

/** A card is inside the window, with its 8px margin, at the height it was given. */
function inside(spot: ReturnType<typeof place>, view = VIEW) {
  const top = spot.top ?? view.height - spot.bottom! - spot.room;
  return top >= 8 && top + spot.room <= view.height - 8;
}

describe("where the menu lands", () => {
  it("drops below the button, right-aligned to it, when there is room", () => {
    expect(place(PILL, TALL, VIEW)).toEqual({ left: 360, top: 452, room: 440 });
  });

  /**
   * **Left-aligned, for a trigger at the left of a toolbar.**
   *
   * Right-alignment is the default and is what a row menu at the right of a
   * list wants; dropping a 290px card leftwards from a control at the *left*
   * edge of the sheet puts it over the panel beside it, which reads as a menu
   * escaping the window it belongs to. Usage's scope picker is that trigger.
   */
  it("lines up with the trigger's left edge when asked to", () => {
    const at = { top: 420, bottom: 448, left: 360, right: 700 };
    expect(place(at, TALL, VIEW, false, "left").left).toBe(360);
    expect(place(at, TALL, VIEW).left).toBe(360); // the default is unchanged here
    expect(place(at, { width: 290, height: 320 }, VIEW, false, "left").left).toBe(360);
    expect(place(at, { width: 290, height: 320 }, VIEW).left).toBe(410);
  });

  /** And it is still held inside the window, so a trigger near the right edge
   *  brings the card back rather than letting it run off. */
  it("brings a left-aligned card back off the right edge", () => {
    const at = { top: 420, bottom: 448, left: 1200, right: 1260 };
    const spot = place(at, TALL, VIEW, false, "left");
    expect(spot.left).toBe(VIEW.width - TALL.width - 8);
    expect(spot.left + TALL.width).toBeLessThanOrEqual(VIEW.width - 8);
  });

  it("flips above when it does not fit below and above is roomier", () => {
    // 200px of window under the pill, 420 over it.
    const spot = place(PILL, TALL, { width: 1280, height: 648 });
    expect(spot.top).toBeUndefined();
    // Anchored by its bottom edge, four pixels clear of the pill's top.
    expect(spot.bottom).toBe(648 - 420 + 4);
    expect(spot.room).toBe(408);
  });

  it("keeps dropping downward while it fits, even with more room above", () => {
    // The pill low on a tall window: 330px below is still enough for 320.
    const low = { top: 540, bottom: 558, right: 700 };
    expect(place(low, TALL, VIEW).top).toBe(562);
  });

  it("caps its height to the room it has, rather than running off the top", () => {
    // The reported screenshot: a short window, the menu flipped, and seven
    // repositories where only four fit. Before the cap the card kept its full
    // height and its top edge went negative.
    const spot = place({ top: 260, bottom: 288, right: 700 }, TALL, { width: 1000, height: 420 });
    expect(spot.room).toBeLessThan(TALL.height);
    expect(inside(spot, { width: 1000, height: 420 })).toBe(true);
  });

  it("is on screen whichever way it goes, at every height the window can be", () => {
    for (let height = 320; height <= 1000; height += 20) {
      for (let top = 8; top + 28 <= height - 8; top += 20) {
        const spot = place({ top, bottom: top + 28, right: 700 }, TALL, { width: 1000, height });
        expect(inside(spot, { width: 1000, height })).toBe(true);
      }
    }
  });

  it("never leaves the left edge of the window, for a menu wider than its button", () => {
    expect(place({ top: 100, bottom: 128, right: 120 }, TALL, VIEW).left).toBe(8);
  });

  /**
   * **The run picker's model pane, at the window it was reported on.**
   *
   * Measured in Chrome, not guessed at: the trigger sits 358px down the Home
   * composer and the pane wants 387px, on an 800px window. The picker drew
   * its own card — `absolute bottom-full` with `max-h-[min(26rem,60vh)]` —
   * and that cap is 416, which is *larger than the card it was capping*, so
   * it never fired. The card went up from the trigger and rendered at
   * `top: -35`, with the rows past the edge unreachable and nothing for
   * `overflow-y-auto` to take away. Three fixes went into the constant
   * before anybody looked at where the card landed.
   *
   * `place` cannot produce that, because the room is measured rather than
   * assumed: on this window there is more below, so it drops; on a shorter
   * one it flips and is clamped to what is above. `scripts/pane.mjs` is the
   * same two windows in a browser.
   */
  it("keeps the 369-model pane on screen where a constant could not", () => {
    const trigger = { top: 358, bottom: 386, right: 954 };
    const card = { width: 288, height: 387 };
    const wide = place(trigger, card, { width: 1280, height: 800 });
    expect(wide.top).toBe(390);
    expect(wide.room).toBeGreaterThanOrEqual(card.height);
    expect(inside(wide, { width: 1280, height: 800 })).toBe(true);

    // The same trigger on a shorter window: above is roomier, so it flips —
    // and `room` is 346, which is what makes the list scroll rather than the
    // card run off the top.
    const short = place(trigger, card, { width: 1280, height: 700 });
    expect(short.top).toBeUndefined();
    expect(short.room).toBe(346);
    expect(inside(short, { width: 1280, height: 700 })).toBe(true);
  });
});

/**
 * **And that the pickers go through it.**
 *
 * The bug was not an arithmetic error in `place`; it was two screens that
 * never called it. `Pop` says in its own header that it is here because the
 * second screen to need it got it wrong in the same way as the first — and
 * then a third and a fourth were written anyway, in the one menu somebody
 * uses all day. The geometry above cannot protect a card that is positioned
 * by hand, so this reads the files.
 */
describe("the pickers do not position their own cards", () => {
  const files = {
    "RunPicker.tsx": readFileSync(new URL("./RunPicker.tsx", import.meta.url), "utf8"),
    "AgentPicker.tsx": readFileSync(new URL("./AgentPicker.tsx", import.meta.url), "utf8"),
  };

  for (const [name, source] of Object.entries(files)) {
    it(`${name} opens its menu through Pop`, () => {
      expect(source).toContain('from "~/ui/Pop"');
      expect(source).toContain("<Pop");
    });

    /* `bottom-full` anchors a card to a button with no idea what is above it,
       and a `vh` share in the same class list is the guess that went with it.
       Matched against a `className` rather than the file, because the note
       explaining the bug names both and should go on saying so. */
    it(`${name} anchors nothing to the window itself`, () => {
      expect(source).not.toMatch(/className=.*bottom-full/);
      expect(source).not.toMatch(/className=.*\dvh/);
    });
  }
});

describe("telling the menu's own scrolling from an ancestor's", () => {
  /** Enough of a node to be asked about: `nodeType` is what the guard reads. */
  const node = (nodeType = 1) => ({ nodeType }) as unknown as Node;
  const list = node();
  const elsewhere = node();
  const menu = { contains: (n: Node) => n === list } as unknown as Node;

  it("knows the list inside it, which must not close it", () => {
    expect(fromInside(list, menu)).toBe(true);
  });

  it("knows a scroller outside it, which must close it", () => {
    expect(fromInside(elsewhere, menu)).toBe(false);
  });

  it("treats the page scrolling as outside — the target is the document", () => {
    // A `Document` is a node (type 9) and an ancestor, so `contains` says no.
    expect(fromInside(node(9), menu)).toBe(false);
  });

  it("treats a target that is not a node as outside", () => {
    // The guard earns its keep here: `contains` would throw on either.
    expect(fromInside({} as EventTarget, menu)).toBe(false);
    expect(fromInside(null, menu)).toBe(false);
  });

  it("is outside when the menu has already gone", () => {
    expect(fromInside(list, null)).toBe(false);
  });
});
