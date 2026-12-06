/**
 * **Every string a GitHub trigger shows is in the copy sheet, verbatim.**
 *
 * Asserted against the file rather than reviewed against it. The three
 * engineers before this one each verified theirs with `grep -F` by hand and
 * said so; this is the same check, and it cannot be forgotten by the next
 * person to add a sentence.
 *
 * Two halves, and the second is the one that catches drift:
 *
 * 1. Every exported string is somewhere in `docs/triggers/pass-one-copy.tsv`.
 * 2. **Nothing in `copy.ts` is in the sheet's cut table.** Twenty-five
 *    strings the prototype drew are deliberately not shipped — the spend
 *    limit, the filter rows, provenance suppression, the redelivery banner,
 *    and three row tags nothing in this pass can set. Resurrecting one would
 *    pass the first check and fail this one.
 */
import { describe, expect, it } from "vitest";
import { readFileSync } from "node:fs";
import * as COPY from "./copy";

const SHEET = readFileSync(
  new URL("../../../../docs/triggers/pass-one-copy.tsv", import.meta.url),
  "utf8",
);

/** The sheet, split at the cut table: what ships, and what deliberately does not. */
const [SHIPPED, CUT] = (() => {
  const at = SHEET.indexOf("# CUT —");
  return at < 0 ? [SHEET, ""] : [SHEET.slice(0, at), SHEET.slice(at)];
})();

/**
 * The sentences the format helpers produce, with the sheet's own example
 * values in them.
 *
 * The values matter: the sheet writes each of these about a particular
 * repository or address, so feeding it anything else would assert a sentence
 * the sheet does not contain and the check would be about this file rather
 * than about the sheet.
 */
const COMPOSED = [
  COPY.errAdmin("firetower-cloud/firetower"),
  COPY.errHookLimit("firetower-cloud/firetower"),
  COPY.errNoRepo("firetower-cloud/ft-worker"),
  COPY.deleteBody("firetower-cloud/firetower"),
  COPY.deadLocalhost("http://localhost:8099"),
  COPY.countOf(10, 214),
];

describe("the strings a trigger shows", () => {
  it("are all in the pass-one copy sheet, verbatim", () => {
    const said = Object.entries(COPY)
      .filter(([, v]) => typeof v === "string")
      .map(([k, v]) => [k, v as string] as const);

    // A guard on the guard: an empty list would pass every assertion below.
    expect(said.length).toBeGreaterThan(50);

    for (const [name, value] of said) {
      expect(SHIPPED, `${name} = ${JSON.stringify(value)} is not in the sheet`).toContain(value);
    }
    for (const value of COMPOSED) {
      expect(SHIPPED, `${JSON.stringify(value)} is not in the sheet`).toContain(value);
    }
  });

  /**
   * **A cut string is worse than a missing one**, which is the reason this
   * half exists. The three row tags the prototype drew for health —
   * `Signed out of GitHub`, `GitHub turned it off`, `Repository gone` —
   * describe failures nothing in this pass can detect, and a tag describing a
   * failure the system cannot detect reads as coverage that does not exist.
   */
  it("include nothing from the sheet's cut table", () => {
    for (const gone of [
      "Signed out of GitHub",
      "GitHub turned it off",
      "Repository gone",
      "Kept hitting its limit",
      "runs an hour",
      "Only when",
      "+ Add a filter",
      "Send it again",
      "Firetower opened this one",
      "Nothing answered. Firetower was not running.",
      "+ New trigger",
      "Anything else GitHub sends",
    ]) {
      expect(CUT, `${gone} should be in the cut table`).toContain(gone);
      for (const [name, value] of Object.entries(COPY)) {
        if (typeof value !== "string") continue;
        expect(value, `${name} resurrects a cut string`).not.toContain(gone);
      }
    }
  });

  /**
   * **The first column is a timestamp and the word is never `Listening`**
   * (D17). A column of `Yes` is the same assertion whether the last proof was
   * four minutes or four months old, and it stops being read within a week.
   */
  it("name the list's first GitHub column Last heard", () => {
    expect(COPY.COL_HEARD).toBe("Last heard");
    expect(COPY.COL_HEARD).not.toBe("Listening");
  });

  /**
   * **The word `ping` appears nowhere a customer can read.** The prototype
   * cut a sentence defining it: it is GitHub's word for a thing Firetower
   * does not ask for and nobody needs to know the name of.
   */
  it("never say ping", () => {
    for (const [name, value] of Object.entries(COPY)) {
      if (typeof value !== "string") continue;
      expect(value.toLowerCase(), `${name} says ping`).not.toContain("ping");
    }
    for (const value of COMPOSED) {
      expect(value.toLowerCase()).not.toContain("ping");
    }
  });

  /**
   * **No webhook address and no secret, in any state.** The dead end names
   * the address this Firetower *answers on*, which is the thing a person
   * would have to change; it must never name the path GitHub posts to.
   */
  it("never carry the address GitHub posts to", () => {
    for (const value of [...Object.values(COPY).filter((v) => typeof v === "string"), ...COMPOSED]) {
      expect(value as string).not.toContain("/hooks/");
      expect((value as string).toLowerCase()).not.toContain("secret");
    }
  });
});
