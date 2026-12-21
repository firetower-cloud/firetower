/**
 * Every string in `copy.ts`, found in the approved prototype.
 *
 * `docs/prototypes/environments/index.html` is that prototype, byte-identical
 * to the approved artifact and kept beside the others so this runs where it
 * matters rather than only on the machine the artifact happens to be on.
 *
 * **It is one direction, and that is deliberate**, like the projects feature's
 * own version of this: a thing the prototype draws and `COPY` has no member
 * for is a missing *element*, which is a conformance question. What this
 * catches is the other way round — a string on screen that the prototype never
 * approved.
 *
 * ## Why this is not one `toContain` per member
 *
 * The projects prototype carried a string table and every sentence in it was
 * written out. **This one has none**: it composes counts at runtime through its
 * own `plural()`, so `4 variables · 2 repositories` is nowhere in the file and
 * a flat containment check would report every counted member as invented.
 *
 * So each member is in exactly one of three sets, and the walk below fails if
 * one is in none of them — a new member cannot quietly opt out.
 *
 * * **literal** — the prototype writes the sentence out. Asserted whole.
 * * **`PIECES`** — the prototype composes it, so what is asserted is each run
 *   of text the prototype *does* write, and each has to be in **both** the
 *   prototype and what the member produces now. That second half is what stops
 *   this being a second transcription that can agree with nothing: a reworded
 *   `copy.ts` fails on the output side, and a sentence the prototype never
 *   said fails on the prototype side.
 * * **`ELSEWHERE`** — not the prototype's, with the reason and where it came
 *   from. Each is checked against whatever does authorise it instead: the
 *   server's source, or the screen in this app that already said it. No count
 *   here, because the count is what went stale last time.
 */
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { COPY } from "~/ui/config/environments/copy";
import { unwrapped } from "~/ui/config/environments/rust";

const PROTOTYPE = readFileSync(
  new URL("../../../../../docs/prototypes/environments/index.html", import.meta.url),
  "utf8",
);

/**
 * The server's half of the strings it owns.
 *
 * Read through `unwrapped`, which puts back together a literal Rust broke with
 * a trailing `\` — and, since a doc comment gets rewrapped for reasons that
 * have nothing to do with a sentence, takes every other line break out too. A
 * guard pinned to where a line happens to end is a guard that goes red on a
 * reformat, and the one in `rules.test.ts` did exactly that.
 */
const SERVER = unwrapped(
  new URL("../../../../../crates/ft-server/src/environments.rs", import.meta.url),
);

/** The HTTP surface, for the one string that exists because it is *not* here. */
const SERVER_API = unwrapped(
  new URL("../../../../../crates/ft-server/src/api/environments.rs", import.meta.url),
);

/**
 * Where a launch is refused, which is the other half of `picker.unreadable`.
 *
 * Read through `unwrapped` like the rest: that sentence is a `\`-continued
 * literal in the Rust and asserting it raw would pin this to where the line
 * happens to break.
 */
const SESSIONS = unwrapped(
  new URL("../../../../../crates/ft-server/src/api/sessions.rs", import.meta.url),
);

/** What each function member is called with. */
const ARGS: Record<string, unknown[][]> = {
  "page.holds": [
    [4, 2],
    [1, 1],
  ],
  "page.projects": [[2], [1]],
  "one.usedBy": [[2], [1]],
  "variables.removeLabel": [["{NAME}"]],
  "variables.alreadyHere": [["{NAME}"]],
  "remove.title": [["{name}"]],
  "remove.body": [[2], [1]],
  "filing.breaks": [
    [2, "{place}"],
    [1, "{place}"],
  ],
  "picker.notIn": [["{root}"]],
  "picker.says": [
    ["{root}", 2],
    ["{root}", 1],
  ],
  "form.duplicate": [["{name}"]],
  "form.duplicateIn": [["{Directory}", "{name}"]],
  "picker.refused": [["{environment}", "{there}", "{here}"]],
};

/**
 * What the prototype writes for a member it composes.
 *
 * Quotations, keyed by the member they belong to. A count's noun is one of
 * them: `plural(e.vars.length, 'variable')` is where the prototype commits to
 * the word *variable*, and that word is what a reworded `copy.ts` would lose.
 */
const PIECES: Record<string, string[]> = {
  "page.holds": ["variable", "repository", "repositories", " · "],
  "page.projects": ["project"],
  /* The plural is written out under the editor's heading; the singular is the
     same sentence inflected, which is the one thing `plural()` does. */
  "one.usedBy": ["Used by ", "project"],
  "variables.removeLabel": ["Remove "],
  "variables.alreadyHere": [" is already here. Replace it on its row."],
  "remove.title": ["Remove "],
  "remove.body": [
    "projects use it. Their next session starts without it.",
    "uses it. Its next session starts without it.",
  ],
  "filing.breaks": [
    " project",
    " in ",
    "use it. Their next session starts without it.",
    "uses it. Its next session starts without it.",
  ],
  "picker.notIn": ["Not in "],
  "picker.says": [" · ", "project"],
  /* An attribute, so the newline between the two lines is `&#10;` in the file
     and the two-line string is not contiguous. Each line is. */
  "variables.pastePlaceholder": [
    "DATABASE_URL=postgres://ledger@db.internal:5432/ledger",
    "OTEL_EXPORTER_OTLP_ENDPOINT=http://otel.internal:4318",
  ],
};

/**
 * The members the prototype does not authorise, and what does.
 *
 * Nothing is exempt from *a* check — only from this prototype. `"app"` is the
 * largest group now: the reveal control is the Vault screen's, word for word,
 * and the describe block below reads that file rather than taking it on trust.
 */
const ELSEWHERE: Record<string, "server" | "app" | "written"> = {
  /* The server builds both and the form draws them live. */
  "form.duplicate": "server",
  "form.duplicateIn": "server",
  "picker.refused": "server",
  /* `api::sessions` refuses the launch with it; the section says it first. */
  "picker.unreadable": "server",
  /* The app's own word for a write in flight, at every other call site that
     has one. Checked against them below rather than taken on trust. */
  "one.saving": "app",
  /* The Vault screen's reveal control and its receipt. The prototype draws no
     reveal at all — it was built believing no route handed a value back — and
     these are not new words either: `Secrets.tsx` has said them since it was
     written. Held to that file below. */
  "variables.reveal": "app",
  "variables.revealHint": "app",
  "variables.hide": "app",
  "variables.hideHint": "app",
  "variables.revealed": "app",
  /* Mine, through `human-ui-copy`, for states the prototype does not draw.
     There is nothing to compare them to — which is the reason they are listed
     here by name rather than skipped by a rule. */
  "repoPicker.nothingImported": "written",
  "repoPicker.allAlreadyHere": "written",
  "remove.bodyNone": "written",
  /* The prototype's paste never fails, and the server's refusal names the line
     without saying what became of the rest. See the member's own note. */
  "variables.noneAdded": "written",
};

/** Every string `COPY` can put on screen, by the name it is reached through. */
function said(node: unknown, at: string[] = []): { path: string; call: string; text: string }[] {
  const path = at.join(".");
  if (typeof node === "string") return [{ path, call: path, text: node }];
  if (typeof node === "function") {
    const args = ARGS[path];
    if (!args) {
      return [{ path, call: path, text: `NO ARGUMENTS DECLARED for ${path} in copy.test.ts` }];
    }
    return args.map((a) => ({
      path,
      call: `${path}(${a.map(String).join(", ")})`,
      text: (node as (...rest: unknown[]) => string)(...a),
    }));
  }
  if (node && typeof node === "object") {
    return Object.entries(node).flatMap(([key, value]) => said(value, [...at, key]));
  }
  return [];
}

const EVERY = said(COPY);

describe("the words, against the prototype itself", () => {
  /** If this is empty every case below passes vacuously. */
  it("has strings to check", () => {
    expect(EVERY.length).toBeGreaterThan(45);
  });

  /** And the prototype is the file it is supposed to be. */
  it("read the prototype", () => {
    expect(PROTOTYPE).toContain("Environments — scoping sketch");
  });

  const whole = EVERY.filter((s) => !PIECES[s.path] && !ELSEWHERE[s.path]);

  it("most of them are said whole", () => {
    expect(whole.length).toBeGreaterThan(30);
  });

  it.each(whole.map((s) => [s.call, s.text] as const))(
    "%s is in the prototype",
    (_call, text) => {
      expect(PROTOTYPE).toContain(text);
    },
  );
});

describe("the ones the prototype composes", () => {
  const composed = EVERY.filter((s) => PIECES[s.path]);

  it("has some", () => {
    expect(composed.length).toBeGreaterThan(8);
  });

  /**
   * **Both ends, and that is the whole of the design.** A piece in the
   * prototype that is no longer in the output means `copy.ts` was reworded; a
   * piece in the output that is not in the prototype means it was invented.
   * One assertion cannot tell those apart, so there are two.
   */
  it.each([...new Set(composed.map((s) => s.path))])("%s quotes the prototype", (path) => {
    const pieces = PIECES[path];
    expect(pieces.length).toBeGreaterThan(0);
    const outputs = EVERY.filter((s) => s.path === path).map((s) => s.text);
    for (const piece of pieces) {
      expect(PROTOTYPE, `${path}: the prototype never says "${piece}"`).toContain(piece);
      expect(
        outputs.some((text) => text.includes(piece)),
        `${path}: nothing it produces says "${piece}" any more — ${JSON.stringify(outputs)}`,
      ).toBe(true);
    }
  });
});

describe("the ones the server says as well", () => {
  /** What is comparable around a `format!` hole: the fixed text, in runs. */
  const fixed = (text: string) =>
    text
      .split(/\{[a-zA-Z]+\}/)
      .map((part) => part.trim())
      .filter((part) => part.length > 8);

  it.each([
    ["form.duplicate", COPY.form.duplicate("{name}")],
    ["form.duplicateIn", COPY.form.duplicateIn("{Directory}", "{name}")],
    ["picker.refused", COPY.picker.refused("{environment}", "{there}", "{here}")],
  ])("%s says what environments.rs says", (_name, text) => {
    const parts = fixed(text);
    expect(parts.length).toBeGreaterThan(0);
    for (const part of parts) expect(SERVER).toContain(part);
  });

  /**
   * **Word for word, because it is the same fact on two surfaces.** The
   * section says it before somebody presses the composer and `api::sessions`
   * says it when they do; two wordings of one refusal read as two problems.
   *
   * Whole rather than in fragments — it has no placeholders, so there is
   * nothing to split on and nothing to lose by comparing all of it.
   */
  it("picker.unreadable says what sessions.rs says", () => {
    expect(SESSIONS, "the refusal is what this is paired with").toContain(
      "Starts::Unreadable",
    );
    expect(SESSIONS).toContain(COPY.picker.unreadable);
  });
});

describe("the ones that answer a refusal", () => {
  /**
   * **`noneAdded` exists because the server's sentence does not say it.**
   *
   * `set_environment_variables` joins its refusals and returns them; a person
   * reading `line 4: …` after pasting twenty variables has no way to know the
   * other nineteen were refused with it. The guard is on the *absence*: if the
   * server's message ever grows that fact, this line is a duplicate and should
   * go rather than be read twice.
   */
  it("says what the server leaves out", () => {
    expect(SERVER_API, "the bulk route is what this is about").toContain(
      "fn set_environment_variables(",
    );
    /* One transaction, so the set is refused together — which is the fact the
       line states. */
    expect(SERVER_API).toContain("put_all");
    expect(SERVER_API).not.toContain(COPY.variables.noneAdded);
  });
});

describe("the ones the app already said", () => {
  /**
   * *Saving…* is not the prototype's — its Save button goes straight to
   * *Saved* — and it is not invented either: the sharing sheet and the
   * repository settings have both said it since they were written, and a
   * second word for a write in flight is how one product becomes two.
   */
  it("Saving… is the word the rest of the app uses", () => {
    const callers = [
      readFileSync(new URL("../../Sharing.tsx", import.meta.url), "utf8"),
      readFileSync(new URL("../Repos.tsx", import.meta.url), "utf8"),
    ];
    for (const source of callers) expect(source).toContain(COPY.one.saving);
  });

  /**
   * **The reveal control is the Vault screen's, character for character.**
   *
   * Both screens put a held value on screen by asking, through the one route
   * that hands one back, and both say the read is logged. Two wordings of that
   * would read as two features with two different costs, so this asserts the
   * reuse rather than the words: reword either side and it goes red, which is
   * the only thing that keeps them one decision.
   *
   * The first assertion is the premise. `Secrets.tsx` is the screen being
   * quoted, and a file that no longer reveals anything is one these strings
   * cannot be taken from.
   */
  it("the reveal control says what the Vault screen says", () => {
    const vault = readFileSync(new URL("../Secrets.tsx", import.meta.url), "utf8");
    expect(vault, "the Vault screen is what these are quoted from").toContain(
      "useRevealSecret",
    );
    for (const said of [
      COPY.variables.reveal,
      COPY.variables.revealHint,
      COPY.variables.hide,
      COPY.variables.hideHint,
      COPY.variables.revealed,
    ]) {
      expect(vault, `the Vault screen no longer says "${said}"`).toContain(said);
    }
  });
});

describe("the walk itself", () => {
  /**
   * **Every member is in one of the three sets.** The three describe blocks
   * above each filter the walk, and a member matching none of their filters
   * would be checked by nothing at all while every one of them stayed green.
   */
  it("checks every member", () => {
    const unchecked = EVERY.filter(
      (s) => PIECES[s.path] === undefined && ELSEWHERE[s.path] === undefined && !PROTOTYPE.includes(s.text),
    );
    expect(unchecked.map((s) => `${s.call} = ${JSON.stringify(s.text)}`)).toEqual([]);
  });

  /** A declaration for a member that has gone is a declaration nothing holds. */
  it("declares nothing that is not there", () => {
    const paths = new Set(EVERY.map((s) => s.path));
    expect(Object.keys(PIECES).filter((p) => !paths.has(p))).toEqual([]);
    expect(Object.keys(ELSEWHERE).filter((p) => !paths.has(p))).toEqual([]);
    expect(Object.keys(ARGS).filter((p) => !paths.has(p))).toEqual([]);
  });

  /** And no member slipped through for want of arguments. */
  it("declares arguments for every function", () => {
    expect(EVERY.filter((s) => s.text.startsWith("NO ARGUMENTS DECLARED"))).toEqual([]);
  });
});
