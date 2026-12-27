/**
 * *Your Firetower is up* — the three lines, and the two things only this
 * step does.
 *
 * The three lines are a complete case analysis, so they are asserted as a
 * table over every combination rather than one screen at a time. The
 * property worth having is *there is no fourth*: every state of the two
 * inputs produces one of exactly three sentences, and a build that invented
 * a fourth — or that left one unreachable — fails.
 */
import { describe, expect, it, vi } from "vitest";
import { readFileSync } from "node:fs";
import { renderToStaticMarkup } from "react-dom/server";
import { Ready, readyLine } from "~/ui/onboarding/steps/Ready";
import * as copy from "~/ui/onboarding/onboarding-copy";
import { finish } from "~/ui/onboarding/finish";
import { NOTHING, type Answers } from "~/ui/onboarding/answers";

const draw = (on: Partial<Parameters<typeof Ready>[0]> = {}) =>
  renderToStaticMarkup(
    <Ready agent="" ask="" busy={false} trouble={null} onOpen={() => {}} {...on} />,
  ).replace(/&#x27;/g, "'");

describe("the three lines", () => {
  /** Every combination of the two things that decide it. */
  it("is a complete case analysis of agent and job", () => {
    expect({
      nothing: readyLine("", ""),
      jobButNoAgent: readyLine("", "Find and fix a failing test"),
      agentButNoJob: readyLine(copy.CLAUDE_CODE, ""),
      both: readyLine(copy.CLAUDE_CODE, "Find and fix a failing test"),
    }).toEqual({
      nothing: copy.READY_NO_AGENT,
      /* **A job with no agent is the first line**, which is why it says
         *whenever you like* rather than naming the job. There is nothing to
         start it with. */
      jobButNoAgent: copy.READY_NO_AGENT,
      agentButNoJob: copy.READY_CONNECTED,
      both: copy.READY_STARTED,
    });
  });

  /**
   * **There is no fourth, and all three are reachable.**
   *
   * The set of answers over the whole input space is exactly the three
   * constants — so a build that invented a sentence fails, and so does one
   * that made a line unreachable.
   */
  it("says one of exactly three things, and every one of them happens", () => {
    const said = new Set<string>();
    for (const agent of ["", copy.CLAUDE_CODE, copy.CODEX]) {
      for (const ask of ["", "   ", "a job", "another job"]) {
        said.add(readyLine(agent, ask));
      }
    }
    expect([...said].sort()).toEqual(
      [copy.READY_NO_AGENT, copy.READY_CONNECTED, copy.READY_STARTED].sort(),
    );
  });

  /** Whitespace is not a job. */
  it("does not count a job of spaces as one that started", () => {
    expect(readyLine(copy.CLAUDE_CODE, "   ")).toBe(copy.READY_CONNECTED);
  });
});

describe("the step", () => {
  it("is the prototype's, in the prototype's words", () => {
    const html = draw({ agent: copy.CLAUDE_CODE, ask: "a job" });
    expect(html).toContain(copy.READY_HEADING);
    expect(html).toContain(copy.READY_STARTED);
    expect(html).toContain(copy.OPEN_IT);
    expect(html).toContain('data-testid="ob-open"');
  });

  /** The line the step draws is the line the function decides. */
  it("draws the line for the state it is in", () => {
    expect(draw()).toContain(copy.READY_NO_AGENT);
    expect(draw({ agent: copy.CODEX })).toContain(copy.READY_CONNECTED);
    expect(draw({ agent: copy.CODEX, ask: "a job" })).toContain(copy.READY_STARTED);
  });

  /** Held while the job is being started, so one press is one session. */
  it("holds the button while it is finishing", () => {
    expect(draw({ busy: true })).toMatch(/<button disabled[^>]*data-testid="ob-open"/);
    expect(draw()).not.toMatch(/<button disabled[^>]*data-testid="ob-open"/);
  });

  /**
   * **A job that would not start does not shut the door.**
   *
   * The organisation is paid for and everything is connected; refusing
   * somebody entry to a working product because one workspace failed would
   * be the worst trade available on this screen. The refusal is shown and
   * the way in stays.
   */
  it("shows what went wrong and keeps the way in open", () => {
    const html = draw({ trouble: "Could not start it.", agent: copy.CODEX, ask: "a job" });
    expect(html).toContain("Could not start it.");
    expect(html).toContain('data-testid="ob-open"');
    expect(html).not.toMatch(/<button disabled[^>]*data-testid="ob-open"/);
    /* And nothing is said when nothing went wrong. */
    expect(draw()).not.toContain('data-testid="ob-ready-trouble"');
  });
});

/**
 * **The two things only this step does, executed rather than described.**
 *
 * They were four reads of `Flow.tsx`'s source text, on the argument that
 * neither can be driven here — no DOM in this suite, and both are network
 * calls. A mutation showed what that was worth: making **Open it** a
 * complete no-op left the suite unchanged, because a commented-out line
 * still contains `completeSetup.mutateAsync()`.
 *
 * The sequence is `finish.ts` now, with its mutations passed in the way
 * `purchase.ts` takes them, so these call it and watch what it does. The
 * two source reads that remain are about *other files* — that `Setup.tsx`
 * still has its own copy, and that `Flow` still hands this to the step —
 * and both strip comments first, which is the hole the mutation went
 * through.
 */
describe("what finishing does", () => {
  const flow = readFileSync(new URL("./Flow.tsx", import.meta.url), "utf8");
  /** The code, not the prose. A commented-out call is not a call. */
  const code = (text: string) =>
    text.replace(/\/\*[\s\S]*?\*\//g, "").replace(/^\s*\/\/.*$/gm, "");

  /** Somebody who typed a job and connected an agent: the spending case. */
  const SPENT: Answers = {
    ...NOTHING,
    ask: "Find and fix a failing test",
    agentKind: "claude-code",
    accountId: "acc_1",
    hostId: "h_1",
    repoId: "r_1",
  };

  type Made = { data: Record<string, unknown> };
  const run = async (
    answers: Answers,
    how: { session?: () => Promise<unknown>; setup?: () => Promise<unknown> } = {},
  ) => {
    const createSession = vi.fn<(args: Made) => Promise<unknown>>(
      how.session ?? (async () => ({ id: "s_1" })),
    );
    const completeSetup = vi.fn(how.setup ?? (async () => ({})));
    const onTrouble = vi.fn();
    await finish({ answers, createSession, completeSetup, onTrouble });
    return { createSession, completeSetup, onTrouble };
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
    const { completeSetup } = await run(SPENT);
    expect(completeSetup).toHaveBeenCalledTimes(1);
  });

  /**
   * **And it is finished for somebody who connected no agent either.** The
   * job is dropped, not the marking: they have still been through the flow,
   * and leaving it unmarked is what puts the self-hoster's finishing screen
   * in front of them on the next load.
   */
  it("marks it finished even where there was no job to spend", async () => {
    const { createSession, completeSetup } = await run({ ...NOTHING, ask: "", agentKind: "" });
    expect(createSession).not.toHaveBeenCalled();
    expect(completeSetup).toHaveBeenCalledTimes(1);
  });

  /**
   * **`Flow` still hands this to the step**, which is the wiring the two
   * cases above cannot see. Read off the source with the comments stripped:
   * the mutation that started all of this was satisfied by a line inside a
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
   * **The held job is spent, and only where there is something to spend it
   * on.** An agent and a job: a session. Either missing: none, and `ready`'s
   * first line says so.
   */
  it("starts the held job only when an agent was connected", async () => {
    const { createSession } = await run(SPENT);
    expect(createSession).toHaveBeenCalledTimes(1);
    expect(createSession.mock.calls[0][0]).toEqual({
      data: {
        name: "Find and fix a failing test",
        prompt: "Find and fix a failing test",
        agent: "claude-code",
        accountId: "acc_1",
        hostId: "h_1",
        repos: [{ repoId: "r_1" }],
      },
    });

    /* **Each of the three ways there is nothing to spend**, because *only
       when* is the claim and one missing field would otherwise prove it. */
    expect((await run({ ...SPENT, agentKind: "" })).createSession).not.toHaveBeenCalled();
    expect((await run({ ...SPENT, accountId: "" })).createSession).not.toHaveBeenCalled();
    expect((await run({ ...SPENT, ask: "" })).createSession).not.toHaveBeenCalled();
  });

  /** A job of spaces is not a job, which `readyLine` already says above. */
  it("does not spend a job of spaces", async () => {
    const { createSession } = await run({ ...SPENT, ask: "   " });
    expect(createSession).not.toHaveBeenCalled();
  });

  /**
   * **And finishing survives a session that would not start.** The
   * organisation is paid for and everything is connected; the call that
   * marks onboarding done is outside the `try` that starts the job.
   */
  it("marks it finished even when the job could not start", async () => {
    const { completeSetup, onTrouble } = await run(SPENT, {
      session: async () => {
        throw new Error("no workspace for you");
      },
    });
    /* The refusal is shown and the way in stays open. */
    expect(onTrouble).toHaveBeenCalledTimes(1);
    expect(completeSetup).toHaveBeenCalledTimes(1);
  });

  /**
   * **And a refusal from `complete_setup` does not strand them either.**
   * The worst of it is `Setup` drawing once more, which `Gate` handles;
   * refusing to let somebody into a product they have paid for would not
   * be.
   */
  it("lands them even when it cannot mark it finished", async () => {
    const { onTrouble } = await run(SPENT, {
      setup: async () => {
        throw new Error("no organisation");
      },
    });
    /* Not reported: it is not a sentence this screen has anywhere to put,
       and the state it leaves is one the gate already handles. */
    expect(onTrouble).not.toHaveBeenCalled();
    /* Reaching here at all is the assertion: `finish` resolved rather than
       throwing out of the handler. */
    expect(true).toBe(true);
  });
});
