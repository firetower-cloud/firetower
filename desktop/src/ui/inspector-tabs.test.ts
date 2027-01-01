import { describe, expect, test } from "vitest";
import { shownTab, tabsFor, type TabId } from "./Inspector";

const ids = () => tabsFor().map((t) => t.id);

describe("which tabs a workspace has", () => {
  /* Overview leads every workspace — it always has the plan, the branch and
     the links to show, and a team once there is one. */
  test("two, Overview first", () => {
    expect(ids()).toEqual(["overview", "files"]);
  });

  /**
   * **Stated as the absence as well, because the list above is the thing
   * somebody putting a tab back would edit.**
   *
   * Two tabs were removed on the owner's instruction, on two branches that
   * landed together. The list says what is there; this says that the two
   * missing ones are missing on purpose, which is the half a reinstated tab
   * has to argue with rather than quietly satisfy.
   */
  test("and neither Diff nor Ship", () => {
    expect(ids()).not.toContain("diff");
    expect(ids()).not.toContain("ship");
  });

  /**
   * **Both of this function's arguments have gone, and so have their
   * cases.**
   *
   * `hasRepo` was Diff's: of no checkouts the diff is empty by construction,
   * so on a bare agent it was a panel that could only ever say nothing.
   * `mayAct` was Ship's: a commit goes out under the session owner's git
   * identity, so the tab was the owner's and not the workspace's. Each tab
   * took its gate with it, and neither Overview nor Files has ever been
   * gated on anything.
   *
   * That is not two checks quietly dropped. Putting a gate back means giving
   * `tabsFor` an argument again, which is a type error here at `ids` and at
   * the one caller in `Inspector` — so the gate cannot come back without
   * this file being opened.
   */
  test("and nothing it is gated on, because nothing gates it", () => {
    expect(tabsFor()).toHaveLength(2);
  });
});

describe("the tab actually drawn", () => {
  test("is the remembered one when it is still there", () => {
    expect(shownTab(tabsFor(), "files")).toBe("files");
    expect(shownTab(tabsFor(), "overview")).toBe("overview");
  });

  /**
   * **A tab the build no longer has at all, which is what both removed ones
   * now are.**
   *
   * `TabId` is read off `TABS`, so a removed tab stops being spellable the
   * moment it leaves that array and the cast is how this asks the question
   * anyway. It is not hypothetical: whatever a workspace was last showing is
   * carried as a value until it is matched, and the answer has to be a tab
   * that is drawn rather than an empty panel under a strip that does not
   * list it. With no gated tabs left this is the *only* way the fallback can
   * be reached, which is why it is the case that has to stay.
   */
  test("falls back to Overview when the remembered tab is gone", () => {
    expect(shownTab(tabsFor(), "diff" as TabId)).toBe("overview");
    expect(shownTab(tabsFor(), "ship" as TabId)).toBe("overview");
  });

  test("and an unknown tab is survivable", () => {
    expect(shownTab(tabsFor(), "nonsense" as TabId)).toBe("overview");
  });
});
