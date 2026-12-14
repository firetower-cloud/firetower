/**
 * The workspace's limit policy, on a phone: which plans work may run on, and
 * who orders them.
 *
 * A port of `desktop/src/api/limit-policy.ts`, narrowed to what this client
 * actually does. The desk's head is the argument and it is not repeated here;
 * the two things worth restating are the ones a surface gets wrong:
 *
 * * **A session resolves its *workspace's* policy, never its own.** The two
 *   ids are the same string for a workspace's own agent and different for a
 *   child started into its lead's workspace, which is exactly the case this
 *   feature exists for.
 * * **Null until it has been read, never an empty default.** *I do not know
 *   yet* and *you have nothing ticked* are different sentences, and a surface
 *   cannot tell them apart once a fallback has happened — so a chip drawn on
 *   one would say `No plan ticked` on every cold open.
 *
 * What is **not** here, and why: the saved-selection writes, the remembered
 * default's write, and `resumeLimitPolicy`. Each belongs to a surface this
 * client does not have — the selection sheet and the new-workspace bar — and
 * a hook with no caller is a thing the next person has to decide about.
 */
import { useMutation, useQueryClient } from "@tanstack/react-query";
import {
  getLimitPolicyQueryKey,
  setLimitPolicy,
  useLimitPolicy as useGeneratedLimitPolicy,
  useNewWorkspaceLimitPolicy as useGeneratedNewWorkspaceLimitPolicy,
} from "~/api/generated/limits/limits";
import type { Policy, PolicyEdit } from "~/api/generated/model";

export type { Policy as LimitPolicy, PolicyEdit } from "~/api/generated/model";

/** Everything these hooks need of a session, which is where it lives. */
export type Workspaceish = { id: string; workspaceId?: string | null };

/**
 * Which workspace's policy a session reads — its workspace's, never its own.
 *
 * `workspaceId` is `not null` in the database, so the fallback is for a
 * payload that is a version behind rather than for a real state, and it falls
 * back to exactly what that migration wrote.
 */
export function workspaceOf(session: Workspaceish): string {
  return session.workspaceId ?? session.id;
}

export const limitPolicyKey = (workspaceId: string) => getLimitPolicyQueryKey(workspaceId);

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

/**
 * **What a workspace created right now would be started with.**
 *
 * A different question from every other hook here, and the one the home
 * composer has to ask: those act on a workspace that exists, and this is what
 * the next one gets. It is `Limits::seed_for` on the other end — the same
 * call `POST /sessions` makes to resolve the boundary it holds a named plan
 * to — so what the composer offers and what the server will accept cannot
 * drift.
 *
 * **Never null**, unlike the remembered default beside it on the server: there
 * is always something a new workspace would get.
 */
export function useNewWorkspaceLimitPolicy() {
  return useGeneratedNewWorkspaceLimitPolicy();
}

/**
 * Saving with no Save button.
 *
 * The on-limit mode acts on the spot, so the answer goes straight into the
 * cache — otherwise the sheet flickers back to the old value while the
 * request is still out, under somebody's thumb.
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

/**
 * An edit that states what it means, rather than the one field that moved.
 *
 * The desk's rule, and its reasoning holds here: the order sorts the boundary
 * and is never a way past it, so the server refuses a write whose order names
 * a plan outside the selection. The selection and the order therefore travel
 * together, taken from what is on screen, with the order kept inside the
 * selection. `mode` rides along only when it is what changed.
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
