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
  resumeLimitPolicy,
  setLimitPolicy,
  useLimitPolicy as useGeneratedLimitPolicy,
} from "~/api/generated/limits/limits";
import type { Mode, Policy, PolicyEdit, SavedSelection } from "~/api/generated/model";

export type { Policy as LimitPolicy, PolicyEdit, SavedSelection } from "~/api/generated/model";
/** Who sorts the plans. `smart` and `manual` run the same list. */
export type { Mode as LimitMode } from "~/api/generated/model";

/**
 * What a workspace with no answer yet is drawn as: Smart over nothing.
 *
 * Smart because that is the migration's default for a workspace that never
 * had a saved fallback, and an empty selection because an answer that has not
 * arrived must not be drawn as permission to spend anything.
 */
export const NO_POLICY: Policy = {
  mode: "smart" as Mode,
  selection: [],
  order: [],
  switchingEnabled: true,
  stopped: null,
  selections: [],
};

export const limitPolicyKey = (workspaceId: string) => getLimitPolicyQueryKey(workspaceId);

export function useLimitPolicy(workspaceId: string | undefined) {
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
 * Saving with no Save button.
 *
 * The order control and the ticks both act on the spot: the prototype is
 * explicit that ticking *is* the consent and that order saves on each move.
 * So every write goes through here, which puts the answer straight into the
 * cache — otherwise the menu flickers back to the old value while the
 * request is still out, on a control somebody is mid-reorder in.
 */
export function useSaveLimitPolicy(workspaceId: string | undefined) {
  const cache = useQueryClient();
  const key = limitPolicyKey(workspaceId ?? "");
  return useMutation({
    mutationFn: (data: PolicyEdit) => setLimitPolicy(workspaceId as string, data),
    onSuccess: (policy) => cache.setQueryData(key, policy),
    onSettled: () => cache.invalidateQueries({ queryKey: key }),
  });
}

/** Switching back on after a failure. Clears `stopped` in the same breath. */
export function useResumeSwitching(workspaceId: string | undefined) {
  const cache = useQueryClient();
  const key = limitPolicyKey(workspaceId ?? "");
  return useMutation({
    mutationFn: () => resumeLimitPolicy(workspaceId as string),
    onSuccess: (policy) => cache.setQueryData(key, policy),
  });
}

/** A saved set's name, for a set that was saved without one. */
export const selectionName = (s: SavedSelection, n: number): string =>
  s.name?.trim() || `${n === 1 ? "1 plan" : `${n} plans`}`;
