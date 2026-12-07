/**
 * The connection manifest is the whole set, and the whole set is the manifest.
 *
 * `connections.ts` says it holds every word the connection screens say, "in
 * one module rather than spread through the components, so the whole set can
 * be read and replaced at once". That claim went untrue in both directions at
 * once, and neither direction failed anything:
 *
 * * four strings were **declared and not rendered**, left behind when the
 *   form moved on — a free-text provider box became a dropdown and its
 *   placeholder went with it, `Base URL` stopped being optional, and `Test`
 *   stopped being limited to connections with a base URL;
 * * three were **rendered and not declared**, written inline in
 *   `ConnectAccount.tsx` where a copy review never looked: `Choose a
 *   provider`, `Search providers`, and `WHY_FEWER_MODELS`.
 *
 * A manifest that is a subset of the screen is worse than no manifest, because
 * it reads as the set. This is what holds the two together.
 *
 * **Read as text rather than imported**, the way `org-copy-port.test.ts` reads
 * the phone's copy: the question is what is *written in the component*, which
 * a rendered test cannot see and an import would answer about the wrong file.
 *
 * There was a second copy of these strings in `ft_core::connections::copy`,
 * whose doc said it existed so the clients could not drift. Nothing outside it
 * ever referenced a member. A client cannot read Rust and no Rust renders a
 * connection, so it was removed rather than completed — the note where it used
 * to be says so. This test is the mechanism that module claimed to be.
 */
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

const MANIFEST = new URL("./connections.ts", import.meta.url);

/** Every screen that draws a connection, or a word about one. */
const SCREENS = [
  new URL("./ConnectAccount.tsx", import.meta.url),
  new URL("./Agents.tsx", import.meta.url),
  new URL("../RunPicker.tsx", import.meta.url),
];

const read = (at: URL) => readFileSync(at, "utf8");

/** `export const NAME = "literal"`, as `name → the words`. */
function declared(source: string): Map<string, string> {
  const found = new Map<string, string>();
  const pattern = /export const ([A-Z][A-Z0-9_]*) =\s*\n?\s*"((?:[^"\\]|\\.)*)"/g;
  for (const [, name, words] of source.matchAll(pattern)) {
    found.set(name, words.replace(/\\"/g, '"'));
  }
  return found;
}

/** A literal, safe to drop into a pattern. */
const escaped = (words: string) => words.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");

/**
 * The source with its comments gone.
 *
 * A component explaining a string in a comment is not a component rendering
 * it, and this file would otherwise read every such explanation as drift.
 */
const withoutComments = (source: string) =>
  source.replace(/\/\*[\s\S]*?\*\//g, " ").replace(/^\s*\/\/.*$/gm, " ");

/** Every exported name, constants and functions alike. */
function exported(source: string): string[] {
  return [...source.matchAll(/export (?:const|function) ([A-Za-z][A-Za-z0-9_]*)/g)].map(
    ([, name]) => name,
  );
}

describe("the manifest and the screens", () => {
  const manifest = read(MANIFEST);
  const screens = SCREENS.map(read).join("\n");

  it("declares nothing that reaches no screen", () => {
    // The direction that produced `OpenRouter, Anthropic, Groq…`, `— optional`
    // and `Pick a provider instead`: strings a review would have read as
    // shipping, months after the form stopped rendering them. A manifest
    // entry nothing reaches is a claim about the product that is not true.
    //
    // Reached **through the manifest counts**. `UNPRICED_ROW` is drawn by
    // `connectionNote` rather than by a component, which is still a row
    // somebody reads. What this is looking for is a declaration with no
    // reader at all, anywhere.
    const unused = exported(manifest).filter((name) => {
      const mentions = manifest.match(new RegExp(`\\b${name}\\b`, "g")) ?? [];
      return mentions.length < 2 && !new RegExp(`\\b${name}\\b`).test(screens);
    });
    expect(unused).toEqual([]);
  });

  it("leaves no word of its own written inline in a screen", () => {
    // The other direction. A string that is both declared and inlined reads as
    // managed and is not: the copy is changed in one place and the screen goes
    // on saying the old thing.
    //
    // **Both shapes, because the first version of this only caught one.** It
    // looked for `"the words"` and passed against a canary that put the words
    // in as JSX text, which is the commoner of the two and the one that was
    // actually there. Comments are stripped first, so prose quoting a string
    // to explain it is not mistaken for rendering it.
    const prose = withoutComments(screens);
    const inlined: string[] = [];
    for (const [name, words] of declared(manifest)) {
      // Short or punctuation-only values would match too much to be useful.
      if (words.length < 4) continue;
      const quoted = prose.includes(`"${words}"`) || prose.includes(`'${words}'`);
      const asText = new RegExp(`>\\s*${escaped(words)}\\s*<`).test(prose);
      if (quoted || asText) inlined.push(`${name}: ${words}`);
    }
    expect(inlined).toEqual([]);
  });

  it("has every placeholder in the connect form under a name", () => {
    // `placeholder=` is where an unreviewed string hides best: it is never in
    // the component's visible text and it is the first thing somebody reads in
    // an empty field. The two below belong to the account dialog this form
    // shares with every other harness, not to a connection.
    const OTHER_HARNESSES = ["Personal Claude, Work, Client Acme…", "Subscription token"];
    const literals = [
      ...read(SCREENS[0]).matchAll(/placeholder="((?:[^"\\]|\\.)*)"/g),
    ].map(([, words]) => words);
    expect(literals.filter((words) => !OTHER_HARNESSES.includes(words))).toEqual([]);
  });
});
