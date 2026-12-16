/**
 * Who holds a seat, and how many are left.
 *
 * **This is the whole of the arithmetic on this side.** `seats − held`, and
 * nothing else: every figure on the Billing pane and in both its sheets is
 * `preview.amountDueCents`, `preview.monthlyCents`, `accruedCents` or
 * `thresholdCents` as the server sent them, integer cents, formatted once by
 * `api/money`. A screen that worked out its own part-month would be a second
 * implementation of somebody else's billing rules, and it would be wrong
 * first in a leap year.
 *
 * ## A seat is held from the moment an invitation is sent
 *
 * `held = members + outstanding invitations`, which is the rule the whole
 * design rests on and the same arithmetic the server does in
 * `billing::seats::take`. The two have to agree, or the screen and the gate
 * disagree about the last seat — so this module exists to be the one place
 * the client says it, and `seats.test.ts` is where it is held.
 *
 * Four things follow and all four are drawn:
 *
 * * an invitation gets **a tile of its own**, not a footnote on somebody
 *   else's seat;
 * * **withdrawing frees it**, which is what makes holding one at send safe;
 * * the reduce sheet's floor is `held`, so a seat with an invitation out
 *   cannot be released any more than one with a person in it;
 * * **accepting an invitation is never refused** — the seat was spent when
 *   it was sent.
 */
import type { Invitation } from "~/api/generated/model/invitation";
import type { User } from "~/api/generated/model/user";

/** One seat, and what is in it. */
export type Seat =
  | { held: "member"; key: string; name: string }
  | { held: "invited"; key: string; email: string }
  /** Empty, and therefore the control that fills it. */
  | { held: "free"; key: string }
  /**
   * The one tile that spends money, in the position a free tile would be in
   * and **only when none is free**.
   */
  | { held: "add"; key: string };

/**
 * Everybody holding a seat, in the order the grid draws them: members, then
 * invitations.
 *
 * **Both halves, always.** A version of this that returned members alone
 * would let an organisation invite past what it pays for and move the
 * refusal onto whoever accepts, which is the failure the rule exists to
 * prevent.
 */
export function holders(users: User[], invitations: Invitation[]): Seat[] {
  return [
    ...users.map((u): Seat => ({ held: "member", key: u.id, name: u.username })),
    ...invitations.map((i): Seat => ({ held: "invited", key: i.id, email: i.email })),
  ];
}

/** How many seats are spoken for. */
export function held(users: User[], invitations: Invitation[]): number {
  return users.length + invitations.length;
}

/**
 * How many are left.
 *
 * **Never negative.** An organisation can hold more than it pays for — a
 * seat count reduced at the provider, or a membership written before the
 * gate existed — and a negative count would draw a negative number of tiles.
 * The honest answer there is *None available*, which is what nought reads as.
 */
export function free(seats: number, taken: number): number {
  return Math.max(0, seats - taken);
}

/**
 * The grid: one tile per seat, and an **Add a seat** tile when none is free.
 *
 * `cap` is what the reduce sheet's stepper is standing on, which is the seat
 * count everywhere else. The sheet draws no add tile — it is a screen for
 * giving seats back — so `withAdd` is false there.
 */
export function grid(
  users: User[],
  invitations: Invitation[],
  cap: number,
  { withAdd = true }: { withAdd?: boolean } = {},
): Seat[] {
  const taken = holders(users, invitations);
  const empty = free(cap, taken.length);
  const tiles: Seat[] = [
    ...taken,
    ...Array.from({ length: empty }, (_, n): Seat => ({ held: "free", key: `free-${n}` })),
  ];
  if (withAdd && empty === 0) tiles.push({ held: "add", key: "add" });
  return tiles;
}

/** One mark in the sheet's strip. */
export type Mark =
  | { held: "member"; key: string; mark: string }
  | { held: "invited"; key: string }
  /** The seat this sheet is about to fill. */
  | { held: "taking"; key: string; mark: string | null }
  /** What is left **after** this invitation goes. */
  | { held: "free"; key: string }
  /** Taken marks, collapsed. */
  | { held: "fold"; key: string; count: number };

/** Past this many seats the taken marks collapse. */
const FOLD_PAST = 12;

/** How many are left showing when they do. */
const FOLD_TO = 10;

/**
 * The seat grid at the size a sheet can carry.
 *
 * One mark per seat, in the order the pane's grid draws them, with the seat
 * this sheet is about to fill **solid** among the dashed ones. The count of
 * empty marks after it is how many are left — shown, never said.
 *
 * **Only the taken marks fold**, past twelve. The empty ones never do,
 * because the number of empty ones is the whole question the strip is
 * answering.
 *
 * **Zero empty marks after the solid one is the last-seat state** and
 * nothing else marks it. Where there is no empty seat at all the solid mark
 * is appended past the end, which is the seat the money row underneath is
 * buying.
 */
export function strip(
  users: User[],
  invitations: Invitation[],
  seats: number,
  typed: string,
): Mark[] {
  const taken = holders(users, invitations);
  const fold = taken.length > FOLD_PAST ? taken.length - FOLD_TO : 0;
  const marks: Mark[] = taken.slice(0, taken.length - fold).map((h, n) =>
    h.held === "member"
      ? { held: "member", key: h.key, mark: monogram(h.name) }
      : { held: "invited", key: h.key },
  );
  if (fold) marks.push({ held: "fold", key: "fold", count: fold });
  marks.push({ held: "taking", key: "taking", mark: markOf(typed) });
  /* What is left **after** this invitation goes, which is one fewer than is
     free now — and nought of them where the sheet is buying the seat. */
  const after = Math.max(0, free(seats, taken.length) - 1);
  for (let n = 0; n < after; n++) marks.push({ held: "free", key: `free-${n}` });
  return marks;
}

/**
 * The initial of an address, for the mark that fills as it is typed.
 *
 * **Not `Avatar.monogram`**, which splits on every non-letter and would give
 * `dara@acme.com` the initials `DA`. An address has one name in it and it is
 * before the `@`.
 *
 * Null while the field is empty, which is what draws a plus instead.
 */
export function markOf(address: string): string | null {
  const local = address.split("@")[0].replace(/[^\p{L}\p{N}]+/gu, "");
  return local ? local[0].toUpperCase() : null;
}

/** A member's face, as `Avatar` derives one. */
function monogram(name: string): string {
  const words = name.split(/[^\p{L}\p{N}]+/u).filter(Boolean);
  if (!words.length) return "?";
  return (words.length > 1 ? words[0][0] + words[1][0] : words[0][0]).toUpperCase();
}

/**
 * How full the accrual bar is, as a percentage.
 *
 * **The second piece of arithmetic on this side, and the last.** It produces
 * a length and never a figure: nothing on screen is derived from it, and the
 * money is `accruedCents` and `thresholdCents` as the server sent them.
 *
 * **The clamp is load-bearing.** Metering is asynchronous, so usage lands
 * after the threshold is crossed and before the provider has invoiced —
 * `$21.30` against `$20` is reachable and ordinary. The figure tells the
 * truth and the bar clamps, because a bar running past its own end would be
 * reporting a fault.
 */
export function filled(accruedCents: number, thresholdCents: number): number {
  if (thresholdCents <= 0) return 0;
  return Math.min(100, Math.max(0, (accruedCents / thresholdCents) * 100));
}
