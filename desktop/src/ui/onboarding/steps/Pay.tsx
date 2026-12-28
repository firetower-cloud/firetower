/**
 * *Ready when you are* — the purchase, as one card.
 *
 * The smallest step in the plan, because `BuyOrganisation.tsx` already **is**
 * a four-step purchase flow and this is a re-skin of it. Steps 1, 2 and 4 —
 * name, seats, summary — collapse into the card below. Step 3 is gone;
 * `where` has it. The rule indicator gives way to the onboarding header's
 * counter.
 *
 * **Nothing behind the screen changed.** `useCreateMyOrganisation`,
 * `useOpenPaymentPage`, `useRecordSubscription` and `useRentMachine` are the
 * same four calls in the same order, and the order itself is `purchase.ts`,
 * which both flows import so that there is one copy of the sequence that
 * moves money.
 *
 * ## The receipt, as the owner drew it
 *
 *     1 seat                                   $15/mo
 *     Linux x86 Small EU          $0.016/h     $11.68/mo
 *     Stop it any time. You pay for the hours it runs.
 *     ─────────────────────────────────────────────────
 *     Today                                       $15
 *
 * Three things went and one arrived.
 *
 * **The monthly total went.** It read *Each month $26.68* and added a
 * subscription to an hourly meter. Two numbers in one column let a reader
 * add them if they want to; a third does the addition for them and is
 * wrong, because the machine is charged for the hours it runs and may run
 * for none of them.
 *
 * **`Charged once it is ready` went.** `BuyOrganisation` deleted that string
 * deliberately and `buy-organisation.test.tsx` pins its absence with the
 * reasoning. It is also not true of this card: the lease is opened right
 * after the subscription is recorded, and the meter starts when the machine
 * comes up.
 *
 * **The seat row's grey line went**, because the row now says `/mo` on its
 * own figure and the line under it was restating that.
 *
 * **The rule under the machine arrived**: *Stop it any time. You pay for the
 * hours it runs.* It is the fact the total was obscuring, said once, on the
 * row it is about. The seats get no counterpart: a seat is monthly and does
 * not stop.
 *
 * ## Two sources, and neither figure is computed here
 *
 * `$15` is the plan's, from `TEAM.centsPerSeat` in `PLAN_CURRENCY`.
 * `$11.68/mo` and `$0.016/h` are the catalogue's, read off the shape as the
 * supplier published them. **The monthly is never derived from the hourly**,
 * which `money.ts` says in full on `HOURS_IN_A_MONTH`: nothing in that
 * module multiplies by it, because the catalogue is where the arithmetic
 * happens and two places computing one figure is two places that eventually
 * disagree. `machines/fake.rs` prices a month at less than 730 of its own
 * hours on purpose, so a card that multiplied would be wrong on a real
 * deployment and green against a fixture that did the same.
 *
 * **The line under the button survives every edit** — it is money, it is
 * now, and it is the one figure on the card that is not a row above it. It
 * is a row rather than a sentence now, in the same column as the others.
 */
import { Loader2, Minus, Plus } from "lucide-react";
import { money, perHour, perMonth } from "~/api/money";
import { PLAN_CURRENCY } from "~/ui/purchase";
import type { Money, Rate } from "~/api/generated/model";
import { MAX_SEATS, TEAM } from "~/ui/BuyOrganisation";
import {
  ADD_A_PERSON,
  CONTINUE,
  JUST_YOU,
  NAME_YOUR_FIRETOWER,
  ONE_PERSON_FEWER,
  PAY_HEADING,
  STOP_IT_ANY_TIME,
  TODAY,
  machineChosen,
  people,
} from "~/ui/onboarding/onboarding-copy";

/** The same five the purchase flow has. `summary` is the card. */
export type PayState = "summary" | "redirecting" | "finishing" | "down" | "declined";

export function Pay({
  org,
  onOrg,
  seats,
  onSeats,
  machine,
  machinePrice,
  machineRate,
  state,
  whyRefused,
  onGo,
}: {
  org: string;
  onOrg: (v: string) => void;
  seats: number;
  onSeats: (n: number) => void;
  /** The chosen machine's display name, or empty on the own-computer path. */
  machine: string;
  /**
   * The chosen machine's monthly price **as the catalogue published it**,
   * or null where there is no machine or no catalogue to read.
   *
   * **The whole `Money`, not its cents.** It was `machineCents: number` and
   * this card chose `"USD"` for everything, so a catalogue pricing in euros
   * drew the same machine as €29 on `where` and $29 here — and summed
   * euros and dollars into one total under a dollar sign. A figure on the
   * screen where money is committed is the last thing that may be invented.
   */
  machinePrice: Money | null;
  /**
   * And its hourly rate, where the catalogue published one.
   *
   * **Read, not derived.** `pricePerHour` is optional on the wire — every
   * supplier answered without it before the field existed — so `null` here
   * is *this catalogue does not quote an hour*, and the row carries the
   * monthly figure alone rather than one this file worked out. Dividing the
   * month by 730 would disagree with the invoice on any supplier that sells
   * a month more cheaply than 730 of its hours, which is the usual case.
   */
  machineRate: Rate | null;
  state: PayState;
  /** Whatever the server said about a refusal. Its words, never ours. */
  whyRefused: string | null;
  onGo: () => void;
}) {
  const seatCents = seats * TEAM.centsPerSeat;
  /**
   * **Two prices, two sources, and they do not share a currency.**
   *
   * Seats are priced by Stripe, in whatever the plan's price object is
   * denominated in — `PLAN_CURRENCY`, which `BuyOrganisation`'s `money()`
   * also reads, because a customer can see both surfaces and they must
   * agree about what a seat costs. Machines are priced by the supplier, a
   * live figure plus margin computed on read, and carry their own currency
   * per shape.
   *
   * This card took the seat currency from the chosen machine for one
   * commit. On a euro catalogue that rendered a $15 seat as €15 — a wrong
   * symbol on a figure somebody is about to pay, and a disagreement with
   * the buy flow showing the same seat. It is the hardcoded symbol it
   * replaced, over-corrected: one value standing in for a different
   * question it happened to agree with.
   *
   * **It is also the whole of what leaves the account today**, which is why
   * one value feeds both the seats row and the `Today` row. A machine that
   * has not been made is not charged for; there is nothing to add.
   */
  const seatPrice = money({ cents: seatCents, currency: PLAN_CURRENCY });
  const busy = state === "redirecting" || state === "finishing";

  return (
    <>
      <div>
        <h1>{PAY_HEADING}</h1>
      </div>

      <label className="ob-label">
        {NAME_YOUR_FIRETOWER}
        <input
          autoFocus
          value={org}
          onChange={(e) => onOrg(e.target.value)}
          data-testid="ob-org"
          className="fld"
        />
      </label>

      <div className="ob-receipt">
        <div className="row" data-testid="ob-seats-row">
          <span className="tx">
            <b>{seats === 1 ? JUST_YOU : people(seats)}</b>
          </span>
          <span className="step">
            <button
              aria-label={ONE_PERSON_FEWER}
              disabled={seats <= 1}
              onClick={() => onSeats(Math.max(1, seats - 1))}
              data-testid="ob-fewer"
            >
              <Minus size={16} strokeWidth={1.7} aria-hidden />
            </button>
            <button
              aria-label={ADD_A_PERSON}
              disabled={seats >= MAX_SEATS}
              onClick={() => onSeats(Math.min(MAX_SEATS, seats + 1))}
              data-testid="ob-more"
            >
              <Plus size={16} strokeWidth={1.7} aria-hidden />
            </button>
          </span>
          {/* **`/mo` and no `/h`.** A seat is sold by the month and there is
              no hour of one to quote. */}
          <span className="amt" data-testid="ob-seats-price">
            {perMonth({ cents: seatCents, currency: PLAN_CURRENCY })}
          </span>
        </div>

        {/* **No machine, no row**, and no row where the catalogue could not
            be read: a line with a name and no figure beside it raises the
            question it exists to answer. */}
        {machine && machinePrice !== null && (
          <>
            <div className="row" data-testid="ob-machine-row">
              <span className="tx">
                <b>{machineChosen(machine)}</b>
              </span>
              {/* **Both figures, in two columns.** The hour is what is
                  metered and the month is what 730 of them come to, and the
                  rule under the row is what relates them. */}
              {machineRate && (
                <span className="rate" data-testid="ob-machine-rate">
                  {perHour(machineRate)}
                </span>
              )}
              <span className="amt" data-testid="ob-machine-price">
                {perMonth(machinePrice)}
              </span>
            </div>
            <p className="note" data-testid="ob-machine-note">
              {STOP_IT_ANY_TIME}
            </p>
          </>
        )}

        {/* Money leaving the account now, and not the sum of the rows above
            it: the machine is charged for the hours it runs. */}
        <div className="total" data-testid="ob-today">
          <span>{TODAY}</span>
          <b data-testid="ob-today-amount">{seatPrice}</b>
        </div>
      </div>

      {whyRefused && (
        <div className="ob-told" data-testid="ob-refused">
          <b>{whyRefused}</b>
        </div>
      )}

      <div className="ob-ends">
        <button disabled={busy || !org.trim()} onClick={onGo} data-testid="ob-continue" className="go">
          {busy ? <Loader2 className="h-4 w-4 animate-spin" strokeWidth={2} /> : CONTINUE}
        </button>
      </div>
    </>
  );
}
