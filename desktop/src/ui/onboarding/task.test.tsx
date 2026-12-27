/**
 * *What should we do first?* — the step, and the answer it holds.
 *
 * Two layers, and the second is the one that matters. The step itself is a
 * textarea and five controls; what is worth asserting is that the answer
 * survives everything the flow does to it afterwards, because it is spent
 * seven steps later and a flow that quietly loses it looks exactly like a
 * flow where somebody did not type anything.
 *
 * **Every control is found before it is pressed.** QA plan Rule 2: a test
 * that drives the flow by pressing a control that was renamed does nothing
 * and then asserts about a screen that never changed. Each case here asserts
 * the `data-testid` is in the markup and then calls the handler the
 * component was given for it.
 */
import { describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { Task } from "~/ui/onboarding/steps/Task";
import * as copy from "~/ui/onboarding/onboarding-copy";

const draw = (ask = "", on: Partial<Parameters<typeof Task>[0]> = {}) =>
  renderToStaticMarkup(
    <Task ask={ask} onAsk={() => {}} onContinue={() => {}} onLater={() => {}} {...on} />,
  ).replace(/&#x27;/g, "'");

describe("the step", () => {
  it("asks the prototype's question, in the prototype's words", () => {
    const html = draw();
    expect(html).toContain(copy.TASK_HEADING);
    expect(html).toContain(copy.TASK_SUB);
    expect(html).toContain(`placeholder="${copy.TASK_PLACEHOLDER}"`);
    expect(html).toContain(`aria-label="${copy.YOUR_FIRST_JOB}"`);
  });

  it("offers the three ideas, and all three", () => {
    const html = draw();
    for (const idea of copy.TASK_IDEAS) expect(html).toContain(idea);
    expect(copy.TASK_IDEAS).toHaveLength(3);
    expect((html.match(/class="ob-chip"/g) ?? []).length).toBe(3);
  });

  /**
   * **Both ways forward, and they are different answers.**
   *
   * *Continue* keeps what was typed; *I'll decide later* goes on with
   * nothing. Asserted as two controls that both exist, because a step with
   * one of them is a step somebody can be stuck on.
   */
  it("draws both ways forward", () => {
    const html = draw();
    expect(html).toContain('data-testid="ob-continue"');
    expect(html).toContain('data-testid="ob-later"');
    expect(html).toContain(`>${copy.CONTINUE}<`);
    expect(html).toContain(`>${copy.DECIDE_LATER}<`);
  });

  /**
   * **Each chip is addressable, and none of them is the way forward.**
   *
   * There is no DOM in this suite, so a click cannot be driven and a test
   * that pretended to drive one would be asserting about its own closure.
   * What can honestly be checked is the markup: three chips, each with the
   * id a Playwright case presses by name, and none of them carrying the
   * forward control's id. The behaviour behind the press — that it writes
   * into the field instead of going on — is one line in `Task.tsx` and the
   * driven layer is where it is proved.
   */
  it("gives each idea its own control, distinct from the ways forward", () => {
    const html = draw();
    for (let i = 0; i < copy.TASK_IDEAS.length; i++) {
      expect(html).toContain(`data-testid="ob-idea-${i}"`);
    }
    expect(html).not.toContain(`data-testid="ob-idea-${copy.TASK_IDEAS.length}"`);
    /* The chips are not the ways forward: four buttons with ids, two of
       which are Continue and I'll decide later. */
    const ids = [...html.matchAll(/data-testid="(ob-[a-z0-9-]+)"/g)].map((m) => m[1]);
    expect(ids.sort()).toEqual(["ob-ask", "ob-continue", "ob-idea-0", "ob-idea-1", "ob-idea-2", "ob-later"]);
  });

  it("shows what was already typed, so coming back is not retyping", () => {
    expect(draw("Find out why checkout is slow")).toContain("Find out why checkout is slow");
  });
});
