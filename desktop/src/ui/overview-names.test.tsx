import { describe, expect, test } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { ManagerRow, MemberRow } from "./OverviewTab";
import type { Session } from "~/api/generated/model";
import { teamUnder } from "~/ui/team-tree";

/**
 * The name on a Team row, and the guard in front of it.
 *
 * `agentName` carries a comment saying it is guarded "because an answer that
 * is not this shape should not take the panel down" — written after the third
 * crash from exactly that. It was not: `!name` catches `undefined`, `null`
 * and `""` and lets everything else through to `lastIndexOf`, so the one
 * shape the comment names — something that is not a string at all — reached
 * the call it was supposed to be held back from and the whole Overview became
 * the error boundary again.
 *
 * Driven through the real row rather than the function alone, because the
 * promise is about the panel staying up and not about a return value.
 */
const row = (name: unknown): Session =>
  ({
    id: "s_lead",
    name,
    status: "Working",
    agent: "ClaudeCode",
    createdAt: "2026-11-07T09:00:00Z",
  }) as Session;

const draw = (name: unknown) => renderToStaticMarkup(<ManagerRow manager={row(name)} active={false} />);

describe("a name that is not the shape the wire promised", () => {
  test("a number does not take the panel down", () => {
    // The report. Before the fix: "name.lastIndexOf is not a function".
    expect(() => draw(42)).not.toThrow();
    expect(draw(42)).toContain("Untitled");
  });

  test("an object does not either", () => {
    expect(() => draw({})).not.toThrow();
    expect(draw({})).toContain("Untitled");
  });

  test("nor an array, which has a lastIndexOf and so got further", () => {
    // This one never threw — `[].lastIndexOf(" / ")` is -1, so the array fell
    // through as the name and React was handed it to render. Still not a name.
    expect(() => draw(["lead / numen"])).not.toThrow();
    expect(draw(["lead / numen"])).toContain("Untitled");
  });

  test("the empty and absent cases the old guard did catch, still caught", () => {
    expect(draw(undefined)).toContain("Untitled");
    expect(draw(null)).toContain("Untitled");
    expect(draw("")).toContain("Untitled");
  });
});

describe("a name that is the shape the wire promised", () => {
  test("a delegated child drops the lead's prefix", () => {
    expect(draw("lead / numen")).toContain("numen");
    expect(draw("lead / numen")).not.toContain("lead / numen");
  });

  test("a name with no prefix is left alone", () => {
    expect(draw("numen")).toContain("numen");
    expect(draw("numen")).not.toContain("Untitled");
  });

  test("the last separator wins, so a lead of a lead reads as the agent", () => {
    expect(draw("lead / middle / numen")).toContain("numen");
    expect(draw("lead / middle / numen")).not.toContain("middle");
  });
});

/**
 * **The sub-team that drew as four copies of one name**, through the rows the
 * panel actually renders.
 *
 * `teamUnder` decides whether a row shares the workspace of the agent that
 * started it and `MemberRow` picks `title` or `name` off that answer, so
 * neither half on its own is the promise. The promise is that the panel shows
 * three agents with three names, and this is the only instrument that reads
 * it the way somebody looking at the rail does.
 *
 * The run it comes from: a lead started a child `placement: "new"`, the child
 * cut a workspace called "multiplayer", and the three agents it started sit in
 * that workspace — so each one's `name` is "multiplayer" and its own name is
 * its `title`. The lead's panel drew all four rows as "multiplayer".
 */
const agent = (over: Partial<Session> & { id: string; name: string }): Session =>
  ({
    status: "Working",
    agent: "ClaudeCode",
    createdAt: "2026-11-07T09:00:00Z",
    parentId: null,
    ...over,
  }) as Session;

const SUB_TEAM: Session[] = [
  agent({ id: "lead", name: "Multiplayer sessions: scoreboard", workspaceId: "lead" }),
  agent({
    id: "multi",
    name: "Multiplayer sessions: scoreboard / multiplayer",
    parentId: "lead",
    workspaceId: "multi",
  }),
  // Its three, in its workspace: the workspace's name on each, their own in
  // `title`. These were the four identical rows.
  agent({ id: "eng", name: "multiplayer", title: "engineer-a", parentId: "multi", workspaceId: "multi" }),
  agent({ id: "des", name: "multiplayer", title: "designer", parentId: "multi", workspaceId: "multi" }),
  agent({ id: "scout", name: "multiplayer", title: "scout", parentId: "multi", workspaceId: "multi" }),
];

/** The names the Team panel puts on screen, in the order it draws them. */
const names = (managerId: string, sessions = SUB_TEAM): string[] =>
  teamUnder(sessions, managerId).map((m) => {
    const html = renderToStaticMarkup(
      <MemberRow member={m.session} active={false} shared={m.shared} under={m.under} />,
    );
    return html.replace(/.*<b>([^<]*)<\/b>.*/s, "$1");
  });

describe("a team drawn from the lead that started it", () => {
  test("every agent in a sub-team is drawn by its own name", () => {
    // The report. Before the fix, all four of these were "multiplayer".
    expect(names("lead")).toEqual(["multiplayer", "engineer-a", "designer", "scout"]);
  });

  test("the same team reads the same from inside its own workspace", () => {
    /* Clicking into "multiplayer" was already right, and that is what said
       the data was fine and the lead's view of it was not. It has to stay
       right: this is the view where the manager *is* the one they share
       with, which is the comparison the panel used to make for everybody. */
    expect(names("multi")).toEqual(["engineer-a", "designer", "scout"]);
  });

  test("a child with a workspace of its own still reads off its name", () => {
    /* The other half of the fix not over-applying. `title` on one of these is
       cut from the prompt and describes the work, so always preferring it
       would rename every agent that has a workspace to a sentence. */
    const own = [
      agent({ id: "lead", name: "Lead", workspaceId: "lead" }),
      agent({
        id: "child",
        name: "Lead / numen",
        title: "Fix the flaky scoreboard test that fails on CI",
        parentId: "lead",
        workspaceId: "child",
      }),
    ];
    expect(names("lead", own)).toEqual(["numen"]);
  });

  test("the manager's own children beside it keep reading off their title", () => {
    // The common case, and the one that was already correct.
    const beside = [
      agent({ id: "lead", name: "Scoreboard", workspaceId: "lead" }),
      agent({
        id: "a",
        name: "Scoreboard",
        title: "reviewer",
        parentId: "lead",
        workspaceId: "lead",
      }),
    ];
    expect(names("lead", beside)).toEqual(["reviewer"]);
  });
});
