/**
 * The sentences the invite sheet quotes from the server are the server's.
 *
 * **This is not a cosmetic check, and that is worth saying first.** The sheet
 * has one slot for a refusal and two places to put it: under the address when
 * the refusal is about the address, and at sheet level when it is about the
 * deployment or the asker. Nothing on the wire tells those apart —
 * `NO_WAY_TO_PROVE_AN_ADDRESS`, `NO_WAY_IN_FOR_A_NEW_ACCOUNT` and
 * `ALREADY_HERE` are all `InvalidRequest` with the same status — so
 * `aboutTheDeployment` tells them apart **by the sentence**.
 *
 * A reword on the server is therefore a placement bug here, and a silent one:
 * the refusal still appears, still reads correctly, and points at the address
 * field instead of at the deployment. This is what makes that a red suite
 * rather than a shrug. `signin-copy-port.test.ts` makes the same argument one
 * path over, and this file borrows its reader.
 *
 * **`desktop.yml` watches `crates/ft-server/src/invitations/copy.rs`** so that
 * this runs on the edit it exists to catch. A check that does not run on the
 * change it is checking is not a check.
 *
 * There is no phone half. `docs/which-surface.md`: *"Mobile reads and starts
 * work. It writes no access of any kind."* Inviting is a write to access, so
 * there is no second client for these to drift from.
 */
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import * as copy from "./invite-copy";

const SERVER = new URL("../../../../crates/ft-server/src/invitations/copy.rs", import.meta.url);

/**
 * Read the Rust the same way on every platform.
 *
 * `signin-copy-port.test.ts`'s reasoning, which is worth having in both
 * places: git on Windows checks out with CRLF, and [`rustStrings`] joins
 * Rust's line continuations by matching a backslash followed by a newline.
 * `\` + `\r\n` is not `\` + `\n`, so without this the two constants below
 * that span three lines come back with a stray carriage return in them — and
 * only those, which is the shape of a check that is green on two platforms
 * out of three.
 */
const read = (at: URL) => readFileSync(at, "utf8").replace(/\r\n/g, "\n");

/** `pub const NAME: &str = "…";`, with Rust's line continuations joined. */
function rustStrings(source: string): Map<string, string> {
  const out = new Map<string, string>();
  for (const m of source.matchAll(/pub const (\w+): &str =\s*"([^"]*)";/g)) {
    out.set(m[1], m[2].replace(/\\\n\s*/g, ""));
  }
  return out;
}

/**
 * The constants this client quotes rather than writes.
 *
 * Listed rather than inferred from the names that happen to match, so that
 * adding a fourth is a decision somebody writes down. The check below runs
 * the other way as well: a constant in `invite-copy.ts` whose name is a
 * server constant's and is **not** in this list fails, because it is a
 * sentence that looks quoted and is held to nothing.
 */
const QUOTED = [
  "NO_WAY_TO_PROVE_AN_ADDRESS",
  "NO_WAY_IN_FOR_A_NEW_ACCOUNT",
  "ONLY_AN_ADMINISTRATOR_MAY_INVITE",
] as const;

describe("the refusals the sheet places by their words", () => {
  const server = rustStrings(read(SERVER));

  /* The control on everything below. A regex that matched nothing would make
     every `toBe(undefined)` agree with every missing client constant, which
     is the shape of a check that cannot fail. */
  it("reads the server's copy module", () => {
    expect(server.size).toBeGreaterThan(5);
    expect(server.get("ALREADY_HERE")).toBe("That address is already in this organisation.");
    expect(server.get("NOT_OUTSTANDING")).toBe(
      "That invitation is not outstanding. It was accepted, withdrawn, or has expired.",
    );
  });

  it("quotes each of them character for character", () => {
    for (const name of QUOTED) {
      const said = server.get(name);
      expect(said, `${name} is not a constant in invitations/copy.rs`).toBeTruthy();
      expect((copy as Record<string, unknown>)[name], `${name} drifted from the server`).toBe(said);
    }
  });

  /**
   * **And nothing else in the module is a quotation in disguise.** A string
   * named after a server constant and not held to it is the failure this
   * whole file is about, arriving by the back door.
   */
  it("holds every client constant that shares a server constant's name", () => {
    for (const name of Object.keys(copy)) {
      if (!server.has(name)) continue;
      expect(QUOTED, `${name} looks quoted and is not in QUOTED`).toContain(name);
    }
  });

  /**
   * **The placement, over the real sentences.** This is the assertion the
   * file exists for: it reads the server's text rather than the client's
   * copy of it, so a reword that got past the two checks above — or a client
   * constant quietly edited to match a reword — still lands here.
   */
  it("puts the two door refusals at sheet level and the rest under the field", () => {
    expect(copy.aboutTheDeployment(400, server.get("NO_WAY_TO_PROVE_AN_ADDRESS")!)).toBe(true);
    expect(copy.aboutTheDeployment(400, server.get("NO_WAY_IN_FOR_A_NEW_ACCOUNT")!)).toBe(true);
    expect(copy.aboutTheDeployment(400, server.get("ALREADY_HERE")!)).toBe(false);
  });
});

/**
 * Where a refusal lands, asked of the function rather than of the markup.
 *
 * Both halves matter and they fail differently. A refusal about the
 * deployment under the address field points at the one thing that is fine; a
 * refusal about the address at sheet level is a sentence floating away from
 * the control it is about.
 */
describe("aboutTheDeployment", () => {
  /** `accounts::check_address`'s set is unbounded, so unknown goes under the
   *  field. That is the default and it is the right one. */
  it("sends an unrecognised refusal to the address field", () => {
    expect(copy.aboutTheDeployment(400, "that does not look like an email address")).toBe(false);
    expect(copy.aboutTheDeployment(400, "a person needs an email address")).toBe(false);
    expect(copy.aboutTheDeployment(400, "that address is too long")).toBe(false);
    expect(copy.aboutTheDeployment(undefined, "")).toBe(false);
  });

  /**
   * **The role refusal is caught by its status, not by its words**, which is
   * why a reword of it cannot move it. It is a race — the asker stopped being
   * an administrator between the pane drawing and the sheet submitting — and
   * it is about the asker rather than about the address.
   */
  it("sends a refusal of the asker to sheet level whatever it says", () => {
    expect(copy.aboutTheDeployment(403, copy.ONLY_AN_ADMINISTRATOR_MAY_INVITE)).toBe(true);
    expect(copy.aboutTheDeployment(403, "something nobody has written yet")).toBe(true);
    expect(copy.aboutTheDeployment(401, "")).toBe(true);
  });

  /** A near miss is a miss. The two sentences are matched whole. */
  it("does not match a sentence that merely starts the same way", () => {
    expect(copy.aboutTheDeployment(400, copy.NO_WAY_TO_PROVE_AN_ADDRESS.slice(0, 40))).toBe(false);
    expect(copy.aboutTheDeployment(400, `${copy.NO_WAY_TO_PROVE_AN_ADDRESS} `)).toBe(false);
  });
});
