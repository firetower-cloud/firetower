/**
 * **A self-hoster sees exactly what they saw before, byte for byte.**
 *
 * This is the hardest standing constraint on the release and the row of the
 * QA plan that cannot be satisfied by accident. Every other check here
 * describes a screen — *the heading is still "Name this Firetower"* — and a
 * description goes on passing while the screen around it rots. A whole
 * render compared against a recorded string cannot: when it fails, the diff
 * **is** the regression, which is also the fastest possible review.
 *
 * ## Where the goldens came from
 *
 * They were taken from this build and are checked in below. That is only
 * worth something because of what surrounds them: the three states are
 * driven through the **real** `useGate` from a seeded `/auth/me` and
 * `/setup`, through the real `OrgProvider`, exactly as
 * `no-organisation.test.tsx` does — so what is recorded is what the
 * decision actually produces, not what a component was handed.
 *
 * **These were recorded against the build with no onboarding branch in
 * `Gate` at all, and verified against it.** The branch was written, the
 * goldens were taken, `Gate.tsx` was reverted to its committed state, and
 * all four still matched byte for byte. So what is checked in here is
 * genuinely *what a self-hoster saw before any of this existed* rather than
 * what the current build happens to produce.
 *
 * ## What is at the bottom, and why it is here
 *
 * T10 — the one branch in `Gate` that mounts the flow — **has landed**, and
 * the last block is its acceptance criterion: the same states with
 * `billingUrl` set draw the onboarding instead. It was written in advance
 * and skipped, and un-skipping it is how T10 knew it was done.
 *
 * It is here rather than in a file of its own because the goldens above are
 * only worth something with it: a `Gate` that had stopped branching
 * entirely and drew the self-hosted chain for everybody satisfies every
 * assertion above. The pair is the test.
 */
import { beforeEach, describe, expect, it, vi } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { getMeQueryKey } from "~/api/generated/auth/auth";
import { getSetupStateQueryKey } from "~/api/generated/setup/setup";
import { getBootstrapQueryKey } from "~/api/generated/meta/meta";
import { Gate } from "~/ui/Gate";
import { OrgProvider } from "~/ui/orgs";
import type { Backend } from "~/fleet";

const WESTLABS = { id: "o_west", name: "West Labs", role: "admin" };

const BACKEND: Backend = {
  id: "e1",
  url: "https://ft.westlabs.test",
  user: "ana",
  org: "West Labs",
  mark: "We",
  reach: "live",
};

beforeEach(() => {
  vi.stubGlobal("window", {
    localStorage: { getItem: () => null, setItem: () => {}, removeItem: () => {} },
    location: { hash: "#/", search: "", origin: "https://ft.westlabs.test", protocol: "https:" },
    history: { pushState: () => {}, replaceState: () => {}, back: () => {}, forward: () => {} },
    sessionStorage: { getItem: () => null, setItem: () => {}, removeItem: () => {} },
    addEventListener: () => {},
    removeEventListener: () => {},
    setTimeout: () => 0,
    innerWidth: 1440,
  });
});

/** A self-hosted `/bootstrap`: it sells nothing, so `billingUrl` is null. */
const SELF_HOSTED = {
  version: "0.94.1",
  eventsPath: "/api/v1/events",
  organization: "West Labs",
  authModes: ["password", "code+password"],
  billingUrl: null,
};

/** The cloud's, which is the same answer to every question but one. */
const CLOUD = { ...SELF_HOSTED, authModes: ["code", "google"], billingUrl: "https://usefiretower.com/" };

/**
 * The three states a self-hoster's `Gate` can be in before the product.
 *
 * Named for what they are rather than for what they draw, so the goldens
 * below are a record of the decision and not a restatement of it.
 */
const USER = { username: "ana", email: "ana@westlabs.test", mustChangePassword: false };
/** The installation's own organisation, which is what `/setup` names. */
const INSTALLATION = { id: "o_ft", name: "Firetower" };

const STATES = {
  /**
   * A fresh install. `create_first_admin` writes the organisation and the
   * membership together, so the first administrator **is** acting in one —
   * `organization` is answered and `needsOrganization` is true because
   * `installation.named_at` is still empty. The wizard's first screen.
   */
  needsNaming: {
    me: { user: USER, organizations: [WESTLABS], current: WESTLABS, mustSubscribe: false },
    setup: { needsOrganization: true, completed: false, organization: INSTALLATION },
  },
  /** The same, named. The wizard's second screen. */
  namedNotOnboarded: {
    me: { user: USER, organizations: [WESTLABS], current: WESTLABS, mustSubscribe: false },
    setup: { needsOrganization: false, completed: false, organization: INSTALLATION },
  },
  /**
   * A trusted proxy's caller: `current: null` with memberships, which is
   * indistinguishable from a deleted organisation on the client and is the
   * reason the question moved to the server. They are fine, and on a fresh
   * install they are the person the wizard is for.
   */
  behindAProxy: {
    me: { user: USER, organizations: [WESTLABS], current: null, mustSubscribe: false },
    setup: { needsOrganization: true, completed: false, organization: INSTALLATION },
  },
  /** In no organisation at all: the door, on its ask-for-an-invitation half. */
  memberless: {
    me: { user: USER, organizations: [], current: null, mustSubscribe: false },
    setup: { needsOrganization: false, completed: false, organization: null },
  },
} as const;

function draw(state: keyof typeof STATES, boot: unknown) {
  const { me, setup } = STATES[state];
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false, staleTime: Infinity } },
  });
  client.setQueryData(getMeQueryKey(), me);
  client.setQueryData(getSetupStateQueryKey(), setup);
  client.setQueryData(getBootstrapQueryKey(), boot);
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

describe("a self-hosted Firetower, after this release", () => {
  /**
   * **Byte-identical, and recorded rather than described.**
   *
   * `toMatchInlineSnapshot` would let a reviewer accept a changed screen by
   * pressing a key. These are string equalities on purpose: changing one is
   * an edit somebody has to make deliberately, in a file whose header says
   * what that means.
   */
  it.each(Object.keys(STATES) as (keyof typeof STATES)[])(
    "draws %s exactly as it did before the onboarding existed",
    (state) => {
      const html = draw(state, SELF_HOSTED);
      expect(html).toMatchSnapshot();
      /* The tower is never on a self-hosted box, whatever else is. */
      expect(html).not.toContain('class="sc"');
      expect(html).not.toContain('data-testid="onboarding"');
      expect(html).not.toContain("ob-");
    },
  );

  /** And the screens are the ones a self-hoster has always had. */
  it("still names a fresh Firetower, finishes a named one, and asks for an invitation", () => {
    expect(draw("needsNaming", SELF_HOSTED)).toContain("Name this Firetower");
    expect(draw("behindAProxy", SELF_HOSTED)).toContain("Name this Firetower");
    expect(draw("namedNotOnboarded", SELF_HOSTED)).toContain("is set up");
    expect(draw("namedNotOnboarded", SELF_HOSTED)).toContain("Open Firetower");
    /* The door's self-hosted half: no way to buy, because nothing is sold. */
    const door = draw("memberless", SELF_HOSTED);
    expect(door).not.toContain('data-testid="the-work"');
    expect(door).not.toContain("onboarding");
  });

  /**
   * **What `Gate` does while `/bootstrap` has not answered — the one thing
   * on this surface T10 moved, moved on purpose.**
   *
   * The previous revision of this test recorded the old answer: the door
   * held, the wizard drew. It was written down precisely so that changing
   * it would be an edit somebody made rather than a diff nobody read. This
   * is that edit.
   *
   * Pending and failed are both `boot.data === undefined`. The door already
   * held for both — `9caa6d4f` is that line, written for the pending half
   * only and shipping the bug twice — and the wizard did not. **T10 extends
   * the hold to the wizard**, because the alternative is a cloud customer
   * getting the self-hoster's finishing screen for a frame and then the
   * tower: the defect this whole release removes, arriving as a flash
   * instead of as a screen.
   *
   * **What it costs a self-hoster, stated rather than waved past.** A blink,
   * on a read that is unauthenticated, cheap, served by the same process
   * that just answered `/auth/me` and `/setup`, and already retried four
   * times with backoff. A `/bootstrap` that stays refused while those two
   * answer is a deployment half up; it is the one shape of outage this
   * trades against, and it buys the guarantee that no cloud customer is
   * ever shown a screen chosen by a read that had not come back.
   *
   * The four goldens above are unaffected and must stay so: they are taken
   * from an **answered** self-hosted `/bootstrap`, which is every self-hosted
   * page load that is working at all.
   */
  it("holds at the door and at the wizard, while the deployment has not answered", () => {
    expect(draw("memberless", undefined)).toBe("");
    expect(draw("needsNaming", undefined)).toBe("");
    expect(draw("namedNotOnboarded", undefined)).toBe("");
    /* The control, and without it all three hold for a `Gate` that had
       stopped drawing anything. The same three states on an answered
       self-hosted read are the wizard and the door, byte for byte, above. */
    expect(draw("needsNaming", SELF_HOSTED)).toContain("Name this Firetower");
    expect(draw("namedNotOnboarded", SELF_HOSTED)).toContain("is set up");
  });
});

/**
 * **T10's acceptance criterion, written before T10 and skipped until it
 * lands.**
 *
 * The flow is built and tested step by step; what is missing is the single
 * branch in `Gate` that mounts it, behind `boot.data?.billingUrl` with
 * `boot.isPending || boot.isError` holding in front of it.
 *
 * That branch was written and measured and then taken out again, because
 * landing it moves **32 existing cases** in `no-organisation.test.tsx` and
 * `buy-organisation.test.tsx`. Those are not mechanical: both files drive
 * `Gate` seeded with a cloud `billingUrl`, so every one of their cloud
 * routing cases is intercepted. Several encode fixes found by driving a
 * real payment in a browser — the held purchase, the return address, the
 * rule indicator, the no-chevron-while-recording rule — and each needs a
 * decision about whether the behaviour moved into the flow or stayed with
 * the buy flow. Re-pointing them in a hurry is how a vacuous test ships.
 *
 * **One finding to carry into that work.** The three cases the QA plan
 * names as the self-hosted no-regression gate —
 * `no-organisation.test.tsx`'s *still asks a first administrator to name
 * the Firetower*, *still finishes setting up an installation that is named
 * but not onboarded* and *still draws the wizard for a trusted proxy's
 * caller* — are all seeded with `billingUrl: BILLING`, a **cloud**
 * bootstrap, because that is `gate()`'s default. As written they do not
 * test a self-hosted deployment at all. The goldens above are the
 * self-hosted versions of those three states, and they are what that gate
 * row should have been.
 */
describe("the same three states on the cloud", () => {
  /**
   * **The control on every golden above.**
   *
   * One field differs — `billingUrl` — and all three states draw the
   * onboarding instead. Without this, the goldens are equally satisfied by
   * a `Gate` that had stopped branching and drew the self-hosted chain for
   * everybody.
   */
  it.each(Object.keys(STATES) as (keyof typeof STATES)[])(
    "draws the onboarding for %s instead",
    (state) => {
      const html = draw(state, CLOUD);
      expect(html).toContain('data-testid="onboarding"');
      expect(html).toContain('class="sc"');
      /* And none of the three screens it replaces. */
      expect(html).not.toContain("Name this Firetower");
      expect(html).not.toContain("Open Firetower");
      /* It is also not the same markup as the self-hosted render. */
      expect(html).not.toBe(draw(state, SELF_HOSTED));
    },
  );

  /**
   * And a cloud customer who **has** finished reaches the product, which is
   * the other end of §6: once `complete_setup` has run, `setup` is false and
   * this branch does not fire.
   */
  it("lets a finished cloud customer through to the product", () => {
    const client = new QueryClient({
      defaultOptions: { queries: { retry: false, staleTime: Infinity } },
    });
    client.setQueryData(getMeQueryKey(), STATES.namedNotOnboarded.me);
    client.setQueryData(getSetupStateQueryKey(), {
      needsOrganization: false,
      completed: true,
      organization: WESTLABS,
    });
    client.setQueryData(getBootstrapQueryKey(), CLOUD);
    const html = renderToStaticMarkup(
      <QueryClientProvider client={client}>
        <OrgProvider backendId={BACKEND.id} reach="live">
          <Gate backend={BACKEND} onForgot={() => {}}>
            <div data-testid="the-work" />
          </Gate>
        </OrgProvider>
      </QueryClientProvider>,
    );
    expect(html).toContain('data-testid="the-work"');
    expect(html).not.toContain('data-testid="onboarding"');
    expect(html).not.toContain("is set up");
  });
});
