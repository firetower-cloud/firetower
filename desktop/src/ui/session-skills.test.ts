import { describe, expect, it } from "vitest";
import { skillChoices } from "./StartComposer";

/**
 * What the composer's "+" menu offers, and what a session starts with.
 *
 * **The reported bug.** Picking a profile replaced the menu's list with the
 * profile's `skillScope`, so the rest of the person's library was unreachable
 * by construction: no search could surface it and there was no way to hand one
 * agent one extra skill for one run. The profile's set is still first and still
 * on; the library follows it, off, and switching one on lasts as long as the
 * session being started.
 *
 * **Selection is two sets because it has to say two things.** `muted` alone —
 * the offered list minus what was unticked — can only subtract. These tests
 * pin both directions, and that the count the chip reports is the list the
 * payload carries, which has disagreed here before.
 */
const skill = (id: string, over: Partial<{ displayName: string; name: string }> = {}) => ({
  id,
  name: id,
  ...over,
});

/** Everything reachable, in the library's order. */
const ALL = [
  skill("sk_always"),
  skill("sk_house"),
  skill("sk_changelog"),
  skill("sk_sheets"),
  skill("sk_theirs"),
];

/** `sk_theirs` is reachable and not installed: a colleague's, shared. */
const INSTALLED = new Set(["sk_always", "sk_house", "sk_changelog", "sk_sheets"]);

const seen = (over: Partial<{ required: Set<string>; unconnected: Set<string> }> = {}) => ({
  installed: INSTALLED,
  required: new Set<string>(),
  unconnected: new Set<string>(),
  ...over,
});

const nothing = { muted: new Set<string>(), added: new Set<string>() };

/** What the menu draws, in order, with an asterisk on what is on. */
const drawn = (rows: ReturnType<typeof skillChoices<(typeof ALL)[number]>>) =>
  rows.map((r) => `${r.extra ? "+" : "-"}${r.skill.id}${r.on ? "*" : ""}`);

/** What the payload carries. */
const sent = (rows: ReturnType<typeof skillChoices<(typeof ALL)[number]>>) =>
  rows.filter((r) => r.on).map((r) => r.skill.id);

describe("a profile is picked", () => {
  const scope = ["sk_house"];

  it("puts the profile's skills first and on, and the rest of the library under them, off", () => {
    const rows = skillChoices(ALL, scope, seen(), nothing);
    expect(drawn(rows)).toEqual([
      "-sk_house*",
      "+sk_always",
      "+sk_changelog",
      "+sk_sheets",
    ]);
  });

  it("starts with the profile's set and nothing else", () => {
    expect(sent(skillChoices(ALL, scope, seen(), nothing))).toEqual(["sk_house"]);
  });

  it("sends an extra that was switched on for this session", () => {
    const rows = skillChoices(ALL, scope, seen(), {
      muted: new Set(),
      added: new Set(["sk_changelog"]),
    });
    expect(sent(rows)).toEqual(["sk_house", "sk_changelog"]);
    // And only that one: switching one on is not switching the library on.
    expect(drawn(rows)).toEqual([
      "-sk_house*",
      "+sk_always",
      "+sk_changelog*",
      "+sk_sheets",
    ]);
  });

  it("drops a profile skill that was switched off", () => {
    const rows = skillChoices(ALL, scope, seen(), {
      muted: new Set(["sk_house"]),
      added: new Set(["sk_changelog"]),
    });
    expect(sent(rows)).toEqual(["sk_changelog"]);
  });

  it("offers nothing the person has not installed, however reachable it is", () => {
    // `sk_theirs` is visible to this person and not in their library. The menu
    // is their library plus whatever the profile named, which is the set they
    // could have chosen for themselves.
    const rows = skillChoices(ALL, scope, seen(), nothing);
    expect(rows.some((r) => r.skill.id === "sk_theirs")).toBe(false);
  });

  it("still offers a profile's skill that the person never installed", () => {
    // A profile may name one, and that is the profile's to decide — it is on,
    // in the first group, exactly as the server resolves it.
    const rows = skillChoices(ALL, ["sk_theirs"], seen(), nothing);
    expect(drawn(rows)[0]).toBe("-sk_theirs*");
  });
});

describe("no profile is picked", () => {
  it("is the whole library, one group, on — which is how the menu always read", () => {
    const rows = skillChoices(ALL, null, seen(), nothing);
    expect(drawn(rows)).toEqual([
      "-sk_always*",
      "-sk_house*",
      "-sk_changelog*",
      "-sk_sheets*",
    ]);
  });

  it("drops what was unticked, and nothing else changed", () => {
    const rows = skillChoices(ALL, null, seen(), {
      muted: new Set(["sk_sheets"]),
      // Meaningless here and must stay so: with no profile there is no second
      // group for `added` to speak for.
      added: new Set(["sk_theirs"]),
    });
    expect(sent(rows)).toEqual(["sk_always", "sk_house", "sk_changelog"]);
  });
});

describe("what the library says about a row", () => {
  const scope = ["sk_house"];

  it("keeps a required skill on and locked, in whichever group it lands", () => {
    const rows = skillChoices(ALL, scope, seen({ required: new Set(["sk_always"]) }), nothing);
    const always = rows.find((r) => r.skill.id === "sk_always")!;
    expect(always).toMatchObject({ extra: true, on: true, locked: true });
    // Switched off is not a thing it can be: a Firetower feature is built on
    // it, and a profile that simply does not name it must not take it away.
    const muted = skillChoices(ALL, scope, seen({ required: new Set(["sk_always"]) }), {
      muted: new Set(["sk_always"]),
      added: new Set(),
    });
    expect(muted.find((r) => r.skill.id === "sk_always")!.on).toBe(true);
  });

  it("leaves an unconnected server out, and marks it for the warning", () => {
    const rows = skillChoices(ALL, scope, seen({ unconnected: new Set(["sk_house"]) }), nothing);
    expect(rows.find((r) => r.skill.id === "sk_house")).toMatchObject({ short: true, on: false });
    expect(sent(rows)).toEqual([]);
  });

  it("will not let switching an unconnected extra on send it", () => {
    // The row draws the warning instead of a switch, so this is unreachable
    // from the menu — and the set it would be in cannot override the fact.
    const rows = skillChoices(ALL, scope, seen({ unconnected: new Set(["sk_sheets"]) }), {
      muted: new Set(),
      added: new Set(["sk_sheets"]),
    });
    expect(sent(rows)).toEqual(["sk_house"]);
  });
});
