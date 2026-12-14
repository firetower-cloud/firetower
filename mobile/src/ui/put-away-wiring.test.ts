/**
 * Both boxes can be put away, both put away on the same rule, and the parts
 * that make that true are *attached to the things they are about*.
 *
 * `controls.test.ts` asks whether `putsAway` and `dragBelongsToBox` answer
 * correctly. This asks the other half, which is the half the defect actually
 * was: the rule was spelled out inside `Composer` and the home's `StartBox`
 * had no gesture at all — no `Gesture`, no `blur`, no `Keyboard.dismiss`. The
 * system tab bar is under the keyboard, so the only way back to the rest of
 * the app was a tap on a patch of page that advertises nothing, and somebody
 * who reached for the drag instead found a screen they could not leave.
 *
 * **A rule rather than a test, because no test can enter this region.**
 * `vitest.config.ts` stubs `react-native` out, so there is no renderer to
 * hand a pan gesture to and no way to ask whether a finger would be heard.
 * `AGENTS.md` names this case: *a test checks what runs; a rule checks what
 * exists* — and a correct threshold wired to nothing is precisely the shape
 * of the thing that shipped.
 *
 * ## Why it reads structure and not strings
 *
 * The first version of this rule asked whether `<GestureDetector
 * gesture={scrolling}>` appeared in the file. A review defeated it in one
 * move: it left that string exactly where it was and changed what the
 * detector *contains* — the field came out, an inert `<View />` went in, and
 * the field was left as its sibling. Every asserted string was still present
 * and the whole suite stayed green over a tree holding the original defect,
 * because a relation that no longer involves the field does not stop the
 * field eating the drag.
 *
 * So the question had to become *what encloses what*, and `encloses` below is
 * that question. `the rule still finds the defect it was written for` holds a
 * standing copy of that relocation, because a healthy tree and a broken
 * detector report the same nothing.
 */
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

const read = (name: string) => readFileSync(new URL(name, import.meta.url), "utf8");

const boxes = {
  "the home's StartBox": read("./StartBox.tsx"),
  "the workspace Composer": read("./Composer.tsx"),
};

/**
 * What `<GestureDetector gesture={name}>` has inside it, as written.
 *
 * Tags are counted rather than matched to the first `</GestureDetector>`,
 * because both boxes nest one detector inside the other — the drag is on the
 * card and the field's own scrolling is on the field within it — and stopping
 * at the first close would report the outer one as holding almost nothing.
 *
 * `undefined` for a detector that is absent or never closed, which the
 * control assertions below separate from a detector holding the wrong thing.
 */
function encloses(source: string, name: string): string | undefined {
  const open = new RegExp(`<GestureDetector\\s+gesture=\\{${name}\\}\\s*>`).exec(source);
  if (!open) return undefined;
  const from = open.index + open[0].length;
  const tags = /<GestureDetector\b|<\/GestureDetector>/g;
  tags.lastIndex = open.index;
  let depth = 0;
  for (let tag = tags.exec(source); tag; tag = tags.exec(source)) {
    depth += tag[0] === "</GestureDetector>" ? -1 : 1;
    if (depth === 0) return source.slice(from, tag.index);
  }
  return undefined;
}

/** The `Gesture.Pan()` chain, as written, from `Gesture.Pan` to `runOnJS`. */
const pan = (source: string) => source.match(/Gesture\.Pan\(\)[\s\S]*?\.runOnJS\(true\)/)?.[0];

/** The body of `const put = () => { … };`, as written. */
const put = (source: string) => source.match(/const put = \(\) => \{([\s\S]*?)\n {2}\};/)?.[1];

describe.each(Object.entries(boxes))("%s", (_name, source) => {
  /* The control. Everything below is about the contents of one chain, and a
     box that lost its pan entirely would make each `toContain` vacuous
     against `undefined` rather than red — which is the state this rule was
     written to catch. */
  it("has a downward drag to be put away by", () => {
    expect(pan(source), "no `Gesture.Pan()` chain in this box").toBeTruthy();
  });

  it("puts that drag on the box, around the field", () => {
    /* Not merely *present*: enclosing. A detector wrapped around something
       beside the field leaves the field hearing the drag first, which is the
       whole defect. */
    const held = encloses(source, "drag");
    expect(held, "no closed `<GestureDetector gesture={drag}>` in this box").toBeTruthy();
    expect(held, "the drag does not reach the field").toMatch(/<TextInput\b/);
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

  it("has something standing for the field's own scrolling", () => {
    /* A `multiline` `TextInput` is a scroll view, and its own pan claims a
       downward drag about fourteen points in. Without a relation saying who
       wins, the gesture compiles, type-checks, and is cancelled before it
       ever activates — which is exactly what the first cut of this fix did,
       and what the workspace composer did for any draft past six lines.
       Nothing else in the suite can see that, because there is no renderer
       to drag. */
    expect(source).toMatch(/const scrolling\s*=\s*useMemo\(\(\)\s*=>\s*Gesture\.Native\(\),\s*\[\]\)/);
  });

  it("names the field as the thing it outranks, and not a view beside it", () => {
    /* **The assertion a review defeated the first version of this rule on.**
       `scrolling` is a `Gesture.Native()`, which stands for whatever native
       gesture its detector encloses. Enclosing an inert `<View />` makes it
       stand for nothing, the pan outranks nothing, and the field goes back to
       eating the drag — with every string this file used to look for still
       sitting in place. */
    const held = encloses(source, "scrolling");
    expect(held, "no closed `<GestureDetector gesture={scrolling}>` in this box").toBeTruthy();
    expect(held, "the field's scrolling is not what `scrolling` stands for").toMatch(/<TextInput\b/);
  });

  it("outranks it only at the top of the draft, and asks the shared rule", () => {
    /* The relation is conditional, and the condition is `dragBelongsToBox`'s
       to decide — not a comparison written out here, which is how the first
       version of the *other* rule came to exist in one file and no other.
       Always-on is the thing this replaced: it put the box away under
       somebody pulling down to re-read the top of a long draft. */
    expect(source).toMatch(/dragWins\s*\?\s*pan\.blocksExternalGesture\(scrolling\)\s*:\s*pan/);
    expect(source).toMatch(/import \{[^}]*\bdragBelongsToBox\b[^}]*\} from "~\/ui\/controls"/);
    /* And the field itself reports where it is scrolled to. Asked of what the
       detector encloses, so a reporting `onScroll` left on some other element
       does not answer for it. Without this the condition is frozen at its
       initial `true` and the rule is decoration — green, and doing nothing,
       which is the shape `AGENTS.md` names. */
    expect(encloses(source, "scrolling")).toMatch(
      /onScroll=\{\(e\) =>\s*setDragWins\(\s*dragBelongsToBox\(\{\s*offsetY: e\.nativeEvent\.contentOffset\.y\s*\}\)\s*\)\}/,
    );
  });

  it("takes the keyboard down, which is the whole of being put away", () => {
    /* Asked of `put`'s own body rather than of the file, for the reason the
       detector is asked about structurally: `Keyboard.dismiss()` moved into
       some other handler is still a string in this file and is no longer a
       dismissal. The tab bar is behind the keyboard — a box that blurred its
       field and left the keys up would look dismissed and still be a trap. */
    const body = put(source);
    expect(body, "no `const put = () => { … };` in this box").toBeTruthy();
    expect(body).toContain("field.current?.blur()");
    expect(body).toContain("Keyboard.dismiss()");
  });

  it("says so with the same haptic", () => {
    expect(pan(source)).toContain("Haptics.selectionAsync()");
  });
});

describe("the rule still finds the defect it was written for", () => {
  /**
   * A healthy tree and a broken detector report the same nothing, so the
   * relocation that defeated the first version of this file is kept here and
   * run on every build. It is the only thing standing between `encloses` and
   * quietly going back to answering *is the string present*.
   */
  const wrapping = `
    <GestureDetector gesture={scrolling}>
      <TextInput testID="start-text" />
    </GestureDetector>`;

  /** The defeat, as performed: same gesture, same strings, different subject. */
  const beside = `
    <GestureDetector gesture={scrolling}>
      <View />
    </GestureDetector>
    <TextInput testID="start-text" />`;

  /** Both boxes nest the field's detector inside the drag's. */
  const nested = `
    <GestureDetector gesture={drag}>
      <View>
        <GestureDetector gesture={scrolling}>
          <TextInput testID="start-text" />
        </GestureDetector>
      </View>
    </GestureDetector>`;

  it("sees a detector that encloses the field", () => {
    expect(encloses(wrapping, "scrolling")).toMatch(/<TextInput\b/);
  });

  it("does not see one that encloses a view beside the field", () => {
    // The known-positive. If this ever passes, the rule above is decoration.
    expect(encloses(beside, "scrolling")).not.toMatch(/<TextInput\b/);
  });

  it("counts past a nested detector rather than stopping at the first close", () => {
    /* The outer detector holds the inner one *and* the field. Matching to the
       first `</GestureDetector>` would report it as holding only a `<View>`,
       which would fail the drag's assertion on a tree that is correct — and a
       guard that cries about the thing it exists to permit gets turned off. */
    expect(encloses(nested, "drag")).toMatch(/<TextInput\b/);
    expect(encloses(nested, "scrolling")).toMatch(/<TextInput\b/);
  });

  it("tells an absent detector from one holding the wrong thing", () => {
    /* `undefined` rather than an empty string, so the control assertions in
       each box can say which of the two went wrong. The second case is a
       detector that is opened and never closed. */
    expect(encloses(wrapping, "nothingNamedThis")).toBeUndefined();
    expect(encloses("<GestureDetector gesture={scrolling}>", "scrolling")).toBeUndefined();
  });
});
