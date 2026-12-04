/**
 * The profile form asked the same question twice, and now asks it nowhere.
 *
 * `on_usage_limit` and `on_child_limit` sat one above the other on this form.
 * They are **one event** — an agent runs out of allowance — configured from
 * both ends, because every agent is both a child and a lead. They could be
 * set to contradict each other and nothing resolved it: *let the lead pick
 * another subscription* over *ask me first* says **move me without asking**
 * and **I will not move anyone without asking** at once. Chain three agents
 * on that profile and one limit walks up the tree asking a human at every
 * level.
 *
 * `docs/delegation.md` is the principled argument against the pair. This is
 * the observable one, and this test is what stops either field coming back:
 * the workspace an agent runs in governs everything under it, children
 * included, and the form says so and offers nothing.
 */
import { describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { ProfileForm } from "./ProfileForm";
import { getListRolesQueryKey } from "~/api/generated/roles/roles";
import { getListAgentsQueryKey } from "~/api/generated/agents/agents";
import { getListHostsQueryKey } from "~/api/generated/hosts/hosts";
import { accountsKey } from "~/api/accounts";
import type { NewRole, Role } from "~/api/generated/model";

const DRAFT = {
  name: "Reviewer",
  does: "reads a branch and reports problems",
  placement: "lead",
  agent: null,
  machine: null,
  account: null,
  settings: {},
  instructions: "",
  canDelegate: false,
  delegateScope: [],
  skillScope: [],
  includeAlwaysOn: true,
  includeRepoDefaults: true,
  directory: null,
} as NewRole;

const ROLE = {
  id: "role_reviewer",
  path: "u/kevin/reviewer",
  key: null,
  ...DRAFT,
  mayWrite: true,
  mayShare: true,
  isDefault: false,
  createdAt: "2026-11-01T00:00:00Z",
  updatedAt: "2026-12-01T00:00:00Z",
} as unknown as Role;

function draw() {
  const cache = new QueryClient({
    defaultOptions: { queries: { retry: false, refetchOnMount: false } },
  });
  cache.setQueryData(getListRolesQueryKey(), [ROLE]);
  cache.setQueryData(getListAgentsQueryKey(), []);
  cache.setQueryData(getListHostsQueryKey(), []);
  cache.setQueryData(accountsKey, []);
  return renderToStaticMarkup(
    <QueryClientProvider client={cache}>
      <ProfileForm
        draft={DRAFT}
        setDraft={() => {}}
        role={ROLE}
        state={{ id: ROLE.id, path: ROLE.placement }}
        isDefault={false}
        defaulting={false}
        onToggleDefault={() => {}}
      />
    </QueryClientProvider>,
  );
}

describe("the profile form", () => {
  /* Both halves of the question, by the words that asked them. The team
     drawer renders this same component, so they are gone from there too —
     which is the point of there being one form rather than two. */
  it("asks nothing about what happens when an agent runs out", () => {
    const html = draw();
    expect(html).not.toContain("If it reaches usage limit");
    expect(html).not.toContain("When a child reaches usage limit");
    expect(html).not.toContain("Wait for human action");
    expect(html).not.toContain("Let the lead pick another subscription");
    expect(html).not.toContain("Re-route it");
    expect(html).not.toContain("Ask me first");
  });

  it("says where the setting lives instead, and offers no control", () => {
    const html = draw();
    expect(html).toContain('data-testid="setting-row-profile"');
    expect(html).toContain("On limit");
    expect(html).toContain("Set on the workspace the agent runs in");
  });

  /* A profile is not under any one workspace — it runs in whichever one
     spawns it — so the row names no workspace and shows no value. Guessing
     at one would be the quiet outranking this change exists to remove. */
  it("neither names a workspace nor claims a value it cannot know", () => {
    const html = draw();
    const row = html.slice(html.indexOf('data-testid="setting-row-profile"'));
    expect(row.slice(0, 400)).not.toContain("from ");
    expect(row.slice(0, 400)).not.toContain("Smart, across");
  });
});
