import { describe, expect, it } from "vitest";
import { workBlocked } from "./blocked";
import { COPY } from "./copy";
import type { Policy } from "~/api/generated/model";

const policy = (over: Partial<Policy> = {}): Policy =>
  ({
    mode: "Smart",
    selection: [],
    order: [],
    switchingEnabled: true,
    stopped: null,
    selections: [],
    revision: 1,
    hidden: 0,
    ...over,
  }) as Policy;

describe("whether work can start", () => {
  it("is not refused while the policy is still being read", () => {
    expect(workBlocked(undefined, true)).toBeNull();
  });

  it("is not refused when a plan is ticked", () => {
    expect(workBlocked(policy({ selection: ["a_1"] }), true)).toBeNull();
  });

  it("is refused with nothing ticked, and says what to do", () => {
    expect(workBlocked(policy(), true)).toBe(COPY.plan.cannotStart);
  });
});

/**
 * **The defect this was written for.** `limits::readable` strips the owner's
 * accounts out of the selection before it reaches a colleague, leaving a
 * count in their place. Read without the count, a shared workspace with a
 * ticked plan looked like one with none — so the composer shut over a
 * workspace whose agent was running perfectly well on the owner's plan.
 */
describe("a plan the reader may not be told about", () => {
  it("does not read as no plan at all", () => {
    expect(workBlocked(policy({ selection: [], hidden: 1 }), false)).toBeNull();
  });

  /* The bait: an empty selection with nothing hidden is still a real refusal,
     and a fix that returned null whenever the selection was empty would pass
     the assertion above while making the boundary unenforceable. */
  it("still refuses when there is genuinely nothing ticked", () => {
    expect(workBlocked(policy({ selection: [], hidden: 0 }), false)).not.toBeNull();
  });

  /* And it names who can act. Telling somebody to tick a plan when ticking is
     not theirs is a sentence about a control they do not have. */
  it("tells a colleague whose job it is, rather than naming a control they lack", () => {
    expect(workBlocked(policy(), false)).toBe(COPY.plan.ownerHasNone);
    expect(workBlocked(policy(), true)).toBe(COPY.plan.cannotStart);
  });
});
