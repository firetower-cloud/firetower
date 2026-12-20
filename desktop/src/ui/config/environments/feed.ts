/**
 * The generated client, in the shape `bits.tsx` reads.
 *
 * **What is left of `wire.ts`, which this replaces.** While the endpoints were
 * being written in parallel this file mirrored the Rust by hand; it does not
 * any more. Every type below is `~/api/generated/model`'s and every call is
 * `~/api/generated/environments/environments`'s. What is still here is the one
 * thing the generator does not produce: the `{ data, loading, error, trouble,
 * refetch }` record that `Rows`, `Section` and `Trouble` take, which `~/data`
 * builds the same way for repositories, trackers and directories.
 *
 * `~/data` is where this would live if environments were read on more than one
 * screen. They are read on two, both in this folder, so it is here — beside
 * them and not in the module every screen imports.
 */
import { useQueryClient } from "@tanstack/react-query";
import {
  getListEnvironmentsQueryKey,
  getOneEnvironmentQueryKey,
  useListEnvironments,
  useOneEnvironment,
} from "~/api/generated/environments/environments";
import type { Environment } from "~/api/generated/model";
import { trouble, why, type Trouble } from "~/data";

/** A feed in the shape `bits.tsx`'s `Rows` and `Section` take, plus the retry. */
export type Feed<T> = {
  data: T;
  loading: boolean;
  error: string | null;
  trouble: Trouble | null;
  /**
   * `Rows` and `Trouble` both draw a *Try again* for the `error` state and
   * neither can produce one on its own. A screen that says *That did not load*
   * and offers nothing is one somebody has to reload the app to leave.
   */
  refetch: () => void;
};

export function useEnvironments(): Feed<Environment[]> {
  const q = useListEnvironments();
  return {
    data: q.data ?? [],
    loading: q.isPending,
    error: q.error ? why(q.error) : null,
    trouble: trouble(q.error),
    refetch: () => void q.refetch(),
  };
}

export function useEnvironment(id: string | null): Feed<Environment | null> {
  const q = useOneEnvironment(id ?? "", { query: { enabled: !!id } });
  return {
    data: q.data ?? null,
    loading: !!id && q.isPending,
    error: q.error ? why(q.error) : null,
    trouble: trouble(q.error),
    refetch: () => void q.refetch(),
  };
}

/**
 * Both reads, after any write.
 *
 * **The names live on the environment itself**, so writing a variable changes
 * the list's row — `4 variables` — as well as the page it was written on. One
 * function rather than a `queryKey` at each call site, because a caller that
 * names only the one it is looking at leaves the other stale.
 */
export function useRefreshEnvironments(id?: string | null) {
  const cache = useQueryClient();
  return async () => {
    await cache.invalidateQueries({ queryKey: getListEnvironmentsQueryKey() });
    if (id) await cache.invalidateQueries({ queryKey: getOneEnvironmentQueryKey(id) });
  };
}
