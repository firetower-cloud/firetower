/**
 * What the paywall says about schedules left standing.
 *
 * **Here rather than inline for `delete-organisation`'s reason**: a sentence
 * written at the point a control is drawn is one nobody can review as part of
 * a set, and this one sits on the payment screen beside that file's own exit.
 *
 * ## What this is for
 *
 * An organisation whose subscription lapsed keeps its schedules. The clock
 * refuses to fire them — `schedules::due` — so the automation is standing,
 * spending nothing, and completely invisible: `Gate` holds an unpaid
 * administrator at `BuyOrganisation`, which draws a purchase and an exit and
 * says nothing about what is still set up in there.
 *
 * The server opens exactly three routes from behind the paywall for this —
 * the list, one schedule, and the delete, in
 * `auth::a_schedule_route_while_unpaid` — and until this control existed all
 * three reached nobody. The capability was there and no human could get to
 * it.
 */

/**
 * The control that goes to the schedule list, named with what is in it.
 *
 * **The count is the whole point of the label.** *See your schedules* on a
 * payment screen is a navigation link somebody skims past; *See your 3
 * schedules* is a fact they did not have, and the fact is the reason the
 * control is there at all. It is the same decision `delete-organisation`'s
 * `button` makes in naming the organisation rather than saying *Delete*.
 *
 * **Drawn only when the count is not zero**, which is most of the people who
 * see this screen: somebody who closed the tab halfway through buying never
 * reached the product and has nothing standing. A control promising them a
 * list of nothing is worse than no control.
 *
 * **No sentence under it.** A line explaining that none of them is running
 * would be true and would be the self-conscious summary — this is the screen
 * that exists because nothing is running, and the person reading it knows.
 * What they do not know is that the schedules are still there, and the label
 * is where that goes.
 */
export const seeSchedules = (count: number) =>
  count === 1 ? "See your schedule" : `See your ${count} schedules`;
