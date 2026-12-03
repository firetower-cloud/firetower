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
  getDefaultLimitPolicyQueryKey,
  getLimitPolicyQueryKey,
  resumeLimitPolicy,
  setDefaultLimitPolicy,
  setLimitPolicy,
  useDefaultLimitPolicy as useGeneratedDefaultLimitPolicy,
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

/** A saved set's name, for a set that was saved without one. */
export const selectionName = (s: SavedSelection, n: number): string =>
  s.name?.trim() || `${n === 1 ? "1 plan" : `${n} plans`}`;

/* ── what the next workspace will be started with ─────────────────────── */

/**
 * The remembered default: a **different question** from every other hook
 * here, which is why it is a different endpoint.
 *
 * Those act on a workspace that exists. This is what the next one gets, read
 * at exactly one moment — when a workspace is created without a policy — and
 * never consulted again. A second answer that could disagree with the
 * workspace's own would be the inherited-and-overridable value
 * `docs/delegation.md` forbids.
 *
 * **`null` is a real answer**: this person has never said. The generated
 * signature says `Policy` because the handler's `Option<Policy>` lost its
 * optionality in the schema, so it is read as nullable here rather than
 * trusted — see `seededDefault` for what is drawn instead.
 */
export function useDefaultLimitPolicy() {
  return useGeneratedDefaultLimitPolicy<Policy | null>({
    query: { select: (policy) => policy ?? null },
  });
}

/**
 * What a new workspace will actually be started with, remembered or not.
 *
 * With no remembered row the server seeds Smart over every plan this person
 * can spend, and there is no endpoint that answers *what would that be* — so
 * the bar computes it from the accounts it already has in hand, which is the
 * only way to show somebody the policy before it exists.
 *
 * **Not a second definition of anything.** It mirrors one documented line of
 * `Limits::ensure` and is used for display, where the alternative is a bar
 * that says nothing on the one screen the prototype asks it to speak on.
 */
export const seededDefault = (remembered: Policy | null, spendable: string[]): Policy =>
  remembered ?? { ...NO_POLICY, selection: spendable };

/**
 * Remember what to start the next workspace with.
 *
 * **Only the new-workspace bar calls this.** Setting a policy on a workspace
 * that already exists deliberately does not, and that difference is the whole
 * of what the two surfaces are for — one says `Kept for new workspaces` and
 * the other says nothing, because it changes this workspace and only this one.
 */
export function useSaveDefaultLimitPolicy() {
  const cache = useQueryClient();
  return useMutation({
    mutationFn: (data: PolicyEdit) => setDefaultLimitPolicy(data),
    onSuccess: (policy) => cache.setQueryData(getDefaultLimitPolicyQueryKey(), policy),
    onSettled: () => cache.invalidateQueries({ queryKey: getDefaultLimitPolicyQueryKey() }),
  });
}

export { getDefaultLimitPolicyQueryKey as defaultLimitPolicyKey };
