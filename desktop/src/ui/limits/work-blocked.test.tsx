/**
 * With nothing ticked, work cannot start — **and the composer is where that
 * has to bite.**
 *
 * The sheet said so from the beginning. The composer did not: the textarea
 * stayed enabled, the placeholder stayed ordinary and send stayed live, so
 * the interface announced a constraint it did not keep. That is worse than
 * saying nothing, because it tells somebody they are safe when they are not.
 * Found by QA on the running stack; nothing here could see it, because the
 * selection was never consulted at all.
 */
import { describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { Composer } from "~/ui/Composer";
import { accountsKey, sessionAccountKey } from "~/api/accounts";
import { limitPolicyKey, NO_POLICY, type LimitPolicy } from "~/api/limit-policy";
import { getListAgentsQueryKey } from "~/api/generated/agents/agents";
import { getListHostsQueryKey } from "~/api/generated/hosts/hosts";
import { makePlan, makeLimit } from "./plans.fixture";
import type { Conversation } from "~/api/conversation";
import type { Session, SessionAccount } from "~/api/generated/model";

const NOW = Date.now();
const limit = makeLimit(NOW);
const SESSION = {
  id: "s_1",
  workspaceId: "s_1",
  agent: "ClaudeCode",
  hostId: "h_1",
  title: "A task",
} as Session;

const kevin = makePlan("kevin", "ClaudeCode", [limit({ scope: "five_hour", usedPercent: 40 })], {
  name: "Startup plan (Kevin)",
});

const CONVERSATION = {
  items: [],
  lastLine: 0,
  firstLine: 0,
  hasMore: false,
  plan: [],
  tasks: [],
} as unknown as Conversation;

/** `selection` is the whole of what this is about. `undefined` = not read yet. */
function draw(selection: string[] | undefined) {
  const cache = new QueryClient({
    defaultOptions: { queries: { retry: false, refetchOnMount: false } },
  });
  const state: SessionAccount = { account: kevin, limits: kevin.limits, switches: [], chain: [] };
  cache.setQueryData(sessionAccountKey(SESSION.id), state);
  cache.setQueryData(accountsKey, [kevin]);
  if (selection) {
    cache.setQueryData(limitPolicyKey(SESSION.id), {
      ...NO_POLICY,
      selection,
    } satisfies LimitPolicy);
  }
  cache.setQueryData(getListAgentsQueryKey(), []);
  cache.setQueryData(getListHostsQueryKey(), []);
  return renderToStaticMarkup(
    <QueryClientProvider client={cache}>
      <Composer
        session={SESSION}
        conversation={CONVERSATION}
        onEcho={() => {}}
        onRemember={() => {}}
        onStopping={() => {}}
        disabled={false}
        asking={false}
      />
    </QueryClientProvider>,
  );
}

/** The textarea's own `disabled`, not a button's. */
const inputRefuses = (html: string) => /<textarea[^>]*disabled/.test(html);

describe("with nothing ticked", () => {
  it("will not take a message", () => {
    expect(inputRefuses(draw([]))).toBe(true);
  });

  it("says why, where somebody is about to try", () => {
    expect(draw([])).toContain("Work cannot start until a plan is ticked.");
  });

  it("does not offer to send", () => {
    // Send is disabled on an empty box anyway, so the honest check is that
    // the reason on it is the selection rather than the empty box.
    expect(draw([])).toContain('title="Work cannot start until a plan is ticked."');
  });
});

describe("with a plan ticked", () => {
  it("takes a message as it always did", () => {
    const html = draw(["kevin"]);
    expect(inputRefuses(html)).toBe(false);
    expect(html).toContain("Say something to the agent");
    expect(html).not.toContain("Work cannot start");
  });
});

/* An unanswered query is not an empty selection. A composer that locked
   itself while the read was in flight would lock itself on every reload. */
describe("before the policy has been read", () => {
  it("refuses nothing", () => {
    const html = draw(undefined);
    expect(inputRefuses(html)).toBe(false);
    expect(html).not.toContain("Work cannot start");
  });
});
