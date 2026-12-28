/**
 * The purchase, as the two steps that move money.
 *
 * Extracted from `BuyOrganisation.tsx` when the onboarding's `pay` step
 * started making the same two calls in the same order. **Both import it and
 * neither owns it**, which is the point: the sequence that opens a payment
 * page and the sequence that records the subscription afterwards are the
 * only code in this product where getting the order wrong charges somebody
 * and loses the result. Two copies of that would be two chances.
 *
 * Nothing here holds state or renders anything. The mutations are passed in,
 * so each caller keeps its own React Query hooks and its own screens, and
 * this is the order they are called in and what is done with the answers.
 *
 * The reasoning on every line below is `BuyOrganisation.tsx`'s, written when
 * these were found by driving a real payment in a browser, and reproduced
 * unchanged.
 */
import type { ShapeCode } from "~/api/generated/model";

/** The plan every organisation is bought on. One today. */
export const PLAN = "team";

/**
 * **What a seat is priced in**, which is the plan's currency and nobody
 * else's.
 *
 * Seats are priced by Stripe, in whatever currency the price object is
 * denominated in. The figure itself is a client constant — `TEAM.centsPerSeat`
 * — mirroring the backend's `organisation_subscriptions::CURRENCY`, because
 * `GET /v1/plans` is not proxied, and this is that constant's other half.
 * Named here rather than written at each formatter so the two surfaces that
 * show a seat price cannot disagree about it: `BuyOrganisation`'s `money()`
 * and the onboarding's `pay` step.
 *
 * **It is not the machine's, and the machine catalogue does not know it.**
 * Machines are priced by the supplier — a live figure plus margin, computed
 * on read — and carry their own `currency` per shape. `pay` briefly took
 * the seat currency from the chosen machine, which rendered a $15 seat as
 * €15 on a euro catalogue and disagreed with the buy flow showing the same
 * seat. That is the same shape of mistake as a hardcoded symbol: one value
 * standing in for a different question it happened to agree with.
 *
 * When the plan is published, this goes and both surfaces read the server's
 * answer. Until then it is one constant in one place.
 */
export const PLAN_CURRENCY = "USD";

/**
 * What a browser carries across the provider and back.
 *
 * Four keys the purchase has always had, and two the onboarding added. The
 * two are optional for the same reason `shape` is: a build that returns
 * holding a blob written before they existed must come back to a finished
 * organisation rather than a broken screen. See [`heldFrom`].
 *
 * **There was a third: `ask`, the job typed at the onboarding's step 2.**
 * That step is deleted and nothing on the far side spends it, so it is gone
 * from the type, from the writer and from the reader. A blob written by the
 * build before this one still carries the key; [`heldFrom`] spreads the
 * parsed object, so it survives as an unread extra rather than failing a
 * purchase that has already been paid for.
 */
export type Held = {
  orgId: string;
  name: string;
  seats: number;
  shape?: ShapeCode | null;
  /** Whether a computer of their own was chosen, which is what makes the flow seven steps. */
  own?: boolean;
  /**
   * The chosen shape's **display name**, which is the only thing on the
   * other side of the hand-off that a person reads.
   *
   * `shape` is the code — what is rented — and the two are different
   * strings for the same choice. Carried rather than looked up again on the
   * way back for the reason `where` takes the name at the moment of
   * choosing: *the row they pressed is the row they saw*, and a catalogue
   * that has not answered yet when a resumed purchase lands would make the
   * name arrive a render late or not at all.
   *
   * **Found by driving the round trip.** Without it, a customer coming back
   * from the provider got *" machine, starting"* on the facts card — a
   * leading space where the machine they had just paid for should be — and
   * no `where` row at all, so the choice was neither shown nor changeable.
   * Optional on the same terms as the three above: absent is a purchase
   * made before this key existed, and absent means *unnamed*, which is
   * exactly what it was.
   */
  size?: string;
};
export const HELD = "firetower.buying-an-organisation";

/**
 * Whether this browser is on the address the provider sends somebody to
 * **after a payment succeeded**.
 *
 * Half of [`heldReturn`], named on its own because the two halves are not
 * the same kind of fact and only one of them is spent.
 *
 * **This one is permanent.** It survives a reload, a bookmark and a second
 * tab, and all it says is *a payment happened here*. The held purchase
 * below says *which* payment, and is gone the moment that payment is
 * recorded. Reading the pair as one answer is what stranded somebody who
 * reloaded after a successful purchase: the address was still true, the
 * blob was spent, and the flow read the pair as *no payment* and put them
 * back on step 1. See `onboarding/resume.ts`, which asks each half for what
 * it can actually answer.
 */
export function returnedFromTheProvider(): boolean {
  if (typeof window === "undefined") return false;
  return window.location.hash.startsWith("#/organisation/paid");
}

/**
 * The purchase this browser left with, if it has just come back from paying
 * **and that payment has not been recorded yet**.
 *
 * Two conditions and **both are required**. The address says a payment
 * succeeded; the held purchase says which one, and is the only thing that
 * survives the browser leaving this origin. Either alone is somebody who
 * arrived another way, and finishing a purchase for them would record a
 * payment that may not exist.
 *
 * **It answers one question: is there a purchase to finish.** It is
 * deliberately consumable — `recordAndRent` clears the blob — and that is
 * what stops a second visit recording a payment twice. It is therefore not
 * an answer to *where is this person in the flow*, which stays true after
 * the purchase is finished; [`returnedFromTheProvider`] and the
 * organisation itself are what answer that.
 */
export function heldReturn(): Held | null {
  if (!returnedFromTheProvider()) return null;
  return heldFrom(window.sessionStorage?.getItem(HELD) ?? null);
}

/**
 * The held purchase, read from what `sessionStorage` has.
 *
 * **A value written by an older build still reads.** Somebody mid-purchase
 * when a build deploys left with `{ orgId, name, seats }` and comes back to
 * a reader that also knows about machines; `shape` is absent, which is
 * *none chosen* and is exactly what it was. Refusing it would strand a
 * payment that has already been taken, on the one screen where that is the
 * most expensive thing this product can do.
 *
 * A value that cannot be parsed at all is a different thing and is still
 * refused: it is not a purchase to finish, and the summary step is where
 * they land with nothing charged twice.
 */
export function heldFrom(raw: string | null): Held | null {
  if (!raw) return null;
  try {
    const held = JSON.parse(raw) as Held;
    /* The three the hand-off has always written. Anything missing one of
       them is not a purchase this build left with. */
    if (typeof held?.orgId !== "string" || typeof held?.seats !== "number") return null;
    /* **The onboarding's two, narrowed rather than trusted.** They are
       optional, so absent is a state — a blob from a build before the
       onboarding, or a purchase that did not come through it. Absent means
       *a Firetower machine* and *unnamed*, which is what both meant before
       they existed.

       Narrowed because `JSON.parse` answers `any` and `own` is *spent*: it
       decides how many steps the flow has, and `"false"` is truthy, so a
       string there would put somebody on the wrong path. Not worth refusing
       a paid-for purchase over, so the wrong type is dropped to absent
       rather than failing the parse.

       A blob that still carries `ask` — written by the build before the
       `task` step was deleted — keeps it through the spread and nothing
       reads it. That is the same tolerance `shape` has had from the start. */
    return {
      ...held,
      own: typeof held.own === "boolean" ? held.own : undefined,
      /* Narrowed with `own`, and for a weaker version of its reason: this
         one is only ever drawn, never spent, so the worst a number would do
         is render. It is dropped to absent all the same — one key narrowed
         and one trusted is the inconsistency somebody copies. */
      size: typeof held.size === "string" ? held.size : undefined,
    };
  } catch {
    return null;
  }
}


/**
 * Leave for the provider's page, holding everything needed to come back.
 *
 * **Held before leaving, not after.** The browser is about to leave this
 * origin; anything written after `assign` may never run.
 *
 * Returns nothing on success because there is no *after* — the page is gone.
 * A refusal is thrown, and the caller's own five payment states are what
 * read it.
 */
export async function leaveForTheProvider({
  openPage,
  orgId,
  name,
  seats,
  shape,
  carry,
}: {
  openPage: (args: { orgId: string; data: { plan: string; seats: number } }) => Promise<{ url: string }>;
  orgId: string;
  name: string;
  seats: number;
  shape: ShapeCode | null;
  /**
   * Everything answered before `pay` that has to come back.
   *
   * **The property is required; its keys are not.** A caller with nothing
   * to carry says so — `BuyOrganisation` passes `{}`, because its four
   * steps ask nothing the far side needs — and a caller that *does* have
   * answers cannot forget them by deleting one line. Deleting `carry` from
   * the onboarding's hand-off was a mutation that left the whole suite
   * green; it is a type error now, which is the only kind of check that
   * runs before the code does.
   *
   * **It lost `ask` and kept the compiler behind it.** Two keys is still
   * two things a person sees on the other side of a payment — which path
   * the flow is on, and what the machine they bought is called.
   */
  carry: { own?: boolean; size?: string };
}): Promise<void> {
  const page = await openPage({ orgId, data: { plan: PLAN, seats } });
  window.sessionStorage.setItem(
    HELD,
    JSON.stringify({ orgId, name, seats, shape, ...carry } satisfies Held),
  );
  window.location.assign(page.url);
}

/**
 * Record the subscription, then ask for the machine.
 *
 * **In that order, which is the approved artifact's.** A lease opened before
 * the subscription exists would belong to an organisation that may never be
 * paid for.
 *
 * **And a lease that fails does not fail the purchase.** The subscription is
 * recorded and the card has been charged; nothing is charged for a machine
 * that was never made, the step it was chosen on was optional, and
 * `Configuration → Machines` is where one is rented with every control that
 * step left out. Turning that into a refusal would tell somebody their
 * payment went wrong when it did not.
 *
 * The held blob is cleared only once the subscription is recorded, so a
 * second visit does not try to finish somebody else's purchase — and a
 * failure leaves it in place, because the purchase is not finished. **That
 * is the whole of what clearing it decides**, and it is not where somebody
 * is in the flow: the blob is gone and the organisation is paid for, which
 * is a state the onboarding has to be able to open in. `onboarding/resume.ts`
 * is where that is answered, from the organisation rather than from this.
 *
 * A refusal from `record` is thrown. Declined and unreachable are different
 * sentences and the caller's `outcomeOf` is what tells them apart.
 */
export async function recordAndRent({
  record,
  rent,
  orgId,
  seats,
  shape,
}: {
  record: (args: { orgId: string; data: { plan: string; seats: number } }) => Promise<unknown>;
  rent: (args: { data: { shape: ShapeCode } }) => Promise<unknown>;
  orgId: string;
  seats: number;
  shape: ShapeCode | null;
}): Promise<void> {
  await record({ orgId, data: { plan: PLAN, seats } });
  if (shape) await rent({ data: { shape } }).catch(() => undefined);
  window.sessionStorage.removeItem(HELD);
}
