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
 * ## The receipt is two rows and a total
 *
 * Seats, and the machine if one was chosen. The machine row says *Charged
 * once it is ready* because it is: nothing is charged for a machine that was
 * never made, and the lease is opened after the subscription exists.
 *
 * **The line under the button survives every edit.** *{seats} is charged
 * today* is the one figure on the screen that differs from the monthly
 * total, and it is money leaving an account now. Shortening the screen is
 * never a reason to drop it.
 */
import { Loader2, Minus, Plus } from "lucide-react";
import { money } from "~/api/money";
import { PLAN_CURRENCY } from "~/ui/purchase";
import type { Money } from "~/api/generated/model";
import { MAX_SEATS, TEAM } from "~/ui/BuyOrganisation";
import {
  ADD_A_PERSON,
  CHARGED_ONCE_READY,
  CONTINUE_TO_STRIPE,
  EACH_MONTH,
  aMonthEach,
  JUST_YOU,
  NAME_YOUR_FIRETOWER,
  ONE_PERSON_FEWER,
  PAY_HEADING,
  chargedToday,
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
  state: PayState;
  /** Whatever the server said about a refusal. Its words, never ours. */
  whyRefused: string | null;
  onGo: () => void;
}) {
  const seatCents = seats * TEAM.centsPerSeat;
  /* **The deployment's, read off the catalogue rather than chosen here.**
     One organisation is one subscription and the machine is rented through
     it, so the supplier's currency is the currency of everything on this
     card. `PLAN_CURRENCY` is the fallback for the own-computer path and for
     a deployment with no supplier, where there is no catalogue to ask and
     the seat constant is all there is. */
  const currency = machinePrice?.currency ?? PLAN_CURRENCY;
  const seatPrice = money({ cents: seatCents, currency });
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
            <s>{aMonthEach(money({ cents: TEAM.centsPerSeat, currency }))}</s>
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
          <span className="amt" data-testid="ob-seats-price">
            {seatPrice}
          </span>
        </div>

        {/* **No machine, no row**, and no row where the catalogue could not
            be read: a line with a name and no figure beside it raises the
            question it exists to answer. */}
        {machine && machinePrice !== null && (
          <div className="row" data-testid="ob-machine-row">
            <span className="tx">
              <b>{machineChosen(machine)}</b>
              <s>{CHARGED_ONCE_READY}</s>
            </span>
            <span className="amt" data-testid="ob-machine-price">
              {money(machinePrice)}
            </span>
          </div>
        )}

        <div className="total">
          <span>{EACH_MONTH}</span>
          <b data-testid="ob-total">
            {money({ cents: seatCents + (machinePrice?.cents ?? 0), currency })}
          </b>
        </div>
      </div>

      {whyRefused && (
        <div className="ob-told" data-testid="ob-refused">
          <b>{whyRefused}</b>
        </div>
      )}

      <div className="ob-ends">
        <button disabled={busy || !org.trim()} onClick={onGo} data-testid="ob-continue" className="go">
          {busy ? <Loader2 className="h-4 w-4 animate-spin" strokeWidth={2} /> : CONTINUE_TO_STRIPE}
        </button>
        {/* Money leaving an account now, and not the same number as the
            total above it. */}
        <p className="ob-today" data-testid="ob-today">
          {chargedToday(seatPrice)}
        </p>
      </div>
    </>
  );
}
