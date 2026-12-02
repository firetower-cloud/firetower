/**
 * Which names a project has to be unique among, and whose they are.
 *
 * Names are unique **within a permission root** rather than across the
 * organisation: `subpath(path, 0, 2)` is the whole of who can reach a thing,
 * and two people each having an `Acme` in their own space is the ordinary case
 * rather than a collision. `projects_by_name` is the index that enforces it and
 * `crates/ft-server/src/projects.rs` is what refuses; this is the half that
 * lets a form say so while somebody is still typing.
 *
 * **The client asks what it already knows, rather than inventing a rule.** It
 * reads the list the screen is holding and compares it the way the index does.
 * The server is still what decides — §8 of `docs/paths-and-ownership.md` is a
 * list of what happens when a screen works out for itself what the server
 * decides, and the defence here is that both sides say the same sentence, so a
 * race is answered with the sentence somebody was already reading.
 */
import type { Project } from "~/api/generated/model";
import type { Workspace } from "~/api/workspaces";
import { rootOf } from "~/filing";

/** `u/kevin/acme` → `u/kevin`. The first two labels and nothing else. */
export function permissionRoot(path: string): string {
  return rootOf(path).join("/");
}

/**
 * Whether this root already holds a project of this name.
 *
 * `except` is the project being edited, which does not collide with itself:
 * saving a description without touching the name must not refuse.
 */
export function duplicateIn(
  projects: Project[],
  root: string,
  name: string,
  except?: string,
): boolean {
  const typed = name.trim().toLowerCase();
  if (!typed) return false;
  return projects.some(
    (p) =>
      p.id !== except &&
      permissionRoot(p.path) === root &&
      p.name.trim().toLowerCase() === typed,
  );
}

/**
 * Which projects this workspace may actually join.
 *
 * **D3, asked rather than guessed.** A workspace may only join a project
 * filed under its own permission root, and `assign` in
 * `crates/ft-server/src/projects.rs` is what refuses the rest. The client asks
 * the same question *before* drawing the control, because one that is offered
 * and refused reads as a broken button rather than as a rule — which is the
 * failure `~/filing`'s `mayMove` exists because of, and §8 of
 * `docs/paths-and-ownership.md` is a list of.
 *
 * A workspace filed in Backend is offered Backend's projects and not yours,
 * and the picker's heading names which scope it is showing rather than
 * refusing after the fact. Where that root holds no projects the list is
 * empty and the panel says which kind of empty it is.
 *
 * `AddWorkspaces` on the project's own page scopes the other direction of the
 * same rule; this is the half a workspace asks.
 */
export function joinableBy(projects: Project[], path: string): Project[] {
  const root = permissionRoot(path);
  return projects.filter((p) => permissionRoot(p.path) === root);
}

/**
 * When each project was last worked in, by project id.
 *
 * **A4 is about the workspaces, not the project row.** A project's own
 * `updatedAt` moves when somebody renames or describes it, which is rare and
 * is not what "the project you are working in" means. What orders this list is
 * the last thing that happened *inside* it.
 *
 * **A run that has ended is not recent work, and the rule lives here rather
 * than in each caller.** The rail filtered ended runs out before grouping and
 * the composer's shelf did not, so a project whose only recent work had since
 * finished sorted high in one list and low in the other, in the same window,
 * at the same moment. Asking it once means whatever list is handed in gets the
 * same answer.
 */
export function latestIn(places: Workspace[]): Map<string, string> {
  const latest = new Map<string, string>();
  for (const place of places) {
    for (const run of place.runs) {
      if (!run.projectId || run.status === "Ended") continue;
      const held = latest.get(run.projectId);
      if (!held || run.updatedAt > held) latest.set(run.projectId, run.updatedAt);
    }
  }
  return latest;
}

/**
 * Most recently worked in first, and a project nobody has worked in last.
 *
 * **A4.** The project you are working in rises to the top with nothing to
 * maintain, which is why there is no pinning concept: a pinned list is a thing
 * somebody has to keep, and this answers the same question for free.
 *
 * **A5** is the tail of it: a project with no workspaces still appears, and
 * sorts last whatever its own clock says. You make one before you fill it, and
 * one that vanished until it had something in it would be baffling at the
 * moment somebody had just made it.
 *
 * `latest` is what [`latestIn`] built. Without it this falls back to the
 * project's own clock, which is the right answer for a caller that is not
 * holding the workspaces — wrong order is better than no list.
 */
export function byActivity(projects: Project[], latest?: Map<string, string>): Project[] {
  const at = (p: Project) => latest?.get(p.id) ?? null;
  return projects.slice().sort((a, b) => {
    const [x, y] = [at(a), at(b)];
    /* Nulls last, which is both "never worked in" and "nothing in it". */
    if (!x !== !y) return x ? -1 : 1;
    if (x && y && x !== y) return y.localeCompare(x);
    if ((a.workspaces === 0) !== (b.workspaces === 0)) return a.workspaces === 0 ? 1 : -1;
    return b.updatedAt.localeCompare(a.updatedAt);
  });
}
