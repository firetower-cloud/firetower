/**
 * Which policy a session reads — **its workspace's, never its own.**
 *
 * A session id and a workspace id are the same string for a workspace's own
 * agent, because a workspace takes its first session's id. Every test written
 * before this one used such a session, which is why passing `session.id`
 * where a workspace id was wanted passed 2281 of them: the bug is invisible
 * to any fixture where the two are equal.
 *
 * They differ for a child started into its lead's workspace, and that is
 * precisely the case the feature exists for — a delegated agent running out
 * of allowance. So the fixtures here are a lead, a child sharing its
 * workspace, and a child with one of its own, and what is asserted is that
 * each reads the row the server would hand it (`Limits::of_session`).
 */
import { describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { AccountNotice, AccountSwitcher } from "~/ui/AccountSwitcher";
import { accountsKey, sessionAccountKey } from "~/api/accounts";
import {
  limitPolicyKey,
  NO_POLICY,
  ownsItsWorkspace,
  workspaceOf,
  type LimitPolicy,
} from "~/api/limit-policy";
import { getListAgentsQueryKey } from "~/api/generated/agents/agents";
import { getListHostsQueryKey } from "~/api/generated/hosts/hosts";
import type { Account, AgentView, Limit, Session, SessionAccount } from "~/api/generated/model";

/** The lead. A workspace takes its first session's id, so the two match. */
const LEAD = {
  id: "s_lead",
  workspaceId: "s_lead",
  agent: "ClaudeCode",
  hostId: "h_1",
  title: "acme/web",
} as Session;

/** A child started into its lead's workspace. The ids differ. */
const SHARING = {
  id: "s_child",
  workspaceId: "s_lead",
  agent: "ClaudeCode",
  hostId: "h_1",
  title: "Reviewer",
} as Session;

/** A child started into a workspace of its own. It owns its policy. */
const OWN = {
  id: "s_other",
  workspaceId: "s_other",
  agent: "ClaudeCode",
  hostId: "h_1",
  title: "Reviewer",
} as Session;

describe("which workspace a session reads", () => {
  it("is the session itself for a workspace's own agent", () => {
    expect(workspaceOf(LEAD)).toBe("s_lead");
    expect(ownsItsWorkspace(LEAD)).toBe(true);
  });

  /* The bug. `session.id` here is `s_child`, which is not a workspace at all
     — the request would 404 or read a policy nobody set. */
  it("is the lead's workspace for a child started into it", () => {
    expect(workspaceOf(SHARING)).toBe("s_lead");
    expect(workspaceOf(SHARING)).not.toBe(SHARING.id);
    expect(ownsItsWorkspace(SHARING)).toBe(false);
  });

  it("is its own for a child started into a workspace of its own", () => {
    expect(workspaceOf(OWN)).toBe("s_other");
    expect(ownsItsWorkspace(OWN)).toBe(true);
  });

  /**
   * `sessions.workspace_id` is `not null` in the database — the workspaces
   * migration backfilled it to `id` and then constrained it — so this is for
   * a payload a version behind, and it falls back to what that migration
   * wrote rather than to nothing.
   */
  it("falls back to the session's own id when the payload omits it", () => {
    expect(workspaceOf({ id: "s_old" })).toBe("s_old");
    expect(workspaceOf({ id: "s_old", workspaceId: null })).toBe("s_old");
  });
});

/* ── and what that means on screen ─────────────────────────────────────── */

const account = (id: string, name: string, limits: Limit[] = []): Account =>
  ({
    id,
    name,
    kind: "ClaudeCode",
    mode: "Subscription",
    enabled: true,
    state: "connected",
    credentialSet: true,
    isDefault: false,
    revision: 1,
    limits,
    canReportLimits: true,
    switchable: true,
  }) as Account;

const claude = {
  kind: "ClaudeCode",
  label: "Claude Code",
  needsCredential: true,
  supported: true,
  enabled: true,
  credentialSet: true,
  signsInWithACode: false,
  hosts: [{ hostId: "h_1", installed: true }],
} as AgentView;

/**
 * The notice, for one session, against a cache that holds the **lead's**
 * workspace policy and nothing under the child's own id.
 *
 * That is the real shape of the data: there is one row, keyed by workspace.
 * A reader that asks under the child's session id finds nothing and draws
 * the default, which is how this failed silently rather than loudly.
 */
function draw(session: Session, policy: Partial<LimitPolicy>) {
  const cache = new QueryClient({
    defaultOptions: { queries: { retry: false, refetchOnMount: false } },
  });
  const plans = [account("spent", "Spent plan", [
    {
      scope: "five_hour",
      status: "blocked",
      usedPercent: 100,
      resetsAt: Math.round(Date.now() / 1000) + 3600,
      observedAt: new Date().toISOString(),
    } as Limit,
  ])];
  const state: SessionAccount = { account: plans[0], limits: plans[0].limits, switches: [], chain: [] };
  cache.setQueryData(sessionAccountKey(session.id), state);
  cache.setQueryData(accountsKey, plans);
  /* Keyed by **workspace**, which is the only place the server keeps it. */
  cache.setQueryData(limitPolicyKey("s_lead"), {
    ...NO_POLICY,
    selection: ["spent"],
    ...policy,
  } satisfies LimitPolicy);
  cache.setQueryData(getListAgentsQueryKey(), [claude]);
  cache.setQueryData(getListHostsQueryKey(), []);
  return renderToStaticMarkup(
    <QueryClientProvider client={cache}>
      <AccountSwitcher session={session} working={false}>
        <AccountNotice />
      </AccountSwitcher>
    </QueryClientProvider>,
  );
}

describe("a child sharing its lead's workspace", () => {
  /* The case the whole feature is for. Before the fix this drew nothing,
     because the policy was looked up under the child's session id. */
  it("reads its lead's workspace policy", () => {
    expect(draw(SHARING, { switchingEnabled: false, stopped: { accountId: null, at: "2026-12-03T14:32:00Z" } }))
      .toContain("Automatic switching is off.");
  });

  it("sees the selection its lead's workspace set, not an empty one", () => {
    // Every plan in the selection is refusing, which is only knowable if the
    // selection was read at all.
    expect(draw(SHARING, {})).toContain("No plan left. The workspace is kept.");
  });

  it("reads the same answer its lead does", () => {
    const asLead = draw(LEAD, { switchingEnabled: false, stopped: { accountId: null, at: "2026-12-03T14:32:00Z" } });
    const asChild = draw(SHARING, { switchingEnabled: false, stopped: { accountId: null, at: "2026-12-03T14:32:00Z" } });
    expect(asChild).toContain("Automatic switching is off.");
    expect(asLead).toContain("Automatic switching is off.");
  });

  /* The control: a child in a workspace of its own must *not* pick up the
     lead's row. Nothing is cached under `s_other`, so it draws the default
     and says nothing about switching being off. */
  it("does not read a workspace it is not in", () => {
    expect(draw(OWN, { switchingEnabled: false, stopped: { accountId: null, at: "2026-12-03T14:32:00Z" } }))
      .not.toContain("Automatic switching is off.");
  });
});
