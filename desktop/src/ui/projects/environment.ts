/**
 * What the project form needs to draw its third field, and the one write it
 * cannot do itself.
 *
 * **Here rather than at the three call sites**, which is the whole reason the
 * file exists. `ProjectsPage`, `ProjectPage` and `StartComposer` all mount
 * `ProjectForm`, and the environment half of saving one is not the same on
 * both verbs — so without this each of them would carry its own copy of the
 * same four-line rule, and `components/ui/reuse.test.ts` is the record of what
 * happens next.
 *
 * ## The two verbs are two routes, and that is the server's shape
 *
 * **New** — one optional field on `projects::create`, so the project and the
 * pointer land in the same statement or neither does. A `create` then a
 * `select` was the rejected alternative: it buys a failure nobody has words
 * for, where the project exists, the pointer does not, and the sheet is
 * holding a Create button that must not be pressed again.
 *
 * **Edit** — `select` and `deselect`, which already exist and are what the
 * project page calls. Nothing was added for it, and `ProjectEdit` deliberately
 * carries no `environmentId`: a draft handed whole to `change` would put the
 * field on the wire where serde drops it silently, and the pointer would not
 * be saved with nothing on screen to say so. [`withoutEnvironment`] is what
 * keeps that from being possible by accident.
 */
import {
  useCreateEnvironment,
  useDeselectEnvironment,
  useSelectEnvironment,
} from "~/api/generated/environments/environments";
import type { Environment } from "~/api/generated/model";
import { useEnvironments } from "~/ui/config/environments/feed";
import type { Draft } from "~/ui/projects/ProjectForm";

/**
 * The draft as `projects::change` takes it — which is to say, without the
 * field that route has never had.
 *
 * Written as a destructure rather than a delete so that a fourth member added
 * to `Draft` later arrives here automatically instead of being dropped.
 */
export function withoutEnvironment(draft: Draft): { name: string; description?: string } {
  const { environmentId: _ignored, ...rest } = draft;
  return rest;
}

export function useProjectEnvironments() {
  const feed = useEnvironments();
  const creating = useCreateEnvironment();
  const select = useSelectEnvironment();
  const deselect = useDeselectEnvironment();

  return {
    /** Spread onto `ProjectForm`. */
    environments: feed.data,
    environmentsLoading: feed.loading,

    /**
     * Makes one, in the root the form says it has to be in.
     *
     * `directoryId` omitted is the asker's own space, which is the shape
     * `environments::create` already takes.
     */
    onCreateEnvironment: (name: string, directoryId?: string): Promise<Environment> =>
      creating.mutateAsync({ data: { name, ...(directoryId ? { directoryId } : {}) } }),

    /**
     * Point an existing project somewhere, or stop pointing it.
     *
     * **`was` is taken so an untouched edit writes nothing.** Somebody who
     * opens the sheet to fix a typo in a description should not generate a
     * `select` — it is a second request, a second audit line, and a second
     * way for an edit to fail at something the reader never touched.
     *
     * `undefined` is the field never having been answered, which is also
     * nothing to do. See [`Draft`].
     */
    point: async (
      project: string,
      was: string | null | undefined,
      now: string | null | undefined,
    ) => {
      if (now === undefined) return;
      if ((was ?? null) === now) return;
      if (now === null) await deselect.mutateAsync({ id: project });
      else await select.mutateAsync({ id: project, data: { environmentId: now } });
    },
  };
}
