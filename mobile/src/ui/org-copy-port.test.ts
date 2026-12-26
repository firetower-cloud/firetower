/**
 * The phone's copy and the desk's say the same words.
 *
 * `mobile/src/ui/org-copy.ts` is a port of `desktop/src/ui/org-copy.ts` and
 * the header of each says it has to stay one. Written down is not enforced:
 * there is no shared package between the two clients, so nothing but this
 * stops the phone telling somebody they are no longer a member of Acme while
 * the desk says something else about the same event. A person moves between
 * these two surfaces.
 *
 * **It is the same test in both suites, and that is the path filters' doing.**
 * `desktop.yml` runs on `desktop/**` and `mobile.yml` on `mobile/**`, so a
 * change to one client's copy never runs the other client's suite. One copy
 * of this would be checked on exactly half of the edits it exists to catch.
 *
 * Read as text rather than imported, because the two live in different
 * packages with different resolvers and the question is about what is
 * written, not about what either package can load.
 *
 * ## The two deliberate differences
 *
 * Listed here, so adding a third is a decision somebody writes down rather
 * than a drift nobody sees:
 *
 * * `switchTo` **was** the desk's: one `⌘K` row per other membership, which
 *   this client had no palette to draw. The desk has no palette either now —
 *   it was removed with the chord that opened it — so the string is declared
 *   by neither and the desk-only list is empty. Kept as a sentence rather
 *   than deleted, because an empty list with no explanation reads as one
 *   nobody has filled in.
 * * `ORGANISATIONS`, `FIRETOWERS` and `connected` are the phone's. Its sheet
 *   needs a title and carries the row to the fleet, which the desk's popover
 *   does not — in a window the title bar already asks which Firetower, and in
 *   a browser there is nothing to ask.
 *
 * ## And a third, which this file cannot see
 *
 * `YOU_ARE_HERE` is declared by both and **drawn only by the phone**. The
 * desk's popover puts the organisation you are in above the list rather than
 * in it, so there is no row left to append it to. The two above are about
 * which module declares a name and are checked below; this one is about which
 * client draws one, and nothing checks it. It is written here and in
 * `org-copy.ts` beside the export, which is the whole of the enforcement.
 *
 * `SET_UP_AN_ORGANISATION`, `orWait`, `SET_ONE_UP` and `paidOn` are the same
 * shape the other way round: declared by both and **drawn only by the desk**.
 * They are the half of the no-organisation door that offers to sell one, and
 * buying an organisation is web-only for now — so the phone draws
 * `NO_ORGANISATION` and `askForAnInvitation`, which both clients also
 * declare, and nothing else. Declared on both rather than split into a
 * desk-only module because the day the phone can buy one, the words it needs
 * are already here and already held to the desk's.
 */
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

const DESK = new URL("../../../desktop/src/ui/org-copy.ts", import.meta.url);
const PHONE = new URL("../../../mobile/src/ui/org-copy.ts", import.meta.url);

/** Only the desk declares these. Empty since `switchTo` went with ⌘K. */
const DESK_ONLY: string[] = [];
/** Only the phone does. */
const PHONE_ONLY = ["ORGANISATIONS", "FIRETOWERS", "connected"];

/**
 * Every exported string in a copy module, as `name → what it produces`.
 *
 * A plain constant gives its literal; a template function gives its template
 * with the parameter left in, which is what makes
 * `You are no longer a member of ${org}.` comparable across two files that
 * both have to produce exactly that sentence.
 */
function strings(at: URL): Map<string, string> {
  const source = readFileSync(at, "utf8");
  const out = new Map<string, string>();
  /* Constants: export const NAME = "..."; */
  for (const m of source.matchAll(/^export const (\w+) = "([^"]*)";$/gm)) {
    out.set(m[1], m[2]);
  }
  /* Templates: export const name = (arg: T) => `...`; */
  for (const m of source.matchAll(/^export const (\w+) = \([^)]*\) => `([^`]*)`;$/gm)) {
    out.set(m[1], m[2]);
  }
  /* The one record: ROLE = { admin: "...", member: "..." }. */
  const role = source.match(/^export const ROLE = \{ admin: "([^"]*)", member: "([^"]*)" \}/m);
  if (role) {
    out.set("ROLE.admin", role[1]);
    out.set("ROLE.member", role[2]);
  }
  return out;
}

describe("the phone's switcher copy is the desk's", () => {
  const desk = strings(DESK);
  const phone = strings(PHONE);

  /* The control on everything below: a regex that matched nothing would make
     two empty maps equal, which is the shape of a check that cannot fail. */
  it("reads both files", () => {
    expect(desk.size).toBeGreaterThan(10);
    expect(phone.size).toBeGreaterThan(10);
    expect(desk.get("SIGN_OUT")).toBe("Sign out");
    expect(phone.get("UNREACHABLE")).toBe("Can’t reach this Firetower.");
  });

  it("declares the same names, bar the two differences each side is allowed", () => {
    const shared = (m: Map<string, string>, only: string[]) =>
      [...m.keys()].filter((k) => !only.includes(k)).sort();
    expect(shared(phone, PHONE_ONLY)).toEqual(shared(desk, DESK_ONLY));
  });

  it("says the same thing for every one of them", () => {
    for (const [name, said] of desk) {
      if (DESK_ONLY.includes(name)) continue;
      expect(phone.get(name), `${name} differs between the two clients`).toBe(said);
    }
  });
});
