/**
 * Whether work can start at all, and why not.
 *
 * **The selection is a boundary, and a boundary that is only described is not
 * a boundary.** The sheet says `Work cannot start until one is` with nothing
 * ticked; for a while that was the whole of it, and the composer stayed live
 * — so the interface announced a constraint the product did not enforce,
 * which is worse than saying nothing. It tells somebody they are safe when
 * they are not.
 *
 * The server refuses out-of-selection work in its own right; this is the
 * other half of the same promise, because a composer must not offer an action
 * it already knows cannot succeed.
 */
import { NO_POLICY, useLimitPolicy } from "~/api/limit-policy";
import type { Session } from "~/api/generated/model";
import { COPY } from "./copy";

export function useWorkBlocked(session: Session): string | null {
  const policy = useLimitPolicy(session).data;
  /* Nothing is refused until the answer is in. A composer that locks itself
     while a read is in flight is a composer that locks itself on every
     reload, and an unanswered query is not an empty selection. */
  if (!policy) return null;
  return (policy ?? NO_POLICY).selection.length === 0 ? COPY.plan.cannotStart : null;
}
