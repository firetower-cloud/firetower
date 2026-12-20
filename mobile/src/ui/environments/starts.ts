/**
 * What a project starts its sessions with, decided the way the server decides
 * it.
 *
 * Pure, so it can be checked without a screen — which is how it is checked,
 * because `vitest.config.ts` stubs the renderer out and collects `src/**` and
 * `*.test.ts` only. It is also the half that has to agree with
 * `Environments::starting_point`: the client and the server both answer this
 * question, and a rule stated twice has to be held to one answer.
 *
 * **Three answers, not an `Option`.** The server's own `Starts` enum takes
 * that shape and its docblock says why: *"A project pointing at an environment
 * the asker cannot read has to be told apart from a project pointing at none:
 * the first is a session that would come up missing the variables and
 * repositories somebody configured it to have, and starting one of those
 * quietly is the failure this whole object exists to prevent."* A client that
 * folded the third into the first would draw *None* over a project whose next
 * session is going to be refused.
 */
import type { Environment, Project } from "~/api/generated/model";

/**
 * The three answers, under the server's own names.
 *
 * `reads` rather than `type`, which is what every discriminated union in this
 * client already calls its tag — `Compute.type` is the generated model's and
 * shadowing that word here would read as a wire field.
 */
export type Starts =
  /** It points at none. The session every project started before environments. */
  | { reads: "nothing" }
  /** This. */
  | { reads: "with"; environment: Environment }
  /** It points at one, and this person cannot read it. */
  | { reads: "unreadable" };

/**
 * `u/kevin/acme_production` → `u/kevin`. The first two labels and nothing else.
 *
 * `subpath(path, 0, 2)` on the server, and a port of the desk's own
 * `permissionRoot` in `ui/config/environments/rules.ts`, which is the one
 * place either client writes this down.
 */
export function permissionRoot(path: string): string {
  return path.split("/").slice(0, 2).join("/");
}

/**
 * Which of the three this project is in.
 *
 * **D3 is re-asserted rather than trusted**, exactly as `starting_point` does
 * it and for the reason that function gives: the pointer was checked against
 * both paths when it was written and `Access::transfer` clears it from either
 * end, so asking again costs one comparison and means a pointer that survived
 * a route nobody has thought of yet still cannot hand a project an environment
 * from another permission root.
 *
 * @param project the project, or `null` when there is not one — no project
 *   chosen on the home's shelf, or one that went away while somebody was
 *   looking at it. The server answers `Nothing` for "no such project as far as
 *   this person is concerned" and this agrees with it rather than making the
 *   two callers each write the same guard.
 * @param environments every environment this person can see. `listEnvironments`
 *   returns what is visible to the asker and nothing else, so a pointer with no
 *   row in it is the `Viewer` half of the server's second query, answered from
 *   what the screen already has in hand.
 */
export function startsWith(project: Project | null, environments: Environment[]): Starts {
  const pointer = project?.environmentId;
  if (!project || !pointer) return { reads: "nothing" };

  const found = environments.find((e) => e.id === pointer);
  if (!found) return { reads: "unreadable" };
  if (permissionRoot(found.path) !== permissionRoot(project.path)) {
    return { reads: "unreadable" };
  }
  return { reads: "with", environment: found };
}

/**
 * Where the file lands, one line per repository.
 *
 * The consequence of the path rather than a sentence claiming it — the desk's
 * `landsIn`, which is the same join the worker makes: the repository's checkout
 * and then the path inside it.
 */
export function landsIn(repos: string[], path: string): string[] {
  const file = path.trim();
  return repos.map((repo) => `${repo}/${file}`);
}

/**
 * `r_01…` → `acme/web`. A row says the name, never the id.
 *
 * In the environment's own checkout order, which is the order the server
 * stores and the order a session checks them out in.
 */
export function slugsOf(environment: Environment, repos: { id: string; slug: string }[]): string[] {
  const by = new Map(repos.map((r) => [r.id, r.slug]));
  return environment.repos.map((id) => by.get(id) ?? id);
}
