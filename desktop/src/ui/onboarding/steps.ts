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
 * flow is eight steps long instead of seven.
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
  | "task"
  | "where"
  | "pay"
  | "computer"
  | "agent"
  | "code"
  | "ready"
  | "landed";

/** Renting a Firetower machine: seven steps. */
export const ORDER_CLOUD = ["sign", "task", "where", "pay", "agent", "code", "ready"] as const;

/** A computer of your own: the same seven with `computer` inserted at 4. */
export const ORDER_OWN = [
  "sign",
  "task",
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

/** Where this step sits in its order, or -1 for `landed`, which is in neither. */
export function at(step: Step, own: boolean): number {
  return orderFor(own).indexOf(step);
}

/** The step before this one, or `sign` at the front. Never leaves the order. */
export function previous(step: Step, own: boolean): Step {
  const order = orderFor(own);
  return order[Math.max(0, at(step, own) - 1)];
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
 * **The prototype is asymmetric here and this is built as drawn.** Three
 * steps never have one — `agent`, `computer` and `ready` — because by then
 * something has been bought, connected or started and going back would be a
 * lie about what can be undone. The fourth rule is the odd one: the
 * prototype's expression ends `&& at <= 5`, so on the **own computer** order,
 * where `code` is index 6 rather than 5, `code` has no Back and on the cloud
 * order it does.
 *
 * That is almost certainly an accident of how the condition was written
 * rather than a decision. It is recorded in the specification as an
 * assumption the owner may overrule, and it is one character to change here
 * if they do. Until then it is the approved drawing, and the table in
 * `steps.test.ts` asserts it for all eight steps in both orders so QA reads
 * it as intended rather than filing it.
 */
export function hasBack(step: Step, own: boolean): boolean {
  const i = at(step, own);
  return i > 0 && step !== "agent" && step !== "computer" && step !== "ready" && i <= 5;
}

/**
 * Whether the header counts this step at all.
 *
 * `sign` is before the count starts — nobody is partway through anything
 * when they have not signed in — and `ready` is after it ends, because
 * *5 of 5* over *Your Firetower is up* counts a step that is not a step.
 */
export function counted(step: Step, own: boolean): boolean {
  return at(step, own) > 0 && step !== "ready";
}

/**
 * *2 of 5*, or *2 of 6* once a computer of your own is in the order.
 *
 * **`length - 2`, and the 2 is `sign` and `ready`.** Neither is counted, so
 * the denominator is the steps between them. An off-by-one here reads
 * *1 of 6* on the cloud path, which is the mutant `steps.test.ts` is written
 * to catch — it is caught only by asserting both orders, because `length - 1`
 * is right for neither and looks right for whichever one you checked.
 */
export function counter(step: Step, own: boolean): string {
  const order = orderFor(own);
  return `${at(step, own)} of ${order.length - 2}`;
}
