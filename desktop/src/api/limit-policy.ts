/**
 * The workspace's limit policy: which plans work may run on, and who orders
 * them.
 *
 * **One setting, one owner.** There is no per-session, per-team or
 * per-profile override and none is to be added — `docs/delegation.md` is
 * explicit that a field is a commitment or a question and never a default
 * something else may quietly outrank. A session resolves this from its
 * workspace; a child resolves its lead's workspace policy rather than a copy
 * of it.
 *
 * The selection is a **boundary and not a preference**. Ticking a plan
 * authorises spending it, which is what lets Smart move without asking, and
 * is why nothing outside the ticks is reached for even when everything inside
 * them is spent.
 *
 * This is a thin layer over the generated client rather than a second one
 * beside it: the endpoints are `orval`'s now, and what is here is the two
 * things the generated hooks do not decide — how often to re-read, and what a
 * workspace with no answer yet is drawn as.
 */
import { useMutation, useQueryClient } from "@tanstack/react-query";
import {
  getLimitPolicyQueryKey,
  getNewWorkspaceLimitPolicyQueryKey,
  resumeLimitPolicy,
  setDefaultLimitPolicy,
  setLimitPolicy,
  useLimitPolicy as useGeneratedLimitPolicy,
  useNewWorkspaceLimitPolicy as useGeneratedNewWorkspaceLimitPolicy,
} from "~/api/generated/limits/limits";
import type { Mode, Policy, PolicyEdit, SavedSelection } from "~/api/generated/model";

export type { Policy as LimitPolicy, PolicyEdit, SavedSelection } from "~/api/generated/model";
/** Who sorts the plans. `smart` and `manual` run the same list. */
export type { Mode as LimitMode } from "~/api/generated/model";

/**
 * An empty policy: Smart over nothing.
 *
 * **Not a fallback for an answer that has not arrived.** It was used as one
 * — `useLimitPolicy(session).data ?? NO_POLICY` — and an empty selection is
 * a real state meaning *work cannot start*, so every surface doing that said
 * "you have nothing ticked" during the moment before it knew. The chip said
 * it on the bar, the Overview row said it as a fact about the workspace, and
 * the selection sheet drew every plan unticked — where one click then wrote
 * a selection of one and destroyed a real six-plan boundary.
 *
 * *I do not know yet* and *you have nothing* are not the same sentence, and
 * from the outside they are indistinguishable. So this is the shape a policy
 * takes when the **server** says nothing is ticked, and a surface with no
 * answer yet draws nothing instead.
 */
export const NO_POLICY: Policy = {
  mode: "smart" as Mode,
  selection: [],
  order: [],
  switchingEnabled: true,
  stopped: null,
  selections: [],
  /* No write has happened, so there is nothing to have moved. The server
     bumps this on every write that can change what is authorised, and the
     switcher carries it from the moment it ranks to the moment it claims. */
  revision: 0,
};

export const limitPolicyKey = (workspaceId: string) => getLimitPolicyQueryKey(workspaceId);

/**
 * Which workspace's policy a session reads — **its workspace's, never its
 * own.**
 *
 * A session id and a workspace id are the same string for a workspace's own
 * agent, because a workspace takes its first session's id. They are different
 * for a child started into its lead's workspace, and that is exactly the case
 * this feature exists for: a delegated agent running out of allowance. Passing
 * a session id there reads a policy that does not exist.
 *
 * `workspaceId` is `not null` in the database (`20260828120000_workspaces.sql`
 * backfilled it to `id` and then constrained it), so the fallback is for a
 * payload that is a version behind rather than for a real state — and it falls
 * back to exactly what that migration wrote.
 *
 * **The three hooks below take a session rather than an id** so this cannot be
 * got wrong at a call site. Every caller holds a session; none holds a bare
 * workspace id, and an entry point that accepted one would be a seventh place
 * to pass the wrong string.
 */
export function workspaceOf(session: { id: string; workspaceId?: string | null }): string {
  return session.workspaceId ?? session.id;
}

/** Whether this session *is* its workspace, and so may set the policy. */
export const ownsItsWorkspace = (session: { id: string; workspaceId?: string | null }): boolean =>
  workspaceOf(session) === session.id;

export function useLimitPolicy(session: Workspaceish | undefined) {
  const workspaceId = session && workspaceOf(session);
  return useGeneratedLimitPolicy(workspaceId ?? "", {
    query: {
      enabled: !!workspaceId,
      /* The server changes this under us — a switch that fails writes
         `stopped` with nobody at the keyboard — so it is re-read at the rate
         the account state beside it already is. */
      refetchInterval: 5000,
    },
  });
}

/** Everything these hooks need of a session, which is where it lives. */
export type Workspaceish = { id: string; workspaceId?: string | null };

/**
 * Saving with no Save button.
 *
 * The order control and the ticks both act on the spot: the prototype is
 * explicit that ticking *is* the consent and that order saves on each move.
 * So every write goes through here, which puts the answer straight into the
 * cache — otherwise the menu flickers back to the old value while the
 * request is still out, on a control somebody is mid-reorder in.
 */
export function useSaveLimitPolicy(session: Workspaceish | undefined) {
  const cache = useQueryClient();
  const workspaceId = session && workspaceOf(session);
  const key = limitPolicyKey(workspaceId ?? "");
  return useMutation({
    mutationFn: (data: PolicyEdit) => setLimitPolicy(workspaceId as string, data),
    onSuccess: (policy) => cache.setQueryData(key, policy),
    onSettled: () => cache.invalidateQueries({ queryKey: key }),
  });
}

/** Switching back on after a failure. Clears `stopped` in the same breath. */
export function useResumeSwitching(session: Workspaceish | undefined) {
  const cache = useQueryClient();
  const workspaceId = session && workspaceOf(session);
  const key = limitPolicyKey(workspaceId ?? "");
  return useMutation({
    mutationFn: () => resumeLimitPolicy(workspaceId as string),
    onSuccess: (policy) => cache.setQueryData(key, policy),
  });
}

/**
 * An edit that states what it means, rather than the one field that moved.
 *
 * ## A surface must not write back less than it showed
 *
 * Two things make a fragment dangerous, and this feature has met both.
 *
 * **The merge base may not be what is on screen.** The new-workspace bar
 * reads `/limit-policy/new-workspace` — what a workspace would *get* — and
 * writes to `/limit-policy/default` — what has been *remembered*. The server
 * merges an absent field from the second, and with nothing remembered that is
 * an empty selection. So a bare `{ mode }` from a bar showing four ticked
 * plans stored four ticked plans as none, and the next workspace could not
 * run work at all.
 *
 * **The fields are not independent.** The order sorts the boundary and is
 * never a way past it, so the server refuses a write whose order names a plan
 * outside the selection. Unticking a plan that is in the order therefore has
 * to narrow the order in the same breath, or the untick is refused.
 *
 * So the selection and the order always travel together, taken from what is
 * on screen, with the order kept inside the selection. `mode` rides along
 * only when it is what changed, because it is genuinely independent and a
 * surface should not revert somebody else's selection to change a mode.
 *
 * This is the same rule the selection sheet already followed by accident of
 * shape — `toggled()` derives from the stored array rather than from the
 * rendered rows — written down so the next surface follows it on purpose.
 */
export function consistent(
  showing: Pick<Policy, "mode" | "selection" | "order">,
  change: PolicyEdit,
): PolicyEdit {
  const selection = change.selection ?? showing.selection;
  return {
    ...change,
    selection,
    order: (change.order ?? showing.order).filter((id) => selection.includes(id)),
  };
}

/** A saved set's name, for a set that was saved without one. */
export const selectionName = (s: SavedSelection, n: number): string =>
  s.name?.trim() || `${n === 1 ? "1 plan" : `${n} plans`}`;

/* ── what the next workspace will be started with ─────────────────────── */

/**
 * **What a workspace created right now would be started with.**
 *
 * A different question from every other hook here, which is why it is a
 * different endpoint: those act on a workspace that exists, and this is what
 * the next one gets. It is read at exactly one moment on the server — when a
 * workspace is created without a policy of its own — and never consulted
 * again, because a second answer that could disagree with the workspace's own
 * would be the inherited-and-overridable value `docs/delegation.md` forbids.
 *
 * **Never null**, and that is the whole reason to read this one rather than
 * `/limit-policy/default` beside it. The remembered default is nullable
 * because *never said* is a real answer; this always answers, because there
 * is always something a new workspace would get. The two differ only when
 * nothing is remembered — which is precisely the case the new-workspace bar
 * exists for.
 *
 * It is `Limits::seed_for` on the other end, the same call workspace creation
 * makes, so what the bar shows and what the workspace gets cannot drift. The
 * client computed this for itself for one commit; it should not again.
 */
export function useNewWorkspaceLimitPolicy() {
  return useGeneratedNewWorkspaceLimitPolicy();
}

/**
 * Remember what to start the next workspace with.
 *
 * **Only the new-workspace bar calls this.** Setting a policy on a workspace
 * that already exists deliberately does not, and that difference is the whole
 * of what the two surfaces are for — one says `Kept for new workspaces` and
 * the other says nothing, because it changes this workspace and only this one.
 *
 * It writes the *remembered* answer and the bar shows the *resolved* one, so
 * the response is written into the resolved key: with a remembered row,
 * `seed_for` returns it verbatim, so they are the same object and the chip
 * does not flicker back to the old value while the refetch is out.
 */
export function useSaveDefaultLimitPolicy() {
  const cache = useQueryClient();
  const key = getNewWorkspaceLimitPolicyQueryKey();
  return useMutation({
    mutationFn: (data: PolicyEdit) => setDefaultLimitPolicy(data),
    onSuccess: (policy) => cache.setQueryData(key, policy),
    onSettled: () => cache.invalidateQueries({ queryKey: key }),
  });
}

export { getNewWorkspaceLimitPolicyQueryKey as newWorkspaceLimitPolicyKey };
