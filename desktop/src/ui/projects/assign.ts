/**
 * Putting a workspace in a project, taking it out, and keeping what the server
 * said when it refused.
 *
 * **One function, because there were two and only one of them caught.** The
 * project page wrapped its call and drew the message; the rail's row did not,
 * so a refusal rejected into `void` — the menu closed, nothing was filed,
 * nothing was drawn, and the only way to find out was to open the console.
 * `~/filing`'s own note is about the same shape of bug told four times.
 *
 * The refusal this exists for is D3's: a workspace may only join a project
 * filed under its own permission root, and `assign` in
 * `crates/ft-server/src/projects.rs` answers with the sentence that says which
 * two places disagree. `joinableBy` in `./scope` means the UI does not offer
 * that choice — but a list read a moment ago, or somebody moving the workspace
 * in another window, still can, and a swallowed refusal is what made the first
 * one invisible.
 *
 * One call for both directions: a workspace is in zero or one project, so
 * "out" is a value the field can have rather than a second verb.
 */
import { setProject } from "~/api/generated/sessions/sessions";
import { why } from "~/data";

export async function assign(
  /** The run whose workspace is being filed — `place.runs[0].id`. */
  run: string,
  into: string | null,
  /** Where the screen puts a refusal, and what clears it before trying. */
  say: (trouble: string | null) => void,
  /** What to re-read once it worked. */
  refresh: () => Promise<unknown>,
): Promise<void> {
  say(null);
  try {
    await setProject(run, { projectId: into });
    await refresh();
  } catch (e) {
    say(why(e));
  }
}
