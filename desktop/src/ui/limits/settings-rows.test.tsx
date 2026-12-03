/**
 * Four places say where the limit setting lives; one of them can change it.
 *
 * `docs/delegation.md` rules out the alternative in a sentence — *a field is
 * a commitment or a question, never a default that something else may quietly
 * outrank* — so a sub-workspace, a team, a profile and a spawned child have
 * no setting of their own. These assert the half that is visible: every row
 * under the workspace names where the value comes from and carries no
 * control.
 *
 * The reach line is here too, because it is the other half of the same
 * finding: the product is not confusing because the settings are scattered,
 * it is confusing because a surface does not say what it is editing.
 */
import { describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { LimitSettingRow, type Level } from "./SettingRow";
import { ReachLine } from "./Reach";

const row = (level: Level, over: Record<string, unknown> = {}) =>
  renderToStaticMarkup(
    <LimitSettingRow
      level={level}
      mode="smart"
      selectionName="Acme"
      plans={3}
      {...(over as object)}
    />,
  );

describe("the workspace row", () => {
  it("is the only one with a control on it", () => {
    const html = renderToStaticMarkup(
      <LimitSettingRow level="workspace" mode="smart" selectionName="Acme" plans={3} onChange={() => {}} />,
    );
    expect(html).toContain('data-testid="setting-row-workspace"');
    expect(html).toContain('data-testid="setting-change-workspace"');
    expect(html).toContain("Change");
  });

  it("says the whole answer: the mode, the set, and how big it is", () => {
    const html = row("workspace", { onChange: () => {} });
    expect(html).toContain("On limit");
    expect(html).toContain("Smart, across Acme. 3 plans.");
  });

  it("counts the plans instead of naming a set that has no name", () => {
    expect(row("workspace", { selectionName: null, plans: 3, onChange: () => {} })).toContain(
      "Smart, across 3 plans.",
    );
  });

  it("says which mode it is in, in the segmented control's own words", () => {
    expect(row("workspace", { mode: "manual", onChange: () => {} })).toContain("Manual, across Acme");
    expect(row("workspace", { mode: "ask", onChange: () => {} })).toContain("Ask me, across Acme");
  });
});

describe("every row under it", () => {
  const under: Level[] = ["subworkspace", "team", "profile", "child"];

  it("is named for the level it is on", () => {
    for (const level of under) {
      expect(row(level, { workspace: "acme/web" })).toContain(`data-testid="setting-row-${level}"`);
    }
  });

  it("carries no control at all", () => {
    for (const level of under) {
      const html = row(level, { workspace: "acme/web" });
      expect(html).not.toContain("<button");
      expect(html).not.toContain("setting-change");
    }
  });

  it("names the workspace the value comes from", () => {
    for (const level of under) {
      expect(row(level, { workspace: "acme/web" })).toContain("from acme/web");
    }
  });

  it("shows the value it is being governed by, without offering to set it", () => {
    expect(row("child", { workspace: "acme/web" })).toContain("Smart, across Acme");
  });

  /* A team and a profile are not under any one workspace — they run in
     whichever one spawns them — so naming one would be a guess, and a guess
     here is the quiet outranking this design exists to prevent. */
  it("says which workspace rather than naming one it does not have", () => {
    const html = row("profile");
    expect(html).toContain("Set on the workspace the agent runs in");
    expect(html).not.toContain("from ");
    // And no value, because without a workspace there is no value to show.
    expect(html).not.toContain("Smart, across");
  });
});

describe("the reach line", () => {
  it("names the profile and how many teams a change reaches", () => {
    const html = renderToStaticMarkup(
      <ReachLine profile="Reviewer" teams={["Research pod", "Web", "Platform", "QA"]} />,
    );
    expect(html).toContain('data-testid="reach-line"');
    // `four`, not `4`: the Copy table spells counts out inside a sentence.
    expect(html).toContain(
      "This is the Reviewer profile. Changes here apply to the four teams that use it.",
    );
    expect(html).toContain('data-testid="reach-where"');
    expect(html).toContain("See where");
  });

  /**
   * One team is not *the 1 teams*, and it is not *the one team* either —
   * that answers a question nobody asked. What matters is whether the change
   * leaves the drawer, and with one team it does not.
   */
  it("says the useful thing when only one team uses it", () => {
    const html = renderToStaticMarkup(<ReachLine profile="Reviewer" teams={["Research pod"]} />);
    expect(html).toContain("This is the Reviewer profile. This team is the only one that uses it.");
    // Nowhere to go, so nothing offers to take you there.
    expect(html).not.toContain('data-testid="reach-where"');
  });

  it("holds the names back until they are asked for", () => {
    const html = renderToStaticMarkup(<ReachLine profile="Reviewer" teams={["Web", "QA"]} />);
    expect(html).toContain('aria-expanded="false"');
    expect(html).not.toContain('data-testid="reach-teams"');
  });
});
