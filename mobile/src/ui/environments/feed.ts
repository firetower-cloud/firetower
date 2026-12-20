/**
 * The generated client, in the shape a screen here reads.
 *
 * `~/data` is where this would live if environments were read on more than one
 * screen. They are read on one, beside this file, so it is here — which is the
 * call the desk's own `feed.ts` made for the same reason, with two.
 *
 * The only thing the generator does not produce is `Feed` — the
 * `{ data, loading, error }` record every screen in this client takes — and
 * `~/data` builds the same record the same way for repositories, projects and
 * the rest.
 */
import { useListEnvironments } from "~/api/generated/environments/environments";
import type { Environment } from "~/api/generated/model";
import { why, type Feed } from "~/data";

export function useEnvironments(): Feed<Environment[]> & { refetch: () => void } {
  const q = useListEnvironments();
  return {
    data: q.data ?? [],
    loading: q.isPending,
    error: q.error ? why(q.error) : null,
    /* Pull down to read it again. Every list in this client that can be wrong
       has one, and a screen that cannot be refreshed is one somebody has to
       leave and come back to. */
    refetch: () => void q.refetch(),
  };
}
