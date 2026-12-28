/**
 * What the tab bar actually offers, and what it deliberately does not.
 *
 * **A rule rather than a test, for the reason `home-start-wiring.test.ts`
 * gives.** `vitest.config.ts` stubs `react-native` out and collects `src/**`
 * only, so nothing under `app/` can be rendered and the tab bar cannot be
 * asked what it drew. `AGENTS.md` names this case: *a test checks what runs;
 * a rule checks what exists* — and the trigger list is a literal, so what
 * exists is readable.
 *
 * ## Why this file was written now
 *
 * The task tracker was taken out of view on every client. The owner asked for
 * it to stop being visible rather than to be removed:
 *
 * > I want to descope it without breaking backward compat and I just want
 * > this feature not to be visible so nobody uses it or minds about it
 * > because it's confusing.
 *
 * On the phone that is one deleted `<NativeTabs.Trigger>` — four lines, in a
 * file nothing checked. **A removal that small, in a list nothing reads back,
 * comes undone without anything failing**, which is this repository's named
 * recurring defect sitting one level up from code. The desk has
 * `nav-reachability.test.tsx` holding the same line for the rail and for the
 * Settings menu; the phone had nothing, so the trigger list is written down
 * here.
 *
 * It is the whole list rather than only the absence, because asserting *Tasks
 * is gone* alone passes against a tab bar with no triggers in it at all.
 */
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

const LAYOUT = readFileSync(new URL("../../app/(tabs)/_layout.tsx", import.meta.url), "utf8");

/** Every `name` a `<NativeTabs.Trigger>` is written with, in source order. */
const triggers = [...LAYOUT.matchAll(/<NativeTabs\.Trigger name="([\w-]+)">/g)].map((m) => m[1]);

/** And every label one of them draws, in the same order. */
const labels = [...LAYOUT.matchAll(/<NativeTabs\.Trigger\.Label>([^<]+)<\/NativeTabs\.Trigger\.Label>/g)].map(
  (m) => m[1],
);

describe("the tab bar", () => {
  /* The control. Both lists below are empty if the regexes stop matching — a
     rename of the component, a trigger built from a map — so the check would
     pass while reading no triggers at all. */
  it("found the triggers it is about", () => {
    expect(triggers.length, "no `<NativeTabs.Trigger name=…>` in the layout").toBeGreaterThan(0);
    expect(labels).toHaveLength(triggers.length);
  });

  /**
   * **Four, in the order they are drawn.**
   *
   * The order is the argument `_layout.tsx` makes: the Dashboard, then the
   * list it heads, then what was made, then the person — who is last because
   * a phone has no foot of a rail to put them at.
   */
  it("offers four destinations, named and in order", () => {
    expect(triggers).toEqual(["index", "workspaces", "artifacts", "you"]);
    expect(labels).toEqual(["Dashboard", "Workspaces", "Artifacts", "You"]);
  });

  /**
   * **Tasks is gone, by route and by label, and this is the half the count
   * cannot do.** Four triggers is four whether or not one of them is Tasks,
   * and a count that survived one row being swapped for another is already on
   * this repository's record.
   */
  it("offers no way to the task tracker", () => {
    expect(triggers).not.toContain("tasks");
    expect(labels).not.toContain("Tasks");
    /* The glyph too, as it is written on a trigger rather than anywhere in
       the file — the prose above the triggers names it, and that paragraph is
       the record of why it went. It was the only checklist in the bar, so a
       trigger put back under another name is still caught here. */
    expect(LAYOUT).not.toMatch(/Icon[^>]*(sf|md)="checklist"/);
  });

  /**
   * **And the screen is still in the tree**, because this is a removal of
   * doors rather than of code: nothing on the server moved, and a copy of
   * this app from before the change still draws the tab against the same
   * control plane. A deletion would make the assertions above pass by having
   * nothing left to find.
   */
  it("keeps the screen it no longer opens", () => {
    expect(readFileSync(new URL("../../app/(tabs)/tasks.tsx", import.meta.url), "utf8").length).toBeGreaterThan(0);
  });

  /**
   * **Five is the platform ceiling and four is what is drawn**, which is the
   * one thing this change hands the navigation work: there is a slot free.
   * Asserted so that a fifth arriving is a deliberate act with an argument
   * beside it, rather than the bar quietly reaching the limit again.
   */
  it("leaves one slot under the platform ceiling", () => {
    expect(triggers.length).toBeLessThan(5);
  });
});
