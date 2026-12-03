/**
 * What the composer says above the input when a plan is in trouble.
 *
 * Three states the product has had all along and did not draw, plus the one
 * it did. The first of them is the correction this work exists for: a window
 * reading 100% is a **measurement**, the server keeps answering turns, and
 * the desk used to draw it as a dead end and offer a switch that would never
 * be made.
 *
 * Rendered against a seeded cache under the keys `useSessionAccount`,
 * `useAccounts`, `useLimitPolicy` and `useAgents` store under, so what is on
 * screen is what the notice did with the answers it was handed — no network.
 */
import { describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { AccountNotice, AccountSwitcher } from "./AccountSwitcher";
import { accountsKey, sessionAccountKey } from "~/api/accounts";
import { limitPolicyKey, NO_POLICY, type LimitPolicy } from "~/api/limit-policy";
import { makePlan } from "~/ui/limits/plans.fixture";
import { getListAgentsQueryKey } from "~/api/generated/agents/agents";
import { getListHostsQueryKey } from "~/api/generated/hosts/hosts";
import type { Account, AgentView, Limit, Session, SessionAccount, Switch } from "~/api/generated/model";

const SESSION = { id: "s_01test", agent: "ClaudeCode", hostId: "h_01test", title: "A task" } as Session;

/* `switchable` and `canReportLimits` are the server's, so a fixture has to
   send them: Claude Code can report, and a plan is a target unless it is
   refusing. `plans.fixture.ts` is where that stand-in is written down. */
const account = (id: string, name: string, limits: Limit[] = []): Account =>
  makePlan(id, "ClaudeCode", limits, { name }) as Account;

const window_ = (over: Partial<Limit> & { scope: string }): Limit => ({
  status: "allowed",
  resetsAt: null,
  usedPercent: null,
  observedAt: new Date(Date.now() - 4 * 60_000).toISOString(),
  ...over,
});

/** Claude Code reporting a spent window it has **not** refused a turn on. */
const fullWindow = window_({ scope: "five_hour", status: "reached", usedPercent: 100 });
/** The provider actually saying no. This one is a stop. */
const refusing = window_({ scope: "seven_day", status: "blocked", usedPercent: 100, resetsAt: Math.round(Date.now() / 1000) + 3600 });

const claude = { kind: "ClaudeCode", label: "Claude Code", needsCredential: true, supported: true, enabled: true, credentialSet: true, signsInWithACode: false, hosts: [{ hostId: SESSION.hostId, installed: true }] } as AgentView;

function draw({
  on = account("personal", "Personal", [fullWindow]),
  all = [account("personal", "Personal", [fullWindow]), account("startup", "Startup plan")],
  policy = {},
  switches = [],
}: {
  on?: Account;
  all?: Account[];
  policy?: Partial<LimitPolicy>;
  switches?: Switch[];
} = {}) {
  const cache = new QueryClient({
    defaultOptions: { queries: { retry: false, refetchOnMount: false } },
  });
  const state: SessionAccount = { account: on, limits: on.limits, switches, chain: [] };
  cache.setQueryData(sessionAccountKey(SESSION.id), state);
  cache.setQueryData(accountsKey, all);
  cache.setQueryData(limitPolicyKey(SESSION.id), {
    ...NO_POLICY,
    selection: all.map((a) => a.id),
    ...policy,
  } satisfies LimitPolicy);
  cache.setQueryData(getListAgentsQueryKey(), [claude]);
  cache.setQueryData(getListHostsQueryKey(), []);
  return renderToStaticMarkup(
    <QueryClientProvider client={cache}>
      <AccountSwitcher session={SESSION} working={true}>
        <AccountNotice />
      </AccountSwitcher>
    </QueryClientProvider>,
  );
}

describe("a window that is full, and nothing is stopped", () => {
  /* The bug this work exists to correct. `quota.rs` halts an agent on an
     explicit provider refusal and on nothing else. */
  it("says the window is spent and that work carries on anyway", () => {
    const html = draw();
    expect(html).toContain("Personal has used its 5-hour window.");
    expect(html).toContain("Work carries on until the provider refuses.");
  });

  it("offers nothing to do about it, because there is nothing to do", () => {
    // The old notice put "Continue with <plan>" here, which is a switch the
    // server would have refused to make.
    expect(draw()).not.toContain("Continue with");
  });
});

describe("nothing left inside the selection", () => {
  const spent = [
    account("personal", "Personal", [refusing]),
    account("startup", "Startup plan", [refusing]),
  ];

  it("says the workspace is kept, which is what people are afraid of", () => {
    const html = draw({ on: spent[0], all: spent });
    expect(html).toContain("No plan left. The workspace is kept.");
  });

  it("names when each plan comes back", () => {
    const html = draw({ on: spent[0], all: spent });
    expect(html).toMatch(/Personal and Startup plan reset (at \d\d:\d\d|on \w+)\./);
  });

  /* The one thing the feature must never do. A plan outside the ticks is not
     offered even here, which is the only thing that makes silent switching
     safe for somebody running two clients through one machine. */
  it("does not reach outside the selection for a plan that would work", () => {
    const html = draw({
      on: spent[0],
      all: [...spent, account("someone-else", "Another client's plan")],
      policy: { selection: ["personal", "startup"] },
    });
    expect(html).toContain("No plan left. The workspace is kept.");
    expect(html).not.toContain("Another client&#x27;s plan");
  });
});

describe("a switcher that has turned itself off", () => {
  it("names the plan that failed, and offers one click back on", () => {
    const html = draw({
      policy: {
        switchingEnabled: false,
        stopped: { accountId: "startup", at: "2026-12-03T14:32:00Z" },
      },
    });
    expect(html).toMatch(/Automatic switching is off\. Moving to Startup plan failed at \d\d:\d\d\./);
    expect(html).toContain("Nothing moves on a limit until you turn it back on.");
    expect(html).toContain('data-testid="limit-resume"');
    expect(html).toContain("Turn it back on");
  });

  /**
   * The same self-disable from the other cause.
   *
   * `accounts.rs:1147-1156` catches *any* `Err` out of the switch path,
   * including a transient unreachable host, and no plan was at fault. The
   * clause survives the concision rule because a person only ever sees one of
   * these two readings: without it they read "a switch failed" and go and
   * audit four healthy subscriptions.
   */
  it("says no plan was tried when none was at fault", () => {
    const html = draw({
      policy: { switchingEnabled: false, stopped: { accountId: null, at: "2026-12-03T14:32:00Z" } },
    });
    expect(html).toMatch(/A switch failed at \d\d:\d\d before any plan was tried\./);
    expect(html).not.toContain("Moving to");
  });
});

describe("what a switch did", () => {
  it("says one is under way", () => {
    const html = draw({ switches: [{ toAccountId: "startup", state: "switching", afterLine: 0, createdAt: "2026-12-03T14:32:00Z" }] });
    expect(html).toContain("Account switch in progress…");
  });

  it("says where it landed", () => {
    const html = draw({ switches: [{ toAccountId: "startup", state: "continued", afterLine: 0, createdAt: "2026-12-03T14:32:00Z" }] });
    expect(html).toContain("Continued on Startup plan.");
  });
});

describe("a plan with room in it", () => {
  it("draws no notice at all", () => {
    const html = draw({
      on: account("personal", "Personal", [window_({ scope: "five_hour", usedPercent: 12 })]),
      all: [account("personal", "Personal", [window_({ scope: "five_hour", usedPercent: 12 })])],
    });
    expect(html).not.toContain('data-testid="composer-notice"');
  });
});
