/**
 * What this deployment rents, and whether it rents anything at all.
 *
 * Moved out of `BuyOrganisation.tsx` when the onboarding's `where` step
 * started asking the same three questions a step earlier. Both import it;
 * neither owns it. The reasoning in each function is the purchase flow's,
 * written when these were found the hard way, and is reproduced unchanged.
 *
 * ## The one thing that is new, and it is a constraint rather than a feature
 *
 * `GET /api/v1/machines/shapes` is behind `may_rent`, which wants an
 * **administrator of an organisation** — `machines/permission.rs` reads
 * `memberships.role`, and somebody in no organisation has no membership
 * row. The purchase flow asks after step 1 has made one. The onboarding's
 * `where` step comes *before* `pay`, so at that point there is no
 * organisation and the catalogue answers 403.
 *
 * That is why [`catalogueState`] distinguishes **refused** from **absent**
 * and from **empty**. A 404 is a deployment with no supplier and there is
 * nothing to rent anywhere on it. A 403 is *not yet* — the question has been
 * put by somebody not yet entitled to an answer — and the Firetower machine
 * is still offered, without prices, because the deployment does rent and
 * only this person's standing is missing. Reading the two as the same thing
 * would hide the option a cloud customer came to take.
 */
import type { Shape } from "~/api/generated/model";

/** The status on a refusal, where the client put one there. */
function statusOf(error: unknown): number | undefined {
  return typeof error === "object" && error && "status" in error
    ? (error as { status?: number }).status
    : undefined;
}

/**
 * The sizes step 3 offers, in the order it offers them.
 *
 * **One kind.** `LINUX_FOR` and `MAC_FOR` belong to the kind card the create
 * sheet draws first, and onboarding draws no kind card: Apple hardware is a
 * different production line carrying `READY_IN_HOURS`, at about eight times
 * the price, and it is not a first-ninety-seconds decision.
 *
 * **And one term.** `A_FULL_MONTH` is the one string that tells a price you
 * cannot stop from a price you can, and this step has no slot for it — the
 * approved drawing has a single line under the rows and it is
 * `CHARGED_ONCE_READY`. Firetower Cloud's catalogue is prorated throughout,
 * so this removes nothing today; the day it carries a monthly shape, that
 * shape is rented from the full sheet with its term beside it rather than
 * offered here without one.
 *
 * **And out of stock is not drawn at all.** The owner's instruction, and it
 * reverses the approved artifact, which refused exactly this and gave a
 * reason that is a property of the field rather than a preference: `inStock`
 * under-reports — a size reported unavailable has been created successfully
 * and the machine booted — so a screen that hides a row on the strength of
 * it is hiding a machine that works. Every hidden row is a possible sale the
 * customer is never shown, nothing logs that it was removed, and a lease
 * that waits is `awaiting_stock`, which is not a failure and charges nothing
 * while it waits. The reversal is drawn the owner's way and written down
 * here so the next reader meets a decision rather than an oversight.
 *
 * The middle option, offered and not taken, is one word either way: `.sort`
 * on `inStock` instead of `.filter`, which keeps every sale while putting
 * the doubtful rows where nobody lands first.
 *
 * **It is what decides whether the step exists.** Nothing offerable means no
 * step 3, which is why this returns the list the step would draw rather than
 * a list something else then filters.
 *
 * `filter` only, so the catalogue's own array is never reordered under the
 * query cache that holds it.
 */
export function offeredShapes(shapes: Shape[]): Shape[] {
  return shapes.filter((s) => s.kind === "general" && s.term === "prorated" && s.inStock);
}

/**
 * Whether this deployment rents machines at all, read off the catalogue's
 * own refusal.
 *
 * **404 and nothing else.** `api::router_for` mounts the rented-machine
 * routes only where the installation has a supplier, so on one without, the
 * route is not there and the request never reaches a handler. The pair that
 * tells *not mounted* from *mounted and refusing me* is a 404 against a 401:
 * `auth::require` is applied with `router.layer(…)` around the API router
 * only, and the application's fallback is outside it, so a path the API
 * router never matches answers 404 and one it does match answers 401 before
 * any handler runs.
 *
 * **Production is no longer the supplier-less case, and this comment used to
 * say it was.** Measured against `cloud.usefiretower.com`:
 * `/api/v1/machines/shapes` → **401**, `/api/v1/machines/nope` → 401,
 * `/api/v1/definitely-not-a-route` → 404. 401 means the route is mounted,
 * and `api::router_for` merges `machines::router()` only with a supplier, so
 * Firetower Cloud has one. The purchase flow draws four steps there today,
 * not three, and the onboarding's `where` has a real catalogue behind it
 * rather than a step that has to be hidden.
 *
 * **Every other refusal means not proven absent**, and that is the half
 * worth writing down. A 500, a timeout, a dropped connection and a
 * `Forbidden` are all deployments that do rent machines and could not say so
 * this second; reading any of them as *no supplier* would make the shape of
 * the flow depend on a flaky request, so somebody retrying a purchase would
 * be offered three steps and then four. The step stays, and an answer that
 * never arrives is drawn the way an empty catalogue is.
 */
export function rentsMachines(catalogueError: unknown): boolean {
  return statusOf(catalogueError) !== 404;
}

/**
 * How a settled catalogue answers *is there anything to rent*.
 *
 * **Three cases, two outcomes, and a third answer that is not an outcome.**
 *
 * * No supplier — the routes are not mounted, the question 404s, and there
 *   is nothing to rent anywhere on this deployment.
 * * A catalogue that answered — the step exists if [`offeredShapes`] left
 *   anything in it. An empty list and a list emptied by hiding out-of-stock
 *   rows are the same answer, which is the owner's change.
 * * A catalogue that could not answer — **not proven absent**. A 500, a
 *   timeout and a dropped connection are deployments that do rent machines
 *   and could not say so this second; dropping the step on one would make
 *   the shape of the flow depend on a flaky request.
 * * Anything still in flight is `null`, which is *not yet known* and is a
 *   third answer rather than a falsy fourth.
 *
 * **A refused probe is in flight, not an error.** `may_rent` wants an
 * administrator of an organisation and somebody walking this flow is in
 * none until step 1 finishes, so a 403 before then is the question not
 * having been put yet by somebody entitled to ask it. Reading it as *not
 * proven absent* would latch four steps at mount on every signup, and a
 * catalogue that then came back empty would leave a step 3 with no rows on
 * it. That is why the probe's refusal leaves this `null` and the ask after
 * step 1 is what settles it — the one case that cannot be a source-read.
 */
export function anythingOfferable(
  rents: boolean,
  answer: { settled: "success" | "error" | "pending"; error?: unknown; offered: number },
): boolean | null {
  if (!rents) return false;
  if (answer.settled === "success") return answer.offered > 0;
  if (answer.settled === "error") return rentsMachines(answer.error);
  return null;
}

/**
 * What the catalogue is able to say right now, for a surface that has to
 * draw something either way.
 *
 * Four answers, and the middle two are the ones worth having apart:
 *
 * * `"none"` — a 404. No supplier, nothing to rent anywhere on this
 *   deployment, and the option is not drawn at all.
 * * `"later"` — a 403. The routes exist and this person cannot read them
 *   yet, which on the onboarding is every signup before `pay` creates the
 *   organisation. The option is drawn; the prices are not, because there
 *   are none to show and inventing one would be inventing a price.
 * * `"waiting"` — in flight, or a failure that is not either of the above.
 *   A 500, a timeout and a dropped connection are deployments that do rent
 *   and could not say so this second, and `rentsMachines` has the argument
 *   for why none of them may be read as *no*.
 * * `"ready"` — a list, which may be empty. Empty and
 *   emptied-by-hiding-out-of-stock are the same answer to somebody signing
 *   up.
 */
export type CatalogueState = "none" | "later" | "waiting" | "ready";

export function catalogueState(answer: {
  isSuccess: boolean;
  isError: boolean;
  error?: unknown;
}): CatalogueState {
  if (answer.isSuccess) return "ready";
  if (!answer.isError) return "waiting";
  const status = statusOf(answer.error);
  if (status === 404) return "none";
  if (status === 403) return "later";
  return "waiting";
}

/**
 * Whether the Firetower machine is on the menu at all.
 *
 * Everything except a proven 404. *Cannot say yet* and *cannot say* are both
 * reasons to keep the option, for `rentsMachines`'s reason: the shape of the
 * flow may not depend on a flaky request.
 */
export function offersAMachine(state: CatalogueState): boolean {
  return state !== "none";
}

/**
 * Retry rule for a catalogue read: once, and never after a 404.
 *
 * A 404 is the route not being mounted, which no amount of asking again
 * will change. Moved here with the three questions above, because both
 * callers want the same rule and a second copy would be free to disagree.
 */
export const notAfterA404 = (count: number, error: unknown) =>
  statusOf(error) !== 404 && count < 1;
