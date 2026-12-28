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

const CLAUDE = agent("ClaudeCode", copy.CLAUDE_CODE, false, copy.SETUP_TOKEN_COMMAND);
const CODEX = agent("Codex", copy.CODEX, true);
const BOTH = [CLAUDE, CODEX];

const draw = (on: Partial<Parameters<typeof Agent>[0]> = {}) =>
  renderToStaticMarkup(
    <Agent
      agents={BOTH}
      chosen="ClaudeCode"
      onChoose={() => {}}
      token=""
      onToken={() => {}}
      code={null}
      machine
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
    expect(pressed(draw({ chosen: "ClaudeCode" }), "ClaudeCode")).toBe(true);
    expect(pressed(draw({ chosen: "ClaudeCode" }), "Codex")).toBe(false);
    expect(pressed(draw({ chosen: "Codex" }), "Codex")).toBe(true);
    expect(pressed(draw({ chosen: "Codex" }), "ClaudeCode")).toBe(false);
  });
});

describe("the marks", () => {
  /**
   * **The reported defect: two bare words in a grey bar.**
   *
   * Each option carries its agent's own mark beside its name. Asserted as
   * `AgentMark`'s `data-mark="agent"` attribute — which exists so
   * `assert-design.mjs` can tell a brand's orange from a state's — and the
   * attribute is on the mark and on nothing else in the product.
   */
  it("draws each agent's mark beside its name", () => {
    const html = draw();
    expect((html.match(/data-mark="agent"/g) ?? []).length).toBe(2);
    /* The names are still there: this is the mark *and* the word, not the
       icons-only `Segmented` that replaces one with the other. */
    expect(html).toContain(copy.CLAUDE_CODE);
    expect(html).toContain(copy.CODEX);
  });

  /**
   * **Each option's own mark, not two of one.**
   *
   * `AgentMark` switches on the kind, so a step that passed a constant —
   * or the chosen agent's kind for every row — draws the same glyph twice
   * and the control is no more use than the two words were. Anthropic's
   * path and OpenAI's `viewBox` are what tell them apart.
   */
  it("draws a different mark for each", () => {
    const html = draw();
    /* Claude's is a 24-box; Codex's is OpenAI's 2406 geometry. */
    const boxes = [...html.matchAll(/data-mark="agent"[^>]*viewBox="([^"]+)"/g)].map((m) => m[1]);
    expect(boxes).toEqual(["0 0 24 24", "0 0 2406 2406"]);
  });

  /**
   * The mark is decoration; the name is the accessible name. A mark that
   * reached the accessibility tree would read the label out twice.
   *
   * **The value, not the attribute.** This asserted that `aria-hidden`
   * appeared somewhere in the tag, and `aria-hidden="false"` contains
   * `aria-hidden` — so the first version of this test survived a mutation
   * that put both marks into the accessibility tree.
   */
  it("leaves the accessible name to the words", () => {
    const tags = [...draw().matchAll(/<svg[^>]*data-mark="agent"[^>]*>/g)].map((m) => m[0]);
    expect(tags).toHaveLength(2);
    for (const tag of tags) expect(tag).toContain('aria-hidden="true"');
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
    agent("ClaudeCode", copy.CLAUDE_CODE, true),
    agent("Codex", copy.CODEX, false, "codex login --token"),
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
        machine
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
    const token = swapped("Codex");
    expect(token).toContain(copy.RUN_THIS_IN_A_TERMINAL);
    expect(token).toContain("codex login --token");
    expect(token).toContain('data-testid="ob-token"');

    /* And the one named *Claude Code* waits for a code. */
    const code = swapped("ClaudeCode", { machineReady: false });
    expect(code).toContain(copy.CODE_WHEN_READY);
    expect(code).not.toContain('data-testid="ob-token"');
  });

  it("draws the command and the field for a token agent", () => {
    const html = draw({ chosen: "ClaudeCode" });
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
    const waiting = draw({ chosen: "Codex", machineReady: false });
    expect(waiting).toContain('data-testid="ob-code-wait"');
    expect(waiting).toContain(copy.CODE_WHEN_READY);
    expect(waiting).not.toContain('data-testid="ob-device-code"');

    const ready = draw({
      chosen: "Codex",
      machineReady: true,
      code: { userCode: "WDJB-MJHT", verificationUri: "https://example.test/device" },
    });
    expect(ready).toContain('data-testid="ob-device-code"');
    expect(ready).toContain("WDJB-MJHT");
    expect(ready).toContain(copy.YOUR_CODE);
    expect(ready).toContain(copy.COPY_AND_OPEN);
    expect(ready).not.toContain('data-testid="ob-code-wait"');
  });

  /**
   * **No machine and a machine that is not ready yet are two states**, and
   * `machineReady` alone cannot tell them apart.
   *
   * It is false for a worker that is still installing and false for a
   * machine that does not exist, and `computer`'s *Do this later* makes the
   * second reachable. Drawn as the first, the step puts a walking animation
   * over *your sign-in code appears here as soon as the machine is ready* —
   * a promise about a code that is never coming, with nothing on screen to
   * tell it from a slow one.
   *
   * The three states are asserted together because each is what a build
   * stuck in another looks like. Mutation: restore
   * `const codeWait = byCode && !machineReady` and the first row reddens.
   */
  it("tells no machine apart from a machine that is not ready", () => {
    const none = draw({ chosen: "Codex", machine: false, machineReady: false });
    expect(none).toContain('data-testid="ob-no-machine"');
    expect(none).toContain(copy.AGENT_NEEDS_A_MACHINE);
    expect(none).not.toContain('data-testid="ob-code-wait"');
    expect(none).not.toContain(copy.CODE_WHEN_READY);

    const notYet = draw({ chosen: "Codex", machine: true, machineReady: false });
    expect(notYet).toContain('data-testid="ob-code-wait"');
    expect(notYet).toContain(copy.CODE_WHEN_READY);
    expect(notYet).not.toContain('data-testid="ob-no-machine"');

    const ready = draw({ chosen: "Codex", machine: true, machineReady: true });
    expect(ready).not.toContain('data-testid="ob-no-machine"');
    expect(ready).not.toContain('data-testid="ob-code-wait"');
  });

  /**
   * **And no walker**, which is the whole difference between the two
   * panels: the three marks mean something is in progress, and nothing is.
   */
  it("draws no walking animation over a code that is not coming", () => {
    const none = draw({ chosen: "Codex", machine: false });
    expect(none).toContain('data-testid="ob-no-machine"');
    expect(none).not.toContain('class="wk"');
    /* The control: the state that *is* waiting still has it. */
    expect(draw({ chosen: "Codex", machine: true, machineReady: false })).toContain('class="wk"');
  });

  /**
   * **The token half is untouched**, because it does not need a machine:
   * `claude setup-token` runs on the person's own computer and the token
   * they paste is the credential.
   *
   * So a skipped machine must not take the one path that still works away
   * from them. This is the step's only remaining way forward in that state
   * besides *Do this later*.
   */
  it("still signs a token agent in with no machine at all", () => {
    const html = draw({ chosen: "ClaudeCode", machine: false, token: "sk-ant-pasted" });
    expect(html).toContain('data-testid="ob-token"');
    expect(html).toContain(copy.RUN_THIS_IN_A_TERMINAL);
    expect(html).toContain('data-testid="ob-connect"');
    /* And says nothing about a machine, because this path does not want
       one. The line belongs to the half that is actually blocked. */
    expect(html).not.toContain('data-testid="ob-no-machine"');
  });

  /**
   * **Always a way off this step**, whatever is missing.
   *
   * The state the skip creates is the one with no primary at all: no code,
   * so no **Connect**. *Do this later* is the only control left, and a
   * build that drew neither would be a dead end one step past the skip.
   */
  it("leaves do-this-later reachable for somebody with no machine", () => {
    const none = draw({ chosen: "Codex", machine: false });
    expect(none).toContain('data-testid="ob-later"');
    expect(none).toContain(`>${copy.DO_THIS_LATER}<`);
    /* The control: there is genuinely no Connect in this state, so the
       assertion above is about the only control there is. */
    expect(none).not.toContain('data-testid="ob-connect"');
  });

  /** A ready machine with no code yet is neither screen, not both. */
  it("shows nothing in that slot before a code has arrived", () => {
    const html = draw({ chosen: "Codex", machineReady: true, code: null });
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
    expect(draw({ chosen: "ClaudeCode", token: "" })).not.toContain(
      'data-testid="ob-connect"',
    );
    expect(draw({ chosen: "ClaudeCode", token: "sk-ant-x" })).toContain(
      'data-testid="ob-connect"',
    );

    expect(draw({ chosen: "Codex", machineReady: false })).not.toContain(
      'data-testid="ob-connect"',
    );
    expect(
      draw({
        chosen: "Codex",
        machineReady: true,
        code: { userCode: "WDJB-MJHT", verificationUri: "https://example.test/d" },
      }),
    ).toContain('data-testid="ob-connect"');
  });

  /** *Do this later* is always there: it is the answer that is always available. */
  it("always offers the way past", () => {
    for (const on of [{}, { chosen: "Codex" }, { chosen: "" }]) {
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
