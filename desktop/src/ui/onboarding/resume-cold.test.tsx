/**
 * @vitest-environment jsdom
 *
 * **A cold resume, through the flow itself.**
 *
 * `resume.test.ts` beside this is the decision as a table, and a table is
 * what catches one row of it being wrong. What a table cannot catch is the
 * flow not asking: deleting `ownMachine` from `Flow`'s call to `openingAt`
 * leaves every row of it green and puts the defect straight back. That is not
 * hypothetical here — `answers.ts` records the mutation that found the same
 * hole in `carried`, where dropping the whole `carry` argument from the
 * hand-off left the entire suite passing.
 *
 * So this mounts the real `Flow`, from the state somebody who reloads is
 * actually in, and asks which step is on screen.
 *
 * ## What "cold" means, and why each half of it matters
 *
 * * **On the provider's return address.** `#/organisation/paid` is what
 *   `returnedFromTheProvider` reads, and without it nobody is resumed at all.
 * * **With no held purchase.** `recordAndRent` clears the blob the moment the
 *   subscription is recorded — which must stay, because a stale held purchase
 *   is how somebody gets charged twice — so the second visit to this address
 *   has an empty `sessionStorage`. That is the whole defect: the browser's
 *   copy of *which machine* was in the blob, and the blob is gone.
 * * **With the organisation paid for**, which is what says they are past
 *   `pay` rather than somebody who typed the address.
 *
 * jsdom, because `returnedFromTheProvider` and `heldReturn` read `window`,
 * and a `typeof window === "undefined"` answers `false` to the first of them
 * — which would resume nobody and pass both halves of the table below.
 * `renderToStaticMarkup`, as the rest of `ui/` does, because the thing under
 * test is the *first* render: `Flow` decides the step in a ref before React
 * draws anything, deliberately, so that a payment being recorded is never
 * behind the wrong screen for a tick.
 */
import { beforeEach, describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { Flow } from "~/ui/onboarding/Flow";
import { getListShapesQueryKey } from "~/api/generated/machines/machines";
import { getListAgentsQueryKey } from "~/api/generated/agents/agents";
import { getListHostsQueryKey } from "~/api/generated/hosts/hosts";
import { HELD } from "~/ui/purchase";
import * as copy from "~/ui/onboarding/onboarding-copy";

const PAID = { orgId: "o_acme", name: "Kevin's Firetower" };

function cache() {
  const c = new QueryClient({
    defaultOptions: { queries: { retry: false, refetchOnMount: false, enabled: false } },
  });
  c.setQueryData(getListShapesQueryKey(), []);
  c.setQueryData(getListAgentsQueryKey(), []);
  c.setQueryData(getListHostsQueryKey(), []);
  return c;
}

/** The first render of a flow reopened on the provider's return address. */
function resume(ownMachine: boolean) {
  window.location.hash = "#/organisation/paid";
  /* The blob is gone, which is what makes this a reload rather than the
     arrival. Cleared rather than never written, because that is the state
     `recordAndRent` leaves behind. */
  window.sessionStorage.removeItem(HELD);
  return renderToStaticMarkup(
    <QueryClientProvider client={cache()}>
      <Flow
        email="kevin@acme.com"
        paid={PAID}
        ownMachine={ownMachine}
        onSignOut={() => {}}
        onLanded={() => {}}
      />
    </QueryClientProvider>,
  );
}

beforeEach(() => {
  window.sessionStorage.clear();
});

describe("reloading the return address, with nothing left in the browser", () => {
  /**
   * **The defect.** The step that connects a computer of your own sits
   * between `pay` and `agent`, and a reload walked straight past it — onto
   * `agent`, which then waits for the machine that step would have
   * connected.
   */
  it("comes back to the machine step for somebody who chose their own computer", () => {
    const html = resume(true);
    expect(html).toContain(copy.MACHINE_HEADING);
    expect(html).not.toContain(copy.AGENT_HEADING);
  });

  /** And the other branch, from the same cold state. */
  it("comes back to the agent step for somebody who rented one", () => {
    const html = resume(false);
    expect(html).toContain(copy.AGENT_HEADING);
    expect(html).not.toContain(copy.MACHINE_HEADING);
  });

  /**
   * **The counter, which is the order rather than the step.**
   *
   * *3 of 5* against *3 of 4*: `own` is what `orderFor` reads, so a fix that
   * moved the step and left `own` false would draw a five-step flow's third
   * screen under a four-step flow's counter — and send the step after it
   * back to `agent` a second time.
   */
  it("knows which of the two orders it is on, not just which step", () => {
    expect(resume(true)).toContain(">3 of 5<");
    expect(resume(false)).toContain(">3 of 4<");
  });
});
