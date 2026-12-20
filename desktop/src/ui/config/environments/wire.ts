/**
 * The one place this feature names the API. **Temporary, by construction.**
 *
 * The HTTP endpoints are being written on `agent/shared-environments-projects-eng-endpoints`
 * in parallel with these screens, so `just gen` has not produced
 * `~/api/generated/environments/` yet. Rather than block, the screens were
 * built against the shape the data layer already fixes — the `Environment`,
 * `NewEnvironment` and `EnvironmentEdit` structs in
 * `crates/ft-server/src/environments.rs`, merged in `68cff69d` — and every
 * reference to it is funnelled through this file.
 *
 * **When that branch lands, this file is deleted**, the types below come from
 * `~/api/generated/model` and the hooks from `~/api/generated/environments/environments`.
 * The components do not import from here at all: they take data and callbacks,
 * and `Environments.tsx` and `EnvironmentSection.tsx` are the only callers. That
 * is what makes the swap a change to three files instead of a dozen.
 *
 * The types are declared `type`, not `interface`, and nothing exports a name
 * the generator will also export from `~/api/generated/model`, so there is no
 * ambient collision while both exist.
 *
 * ## Nothing is switched off while it waits
 *
 * An earlier draft had a `ready` flag that short-circuited every read, so the
 * screens drew *Can't reach this Firetower* until the endpoints existed — which
 * is a sentence about the network and would have been false. The requests go
 * out instead. **A control plane with no such route answers 404**, `trouble()`
 * reads that as `error`, and `Rows` draws *That did not load* with a retry.
 *
 * That is honest now and it is the same path that runs later for a real reason:
 * this app talks to several servers and one of them can be older than it is.
 * There is no second code path to delete, and no flag that could be left on.
 */
import {
  useMutation,
  useQuery,
  useQueryClient,
  type UseMutationResult,
} from "@tanstack/react-query";
import { http, type ApiError } from "~/client/http";
/**
 * **Already generated, and already not repository-specific.** A repository's
 * variables and an environment's are the same thing in the same vault, written
 * through the same shape — so these three are imported rather than mirrored,
 * and they are the part of this file that survives the swap.
 *
 * `NewEnv.dotenv` is why nothing here parses a paste: *"parsed here rather than
 * in a browser: quoting is where this goes wrong, and there should be one
 * implementation of it."* The raw text goes up and `ft_core::dotenv::parse`
 * reads it. `rules.ts` reads the names for the preview and nothing else.
 */
import type { NewEnv, StoredEnv } from "~/api/generated/model";
import { trouble, why, type Trouble } from "~/data";

/**
 * An environment, as the list reads it.
 *
 * Mirrors `environments::Environment` field for field, including the two things
 * that are easy to get wrong: `variables` is **names** and never values, and
 * what it may be changed by is **`mayAdminister` rather than `mayWrite`** —
 * everything writable here is executable in somebody else's session, so the
 * level is `admin`, and a field called `mayWrite` beside a project's `mayWrite`
 * would read as the same question answered at the same level.
 */
export type WireEnvironment = {
  id: string;
  /** Slashes on the wire: `d/backend/acme_production`. */
  path: string;
  name: string;
  description?: string | null;
  /** What runs before the agent does, or nothing. */
  setup?: string | null;
  /** Where the variables are written inside the workspace, or nothing. */
  envFile?: string | null;
  /** The repositories it brings, in checkout order. */
  repos: string[];
  /**
   * The variables it sets, **by name**.
   *
   * Names, never values, and a list rather than a count. The list is what the
   * project's own section draws — the reader there is deciding whether this is
   * the right bundle, so it wants `NODE_ENV, DATABASE_URL, …` and not `4
   * variables` — and the row's `4 variables` is this list's length. A count
   * beside the list could disagree with it; one field cannot.
   *
   * It matches `Repo.env`, which is the same thing one level down.
   *
   * **There is no route that returns a value and nothing here expects one.**
   * The server holds itself to that with a test over the serialized body rather
   * than over the field, so a value-bearing field added later goes red there.
   * On this side the guarantee is the type: a `string[]` has nowhere to put
   * one.
   */
  variables: string[];
  /** How many projects point at it, counted through what the reader can see. */
  projects: number;
  /** Whether they may change any of it: the script, the variables, the name. */
  mayAdminister: boolean;
  createdAt: string;
  updatedAt: string;
};

/** What creating one takes. The directory is inherited, never asked for. */
export type WireNewEnvironment = {
  name: string;
  description?: string | null;
  /**
   * Which directory to file it in. **Omitted for your own space.**
   *
   * Born there rather than made and then moved: an environment's path is its
   * identity and names are unique per root, so creating one in the wrong place
   * and transferring it would check the name against a root it was never meant
   * to be in. This is what the path preview under the Name field is previewing.
   */
  directoryId?: string;
};

/** What an edit may change. Not the path, and not the repositories. */
export type WireEnvironmentEdit = {
  name: string;
  description?: string | null;
  setup?: string | null;
  envFile?: string | null;
};

const base = "/api/v1/environments";

export const listEnvironmentsKey = () => [base] as const;
export const oneEnvironmentKey = (id: string) => [`${base}/${id}`] as const;
/**
 * A feed in the shape `bits.tsx`'s `Rows` and `Section` take, plus the way to
 * ask again.
 *
 * `refetch` is here because both of them draw a retry for the `error` state and
 * neither can produce one on its own. A screen that says *That did not load*
 * and offers nothing is a screen somebody has to reload the app to leave.
 */
export type Feed<T> = {
  data: T;
  loading: boolean;
  error: string | null;
  trouble: Trouble | null;
  refetch: () => void;
};

export function useEnvironments(): Feed<WireEnvironment[]> {
  const q = useQuery({
    queryKey: listEnvironmentsKey(),
    queryFn: ({ signal }) => http<WireEnvironment[]>(base, { signal }),
  });
  return {
    data: q.data ?? [],
    loading: q.isPending,
    error: q.error ? why(q.error) : null,
    trouble: trouble(q.error),
    refetch: () => void q.refetch(),
  };
}

export function useEnvironment(id: string | null): Feed<WireEnvironment | null> {
  const q = useQuery({
    queryKey: oneEnvironmentKey(id ?? ""),
    queryFn: ({ signal }) => http<WireEnvironment>(`${base}/${id}`, { signal }),
    enabled: !!id,
  });
  return {
    data: q.data ?? null,
    loading: !!id && q.isPending,
    error: q.error ? why(q.error) : null,
    trouble: trouble(q.error),
    refetch: () => void q.refetch(),
  };
}

type Mutation<A> = UseMutationResult<unknown, ApiError, A, unknown>;

/**
 * Everything that writes, on one object.
 *
 * One hook rather than six, because every one of them invalidates the same two
 * keys and a caller that forgets one leaves a row stale on another screen.
 */
export function useEnvironmentWrites(id: string | null) {
  const cache = useQueryClient();
  /**
   * **Both reads, after every write.** The names live on the environment
   * itself, so writing a variable changes the list's row as well as this page —
   * which is why there is one `refresh` rather than one per mutation.
   */
  const refresh = async () => {
    await cache.invalidateQueries({ queryKey: listEnvironmentsKey() });
    if (id) await cache.invalidateQueries({ queryKey: oneEnvironmentKey(id) });
  };

  const create: Mutation<WireNewEnvironment> = useMutation({
    mutationFn: (body: WireNewEnvironment) =>
      http<WireEnvironment>(base, { method: "POST", body: JSON.stringify(body) }),
    onSuccess: refresh,
  });
  const edit: Mutation<WireEnvironmentEdit> = useMutation({
    mutationFn: (body: WireEnvironmentEdit) =>
      http<WireEnvironment>(`${base}/${id}`, { method: "PATCH", body: JSON.stringify(body) }),
    onSuccess: refresh,
  });
  const setRepos: Mutation<string[]> = useMutation({
    mutationFn: (repos: string[]) =>
      http<void>(`${base}/${id}/repos`, { method: "PUT", body: JSON.stringify({ repos }) }),
    onSuccess: refresh,
  });
  /**
   * One typed in, or a whole file pasted. **One route, because they are the
   * same thing arriving in two shapes** — `NewEnv`'s own words.
   */
  const putVariables: Mutation<NewEnv> = useMutation({
    mutationFn: (body: NewEnv) =>
      http<StoredEnv>(`${base}/${id}/env`, { method: "PUT", body: JSON.stringify(body) }),
    onSuccess: refresh,
  });
  const dropVariable: Mutation<string> = useMutation({
    mutationFn: (name: string) =>
      http<void>(`${base}/${id}/env/${encodeURIComponent(name)}`, { method: "DELETE" }),
    onSuccess: refresh,
  });
  const remove: Mutation<void> = useMutation({
    mutationFn: () => http<void>(`${base}/${id}`, { method: "DELETE" }),
    onSuccess: refresh,
  });

  return { create, edit, setRepos, putVariables, dropVariable, remove };
}

/**
 * Which environment a project starts with.
 *
 * `select` and `deselect` on the server. One project points at zero or one, so
 * clearing it needs no name.
 */
/**
 * Which environment a project points at, off the project.
 *
 * **A widening, and the only one in this file.** `projects.environment_id`
 * shipped with the data layer and the endpoints branch returns it as
 * `Project.environmentId`; the generated `Project` here does not carry it yet,
 * so this reads it without asserting the generated type already has it.
 *
 * `wire.test.ts` fails the moment the generated model does carry it, which is
 * what stops this being left behind: the rebase cannot go green until the field
 * is read directly and this is deleted.
 */
export function environmentOf(project: object): string | null {
  return (project as { environmentId?: string | null }).environmentId ?? null;
}

export function useProjectEnvironment(projectId: string) {
  const cache = useQueryClient();
  const refresh = () => cache.invalidateQueries();
  const point: Mutation<string | null> = useMutation({
    mutationFn: (environmentId: string | null) =>
      environmentId === null
        ? http<void>(`/api/v1/projects/${projectId}/environment`, { method: "DELETE" })
        : http<void>(`/api/v1/projects/${projectId}/environment`, {
            method: "PUT",
            body: JSON.stringify({ environmentId }),
          }),
    onSuccess: refresh,
  });
  return point;
}
