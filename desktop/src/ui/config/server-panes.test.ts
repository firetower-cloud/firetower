/**
 * What `This Firetower` holds, and what an unfilled slot does.
 *
 * **The slot for Mail is the thing under test.** T1 is building that pane as a
 * standalone component with no routing of its own, so integration is naming it
 * in `Deployment.tsx` and flipping one boolean here. These assertions describe
 * the before state honestly — the slot exists, it is not navigable, and its
 * address lands somewhere real — so the diff that fills it is visibly a diff
 * that changes behaviour rather than one that quietly starts working.
 *
 * `organisation.test.ts` makes the same bet one level up and it paid: the
 * hosted branch of `panesFor` was written and tested against a mode nothing
 * produced, and switching it on was the one-function change the note promised.
 */
import { describe, expect, it } from "vitest";
import { FILLED, INSIDE, insideAt } from "./server-panes";

describe("the panes This Firetower holds", () => {
  it("names Deployment and Mail, in that order", () => {
    expect(INSIDE.map((p) => p.at)).toEqual(["", "mail"]);
    expect(INSIDE.map((p) => p.label)).toEqual(["Deployment", "Mail"]);
  });

  /** Every slot has a label to list it by, filled or not. */
  it("labels every slot", () => {
    for (const p of INSIDE) expect(p.label).toBeTruthy();
  });

  /**
   * **Both slots are filled, so the sub-nav draws.** `ServerIndex` returns
   * null below two, on the same argument `SettingsIndex` makes — an index of
   * one is a tab pointing at the page under it — so this is also the
   * assertion that the navigation exists at all.
   */
  it("lists both slots, so there is an index to draw", () => {
    expect(FILLED.map((p) => p.at)).toEqual(["", "mail"]);
    expect(FILLED.every((p) => p.filled)).toBe(true);
    expect(FILLED.length).toBeGreaterThanOrEqual(2);
  });

  /**
   * An address nobody recognises lands on a real screen rather than nothing,
   * which is the rule `paneAt` follows one level up. `mail` is now one of
   * them, so it resolves to itself.
   */
  it("resolves a filled slot and falls back for anything else", () => {
    expect(insideAt("mail")).toBe("mail");
    expect(insideAt("single-sign-on")).toBe("");
    expect(insideAt("nonsense")).toBe("");
    expect(insideAt(undefined)).toBe("");
    expect(insideAt(null)).toBe("");
    expect(insideAt("")).toBe("");
  });

  /**
   * **Single sign-on is not in here, and that is a decision rather than an
   * omission.** It moved to the Organisation panes beside `Sign-in` when the
   * broker was dropped: each customer registers their own Google client now,
   * so a hosted tenant has to be able to reach it — and they never see this
   * pane. Mail stays, because we still run the mail path in cloud.
   */
  it("does not hold Single sign-on, which is the organisation's", () => {
    expect(INSIDE.map((p) => p.at)).not.toContain("single-sign-on");
    expect(INSIDE.map((p) => p.label)).not.toContain("Single sign-on");
  });
});
