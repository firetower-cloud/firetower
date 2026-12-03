/**
 * What choosing a model will cost, **in both places a model is chosen.**
 *
 * It existed only on the start composer. Inside a conversation `AgentPicker`
 * drew its own static notes — *More capable, more expensive* — and emitted no
 * `model-menu` and no `model-row-*` at all, so the one question this ticket
 * is about was absent from the surface somebody actually uses most.
 *
 * Both pickers now read the same `modelReach`, so the sentence cannot differ
 * between them.
 */
import { describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { ControlOptions } from "~/ui/ControlOptions";
import { makePlan, makeLimit } from "./plans.fixture";
import type { Control } from "~/api/generated/model";
import type { Plan } from "./rules";

const NOW = Date.parse("2026-12-03T12:00:00Z");
const limit = makeLimit(NOW);
const inMinutes = (n: number) => Math.round((NOW + n * 60_000) / 1000);

const kevin = makePlan("kevin", "ClaudeCode", [
  limit({ scope: "five_hour", usedPercent: 63, resetsAt: inMinutes(72) }),
], { name: "Startup plan (Kevin)" });
const alex = makePlan("alex", "ClaudeCode", [
  limit({ scope: "five_hour", usedPercent: 81, resetsAt: inMinutes(48) }),
], { name: "Startup plan (Alex)" });
const codex = makePlan("codex", "Codex", [
  limit({ scope: "5_hour", usedPercent: 30, resetsAt: inMinutes(60) }),
], { name: "Codex plan" });
const refusing = makePlan("spent", "ClaudeCode", [
  limit({ scope: "five_hour", usedPercent: 100, status: "blocked", resetsAt: inMinutes(72) }),
], { name: "Spent plan" });

const MODELS: Control = {
  kind: "model",
  fallback: "Model",
  current: "opus-4-6",
  choices: [
    { value: "opus-4-6", label: "Opus 4.6", note: "More capable, more expensive" },
    { value: "sonnet-4-6", label: "Sonnet 4.6" },
  ],
};

const noop = () => {};

/**
 * Both pickers now render **the same component**, which is the fix: they drew
 * the same list of the same choices from two implementations, and the reach
 * line was built into one of them. `disabled` is the only difference between
 * the call sites — the conversation's picker greys the list while an ACP
 * session confirms a pick — so these two are that one component with and
 * without it.
 */
const inConversation = (accounts: Plan[]) =>
  renderToStaticMarkup(
    <ControlOptions
      control={MODELS}
      agent="ClaudeCode"
      accounts={accounts}
      now={NOW}
      value="opus-4-6"
      onBack={noop}
      onPick={noop}
    />,
  );

describe("the model pane inside a conversation", () => {
  /* It had no ids at all, so nothing downstream could find it. */
  it("is a model pane that can be found by name", () => {
    const html = inConversation([kevin, alex]);
    expect(html).toContain('data-testid="model-menu"');
    expect(html).toContain('data-testid="model-row-opus-4-6"');
    expect(html).toContain('data-testid="model-row-sonnet-4-6"');
  });

  it("says what choosing a model will cost, instead of a static note", () => {
    const html = inConversation([kevin, alex]);
    expect(html).toContain("37% left on your best plan, of 2");
    expect(html).not.toContain("More capable, more expensive");
  });

  it("keeps the static note when there is no plan to report on", () => {
    // An ACP session, or one whose accounts have not arrived. The agent's own
    // note is better than nothing, and nothing is better than a wrong figure.
    expect(inConversation([])).toContain("More capable, more expensive");
  });
});

/**
 * The same sentence in both places, which is the point of one `modelReach`.
 *
 * Two models on one provider **must** read the same figure — allowance is
 * metered per plan and per window, not per model — and the two surfaces must
 * read the same as each other.
 */
describe("the two pickers agree, because they are one", () => {
  const cases: [string, Plan[]][] = [
    ["37% left on your best plan, of 2", [kevin, alex]],
    ["37% left on your best plan, the one that runs it", [kevin]],
    ["Claude Code. Not in this selection.", [codex]],
    ["No plan for another 1h 12m", [refusing]],
  ];

  it.each(cases)("says %s", (said, accounts) => {
    expect(inConversation(accounts)).toContain(said);
  });

  it("gives both models on one provider the same figure", () => {
    expect(inConversation([kevin, alex]).match(/37% left on your best plan, of 2/g)).toHaveLength(2);
  });

  /* The structural half of the same claim: there is one implementation, so
     the conversation cannot grow a reach line the start bar lacks again. */
  it("is literally the same component at both call sites", async () => {
    const { readFileSync } = await import("node:fs");
    for (const where of ["../AgentPicker.tsx", "../RunPicker.tsx"]) {
      const file = readFileSync(new URL(where, import.meta.url), "utf8");
      expect(file).toContain("ControlOptions");
      expect(file).not.toContain("modelReach");
    }
  });
});

/* Greying it out is how an interface says you are being withheld from, which
   this codebase has already decided against. */
describe("a model no plan can serve", () => {
  it("stays pickable, and says what will happen instead", () => {
    const html = inConversation([refusing]);
    expect(html).toContain("No plan for another 1h 12m");
    expect(html).not.toContain("disabled");
  });
});
