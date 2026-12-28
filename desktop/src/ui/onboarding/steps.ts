/**
 * The order of the steps, and the three things the chrome reads off it.
 *
 * No React, no I/O, no copy. The whole of this module is a step name, a
 * boolean saying whether a computer of your own was chosen, and the answers
 * to *which step comes next*, *is there a Back here* and *what does the
 * counter say*. That is deliberate: `onboarding/scene.ts` beside it has the
 * same shape, and between them they carry every rule the flow has that is
 * worth asserting exhaustively. A test over them is a table, and a table is
 * the only assertion that catches a part arriving one step late.
 *
 * ## Two orders, and the second one is not a variant of the first
 *
 * Choosing *a computer I own* at `where` inserts `computer` between `pay`
 * and `agent`. It is a different capability from renting — an address, a key
 * to install and a worker — so it is a step rather than a field, and the
 * flow is seven steps long instead of six.
 *
 * ## `task` is gone
 *
 * The flow opened on *What should we do first?* and held the answer until
 * the last step, where it started a session with it. Nothing starts at the
 * end of this flow any more, so there is nothing to hold and nothing to ask
 * for: what it configures is an account, a machine, an agent and some
 * repositories. The step is deleted, and with it the `ask` answer, its
 * passage through the Stripe round trip and the session `ready` spent it
 * on.
 *
 * `landed` is in the union and in neither order. It is what the flow becomes
 * when somebody presses *Open it*: no longer onboarding, handed off to the
 * shell. `scene.ts` needs it because the tower is still drawn for the
 * instant before the hand-off completes; nothing here does, which is why it
 * is not in `ORDER_CLOUD` or `ORDER_OWN` and why `at()` answers -1 for it.
 */

/**
 * Every surface the flow can be on.
 *
 * A union rather than a string, because three `Record<Step, …>` tables hang
 * off it and the type checker completing them is what stops a ninth step
 * being added with a hole in one of them. See `scene.ts`, where that hole
 * was a crash.
 */
export type Step =
  | "sign"
  | "where"
  | "pay"
  | "computer"
  | "agent"
  | "code"
  | "ready"
  | "landed";

/** Renting a Firetower machine: six steps. */
export const ORDER_CLOUD = ["sign", "where", "pay", "agent", "code", "ready"] as const;

/** A computer of your own: the same six with `computer` inserted at 3. */
export const ORDER_OWN = [
  "sign",
  "where",
  "pay",
  "computer",
  "agent",
  "code",
  "ready",
] as const;

export function orderFor(own: boolean): readonly Step[] {
  return own ? ORDER_OWN : ORDER_CLOUD;
}

/**
 * **The first step this flow draws**, which is not the first step of the
 * order.
 *
 * `sign` is index 0 of both orders and `Flow` draws no body for it: it
 * happens before a session exists, in `Connect`, on the far side of
 * authentication. It is in the orders because the scene, the counter and
 * the positions are written against the whole flow — and it is not
 * somewhere this flow can send anybody.
 *
 * Named rather than left as the `0` the two functions below used to clamp
 * to. *The front of the order* and *the front of this flow* were the same
 * answer while a step sat between them, and they stopped being the same
 * answer when `task` was deleted and `where` moved to index 1. Both read
 * this now, so there is one place that knows which step is the front.
 */
export const FIRST: Step = "where";

/** Where this step sits in its order, or -1 for `landed`, which is in neither. */
export function at(step: Step, own: boolean): number {
  return orderFor(own).indexOf(step);
}

/**
 * The step before this one, and **never a step this flow does not draw**.
 *
 * Clamped to [`FIRST`] rather than to index 0: behind `where` is `sign`,
 * which belongs to `Connect`, and answering it here is what put a customer
 * on a blank screen. `where` is therefore a fixed point, as `ready` is at
 * the other end — there is nowhere before the front — and so are `sign`
 * and `landed`, which are not in this flow's walk at all.
 */
export function previous(step: Step, own: boolean): Step {
  const order = orderFor(own);
  const i = at(step, own);
  return i <= at(FIRST, own) ? step : order[i - 1];
}

/** The step after this one, or this one at the end. */
export function next(step: Step, own: boolean): Step {
  const order = orderFor(own);
  const i = at(step, own);
  return i < 0 ? step : order[Math.min(order.length - 1, i + 1)];
}

/**
 * Whether this step draws a Back chevron.
 *
 * Three steps never have one — `agent`, `computer` and `ready` — because by
 * then something has been bought, connected or started and going back would
 * be a lie about what can be undone. [`FIRST`] has none because there is
 * nowhere behind it, and neither has `sign`, which is behind it.
 *
 * ## The front moved, and the condition did not
 *
 * It read `at > 0` — *is there anything behind this in the order* — and
 * that agreed with *is there anywhere this flow can go back to* only while
 * `task` sat between `sign` and the first drawn step. Deleting `task` made
 * `where` index 1, so the chevron appeared on the first thing a customer
 * sees and took them to `sign`, which `Flow` draws no body for: an empty
 * screen with no way off it. The condition was right about the order and
 * answering a different question.
 *
 * ## The asymmetry dissolved when `task` went, and that is a behaviour change
 *
 * The condition ended `&& at <= 5`, from the prototype. With `task` in the
 * order `code` was index 5 on the cloud path and 6 on the own path, so that
 * clause took the chevron away from `code` on one order and not the other.
 * The owner was asked about it and said "idk", so it was built as drawn and
 * recorded as an assumption he could overrule.
 *
 * Both orders are now one shorter: `code` is 4 and 5. **`i <= 5` is
 * therefore true of every step that gets past the three names above**, and
 * keeping it would be a dead clause that reads like a rule. Reproducing the
 * old behaviour instead would mean writing `i <= 4` — a number chosen to
 * preserve an accident nobody wanted.
 *
 * So the clause is gone and `code` draws Back on both orders. The table in
 * `steps.test.ts` asserts it for every step in both, so this is a decision
 * somebody can read and reverse rather than a silent drift.
 */
export function hasBack(step: Step, own: boolean): boolean {
  return (
    at(step, own) > at(FIRST, own) &&
    step !== "agent" &&
    step !== "computer" &&
    step !== "ready"
  );
}

/**
 * Whether the header counts this step at all.
 *
 * `sign` is before the count starts — nobody is partway through anything
 * when they have not signed in — and `ready` is after it ends, because
 * *4 of 4* over *Your Firetower is up* counts a step that is not a step.
 */
export function counted(step: Step, own: boolean): boolean {
  return at(step, own) > 0 && step !== "ready";
}

/**
 * *2 of 4*, or *2 of 5* once a computer of your own is in the order.
 *
 * **`length - 2`, and the 2 is `sign` and `ready`.** Neither is counted, so
 * the denominator is the steps between them. An off-by-one here reads
 * *1 of 5* on the cloud path, which is the mutant `steps.test.ts` is written
 * to catch — it is caught only by asserting both orders, because `length - 1`
 * is right for neither and looks right for whichever one you checked.
 */
export function counter(step: Step, own: boolean): string {
  const order = orderFor(own);
  return `${at(step, own)} of ${order.length - 2}`;
}
