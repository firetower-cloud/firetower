/**
 * The phone's limit copy and the desk's say the same words.
 *
 * `mobile/src/ui/limits/copy.ts` is a port of `desktop/src/ui/limits/copy.ts`
 * and the header of each says it has to stay one. Written down is not
 * enforced: there is no package the two clients share, so nothing but this
 * stops the phone telling somebody `41% left` where the desk says
 * `5-hour window full` about the same subscription. A person moves between
 * the two surfaces, and these are the sentences they would compare.
 *
 * **It is the same test in both suites, and that is the path filters'
 * doing.** `desktop.yml` runs on `desktop/**` and `mobile.yml` on `mobile/**`,
 * so a change to one client's copy never runs the other client's suite. One
 * copy of this would be checked on exactly half of the edits it exists to
 * catch. `org-copy-port.test.ts` is the same arrangement for the same reason.
 *
 * **And the rules that produce words, not only the words.** Half of what a
 * person reads off this feature is built in `rules.ts` rather than written in
 * `copy.ts` — `readout()` decides between `41% left`, `5-hour window full`,
 * `Nothing left` and `No reading yet`, and the bands it decides on are 75 and
 * 90. Holding the table and leaving the function free would have let the
 * phone call a plan amber where the desk calls it brick, with every sentence
 * matching. So the named rules below are compared too, as code with the
 * comments taken out: the two files explain themselves to different readers
 * and must behave identically.
 *
 * Read as text rather than imported, because the two live in different
 * packages with different resolvers and the question is about what is
 * written, not about what either package can load.
 *
 * ## What is compared, and why it is the source and not the output
 *
 * Each leaf of the `COPY` table, as **the declaration's own text**: a literal
 * gives `"Nothing left"` and a template function gives
 * `(pct: number) => \`${pct}% left\``. Comparing the source rather than the
 * produced string is what makes the parameters part of the contract — a
 * phone that said `${pct}% remaining` and a phone that took its arguments in
 * the other order are both drift, and only one of them is visible in an
 * output a test happens to sample.
 *
 * Runs of whitespace are collapsed first, so the two files may wrap
 * differently. No literal in either table contains two spaces in a row, which
 * is what makes that safe rather than lossy.
 *
 * ## The six sections the phone does not have
 *
 * Listed here rather than inferred, so that taking a seventh is a decision
 * somebody writes down rather than a drift nobody sees. Each belongs to a
 * surface this client does not have: `accounts` to the account pane,
 * `selection` to the selection sheet, `notice` to the notices above the
 * composer, `models` to the model picker's reach note, `settings` to a Config
 * screen, `reach` to the profile reach line. `copy.ts`'s own head says the
 * same thing beside the table it is about.
 *
 * Inside the four sections the phone *does* have, nothing is excused. Some of
 * those entries are declared and never drawn here — `moveUp`, `keptForNew`,
 * `switchNow` — and that is deliberate: the two copy modules are one set, so
 * a name in a shared section is a name on both. `org-copy-port.test.ts` makes
 * the same call in the other direction and has the reasoning.
 */
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

/**
 * Read a file the same way on every platform.
 *
 * Git on Windows checks out with CRLF by default, and a scanner that walks
 * characters would otherwise see a different file there. `signin-copy-port
 * .test.ts` paid for this one.
 */
const read = (at: URL) => readFileSync(at, "utf8").replace(/\r\n/g, "\n");

const DESK = new URL("../../../desktop/src/ui/limits/copy.ts", import.meta.url);
const PHONE = new URL("../../../mobile/src/ui/limits/copy.ts", import.meta.url);
const DESK_RULES = new URL("../../../desktop/src/ui/limits/rules.ts", import.meta.url);
/** The five the desk's `rules.ts` imports from its Usage pane rather than declares. */
const DESK_USAGE = new URL("../../../desktop/src/ui/config/usage-rules.ts", import.meta.url);
const PHONE_RULES = new URL("../../../mobile/src/ui/limits/rules.ts", import.meta.url);

/**
 * Every rule the two clients have to answer identically.
 *
 * Named rather than inferred from what both files happen to export, so that
 * dropping one from the list is a decision somebody writes down. The phone
 * declares more than this — `contextFigure` is its own, for the reason its
 * docblock gives — and less: `modelReach`, `toggled`, `reorder`, `shortName`
 * and `compactLevel` belong to surfaces a phone has not got.
 */
const RULES = [
  // The words a figure can be, and the two bands it changes colour on.
  "readout", "qualifier", "modeSaid", "planTitle", "noSignalWhy", "noSignalLine",
  "NO_READING_WHY",
  // Which window answers for the plan, which is what the figure is about.
  "binding", "others", "byWindow", "headroom", "fullness", "tone",
  // What a window is called and when it turns over.
  "windowMs", "windowShort", "windowTight", "windowSaid", "untilText", "resets",
  // How old a reading is, and when it stops speaking for its window.
  "readAt", "age", "isStale", "staleAccount", "staleWindow", "checkedAt",
  "ageText", "ageShort",
  // Which plans are out of the running, and the server's order of the rest.
  "canReportLimits", "switchable", "refusingNow", "excludedWhy",
  "canTarget", "cannotTarget", "chainTargets", "chainExcluded",
  // The context window, which is a different quantity entirely.
  "contextTone", "ticks", "count",
];

/** The desk's sections, and the surfaces behind them, that a phone has not. */
const DESK_ONLY = ["accounts", "models", "notice", "reach", "selection", "settings"];

/**
 * One string, template or comment, stepped over whole.
 *
 * A character scanner rather than a regex, because the table holds a template
 * with a template inside it (`notice.windowFull`) and a conditional holding
 * two of them (`settings.sub`). A pattern that matched up to the first
 * backtick would read half of either and call it the sentence.
 */
function span(source: string, at: number): number {
  const c = source[at];
  if (c === '"' || c === "'") {
    let j = at + 1;
    while (j < source.length && source[j] !== c) j += source[j] === "\\" ? 2 : 1;
    return j + 1;
  }
  if (c === "`") {
    let j = at + 1;
    while (j < source.length) {
      if (source[j] === "\\") j += 2;
      else if (source[j] === "`") return j + 1;
      /* A substitution can hold another template, so this recurses through it
         rather than hunting for the next backtick. */
      else if (source[j] === "$" && source[j + 1] === "{") {
        let open = 1;
        j += 2;
        while (j < source.length && open > 0) {
          if (source[j] === "{") open += 1;
          else if (source[j] === "}") open -= 1;
          else if (source[j] === '"' || source[j] === "'" || source[j] === "`") {
            j = span(source, j);
            continue;
          }
          j += 1;
        }
      } else j += 1;
    }
    return j;
  }
  if (c === "/" && source[at + 1] === "/") {
    const end = source.indexOf("\n", at);
    return end < 0 ? source.length : end;
  }
  if (c === "/" && source[at + 1] === "*") {
    const end = source.indexOf("*/", at);
    return end < 0 ? source.length : end + 2;
  }
  return at + 1;
}

/**
 * The file with its comments taken out and its strings left alone.
 *
 * The two clients explain themselves to different readers — the phone's port
 * says *the desk's argument holds and is not repeated* where the desk sets
 * the argument out — so a comparison that read the prose would be red from
 * the day it was written and useless from the day after.
 */
function bare(source: string): string {
  let out = "";
  let i = 0;
  while (i < source.length) {
    const next = span(source, i);
    const c = source[i];
    const comment = c === "/" && (source[i + 1] === "/" || source[i + 1] === "*");
    out += comment ? " " : source.slice(i, next);
    i = next;
  }
  return out;
}

/** Every leaf of a `COPY` table, as `section.name → the text that declares it`. */
function table(source: string): Map<string, string> {
  const out = new Map<string, string>();
  const from = source.indexOf("export const COPY = {");
  if (from < 0) return out;

  /** Where in the object tree the scanner is: `["menu"]` inside `menu: {`. */
  const path: string[] = [];
  /** The key whose value is being read, once a `name:` has been seen. */
  let key: string | null = null;
  /** Where that value's text started. */
  let began = 0;
  /** Nesting inside the value — its own braces, brackets and parentheses. */
  let depth = 0;

  let i = source.indexOf("{", from) + 1;

  /** One value, closed off and filed under the path it was found at. */
  const keep = (end: number) => {
    if (key == null) return;
    const text = source.slice(began, end).trim().replace(/\s+/g, " ");
    out.set([...path, key].join("."), text);
    key = null;
  };

  while (i < source.length) {
    const c = source[i];
    if (c === '"' || c === "'" || c === "`" || (c === "/" && (source[i + 1] === "/" || source[i + 1] === "*"))) {
      i = span(source, i);
      continue;
    }
    if (key == null) {
      /* Waiting for `name:` at this level, or for the object to close. */
      if (c === "}") {
        if (path.length === 0) break;
        path.pop();
        i += 1;
        continue;
      }
      const name = /^([A-Za-z_$][\w$]*)\s*:/.exec(source.slice(i));
      if (name) {
        key = name[1];
        i += name[0].length;
        while (i < source.length && /\s/.test(source[i])) i += 1;
        if (source[i] === "{") {
          /* A section rather than a sentence: descend instead of filing it. */
          path.push(key);
          key = null;
          i += 1;
          continue;
        }
        began = i;
        depth = 0;
        continue;
      }
      i += 1;
      continue;
    }
    /* Reading a value: it ends at the comma or the brace that closes it. */
    if (c === "(" || c === "[" || c === "{") depth += 1;
    else if (c === ")" || c === "]") depth -= 1;
    else if (c === "}") {
      if (depth === 0) {
        keep(i);
        continue;
      }
      depth -= 1;
    } else if (c === "," && depth === 0) {
      keep(i);
      i += 1;
      continue;
    }
    i += 1;
  }
  return out;
}

/**
 * Every top-level declaration in a rules module, by name, as bare code.
 *
 * A function runs to the first `}` in the first column and a const to the
 * first line ending in a semicolon, which is what the formatter guarantees
 * for both of these files. Comments are already gone, so what is left is the
 * behaviour.
 */
function decls(source: string): Map<string, string> {
  const code = bare(source);
  const out = new Map<string, string>();
  for (const m of code.matchAll(/^export (?:async )?function (\w+)[\s\S]*?^}/gm)) {
    out.set(m[1], m[0].replace(/\s+/g, " "));
  }
  for (const m of code.matchAll(/^export const (\w+)(?::[^=]+)? =[\s\S]*?;$/gm)) {
    out.set(m[1], m[0].replace(/\s+/g, " "));
  }
  return out;
}

describe("the phone's limit copy is the desk's", () => {
  const desk = table(read(DESK));
  const phone = table(read(PHONE));
  const section = (name: string) => name.split(".")[0];

  /* The control on everything below: a scanner that read nothing would make
     two empty maps equal, which is the shape of a check that cannot fail.
     Each of these is a different shape in the grammar — a bare literal, a
     template function, a nested record, and the one whose template holds a
     template. */
  it("reads both files", () => {
    expect(desk.size).toBeGreaterThan(30);
    expect(phone.size).toBeGreaterThan(30);
    expect(desk.get("plan.nothingLeft")).toBe('"Nothing left"');
    expect(desk.get("plan.left")).toBe("(pct: number) => `${pct}% left`");
    expect(desk.get("mode.smart")).toBe('"Smart switch"');
    expect(desk.get("notice.windowFull")).toContain("Work carries on until the provider refuses.");
    expect(phone.get("context.figure")).toBe("(pct: number) => `${pct}%`");
  });

  it("declares the four sections it has, and only those", () => {
    const mine = [...new Set([...phone.keys()].map(section))].sort();
    const theirs = [...new Set([...desk.keys()].map(section))]
      .filter((s) => !DESK_ONLY.includes(s))
      .sort();
    expect(mine).toEqual(theirs);
  });

  it("declares every name in them, including the ones it does not draw", () => {
    const mine = [...phone.keys()].sort();
    const theirs = [...desk.keys()].filter((k) => !DESK_ONLY.includes(section(k))).sort();
    expect(mine).toEqual(theirs);
  });

  it("says the same thing for every one of them", () => {
    for (const [name, said] of desk) {
      if (DESK_ONLY.includes(section(name))) continue;
      expect(phone.get(name), `${name} differs between the two clients`).toBe(said);
    }
  });

  /* And the helper beside the table, which produces copy too: `at 14:32` is
     the time in the switch history line, and a second clock format on one
     screen is exactly what the desk's own note refuses. */
  it("tells the time the same way", () => {
    const clock = /const clock = \(d: Date\) =>([^;]+);/;
    expect(clock.exec(read(PHONE))?.[1]).toBe(clock.exec(read(DESK))?.[1]);
    const said = /export function clockSaid[\s\S]*?\n}/;
    expect(said.exec(read(PHONE))?.[0]).toBe(said.exec(read(DESK))?.[0]);
  });
});

describe("and so are the rules that decide what it says", () => {
  /* The desk splits these across two files — `rules.ts` imports `fullness`,
     `tone`, `windowSaid`, `untilText` and `resets` from the Usage pane and
     re-exports them. The phone has one file, because there is no Usage pane
     here to take them from. */
  const desk = new Map([...decls(read(DESK_USAGE)), ...decls(read(DESK_RULES))]);
  const phone = decls(read(PHONE_RULES));

  /* The control: a regex that matched nothing would make every lookup below
     undefined, and `undefined === undefined` passes. */
  it("reads all three files", () => {
    expect(desk.size).toBeGreaterThan(RULES.length);
    expect(phone.size).toBeGreaterThan(RULES.length);
    expect(desk.get("modeSaid")).toContain('mode === "manual" ? "Manual"');
    expect(phone.get("ticks")).toContain('pct >= (i + 1) * 20 ? "full"');
  });

  for (const name of RULES) {
    it(`${name} answers the same on both clients`, () => {
      const said = desk.get(name);
      expect(said, `${name} is no longer declared on the desk`).toBeTruthy();
      expect(phone.get(name), `${name} is no longer declared on the phone`).toBeTruthy();
      expect(phone.get(name)).toBe(said);
    });
  }
});
