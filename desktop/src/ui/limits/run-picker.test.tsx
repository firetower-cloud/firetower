/**
 * The account pane and the model picker, now that the data reaches them.
 *
 * The account list was a name and whether it was the default. Everything else
 * was already on the wire — `limits[]` has been populated for as long as the
 * endpoint has existed — and was narrowed away by a `{id, name, isDefault}`
 * map one line before the only place that wanted it. Widening that map is
 * most of this ticket, and these are the two surfaces it buys.
 *
 * The panes are rendered directly rather than clicked into, which is what
 * `renderToStaticMarkup` can do: `RunPicker` holds which one is open in its
 * own state, and the bodies are the exported components below it.
 */
import { describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import type { Control, Limit } from "~/api/generated/model";
import { AccountOptions, ControlOptions } from "~/ui/RunPicker";
import type { Plan } from "./rules";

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
  ({
    id,
    name,
    kind,
    mode: "Subscription",
    enabled: true,
    state: "connected",
    credentialSet: true,
    isDefault: false,
    revision: 1,
    limits,
    ...over,
  }) as unknown as Plan;

const kevin = plan(
  "kevin",
  "Startup plan (Kevin)",
  "ClaudeCode",
  [
    limit({ scope: "five_hour", usedPercent: 63 }),
    limit({ scope: "seven_day", usedPercent: 21, resetsAt: inMinutes(6126) }),
  ],
  { isDefault: true },
);
/** Read 95 minutes ago, which is old enough for the row to say so. */
const alex = plan("alex", "Startup plan (Alex)", "ClaudeCode", [
  limit({ scope: "five_hour", usedPercent: 81, resetsAt: inMinutes(48), observedAt: minutes(95) }),
]);
const refusing = plan("spent", "Spent plan", "ClaudeCode", [
  limit({ scope: "five_hour", usedPercent: 100, status: "blocked", resetsAt: inMinutes(72) }),
]);
const codex = plan("codex", "Codex plan", "Codex", [limit({ scope: "5_hour", usedPercent: 30 })]);

const MODELS: Control = {
  kind: "model",
  fallback: "Model",
  current: "opus-4-6",
  choices: [
    { value: "opus-4-6", label: "Opus 4.6" },
    { value: "sonnet-4-6", label: "Sonnet 4.6" },
  ],
};
const EFFORT: Control = {
  kind: "effort",
  fallback: "Effort",
  current: "high",
  choices: [{ value: "high", label: "High", note: "Thinks longer" }],
};

const noop = () => {};

const accountPane = (accounts: Plan[]) =>
  renderToStaticMarkup(
    <AccountOptions
      accounts={accounts}
      agent="ClaudeCode"
      accountId="kevin"
      now={NOW}
      onBack={noop}
      onPick={noop}
    />,
  );

const controlPane = (control: Control, accounts: Plan[]) =>
  renderToStaticMarkup(
    <ControlOptions
      control={control}
      agent="ClaudeCode"
      accounts={accounts}
      now={NOW}
      value={control.current ?? undefined}
      onBack={noop}
      onPick={noop}
    />,
  );

describe("each account row", () => {
  it("shows headroom, the binding window and its reset", () => {
    const html = accountPane([kevin, alex]);
    expect(html).toContain('data-testid="account-row-kevin"');
    expect(html).toContain("37% left");
    expect(html).toContain("5-hour, resets in 1h 12m");
  });

  it("shows the reading's age once it is old enough to matter", () => {
    const html = accountPane([kevin, alex]);
    expect(html).toMatch(/account-row-alex[\s\S]*?2h ago/);
    // Kevin was read four minutes ago, which is noise on a line this full.
    expect(html).not.toMatch(/account-row-kevin[\s\S]*?4m ago/);
  });

  it("is the same row shape the on-limit chain uses", () => {
    expect(accountPane([kevin])).toContain('class="prow2"');
  });

  it("names the default without spending a row on it", () => {
    expect(accountPane([kevin])).toContain("default");
  });

  it("ticks the one in use", () => {
    expect(accountPane([kevin, alex])).toMatch(/data-testid="account-row-kevin"[^>]*data-in="true"/);
  });

  /* The client's definition of a spent account has to match the server's,
     which is the whole of the known trap: a refusing plan is out of the
     running, and a full one is not. */
  it("puts a refusing plan below the rule and leaves it clickable", () => {
    const html = accountPane([kevin, refusing]);
    expect(html).toContain('data-testid="limit-excluded-list"');
    expect(html).toContain("Not switched to");
    expect(html).toMatch(/data-testid="account-row-spent"[^>]*data-excluded="blocked"/);
    expect(html).toMatch(/role="button"[^>]*data-testid="account-row-spent"/);
    expect(html).toContain("Nothing left");
  });

  it("keeps a merely full plan in the list, because it has refused nothing", () => {
    const full = plan("full", "Full plan", "ClaudeCode", [
      limit({ scope: "five_hour", usedPercent: 100, status: "reached" }),
    ]);
    expect(accountPane([kevin, full])).not.toContain('data-testid="limit-excluded-list"');
  });

  it("draws no rule when there is nothing to put under it", () => {
    expect(accountPane([kevin, alex])).not.toContain('data-testid="limit-excluded-list"');
  });
});

describe("each model row", () => {
  /* Allowance is metered per plan and per window, not per model. Two models
     on one provider showing different figures would be an invented number. */
  it("gives two models on one provider the same figure", () => {
    const html = controlPane(MODELS, [kevin, alex]);
    expect(html).toContain('data-testid="model-row-opus-4-6"');
    expect(html).toContain('data-testid="model-row-sonnet-4-6"');
    expect(html.match(/37% left on your best plan, of 2/g)).toHaveLength(2);
  });

  it("says headroom and how many plans, never a runway", () => {
    const html = controlPane(MODELS, [kevin, alex]);
    expect(html).toContain("37% left on your best plan, of 2");
    expect(html).not.toMatch(/at your pace|about \d+ hours|will last/);
  });

  it("says so differently when one plan runs it", () => {
    expect(controlPane(MODELS, [kevin])).toContain(
      "37% left on your best plan, the one that runs it",
    );
  });

  /* Greying it out is how an interface says you are being withheld from,
     which this codebase has already decided against. The sentence under the
     row is more use than a row that cannot be clicked. */
  it("stays pickable when no plan can serve it", () => {
    const html = controlPane(MODELS, [refusing]);
    expect(html).toContain("No plan for another 1h 12m");
    expect(html).not.toContain("disabled");
  });

  it("says which provider is missing when none of them serves it", () => {
    expect(controlPane(MODELS, [codex])).toContain("Claude Code. Not in this selection.");
  });

  it("colours the note only when it means something", () => {
    // 63% used is fine, and a row of sage notes is three signals spent on
    // "this is fine".
    expect(controlPane(MODELS, [kevin])).not.toContain("text-sage");
    // 81% used is amber, which is the band `tone()` already uses.
    expect(controlPane(MODELS, [alex])).toContain("text-amber");
  });

  it("leaves every other setting's own note alone", () => {
    const html = controlPane(EFFORT, [kevin]);
    expect(html).toContain("Thinks longer");
    expect(html).not.toContain("best plan");
    expect(html).not.toContain('data-testid="model-menu"');
  });
});
