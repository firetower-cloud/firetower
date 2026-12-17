/**
 * Every string the Billing pane, its two sheets and the no-seat door say.
 *
 * In one module rather than in the components, which is the shape
 * `org-copy.ts` and `invite-copy.ts` established: the set can be read and
 * reviewed without reading the screens, and compared character for character
 * against the approved design.
 *
 * ## What is not here
 *
 * **Anything the product already says.** Eleven of the strings on these
 * screens were written for something else and fit here exactly — the plan
 * rows, the stepper's labels, the invitation sheet's five, the money ones.
 * They are re-exported at the foot of this file rather than copied, so a
 * correction to `org-copy.ts` reaches this pane and the signup together.
 *
 * **That is the owner's consistency ask, kept by construction.** The pricing
 * card and this pane name the same plan, and two copies of those words would
 * be two places for one of them to be corrected. So the plan rows come from
 * `org-copy.ts`, where the card put them, rather than being matched here.
 *
 * **The server's sentences.** A refusal is rendered as the far side wrote
 * it. `We could not open your billing settings. Try again.` and `We could not
 * reach our payment provider. The seat count has not changed. Try again.` are
 * `ft-cloud-api`'s, and rewording either would be two phrasings of one
 * condition with only one of them ever corrected.
 *
 * ## Three strings are long on purpose
 *
 * All three are money, and the length is the information:
 * `creditedToNext` names where the money goes, because it is not the card;
 * `chargedToday` names when it moves, because it is neither the monthly
 * figure nor the per-seat one; `CARDS_AND_CANCELLING` names what is on
 * somebody else's page, because there is no Cancel control in this product
 * and somebody hunting for one has to be told where it is.
 */
import { money } from "~/api/money";
import {
  CLOUD_MACHINES,
  FREE_UNLIMITED,
  MACHINES_YOU_OWN,
  YOUR_PLAN,
  chargedToday,
  eachSeat,
  optional,
  perMonth,
  planSeats,
  seatsOf,
} from "~/ui/org-copy";
import { from } from "~/ui/config/machines-copy";

/* ── The pane ─────────────────────────────────────────────────────────── */

/**
 * The pane, the heading and the rail row.
 *
 * **Not a choice.** `org-copy.WHAT_A_SEAT_IS` ships today saying *"Change it
 * any time in Billing"*, so the word is already a promise the product makes
 * before anybody has paid.
 */
export const BILLING = "Billing";

/**
 * The rail group over the row.
 *
 * The pair of *What it cost* over Usage: one is money standing, the other is
 * tokens already spent.
 */
export const WHAT_YOU_PAY = "What you pay";

/**
 * Under the heading, and the one sentence on this pane that survived the
 * copy pass on its second reading.
 *
 * It was cut and put back. The first test is whether the interface can show
 * the fact instead of saying it, and the contents of another company's page
 * is the one class of fact this interface cannot show. The second is whether
 * it changes a decision, and it changes the most consequential one here:
 * **there is no Cancel button in Firetower and there never will be.** An
 * administrator who scans a billing page for *Cancel*, finds none, and
 * concludes they have to email somebody is the failure these seven words
 * exist to prevent.
 *
 * Stripe is named rather than pronouned. At 390 the control wraps below this
 * line, so *…are there* would be pointing at nothing.
 */
export const CARDS_AND_CANCELLING = "Cards, invoices and cancelling are on Stripe.";

/** The one control in the head. Verb, then destination; the arrow says it leaves. */
export const MANAGE_ON_STRIPE = "Manage on Stripe";

/** While the portal URL is fetched. `INVITING`'s and `SENDING`'s shape. */
export const OPENING = "Opening…";

/** The unit under the monthly figure. Not a sentence: the amount is above it. */
export const A_MONTH = "a month";

/** Who the invoice goes to. In the head, beside the control that goes there. */
export const BILLED_TO = "Billed to";

/* ── One date, three labels ───────────────────────────────────────────────
   `Subscription.cancelAtPeriodEnd` is `boolean | null` and **null is not
   false**: existing rows read null until each subscription is next
   synchronised, which is up to a month, so null is the ordinary reading in
   production rather than an edge case. A backfill to `false` would assert
   *renews* about the one customer the column was added for.

   So one slot carries one date under three labels, and **the word
   *unknown* appears nowhere**. Narrating a gap in the data at somebody who
   can do nothing with it is not information. */

/** `cancelAtPeriodEnd === false`. Money moves again on that date. */
export const RENEWS = "Renews";

/**
 * `cancelAtPeriodEnd === true`.
 *
 * **One word changes and nothing else does** — no colour, no row, no second
 * control. A cancellation the administrator performed themselves is not an
 * alarm. *Cancelled* was the other candidate and it names the act, which
 * already happened, rather than what happens on the date underneath it.
 */
export const ENDS = "Ends";

/**
 * `cancelAtPeriodEnd === null`.
 *
 * **The only label true of all three values.** It claims the date and
 * nothing about what follows it. *Renews* would assert renewal, which is the
 * error the nullable column exists to prevent; *Next invoice* is false under
 * a cancellation; *Period ends* names the mechanism rather than the
 * consequence.
 */
export const PAID_TO = "Paid to";

/** The declined card. What is wrong; the *Change card* beside it is what would be right. */
export const PAYMENT_FAILED = "The last payment failed.";

/* ── Cloud machines, which are metered ────────────────────────────────── */

/**
 * Under the accrued figure, where the seat figure has *a month*.
 *
 * **It earns its three words twice.** A running total with no period on it
 * cannot be checked, and without it a reset to nought reads as lost data
 * rather than as an invoice having been raised.
 */
export const since = (day: string) => `since ${day}`;

/**
 * Under the end of the bar, at the point it marks.
 *
 * **What happens, not what it is called.** *Threshold* is a term the reader
 * would have to be taught; *invoiced at* is the event, and the event is what
 * changes a decision — it is the figure that determines when money leaves
 * the account.
 */
export const invoicedAt = (amount: string) => `Invoiced at ${amount}`;

/**
 * On a machine that is gone and is still in the sum.
 *
 * A date in the sub-line, the way an invited seat carries *Invited* and
 * People's invitation rows carry *Expires 20 December*. It answers *why is
 * this in my bill when I do not have it any more*, and it is checkable
 * because it is a date rather than a word.
 */
export const releasedOn = (day: string) => `Released ${day}`;

/**
 * The remainder's label, naming what the amount beside it covers.
 *
 * **Never fewer than two**, because every contributor is listed when there
 * are four or fewer — the singular is written anyway, on `seatsOf`'s own
 * argument.
 */
export const otherMachines = (n: number) => `${n} other machine${n === 1 ? "" : "s"}`;

/**
 * The door out of the breakdown.
 *
 * **The first two words are the reason to press it**: this column is the top
 * few, that pane is all of them. `REMOVE_SOMEBODY_IN_PEOPLE`'s shape — what
 * is there, and which pane it is on.
 */
export const EVERY_MACHINE_IN_MACHINES = "Every machine in Machines";

/* ── Seats, as occupancy ──────────────────────────────────────────────── */

/**
 * Beside the *Seats* heading, in the count slot People puts a row count in.
 *
 * *Available* is the owner's word and it is the number that changes a
 * decision — *3 of 5 used* answers a question nobody asked.
 */
export const available = (free: number) => (free === 0 ? "None available" : `${free} available`);

/**
 * An empty seat tile, which is the control that fills it.
 *
 * Renamed from *Attribute a seat* on the owner's instruction — *"use what's
 * more usual english"*. The tile beside it is *Add a seat* and the two have
 * to read as a pair: one noun, two verbs, and **the only difference between
 * them is the money**. *Invite somebody* was the other candidate and,
 * paired against *Add a seat*, it changes subject — which is exactly where
 * the cost would hide.
 */
export const ASSIGN_A_SEAT = "Assign a seat";

/** The same tile when none is free. Different act, different word, same position. */
export const ADD_A_SEAT = "Add a seat";

/**
 * The invitation sheet's submit when a seat has to be bought first.
 *
 * **Five words and all five are load-bearing.** Two things happen and one of
 * them costs money: *Invite* would hide the purchase, *Add a seat* would
 * hide the invitation.
 */
export const ADD_AND_INVITE = "Add a seat and invite";

/**
 * The add-a-person sheet's submit when a seat has to be bought first.
 *
 * **Not from the approved artifact.** §7 says this door offers rather than
 * refuses — *"the same row and the same submit, because it is the same act
 * with the same cost"* — and §8 gives no string for it, because the artifact
 * took the two doors for one component. They are two here. So this is
 * written to the behaviour §7 describes rather than copied from the design,
 * and **the owner has not seen it**.
 *
 * ## Why these five words
 *
 * `Invite` becomes *Add a seat and invite*; `Add` becomes this. The same
 * construction both times — buy the seat, then the sheet's own shipped verb,
 * object-less exactly as it already ships. Two doors onto one gate should
 * not speak differently about the same fact.
 *
 * **`Pay for` rather than `Add a seat`**, which is the tile's wording,
 * because *Add a seat and add* doubles the verb and reads as a typo. The one
 * thing a submit may never be is unclear about how many things it does.
 *
 * **And `Pay for` rather than `Buy`**: it is what [`payFor`] already says on
 * the only other control in this feature that charges a card on press, and
 * *buy* appears nowhere in this product. One vocabulary for one act.
 *
 * **Nothing here names the amount.** `chargedToday` sits on the line
 * directly above it. The button says what happens; the row says what it
 * costs.
 *
 * **It is an offer and not a replacement for the refusal.** A seat that
 * genuinely cannot be sold still answers `seats::copy::NO_SEAT_FREE`.
 */
export const PAY_AND_ADD = "Pay for a seat and add";

/**
 * The seat was bought and the address was refused.
 *
 * The button reverting to *Invite* shows there is nothing left to add.
 * Nothing on screen can show that money moved, so two words do.
 */
export const SEAT_ADDED = "Seat added.";

/* ── Giving a seat back ───────────────────────────────────────────────── */

/**
 * The control on the pane, and the sheet's title.
 *
 * **It said *Reduce seats* until the owner ruled that an organisation may
 * buy spare seats** — *"OF COURSE YOU SHOULD BE ABLE TO. After all, in the
 * onboarding you buy seats before you actually invite people… never prevent
 * users from paying."* The sheet moves the number in both directions now, so
 * a word that names only one of them would hide the other.
 *
 * Verb and object, and it has a sibling already shipped three strings down:
 * *Change card*. Not *Manage seats* — manage is the word for a place rather
 * than for an act — and not *Edit seats*, which names a field.
 *
 * **Somebody who came to this pane to pay less still finds it.** That was
 * the whole argument for drawing the control at every seat count including a
 * full one, and a wider word does not weaken it.
 */
export const CHANGE_SEATS = "Change seats";

/** What the submit says in flight, in either direction. */
export const CHANGING = "Changing…";

/**
 * The submit when the count is going **down**, naming the outcome.
 *
 * `Confirm`'s own convention for an action verb — *End workspace*,
 * *Disconnect*, *Remove*. Composed with `seatsOf`, so *1 seat* is right.
 */
export const reduceTo = (seats: number) => `Reduce to ${seatsOf(seats)}`;

/**
 * The submit when the count is going **up**.
 *
 * It names the outcome, like `reduceTo` beside it, **and it names that money
 * moves now** — which is true: adding a seat charges the card today, where a
 * reduction credits the next invoice. That is the same asymmetry the two
 * money lines carry, put in the verb where it is free.
 *
 * *Change to 6 seats* was the other candidate and it says nothing in the one
 * place this design has a spare word. *Add 1 seat* names the delta rather
 * than the outcome, which breaks the pair with `reduceTo` and drops the
 * number somebody is signing off.
 *
 * **It does not over-promise.** The figure charged today is on the line
 * directly above it, and the monthly total is in the row above that.
 */
export const payFor = (seats: number) => `Pay for ${seatsOf(seats)}`;

/**
 * **The most important string in this design.**
 *
 * Positive figure, direction in the verb, destination named because it is
 * not the card. Built to `chargedToday`'s exact shape so the two read as a
 * pair in this module and on the screen.
 *
 * `preview.amountDueCents` comes back **negative** on a reduction and is
 * drawn as a credit, never as a charge: getting it backwards tells somebody
 * lowering their bill that money is about to be taken from them. A minus
 * sign is a glyph somebody can miss; *credited* cannot be read as *charged*.
 *
 * **…to your next invoice** is kept long, deliberately. Stripe applies a
 * downgrade proration to the balance rather than to the card, and four words
 * stop somebody waiting for money that is not coming.
 *
 * Adding one seat charges `$14.03` and giving one back credits `$14.03` —
 * the same part-period, the same amount, opposite directions. **The verb is
 * the only thing that tells them apart**, which is why it cannot be left to
 * a sign.
 */
export const creditedToNext = (amount: string) => `${amount} is credited to your next invoice.`;

/**
 * Which sentence an amount due gets, **decided by its sign and nowhere
 * else**.
 *
 * `preview.amountDueCents` comes back **negative on a reduction**. The far
 * side says so twice, once on the field and once on the route: *"Negative
 * `amountDueCents` is a credit, which happens when the seat count goes down
 * and which a screen must say out loud rather than render as a charge."*
 *
 * **This is the one place either sheet decides it**, so the trap is held in
 * one function rather than in two components. Getting it backwards tells
 * somebody lowering their bill that money is about to be taken from them.
 *
 * The figure is always **positive**: the direction is in the verb. A minus
 * sign is a glyph somebody can miss; *credited* cannot be read as *charged*.
 * Adding one seat charges `$14.03` and giving one back credits `$14.03` —
 * the same part-period, the same amount, opposite directions.
 *
 * **And the asymmetry it names is real.** Seats bill immediately, so *today*
 * is exact; a reduction lands as credit against the next invoice rather than
 * as a refund, because you cannot take money back for a seat somebody sat in
 * for three weeks. Each string already carries its own timing, which is why
 * no third sentence explains the pair.
 */
export const amountDue = (cents: number, currency: string) => {
  const figure = money({ cents: Math.abs(cents), currency });
  return cents < 0 ? creditedToNext(figure) : chargedToday(figure);
};

/**
 * At the floor of the reduce sheet, where **−** has stopped.
 *
 * A door with a sign on it rather than an instruction about a door. The row
 * *is* the navigation. Nothing explains why the control is dead: the grid
 * shrinking to a row of faces is the demonstration, and a line narrating a
 * disabled control is the failure the copy bar names by example.
 */
export const REMOVE_SOMEBODY_IN_PEOPLE = "Remove somebody in People";

/* ── The seat strip, for somebody who cannot see it ───────────────────── */

/**
 * **Screen-reader only, and that is why these are allowed to be sentences.**
 *
 * The strip shows both facts to anybody who can see it; a row of discs reads
 * as nothing at all to anybody who cannot, so the `aria-label` is the one
 * place this design states the count and the consequence in words. The same
 * split `org-copy.stepOf` already makes for the step indicator.
 *
 * Composed as one label: *"2 of 5 seats free. This invitation takes one."*
 */
export const freeOfSeats = (free: number, total: number) => `${free} of ${total} seats free`;

/** When a seat is free. */
export const TAKES_ONE = "This invitation takes one.";

/** When one has to be bought. */
export const ADDS_ONE = "This invitation adds one.";

/* ── The door, for somebody with no seat ──────────────────────────────── */

/**
 * The one hard stop in this design.
 *
 * States the fact, names the organisation, blames nobody.
 * `org-copy.NO_ORGANISATION`'s shape.
 */
export const noSeatAt = (org: string) => `${org} has no seat free`;

/**
 * The remedy, and it is a person because there is no screen this reader can
 * reach.
 *
 * An offer needs somebody who can accept it: the administrator inviting can,
 * the person signing in cannot — they have no authority to spend their
 * employer's money and no way to see the bill. `askForAnInvitation`'s shape.
 */
export const ASK_FOR_A_SEAT = "Ask an administrator to add one.";

/* ── Already in the product, and reused unchanged ─────────────────────────
   Re-exported rather than copied. A correction to `org-copy.ts` reaches
   this pane and the signup together, which is what keeps the owner's
   consistency ask true by construction instead of by comparison. */
export {
  CLOUD_MACHINES,
  FREE_UNLIMITED,
  MACHINES_YOU_OWN,
  YOUR_PLAN,
  chargedToday,
  eachSeat,
  optional,
  perMonth,
  planSeats,
  seatsOf,
};
export { from } from "~/ui/config/machines-copy";
export { INVITED } from "~/ui/config/invite-copy";
export {
  CHANGE_CARD,
  FEWER_SEATS,
  MORE_SEATS,
  PROVIDER_SILENT,
  SEATS,
  SIGN_OUT,
  TRY_AGAIN,
} from "~/ui/org-copy";
