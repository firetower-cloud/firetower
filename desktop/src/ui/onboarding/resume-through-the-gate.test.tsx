/**
 * @vitest-environment jsdom
 *
 * **The gate hands the flow which order it is on.**
 *
 * `resume.test.ts` is the decision as a table, and `resume-cold.test.tsx`
 * drives the real `Flow` into it — but it hands `ownMachine` in as a prop,
 * so everything between `GET /api/v1/setup` and that prop is uncovered.
 * Deleting `ownMachine={ownMachine}` from `Gate.tsx` leaves 198 files and
 * 3,660 tests green and restores the defect whole: `Flow`'s own default is
 * `false`, which is the rented order, which is the wrong step for exactly
 * the person this fix is for.
 *
 * So this starts one layer out. The real `useGate` reads a seeded `/auth/me`
 * and `/setup` through the real `OrgProvider`, the real `Gate` decides which
 * screen that is, and the assertion is the step the flow opens on.
 * `self-hosted-gate.test.tsx` stands the same stack up for the same reason
 * and says more about why nothing here is hand-written.
 *
 * ## The state, which is one person at one moment
 *
 * Somebody who chose a computer of their own, paid, came back, and reloaded
 * the page they landed on.
 *
 * * **On `/organisation/paid`**, the provider's return address — which is
 *   both what `Gate` branches on and what `returnedFromTheProvider` reads.
 * * **With nothing in `sessionStorage`.** `recordAndRent` clears the held
 *   purchase the moment the subscription is recorded, and that must stay,
 *   because a stale one is how somebody gets charged twice. So the reload
 *   has no browser-side copy of *which machine* and the organisation is the
 *   only thing left that knows.
 * * **In an organisation with nothing outstanding on it**, which is what
 *   `useGate` reads as `paid` and what says they are past `pay`.
 *
 * jsdom, because `returnedFromTheProvider` and `heldReturn` read `window`
 * and `typeof window === "undefined"` answers `false` to the first of them —
 * which resumes nobody and passes both halves of the table below.
 */
import { beforeEach, describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { getMeQueryKey } from "~/api/generated/auth/auth";
import { getSetupStateQueryKey } from "~/api/generated/setup/setup";
import { getBootstrapQueryKey } from "~/api/generated/meta/meta";
import { getListShapesQueryKey } from "~/api/generated/machines/machines";
import { getListAgentsQueryKey } from "~/api/generated/agents/agents";
import { getListHostsQueryKey } from "~/api/generated/hosts/hosts";
import { Gate } from "~/ui/Gate";
import { OrgProvider } from "~/ui/orgs";
import { HELD } from "~/ui/purchase";
import * as copy from "~/ui/onboarding/onboarding-copy";
import type { Backend } from "~/fleet";

const ACME = { id: "o_acme", name: "Kevin's Firetower", role: "admin" };

const BACKEND: Backend = {
  id: "s_acme",
  url: "https://ft.acme.test",
  user: "kevin",
  org: "Kevin's Firetower",
  mark: "Ke",
  reach: "live",
};

/** A cloud `/bootstrap`: it sells organisations, so `billingUrl` is set. */
const CLOUD = {
  version: "0.97.4",
  eventsPath: "/api/v1/events",
  organization: "Kevin's Firetower",
  authModes: ["code", "google"],
  billingUrl: "https://usefiretower.com/",
};

/**
 * The account, in one organisation, with nothing outstanding on it.
 *
 * `mustSubscribe: false` is what makes `useGate` answer `paid` rather than
 * `unpaid` — the half of the resume that says they are past `pay`. The other
 * half is `/setup`'s `ownMachine`, which is the one value these two cases
 * differ by.
 */
const ME = {
  user: { username: "kevin", email: "kevin@acme.com", mustChangePassword: false },
  organizations: [ACME],
  current: ACME,
  mustSubscribe: false,
};

/**
 * The first render of `Gate`, for somebody reloading the return address.
 *
 * Everything is seeded as a server answer and nothing is passed to `Flow` by
 * hand: the path from `/setup`'s `ownMachine` through `useGate` and `Gate`
 * to the step on screen is the thing under test, so any link in it that this
 * fixture supplied would be a link the test cannot check.
 */
function reload(ownMachine: boolean) {
  window.location.hash = "#/organisation/paid";
  /* Cleared rather than never written, because that is the state
     `recordAndRent` leaves behind — and the whole of why the organisation
     has to be asked. */
  window.sessionStorage.removeItem(HELD);

  const client = new QueryClient({
    defaultOptions: { queries: { retry: false, staleTime: Infinity, enabled: false } },
  });
  client.setQueryData(getMeQueryKey(), ME);
  client.setQueryData(getSetupStateQueryKey(), {
    needsOrganization: false,
    completed: false,
    organization: ACME,
    ownMachine,
  });
  client.setQueryData(getBootstrapQueryKey(), CLOUD);
  /* The flow's own reads, so the screen it draws is the step rather than a
     catalogue still loading. */
  client.setQueryData(getListShapesQueryKey(), []);
  client.setQueryData(getListAgentsQueryKey(), []);
  client.setQueryData(getListHostsQueryKey(), []);

  return renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <OrgProvider backendId={BACKEND.id} reach="live">
        <Gate backend={BACKEND} onForgot={() => {}}>
          <div data-testid="the-work" />
        </Gate>
      </OrgProvider>
    </QueryClientProvider>,
  );
}

beforeEach(() => {
  window.sessionStorage.clear();
});

describe("reloading the provider's return address, from the gate down", () => {
  /**
   * **The defect, through every layer that carries the answer.** The step
   * that connects a computer of your own sits between `pay` and `agent`, and
   * a reload walked straight past it onto `agent` — which then waits for the
   * machine that step would have connected.
   */
  it("comes back to the machine step for somebody who chose their own computer", () => {
    const html = reload(true);
    expect(html).toContain(copy.MACHINE_HEADING);
    expect(html).not.toContain(copy.AGENT_HEADING);
  });

  /**
   * And the other branch from the same seeded state, which is what makes the
   * one above a reading rather than a constant: a `Gate` that passed `true`
   * to everybody satisfies the first case and fails this one.
   */
  it("comes back to the agent step for somebody who rented one", () => {
    const html = reload(false);
    expect(html).toContain(copy.AGENT_HEADING);
    expect(html).not.toContain(copy.MACHINE_HEADING);
  });

  /**
   * **The order, not just the step.** `own` is what `orderFor` reads, so a
   * value that reached the step and not the answers would draw a five-step
   * flow's third screen under a four-step counter — and send the step after
   * it back to `agent` a second time.
   */
  it("carries which of the two orders the flow is on", () => {
    expect(reload(true)).toContain(">3 of 5<");
    expect(reload(false)).toContain(">3 of 4<");
  });

  /**
   * **The control.** Both cases above are the onboarding rather than the
   * product, so a `Gate` that had stopped branching — and drew the work, or
   * the wizard, for everybody — cannot satisfy them by drawing one screen
   * that happens to contain neither heading.
   */
  it("is the flow that is on screen, not the product behind it", () => {
    for (const html of [reload(true), reload(false)]) {
      expect(html).toContain('data-testid="onboarding"');
      expect(html).not.toContain('data-testid="the-work"');
      expect(html).not.toContain("Open Firetower");
    }
  });
});
