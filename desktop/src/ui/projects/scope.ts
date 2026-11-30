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
import type { Directory, Project } from "~/api/generated/model";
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
 * Whose space a root is, in the word a refusal puts in front of "already".
 *
 * `undefined` is your own, which the sentence says as "You". A directory is
 * called what it is called rather than what its slug spells — `d/backend` is
 * `Backend` to everybody reading the screen.
 */
export function whoseRoot(
  root: string,
  directories: Directory[],
  me: { slug: string } | null | undefined,
): string | undefined {
  const [kind, label] = root.split("/");
  if (kind === "u") return label === me?.slug ? undefined : label;
  return directories.find((d) => d.slug === label)?.name ?? label;
}
