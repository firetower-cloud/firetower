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
import { useLimitPolicy } from "~/api/limit-policy";
import type { Policy, Session } from "~/api/generated/model";
import { COPY } from "./copy";
import { useIsMine } from "./mine";

export function useWorkBlocked(session: Session): string | null {
  const policy = useLimitPolicy(session).data;
  return workBlocked(policy, useIsMine(session));
}

/** The predicate itself, so it can be reasoned about without a cache. */
export function workBlocked(
  policy: Policy | undefined,
  mine: boolean,
): string | null {
  /* Nothing is refused until the answer is in. A composer that locks itself
     while a read is in flight is a composer that locks itself on every
     reload, and an unanswered query is not an empty selection. */
  if (!policy) return null;
  if (policy.selection.length > 0) return null;

  /* **A plan you may not be told about is still a plan.** `limits::readable`
     takes the owner's accounts out of the selection before it reaches a
     colleague — correctly, since being shown that a subscription exists is a
     different act from spending it — and leaves `hidden` in their place. Read
     without it, a shared workspace with a ticked plan looks like one with
     none, and the composer refuses work the server would have run. That is
     what a colleague saw: `Work cannot start until a plan is ticked` over a
     workspace whose agent was running on the owner's plan. */
  if ((policy.hidden ?? 0) > 0) return null;

  /* Genuinely nothing ticked. Which sentence depends on whose it is: ticking
     is the owner's act, so telling a colleague to do it names a control they
     do not have. */
  return mine ? COPY.plan.cannotStart : COPY.plan.ownerHasNone;
}
