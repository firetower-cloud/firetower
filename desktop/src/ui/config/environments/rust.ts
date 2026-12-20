/**
 * Reading the server's source to hold a rule the client states too.
 *
 * Several guards in this folder do it: the client and the server both encode
 * which environments a project may point at, where a file may be written, and
 * what a refusal says, and the two must not drift. Reading the Rust is the only
 * way to check that against the thing itself rather than against a
 * transcription of it.
 *
 * ## What this is for, and the failure that produced it
 *
 * A guard read the source raw and asserted a fragment that **ran across a line
 * break** — `"A project can only start with an \\\n"`, matching the exact point
 * at which a `format!` literal happened to be wrapped. It was pinned to the
 * formatting as much as to the rule, and a doc comment being rewrapped for
 * reasons that have nothing to do with the rule is enough to redden it.
 *
 * That is worse than it sounds. **A guard that cries wolf gets deleted**, and
 * the thing it was protecting goes unprotected by whoever deletes it — so a
 * brittle guard is a slow way of losing a real one.
 *
 * So the wrapping is taken out before anything is searched, in three steps,
 * each for a way Rust breaks a line that is not a change of meaning:
 *
 * * a string literal continued with a trailing `\`, which eats the newline and
 *   the indent after it;
 * * a doc comment's own `///` or `//!` prefix, which is not part of the
 *   sentence it carries;
 * * every remaining run of whitespace, so no assertion can depend on where a
 *   line happens to end.
 *
 * **Not for reading structure.** `rules.test.ts` also slices a `r#"…"#` fixture
 * out of `ft_core::dotenv` and runs the parser over it — that text *is* a
 * `.env` file and its newlines are the thing under test, so it is read raw.
 * One source, two views, each named for its job.
 */
import { readFileSync } from "node:fs";

/**
 * The Rust at `url`, with every way of breaking a line taken out.
 *
 * Search this for a sentence or an expression. A phrase found here is in the
 * source; where the source chose to wrap it is not a fact about the rule.
 */
export function unwrapped(url: URL): string {
  return (
    readFileSync(url, "utf8")
      // `"… an \` + newline + indent + `environment …"` is one sentence.
      .replace(/\\\r?\n[ \t]*/g, "")
      // `/// a sentence` is a sentence; the slashes are the comment, not it.
      .replace(/^[ \t]*(\/\/\/|\/\/!)[ \t]?/gm, "")
      .replace(/\s+/g, " ")
      .trim()
  );
}

/** The Rust at `url`, exactly as written. For slicing, never for searching. */
export function raw(url: URL): string {
  return readFileSync(url, "utf8");
}
