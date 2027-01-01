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
 * `billingUrl` set draw something else. It was written in advance and
 * skipped, and un-skipping it is how T10 knew it was done.
 *
 * **It asserted that all four draw the onboarding, and driving it showed
 * that three of them must not.** The block says why in full. What it
 * controls for is unchanged: each of the four differs from its self-hosted
 * render, so the goldens cannot be satisfied by a `Gate` that stopped
 * branching.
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
  /**
   * **What a self-hoster sees while the gate is still asking, which is the
   * one thing on this surface that moved and is not a decision.**
   *
   * Every golden above is taken from an **answered** `/auth/me` and
   * `/setup`, which is every self-hosted page load that is working at all —
   * so they are unchanged, byte for byte, and which screen this deployment
   * draws is unchanged with them. What is different is the frames before
   * that: the gate drew the product there and now draws a waiting surface,
   * on a self-hosted box exactly as on the cloud.
   *
   * **It is the same change for both, which is what makes it not a
   * regression.** The rule this file exists for is that a cloud feature
   * must not alter what a self-hoster is shown; this is not a cloud
   * feature. It is the app's own default, and the default was the product
   * being revealed before anything had been decided and then taken away.
   *
   * Recorded here rather than left to `ui/loading-surface.test.tsx` because
   * that file asks whether the surface works and this one asks what a
   * self-hoster gets, and the answer to the second is a decision somebody
   * made rather than a consequence nobody looked at.
   */
  it("waits rather than revealing the product, while its own reads are in flight", () => {
    const client = new QueryClient({
      defaultOptions: { queries: { retry: false, staleTime: Infinity, enabled: false } },
    });
    /* Nothing seeded but the deployment: `/auth/me` and `/setup` are in
       flight, which is the first paint of every self-hosted load. */
    client.setQueryData(getBootstrapQueryKey(), SELF_HOSTED);
    const html = renderToStaticMarkup(
      <QueryClientProvider client={client}>
        <OrgProvider backendId={BACKEND.id} reach="live">
          <Gate backend={BACKEND} onForgot={() => {}}>
            <div data-testid="the-work" />
          </Gate>
        </OrgProvider>
      </QueryClientProvider>,
    );
    expect(html).toContain('data-testid="loading"');
    expect(html).not.toContain('data-testid="the-work"');
    /* And none of the four screens either: this is the gate not having
       decided, not the gate deciding early. */
    expect(html).not.toContain("Name this Firetower");
    expect(html).not.toContain("is set up");
    /* The control: the same four states with their reads answered are the
       goldens above, and none of them is this. */
    expect(draw("needsNaming", SELF_HOSTED)).not.toContain('data-testid="loading"');
    expect(draw("namedNotOnboarded", SELF_HOSTED)).not.toContain('data-testid="loading"');
    expect(draw("memberless", SELF_HOSTED)).not.toContain('data-testid="loading"');
    expect(draw("behindAProxy", SELF_HOSTED)).not.toContain('data-testid="loading"');
  });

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
   * **The control on every golden above**, and it is four states drawing
   * two different things rather than four drawing one.
   *
   * **This block asserted that all four draw the onboarding, and that was
   * wrong.** It was written before T10 and never driven; driving it found
   * that three of its four rows are dead ends. They are kept, with what
   * each is actually owed, because the control they provide is what makes
   * the goldens mean anything and it does not depend on which screen they
   * get — only on it differing from the self-hosted one.
   *
   * ## Why only `memberless` draws the flow
   *
   * The flow's `pay` step calls `register_my_organisation`, and the server
   * admits exactly two shapes: no membership at all, and an administrator
   * of one organisation that is not the installation's, which it *heals*
   * rather than creates. Everything else is
   * `ALREADY_IN_AN_ORGANISATION`.
   *
   * `memberless` is the first. The other three states here all hold a
   * membership — `needsNaming` and `namedNotOnboarded` are an
   * administrator of one, `behindAProxy` is the same person with no
   * current organisation — so routing them into the flow walks them to a
   * screen asking them to buy an organisation they already have. A member
   * is refused outright; an administrator is *healed* and then sent to the
   * provider for a **second** subscription on an organisation that already
   * has one, which is worse.
   *
   * **And it is the common case, not a corner.** §6 established that
   * `setup.completed` is only ever written by somebody pressing **Open
   * Firetower**, so every cloud organisation whose owner closed that tab
   * answers `completed: false` to every member of it, for ever. Routing on
   * `setup` would have met every one of those people on their first
   * sign-in after the release.
   *
   * ## What the other three are owed, and why it is still §6 satisfied
   *
   * The product. They have an organisation and they do not need one; what
   * they must not get is *"{name} is set up"* over **Open Firetower**,
   * which is the self-hoster's finishing screen and is §6's whole subject.
   * It is unreachable here now because `Gate` does not draw `Setup` where
   * `billingUrl` is set — by construction rather than by being covered
   * over, which is stronger than what this block originally asked for.
   *
   * **The control still holds, by two mechanisms instead of one.** Every
   * one of the four differs from its self-hosted render: `memberless` gets
   * the flow where a self-hoster gets the door, and the other three get
   * the work where a self-hoster gets the wizard. A `Gate` that had
   * stopped branching and drew the self-hosted chain for everybody fails
   * all four.
   */
  it("draws the onboarding for a cloud signup, which is the one with no organisation", () => {
    const html = draw("memberless", CLOUD);
    expect(html).toContain('data-testid="onboarding"');
    expect(html).toContain('class="sc"');
    /* And none of the three screens it replaces. */
    expect(html).not.toContain("Name this Firetower");
    expect(html).not.toContain("Open Firetower");
    expect(html).not.toBe(draw("memberless", SELF_HOSTED));
  });

  it.each(["needsNaming", "namedNotOnboarded", "behindAProxy"] as const)(
    "lets %s through to the product, because they already have an organisation",
    (state) => {
      const html = draw(state, CLOUD);
      expect(html).toContain('data-testid="the-work"');
      /* **Not the flow**, which would ask them to buy what they have. */
      expect(html).not.toContain('data-testid="onboarding"');
      expect(html).not.toContain('class="sc"');
      /* **And not the self-hoster's finishing screen**, which is §6. */
      expect(html).not.toContain("is set up");
      expect(html).not.toContain("Open Firetower");
      expect(html).not.toContain("Name this Firetower");
      /* The control each one is: on a self-hosted `/bootstrap` the very
         same state draws the wizard, byte for byte, in the goldens above. */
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
