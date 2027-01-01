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
/* **The delete screen's own sentences, not a second set written here.** The
   confirmation this opens is the one Configuration opens and the one the
   paywall opened, word for word, because it is the same irreversible thing
   — and a payment step with its own phrasing of *everything in it goes* is
   a second thing to keep correct. Aliased because this step's own copy is
   imported by name below. */
import { copy as removing } from "~/ui/config/delete-organisation";
import type { Deleting } from "~/ui/config/use-delete-organisation";
import { seeSchedules } from "~/ui/schedules/standing";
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
  named = false,
  state,
  whyRefused,
  onGo,
  leaving = null,
  standing = 0,
  onSeeSchedules,
}: {
  org: string;
  onOrg: (v: string) => void;
  seats: number;
  onSeats: (n: number) => void;
  /** The chosen machine's display name, or empty on the own-machine path. */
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
  /**
   * **Whether the Firetower this is buying for already has its name.**
   *
   * The field below asks for one, and for most of this flow that is the
   * question: step 1 of the purchase makes the organisation out of what is
   * typed into it. For somebody whose organisation already exists it is not
   * a question at all — `register_my_organisation` is skipped, nothing here
   * renames anything, and what they typed went into the blob carried across
   * the provider and nowhere else. The flow's own summary then showed the
   * typed name while the server and the rail kept the old one, with nothing
   * on screen to say so.
   *
   * So the name is drawn as the fact it is. **Not a disabled field and not
   * a sentence explaining that it cannot be changed** — a greyed-out box is
   * a question the screen is refusing to answer, and a line of prose is the
   * product explaining itself. The organisation is named, and that is all
   * there is to show.
   *
   * It is still **shown**: this is also the screen a payment is recorded on,
   * and one that cannot name the organisation it is charging for is the
   * thing it may never be.
   *
   * Three people are in this state and it is the same fact for all of them:
   * an administrator whose organisation was never paid for, a browser back
   * from the provider with a held purchase, and a first-time signup whose
   * organisation was written and whose hand-off then failed.
   */
  named?: boolean;
  state: PayState;
  /** Whatever the server said about a refusal. Its words, never ours. */
  whyRefused: string | null;
  onGo: () => void;
  /**
   * **The way off this step that is not paying**, for the one person who
   * can be trapped on it: somebody whose organisation exists and was never
   * paid for. `null` for everybody else, which is a first-time signup —
   * who has nothing to delete — and a browser recording a charge already
   * made.
   *
   * It is `useDeleteOrganisation`'s own shape with the name beside it, so
   * that the confirmation, the mutation and the sentence a refusal comes
   * back with are the hook's and not this step's. `Flow` decides who gets
   * it; nothing is decided here.
   */
  leaving?: (Deleting & { name: string }) | null;
  /**
   * How many schedules are still standing in that organisation.
   *
   * **The count is the label**, which is why it is a number rather than a
   * boolean: somebody on a payment screen does not know there is automation
   * left in there, and the number is the fact that makes the control worth
   * pressing. Zero is both *there are none* and *the read did not answer* —
   * `standing.ts` argues why those are one silence here rather than two.
   */
  standing?: number;
  onSeeSchedules?: () => void;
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

      {named ? (
        /* No label over it. *Name your Firetower* is an instruction, and
           this one is named — the only thing left to show is which. */
        <div className="ob-named" data-testid="ob-org-name">
          {org}
        </div>
      ) : (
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
      )}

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

        {/* **Before the delete, because it is the lesser act.** Somebody
            who came here to stop paying may want to take the automation
            down and keep the organisation, and an exit that only offered
            *delete everything* would make that the first thing they are
            shown. The order is cheapest-first, and the destructive one goes
            at the bottom.

            **Drawn only when there is something to see.** Most people here
            abandoned a purchase and never reached the product; a control
            promising them a list of nothing is worse than no control. */}
        {leaving && standing > 0 && onSeeSchedules && (
          <button
            type="button"
            data-testid="ob-see-schedules"
            onClick={onSeeSchedules}
            className="alt"
          >
            {seeSchedules(standing)}
          </button>
        )}

        {/* **Quiet, and not a danger button.** The red one belongs in
            Configuration, where somebody went looking for it. Here it is
            the alternative to paying and must not read as the thing to
            press — but it is named with the organisation, because a bare
            *Delete* under a payment form is the one word somebody should
            never press by accident. The confirmation carries the rest, and
            it is the same confirmation Configuration opens, word for
            word. */}
        {leaving && (
          <>
            <button
              type="button"
              data-testid="ob-delete-organisation"
              disabled={leaving.pending}
              onClick={leaving.go}
              className="alt"
            >
              {leaving.pending ? removing.DELETING : removing.button(leaving.name)}
            </button>
            {/* The server's sentence about why it refused, in the shape
                every other refusal on this step takes. */}
            {leaving.said && (
              <div className="ob-told" data-testid="ob-delete-refused">
                <b>{leaving.said}</b>
              </div>
            )}
          </>
        )}
      </div>
    </>
  );
}
