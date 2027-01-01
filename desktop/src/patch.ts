/**
 * Reading a unified patch, as git printed it.
 *
 * `session_diff` hands back the hunks verbatim. Two things were wanted from
 * them: the lines to draw in the inspector, and the line numbers in the file
 * as it now stands that were added — so an open file can show its own edits.
 *
 * ## `fromPatch` has no caller in the interface, and that is on purpose
 *
 * The inspector's Diff tab was the only one, and it has been removed — the
 * owner asked for it, and allowed the API to stay so that putting a diff
 * surface back is not a rewrite. `api/ship.ts` is kept for the same reason
 * and says so in the same way; this note exists because an unused export
 * with nothing attached to it is what the next person deletes without
 * knowing whether they should.
 *
 * **What it is worth keeping for is not the fifteen lines.** It is the two
 * answers that are easy to get wrong and are pinned in `patch.test.ts`: which
 * header lines are dropped rather than drawn as context — there are eleven
 * of them, including the rename and mode pairs — and a binary file, where git
 * prints a sentence instead of hunks and the naive reading turns it into a
 * row of code. Rewritten from scratch both would be rediscovered by somebody
 * looking at a wrong-looking diff.
 *
 * `addedLines` and `removedLines` below are live: `FileTab` draws an open
 * file's gutter from them.
 */

/** The patch as lines with a kind. Headers become context so they still read. */
export function fromPatch(patch: string): [string, string][] {
  return patch
    .replace(/\n$/, "")
    .split("\n")
    .filter((l) => !/^(diff --git|index |--- |\+\+\+ |new file mode|deleted file mode|old mode|new mode|similarity index|rename from|rename to)/.test(l))
    .map((l): [string, string] => {
      if (l.startsWith("@@")) return ["hunk", l];
      if (l.startsWith("+")) return ["add", l.slice(1)];
      if (l.startsWith("-")) return ["del", l.slice(1)];
      return ["ctx", l.replace(/^ /, "")];
    });
}

/** Line numbers, in the new file, of every line the patch added. */
export function addedLines(patch: string): Set<number> {
  const out = new Set<number>();
  let at = 0;
  for (const l of patch.split("\n")) {
    const hunk = /^@@ -\d+(?:,\d+)? \+(\d+)(?:,\d+)? @@/.exec(l);
    if (hunk) {
      at = Number(hunk[1]);
      continue;
    }
    if (at === 0) continue;
    if (l.startsWith("+")) {
      out.add(at);
      at++;
    } else if (l.startsWith("-") || l.startsWith("\\")) {
      // A removed line takes no room in the new file; "\ No newline" is not a line.
    } else {
      at++;
    }
  }
  return out;
}

/**
 * The lines the patch removed, keyed by the line in the new file they sat
 * before — so a file can show what was there, in place, the way the diff
 * does. Lines removed at the very end key to one past the last line.
 */
export function removedLines(patch: string): Map<number, string[]> {
  const out = new Map<number, string[]>();
  let at = 0;
  let pending: string[] = [];
  const flush = () => {
    if (pending.length === 0) return;
    out.set(at, [...(out.get(at) ?? []), ...pending]);
    pending = [];
  };
  for (const l of patch.split("\n")) {
    const hunk = /^@@ -\d+(?:,\d+)? \+(\d+)(?:,\d+)? @@/.exec(l);
    if (hunk) {
      flush();
      at = Number(hunk[1]);
      continue;
    }
    if (at === 0) continue;
    if (l.startsWith("-")) pending.push(l.slice(1));
    else if (l.startsWith("\\")) continue;
    else {
      flush();
      at++;
    }
  }
  flush();
  return out;
}
