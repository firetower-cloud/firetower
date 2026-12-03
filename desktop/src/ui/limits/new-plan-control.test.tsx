/**
 * The new-workspace bar: what the workspace you are about to start will run
 * on, shown rather than asked.
 *
 * **The thing worth testing is the difference between the two surfaces.**
 * Changing the policy here changes it for next time; changing it inside a
 * running conversation does not. Nothing on screen can show that except one
 * line, so the line is load-bearing and its absence from the other menu is
 * just as load-bearing — a bar that said it in both places would be telling
 * somebody their one-off was a preference.
 */
import { describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { NewPlanControl, NewPlanMenu } from "./NewPlanControl";
import { accountsKey } from "~/api/accounts";
import { defaultLimitPolicyKey, NO_POLICY, seededDefault, type LimitPolicy } from "~/api/limit-policy";
import { makePlan, makeLimit } from "./plans.fixture";
import type { Account } from "~/api/generated/model";

const NOW = Date.now();
const limit = makeLimit(NOW);
const inMinutes = (n: number) => Math.round((NOW + n * 60_000) / 1000);

const kevin = makePlan("kevin", "ClaudeCode", [
  limit({ scope: "five_hour", usedPercent: 63, resetsAt: inMinutes(72) }),
], { name: "Startup plan (Kevin)" });
const alex = makePlan("alex", "ClaudeCode", [
  limit({ scope: "five_hour", usedPercent: 8, resetsAt: inMinutes(95) }),
], { name: "Startup plan (Alex)" });

function draw(remembered: LimitPolicy | null, accounts = [kevin, alex]) {
  const cache = new QueryClient({
    defaultOptions: { queries: { retry: false, refetchOnMount: false } },
  });
  cache.setQueryData(accountsKey, accounts as Account[]);
  cache.setQueryData(defaultLimitPolicyKey(), remembered);
  return renderToStaticMarkup(
    <QueryClientProvider client={cache}>
      <NewPlanControl agent="ClaudeCode" accountId="kevin" />
    </QueryClientProvider>,
  );
}

describe("the bar before anything starts", () => {
  it("writes the policy on the bar rather than asking for one", () => {
    const html = draw({ ...NO_POLICY, selection: ["kevin", "alex"] });
    expect(html).toContain('data-testid="new-on-limit"');
    // The same chip the conversation's bar carries: meter, figure, policy.
    expect(html).toContain('data-testid="composer-plan-meter"');
    expect(html).toContain("37% left");
    expect(html).toContain("Smart");
  });

  it("says which mode is remembered", () => {
    expect(draw({ ...NO_POLICY, mode: "manual", selection: ["kevin"] })).toContain("Manual");
    expect(draw({ ...NO_POLICY, mode: "ask", selection: ["kevin"] })).toContain("Ask me");
  });

  /**
   * Nothing remembered is a real state — this person has never said — and
   * the bar still has to show what the workspace will actually get, which is
   * Smart over every plan they can spend. There is no endpoint that answers
   * that, so it is computed from the accounts already in hand.
   */
  it("shows what a new workspace will get when nothing is remembered", () => {
    const html = draw(null);
    expect(html).toContain('data-testid="new-on-limit"');
    expect(html).toContain("Smart");
    expect(html).not.toContain("No plan ticked");
  });

  it("says nothing is ticked when the remembered answer is empty", () => {
    // Different from never having said: they ticked nothing, deliberately.
    expect(draw({ ...NO_POLICY, selection: [] })).toContain("No plan ticked");
  });

  it("draws nothing at all before there is an account to report on", () => {
    expect(draw(null, [])).toBe("");
  });
});

describe("what the seeded default resolves to", () => {
  it("is the remembered answer when there is one, verbatim", () => {
    const remembered = { ...NO_POLICY, mode: "manual" as const, selection: ["kevin"] };
    expect(seededDefault(remembered, ["kevin", "alex"])).toBe(remembered);
  });

  it("is Smart over everything spendable when there is not", () => {
    expect(seededDefault(null, ["kevin", "alex"])).toEqual({
      ...NO_POLICY,
      selection: ["kevin", "alex"],
    });
  });

  /* An empty selection is an answer and not an absence: it means work cannot
     start, and widening it back out here would undo somebody's decision. */
  it("keeps a remembered empty selection empty", () => {
    const ticked = { ...NO_POLICY, selection: [] };
    expect(seededDefault(ticked, ["kevin", "alex"]).selection).toEqual([]);
  });
});

/**
 * The difference between the two menus, which is the whole of this surface.
 *
 * The conversation's menu is `PlanControl`'s and says nothing about scope —
 * a control sitting in a conversation is that conversation's, so a line
 * saying so would be labelling the room it stands in. This one says the
 * opposite thing, which the room cannot: the change outlives what is about
 * to be started.
 */
describe("the one line that depends on where the menu was opened from", () => {
  const menu = (limitOpen = false) =>
    renderToStaticMarkup(
      <NewPlanMenu
        account={kevin}
        engineLabel="Claude Code"
        pool={[kevin, alex]}
        mode="smart"
        order={[]}
        limitOpen={limitOpen}
        now={NOW}
        onToggleLimit={() => {}}
        onMode={() => {}}
        onOrder={() => {}}
        onChoosePlans={() => {}}
      />,
    );

  it("says the change is kept, here and only here", () => {
    const html = menu();
    expect(html).toContain('data-testid="limit-scope-note"');
    expect(html).toContain("Kept for new workspaces");
  });

  it("is absent from the conversation's menu, which is the other half of it", async () => {
    // Read off the source rather than rendered, because the assertion is
    // about a component *not* containing something — and the honest way to
    // check that is to look at what it is made of.
    const { readFileSync } = await import("node:fs");
    const planControl = readFileSync(new URL("./PlanControl.tsx", import.meta.url), "utf8");
    expect(planControl).not.toContain("limit-scope-note");
    expect(planControl).not.toContain("keptForNew");
  });

  it("is otherwise the same menu, down to the order control", () => {
    const html = menu(true);
    expect(html).toContain('data-testid="limit-order"');
    expect(html).toContain('data-testid="limit-order-list"');
    expect(html).toContain('data-testid="limit-choose-plans"');
    // And it offers no Switch now: nothing is running to switch.
    expect(html).not.toContain('data-testid="plan-switch-now"');
  });
});
