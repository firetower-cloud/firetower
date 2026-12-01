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
 * The server's half of the strings it owns.
 *
 * Rust wraps long literals with a trailing `\` that eats the newline and the
 * indent after it, so the source does not hold the sentence contiguously. Put
 * back together, it does — and that is what is compared, rather than a second
 * transcription of it in a Rust test and a third one here.
 */
const SERVER = readFileSync(
  new URL("../../../../crates/ft-server/src/projects.rs", import.meta.url),
  "utf8",
).replace(/\\\r?\n\s*/g, "");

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
  "picker.refused": [["{project}", "{there}", "{here}"]],
  /* Both roots a project can be in. §07 declares the pair and each is
     drawn in its own case: your own space, and a directory. */
  "picker.scope": [[null], ["{Directory}"]],
  "form.duplicate": [["{name}"]],
  "form.duplicateIn": [["{Directory}", "{name}"]],
  /* `carries` has no zero branch: an empty project moving is only the
     project moving, and the caller draws nothing. */
  "filing.carries": [["{n}", "{Directory}"], [1, "{Directory}"]],
  "filing.carriesBack": [["{n}"], [1]],
  "filing.inTheWay": [["{workspace}", "{mine}"]],
  "chip.set": [["{project}"]],
  "workspace.takeOut": [["{project}"]],
  "filing.leaving": [["{project}", "{Directory}"]],
  "remove.title": [["{project}"]],
  "remove.body": [["{n}"], [1], [0]],
  "rail.fold": [["{project}"]],
  "rail.unfold": [["{project}"]],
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

/**
 * The ones the server says too, held to the same words.
 *
 * **Both halves existed and neither knew about the other.** The duplicate-name
 * refusal was transcribed once in `copy.ts` and again in a Rust test, which is
 * two copies that can drift and a build that goes green either way. The D3
 * refusal had no client-side half at all until the rail started drawing it —
 * so a sentence a person reads was in no string table and under no test.
 *
 * Rust builds both with `format!`, so what is comparable is the fixed text
 * around the holes. Each fragment long enough to be a sentence has to appear
 * in `projects.rs`; the placeholders are what the two sides fill differently.
 */
describe("the ones the server says as well", () => {
  const fixed = (text: string) =>
    text
      .split(/\{[a-z]+\}/i)
      .map((part) => part.trim())
      .filter((part) => part.length > 8);

  it.each([
    ["form.duplicate", COPY.form.duplicate("{name}")],
    ["form.duplicateIn", COPY.form.duplicateIn("{Directory}", "{name}")],
    ["picker.refused", COPY.picker.refused("{project}", "{there}", "{here}")],
    ["filing.inTheWay", COPY.filing.inTheWay("{workspace}", "{mine}")],
  ])("%s says what projects.rs says", (_name, text) => {
    const parts = fixed(text);
    expect(parts.length).toBeGreaterThan(0);
    for (const part of parts) expect(SERVER).toContain(part);
  });
});
