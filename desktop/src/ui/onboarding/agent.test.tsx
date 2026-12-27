/**
 * *Sign in to your agent* — two options, two halves, and a wait that is real.
 *
 * Three things are worth asserting here and the rest is markup:
 *
 * 1. **Kimi is not on the screen.** The prototype draws three options and
 *    two ship.
 * 2. **Which half draws is `signsInWithACode`**, the server's answer, and
 *    not a comparison against a name. A test that fed it two agents called
 *    *Claude Code* and *Codex* and checked which half appeared would pass
 *    against either implementation; these feed agents whose names and whose
 *    sign-in methods disagree, which only the right one survives.
 * 3. **The waiting state and the code are the same place in two states**, so
 *    both are asserted together.
 */
import { describe, expect, it, vi } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { Agent } from "~/ui/onboarding/steps/Agent";
import type { AgentView } from "~/api/generated/model";
import * as copy from "~/ui/onboarding/onboarding-copy";

vi.stubGlobal("navigator", { clipboard: { writeText: () => {} } });

const agent = (kind: string, label: string, byCode: boolean, command?: string): AgentView =>
  ({
    kind,
    label,
    enabled: true,
    supported: true,
    signsInWithACode: byCode,
    tokenCommand: command ?? null,
    hosts: [],
  }) as unknown as AgentView;

const CLAUDE = agent("claude-code", copy.CLAUDE_CODE, false, copy.SETUP_TOKEN_COMMAND);
const CODEX = agent("codex", copy.CODEX, true);
const BOTH = [CLAUDE, CODEX];

const draw = (on: Partial<Parameters<typeof Agent>[0]> = {}) =>
  renderToStaticMarkup(
    <Agent
      agents={BOTH}
      chosen="claude-code"
      onChoose={() => {}}
      token=""
      onToken={() => {}}
      code={null}
      machineReady={false}
      busy={false}
      trouble={null}
      onConnect={() => {}}
      onLater={() => {}}
      {...on}
    />,
  ).replace(/&#x27;/g, "'");

describe("the two that ship", () => {
  it("asks the prototype's question, in the prototype's words", () => {
    const html = draw();
    expect(html).toContain(copy.AGENT_HEADING);
    expect(html).toContain(copy.AGENT_SUB);
    expect(html).toContain(`aria-label="${copy.AGENT_GROUP}"`);
  });

  /**
   * **Kimi is dropped, and the two that remain are both there.**
   *
   * The negative alone would pass against a step that drew nothing.
   */
  it("offers Claude Code and Codex, and nothing else", () => {
    const html = draw();
    expect(html).toContain(copy.CLAUDE_CODE);
    expect(html).toContain(copy.CODEX);
    expect(html).not.toContain("Kimi");
    expect((html.match(/data-testid="ob-agent-/g) ?? []).length).toBe(2);
  });

  /**
   * `aria-pressed`, which is `components/ui/Segmented`'s — the picker is
   * that component rather than a fourth hand-rolled `.seg`, and the state
   * it exposes is the accessible one.
   */
  it("shows which one is chosen, both ways round", () => {
    const pressed = (html: string, kind: string) =>
      new RegExp(`aria-pressed="true"[^>]*data-testid="ob-agent-${kind}"`).test(html);
    expect(pressed(draw({ chosen: "claude-code" }), "claude-code")).toBe(true);
    expect(pressed(draw({ chosen: "claude-code" }), "codex")).toBe(false);
    expect(pressed(draw({ chosen: "codex" }), "codex")).toBe(true);
    expect(pressed(draw({ chosen: "codex" }), "claude-code")).toBe(false);
  });
});

describe("which half draws", () => {
  /**
   * **`signsInWithACode`, not the name.**
   *
   * These two agents are named the wrong way round for their method: the
   * one called *Codex* pastes a token and the one called *Claude Code*
   * shows a code. An implementation switching on the name draws the wrong
   * half for both and fails here; one reading the server's answer passes.
   */
  const SWAPPED = [
    agent("claude-code", copy.CLAUDE_CODE, true),
    agent("codex", copy.CODEX, false, "codex login --token"),
  ];
  const swapped = (chosen: string, on: Partial<Parameters<typeof Agent>[0]> = {}) =>
    renderToStaticMarkup(
      <Agent
        agents={SWAPPED}
        chosen={chosen}
        onChoose={() => {}}
        token=""
        onToken={() => {}}
        code={null}
        machineReady
        busy={false}
        trouble={null}
        onConnect={() => {}}
        onLater={() => {}}
        {...on}
      />,
    );

  it("reads the server's answer rather than the agent's name", () => {
    /* The one named *Codex* here pastes a token. */
    const token = swapped("codex");
    expect(token).toContain(copy.RUN_THIS_IN_A_TERMINAL);
    expect(token).toContain("codex login --token");
    expect(token).toContain('data-testid="ob-token"');

    /* And the one named *Claude Code* waits for a code. */
    const code = swapped("claude-code", { machineReady: false });
    expect(code).toContain(copy.CODE_WHEN_READY);
    expect(code).not.toContain('data-testid="ob-token"');
  });

  it("draws the command and the field for a token agent", () => {
    const html = draw({ chosen: "claude-code" });
    expect(html).toContain(copy.RUN_THIS_IN_A_TERMINAL);
    expect(html).toContain(copy.SETUP_TOKEN_COMMAND);
    expect(html).toContain(copy.PASTE_WHAT_IT_GIVES_YOU);
    expect(html).toContain(`placeholder="${copy.TOKEN_FIELD}"`);
    expect(html).toContain('data-testid="ob-copy-command"');
    /* And never the device-code half. */
    expect(html).not.toContain('data-testid="ob-device-code"');
    expect(html).not.toContain('data-testid="ob-code-wait"');
  });
});

describe("waiting for the machine", () => {
  /**
   * **One place, two states, asserted together.**
   *
   * *Waiting* and *here is your code* are the same slot. Asserting either
   * alone passes against a step stuck in it — which is exactly what the
   * prototype's six-second timer would have shipped.
   */
  it("waits with the machine and shows the code once it is ready", () => {
    const waiting = draw({ chosen: "codex", machineReady: false });
    expect(waiting).toContain('data-testid="ob-code-wait"');
    expect(waiting).toContain(copy.CODE_WHEN_READY);
    expect(waiting).not.toContain('data-testid="ob-device-code"');

    const ready = draw({
      chosen: "codex",
      machineReady: true,
      code: { userCode: "WDJB-MJHT", verificationUri: "https://example.test/device" },
    });
    expect(ready).toContain('data-testid="ob-device-code"');
    expect(ready).toContain("WDJB-MJHT");
    expect(ready).toContain(copy.YOUR_CODE);
    expect(ready).toContain(copy.COPY_AND_OPEN);
    expect(ready).not.toContain('data-testid="ob-code-wait"');
  });

  /** A ready machine with no code yet is neither screen, not both. */
  it("shows nothing in that slot before a code has arrived", () => {
    const html = draw({ chosen: "codex", machineReady: true, code: null });
    expect(html).not.toContain('data-testid="ob-code-wait"');
    expect(html).not.toContain('data-testid="ob-device-code"');
  });
});

describe("the two ways on", () => {
  /**
   * **Connect is absent until it can do something**, which is the
   * prototype's `canConnect`. Both halves, because an absent control is
   * also what a broken render gives.
   */
  it("holds Connect back until there is something to connect with", () => {
    expect(draw({ chosen: "claude-code", token: "" })).not.toContain(
      'data-testid="ob-connect"',
    );
    expect(draw({ chosen: "claude-code", token: "sk-ant-x" })).toContain(
      'data-testid="ob-connect"',
    );

    expect(draw({ chosen: "codex", machineReady: false })).not.toContain(
      'data-testid="ob-connect"',
    );
    expect(
      draw({
        chosen: "codex",
        machineReady: true,
        code: { userCode: "WDJB-MJHT", verificationUri: "https://example.test/d" },
      }),
    ).toContain('data-testid="ob-connect"');
  });

  /** *Do this later* is always there: it is the answer that is always available. */
  it("always offers the way past", () => {
    for (const on of [{}, { chosen: "codex" }, { chosen: "" }]) {
      expect(draw(on)).toContain('data-testid="ob-later"');
      expect(draw(on)).toContain(copy.DO_THIS_LATER);
    }
  });

  /** A refusal is the server's sentence, and silence when there is none. */
  it("shows what the server said", () => {
    expect(draw({ trouble: "That token was not accepted." })).toContain(
      "That token was not accepted.",
    );
    expect(draw()).not.toContain('data-testid="ob-agent-trouble"');
  });
});
