/**
 * Which agents are offered, and which one is chosen before anybody presses
 * anything.
 *
 * **Both of these shipped broken and the suite did not move.** The filter
 * held `"claude-code"` and `"codex"` while the wire sends `ClaudeCode` and
 * `Codex`, so every agent was dropped and the step was empty; and once that
 * was fixed the two that appeared were both unpressed, so the step was a
 * grey bar with two grey words and no way forward but *Do this later*.
 * Neither was reachable from a test, because both were expressions inside
 * `Flow.tsx` and the only thing a test could hold was its source text.
 *
 * They are functions now, so these run them.
 */
import { describe, expect, it } from "vitest";
import type { AgentView } from "~/api/generated/model";
import { SHIPPED, chosenAgentKind, offeredAgents } from "~/ui/onboarding/agents";

const agent = (kind: string, label: string, on: Partial<AgentView> = {}): AgentView =>
  ({ kind, label, enabled: true, supported: true, signsInWithACode: false, hosts: [], ...on }) as
    unknown as AgentView;

/**
 * **The wire's casing, which is the whole of the first defect.**
 *
 * `/agents` serialises the enum variant, so these are the strings the
 * server actually sends. A fixture written in the client's old lowercase
 * would make every test below pass against the bug.
 */
const CLAUDE = agent("ClaudeCode", "Claude Code", { tokenCommand: "claude setup-token" });
const CODEX = agent("Codex", "Codex", { signsInWithACode: true });
const KIMI = agent("KimiCode", "Kimi Code", { signsInWithACode: true });
const CURSOR = agent("CursorAgent", "Cursor Agent", { signsInWithACode: true });
const SHELL = agent("Shell", "Shell");

/** Everything `/agents` answers with on a deployment that has them all. */
const ALL = [CLAUDE, CODEX, KIMI, CURSOR, SHELL];

describe("which agents are offered", () => {
  /**
   * **The casing, asserted as data.**
   *
   * `tsc` rejects a member of `SHIPPED` that is not an `Agent`, which is
   * the real guard. This is the other half: that the set holds the two
   * kinds the server sends rather than two strings that merely look like
   * agents.
   */
  it("holds the kinds the wire sends", () => {
    expect([...SHIPPED].sort()).toEqual(["ClaudeCode", "Codex"]);
  });

  it("offers Claude Code and Codex out of everything the server lists", () => {
    expect(offeredAgents(ALL).map((a) => a.kind)).toEqual(["ClaudeCode", "Codex"]);
  });

  /**
   * **Kimi is dropped, and so is everything else that is not one of the
   * two.** Asserted as the three that go rather than as a count, because a
   * count passes against a filter that dropped the wrong three.
   */
  it("drops Kimi, Cursor and the shell", () => {
    const kinds = offeredAgents(ALL).map((a) => a.kind);
    for (const gone of ["KimiCode", "CursorAgent", "Shell"]) expect(kinds).not.toContain(gone);
  });

  it("drops one this deployment has switched off or cannot run", () => {
    const off = agent("ClaudeCode", "Claude Code", { enabled: false });
    const unsupported = agent("Codex", "Codex", { supported: false });
    expect(offeredAgents([off, CODEX]).map((a) => a.kind)).toEqual(["Codex"]);
    expect(offeredAgents([CLAUDE, unsupported]).map((a) => a.kind)).toEqual(["ClaudeCode"]);
  });

  /** The deployment's order, which is the prototype's and the enum's. */
  it("keeps the order the server answered in", () => {
    expect(offeredAgents([CODEX, CLAUDE]).map((a) => a.kind)).toEqual(["Codex", "ClaudeCode"]);
  });
});

describe("which one is chosen", () => {
  /**
   * **The reported defect, both halves in one test.**
   *
   * *Nothing is chosen* is also what a function that returns the empty
   * string for everything gives, so the second line is what makes the
   * first one mean something.
   */
  it("chooses the first one offered before anybody has pressed anything", () => {
    expect(chosenAgentKind("", offeredAgents(ALL))).toBe("ClaudeCode");
    expect(chosenAgentKind("", [])).toBe("");
  });

  /**
   * **The first *offered*, not the first the server listed.**
   *
   * A deployment whose `/agents` opens with Kimi must still open this step
   * on Claude Code. Reading `all[0]` instead of `offered[0]` would choose
   * an agent the step does not draw, and then nothing is pressed again —
   * the original defect with an extra step in front of it.
   */
  it("never chooses one that is not on the screen", () => {
    const chosen = chosenAgentKind("", offeredAgents([KIMI, CURSOR, CODEX, CLAUDE]));
    expect(chosen).toBe("Codex");
    expect(offeredAgents([KIMI, CURSOR, CODEX, CLAUDE]).map((a) => a.kind)).toContain(chosen);
  });

  /** It is a default, not an override. Both ways round. */
  it("leaves an answer alone", () => {
    expect(chosenAgentKind("Codex", offeredAgents(ALL))).toBe("Codex");
    expect(chosenAgentKind("ClaudeCode", offeredAgents(ALL))).toBe("ClaudeCode");
  });

  /**
   * **The render before `/agents` answers.**
   *
   * `useAgents` returns `[]` until the request comes back, and this step is
   * the first screen of a resumed purchase — so the empty list is a render
   * that really happens, every time, before the one that matters.
   */
  it("answers with nothing while the list is still empty", () => {
    expect(chosenAgentKind("", offeredAgents([]))).toBe("");
  });
});
