/**
 * The three things the editor decides on its own, and nothing else.
 *
 * Pure, so they can be checked without a screen — which is how they are
 * checked, because each of them is a rule the server holds too and a rule
 * stated twice has to be held to one answer.
 */
import { COPY } from "~/ui/config/environments/copy";

/** A variable and what it is set to, on the way in. */
export type Pasted = { name: string; value: string };

/**
 * Read a pasted `.env`.
 *
 * ## This should not exist, and `rules.test.ts` is why it is survivable
 *
 * A repository's variables go up as **text** — `NewEnv.dotenv`, whose own words
 * are *"parsed here rather than in a browser: quoting is where this goes wrong,
 * and there should be one implementation of it."* An environment's do not:
 * `PUT /environments/{id}/variables/{name}` takes one `{ value }` and there is
 * no bulk route, so the only place a pasted file can be read is here. That is a
 * second implementation of exactly the thing that comment argues against, and
 * it is a finding on this branch rather than a decision anybody made.
 *
 * So it is not written from the description — it mirrors
 * `ft_core::dotenv::parse` line for line, and `rules.test.ts` runs it over that
 * module's **own test fixture** and asserts **its own expected values**, lifted
 * out of the Rust. A drift on either side goes red.
 *
 * The rules, all of them `parse`'s: a blank line and a `#` line are skipped,
 * `export ` is stripped, the first `=` separates, a line with no `=` is
 * skipped, and a name a shell would refuse is skipped. **Later definitions
 * win** — what the shell does — while the position is the first one's.
 */
export function parseDotenv(text: string): Pasted[] {
  const out: Pasted[] = [];
  for (const raw of text.split(/\r?\n/)) {
    const line = raw.trim();
    if (!line || line.startsWith("#")) continue;
    const bare = (line.startsWith("export ") ? line.slice("export ".length) : line).trimStart();
    const at = bare.indexOf("=");
    if (at < 0) continue;
    const name = bare.slice(0, at).trim();
    if (!isVariableName(name)) continue;
    const value = unquote(bare.slice(at + 1).trim());
    const already = out.find((v) => v.name === name);
    if (already) already.value = value;
    else out.push({ name, value });
  }
  return out;
}

/**
 * Strip the quotes a file was written with, if it was written with any.
 *
 * `ft_core::dotenv::unquote`, including the parts that look like oversights and
 * are not this client's to correct: inside double quotes `\n` is a newline
 * because that is the only way a multi-line value survives a one-line format;
 * inside single quotes nothing is; and an **unquoted** value ends at ` #`,
 * because `KEY=value # why` is not a value ending in "# why".
 *
 * The three unescapes run in the server's order. A different order is a
 * different answer for a value holding a backslash, and the server's answer is
 * the one that is stored.
 */
function unquote(value: string): string {
  const first = value[0];
  const last = value[value.length - 1];
  if (value.length >= 2 && first === "'" && last === "'") return value.slice(1, -1);
  if (value.length >= 2 && first === '"' && last === '"') {
    return value
      .slice(1, -1)
      .replaceAll("\\n", "\n")
      .replaceAll('\\"', '"')
      .replaceAll("\\\\", "\\");
  }
  const comment = value.indexOf(" #");
  return comment === -1 ? value : value.slice(0, comment).trimEnd();
}

/**
 * The names a pasted `.env` would add, for the preview.
 *
 * The same parse, with the values dropped — **one parser, not two**, so the
 * chips cannot say one thing and the write do another. The panel needs to know
 * which names will land and which of them replace one already here, and that is
 * all it draws.
 */
export function pastedNames(text: string): string[] {
  return parseDotenv(text).map((v) => v.name);
}

/**
 * Whether this is a name a shell would accept.
 *
 * `ft_core::dotenv::check`'s rule: a letter or `_` first, then letters, digits
 * and `_`. Asked here because a variable that is stored, listed and silently
 * absent from every session is the thing that check exists to prevent — `tmux
 * -e` will not take `my-var`.
 */
export function isVariableName(name: string): boolean {
  return /^[A-Za-z_][A-Za-z0-9_]*$/.test(name);
}

/**
 * Why the file path cannot be used, or an empty string.
 *
 * **The fault, not the rule.** `check_env_file` on the server answers the same
 * question by stating the rule — "the file goes somewhere inside the workspace
 * — a relative path with no `..`" — and the prototype's findings record that
 * the two should say one thing, with the fault as the more useful half. That
 * change belongs to the server's string and has not been made. The field says
 * the fault either way, because the field is attached to the thing that is
 * wrong.
 *
 * The conditions are the server's exactly: a leading `/`, or `..` as a whole
 * segment. A field that refused more than the server does would stop somebody
 * writing a path that works.
 */
export function fileFault(path: string): string {
  const value = path.trim();
  if (!value) return COPY.variables.fileMissing;
  if (value.startsWith("/")) return COPY.variables.fileAbsolute;
  if (value.split("/").includes("..")) return COPY.variables.fileEscapes;
  return "";
}

/**
 * Which of these a project may point at, and which it may not.
 *
 * **D3** — a project may only start with an environment filed under its own
 * permission root. `Environments::select` enforces it as
 * `subpath(e.path, 0, 2) = subpath(p.path, 0, 2)` *and* refuses with a sentence
 * naming both sides; this is the same comparison, asked before a choice is
 * offered rather than after it is made.
 *
 * **Both halves are returned, because the picker draws both.** What it cannot
 * offer it still lists, dimmed, with the way out on the row — a row that simply
 * vanishes is how somebody concludes the thing they made a minute ago was not
 * saved.
 */
export function reachableFrom<T extends { path: string }>(
  project: string,
  environments: T[],
): { near: T[]; far: T[] } {
  const root = permissionRoot(project);
  const near: T[] = [];
  const far: T[] = [];
  for (const it of environments) (permissionRoot(it.path) === root ? near : far).push(it);
  return { near, far };
}

/**
 * `u/kevin/acme_production` → `u/kevin`. The first two labels and nothing else.
 *
 * `subpath(path, 0, 2)` on the server, and `rootOf` in `~/filing` — which
 * returns the pair rather than the string, so this is the one line that joins
 * them rather than a second opinion about what a root is.
 */
export function permissionRoot(path: string): string {
  return path.split("/").slice(0, 2).join("/");
}

/**
 * Which of this environment's repositories also set this variable, and are
 * therefore overridden by it.
 *
 * **The whole of precedence on this screen.** The answer is drawn as a struck
 * line under the variable and nothing else: no label, no control, no way
 * through to a resolution view. Repository variables are on a deprecation path,
 * so the drawing must not grow furniture that outlives them.
 *
 * In the repositories' own checkout order, because that is the order the row
 * above them is in.
 */
export function overriddenBy(
  repos: string[],
  repoVariables: Record<string, string[]>,
  name: string,
): string[] {
  return repos.filter((repo) => (repoVariables[repo] ?? []).includes(name));
}

/**
 * The fault the *editor* has to act on, which is not quite the field's.
 *
 * **One statement of it, read by both.** The field draws the message and `Save`
 * is disabled by it, and those were two expressions saying the same thing —
 * which is how a Save goes live over a path the field directly above it is
 * refusing. There is nothing to refuse when the file is off, and nothing to
 * refuse when there is nowhere for it to land: that state has its own line and
 * the toggle is already dead.
 */
export function fileFaultFor(file: string | null, repos: number): string {
  if (file === null || repos === 0) return "";
  return fileFault(file);
}

/**
 * Where the file lands, one line per repository.
 *
 * The consequence of the path rather than a sentence claiming it. Each is the
 * repository's checkout and then the path inside it, which is what the worker
 * joins.
 */
export function landsIn(repos: string[], path: string): string[] {
  const file = path.trim();
  return repos.map((repo) => `${repo}/${file}`);
}
