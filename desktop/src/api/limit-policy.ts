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
 * Hand-written rather than generated: the endpoints are being built to
 * `CONTRACT.md` in parallel, so this is the client's half of that contract
 * and `orval` will replace it when the spec carries them.
 */
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { http } from "~/client/http";

/** Who sorts the plans. `smart` and `manual` run the same list. */
export type LimitMode = "smart" | "manual" | "ask";

/** A saved set of plans, per workspace. Naming one is optional. */
export type SavedSelection = { id: string; name: string; accountIds: string[] };

/** A switch that failed for real, as opposed to a host that blinked. */
export type Stopped = {
  /** Null when the switch failed before any plan was tried. */
  accountId: string | null;
  at: string;
};

export type LimitPolicy = {
  mode: LimitMode;
  /** The authorised accounts. The boundary. Order is irrelevant here. */
  selection: string[];
  /** Meaningful only under `manual`; a subset of `selection`. */
  order: string[];
  /** False after a genuine switch failure, never after a transient one. */
  switchingEnabled: boolean;
  stopped: Stopped | null;
  selections: SavedSelection[];
};

/** What a workspace with no answer yet is drawn as: Smart over nothing. */
export const NO_POLICY: LimitPolicy = {
  mode: "smart",
  selection: [],
  order: [],
  switchingEnabled: true,
  stopped: null,
  selections: [],
};

const at = (workspaceId: string) => `/api/v1/workspaces/${workspaceId}/limit-policy`;
export const limitPolicyKey = (workspaceId: string) => ["limit-policy", workspaceId];

export function useLimitPolicy(workspaceId: string | undefined) {
  return useQuery({
    queryKey: limitPolicyKey(workspaceId ?? ""),
    queryFn: () => http<LimitPolicy>(at(workspaceId as string)),
    enabled: !!workspaceId,
    /* The server changes this under us — a switch that fails writes `stopped`
       with nobody at the keyboard — so it is polled at the rate the account
       state beside it already is. */
    refetchInterval: 5000,
  });
}

/** A partial update. Everything on the policy is independently settable. */
export const saveLimitPolicy = (workspaceId: string, patch: Partial<LimitPolicy>) =>
  http<LimitPolicy>(at(workspaceId), { method: "PUT", body: JSON.stringify(patch) });

/** Switching back on after a failure: clears `stopped` in the same breath. */
export const resumeSwitching = (workspaceId: string) =>
  http<LimitPolicy>(`${at(workspaceId)}/resume`, { method: "POST" });

/**
 * Saving with no Save button.
 *
 * The order control and the ticks both act on the spot — the prototype is
 * explicit that ticking *is* the consent and that order saves on each move —
 * so every write goes through here, which writes the answer into the cache so
 * the menu does not flicker back to the old value while the request is out.
 */
export function useSaveLimitPolicy(workspaceId: string | undefined) {
  const cache = useQueryClient();
  return useMutation({
    mutationFn: (patch: Partial<LimitPolicy>) => saveLimitPolicy(workspaceId as string, patch),
    onSuccess: (policy) => cache.setQueryData(limitPolicyKey(workspaceId ?? ""), policy),
    onSettled: () => cache.invalidateQueries({ queryKey: limitPolicyKey(workspaceId ?? "") }),
  });
}

export function useResumeSwitching(workspaceId: string | undefined) {
  const cache = useQueryClient();
  return useMutation({
    mutationFn: () => resumeSwitching(workspaceId as string),
    onSuccess: (policy) => cache.setQueryData(limitPolicyKey(workspaceId ?? ""), policy),
  });
}
