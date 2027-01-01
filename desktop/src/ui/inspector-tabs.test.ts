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
   * **The fallback, which nothing in the product can currently reach.**
   *
   * Said plainly because the casts below are doing real work and would
   * otherwise look like a formality. `TabId` is read off `TABS`, and
   * `Workbench` only ever remembers a drawn tab's id — so with no gated tab
   * left there is no honest caller that can hand `shownTab` something it
   * will not find, and a cast is the only way in. These two assert the
   * guard's behaviour, not a path a person can walk today.
   *
   * They are kept because the guard is: a tab gated on something, or a
   * remembered tab that survives a reload, puts a real caller back on this
   * line, and both are ordinary next changes. `Inspector.tsx`'s note on
   * `shownTab` has the argument. If the guard is ever deleted, these go with
   * it — what must not happen is these being deleted while it stays, which
   * would leave it unexercised.
   */
  test("falls back to Overview when the remembered tab is gone", () => {
    expect(shownTab(tabsFor(), "diff" as TabId)).toBe("overview");
    expect(shownTab(tabsFor(), "ship" as TabId)).toBe("overview");
  });

  test("and an unknown tab is survivable", () => {
    expect(shownTab(tabsFor(), "nonsense" as TabId)).toBe("overview");
  });
});
