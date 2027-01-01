import { describe, expect, test } from "vitest";
import { shownTab, tabsFor, type TabId } from "./Inspector";

const ids = (hasRepo: boolean, mayAct: boolean) => tabsFor(hasRepo, mayAct).map((t) => t.id);

describe("which tabs a workspace has", () => {
  /* Overview leads every workspace — it always has the plan, the branch and
     the links to show, and a team once there is one. */
  test("an ordinary one has all three, Overview first", () => {
    expect(ids(true, true)).toEqual(["overview", "files", "ship"]);
  });

  /* **And no Diff, on a workspace that has every tab going.** Stated as the
     absence rather than left to the list above, because the list is the thing
     somebody restoring a tab would edit and this is the assertion that says
     the removal was the point. */
  test("and no Diff tab anywhere", () => {
    for (const hasRepo of [true, false]) {
      for (const mayAct of [true, false]) {
        expect(ids(hasRepo, mayAct)).not.toContain("diff");
      }
    }
  });

  /* The server refuses the commit with nothing checked out, so Ship drops
     away — but Overview and Files stay. */
  test("a bare agent keeps Overview and Files", () => {
    expect(ids(false, true)).toEqual(["overview", "files"]);
  });

  test("Commit still needs maySpeak, repository or not", () => {
    expect(ids(true, false)).toEqual(["overview", "files"]);
    expect(ids(false, false)).toEqual(["overview", "files"]);
  });
});

describe("the tab actually drawn", () => {
  test("is the remembered one when it is still there", () => {
    expect(shownTab(tabsFor(true, true), "ship")).toBe("ship");
    expect(shownTab(tabsFor(false, true), "files")).toBe("files");
  });

  /* Remembered Commit from the last workspace, opened on a bare one. Without
     the fallback this draws a tab strip without Ship and an empty panel under
     it — so it lands on the first tab, which is Overview. */
  test("falls back to Overview when the remembered tab is gone", () => {
    expect(shownTab(tabsFor(false, true), "ship")).toBe("overview");
    expect(shownTab(tabsFor(true, false), "ship")).toBe("overview");
  });

  /**
   * **And `"diff"` is now one of those**, which is the case the Diff tab's
   * removal created rather than one it deleted.
   *
   * The remembered tab lives in `Workbench`'s own state and not in storage,
   * so nobody is carrying a stale `"diff"` across a deploy — but it is the
   * same shape as a tab that is gated off, and it is the one a restored Diff
   * tab would reach for. The cast is the test: `TabId` no longer admits the
   * string, and passing it anyway is exactly what a caller out of step with
   * `TABS` does.
   */
  test("and a tab that no longer exists at all lands on Overview", () => {
    expect(shownTab(tabsFor(true, true), "diff" as TabId)).toBe("overview");
    expect(shownTab(tabsFor(false, true), "diff" as TabId)).toBe("overview");
  });

  test("and an unknown tab is survivable", () => {
    expect(shownTab(tabsFor(false, true), "nonsense" as TabId)).toBe("overview");
  });
});
