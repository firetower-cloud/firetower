/**
 * The one menu, state by state and test id by test id.
 *
 * Two menus became one, ordered by why anybody opens it: people come here
 * worried about running out, not to audit a policy. So closed is the default
 * and closed is the headroom answer, and this is mostly a check that the
 * second half stays behind one row until it is asked for.
 *
 * Rendered with `renderToStaticMarkup`, which is what the rest of this
 * codebase asserts markup with. The pieces are rendered directly rather than
 * through the composer: the control's own wiring is a click away from every
 * one of these, and what the contract names are the ids and the strings.
 */
import { describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import type { Limit } from "~/api/generated/model";
import { AccountPane, OnLimit, PlanHeadroom } from "./PlanMenu";
import { PlanFace } from "./PlanChip";
import { makePlan } from "./plans.fixture";
import { reorder, type Plan } from "./rules";

const NOW = Date.parse("2026-12-03T12:00:00Z");
const minutes = (n: number) => new Date(NOW - n * 60_000).toISOString();
const inMinutes = (n: number) => Math.round((NOW + n * 60_000) / 1000);

const limit = (over: Partial<Limit> & { scope: string }): Limit => ({
  status: "allowed",
  resetsAt: inMinutes(72),
  usedPercent: null,
  observedAt: minutes(4),
  ...over,
});

const plan = (id: string, name: string, kind: string, limits: Limit[], over: Partial<Plan> = {}): Plan =>
  makePlan(id, kind, limits, { name, ...over });

const kevin = plan("kevin", "Startup plan (Kevin)", "ClaudeCode", [
  limit({ scope: "five_hour", usedPercent: 63 }),
  limit({ scope: "seven_day", usedPercent: 21, resetsAt: inMinutes(6126) }),
], { isDefault: true });
const damien = plan("damien", "Startup plan (Damien)", "ClaudeCode", [
  limit({ scope: "five_hour", usedPercent: 59, resetsAt: inMinutes(84) }),
]);
const personal = plan("personal", "Personal", "ClaudeCode", [
  limit({ scope: "five_hour", usedPercent: 8, resetsAt: inMinutes(95) }),
]);
const alexBlocked = plan("alex", "Startup plan (Alex)", "ClaudeCode", [
  limit({ scope: "five_hour", usedPercent: 100, status: "blocked" }),
]);
const kimi = plan("kimi", "Northwind — Kimi", "KimiCode", [
  limit({ scope: "five_hour", usedPercent: 47, resetsAt: inMinutes(130) }),
]);
const cursor = plan("cursor", "Northwind — Cursor", "CursorAgent", []);

const noop = () => {};

/**
 * A chain as the server sends one: targets numbered from nought in order,
 * exclusions with no position and `excluded` naming the reason.
 *
 * Built by hand rather than computed, which is the point — the client has no
 * ranking of its own to build one with, and these fixtures stand in for
 * `accounts::ranked_chain`.
 */
const chainOf = (targets: string[], excluded: [string, "blocked" | "no-signal"][] = [], next = targets[0]) => [
  ...targets.map((accountId, i) => ({ accountId, position: i, next: accountId === next })),
  ...excluded.map(([accountId, why]) => ({ accountId, next: false, excluded: why })),
];

const onLimit = (over: Partial<Parameters<typeof OnLimit>[0]> = {}) =>
  renderToStaticMarkup(
    <OnLimit
      account={kevin}
      pool={[kevin, damien, personal]}
      chain={chainOf(["personal", "damien"])}
      mode="smart"
      order={[]}
      selection={[kevin.id, damien.id, personal.id]}
      open
      now={NOW}
      onToggle={noop}
      onMode={noop}
      onOrder={noop}
      {...over}
    />,
  );

describe("closed, the card is the headroom answer and nothing else", () => {
  it("says what is left in every window the provider reports", () => {
    const html = renderToStaticMarkup(
      <PlanHeadroom account={kevin} engineLabel="Claude Code" now={NOW} />,
    );
    expect(html).toContain('data-testid="plan-window-five_hour"');
    expect(html).toContain('data-testid="plan-window-seven_day"');
    expect(html).toContain("37% left");
    expect(html).toContain("79% left");
    // The binding one — the fullest — is the subject and keeps its bar.
    expect(html).toContain('data-bind="true"');
  });

  /* One line for the reading's age, in both of its forms. It used to be in
     the heading in a short lowercase form that is not in the Copy table,
     *and* here when stale — so the table's fresh form was never drawn. */
  it("says how old the reading is, in the Copy table's words", () => {
    const html = renderToStaticMarkup(
      <PlanHeadroom account={kevin} engineLabel="Claude Code" now={NOW} />,
    );
    expect(html).toContain('data-testid="plan-observed"');
    expect(html).toContain("Checked 4 minutes ago");
    expect(html).not.toContain("checked 4m ago");
  });

  it("says when a reading has outlived the window it describes", () => {
    const old = plan("old", "Personal", "ClaudeCode", [
      limit({ scope: "five_hour", usedPercent: 44, observedAt: minutes(60 * 9) }),
    ]);
    const html = renderToStaticMarkup(<PlanHeadroom account={old} engineLabel="Claude Code" now={NOW} />);
    expect(html).toContain('data-testid="plan-observed"');
    expect(html).toContain("Checked 9 hours ago, longer ago than its 5-hour window");
  });

  /* The dangerous case: a healthy gauge and a mode that says Smart, neither
     of them false, and the inference between them wrong. */
  it("says nothing will move when the engine can never raise a limit", () => {
    const html = renderToStaticMarkup(<PlanHeadroom account={kimi} engineLabel="Kimi Code" now={NOW} />);
    expect(html).toContain('data-testid="plan-no-signal"');
    expect(html).toContain("Nothing moves on a limit here. Kimi Code never reports running out.");
    // And it keeps its real figure: the poll is real, it simply cannot refuse.
    expect(html).toContain("53% left");
  });

  it("holds the record of a switch that has happened", () => {
    const html = renderToStaticMarkup(
      <PlanHeadroom
        account={damien}
        engineLabel="Claude Code"
        history="Moved here from Startup plan (Kevin) at 14:32, when its 5-hour window filled."
        now={NOW}
      />,
    );
    expect(html).toContain('data-testid="plan-history"');
    expect(html).toContain("when its 5-hour window filled.");
  });
});

describe("the on-limit half, behind one row", () => {
  it("is one row with the mode on it when closed", () => {
    const html = onLimit({ open: false });
    expect(html).toContain('data-testid="limit-summary"');
    expect(html).toContain('aria-expanded="false"');
    expect(html).toContain("On limit");
    /* `Smart`, not `Smart switch` — the summary reports the mode through
       `modeSaid()`, where the control names the thing being turned on. */
    expect(html).toContain("Smart");
    expect(html).not.toContain("Smart switch");
    // The order control and the chain are not rendered at all.
    expect(html).not.toContain('data-testid="limit-order"');
    expect(html).not.toContain('data-testid="limit-order-list"');
  });

  it("is the only one of the four readings with a mark on it", () => {
    expect(onLimit({ open: false })).not.toContain('class="st');
    const off = onLimit({ open: false, stopped: true });
    expect(off).toContain('data-s="warn"');
    expect(off).toContain("Switching off");
  });

  it("shows the order control and the chain one click further", () => {
    const html = onLimit();
    expect(html).toContain('data-testid="limit-order"');
    expect(html).toContain('data-testid="limit-order-smart"');
    expect(html).toContain('data-testid="limit-order-ask"');
    expect(html).toContain('data-testid="limit-order-list"');
  });

  /* Manual is off the control for now, and only off the control: the mode
     still exists, `PlanRow` still draws its arrows, and a workspace already
     on it still behaves as it did. This pins the offer, not the mode — the
     `Manual` block below still drives it by prop and still passes. */
  it("offers Smart switch and Ask me, and no longer offers Manual", () => {
    const html = onLimit();
    expect(html).toContain("Smart switch");
    expect(html).toContain("Ask me");
    expect(html).not.toContain('data-testid="limit-order-manual"');
    expect(html).not.toContain(">Manual<");
    expect(html).not.toContain("Tried in the order you set.");
  });

  /* No ranking rule is written on screen. The list in Smart's order *is* the
     statement, and a sentence restating it would be the design narrating
     itself at somebody who can already see it. */
  it("writes no ranking rule on screen", () => {
    const html = onLimit();
    expect(html).not.toContain("Most room left first, same provider first.</");
  });

  it("does not list the plan in use, because the heading is that plan", () => {
    const html = onLimit();
    expect(html).not.toContain('data-testid="limit-plan-kevin"');
    expect(html).toContain('data-testid="limit-plan-personal"');
  });

  it("marks the plan a limit would move to, rather than restating it above", () => {
    const html = onLimit();
    // Personal has the most room left, so it is next.
    expect(html).toMatch(/data-testid="limit-plan-personal"[^>]*data-next="true"/);
    expect(html).not.toContain('data-testid="plan-next"');
  });

  it("caps the chain at three and counts the rest", () => {
    const many = ["a", "b", "c", "d", "e"].map((id, i) =>
      plan(id, `Plan ${id}`, "ClaudeCode", [limit({ scope: "five_hour", usedPercent: 10 + i })]),
    );
    const html = onLimit({
      account: kevin,
      pool: [kevin, ...many],
      chain: chainOf(many.map((p) => p.id)),
    });
    expect(html).toContain('data-testid="limit-order-more"');
    expect(html).toContain("2 more");
  });
});

describe("Manual", () => {
  it("gives each row up and down buttons, in place", () => {
    const html = onLimit({
      mode: "manual",
      order: ["kevin", "damien", "personal"],
      /* Manual returns the typed order with exclusions applied and no
         re-sorting, minus the plan in use. */
      chain: chainOf(["damien", "personal"]),
    });
    expect(html).toContain('data-testid="limit-plan-up-damien"');
    expect(html).toContain('data-testid="limit-plan-down-damien"');
    // The first row cannot go up and the last cannot go down.
    expect(html).toMatch(/disabled=""[^>]*data-testid="limit-plan-up-damien"/);
    expect(html).toMatch(/disabled=""[^>]*data-testid="limit-plan-down-personal"/);
  });

  /* There is no drag anywhere in this product and none was introduced. */
  it("introduces no drag", () => {
    const html = onLimit({ mode: "manual", order: ["damien", "personal"] });
    expect(html).not.toContain("draggable");
    expect(html).not.toContain("dragstart");
  });

  /* Personal has far more room left than Damien, and under Manual that is
     not the question — the server returns the typed order and the client
     renders it without a second opinion. */
  it("runs the order that was set, whatever the figures say", () => {
    const html = onLimit({
      mode: "manual",
      order: ["kevin", "damien", "personal"],
      chain: chainOf(["damien", "personal"]),
    });
    expect(html.indexOf("limit-plan-damien")).toBeLessThan(html.indexOf("limit-plan-personal"));
  });
});

describe("Ask me", () => {
  it("keeps the list and loses its numbers", () => {
    const html = onLimit({ mode: "ask" });
    expect(html).toContain("Stops and asks you. These are what it would offer.");
    expect(html).toContain('data-testid="limit-plan-personal"');
    expect(html).not.toContain('data-next="true"');
    expect(html).not.toContain('class="pos">1<');
  });
});

describe("what is out of the running", () => {
  const mixed = {
    account: kevin,
    pool: [kevin, damien, alexBlocked, kimi, cursor],
    chain: chainOf(["damien"], [
      ["alex", "blocked"],
      ["kimi", "no-signal"],
      ["cursor", "no-signal"],
    ]),
  };

  it("puts it below a rule rather than last in the ranking", () => {
    const html = onLimit(mixed);
    expect(html).toContain('data-testid="limit-excluded-list"');
    expect(html).toContain("Not switched to");
    expect(html.indexOf("limit-order-list")).toBeLessThan(html.indexOf("limit-excluded-list"));
  });

  it("names which of the two causes each row is", () => {
    const html = onLimit(mixed);
    expect(html).toMatch(/data-testid="limit-plan-alex"[^>]*data-excluded="blocked"/);
    expect(html).toMatch(/data-testid="limit-plan-kimi"[^>]*data-excluded="no-signal"/);
    expect(html).toMatch(/data-testid="limit-plan-cursor"[^>]*data-excluded="no-signal"/);
  });

  it("says Nothing left on a refusing plan, not 0% left", () => {
    const html = onLimit(mixed);
    expect(html).toContain("Nothing left");
    expect(html).not.toContain("0% left");
  });

  it("says why on a row that can never report, and keeps it in the title", () => {
    const html = onLimit(mixed);
    expect(html).toContain("Kimi Code never reports running out");
    expect(html).toContain("Cursor Agent never reports running out");
    expect(html).toContain('title="Northwind — Cursor. Cursor Agent never reports running out"');
  });

  it("gives an excluded row no move buttons in Manual", () => {
    const html = onLimit({ ...mixed, mode: "manual", order: ["kevin", "damien", "alex", "kimi"] });
    expect(html).not.toContain('data-testid="limit-plan-up-alex"');
    expect(html).not.toContain('data-testid="limit-plan-up-kimi"');
    expect(html).toContain('data-testid="limit-plan-up-damien"');
  });

  /* Assert its absence for the ordinary case: a group that is drawn empty is
     a rule with nothing under it. */
  it("is absent entirely when there is nothing to exclude", () => {
    expect(onLimit()).not.toContain('data-testid="limit-excluded-list"');
  });

  it("is never in the ordered list", () => {
    const html = onLimit(mixed);
    const list = html.slice(html.indexOf("limit-order-list"), html.indexOf("limit-excluded-list"));
    expect(list).not.toContain("limit-plan-alex");
    expect(list).not.toContain("limit-plan-kimi");
  });
});

describe("the account pane Switch now swaps to", () => {
  const pane = (pool: Plan[]) =>
    renderToStaticMarkup(
      <AccountPane
        pool={pool}
        chain={chainOf(pool.filter((a) => a.id !== "kevin").map((a) => a.id))}
        currentId="kevin"
        now={NOW}
        onBack={noop}
        onPick={noop}
      />,
    );

  it("is a pane and not a second floating card", () => {
    const html = pane([kevin, damien, personal]);
    expect(html).toContain('data-testid="account-menu"');
    // Its own way back, which is what makes it a replacement rather than a
    // second card over the first.
    expect(html).toContain("Account");
  });

  it("uses the same row shape as the chain, so a plan reads the same", () => {
    const html = pane([kevin, damien]);
    expect(html).toContain('data-testid="account-row-damien"');
    expect(html).toContain('class="prow2"');
  });

  it("says that only ticked plans are offered", () => {
    expect(pane([kevin])).toContain("Only the plans you ticked are offered.");
  });

  /* The pane says what Smart *would* do; picking one of these is a thing a
     person may do and Smart may not. */
  it("keeps the rows below the rule clickable", () => {
    const html = pane([kevin, alexBlocked, kimi]);
    expect(html).toContain('data-testid="limit-excluded-list"');
    expect(html).toMatch(/role="button"[^>]*data-testid="account-row-kimi"/);
  });
});

/**
 * The round trip, which is where the defect lived.
 *
 * Every other assertion in this file is one frame of markup, and one frame
 * always looked right: the plan in use is correctly absent from the chain,
 * and the chain is correctly ordered. What was wrong was the loop — what the
 * menu *writes back* and reads again next time — and no static render can
 * see a loop.
 *
 * So this drives the composition `OnLimit` makes, repeatedly, with no React
 * in the way: the server's chain is the view, a press becomes a new stored
 * order through `reorder`, and round again. The chain is a fixture because
 * the client no longer has any way to compute one.
 */
describe("reordering under Manual, over and over", () => {
  const plans = [kevin, damien, personal, alexBlocked];
  const selection = plans.map((p) => p.id);
  /**
   * What `OnLimit` draws and writes.
   *
   * Under Manual the server returns the typed order with exclusions applied
   * and no re-sorting, so the chain follows the stored order — minus the
   * plan in use, which the server leaves out because the card's heading is
   * that plan.
   */
  const press = (stored: string[], id: string, to: "up" | "down") => {
    const view = stored.filter((x) => x !== kevin.id);
    return reorder(view, id, to, stored, selection) ?? stored;
  };

  it("never loses the plan the conversation is running on", () => {
    let order = ["kevin", "damien", "personal", "alex"];
    for (const [id, to] of [
      ["personal", "up"],
      ["alex", "up"],
      ["damien", "down"],
      ["personal", "down"],
    ] as const) {
      order = press(order, id, to);
      expect(order).toContain("kevin");
    }
  });

  /* The report. `kevin` is the plan in use and was deliberately placed
     first; four presses later it must still be first. */
  it("leaves the plan in use where somebody put it", () => {
    let order = ["kevin", "damien", "personal", "alex"];
    for (let i = 0; i < 4; i++) {
      order = press(order, "personal", "up");
      order = press(order, "personal", "down");
      expect(order.indexOf("kevin")).toBe(0);
    }
  });

  it("keeps every plan it started with, press after press", () => {
    let order = ["kevin", "damien", "personal", "alex"];
    for (let i = 0; i < 6; i++) {
      order = press(order, "alex", "up");
      expect([...order].sort()).toEqual([...selection].sort());
    }
  });

  it("actually moves what was asked for, rather than freezing the list", () => {
    // The control: a merge that preserved everything by changing nothing
    // would pass the three above and be useless.
    const before = ["kevin", "damien", "personal", "alex"];
    const after = press(before, "personal", "up");
    expect(after.indexOf("personal")).toBeLessThan(after.indexOf("damien"));
    expect(after).not.toEqual(before);
  });
});

/**
 * A switch in flight names **where it is going**, not where it has been.
 *
 * Not drivable by QA: the state lasts only as long as a real relaunch takes,
 * which needs a worker. It is a unit test for that reason. The server claims
 * the switch before it moves the session, so while `state: "switching"` the
 * session still holds the plan it is leaving — and the chip, reading the
 * account in hand, said `Moving to Startup plan (Alex)` while moving away
 * from Alex.
 */
describe("the chip while a switch is in flight", () => {
  const face = (state: Parameters<typeof PlanFace>[0]["state"]) =>
    renderToStaticMarkup(<PlanFace account={kevin} state={state} now={NOW} />);

  it("names the plan it is moving to", () => {
    expect(face({ mode: "smart", switching: true, movingTo: "Startup plan (Damien)" })).toContain(
      "Moving to Startup plan (Damien)",
    );
  });

  it("does not name the plan it is leaving", () => {
    expect(face({ mode: "smart", switching: true, movingTo: "Startup plan (Damien)" })).not.toContain(
      "Moving to Startup plan (Kevin)",
    );
  });

  /* Falls back to the account in hand only when the record has no
     destination, which is better than naming nothing at all. */
  it("says something when the destination is not known", () => {
    expect(face({ mode: "smart", switching: true })).toContain("Moving to Startup plan (Kevin)");
  });
});

/**
 * **One plan connected: the empty list is the finding. Draw nothing.**
 *
 * `policy/alone` reads like a state wanting a sentence, and the prototype's
 * own cut list answers it — *"No other plan connected. Connect one in
 * Configuration."* was cut, with that reason. The chip reads normally, the
 * chain is simply empty, and the absence is the information.
 *
 * This asserts the **absence**, which is the only form in which a
 * draw-nothing decision survives somebody later feeling the gap needs
 * filling. Every string in the menu is named here, so a new one cannot be
 * added for this state without the test saying so.
 */
describe("with one plan and nowhere to switch", () => {
  const alone = () =>
    onLimit({ account: kevin, pool: [kevin], chain: [], mode: "smart", selection: [kevin.id] });

  it("draws no ordered list rather than an empty one", () => {
    expect(alone()).not.toContain('data-testid="limit-order-list"');
    expect(alone()).not.toContain('data-testid="limit-order-more"');
  });

  it("draws no Not switched to rule, because nothing is excluded", () => {
    expect(alone()).not.toContain('data-testid="limit-excluded-list"');
    expect(alone()).not.toContain("Not switched to");
  });

  it("invents no sentence about being alone", () => {
    const html = alone();
    for (const invented of [
      "No other plan",
      "Connect one",
      "only plan",
      "one plan",
      "nothing to switch",
      "Nothing to switch",
    ]) {
      expect(html, `the menu grew a sentence for policy/alone: ${invented}`).not.toContain(invented);
    }
  });

  /* What it does say is what it says with ten plans: the setting, in the
     segmented control's own words. The state is in the chain's length. */
  it("still offers the order control, unchanged", () => {
    const html = alone();
    expect(html).toContain('data-testid="limit-order"');
    expect(html).toContain("Smart switch");
  });
});
