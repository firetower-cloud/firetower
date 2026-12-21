/**
 * The rules this screen holds, against the server that also holds them.
 *
 * Both of them are stated twice — once in Rust, because that is what stores
 * the thing, and once here, because a field that refuses nothing until the
 * request comes back is a field that tells somebody after the fact. Two
 * statements of one rule drift, so each case below reads **the Rust** rather
 * than a transcription of it.
 *
 * `ft_core::dotenv` is cited by the name of its own test —
 * `a_real_file_survives_being_pasted` — and the fixture and the answer are
 * lifted out of it. If that test is renamed or rewritten this goes red with
 * "found no fixture", which is the correct outcome: the citation is stale and
 * nobody should be told the rules still agree.
 */
import { describe, expect, it } from "vitest";
import { raw, unwrapped } from "~/ui/config/environments/rust";
import { COPY } from "~/ui/config/environments/copy";
import {
  fileFault,
  fileFaultFor,
  isVariableName,
  landsIn,
  overriddenBy,
  permissionRoot,
  pastedNames,
  reachableFrom,
  vaultScope,
} from "~/ui/config/environments/rules";

/**
 * **Raw**, because `fixtureOf` slices a `.env` out of it and that file's
 * newlines are the thing under test. Nothing here searches it for a sentence.
 */
const DOTENV = raw(new URL("../../../../../crates/ft-core/src/dotenv.rs", import.meta.url));

/** Searched for rules, so read with the wrapping taken out. See `rust.ts`. */
const ENVIRONMENTS = unwrapped(
  new URL("../../../../../crates/ft-server/src/environments.rs", import.meta.url),
);

/** The HTTP surface, which is where the two variable routes differ. */
const ENVIRONMENTS_API = unwrapped(
  new URL("../../../../../crates/ft-server/src/api/environments.rs", import.meta.url),
);

/**
 * The `r#"…"#` literal and the names `ft_core` says come out of it.
 *
 * **The values are no longer lifted**, and that is the point: the bulk route
 * takes the text and `ft_core::dotenv::parse` reads it, so there is one
 * implementation of the quoting and it is not this one. What this client still
 * decides is which names the preview shows, and that is what is compared.
 */
function fixtureOf(
  test: string,
): { text: string; names: string[]; values: Record<number, string> } | null {
  const from = DOTENV.indexOf(`fn ${test}()`);
  if (from < 0) return null;
  /* **Bounded at the next `#[test]`, not at a character count.** A fixed
     window ran past the end of this test and lifted
     `the_last_definition_wins`'s `variables[0].value` as this one's — an
     assertion reading a neighbour's answer, which is the failure mode a
     coordinate-based citation has. */
  const next = DOTENV.indexOf("#[test]", from);
  const body = DOTENV.slice(from, next === -1 ? undefined : next);
  const text = /r#"([\s\S]*?)"#/.exec(body);
  const listed = /names\(&parsed\),\s*\[([\s\S]*?)\]/.exec(body);
  if (!text || !listed) return null;
  const values: Record<number, string> = {};
  for (const m of body.matchAll(/parsed\.variables\[(\d+)\]\.value,\s*\n?\s*"([^"]*)"/g)) {
    values[Number(m[1])] = m[2];
  }
  return {
    text: text[1],
    names: [...listed[1].matchAll(/"([^"]+)"/g)].map((m) => m[1]),
    values,
  };
}

describe("the names a pasted .env would add", () => {
  const real = fixtureOf("a_real_file_survives_being_pasted");

  it("found the fixture it is checking against", () => {
    expect(real, "ft_core::dotenv's own test moved or was renamed").not.toBeNull();
    expect(real?.names.length).toBeGreaterThan(3);
    /* And the fixture is the awkward one rather than a line of nothing: a
       comment, an `export `, both kinds of quote and an empty value. */
    expect(real?.text).toContain("export ");
    expect(real?.text).toContain("#");
  });

  it("reads the same names out of it that the server does", () => {
    expect(pastedNames(real?.text ?? "")).toEqual(real?.names);
  });

  /**
   * **The bait.** A healthy fixture and a broken reader both look fine if the
   * fixture has nothing in it to get wrong, so this is the file the broken
   * version returns the wrong answer for: a name a shell refuses, a line that
   * is not an assignment, and one good name among them.
   *
   * Lifted from `a_name_a_shell_would_refuse_is_said_rather_than_stored`,
   * whose own assertion is that `GOOD` is the only thing stored.
   */
  it("skips what the server skips", () => {
    expect(DOTENV).toContain("fn a_name_a_shell_would_refuse_is_said_rather_than_stored()");
    expect(pastedNames("my-var=1\n2FA=x\njust a sentence\nGOOD=1")).toEqual(["GOOD"]);
  });

  it("takes only the first = as the separator", () => {
    /* `only_the_first_equals_separates`: a URL or a base64 key is the common
       case, and splitting on the last one names a variable that does not
       exist. */
    expect(DOTENV).toContain("fn only_the_first_equals_separates()");
    expect(pastedNames("TOKEN=abc=def==")).toEqual(["TOKEN"]);
  });

  /**
   * A repeated name is one chip, in the first one's place.
   *
   * **Which definition decides the value is not this client's business.**
   * `the_last_definition_wins` settles it on the server; what matters here is
   * that the preview does not show the name twice.
   */
  it("names a repeated variable once", () => {
    expect(pastedNames("A=1\nA=2")).toEqual(["A"]);
    expect(pastedNames("A=1\nB=x\nA=2")).toEqual(["A", "B"]);
  });

  /**
   * **An empty value is a variable, not a fault.**
   *
   * `FOO=` is what the `.env` grammar means by an empty one and the bulk route
   * stores it; the typed-in form refuses an empty value, because a blank field
   * is a mistake and a blank assignment in a file is not. The two disagree on
   * purpose, and this is the half that must not mark it.
   */
  it("shows an empty value as an ordinary variable", () => {
    expect(ENVIRONMENTS_API).toContain("paste the value, or remove this variable instead");
    expect(pastedNames("EMPTY=")).toEqual(["EMPTY"]);
  });

  it("has nothing to add for a file of comments", () => {
    expect(pastedNames("# nothing\n\n# at all")).toEqual([]);
  });
});

describe("a name a shell would accept", () => {
  it.each(["A", "_x", "NODE_ENV", "X1"])("%s is one", (name) => {
    expect(isVariableName(name)).toBe(true);
  });
  it.each(["", "1A", "my-var", "a b", "A.B"])("%s is not", (name) => {
    expect(isVariableName(name)).toBe(false);
  });
});

describe("where the file may go", () => {
  /**
   * **The same two conditions the server checks, read off the server.**
   * `check_env_file` refuses a leading `/` and a `..` segment; a field that
   * refused more than that would stop somebody writing a path that works, and
   * one that refused less would promise a write the server rejects.
   */
  it("checks what check_env_file checks", () => {
    expect(ENVIRONMENTS).toContain("fn check_env_file(");
    expect(ENVIRONMENTS).toContain(`path.starts_with('/') || path.split('/').any(|part| part == "..")`);
  });

  it("wants a name", () => {
    expect(fileFault("")).toBe(COPY.variables.fileMissing);
    expect(fileFault("   ")).toBe(COPY.variables.fileMissing);
  });

  it("refuses a leading slash", () => {
    expect(fileFault("/etc/app.env")).toBe(COPY.variables.fileAbsolute);
  });

  it("refuses a path out of the workspace", () => {
    expect(fileFault("../x")).toBe(COPY.variables.fileEscapes);
    expect(fileFault("a/../../b")).toBe(COPY.variables.fileEscapes);
  });

  /** `..` as a segment, not as a substring: `..env` is a filename. */
  it("takes a name that merely starts with dots", () => {
    expect(fileFault("..env")).toBe("");
    expect(fileFault("config/.env.local")).toBe("");
  });

  it("takes an ordinary relative path", () => {
    expect(fileFault(".env")).toBe("");
    expect(fileFault("apps/web/.env")).toBe("");
  });
});

/**
 * **The one statement `Save` and the field share.**
 *
 * They were two expressions saying the same thing, which is how a `Save` goes
 * live over a path the field directly above it is refusing. Each case below is
 * about them agreeing rather than about the sentence, which `fileFault` covers.
 */
describe("whether the editor may save", () => {
  it("has nothing to refuse when there is no file", () => {
    expect(fileFaultFor(null, 2)).toBe("");
  });

  /* The toggle is already dead and the line under it says why. Refusing a
     second time, in a second place, would be two sentences about one fact. */
  it("has nothing to refuse when there is nowhere for it to land", () => {
    expect(fileFaultFor(".env", 0)).toBe("");
    expect(fileFaultFor("/etc/app.env", 0)).toBe("");
  });

  it("refuses exactly what the field refuses", () => {
    for (const path of ["", "/etc/app.env", "../x", ".env", "apps/web/.env"]) {
      expect(fileFaultFor(path, 2)).toBe(fileFault(path));
    }
  });
});

describe("where it lands", () => {
  it("is one line per repository", () => {
    expect(landsIn(["acme/web", "acme/ledger"], ".env")).toEqual([
      "acme/web/.env",
      "acme/ledger/.env",
    ]);
  });

  it("is nothing when there is nowhere to land", () => {
    expect(landsIn([], ".env")).toEqual([]);
  });
});

describe("D3 — which environments a project may point at", () => {
  const env = (path: string) => ({ path, id: path });

  /**
   * **The comparison the server makes, read off the server.**
   *
   * `Environments::select` writes this into the statement that does the update.
   * A picker that offered a different set would offer a choice the server
   * refuses, which reads as a broken button rather than as a rule — and
   * `reachableFrom` is this expression, in TypeScript.
   *
   * **The refusal's sentence was asserted here too and is not any more.** It is
   * `copy.test.ts`'s, under "the ones the server says as well", which holds
   * `picker.refused` to the same source. Two assertions no single mutation can
   * tell apart are one assertion written twice — and this was the copy that
   * broke, because it was pinned to the exact point at which a `format!`
   * literal was wrapped rather than to anything about the rule.
   */
  it("compares what select compares", () => {
    expect(ENVIRONMENTS).toContain("subpath(e.path, 0, 2) = subpath(p.path, 0, 2)");
  });

  it("offers what shares the project's root", () => {
    const { near, far } = reachableFrom("d/backend/ledger_rounding", [
      env("d/backend/acme_production"),
      env("d/backend/acme_staging"),
      env("u/kevin/ledger_sandbox"),
      env("d/platform/shared"),
    ]);
    expect(near.map((e) => e.path)).toEqual([
      "d/backend/acme_production",
      "d/backend/acme_staging",
    ]);
    expect(far.map((e) => e.path)).toEqual(["u/kevin/ledger_sandbox", "d/platform/shared"]);
  });

  /**
   * **The bait.** Both lists would be plausible if everything were in one root,
   * so the case that matters is a project in somebody's own space with a
   * directory's environment in front of it — the wrong turn the prototype's
   * findings say creation leaves open.
   */
  it("keeps a directory's environment away from a personal project", () => {
    const { near, far } = reachableFrom("u/kevin/ledger_rounding", [
      env("d/backend/acme_production"),
      env("u/kevin/ledger_sandbox"),
    ]);
    expect(near.map((e) => e.path)).toEqual(["u/kevin/ledger_sandbox"]);
    expect(far.map((e) => e.path)).toEqual(["d/backend/acme_production"]);
  });

  /** Two people may each have one, and neither reaches the other's. */
  it("keeps two personal roots apart", () => {
    const { near } = reachableFrom("u/kevin/p", [env("u/ana/acme"), env("u/kevin/acme")]);
    expect(near.map((e) => e.path)).toEqual(["u/kevin/acme"]);
  });

  it("is the first two labels and nothing else", () => {
    expect(permissionRoot("d/backend/acme_production")).toBe("d/backend");
    expect(permissionRoot("u/kevin/a/b/c")).toBe("u/kevin");
    expect(permissionRoot("d/backend")).toBe("d/backend");
  });
});

describe("precedence — what this environment overrides", () => {
  const theirs = { "acme/web": ["NODE_ENV", "DATABASE_URL"], "acme/ledger": ["DATABASE_URL"] };
  const repos = ["acme/web", "acme/ledger"];

  it("names every repository that sets the same variable", () => {
    expect(overriddenBy(repos, theirs, "DATABASE_URL")).toEqual(["acme/web", "acme/ledger"]);
  });

  it("names one when only one does", () => {
    expect(overriddenBy(repos, theirs, "NODE_ENV")).toEqual(["acme/web"]);
  });

  /** Nothing to strike is nothing drawn — not an empty line under the row. */
  it("names nothing when nothing collides", () => {
    expect(overriddenBy(repos, theirs, "REDIS_HOST")).toEqual([]);
  });

  /**
   * A repository that is not in this environment does not override anything in
   * it, however many variables of that name it has: the strike is about what
   * this session will check out.
   */
  it("ignores a repository this environment does not bring", () => {
    expect(overriddenBy(["acme/ledger"], theirs, "NODE_ENV")).toEqual([]);
  });

  /** In checkout order, which is the order the row above them is in. */
  it("keeps the repositories in their own order", () => {
    expect(overriddenBy(["acme/ledger", "acme/web"], theirs, "DATABASE_URL")).toEqual([
      "acme/ledger",
      "acme/web",
    ]);
  });
});

/**
 * **Where this environment's variables are, which is the address a reveal is
 * asked at.**
 *
 * One route in the product hands a stored value back and it is reached by
 * scope and name, so the scope is a thing two codebases have to agree on
 * exactly. The server builds it in `crate::environments::env_scope`; this is
 * the client's half, and the two are held together here rather than left to a
 * 404 nobody can explain.
 *
 * The assertion is on the *format string*, not on a sentence about it: the
 * Rust spells `format!("environment:{id}")`, and a change to that line is what
 * this has to notice.
 */
describe("where an environment's variables are in the vault", () => {
  it("is the scope the server writes them at", () => {
    expect(ENVIRONMENTS, "env_scope is what this is paired with").toContain(
      "pub fn env_scope(",
    );
    expect(ENVIRONMENTS).toContain('format!("environment:{id}")');
    expect(vaultScope("env_01k6m4")).toBe("environment:env_01k6m4");
  });

  /** By id, because a name is free text, it changes, and this is a URL path. */
  it("addresses it by id and nothing else", () => {
    expect(vaultScope("env_01k6m4")).not.toContain("Acme");
    expect(vaultScope("env_01k6m4").split(":")).toHaveLength(2);
  });
});
