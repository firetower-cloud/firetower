/**
 * What the cloud machines have run up — the contract, and nothing that
 * reads it.
 *
 * # ⚠ Nothing answers this yet
 *
 * **`MeteredUsage` does not exist on either side.** Machines metering is
 * scoped and unbuilt: there is no `GET /api/v1/organizations/{orgId}/
 * metered-usage` here, no `/v1/organisations/{orgId}/metered-usage` on
 * Firetower Cloud, and no table behind either. [`meteredUsage`] therefore
 * answers `null` for every organisation, which the pane draws as **no
 * section at all** — the *no metered subscription* state, not an empty one.
 *
 * So the section below it is built and drawn and currently never appears.
 * That is deliberate rather than an oversight: the shape of the read is the
 * thing the far side has to answer, and writing it down as a type that the
 * component is built against is how the drawing and the contract stay one
 * thing. The day the route lands, [`meteredUsage`] is the only function that
 * changes.
 *
 * **Nothing here invents a figure.** There is no placeholder, no sample and
 * no zero: a billing pane showing a made-up amount is worse than a billing
 * pane showing nothing.
 *
 * # How stale may `accruedCents` be — answered, not inherited
 *
 * **No more than an hour**, and that is a requirement on whatever builds
 * this rather than a preference.
 *
 * The section is drawn with no word about freshness anywhere: a figure, the
 * date it accrued from, and a bar against the figure it will be invoiced at.
 * That only tells the truth if the number is current enough that an
 * administrator acting on it is acting on what they have. Within an hour it
 * is — a machine started this morning is in it, and nothing a reader could
 * do in the next hour depends on the last few minutes.
 *
 * **A figure that could be a day behind is a different drawing.** The
 * caption would have to carry the staleness — *since 2 December · as of
 * yesterday* — and that would be the first sentence this section has needed,
 * on a page whose whole argument is that the difference between two blocks
 * says what a sentence would have to. It would also make the bar dishonest:
 * a position against a threshold is a position *now*.
 *
 * So: keep the meter within an hour, or this section needs redrawing before
 * it ships. It does not need a caption bolted onto it.
 */
import type { Money } from "~/api/generated/model";

/** One machine's share of what has accrued. */
export type MachineCost = {
  machineId: string;
  name: string;
  /** Integer cents. Never a float, never negative. */
  cents: number;
  /**
   * The day it was released, or null while it is still running.
   *
   * **A released machine is a contributor like any other.** It ran, it cost
   * money, and it is in the sum — and it is the usual reason a bill
   * surprises somebody, so leaving it out would remove exactly the row that
   * explains the total. The id outlives the machine: `Machines.tsx` already
   * keeps a retired one as a `WasHere` row, so there is somewhere for it to
   * point.
   */
  releasedOn: string | null;
};

/**
 * The metered subscription, as one read at one instant.
 *
 * **Nullable as a whole.** Null is *no metered subscription* and the section
 * is absent — not an empty state, not a nought. An organisation that has one
 * and has spent nothing answers `accruedCents: 0`, which draws `$0`. The two
 * are different answers and this contract has to be able to say both.
 */
export type MeteredUsage = {
  currency: Money["currency"];
  /**
   * Integer cents since [`periodStart`](MeteredUsage.periodStart).
   *
   * **May exceed `thresholdCents`.** Metering is asynchronous: usage lands
   * after the threshold is crossed and before the provider has invoiced, so
   * `$21.30` against `$20` is reachable and ordinary. The contract must not
   * clamp it — the bar does, and the figure does not.
   */
  accruedCents: number;
  /**
   * What the provider invoices at, **per organisation**.
   *
   * Raised for a customer who is trusted, which is this business's decision
   * rather than the customer's. Read here and **never written here**.
   */
  thresholdCents: number;
  /**
   * The last invoice, or the subscription's start.
   *
   * **Not decoration.** It is what stops a reset to nought reading as lost
   * data rather than as an invoice having been raised, and it is the only
   * piece of invoice history this pane carries.
   */
  periodStart: string;
  /**
   * The top contributors, **ranked and truncated by the server**.
   *
   * Four at most; five or more contributors means three plus a remainder, so
   * [`otherMachinesCount`](MeteredUsage.otherMachinesCount) is never 1 — a
   * remainder never covers one machine.
   *
   * The client cannot do this: it cannot compute a remainder without doing
   * arithmetic on money, and sending four hundred machines over to draw
   * three rows is a read nobody wanted.
   */
  topMachines: MachineCost[];
  /** Integer cents, and 0 when every contributor is listed. */
  otherMachinesCents: number;
  /** 0, or 2 and up. Never 1. */
  otherMachinesCount: number;
};

/**
 * **The invariant the breakdown rests on**, in a form QA can run.
 *
 * `sum(topMachines[].cents) + otherMachinesCents === accruedCents`, exactly,
 * in every state.
 *
 * **The server owns it** — the client cannot do arithmetic on money, and a
 * guarantee made in two places is made in neither. This function makes no
 * guarantee and fixes nothing: it is the assertion, written once, so a test
 * can run it against every state rather than re-deriving it per case. A
 * breakdown that does not reconcile is worse than no breakdown, because it
 * teaches the reader that the page cannot be trusted on the one screen where
 * that matters most.
 *
 * It is the one defect here that would be invisible on screen and corrosive
 * in use: three plausible rows under a plausible total, adding to something
 * else.
 */
export function reconciles(usage: MeteredUsage): boolean {
  const column = usage.topMachines.reduce((sum, m) => sum + m.cents, 0) + usage.otherMachinesCents;
  return column === usage.accruedCents;
}

/**
 * The same thing, as a sentence, for a test that has to say what went wrong.
 *
 * Null when it reconciles.
 */
export function mismatch(usage: MeteredUsage): string | null {
  if (reconciles(usage)) return null;
  const column = usage.topMachines.reduce((sum, m) => sum + m.cents, 0) + usage.otherMachinesCents;
  const rows = usage.topMachines.map((m) => `${m.name} ${m.cents}`).join(" + ");
  return (
    `the breakdown does not add up to the figure above it: ` +
    `${rows} + ${usage.otherMachinesCents} other = ${column}, ` +
    `and accruedCents is ${usage.accruedCents}`
  );
}

/**
 * **Four at most, plus the remainder.**
 *
 * Four contributors or fewer and all of them are named; five or more and it
 * is the top three and a remainder. So a remainder never covers one machine
 * — *3 machines and 1 other* is a list that gave up one row early.
 *
 * Checked here rather than assumed, because the server is what holds it and
 * a client that drew five rows would silently publish a different rule.
 */
export const MOST_ROWS = 4;

/**
 * What the pane knows about the meter.
 *
 * `null` is *no metered subscription*. `undefined` is *the read has not
 * landed*, which is what draws the skeleton.
 */
export type MeterRead = { pending: boolean; usage: MeteredUsage | null };

/**
 * What the cloud machines have run up, for this organisation.
 *
 * **It answers `null` and asks nothing**, because there is nothing to ask —
 * see the header. Not pending, because a skeleton that never resolves is
 * worse than a section that is not there; and not an error, because an
 * organisation with no metered subscription is not a failure.
 *
 * The signature is the one the route will have, so the component above it is
 * already written against the contract rather than against this stub.
 */
export function meteredUsage(orgId: string | undefined): MeterRead {
  /* Unread until there is a route to hand it to, and kept so the signature
     is the one that route will have — the section above is then written
     against the contract rather than against this stub. */
  void orgId;
  return { pending: false, usage: null };
}
