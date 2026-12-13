/**
 * The home composer consults the folds, and sends what they resolve.
 *
 * `start.ts` being correct is `api/start.test.ts`'s question, and it is the
 * easier half. This is the other one, and it is the half both defects here
 * actually were: the fold can be perfect and the screen can still draw a flat
 * list of profiles and send a payload with no `team` and no `projectId` in it.
 * A chip that picks a project the launch never carries is the same defect as
 * no chip at all, wearing a control as a façade.
 *
 * **A rule rather than a test, because no test can enter this region.**
 * `vitest.config.ts` stubs `react-native` out and collects `src/**` +
 * `*.test.ts` only, so there is no renderer to ask and nothing under `app/`
 * is collected at all. `AGENTS.md` names this case: *a test checks what runs;
 * a rule checks what exists* — and the screen is the one place in this client
 * where a correct fold can be wired to nothing.
 */
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

const HOME = new URL("../../app/(tabs)/index.tsx", import.meta.url);
const SHEET = new URL("./ProfileSheet.tsx", import.meta.url);
const home = readFileSync(HOME, "utf8");
const sheet = readFileSync(SHEET, "utf8");

/** The object literal handed to `create.mutateAsync`, as written. */
const payload = home.match(/\.mutateAsync\(\{\s*data: \{([\s\S]*?)\n        \},/)?.[1];

describe("what the home actually sends", () => {
  /* The control. The assertions below are about the contents of one literal,
     and a regex that stopped matching it would make every `toContain` vacuous
     against `undefined`. */
  it("finds the payload it is about", () => {
    expect(payload, "no `mutateAsync({ data: { … } })` literal in the home").toBeTruthy();
    expect(payload).toContain("prompt");
  });

  it("carries who it starts through the one fold that can withhold a profile", () => {
    /* Not `profile: profileId` and `team: teamId` written out: `NewSession.team`
       refuses a team named alongside a profile that is not its lead, and
       `startedAs` is the only place that knows to drop the profile. Spelling
       the two fields here would reintroduce exactly that refusal. */
    expect(payload).toContain("...startedAs(profileId, teamId)");
    expect(payload).not.toMatch(/\bprofile: profileId/);
  });

  it("carries the project, which is the whole of being able to pick one", () => {
    expect(payload).toContain("projectId");
  });

  it("still carries what it carried before", () => {
    // The payload is one literal and these share it; a rewrite that dropped
    // one of them would be silent.
    for (const field of ["name", "prompt", "repos", "agent", "accountId", "branch", "hostId"]) {
      expect(payload, `the launch no longer sends ${field}`).toContain(field);
    }
  });
});

describe("what the home offers", () => {
  it("opens a project picker from a chip on the shelf", () => {
    expect(home).toContain('sheet === "project"');
    expect(home).toMatch(/id: "project"/);
  });

  it("hands the sheet the teams as well as the profiles", () => {
    // The sheet cannot group what it was never given, which is where the
    // flat list came from.
    expect(home).toMatch(/<ProfileSheet[\s\S]*?teams=\{teams\}[\s\S]*?\/>/);
    expect(home).toMatch(/<ProfileSheet[\s\S]*?teamId=\{teamId\}[\s\S]*?\/>/);
  });

  it("keeps both halves of the pick, so one does not strand the other", () => {
    expect(home).toContain("setProfileId(profile)");
    expect(home).toContain("setTeamId(team)");
  });
});

describe("what the sheet draws", () => {
  it("asks the fold that groups them rather than listing profiles flat", () => {
    expect(sheet).toContain("startables(profiles, teams)");
    expect(sheet).not.toContain("orderProfiles(profiles)");
  });

  it("heads both groups, which is what the flat list could not say", () => {
    expect(sheet).toContain('<Head text="Teams" />');
    expect(sheet).toContain('<Head text="Profiles" />');
  });

  it("states what the pick will start", () => {
    // One agent or eight is the whole of what the choice decides, and the
    // chip in the composer shows only a name.
    expect(sheet).toContain("consequence(profiles, teams, profileId, teamId)");
  });
});
