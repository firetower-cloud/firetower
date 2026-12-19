/**
 * The team panel's tree, as numbers.
 *
 * The defect this exists for is one filter stopping at the first generation,
 * so the test that matters most is the shape of a three-deep team — the one
 * from the run that reported it.
 */
import { describe, expect, it } from "vitest";
import type { Session } from "~/api/generated/model";
import { CAP, familyOf, teamUnder, working } from "./team-tree";

/* `HandedBack` by default: a child that did its turn and is waiting, which is
   where an agent that finished its work actually rests. It used to be `Ended`
   — picked when nothing read the status — and `Ended` now means the agent was
   torn down and is off the roster, so a tree built out of them would have had
   no rows in it at all. */
const at = (over: Partial<Session> & { id: string; name: string }): Session =>
  ({
    parentId: null,
    status: "HandedBack",
    agent: "ClaudeCode",
    createdAt: "2026-11-22T10:00:00Z",
    ...over,
  }) as Session;

/** Lead → Designer, QA, Engineer → two advisors → one reviewer. */
const run = (): Session[] => [
  at({ id: "lead", name: "Run!" }),
  at({ id: "designer", name: "Designer", parentId: "lead" }),
  at({ id: "qa", name: "QA", parentId: "lead" }),
  at({ id: "eng", name: "Engineer", parentId: "lead" }),
  at({ id: "ios", name: "iOS Advisor", parentId: "eng" }),
  at({ id: "sec", name: "Security Advisor", parentId: "eng" }),
  at({ id: "rev", name: "Reviewer", parentId: "sec" }),
  at({ id: "deeper", name: "Deeper", parentId: "rev" }),
];

describe("the team under a manager", () => {
  it("reaches every generation, not just the first", () => {
    // The whole point: four of six were on screen before this.
    const team = teamUnder(run(), "lead");
    expect(team.map((m) => m.session.id)).toEqual([
      "designer",
      "eng",
      "ios",
      "sec",
      "rev",
      "deeper",
      "qa",
    ]);
  });

  it("carries how deep each one sits", () => {
    const team = teamUnder(run(), "lead");
    const depth = (id: string) => team.find((m) => m.session.id === id)!.depth;
    expect(depth("designer")).toBe(1);
    expect(depth("ios")).toBe(2);
    expect(depth("rev")).toBe(3);
    expect(depth("deeper")).toBe(4);
  });

  it("names the parent only past the cap, where the rail stops indenting", () => {
    const team = teamUnder(run(), "lead");
    const under = (id: string) => team.find((m) => m.session.id === id)!.under;
    expect(under("ios")).toBe(null);
    expect(under("rev")).toBe(null);
    // Depth 4 is the first that is no longer indented, so it says whose it is.
    expect(under("deeper")).toBe("Reviewer");
    expect(CAP).toBe(3);
  });

  it("sorts within a sibling group, never across generations", () => {
    /* A flat sort by status would put a working grandchild above the parent
       that started it, and the rail would draw a child above its manager. */
    const sessions = [
      at({ id: "lead", name: "Lead" }),
      at({ id: "a", name: "Aaa", parentId: "lead", status: "HandedBack" }),
      at({ id: "b", name: "Bbb", parentId: "lead", status: "Working" }),
      at({ id: "a1", name: "Child of Aaa", parentId: "a", status: "Working" }),
    ];
    const team = teamUnder(sessions, "lead");
    // Bbb is working so it leads its own group; Aaa's child stays under Aaa.
    expect(team.map((m) => m.session.id)).toEqual(["b", "a", "a1"]);
  });

  /**
   * An agent whose subscription refused a turn is **live and blocked**, not
   * finished — the work is intact and another plan resumes it. Before
   * `Limited` had a rank it fell through to the catch-all and sorted below a
   * torn-down workspace, which is the one place nobody looks for something
   * still going.
   */
  it("keeps an agent that ran out of allowance near the top", () => {
    const sessions = [
      at({ id: "lead", name: "Lead" }),
      at({ id: "done", name: "Aaa", parentId: "lead", status: "HandedBack" }),
      at({ id: "limited", name: "Zzz", parentId: "lead", status: "Limited" }),
      at({ id: "busy", name: "Mmm", parentId: "lead", status: "Working" }),
    ];
    // Working, then blocked, then finished — by status and not by name.
    expect(teamUnder(sessions, "lead").map((m) => m.session.id)).toEqual([
      "busy",
      "limited",
      "done",
    ]);
  });

  it("reads the team from any member, not only the lead", () => {
    // The panel shows the team around the manager, so a middle agent asked
    // about its own id sees what it leads.
    const team = teamUnder(run(), "eng");
    expect(team.map((m) => m.session.id)).toEqual(["ios", "sec", "rev", "deeper"]);
    expect(team[0]!.depth).toBe(1);
  });

  it("answers for a manager with nobody under it", () => {
    expect(teamUnder(run(), "designer")).toEqual([]);
  });

  it("counts what is running across the whole tree", () => {
    const sessions: Session[] = run().map((s) =>
      s.id === "deeper" || s.id === "qa" ? { ...s, status: "Working" as const } : s,
    );
    expect(working(teamUnder(sessions, "lead"))).toBe(2);
  });

  it("leaves out a child that was torn down", () => {
    /* The report: a manager that had removed twenty children was drawing
       twenty dead rows. Removing one is a teardown, so its row is `Ended` —
       and for a child that shared its manager's workspace the row is all that
       is left, because the directory the manager is still working in cannot be
       reclaimed under it. */
    const sessions = [
      at({ id: "lead", name: "Lead" }),
      at({ id: "removed", name: "Removed", parentId: "lead", status: "Ended" }),
      at({ id: "live", name: "Live", parentId: "lead", status: "Working" }),
    ];
    const team = teamUnder(sessions, "lead");
    expect(team.map((m) => m.session.id)).toEqual(["live"]);
    // The count in the panel's note is this length, so it follows on its own.
    expect(team).toHaveLength(1);
  });

  it("keeps a child that finished its work, which is the other direction", () => {
    /* `HandedBack` is where a child that did what it was asked rests — a
       resting state, not an end — and its conversation is the thing its
       manager was waiting for. `Failed` and `Ready` are rows too: both still
       open, and a failure is the row somebody most needs. */
    const sessions = [
      at({ id: "lead", name: "Lead" }),
      at({ id: "done", name: "Done", parentId: "lead", status: "HandedBack" }),
      at({ id: "broke", name: "Broke", parentId: "lead", status: "Failed" }),
      at({ id: "idle", name: "Idle", parentId: "lead", status: "Ready" }),
      at({ id: "asking", name: "Asking", parentId: "lead", status: "NeedsYou" }),
    ];
    expect(teamUnder(sessions, "lead").map((m) => m.session.id)).toEqual([
      "asking",
      "idle",
      "done",
      "broke",
    ]);
  });

  it("draws a forgotten child, because nothing tore it down", () => {
    /* `forgottenAt` is the removal where the machine was never told: the
       workspace was taken off here while it was not answering, and the agent
       may well still be running there. Hiding it would hide something alive. */
    const sessions = [
      at({ id: "lead", name: "Lead" }),
      at({
        id: "forgotten",
        name: "Forgotten",
        parentId: "lead",
        status: "Ended",
        forgottenAt: "2026-11-30T10:00:00Z",
      }),
      at({ id: "removed", name: "Removed", parentId: "lead", status: "Ended" }),
    ];
    expect(teamUnder(sessions, "lead").map((m) => m.session.id)).toEqual(["forgotten"]);
  });

  it("re-parents what a torn-down agent started, rather than orphaning it", () => {
    /* Removing an agent ends what it started, but not in the same instant, so
       for a moment a live grandchild hangs off a row that is no longer drawn.
       It is drawn where its manager was — depth 1, not 2 — because a rail
       indented under nothing reads as a tree that has lost a level. */
    const sessions = [
      at({ id: "lead", name: "Lead" }),
      at({ id: "removed", name: "Removed", parentId: "lead", status: "Ended" }),
      at({ id: "orphan", name: "Orphan", parentId: "removed", status: "Working" }),
    ];
    const team = teamUnder(sessions, "lead");
    expect(team.map((m) => m.session.id)).toEqual(["orphan"]);
    expect(team[0]!.depth).toBe(1);
  });

  it("past the cap, names the nearest manager still drawn", () => {
    /* `under` is the fact the indentation stops carrying, so it has to name a
       row that is there. With the agent at depth 3 torn down, the one below it
       moves up to 3 and is indented again — and the one below *that* is the
       first past the cap, under the agent at depth 2. */
    const sessions = [
      at({ id: "lead", name: "Lead" }),
      at({ id: "d1", name: "One", parentId: "lead", status: "Working" }),
      at({ id: "d2", name: "Two", parentId: "d1", status: "Working" }),
      at({ id: "d3", name: "Three", parentId: "d2", status: "Ended" }),
      at({ id: "d4", name: "Four", parentId: "d3", status: "Working" }),
      at({ id: "d5", name: "Five", parentId: "d4", status: "Working" }),
    ];
    const team = teamUnder(sessions, "lead");
    const of = (id: string) => team.find((m) => m.session.id === id)!;
    expect(team.map((m) => m.session.id)).toEqual(["d1", "d2", "d4", "d5"]);
    expect(of("d4").depth).toBe(3);
    expect(of("d4").under).toBe(null);
    expect(of("d5").depth).toBe(4);
    expect(of("d5").under).toBe("Four");
  });

  it("counts only the agents it draws as working", () => {
    /* The panel's note is `${roster.length} agents · ${busy} working`, and
       both numbers come off the same roster — so a torn-down agent cannot be
       counted into a figure above rows that do not include it. */
    const sessions = [
      at({ id: "lead", name: "Lead" }),
      at({ id: "live", name: "Live", parentId: "lead", status: "Working" }),
      at({ id: "removed", name: "Removed", parentId: "lead", status: "Ended" }),
    ];
    const team = teamUnder(sessions, "lead");
    expect(team).toHaveLength(1);
    expect(working(team)).toBe(1);
  });

  it("gives a manager whose every child has gone nothing to draw", () => {
    // `hasTeam` in the panel is `!!lead || roster.length > 0`, so an empty
    // roster is what makes it look solo again rather than an empty panel.
    const sessions = [
      at({ id: "lead", name: "Lead" }),
      at({ id: "one", name: "One", parentId: "lead", status: "Ended" }),
      at({ id: "two", name: "Two", parentId: "lead", status: "Ended" }),
    ];
    expect(teamUnder(sessions, "lead")).toEqual([]);
  });

  it("counts a removed child as family even though it draws no row", () => {
    /* **The two questions, which stopped having the same answer.** The roster
       is who to draw. The family is whose work belongs to this piece of work,
       and a manager removes a child *because* it finished — so what it made is
       the point of its having existed.

       `Workbench` filtered the Overview's artifacts by the roster, and the
       first pass of this fix made that lose the artifact at the moment of
       tidying up: a child publishes, the manager removes it, the card goes.
       The filter is replayed here as `Workbench.tsx` writes it. */
    const sessions = [
      at({ id: "lead", name: "Lead" }),
      at({ id: "removed", name: "Removed", parentId: "lead", status: "Ended" }),
      at({ id: "live", name: "Live", parentId: "lead", status: "Working" }),
      at({ id: "deep", name: "Deep", parentId: "removed", status: "Ended" }),
      at({ id: "stranger", name: "Stranger", status: "Working" }),
    ];

    // Drawn: the one that is still there, and nothing under the one that went.
    expect(teamUnder(sessions, "lead").map((m) => m.session.id)).toEqual(["live"]);

    // Family: the manager and everyone it ever started, however deep. The
    // very set `Workbench` holds, so the filter below is the real one.
    const family = familyOf(sessions, "lead");
    expect([...family].sort()).toEqual(["deep", "lead", "live", "removed"]);

    const artifacts = [
      { id: "a_1", fromSessionId: "removed" },
      { id: "a_2", fromSessionId: "live" },
      { id: "a_3", fromSessionId: "deep" },
      { id: "a_4", fromSessionId: "stranger" },
      { id: "a_5", fromSessionId: null },
    ];
    const mine = artifacts.filter((a) => a.fromSessionId && family.has(a.fromSessionId));
    expect(mine.map((a) => a.id)).toEqual(["a_1", "a_2", "a_3"]);
  });

  it("walks the family to the bottom, from whichever member is asking", () => {
    // The same reach `teamUnder` has, since it is the same tree.
    expect([...familyOf(run(), "lead")].sort()).toEqual([
      "deeper",
      "designer",
      "eng",
      "ios",
      "lead",
      "qa",
      "rev",
      "sec",
    ]);
    expect([...familyOf(run(), "sec")].sort()).toEqual(["deeper", "rev", "sec"]);
    // A manager with nobody under it is still its own family of one, which is
    // what keeps a solo workspace's own artifacts on its Overview.
    expect([...familyOf(run(), "designer")]).toEqual(["designer"]);
  });

  /**
   * **The sub-team that drew as four copies of one name.**
   *
   * A lead started a child `placement: "new"`, so that child cut a workspace
   * called "multiplayer" and took its name from it; the child then started
   * three agents *into* that workspace, which is where a second agent's
   * `name` is the workspace's and its own name is its `title`. The lead's
   * Team panel asked whether each row shared *the lead's* workspace, got
   * `false` for all three grandchildren, and drew every one of them as
   * "multiplayer" — four identical rows, nothing to tell them apart. Clicking
   * into the workspace showed the same team named correctly, so only the
   * lead's view of it was wrong.
   */
  const subTeam = (): Session[] => [
    at({ id: "lead", name: "Multiplayer sessions: scoreboard", workspaceId: "lead" }),
    // Its own workspace: a workspace takes its first session's id, so these
    // two strings are the same one.
    at({
      id: "multi",
      name: "Multiplayer sessions: scoreboard / multiplayer",
      parentId: "lead",
      workspaceId: "multi",
    }),
    // And the three it started beside itself, in that workspace.
    ...["engineer-a", "designer", "scout"].map((own, i) =>
      at({
        id: ["eng", "des", "scout"][i]!,
        // The workspace's name, which is what made three agents one row.
        name: "multiplayer",
        title: own,
        parentId: "multi",
        workspaceId: "multi",
      }),
    ),
  ];

  /** What `MemberRow` draws: the title when the workspace name is shared, the
   *  name otherwise, with any `"<lead> / "` prefix off. */
  const drawn = (m: { session: Session; shared: boolean }) => {
    const label = m.shared ? m.session.title : m.session.name;
    const cut = label.lastIndexOf(" / ");
    return cut >= 0 ? label.slice(cut + 3) : label;
  };

  it("names every agent in a sub-team that has a workspace of its own", () => {
    const team = teamUnder(subTeam(), "lead");
    /* Four rows, four names. All three grandchildren were "multiplayer".

       They come back in the order they were given, because the sibling sort
       is on `name` and theirs is the one string — which is a smaller face of
       the same fact and is left alone here: the panel's order is not what
       was reported, and `name` is the right key for every other team. */
    expect(team.map(drawn)).toEqual(["multiplayer", "engineer-a", "designer", "scout"]);
  });

  it("asks about sharing per agent, against whatever started it", () => {
    const team = teamUnder(subTeam(), "lead");
    const of = (id: string) => team.find((m) => m.session.id === id)!;
    // A workspace of its own, so its `name` is its own and `shared` is false
    // even though it is a child.
    expect(of("multi").shared).toBe(false);
    // In their manager's workspace — which is not the lead's, and that is the
    // comparison that used to be made.
    expect(of("eng").shared).toBe(true);
    expect(of("des").shared).toBe(true);
    expect(of("scout").shared).toBe(true);
  });

  it("keeps the manager's own children in its workspace sharing, as before", () => {
    /* The common case and the one that was already right: a lead and the
       agents it started beside itself. Their `name` is the lead's workspace
       name, so the row has to read the title. */
    const sessions = [
      at({ id: "lead", name: "Scoreboard", workspaceId: "lead" }),
      at({
        id: "a",
        name: "Scoreboard",
        title: "reviewer",
        parentId: "lead",
        workspaceId: "lead",
      }),
      at({ id: "b", name: "Scoreboard / off", title: "off", parentId: "lead", workspaceId: "b" }),
    ];
    const team = teamUnder(sessions, "lead");
    expect(team.map(drawn)).toEqual(["reviewer", "off"]);
    expect(team.find((m) => m.session.id === "a")!.shared).toBe(true);
    expect(team.find((m) => m.session.id === "b")!.shared).toBe(false);
  });

  it("still names a survivor of a teardown by what started it, not by where it is drawn", () => {
    /* The walk carries on *through* a torn-down agent and draws what it
       started one level up — but a teardown does not rename anybody. The
       survivor shared the removed agent's workspace, so its own name is still
       its title, and reading the comparison off the row it is now drawn
       beside would have given the lead's workspace instead. */
    const sessions = [
      at({ id: "lead", name: "Lead", workspaceId: "lead" }),
      at({
        id: "removed",
        name: "Lead / sub",
        parentId: "lead",
        status: "Ended",
        workspaceId: "removed",
      }),
      at({
        id: "orphan",
        name: "sub",
        title: "scout",
        parentId: "removed",
        status: "Working",
        workspaceId: "removed",
      }),
    ];
    const team = teamUnder(sessions, "lead");
    expect(team.map((m) => m.session.id)).toEqual(["orphan"]);
    expect(team[0]!.depth).toBe(1);
    expect(team[0]!.shared).toBe(true);
    expect(drawn(team[0]!)).toBe("scout");
  });

  it("cannot loop on a parent that points back into the tree", () => {
    // Not reachable — a parent is set once, at spawn, to something that
    // already exists — but a render loop is a frozen window.
    const sessions = [
      at({ id: "lead", name: "Lead" }),
      at({ id: "a", name: "A", parentId: "lead" }),
      at({ id: "b", name: "B", parentId: "a" }),
    ];
    (sessions[1] as { parentId: string }).parentId = "b";
    expect(() => teamUnder(sessions, "lead")).not.toThrow();
    expect(() => familyOf(sessions, "lead")).not.toThrow();
  });
});
