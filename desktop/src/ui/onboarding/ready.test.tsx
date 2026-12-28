/**
 * *Your Firetower is up* — the three lines, and the one thing only this
 * step does.
 *
 * **There were three lines and one of them was the promise.** *Your agent
 * has started on its first job. You can close this tab and it will keep
 * going.* was drawn whenever a job had been typed at the step this flow no
 * longer has. The owner's note on the whole flow is that the wording *makes
 * you believe something will run in the end but when you end the
 * onboarding, nothing is starting on its own*, and that sentence was where
 * it said so outright.
 *
 * **A different third arrived, and it is the opposite kind of sentence.**
 * `computer` can be skipped now, so this step can be reached with an
 * organisation and no machine — and both of the lines that were left assert
 * one. *Everything is connected* is false outright, and *sign in to an
 * agent and it can start working* is a promise about an agent with nowhere
 * to run, which is the deleted line's shape arrived at from the other side.
 *
 * The three are a complete case analysis, so they are asserted as a table
 * over every input rather than one screen at a time. The property worth
 * having is *there is no fourth*: every state produces one of exactly three
 * sentences, and a build that invented another — or that left one
 * unreachable — fails.
 */
import { describe, expect, it, vi } from "vitest";
import { readFileSync } from "node:fs";
import { renderToStaticMarkup } from "react-dom/server";
import { Ready, readyLine } from "~/ui/onboarding/steps/Ready";
import * as copy from "~/ui/onboarding/onboarding-copy";
import { finish } from "~/ui/onboarding/finish";

/* **A machine by default**, because that is what every path except a
   skipped `computer` arrives with, and a default of `false` would make the
   no-machine line the one every unrelated case in this file rendered. */
const draw = (on: Partial<Parameters<typeof Ready>[0]> = {}) =>
  renderToStaticMarkup(
    <Ready agent="" machine busy={false} onOpen={() => {}} {...on} />,
  ).replace(/&#x27;/g, "'");

describe("the three lines", () => {
  /**
   * **Both inputs, crossed**, rather than each varied with the other held.
   *
   * The table is the assertion: a machine and an agent are two independent
   * facts, and the rule that the machine outranks the agent is only visible
   * in the row where they disagree. Asserting `readyLine("", false)` and
   * `readyLine(CLAUDE_CODE, true)` alone is green against a build that
   * ignores the machine entirely.
   */
  it("is a complete case analysis of the machine and the agent", () => {
    expect({
      nothing: readyLine("", false),
      agentNoMachine: readyLine(copy.CLAUDE_CODE, false),
      codexNoMachine: readyLine(copy.CODEX, false),
      machineNoAgent: readyLine("", true),
      claude: readyLine(copy.CLAUDE_CODE, true),
      codex: readyLine(copy.CODEX, true),
    }).toEqual({
      /* No machine is the line whichever way the agent went: an agent
         signed in to a Firetower with nowhere to run has not started
         anything, so there is no machine-less sentence the agent half
         could make true. */
      nothing: copy.READY_NO_MACHINE,
      agentNoMachine: copy.READY_NO_MACHINE,
      codexNoMachine: copy.READY_NO_MACHINE,
      machineNoAgent: copy.READY_NO_AGENT,
      claude: copy.READY_CONNECTED,
      codex: copy.READY_CONNECTED,
    });
  });

  /**
   * **There is no third, and both are reachable.**
   *
   * The set of answers over the whole input space is exactly the two
   * constants — so a build that invented a sentence fails, and so does one
   * that made a line unreachable.
   */
  it("says one of exactly three things, and all of them happen", () => {
    const said = new Set(
      ["", copy.CLAUDE_CODE, copy.CODEX, "Something else"].flatMap((agent) =>
        [true, false].map((machine) => readyLine(agent, machine)),
      ),
    );
    expect([...said].sort()).toEqual(
      [copy.READY_NO_AGENT, copy.READY_CONNECTED, copy.READY_NO_MACHINE].sort(),
    );
  });

  /**
   * **And neither of them claims anything has started.**
   *
   * The deleted sentence is the one this step was reported for. Asserted on
   * the module rather than on the step, so it cannot come back as a line in
   * some other state.
   */
  it("promises nothing is already running", () => {
    expect(Object.values(copy).join(" ")).not.toContain("has started on its first job");
    for (const line of [copy.READY_NO_AGENT, copy.READY_CONNECTED, copy.READY_NO_MACHINE]) {
      expect(line).not.toMatch(/has started|keep going|already/i);
    }
  });

  /**
   * **And the new one does not claim a machine either**, which is the
   * mirror of the rule above and the reason it exists.
   *
   * *Everything is connected* is the sentence it replaces for this person.
   * A line that said it anyway would be the defect with a third name.
   */
  it("does not tell somebody with no machine that everything is connected", () => {
    expect(copy.READY_NO_MACHINE).not.toMatch(/everything is connected/i);
    expect(readyLine(copy.CLAUDE_CODE, false)).not.toContain(copy.READY_CONNECTED);
  });
});

describe("the step", () => {
  it("is the prototype's, in the prototype's words", () => {
    const html = draw({ agent: copy.CLAUDE_CODE });
    expect(html).toContain(copy.READY_HEADING);
    expect(html).toContain(copy.READY_CONNECTED);
    expect(html).toContain(copy.OPEN_IT);
    expect(html).toContain('data-testid="ob-open"');
  });

  /** The line the step draws is the line the function decides. */
  it("draws the line for the state it is in", () => {
    expect(draw()).toContain(copy.READY_NO_AGENT);
    expect(draw({ agent: copy.CODEX })).toContain(copy.READY_CONNECTED);
    /* **The step passes the machine through**, which is a separate
       failure from `readyLine` getting it right: a render that dropped the
       prop would draw the agent's line over the table's row and be green
       on every assertion above. */
    expect(draw({ machine: false })).toContain(copy.READY_NO_MACHINE);
    expect(draw({ agent: copy.CODEX, machine: false })).toContain(copy.READY_NO_MACHINE);
    expect(draw({ agent: copy.CODEX, machine: false })).not.toContain(copy.READY_CONNECTED);
  });

  /** Held while onboarding is being marked finished, so one press is one call. */
  it("holds the button while it is finishing", () => {
    expect(draw({ busy: true })).toMatch(/<button disabled[^>]*data-testid="ob-open"/);
    expect(draw()).not.toMatch(/<button disabled[^>]*data-testid="ob-open"/);
  });

  /**
   * **The refusal line is gone, because the thing it reported is gone.**
   *
   * `trouble` carried whatever the server said about a session that would
   * not start. There is no session. What is left of finishing is
   * `complete_setup`, whose failure is not worth a screen — the worst of it
   * is `Setup` drawing once more, which `Gate` handles.
   */
  it("has nowhere left to put a refusal, and draws none", () => {
    expect(draw({ agent: copy.CODEX })).not.toContain("ob-ready-trouble");
    expect(readFileSync(new URL("./steps/Ready.tsx", import.meta.url), "utf8")).not.toContain(
      "ob-ready-trouble",
    );
  });
});

/**
 * **The one thing only this step does, executed rather than described.**
 *
 * It was four reads of `Flow.tsx`'s source text, on the argument that it
 * could not be driven here — no DOM in this suite, and it is a network
 * call. A mutation showed what that was worth: making **Open it** a
 * complete no-op left the suite unchanged, because a commented-out line
 * still contains `completeSetup.mutateAsync()`.
 *
 * The sequence is `finish.ts`, with its mutation passed in the way
 * `purchase.ts` takes them, so these call it and watch what it does. One
 * call is still one call that can be deleted silently. The two source reads
 * that remain are about *other files* — that `Setup.tsx` still has its own
 * copy, and that `Flow` still hands this to the step — and both strip
 * comments first, which is the hole the mutation went through.
 */
describe("what finishing does", () => {
  const flow = readFileSync(new URL("./Flow.tsx", import.meta.url), "utf8");
  /** The code, not the prose. A commented-out call is not a call. */
  const code = (text: string) =>
    text.replace(/\/\*[\s\S]*?\*\//g, "").replace(/^\s*\/\/.*$/gm, "");

  const run = async (setup?: () => Promise<unknown>) => {
    const completeSetup = vi.fn(setup ?? (async () => ({})));
    await finish({ completeSetup });
    return { completeSetup };
  };

  /**
   * **`complete_setup` is called here**, which is the fix for the defect the
   * specification traced.
   *
   * `Setup.tsx` was the only thing in the product that called it, and a
   * cloud customer reached that screen on the way back from Stripe:
   * *"{their own organisation} is set up"* over **Open Firetower** — the
   * self-hoster's finishing screen — shown to somebody who had just paid for
   * a subscription. With this call, `useGate().setup` is false by the time
   * `Gate` next evaluates and that branch is unreachable on cloud by value.
   *
   * Drop this line and nothing else in the suite notices; the screen simply
   * comes back.
   */
  it("marks the onboarding finished", async () => {
    const { completeSetup } = await run();
    expect(completeSetup).toHaveBeenCalledTimes(1);
  });

  /**
   * **And it starts nothing.**
   *
   * `finish` took the answers and created a session out of them. This is
   * the assertion that it no longer can: it takes one argument, and there
   * is nothing in the module that could start work with it.
   *
   * Read off the source as well as the signature, because a parameter
   * dropped from the type is still a call that could be made against a hook
   * reached another way.
   */
  it("starts no work of any kind", () => {
    const src = code(readFileSync(new URL("./finish.ts", import.meta.url), "utf8"));
    expect(src).not.toContain("createSession");
    expect(src).not.toContain("prompt");
    /* And `Flow` holds no session hook to hand it one. */
    expect(code(flow)).not.toContain("useCreateSession");
  });

  /**
   * **`Flow` still hands this to the step**, which is the wiring the cases
   * above cannot see. Read off the source with the comments stripped: the
   * mutation that started all of this was satisfied by a line inside a
   * block comment.
   */
  it("is what the step's control is wired to", () => {
    const src = code(flow);
    expect(src).toContain("onOpen={() => void open()}");
    expect(src).toMatch(/await finish\(\{/);
    expect(src).toContain("onLanded()");
    /* The control on the stripping: the prose really does carry it. */
    expect(flow).toContain("`complete_setup`");
    expect(code(flow)).not.toContain("`complete_setup`");
  });

  /**
   * **And `Setup.tsx` still does it too**, because it is still the right
   * screen for a self-hoster and the only one they have.
   *
   * This is the half that would be tempting to delete once the cloud path
   * stops reaching it. It is not unreachable on self-hosted, and removing it
   * is how this regresses.
   */
  it("leaves the self-hoster's own finishing screen alone", () => {
    const setup = code(readFileSync(new URL("../Setup.tsx", import.meta.url), "utf8"));
    expect(setup).toContain("useCompleteSetup");
    expect(setup).toContain("is set up");
    expect(setup).toContain("Open Firetower");
  });

  /**
   * **A refusal from `complete_setup` does not strand them.** The worst of
   * it is `Setup` drawing once more, which `Gate` handles; refusing to let
   * somebody into a product they have paid for would not be.
   */
  it("lands them even when it cannot mark it finished", async () => {
    await expect(
      run(async () => {
        throw new Error("no organisation");
      }),
    ).resolves.toBeDefined();
  });
});
