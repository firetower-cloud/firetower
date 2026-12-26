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
import { describe, expect, it } from "vitest";
import { readFileSync } from "node:fs";
import { renderToStaticMarkup } from "react-dom/server";
import { Ready, readyLine } from "~/ui/onboarding/steps/Ready";
import * as copy from "~/ui/onboarding/onboarding-copy";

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
 * **The two things only this step does**, asserted on the source.
 *
 * Neither can be driven here — there is no DOM in this suite and both are
 * network calls — and both are the kind of line that is quietly dropped in
 * a refactor with nothing going red.
 */
describe("what finishing does", () => {
  const flow = readFileSync(new URL("./Flow.tsx", import.meta.url), "utf8");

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
  it("marks the onboarding finished", () => {
    expect(flow).toContain("useCompleteSetup");
    expect(flow).toContain("completeSetup.mutateAsync()");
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
    const setup = readFileSync(new URL("../Setup.tsx", import.meta.url), "utf8");
    expect(setup).toContain("useCompleteSetup");
    expect(setup).toContain("is set up");
    expect(setup).toContain("Open Firetower");
  });

  /**
   * **The held job is spent, and only where there is something to spend it
   * on.** An agent and a job: a session. Either missing: none, and `ready`'s
   * first line says so.
   */
  it("starts the held job only when an agent was connected", () => {
    expect(flow).toContain("useCreateSession");
    expect(flow).toMatch(/if \(job && answers\.agentKind && answers\.accountId\)/);
  });

  /**
   * **And finishing survives a session that would not start.** The
   * organisation is paid for and everything is connected; the call that
   * marks onboarding done is outside the `try` that starts the job.
   */
  it("marks it finished even when the job could not start", () => {
    const started = flow.indexOf("createSession.mutateAsync");
    const marked = flow.indexOf("completeSetup.mutateAsync");
    const landed = flow.indexOf("onLanded()");
    expect(started).toBeGreaterThan(-1);
    expect(marked).toBeGreaterThan(started);
    expect(landed).toBeGreaterThan(marked);
  });
});
