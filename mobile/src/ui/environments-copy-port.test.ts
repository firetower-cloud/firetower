/**
 * The phone's Environment copy: the prototype's words, the desk's words, and
 * the server's.
 *
 * `mobile/src/ui/environments/copy.ts` is a port of the facts half of
 * `desktop/src/ui/config/environments/copy.ts`, and the header of each says it
 * has to stay one. Written down is not enforced: there is no package the two
 * clients share, so nothing but this stops the phone calling a row *Env file*
 * where the desk calls it *File* about the same bundle. A person moves between
 * the two surfaces, and these are the five labels they would compare.
 *
 * **It is the same arrangement as `org-copy-port.test.ts` and
 * `limits-copy-port.test.ts`, and for the same reason**: `desktop.yml` runs on
 * `desktop/**` and `mobile.yml` on `mobile/**`, so a change to one client's
 * copy never runs the other client's suite.
 *
 * Read as text rather than imported on the desk's side, because the two live
 * in different packages with different resolvers and the question is about
 * what is written, not about what either package can load.
 *
 * ## Three authorities, and every member answers to one
 *
 * * **the prototype** — `docs/prototypes/environments/index.html`, byte-
 *   identical to the approved artifact. The desk's `copy.test.ts` reads it the
 *   same way and calls it the contract, so this does too.
 * * **the server** — `unreadable` is `api::sessions`'s sentence, verbatim. See
 *   the member's own note for why it is taken whole rather than written.
 * * **the app** — `screen.reading` and `screen.gone` are states a read has and
 *   the prototype does not draw. Neither is new: both are a sentence this
 *   client already says somewhere else, and the test holds them to the screens
 *   that say them rather than taking that on trust. This is the desk's own
 *   `one.saving` arrangement — *a second word for a write in flight is how one
 *   product becomes two*.
 *
 * A member in none of the three fails `the walk itself`, so a new one cannot
 * quietly opt out.
 *
 * ## And the rule that is not about words at all
 *
 * `nothing here writes` is at the bottom. *"Mobile reads and starts work. It
 * writes no access of any kind"* is a product rule stated in a document, and
 * `AGENTS.md` is explicit about what that is worth on its own: **put the
 * knowledge where it acts, not where it reads**. A well-meant *Add* row is one
 * import away at any time, so the import is what is checked.
 */
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { COPY } from "~/ui/environments/copy";

/** Git on Windows checks out with CRLF; `signin-copy-port.test.ts` paid for this. */
const read = (at: URL) => readFileSync(at, "utf8").replace(/\r\n/g, "\n");

const PROTOTYPE = read(new URL("../../../docs/prototypes/environments/index.html", import.meta.url));
const DESK = read(new URL("../../../desktop/src/ui/config/environments/copy.ts", import.meta.url));
/** Where a session is refused a project whose environment cannot be read. */
const SERVER = read(new URL("../../../crates/ft-server/src/api/sessions.rs", import.meta.url));

/**
 * The Rust with every way of breaking a line taken out.
 *
 * `desktop/src/ui/config/environments/rust.ts` is where this argument is set
 * out in full and it is not repeated: a guard that asserted a fragment running
 * across a `\` continuation would be pinned to where a `format!` literal
 * happens to wrap, and **a guard that cries wolf gets deleted**. The sentence
 * this file is about is written across two lines in `api/sessions.rs` with
 * exactly that continuation.
 */
const unwrapped = (source: string) =>
  source
    .replace(/\\\r?\n[ \t]*/g, "")
    .replace(/^[ \t]*(\/\/\/|\/\/!)[ \t]?/gm, "")
    .replace(/\s+/g, " ")
    .trim();

/**
 * A TypeScript source with its comments taken out and its strings left alone.
 *
 * The same job as `limits-copy-port.test.ts`'s `bare()`, at the scope this
 * file needs: the desk's table is read for plain literals only, and a comment
 * in it holding `file: "…"` would otherwise answer for the member of that
 * name. A character scanner rather than a regex because a string may contain
 * `//` — `pastePlaceholder` holds two URLs.
 */
function bare(source: string): string {
  let out = "";
  let i = 0;
  while (i < source.length) {
    const c = source[i];
    if (c === '"' || c === "'" || c === "`") {
      let j = i + 1;
      while (j < source.length && source[j] !== c) j += source[j] === "\\" ? 2 : 1;
      out += source.slice(i, j + 1);
      i = j + 1;
    } else if (c === "/" && source[i + 1] === "/") {
      const end = source.indexOf("\n", i);
      i = end < 0 ? source.length : end;
      out += " ";
    } else if (c === "/" && source[i + 1] === "*") {
      const end = source.indexOf("*/", i);
      i = end < 0 ? source.length : end + 2;
      out += " ";
    } else {
      out += c;
      i += 1;
    }
  }
  return out;
}

/**
 * The desk's `picker` section: every member it declares, and the text of the
 * ones that are a plain literal.
 *
 * **Both, because the section is half literals and half functions.** `notIn`,
 * `says` and `refused` take arguments and compose their sentences, so there is
 * no literal to compare — but their *names* still have to be accounted for,
 * or `DESK_ONLY` would be naming members this reader cannot see and the list
 * would be green while describing nothing.
 */
function deskPicker(): { text: Map<string, string>; names: Set<string> } {
  const source = bare(DESK);
  const from = source.indexOf("picker: {");
  const text = new Map<string, string>();
  const names = new Set<string>();
  if (from < 0) return { text, names };
  /* To the close of that section, by brace matching: the desk's `picker` is
     the last section and a `}` hunt would stop at the first nested one. */
  let depth = 0;
  let to = source.indexOf("{", from);
  for (let i = to; i < source.length; i++) {
    if (source[i] === "{") depth += 1;
    else if (source[i] === "}") {
      depth -= 1;
      if (depth === 0) {
        to = i;
        break;
      }
    }
  }
  const section = source.slice(from, to);
  for (const m of section.matchAll(/(\w+):\s*\n?\s*"((?:[^"\\]|\\.)*)"/g)) {
    text.set(m[1], JSON.parse(`"${m[2]}"`));
    names.add(m[1]);
  }
  /* `notIn: (root: string) => …` — declared, and nothing to compare. */
  for (const m of section.matchAll(/^\s{4}(\w+):\s*\(/gm)) names.add(m[1]);
  return { text, names };
}

/**
 * The desk's `picker` members the phone has not got, and why.
 *
 * Named rather than inferred, so taking an eighth is a decision somebody
 * writes down rather than a drift nobody sees. Every one of them is a word for
 * a control, and the controls are what this surface is not allowed to grow.
 *
 * * `edit` — the one way through to the editor, which does not exist here.
 * * `move` — opens the sharing sheet. Filing is access, and the phone writes
 *   none of it.
 * * `new` — making one is a write.
 * * `notIn`, `says` — the rows of the picker popover, which is a write.
 * * `refused` — what the server says when a project is pointed at an
 *   environment outside its root *anyway*. It can only arrive on the 400 from
 *   a `select` this client never makes.
 *
 * `title`, `none` and the four `fact*` are the facts, and they are here.
 */
const DESK_ONLY = ["edit", "move", "new", "notIn", "refused", "says"];

/** Every string the phone can put on screen, by the name it is reached through. */
function said(node: unknown, at: string[] = []): { path: string; text: string }[] {
  if (typeof node === "string") return [{ path: at.join("."), text: node }];
  if (node && typeof node === "object") {
    return Object.entries(node).flatMap(([key, value]) => said(value, [...at, key]));
  }
  return [];
}

const EVERY = said(COPY);
/** Not the prototype's, each with the authority that does answer for it. */
const ELSEWHERE: Record<string, "server" | "app"> = {
  "picker.unreadable": "server",
  "screen.reading": "app",
  "screen.gone": "app",
};

describe("the words, against the prototype itself", () => {
  /** The control: if this is empty every case below passes vacuously. */
  it("has strings to check", () => {
    expect(EVERY.length).toBeGreaterThan(7);
  });

  it("read the prototype", () => {
    expect(PROTOTYPE).toContain("Environments — scoping sketch");
    /* And the pose this screen is: a drawing that no longer says *no editor*
       is a drawing this file's whole argument has come loose from. */
    expect(PROTOTYPE).toContain("reads. no editor.");
  });

  const drawn = EVERY.filter((s) => !ELSEWHERE[s.path]);

  it("most of them are the prototype's", () => {
    expect(drawn.length).toBeGreaterThan(5);
  });

  it.each(drawn.map((s) => [s.path, s.text] as const))("%s is in the prototype", (_path, text) => {
    expect(PROTOTYPE).toContain(text);
  });
});

describe("and against the desk, which drew them first", () => {
  const desk = deskPicker();

  /* The control on the reader. A regex that matched nothing would make every
     comparison below pass against `undefined` on both sides. */
  it("reads the desk's picker section", () => {
    expect(desk.text.size).toBeGreaterThan(6);
    expect(desk.names.size).toBeGreaterThan(desk.text.size);
    expect(desk.text.get("title")).toBe("Environment");
  });

  /**
   * **Where both surfaces say it, they say the same words.**
   *
   * The filter is *does the desk declare this*, and it used to be *is this the
   * prototype's* — which conflated two questions that only looked like one
   * while the two files happened to declare the same set. `ELSEWHERE` says
   * which authority answers for a member **against the prototype**; it has
   * nothing to say about whether the desk has one. Reusing it here excused
   * `picker.unreadable` from this comparison for the only reason it ever
   * needed making: both clients draw that sentence, and nothing was holding
   * them to the same one.
   */
  it.each(
    EVERY.filter(
      (s) => s.path.startsWith("picker.") && desk.text.has(s.path.slice("picker.".length)),
    ).map((s) => [s.path.slice("picker.".length), s.text] as const),
  )("picker.%s says what the desk says", (name, text) => {
    expect(desk.text.get(name), `picker.${name} differs between the two clients`).toBe(text);
  });

  /**
   * The floor under the comparison above.
   *
   * An intersection that had gone empty — a renamed section, a reader that
   * stopped matching — would make every case of it pass over two files that
   * agree about nothing, and `it.each` over an empty list reports no cases at
   * all rather than a failure.
   */
  it("compares a set of them rather than none", () => {
    const shared = EVERY.filter(
      (s) => s.path.startsWith("picker.") && desk.text.has(s.path.slice("picker.".length)),
    );
    expect(shared.length).toBeGreaterThan(5);
  });

  /**
   * **Both directions**, which is the whole of the design.
   *
   * One list is a list somebody edits to make a failure go away. A desk member
   * that is neither ported nor named as desk-only means the phone quietly
   * stopped saying something; a `DESK_ONLY` entry for a member that has gone
   * means the list is describing a file that has moved on.
   */
  it("ports or excuses every member the desk declares", () => {
    const ported = new Set(
      EVERY.filter((s) => s.path.startsWith("picker.")).map((s) => s.path.slice("picker.".length)),
    );
    const unaccounted = [...desk.names].filter(
      (name) => !ported.has(name) && !DESK_ONLY.includes(name),
    );
    expect(unaccounted).toEqual([]);
  });

  it("excuses nothing the desk no longer has", () => {
    expect(
      DESK_ONLY.filter((name) => !desk.names.has(name)),
      "the desk dropped these; take them out of DESK_ONLY in this file",
    ).toEqual([]);
  });
});

describe("the one the server says", () => {
  /**
   * **Cites the case, not the call.** This asked for `starting_point(&owner`,
   * which pinned one call site's *argument list* — and the sentence is not
   * about a signature, it is about what the server does with
   * `Starts::Unreadable`. Three paths now answer that case and they share one
   * constant, so the call this used to name is no longer in the launch at all
   * while every word of the rule still holds. A guard that reddens when the
   * rule is intact is a guard somebody deletes.
   *
   * `Starts::Unreadable` is what cannot change without the rule changing: it
   * is handled here or this sentence is about nothing. Its desk counterpart —
   * `desktop/src/ui/config/environments/copy.test.ts`, pairing the same
   * sentence — already cites exactly this, so the two surfaces now read as one
   * rule rather than two guards with different premises.
   */
  it("is the sentence the server refuses with, whole", () => {
    const rust = unwrapped(SERVER);
    expect(rust, "the refusal is what this is paired with").toContain("Starts::Unreadable");
    expect(rust).toContain(COPY.picker.unreadable);
  });

  /**
   * And the state it is about is still three-valued on the server.
   *
   * If `Starts` ever loses `Unreadable`, this sentence is about nothing and
   * `startsWith` is deciding a case that cannot happen.
   */
  it("is about a state the server still tells apart", () => {
    const environments = read(
      new URL("../../../crates/ft-server/src/environments.rs", import.meta.url),
    );
    expect(environments).toContain("Starts::Unreadable");
  });
});

describe("the ones the app already said", () => {
  /**
   * *Say what is being fetched.* `STYLE.md`'s rule, and this client keeps it
   * as a shape rather than as a sentence — *Reading this schedule*, *Reading
   * the repositories*, *Reading your projects*. So what is held is the shape:
   * the verb, and a thing named after it. A phone that said *Loading…* here
   * would be a second vocabulary for the one thing every screen does.
   */
  it("says what is being fetched, the way every other screen here does", () => {
    expect(COPY.screen.reading).toMatch(/^Reading \S+ \S+/);
    const sayers = ["./ScheduleDetail.tsx", "../../app/config.tsx", "../../app/(tabs)/index.tsx"];
    for (const caller of sayers) {
      expect(
        read(new URL(caller, import.meta.url)),
        `${caller} no longer says what it is reading`,
      ).toMatch(/say=\{?"Reading \w+/);
    }
  });

  /** Gone while somebody was looking at it, in the sentence already used for it. */
  it("says a thing that went away the way the overview says it", () => {
    expect(COPY.screen.gone).toMatch(/^That \w+ is not here any more\.$/);
    expect(read(new URL("../../app/workspace/overview.tsx", import.meta.url))).toContain(
      "is not here any more.",
    );
  });
});

describe("the walk itself", () => {
  /**
   * **Every member answers to one of the three.** The blocks above each filter
   * the walk, and a member matching none of their filters would be checked by
   * nothing at all while every one of them stayed green.
   */
  it("checks every member", () => {
    const unchecked = EVERY.filter(
      (s) => ELSEWHERE[s.path] === undefined && !PROTOTYPE.includes(s.text),
    );
    expect(unchecked.map((s) => `${s.path} = ${JSON.stringify(s.text)}`)).toEqual([]);
  });

  it("excuses nothing that is not there", () => {
    const paths = new Set(EVERY.map((s) => s.path));
    expect(Object.keys(ELSEWHERE).filter((p) => !paths.has(p))).toEqual([]);
  });
});
