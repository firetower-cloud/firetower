/**
 * Both boxes can be put away, and both put away on the same rule.
 *
 * `controls.test.ts` asks whether `putsAway` answers correctly. This asks the
 * other half, which is the half the defect actually was: the rule was spelled
 * out inside `Composer` and the home's `StartBox` had no gesture at all — no
 * `Gesture`, no `blur`, no `Keyboard.dismiss`. The system tab bar is under
 * the keyboard, so the only way back to the rest of the app was a tap on a
 * patch of page that advertises nothing, and somebody who reached for the
 * drag instead found a screen they could not leave.
 *
 * **A rule rather than a test, because no test can enter this region.**
 * `vitest.config.ts` stubs `react-native` out, so there is no renderer to
 * hand a pan gesture to and no way to ask whether a finger would be heard.
 * `AGENTS.md` names this case: *a test checks what runs; a rule checks what
 * exists* — and a correct threshold wired to nothing is precisely the shape
 * of the thing that shipped.
 *
 * It is also the guard against the two drifting apart again. Nothing else in
 * the suite would notice `Composer` growing a second set of numbers.
 */
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

const read = (name: string) => readFileSync(new URL(name, import.meta.url), "utf8");

const boxes = {
  "the home's StartBox": read("./StartBox.tsx"),
  "the workspace Composer": read("./Composer.tsx"),
};

/** The `Gesture.Pan()` chain, as written, from `Gesture.Pan` to `runOnJS`. */
const pan = (source: string) => source.match(/Gesture\.Pan\(\)[\s\S]*?\.runOnJS\(true\)/)?.[0];

describe.each(Object.entries(boxes))("%s", (_name, source) => {
  /* The control. Everything below is about the contents of one chain, and a
     box that lost its pan entirely would make each `toContain` vacuous
     against `undefined` rather than red — which is the state this rule was
     written to catch. */
  it("has a downward drag to be put away by", () => {
    expect(pan(source), "no `Gesture.Pan()` chain in this box").toBeTruthy();
    expect(source).toContain("<GestureDetector gesture={drag}>");
  });

  it("decides on the shared rule rather than on numbers of its own", () => {
    expect(pan(source)).toContain("putsAway(e)");
    expect(source).toMatch(/import \{[^}]*\bputsAway\b[^}]*\} from "~\/ui\/controls"/);
    /* And keeps no copy beside it. `translationY > 28 || velocityY > 500`
       spelled out in `Composer` and in no other file is the state this all
       started in: the home box had nothing to read, and nothing to be
       measured against either. `Sheet` and `Picker` compare a drag too —
       their rule is a sheet's, a different object with different numbers —
       so this is asked of the two boxes and not of the directory. */
    expect(source).not.toMatch(/translationY\s*[<>]/);
  });

  it("waits for the shared slop before the drag is the box's", () => {
    // Both offsets, because `failOffsetY` is the half that gives an upward
    // reach back to the field, and a box that kept only `activeOffsetY` would
    // steal it.
    expect(pan(source)).toContain(".activeOffsetY(STOW_SLOP)");
    expect(pan(source)).toContain(".failOffsetY(-STOW_SLOP)");
  });

  it("can outrank the field's own scrolling, which is the whole of it working", () => {
    /* A `multiline` `TextInput` is a scroll view, and its own pan claims a
       downward drag about fourteen points in. Without a relation saying who
       wins, the gesture compiles, type-checks, and is cancelled before it
       ever activates — which is exactly what the first cut of this fix did,
       and what the workspace composer did for any draft past six lines.
       Nothing else in the suite can see that, because there is no renderer
       to drag. */
    expect(source).toContain("const scrolling = useMemo(() => Gesture.Native(), []);");
    expect(source).toContain("<GestureDetector gesture={scrolling}>");
    expect(source).toContain("pan.blocksExternalGesture(scrolling)");
  });

  it("outranks it only at the top of the draft, and asks the shared rule", () => {
    /* The relation is conditional, and the condition is `dragBelongsToBox`'s
       to decide — not a comparison written out here, which is how the first
       version of the *other* rule came to exist in one file and no other.
       Always-on is the thing this replaced: it put the box away under
       somebody pulling down to re-read the top of a long draft. */
    expect(source).toContain("dragWins ? pan.blocksExternalGesture(scrolling) : pan");
    expect(source).toContain("setDragWins(dragBelongsToBox({ offsetY: e.nativeEvent.contentOffset.y }))");
    expect(source).toMatch(/import \{[^}]*\bdragBelongsToBox\b[^}]*\} from "~\/ui\/controls"/);
    /* And the field reports it. Without `onScroll` the condition is frozen
       at its initial `true` and the rule is decoration — green, and doing
       nothing, which is the shape `AGENTS.md` names. */
    expect(source).toMatch(/onScroll=\{\(e\) =>/);
  });

  it("takes the keyboard down, which is the whole of being put away", () => {
    // The tab bar is behind the keyboard. A box that blurred its field and
    // left the keys up would look dismissed and still be a trap.
    expect(source).toContain("Keyboard.dismiss()");
    expect(source).toContain("field.current?.blur()");
  });

  it("says so with the same haptic", () => {
    expect(pan(source)).toContain("Haptics.selectionAsync()");
  });
});
