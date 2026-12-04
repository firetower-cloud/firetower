/**
 * What the header chip says, and every state the approved prototype names.
 *
 * ## The assertion is the name on the chip, not the call that moved it
 *
 * There is no renderer in this project's tests — `test/hooks.ts` says why —
 * so the question *does the chip follow `current`* has to be answerable
 * without one, and that is what `chipFace` is for: the chip draws exactly
 * what it returns and nothing else.
 *
 * Every case below answers `organization: Acme` while `current` moves. The
 * three organisation-shaped fields on `/auth/me` differ in exactly one
 * respect — only `current` moves on a switch — so a client wired to
 * `organization`, or to `/bootstrap`'s `installationId`, keeps saying *Acme*
 * after somebody has moved to Northwind. These tests fail for both.
 */
import { describe, expect, it } from "vitest";
import { chipFace, markOf, movedUnderneath, orgChrome, type Org } from "~/api/orgs";

const ACME: Org = { id: "o_acme", name: "Acme", role: "admin" };
const NORTHWIND: Org = { id: "o_north", name: "Northwind", role: "member" };
const LEDGER: Org = { id: "o_ledger", name: "Ledger Ops", role: "member" };

/** `/auth/me`, with the installation's organisation pinned to Acme. */
const me = (orgs: Org[], current: Org | null) => ({
  organization: { id: ACME.id, name: ACME.name },
  organizations: orgs,
  current: current ? { id: current.id, name: current.name } : null,
});

const chrome = (orgs: Org[], current: Org | null, lastSeen: Org | null = null) =>
  orgChrome({ me: me(orgs, current), answered: true, lastSeen, reach: "live" });

/** The registry's name for this Firetower: the installation's organisation. */
const FIRETOWER = "Acme";

describe("which organisation the chip names", () => {
  it("follows me.current, while the installation's organisation stays put", () => {
    expect(chipFace(chrome([ACME, NORTHWIND], ACME), FIRETOWER).name).toBe("Acme");
    expect(chipFace(chrome([ACME, NORTHWIND], NORTHWIND), FIRETOWER).name).toBe("Northwind");
    expect(chipFace(chrome([ACME, NORTHWIND, LEDGER], LEDGER), FIRETOWER).name).toBe("Ledger Ops");
  });

  /* The organisation's mark is two letters, because one is not a mark. The
     Firetower keeps its single letter, which is what the chip has always
     drawn and what somebody with one organisation still sees. */
  it("takes the organisation's monogram, and the Firetower's initial", () => {
    expect(chipFace(chrome([ACME, NORTHWIND], NORTHWIND), FIRETOWER).mark).toBe("monogram");
    expect(chipFace(chrome([ACME], ACME), FIRETOWER).mark).toBe("initial");
    expect(markOf("Northwind")).toBe("No");
    expect(markOf("Ledger Ops")).toBe("Lo");
    expect(markOf("Acme")).toBe("Ac");
  });
});

describe("one organisation", () => {
  /**
   * Every installation today. The chip is the one that shipped: the
   * Firetower's name, its initial, and a sheet that opens on Firetowers.
   */
  it("draws nothing new", () => {
    const face = chipFace(chrome([ACME], ACME), FIRETOWER);
    expect(face).toEqual({ name: FIRETOWER, mark: "initial", organisations: false });
  });

  it("gains the organisations the moment there is a second", () => {
    expect(chipFace(chrome([ACME, NORTHWIND], ACME), FIRETOWER).organisations).toBe(true);
  });
});

describe("the startup window", () => {
  /**
   * **On a phone this is every cold start.** `/bootstrap` answers first and
   * carries an organisation name; the registry carries one too. Drawing
   * either would be a wrong name corrected a moment later, so the chip names
   * nothing at all until `current` is in hand.
   */
  it("names nothing before /auth/me answers", () => {
    const settling = orgChrome({ me: undefined, answered: false, lastSeen: null, reach: "live" });
    expect(settling).toEqual({ at: "settling" });
    expect(chipFace(settling, FIRETOWER).name).toBeNull();
  });

  it("settles into the Firetower rather than pulsing when it is not answering", () => {
    const off = orgChrome({ me: undefined, answered: false, lastSeen: null, reach: "unreachable" });
    expect(off).toEqual({ at: "nothing" });
    expect(chipFace(off, FIRETOWER).name).toBe(FIRETOWER);
  });
});

describe("a membership that ends while you are looking at it", () => {
  it("is the organisation this app was in, and the ones left are offered", () => {
    expect(chrome([NORTHWIND], null, ACME)).toEqual({ at: "gone", lost: ACME, others: [NORTHWIND] });
  });

  it("is still that state when there are none left", () => {
    expect(chrome([], null, ACME)).toEqual({ at: "gone", lost: ACME, others: [] });
  });

  /**
   * **A caller with no session row is not told they were removed from
   * anything.** `/auth/me` answers `current: null` for somebody a trusted
   * proxy identified, which is the same answer it gives after a revocation.
   * Having watched the transition is what tells them apart.
   */
  it("claims nothing when this app never saw an organisation", () => {
    expect(chrome([ACME, NORTHWIND], null, null)).toEqual({ at: "nothing" });
  });

  it("claims nothing when the one last seen is still a membership", () => {
    expect(chrome([ACME, NORTHWIND], null, ACME)).toEqual({ at: "nothing" });
  });
});

describe("a switch made on another device on this sign-in", () => {
  /* Same rule as the desktop's, and the same reason: the organisation is on
     the session row, so a move made elsewhere on the same sign-in reaches
     here — and the app has to notice rather than draw the old name over the
     new organisation's work. */
  it("is a move, and this app's own switch is not", () => {
    expect(movedUnderneath("o_acme", "o_north")).toBe(true);
    expect(movedUnderneath(null, "o_acme")).toBe(false);
    expect(movedUnderneath("o_acme", "o_acme")).toBe(false);
    expect(movedUnderneath("o_acme", null)).toBe(false);
  });
});
