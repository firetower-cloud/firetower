/**
 * Every string in `copy.ts`, found in the approved prototype.
 *
 * **The check that was there compared `COPY` to inline literals**, which is a
 * second transcription of the same table and can only ever catch a string that
 * changes in `copy.ts`. It is structurally incapable of catching a word that
 * was never the prototype's — an invented label, a reworded one, a sentence
 * borrowed from another screen — because nothing in the test has ever read the
 * prototype. This does.
 *
 * `docs/prototypes/projects/index.html` is the approved prototype, kept beside
 * the other approved prototypes so this can run where it matters rather than
 * only on the machine the artifact happens to be on. §07 is its string table
 * and the rest of it is every screen those strings are drawn on, so containment
 * in the file is containment in the contract.
 *
 * **It is one direction, and that is deliberate.** A §07 row with no `COPY`
 * member is a missing *element*, which is a conformance question and not a
 * copy one — `home-project-none` was declared, built and drawn with a string
 * `copy.ts` already had. What this catches is the other way round: a string on
 * screen that the prototype never approved.
 *
 * The functions are called with the prototype's own placeholders, so what is
 * compared is the sentence as §07 writes it rather than a sentence with a
 * fixture's name in it. A function with no arguments declared here fails, so a
 * new one cannot quietly opt out.
 */
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { COPY } from "~/ui/projects/copy";

const PROTOTYPE = readFileSync(
  new URL("../../../../docs/prototypes/projects/index.html", import.meta.url),
  "utf8",
);

/**
 * What each function member is called with.
 *
 * `page.holds` takes the three numbers §07 prints side by side; everything
 * else takes the placeholder the table itself uses. `remove.body` is handed
 * `{n}` as its count, which falls past its `0` and `1` branches into the one
 * with the number in it — the branch §07 writes as `Its {n} workspaces…`.
 */
const ARGS: Record<string, unknown[][]> = {
  "page.holds": [[7], [1], [0]],
  "form.duplicate": [["{name}"]],
  "chip.set": [["{project}"]],
  "workspace.takeOut": [["{project}"]],
  "one.takeOut": [["{workspace}", "{project}"]],
  "filing.leaving": [["{project}", "{Directory}"]],
  "remove.title": [["{project}"]],
  "remove.body": [["{n}"], [1], [0]],
};

/** Every string `COPY` can put on screen, by the name it is reached through. */
function said(node: unknown, at: string[] = []): [string, string][] {
  const path = at.join(".");
  if (typeof node === "string") return [[path, node]];
  if (typeof node === "function") {
    const args = ARGS[path];
    if (!args) return [[path, `NO ARGUMENTS DECLARED for ${path} in copy.test.ts`]];
    return args.map((a) => [
      `${path}(${a.map(String).join(", ")})`,
      (node as (...rest: unknown[]) => string)(...a),
    ]);
  }
  if (node && typeof node === "object") {
    return Object.entries(node).flatMap(([key, value]) => said(value, [...at, key]));
  }
  return [];
}

const EVERY = said(COPY);

describe("the words, against the prototype itself", () => {
  /** If this is empty the walk is broken and every case below passes vacuously. */
  it("has strings to check", () => {
    expect(EVERY.length).toBeGreaterThan(35);
  });

  it.each(EVERY)("%s is in the prototype", (_name, text) => {
    expect(PROTOTYPE).toContain(text);
  });
});
