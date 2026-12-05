/**
 * The two clients and the control plane say the same words about signing in.
 *
 * Three claims, and the middle one is load-bearing in a way the other two
 * are not.
 *
 * 1. **The desk's copy and the phone's are one set.** The reason
 *    `org-copy-port.test.ts` gives: there is no shared package between the
 *    two clients, and a person moves between the two surfaces.
 *
 * 2. **Every sentence the clients quote from the server is the server's.**
 *    `POST /auth/challenge/answer` answers four refusals with one status and
 *    one `ErrorCode`, and one of them keeps you on the code form while three
 *    end the attempt. The client tells them apart by the sentence, so a
 *    sentence that drifts is not a cosmetic difference: it is a code form
 *    that stops recognising *out of guesses* and strands somebody on a
 *    challenge the server has thrown away. This is what makes that safe —
 *    the drift is a red suite rather than a silent behaviour change.
 *
 * 3. **The number of guesses the client counts down from is the server's.**
 *    The refusal carries no count, so the client has to know `WRONG`.
 *
 * The two sequencers are held to each other at the bottom, whole-file: the
 * phone's is a verbatim port of the desk's bar two lines, both of which are
 * named here.
 *
 * **It is the same test in both suites, and that is the path filters'
 * doing.** `desktop.yml` runs on `desktop/**` and `mobile.yml` on
 * `mobile/**`, so a change to one client never runs the other's suite. Both
 * workflows also watch `crates/ft-server/src/auth/copy.rs` and
 * `challenge.rs`, which is what makes claims 2 and 3 run on the edit that
 * would break them.
 *
 * Read as text rather than imported: the Rust is not importable, and the two
 * clients live in different packages with different resolvers.
 */
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

const DESK_COPY = new URL("../../../desktop/src/ui/signin-copy.ts", import.meta.url);
const PHONE_COPY = new URL("../../../mobile/src/ui/signin-copy.ts", import.meta.url);
const DESK_FLOW = new URL("../../../desktop/src/signin.ts", import.meta.url);
const PHONE_FLOW = new URL("../../../mobile/src/api/signin.ts", import.meta.url);
const SERVER_COPY = new URL("../../../crates/ft-server/src/auth/copy.rs", import.meta.url);
const SERVER_CHALLENGE = new URL("../../../crates/ft-server/src/auth/challenge.rs", import.meta.url);

/**
 * The constants a client quotes rather than writes.
 *
 * Listed rather than inferred from the names that happen to match, so that
 * adding a tenth is a decision somebody writes down. The check below also
 * runs the other way: a client constant whose name is a server constant's
 * and is **not** in this list fails, because it is a sentence that looks
 * quoted and is not held to anything.
 */
const FROM_THE_SERVER = [
  "WRONG_CODE",
  "OUT_OF_GUESSES",
  "CODE_EXPIRED",
  "CHALLENGE_UNKNOWN",
  "TOO_MANY_CODES",
  "NO_ADDRESS_TO_SEND_TO",
  "COULD_NOT_SEND",
  "NO_CODE_NEEDED",
  "NEEDS_A_CODE",
];

/**
 * Every exported string in a client copy module, as `name → what it
 * produces`.
 *
 * A constant gives its literal; a template function gives its template with
 * the parameters left in, which is what makes `A code went to ${masked}.`
 * comparable across two files that both have to produce that sentence.
 */
function strings(at: URL): Map<string, string> {
  const source = readFileSync(at, "utf8");
  const out = new Map<string, string>();
  /* Constants, on one line or wrapped onto the next by the formatter. */
  for (const m of source.matchAll(/^export const (\w+) =\s*\n?\s*"([^"]*)";$/gm)) {
    out.set(m[1], m[2]);
  }
  /* Templates: export const name = (args) => `...`; */
  for (const m of source.matchAll(/^export const (\w+) = \([^)]*\) =>\s*\n?\s*`([^`]*)`;$/gm)) {
    out.set(m[1], m[2]);
  }
  /* The one conditional: a singular and a plural. */
  const both = source.match(
    /^export const (\w+) = \(n: number\) => \(n === 1 \? "([^"]*)" : `([^`]*)`\);$/m,
  );
  if (both) {
    out.set(`${both[1]}.one`, both[2]);
    out.set(`${both[1]}.many`, both[3]);
  }
  return out;
}

/**
 * Every `pub const NAME: &str = "…";` in a Rust module.
 *
 * Rust's line continuation is applied: a `\` at the end of a line eats the
 * newline and the next line's leading whitespace, so the literal in the
 * source is not the string the server sends.
 */
function rustStrings(at: URL): Map<string, string> {
  const source = readFileSync(at, "utf8");
  const out = new Map<string, string>();
  for (const m of source.matchAll(/pub const (\w+): &str =\s*"([^"]*)";/g)) {
    out.set(m[1], m[2].replace(/\\\n\s*/g, ""));
  }
  return out;
}

describe("the phone's sign-in copy is the desk's", () => {
  const desk = strings(DESK_COPY);
  const phone = strings(PHONE_COPY);

  /* The control on everything below: a regex that matched nothing would make
     two empty maps equal, which is the shape of a check that cannot fail. */
  it("reads both files", () => {
    expect(desk.size).toBeGreaterThan(15);
    expect(phone.size).toBeGreaterThan(15);
    expect(desk.get("CHECK_YOUR_EMAIL")).toBe("Check your email");
    expect(phone.get("triesLeft.one")).toBe("1 try left");
  });

  it("declares the same names", () => {
    expect([...phone.keys()].sort()).toEqual([...desk.keys()].sort());
  });

  it("says the same thing for every one of them", () => {
    for (const [name, said] of desk) {
      expect(phone.get(name), `${name} differs between the two clients`).toBe(said);
    }
  });
});

describe("the sentences the clients quote are the server's", () => {
  const server = rustStrings(SERVER_COPY);
  const desk = strings(DESK_COPY);

  it("read the Rust", () => {
    expect(server.size).toBeGreaterThanOrEqual(FROM_THE_SERVER.length);
    // A continuation that was not joined would leave a backslash in here.
    expect(server.get("NO_ADDRESS_TO_SEND_TO")).toBe(
      "This account has no email address, so no code can be sent. Your password alone will sign you in until an administrator adds one.",
    );
  });

  for (const name of FROM_THE_SERVER) {
    it(`${name} is byte-for-byte what the server sends`, () => {
      const said = server.get(name);
      expect(said, `${name} is not a const in auth/copy.rs any more`).toBeTruthy();
      expect(desk.get(name)).toBe(said);
    });
  }

  /* And the other direction: a client constant that shares a name with a
     server one, and is not declared a quotation, is a sentence pretending to
     be held to something. */
  it("claims every server sentence it has a name for", () => {
    const shared = [...desk.keys()].filter((n) => server.has(n));
    expect(shared.sort()).toEqual([...FROM_THE_SERVER].sort());
  });
});

describe("the guesses the client counts down from", () => {
  it("are the ones the server allows", () => {
    const rust = readFileSync(SERVER_CHALLENGE, "utf8").match(/const WRONG: usize = (\d+);/);
    expect(rust, "WRONG is not a const in auth/challenge.rs any more").toBeTruthy();
    const client = readFileSync(DESK_FLOW, "utf8").match(/export const GUESSES = (\d+);/);
    expect(client, "GUESSES is not a const in signin.ts any more").toBeTruthy();
    expect(client?.[1]).toBe(rust?.[1]);
  });
});

describe("the phone's sign-in sequence is the desk's", () => {
  /**
   * The two documented differences, and nothing else.
   *
   * Whole-file rather than export by export, because this is a port rather
   * than a parallel implementation: every line of it has to mean the same
   * thing on both clients, including the comments that say why.
   */
  const PORTED = [
    [
      " * `mobile/src/api/signin.ts` is a port of this file, held to it by\n * `signin-port.test.ts`.",
      " * A port of `desktop/src/signin.ts`, held to it by `signin-port.test.ts`.\n * The only differences are the two import paths below.",
    ],
    ['from "~/probe";', 'from "~/api/probe";'],
  ] as const;

  it("is the same file, bar the header and the import", () => {
    let desk = readFileSync(DESK_FLOW, "utf8");
    for (const [from, to] of PORTED) {
      expect(desk, `the desk's sequencer no longer contains: ${from.slice(0, 40)}`).toContain(from);
      desk = desk.replace(from, to);
    }
    expect(readFileSync(PHONE_FLOW, "utf8")).toBe(desk);
  });
});
