/**
 * `held = members + outstanding invitations`, and the two drawings that rest
 * on it.
 *
 * **Every test here is built so the two candidate behaviours disagree.** A
 * build that counted only members passes an assertion that four tiles are
 * drawn for four seats; it fails the ones below, which put an invitation and
 * a member on opposite sides of the same count.
 *
 * The server does this arithmetic too — `billing::seats::take` — and the two
 * have to agree, or the screen and the gate disagree about the last seat.
 * This is the client's half.
 */
import { describe, expect, it } from "vitest";
import type { Invitation } from "~/api/generated/model/invitation";
import type { User } from "~/api/generated/model/user";
import { filled, free, grid, held, markOf, strip } from "./seats";

const member = (id: string, username: string): User =>
  ({ id, username, slug: username, orgId: "org_1", role: "member", mustChangePassword: false, disabled: false }) as User;

const invited = (id: string, email: string): Invitation =>
  ({ id, email, role: "member", orgId: "org_1", createdAt: "2026-12-06T12:00:00Z", expiresAt: "2026-12-20T12:00:00Z" }) as Invitation;

const ANA = member("u_ana", "Ana Moreau");
const KEVIN = member("u_kevin", "Kevin Piacentini");
const SAM = invited("i_sam", "sam@acme.com");

describe("a seat is held from the moment an invitation is sent", () => {
  /**
   * **The rule, and the test a build that counts only members fails.**
   *
   * Two members and one invitation in five seats is three held and two free.
   * Counting memberships alone reads two held and three free, which is a
   * screen telling somebody they have room they do not have.
   */
  it("counts an outstanding invitation as a seat taken", () => {
    expect(held([ANA, KEVIN], [SAM])).toBe(3);
    expect(free(5, held([ANA, KEVIN], [SAM]))).toBe(2);
    expect(
      free(5, held([ANA, KEVIN], [])),
      "the control: the same two members with no invitation out leave three",
    ).toBe(3);
  });

  /**
   * **An invitation gets a tile of its own**, not a footnote on somebody
   * else's seat, and the empty ones come after the held ones.
   */
  it("draws one tile per seat, invitations among them", () => {
    const tiles = grid([ANA, KEVIN], [SAM], 5);
    expect(tiles.map((t) => t.held)).toEqual(["member", "member", "invited", "free", "free"]);
    expect(tiles).toHaveLength(5);
  });

  /**
   * **Only when none is free**, and in the position a free tile would be in.
   * It is the one tile in the grid that spends money.
   */
  it("draws the add tile only when no seat is free", () => {
    expect(grid([ANA, KEVIN], [SAM], 3).map((t) => t.held)).toEqual([
      "member",
      "member",
      "invited",
      "add",
    ]);
    expect(
      grid([ANA, KEVIN], [SAM], 4).some((t) => t.held === "add"),
      "an add tile was drawn beside a free one, which is two ways to do one thing",
    ).toBe(false);
  });

  /**
   * **The reduce sheet draws no add tile**, because it is a screen for
   * giving seats back. A way to buy one from there would be a second way to
   * spend money with nothing on the other end of it.
   */
  it("draws no add tile in the sheet that gives seats back", () => {
    const tiles = grid([ANA, KEVIN], [SAM], 3, { withAdd: false });
    expect(tiles.map((t) => t.held)).toEqual(["member", "member", "invited"]);
  });

  /**
   * **Never negative.** An organisation can hold more than it pays for — a
   * seat count reduced at the provider, or a membership written before the
   * gate existed — and a negative count would draw a negative number of
   * tiles.
   */
  it("never reports a negative number of free seats", () => {
    expect(free(1, 4)).toBe(0);
    expect(grid([ANA, KEVIN], [SAM], 1).map((t) => t.held)).toEqual([
      "member",
      "member",
      "invited",
      "add",
    ]);
  });
});

describe("the strip, which is the grid at a sheet's size", () => {
  /**
   * **One mark per seat, in the order the pane's grid draws them**, with the
   * seat this sheet is about to fill solid among the dashed ones.
   */
  it("marks what is taken, what is being taken, and what is left after it", () => {
    const marks = strip([ANA, KEVIN], [SAM], 5, "");
    expect(marks.map((m) => m.held)).toEqual(["member", "member", "invited", "taking", "free"]);
  });

  /**
   * **The last free seat, and nothing announces it.**
   *
   * There is no dashed mark after the solid one, and that is the whole of
   * how the sheet says this is the last — which is also why somebody sending
   * two invitations in a row is not ambushed by the second.
   */
  it("leaves no empty mark after the solid one on the last free seat", () => {
    const marks = strip([ANA, KEVIN], [SAM], 4, "");
    expect(marks.filter((m) => m.held === "free")).toHaveLength(0);
    expect(marks.at(-1)?.held).toBe("taking");
    expect(
      strip([ANA, KEVIN], [SAM], 5, "").filter((m) => m.held === "free"),
      "the control: one seat further from the end leaves one dashed mark",
    ).toHaveLength(1);
  });

  /**
   * **The mark appended past the end is the seat the money row is buying.**
   */
  it("appends the taking mark past the end when no seat is free", () => {
    const marks = strip([ANA, KEVIN], [SAM], 3, "");
    expect(marks.map((m) => m.held)).toEqual(["member", "member", "invited", "taking"]);
  });

  /**
   * **The strip answers the field**, which is the closest a screen gets to
   * showing a consequence before it happens.
   */
  it("carries the initial of the address as it is typed", () => {
    const taking = (typed: string) =>
      strip([ANA], [], 3, typed).find((m) => m.held === "taking");
    expect(taking("")).toMatchObject({ mark: null });
    expect(taking("dara@acme.com")).toMatchObject({ mark: "D" });
    /* **Not `Avatar.monogram`**, which splits on every non-letter and would
       make this `DA`. An address has one name in it, before the `@`. */
    expect(markOf("dara@acme.com")).toBe("D");
    expect(markOf("  ")).toBe(null);
  });

  /**
   * **Only the taken marks fold.** The empty ones never do, because the
   * number of empty ones is the whole question the strip is answering.
   */
  it("folds the taken marks past twelve and never the empty ones", () => {
    const many = Array.from({ length: 47 }, (_, n) => member(`u_${n}`, `Person ${n}`));
    const marks = strip(many, [], 50, "");
    expect(marks.filter((m) => m.held === "fold")).toHaveLength(1);
    expect(marks.find((m) => m.held === "fold")).toMatchObject({ count: 37 });
    expect(
      marks.filter((m) => m.held === "free"),
      "two of fifty seats were free and the strip folded one of them away",
    ).toHaveLength(2);
  });

  /** Twelve is the edge, and at twelve nothing folds. */
  it("folds nothing at twelve", () => {
    const twelve = Array.from({ length: 12 }, (_, n) => member(`u_${n}`, `Person ${n}`));
    expect(strip(twelve, [], 20, "").some((m) => m.held === "fold")).toBe(false);
  });
});

describe("the accrual bar, which produces a length and never a figure", () => {
  it("is the ratio", () => {
    expect(filled(1240, 2000)).toBeCloseTo(62);
    expect(filled(0, 2000)).toBe(0);
  });

  /**
   * **The clamp is load-bearing.** Metering is asynchronous, so usage lands
   * after the threshold is crossed and before the provider has invoiced:
   * `$21.30` against `$20` is reachable and ordinary. The figure tells the
   * truth and the bar clamps, because a bar running past its own end would
   * be reporting a fault.
   */
  it("clamps past the threshold rather than overflowing", () => {
    expect(filled(2130, 2000)).toBe(100);
    expect(filled(200_000, 2000)).toBe(100);
  });

  /** A threshold of nought is not a division. */
  it("draws nothing against a threshold of nought", () => {
    expect(filled(1240, 0)).toBe(0);
  });

  /**
   * **No floor.** A bar given one would overstate a small amount, and on a
   * figure that is about to be charged the only safe direction to be wrong
   * in is downwards — so twelve cents against twenty dollars draws the two
   * pixels it is worth.
   */
  it("gives a small amount no minimum", () => {
    expect(filled(12, 2000)).toBeCloseTo(0.6);
  });
});
