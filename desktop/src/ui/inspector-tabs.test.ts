import { describe, expect, test } from "vitest";
import { shownTab, tabsFor, type TabId } from "./Inspector";

const ids = (hasRepo: boolean) => tabsFor(hasRepo).map((t) => t.id);

describe("which tabs a workspace has", () => {
  /* Overview leads every workspace — it always has the plan, the branch and
     the links to show, and a team once there is one. */
  test("an ordinary one has all three, Overview first", () => {
    expect(ids(true)).toEqual(["overview", "diff", "files"]);
  });

  /* A diff of no checkouts is empty by construction, so it drops away — but
     Overview and Files stay. */
  test("a bare agent keeps Overview and Files", () => {
    expect(ids(false)).toEqual(["overview", "files"]);
  });

  /* **There was a third case here and it has gone with its subject.** Ship
     took `mayAct` as a second argument — a commit goes out under the session
     owner's git identity — and this asked both answers of it. Nothing left in
     the rail is gated on who is looking, so there is no permission to assert
     and `tabsFor` takes one argument. That is not a check quietly dropped:
     putting a gate back means giving this function an argument again, which
     is a type error at `ids` above and at the one caller in `Inspector`. */
});

describe("the tab actually drawn", () => {
  test("is the remembered one when it is still there", () => {
    expect(shownTab(tabsFor(true), "diff")).toBe("diff");
    expect(shownTab(tabsFor(false), "files")).toBe("files");
  });

  /* Remembered "Diff" from the last workspace, opened on a bare one. Without
     the fallback this draws a tab strip without Diff and an empty panel under
     it — so it lands on the first tab, which is Overview. */
  test("falls back to Overview when the remembered tab is gone", () => {
    expect(shownTab(tabsFor(false), "diff")).toBe("overview");
  });

  /**
   * **A tab the build no longer has at all, which is what "ship" now is.**
   *
   * `TabId` is read off `TABS`, so a removed tab stops being spellable the
   * moment it leaves that array and the cast is how this asks the question
   * anyway. It is not hypothetical: whatever a workspace was last showing is
   * held as a plain string until it is matched, and the answer has to be a
   * tab that is drawn rather than an empty panel under a strip that does not
   * list it.
   */
  test("and a tab that is not there at all is survivable", () => {
    expect(shownTab(tabsFor(true), "ship" as TabId)).toBe("overview");
    expect(shownTab(tabsFor(false), "nonsense" as TabId)).toBe("overview");
  });
});
