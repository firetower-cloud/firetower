/**
 * Buying an organisation: the four steps and the hand-off.
 *
 * `renderToStaticMarkup` with a seeded cache, as the rest of `ui/` does —
 * there is no DOM in this suite, so what these assert is **what is drawn in
 * a state** rather than what a press does. The press paths are asserted off
 * the source where they cannot be driven, which is the arrangement
 * `no-organisation.test.tsx` already uses and for the same reason.
 *
 * ## What is written against what
 *
 * The expensive failures here are a screen that charges somebody without
 * saying so, and a screen that tells somebody who has already paid that they
 * are in no organisation. So the two most laboured assertions are the money
 * line on the card step and the routing of the return, and both are written
 * against the mutation that would otherwise pass them.
 */
import { describe, expect, it, vi } from "vitest";
import { readFileSync } from "node:fs";
import { renderToStaticMarkup } from "react-dom/server";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { getMeQueryKey } from "~/api/generated/auth/auth";
import { getSetupStateQueryKey } from "~/api/generated/setup/setup";
import { getBootstrapQueryKey } from "~/api/generated/meta/meta";
import { getListShapesQueryKey } from "~/api/generated/machines/machines";
import { getListSchedulesQueryKey } from "~/api/generated/schedules/schedules";
import * as copy from "~/ui/org-copy";
import * as machines from "~/ui/config/machines-copy";
import type { Backend } from "~/fleet";

const WESTLABS = "Westlabs";
const BILLING = "https://firetower.com/new-organisation";
const BACKEND: Backend = {
  id: "e1",
  url: "https://ft.westlabs.test",
  user: "ana",
  org: WESTLABS,
  mark: "We",
  reach: "live",
};

function stubWindow(hash: string, held: string | null = null) {
  vi.stubGlobal("window", {
    localStorage: { getItem: () => null, setItem: () => {}, removeItem: () => {} },
    sessionStorage: { getItem: () => held, setItem: () => {}, removeItem: () => {} },
    location: { hash, search: "", origin: "https://acme.example", protocol: "https:", assign: () => {} },
    history: { pushState: () => {}, replaceState: () => {}, back: () => {}, forward: () => {} },
    addEventListener: () => {},
    removeEventListener: () => {},
    setTimeout: () => 0,
    innerWidth: 1440,
  });
}

const ACME = { id: "o_acme", name: "Acme Probe", role: "admin" };

/**
 * What `GET /api/v1/machines/shapes` answered, seeded rather than fetched.
 *
 * **The two that look alike and are not.** `no-supplier` is the route not
 * being mounted — `api::router_for` only mounts the rented-machine routes
 * where the installation has one, which is Firetower Cloud's state today —
 * and `empty` is a supplier with nothing published. One means the flow has
 * three steps and never mentions machines; the other means it has four and
 * the third says there is nothing to rent.
 *
 * `down` is every other way the question fails to get an answer, and is
 * **not** either of them.
 *
 * **`empty` and `all-out-of-stock` are now the same answer as
 * `no-supplier`**, which is the owner's change: nothing offerable means no
 * step. They are kept as separate fixtures because they arrive by three
 * different routes and a build could get any one of them wrong on its own.
 */
type Catalogue =
  | "unasked"
  | "no-supplier"
  | "empty"
  | "all-out-of-stock"
  | "shapes"
  | "down";

const SHAPE = {
  code: "standard-4x16",
  cpus: 4,
  diskGb: 160,
  displayName: "4 vCPU · 16 GB",
  inStock: true,
  kind: "general",
  memoryMb: 16_384,
  pricePerMonth: { cents: 3200, currency: "USD" },
  region: "eu",
  term: "prorated",
};

/** A refusal shaped the way `client/http.ts` builds one. */
const refusal = (code: string, status: number) => Object.assign(new Error(code), { code, status });

function seedCatalogue(c: QueryClient, what: Catalogue) {
  const key = getListShapesQueryKey();
  if (what === "unasked") return;
  if (what === "shapes") return void c.setQueryData(key, [SHAPE]);
  if (what === "empty") return void c.setQueryData(key, []);
  /* A supplier with a catalogue, every row of which this screen removes.
     The list the step would draw is empty, so there is no step. */
  if (what === "all-out-of-stock")
    return void c.setQueryData(key, [{ ...SHAPE, inStock: false }]);
  c.getQueryCache()
    .build(c, { queryKey: key })
    .setState({
      status: "error",
      fetchStatus: "idle",
      error: what === "no-supplier" ? refusal("NotFound", 404) : refusal("Internal", 502),
    });
}

/** Signed in, on a deployment that sells organisations. */
function cache(
  billingUrl: string | null = BILLING,
  orgs: (typeof ACME)[] = [],
  catalogue: Catalogue = "unasked",
  mustSubscribe = false,
  /**
   * Whether onboarding has been finished.
   *
   * **False everywhere by default, and that is the bait.** Every case in
   * this file is about a screen that must not be the setup wizard, so the
   * cache seeds the answer that used to draw it. T10 makes the wizard
   * unreachable on a deployment that sells organisations, which means the
   * fall-through is the onboarding — so there has to be a way to say
   * *finished* as well, or nothing here can show the product.
   */
  completed = false,
  /**
   * How many schedules are standing in the organisation.
   *
   * **`null` is the read never answering**, which is not zero: the control
   * that reads this is drawn off a count, and a build that treated *could
   * not ask* as *there are none* would hide it exactly when the server is
   * unwell. Seeded rather than fetched, like everything else here.
   */
  schedules: number | null = null,
) {
  const c = new QueryClient({
    defaultOptions: { queries: { retry: false, refetchOnMount: false, retryOnMount: false } },
  });
  seedCatalogue(c, catalogue);
  if (schedules !== null) {
    c.setQueryData(
      getListSchedulesQueryKey(),
      Array.from({ length: schedules }, (_, i) => ({ id: `sch_${i}`, name: `Nightly ${i}` })),
    );
  }
  c.setQueryData(getMeQueryKey(), {
    user: {
      id: "u_ana",
      username: "ana@acme.com",
      email: "ana@acme.com",
      role: "member",
      mustChangePassword: false,
    },
    organization: { id: "o_west", name: WESTLABS },
    organizations: orgs,
    current: orgs[0] ? { id: orgs[0].id, name: orgs[0].name } : null,
    mustSubscribe,
  });
  c.setQueryData(getSetupStateQueryKey(), {
    needsPassword: false,
    needsOrganization: false,
    needsGithub: false,
    publicUrl: "https://ft.westlabs.test",
    completed,
    organization: { id: "o_west", name: WESTLABS },
  });
  c.setQueryData(getBootstrapQueryKey(), {
    version: "0.79.0",
    eventsPath: "/events",
    authModes: ["password", "code+password"],
    organization: WESTLABS,
    billingUrl,
  });
  return c;
}

/** The gate at an address, inside the providers the window draws it in. */
async function at(
  hash: string,
  {
    billingUrl = BILLING as string | null,
    held = null as string | null,
    orgs = [] as (typeof ACME)[],
    catalogue = "unasked" as Catalogue,
    mustSubscribe = false,
    completed = false,
    schedules = null as number | null,
  } = {},
) {
  vi.resetModules();
  stubWindow(hash, held);
  const [{ Gate }, { OrgProvider }] = await Promise.all([
    import("~/ui/Gate"),
    import("~/ui/orgs"),
  ]);
  return renderToStaticMarkup(
    <QueryClientProvider
      client={cache(billingUrl, orgs, catalogue, mustSubscribe, completed, schedules)}
    >
      <OrgProvider backendId={BACKEND.id} reach="live">
        <Gate backend={BACKEND} onForgot={() => {}}>
          <main data-testid="the-work">the work</main>
        </Gate>
      </OrgProvider>
    </QueryClientProvider>,
  );
}

/**
 * **`BuyOrganisation` on its own, with no gate in front of it.**
 *
 * Every state that used to reach this component through `Gate` reaches the
 * onboarding instead — the first purchase, the return from the provider, and
 * now the unpaid administrator, who was the last live term and whose two
 * blockers are built. So the cases about *this screen* mount it, and the
 * cases about *who gets which screen* stay on `at()` above, which is the
 * split those two questions should always have had.
 *
 * Seeded as the paywall's own route — an `unpaid` organisation — because
 * that is the state the prose around these is written against: step 1 is
 * done, so the indicator reads *Step 2 of n* and the two exits are drawn.
 */
async function screen(catalogue: Catalogue = "unasked", schedules: number | null = null) {
  vi.resetModules();
  stubWindow("#/");
  const { BuyOrganisation } = await import("~/ui/BuyOrganisation");
  const c = new QueryClient({
    defaultOptions: { queries: { retry: false, refetchOnMount: false, retryOnMount: false } },
  });
  seedCatalogue(c, catalogue);
  if (schedules !== null) {
    c.setQueryData(
      getListSchedulesQueryKey(),
      Array.from({ length: schedules }, (_, i) => ({ id: `sch_${i}`, name: `Nightly ${i}` })),
    );
  }
  return renderToStaticMarkup(
    <QueryClientProvider client={c}>
      <BuyOrganisation
        email="ana@acme.com"
        unpaid={{ orgId: ACME.id, name: ACME.name }}
        onLeave={() => {}}
        onDone={() => {}}
      />
    </QueryClientProvider>,
  );
}

const SOURCE = readFileSync(new URL("./BuyOrganisation.tsx", import.meta.url), "utf8");
/**
 * The two calls that move money now live in `purchase.ts`.
 *
 * The onboarding's `pay` step makes the same two in the same order, and two
 * copies of that order would be two chances to get it wrong — so the
 * sequence moved to a module both import and the source pins below moved
 * with it. They are pinning the same lines; only the file changed.
 */
const PURCHASE = readFileSync(new URL("./purchase.ts", import.meta.url), "utf8");

/* ── 1 · Step 1, which is where the flow starts ──────────────────────── */

/**
 * **A first-time purchase does not come here any more.** T10.
 *
 * `/organisation/pay` was the no-organisation door one step through, and
 * `Gate` drew this component at it. A memberless session on a deployment
 * that sells organisations now reaches the onboarding instead, from the
 * state rather than from an address — so the three cases that were here
 * are about a screen that person no longer sees.
 *
 * **They are re-pointed rather than deleted**, because each was about a
 * claim that still has an owner:
 *
 * - *is what the control routes to* → the onboarding is what the address
 *   now reaches, and neither the door nor the work is drawn beside it.
 * - *cannot continue with no name* → **retired**. The flow's `pay` step
 *   holds its own button until the Firetower is named, and
 *   `onboarding/pay.test.tsx`'s *holds the button until the Firetower is
 *   named* is that assertion against the screen that now has it.
 * - *offers the account's own address to bill* → **retired, and the
 *   behaviour with it.** The approved prototype's `pay` card is a name, a
 *   seat stepper, the receipt rows and **Continue to Stripe**; there is no
 *   billing-address field on it. The address is still sent — it is the
 *   account's own, which is where the field was pre-filled from — and the
 *   assertion below is that it still reaches `createMyOrganisation`.
 *   Nobody is billed at an address nobody chose; what went is the chance
 *   to change it, which is the prototype's decision and not this ticket's.
 *
 * This component is still live and still tested: `unpaid` reaches it, and
 * section 6 below is that person.
 */
describe("the first step", () => {
  it("is not where a first purchase goes now", async () => {
    const html = await at("#/organisation/pay");
    expect(html).toContain('data-testid="onboarding"');
    expect(html).not.toContain('data-testid="org-step"');
    expect(html).not.toContain(`>${copy.YOUR_ORGANISATION}<`);
    for (const id of ["org-name", "org-billing-email", "org-create"]) {
      expect(html, `${id} is still drawn`).not.toContain(`data-testid="${id}"`);
    }
    /* The door is gone too: the flow replaces both, which is the whole of
       the chain T10 collapses. */
    expect(html).not.toContain('data-testid="org-unplaced"');
    expect(html).not.toContain('data-testid="the-work"');
  });

  /**
   * **The account's own address is still what the organisation is billed
   * at**, which is the half of the retired case that is about money rather
   * than about a field.
   *
   * Read off `Flow.tsx` with the comments stripped, because there is no DOM
   * here to press **Continue to Stripe** with: what has to be true is that
   * the address handed to `createMyOrganisation` is `email`, and `Gate`
   * passes `useGate().email` — the address on the account.
   */
  it("still bills the account's own address", () => {
    const flow = readFileSync(new URL("./onboarding/Flow.tsx", import.meta.url), "utf8")
      .replace(/\/\*[\s\S]*?\*\//g, "")
      .replace(/^\s*\/\/.*$/gm, "");
    expect(flow).toContain("billingEmail: email");
    const gate = readFileSync(new URL("./Gate.tsx", import.meta.url), "utf8")
      .replace(/\/\*[\s\S]*?\*\//g, "")
      .replace(/^\s*\/\/.*$/gm, "");
    expect(gate).toMatch(/<Flow[\s\S]*?email=\{email\}/);
    /* The control on the stripping: the prose really does carry these. */
    expect(gate).not.toContain("hardest rule in the brief");
  });
});

/* ── 2 · What a self-hoster sees, which is none of it ────────────────── */

describe("a deployment that sells nothing", () => {
  /**
   * **The hardest rule in the brief, at the one address that could leak
   * it.**
   *
   * `billingUrl === null` is the whole of how the screen knows, and a
   * self-hoster who typed the address by hand — or followed a link, or had
   * it in their history — must get the door that says *ask an
   * administrator*, not three steps of a purchase this deployment cannot
   * make.
   *
   * The control is the case above: with a billing URL the same address draws
   * the flow, so a `Gate` that drew the door for everybody would fail that
   * one rather than pass this.
   */
  it("draws no purchase at the flow's own address", async () => {
    const html = await at("#/organisation/pay", { billingUrl: null });
    expect(html).toContain(">You are not in an organisation<");
    expect(html).not.toContain('data-testid="org-step"');
    expect(html).not.toContain('data-testid="org-create"');
    expect(html).not.toContain(copy.WHAT_YOU_ARE_BUYING);
    expect(html).not.toContain("Continue to Stripe");
  });

  /** And the same at the return address, which is the other way in. */
  it("draws no purchase at the return address either", async () => {
    const html = await at("#/organisation/paid", { billingUrl: null });
    expect(html).toContain(">You are not in an organisation<");
    expect(html).not.toContain('data-testid="org-step"');
  });
});

/* ── 3 · Coming back from the provider ───────────────────────────────── */

describe("the return from the payment page", () => {
  /**
   * **Somebody who has paid is not told they are in no organisation.**
   *
   * The worst screen this product can show. The browser left this origin
   * entirely and came back with no component state, so the gate is the only
   * thing between a paid customer and the screen that records it — and the
   * condition that draws the door is the same condition that draws this.
   */
  it("is reachable with no organisation, because that is who comes back", async () => {
    const html = await at("#/organisation/paid", {
      held: JSON.stringify({ orgId: "o_acme", name: "Acme", seats: 3 }),
    });
    /* **The flow is the screen that records it now.** `Gate` keeps
       `/organisation/paid` as a term of its own — somebody back from the
       provider has paid and is not recorded yet, and the screen that
       records it has to win whatever else is true of them — and `Flow`
       resumes the held return itself. What must not happen is unchanged
       and is the whole of this case: not the door, and not the wizard. */
    expect(html).toContain('data-testid="onboarding"');
    expect(html).not.toContain('data-testid="org-unplaced"');
    expect(html).not.toContain("is set up");
    expect(html).not.toContain('data-testid="the-work"');
  });

  /**
   * **The held purchase is what resumes it**, and without one the return is
   * the card step rather than a finished purchase.
   *
   * `sessionStorage` carries the organisation across the hand-off because
   * nothing else can: the browser leaves the origin. A return with nothing
   * held is somebody who arrived at the address another way, and finishing a
   * purchase for them would be recording a payment that may not exist.
   */
  it("needs a held purchase to resume", async () => {
    const html = await at("#/organisation/paid", { held: null });
    /* **The flow opens where it always opens.** `heldReturn()` wants the
       return address *and* a held purchase, so somebody who arrived at the
       address another way starts at the flow's first question rather than
       on a payment step — and nothing is recorded for them, which is the
       point. That question is `where` now; it was `task`. */
    expect(html).toContain('data-step="where"');
    expect(html).not.toContain('data-step="pay"');
  });

  /**
   * **And with one, it opens on the step they left from.**
   *
   * The control on the case above, and a behaviour of its own: the resume
   * is an effect, so the first render used to be `task` — somebody who had
   * just been charged saw *What should we do first?* while their payment
   * was being recorded behind it. `Flow` reads the held purchase during the
   * render that mounts it, so the first frame is the step the refusal would
   * belong to.
   */
  it("opens on the step it left from when there is one", async () => {
    const html = await at("#/organisation/paid", {
      held: JSON.stringify({ orgId: "o_acme", name: "Acme", seats: 3 }),
    });
    expect(html).toContain('data-step="pay"');
  });

  /**
   * **While it is recording, the screen names the organisation.**
   *
   * It was a heading — `settingUp("Acme")` — over this component's own
   * spinner. On the flow it is the name field, filled from the held
   * purchase on the render that mounts it, which is the same fact in the
   * place the step already had for it. A screen recording a payment for an
   * organisation it cannot name is the thing neither may be.
   */
  it("names the organisation while it records the payment", async () => {
    const html = await at("#/organisation/paid", {
      held: JSON.stringify({ orgId: "o_acme", name: "Acme", seats: 3, shape: "standard-4x16" }),
    });
    /* **Named, not asked for.** It was the value of the name field; the
       field is not drawn for an organisation that already exists, because
       nothing on this step can rename one — see `Pay`'s `named`. The claim
       is unchanged and is the one that matters here: a screen recording a
       payment must say which organisation it is recording it for. */
    expect(html).toMatch(/data-testid="ob-org-name"[^>]*>Acme</);
    expect(html).not.toContain('data-testid="ob-org"');
    /* And the seats they bought, not the one the step opens on. */
    expect(html).toContain("3 people");
  });
});

/* ── 3b · The person who comes back is no longer the person who left ─── */

describe("somebody who already has the organisation they paid for", () => {
  /**
   * **This is what a real payment in a browser found, and it cost the whole
   * purchase.**
   *
   * Step 1 writes the organisation *and the membership*. So by the time the
   * provider sends somebody back, `unplaced` is **false** — they are placed,
   * in the organisation they have just paid for and which has no
   * subscription yet.
   *
   * The return guard was nested under the no-organisation door, which made
   * it unreachable for exactly the person it exists for. What they got was
   * the setup wizard, and the subscription they had just been charged for
   * was never recorded: Stripe held an active subscription and a paid
   * invoice, and the control plane's `stripe_subscription_id` was null.
   *
   * Every other test in this file seeds an account with no memberships, so
   * not one of them could have caught it.
   */
  it("still gets the screen that records the payment", async () => {
    const html = await at("#/organisation/paid", {
      orgs: [ACME],
      held: JSON.stringify({ orgId: ACME.id, name: ACME.name, seats: 3 }),
    });
    /* The screen is the flow's `pay` step now; the claim is the one that
       cost the whole purchase, and it is unchanged. Being *placed* must
       not take the recording screen away from the person it exists for. */
    expect(html).toContain('data-testid="onboarding"');
    expect(html).toContain('data-step="pay"');
    /* The organisation is named on the step. Drawn rather than offered for
       editing, because it already exists — `Pay`'s `named`. */
    expect(html).toMatch(new RegExp(`data-testid="ob-org-name"[^>]*>${ACME.name}<`));
    expect(html).not.toContain("Name this Firetower");
    expect(html).not.toContain("is set up");
    expect(html).not.toContain('data-testid="the-work"');
  });

  /**
   * **And the other address is not reachable that way**, which is the
   * control.
   *
   * `/organisation/pay` is the door one step through and the door is who it
   * is for. Somebody already in an organisation landing there — a stale tab,
   * a bookmark — belongs in the product, not at step 1 of a purchase they
   * have made. Without this, the fix above would open the flow to everybody
   * on the installation.
   */
  it("is not walked back into the flow at the other address", async () => {
    const html = await at("#/organisation/pay", { orgs: [ACME] });
    expect(html).not.toContain('data-testid="org-step"');
    expect(html).not.toContain(copy.YOUR_ORGANISATION);
  });

  /** And a self-hoster is still not walked into it, membership or not. */
  it("sells nothing where the deployment sells nothing", async () => {
    const html = await at("#/organisation/paid", {
      billingUrl: null,
      orgs: [ACME],
      held: JSON.stringify({ orgId: ACME.id, name: ACME.name, seats: 3 }),
    });
    expect(html).not.toContain('data-testid="org-step"');
    expect(html).not.toContain(copy.settingUp(ACME.name));
  });
});

/* ── 3d · The same address, reloaded ────────────────────────────────── */

/**
 * **Reloading `#/organisation/paid` after the purchase is recorded.**
 *
 * The one state the section above could not reach, and the one a customer
 * reached on 0.96.0. The flow decided where to open from `heldReturn()` —
 * the address **and** the held blob — and `recordAndRent` clears the blob as
 * soon as the subscription is written, which it must, because a stale held
 * purchase is how somebody gets charged twice.
 *
 * So the second load had the same address, no blob, and fell through to
 * step 1: *Where should your agents run?*, shown to somebody whose card had
 * just been charged. Walking forward from there reaches
 * `checkout-session`, which Firetower Cloud refuses — *This organisation
 * already has a subscription. Nothing was charged.* No way forward, and the
 * only way out is signing out.
 *
 * The fix is `onboarding/resume.ts`: the question *where is this person* is
 * answered from the organisation, which stays true, instead of from a token
 * that is spent. `shoot-onboarding.mjs` section 7 drives it through a real
 * purchase and a real reload; these are the gate's own answers.
 */
describe("a reload of the address the provider sends them to", () => {
  it("opens past pay, on an organisation that is already paid for", async () => {
    const html = await at("#/organisation/paid", {
      orgs: [ACME],
      /* Spent, because the subscription is recorded. That is the state the
         product leaves behind and the whole of what makes this a reload. */
      held: null,
      mustSubscribe: false,
      catalogue: "shapes",
    });
    expect(html).toContain('data-testid="onboarding"');
    expect(html).not.toContain('data-step="where"');
    expect(html).toContain('data-step="agent"');
    /* And it knows whose Firetower it is, from the organisation rather than
       from the blob: the answered-step row carries the name. */
    expect(html).toContain(ACME.name);
  });

  /**
   * **The control: an organisation that still owes a subscription is not
   * moved.**
   *
   * Somebody who abandoned at the provider has the address and no payment.
   * Placing them after `pay` would walk them past the one step they still
   * have to take. `useGate`'s `paid` is null for them, which is what holds
   * this rather than a second condition in the flow.
   */
  it("does not move somebody whose organisation was never paid for", async () => {
    const html = await at("#/organisation/paid", {
      orgs: [ACME],
      held: null,
      mustSubscribe: true,
      catalogue: "shapes",
    });
    expect(html).toContain('data-testid="onboarding"');
    expect(html).not.toContain('data-step="agent"');
  });

  /**
   * **And `BuyOrganisation` is not what catches any of them**, which is the
   * answer to whether it shares this defect.
   *
   * Its own resume has the same shape — one `heldReturn()` deciding the
   * opening step, falling through to step 1 — but `Gate` puts the flow's
   * branch in front of this component's at `/organisation/paid`
   * unconditionally, so an unpaid administrator who pays *here* comes back
   * *there*. That is the line that keeps the hole unreachable, and it is
   * worth a test rather than a reading: this file's section 6 is the person
   * it would otherwise strand.
   */
  it("never reaches the buy screen at the return address", async () => {
    for (const mustSubscribe of [false, true]) {
      const html = await at("#/organisation/paid", {
        orgs: [ACME],
        held: null,
        mustSubscribe,
        catalogue: "shapes",
      });
      expect([mustSubscribe, html.includes('data-testid="org-step"')]).toEqual([
        mustSubscribe,
        false,
      ]);
    }
  });
});

/* ── 3c · Coming back to a step 1 that has already happened ─────────── */

describe("a step 2 somebody was sent back to", () => {
  /**
   * **The organisation already exists, so the way back would make a second
   * one.**
   *
   * Two doors onto the same place, and both have to be shut. Step 1 writes
   * the organisation at its end, because Checkout needs a customer — so
   * somebody who comes back from the provider and whose subscription cannot
   * be recorded can walk back from the summary onto step 2, and somebody
   * the paywall routes here with an `unpaid` organisation opens on step 2
   * directly.
   *
   * In both, the chevron would lead to a form whose only button is
   * `org-create`, which is not guarded: it would make a **second**
   * organisation for somebody who already has one they have not paid for.
   * The name being pre-filled makes that likelier rather than safer — the
   * form looks finished and the button reads as *continue*.
   *
   * **And nothing announces it.** No banner, no *finish setting up*, no
   * amber anything: the person is looking at a form they half finished,
   * which is the finding. A screen that announces the abandonment is a
   * screen that tells somebody off for closing a tab.
   */
  it("has no way back to a step that is done, and says nothing about it", () => {
    const code = source();
    /* **Both doors, in one expression.** A build that covered only the
       return would leave the paywall's route able to make a duplicate, and
       that is the more reachable of the two. */
    expect(code).toContain("const stepOneIsDone = returning !== null || unpaid !== null;");
    expect(code).toContain(
      'if (at === "seats") return stepOneIsDone ? undefined : () => setStep("organisation");',
    );
    /* The state is named, so a QA pass and the artifact agree on it. */
    expect(code).toContain('? "resumed"');
    /* Nothing is added to the screen to explain it. */
    expect(code).not.toContain("finish setting up");
    expect(code).not.toContain("abandon");
  });

  /**
   * **The paywall's own door opens on step 2, and draws it as resumed.**
   *
   * `Gate` hands an `unpaid` organisation straight to this component, which
   * opens on the seat step with `org` already set. That is the artifact's
   * *resumed* state arriving by the route the paywall built, so it has to
   * draw the same way as the one that arrives from a failed return.
   */
  it("draws the paywall's route as the same state", () => {
    const code = source();
    expect(code).toContain('returning ? "card" : unpaid ? "seats" : "organisation"');
    /* And the organisation it was handed is the one it works with, so
       nothing on the flow tries to create another. */
    expect(code).toContain("returning ? { orgId: returning.orgId, name: returning.name } : unpaid,");
  });

  /**
   * **Rule 1 is still filled**, which is the whole of what the screen says
   * about what already happened.
   *
   * The control on the test above: a build that removed the chevron by
   * removing the header would pass that one and fail this.
   */
  it("still says where in the flow this is", async () => {
    const html = await at("#/organisation/paid", {
      held: JSON.stringify({ orgId: "o_acme", name: "Acme", seats: 3 }),
      catalogue: "shapes",
    });
    /* **The counter, where this was the rule indicator.** T6: *CardHeader's
       rule indicator gives way to the onboarding header's counter*. The
       claim is the one this case was written for — the control on the test
       above it, because a build that removed the chevron by removing the
       header would pass that one and fail this. `pay` is step 2 of 4 on
       the rented path, which is the path a held purchase with no `own` key
       came back on. */
    expect(html).toContain('data-testid="ob-count"');
    expect(html).toContain(">2 of 4<");
  });

  /**
   * **And the chevron is absent while a payment is being recorded**, which
   * is a third reason and not the same one: the money has moved and the
   * flow is no longer somebody's to walk.
   */
  it("offers no way back while the payment is being recorded", async () => {
    const html = await at("#/organisation/paid", {
      held: JSON.stringify({ orgId: "o_acme", name: "Acme", seats: 3 }),
    });
    /* **The rule survived the move, and it had to be put back to.** `pay`
       has a position to go back to — it is step 3 — so `hasBack` is true
       there and the chevron would have drawn. The money has moved and the
       flow is no longer somebody's to walk, so `Flow` withholds the
       handler while a payment is being recorded and `Onboarding` draws no
       control without one. */
    expect(html).not.toContain('data-testid="ob-back"');
    expect(html).not.toContain('data-testid="org-back"');
  });

  /**
   * **The control moved, because the front of the flow did.**
   *
   * It was *the same step, reached by walking*: `#/organisation/pay` opens
   * the flow, and a chevron there proved the case above was not green over
   * a surface that had stopped drawing one at all. The flow opens on
   * `where` now, and `where` draws no chevron — it drew one, and it went to
   * `sign`, which `Flow` has no body for, so the first control on the first
   * screen led to a blank card. Asserting a chevron at this address would
   * be asserting that defect.
   *
   * What this address can still say is which screen it reaches and that it
   * is the front of it. The chevron's **presence** is
   * `onboarding/surface.test.tsx`'s *draws Back exactly where the step
   * order says it should* — the same header, rendered at every step of both
   * orders — with `steps.ts`'s `FIRST` and `steps.test.ts`'s Back table
   * behind it.
   */
  it("opens the flow at its first step, which has no way back", async () => {
    const html = await at("#/organisation/pay");
    expect(html).toContain('data-testid="onboarding"');
    expect(html).toContain('data-step="where"');
    expect(html).not.toContain('data-testid="ob-back"');
  });
});

/* ── 4 · The pricing card, which step 2 now is ──────────────────────── */

describe("the pricing card", () => {
  /**
   * **Five facts, each with its own id, and the one that is not always
   * there is how a test tells two states apart.**
   *
   * The artifact declares these names and a QA pass compares them; the
   * priced row is absent where there is nothing offerable, which is the
   * difference between `ready` and `no-machines-to-rent`.
   */
  it("draws the five rows and no chooser", () => {
    const code = source();
    for (const id of [
      "plan-seats",
      "plan-machines-own",
      "plan-unmetered",
      "plan-retention",
      "plan-machines-cloud",
    ]) {
      expect(code, `${id} is not drawn`).toContain(`id="${id}"`);
    }
    /* **The radiogroup with one permanently checked radio is gone**, and so
       is the line that explained a ceiling that has been raised. The markup
       claimed a choice the screen did not have. */
    expect(code).not.toContain('"plan-team"');
    expect(code).not.toContain('"plan-enterprise"');
    expect(code).not.toContain('"plan-business"');
    expect(code).not.toContain("ENTERPRISE_FLOOR_CENTS");
    /* And no sentence survives on the step: the card is four labels, four
       values, a number and a total. */
    expect(code).not.toContain("WHAT_A_SEAT_IS");
    expect(code).not.toContain("historyOf");
  });

  /**
   * **The card reads downward as a receipt**, which is the whole of why the
   * rate moved off the total and into the list above it.
   *
   * `$15/mo each`, then `3 seats`, then `$45/mo`. Asserted as the three
   * strings in order, because each is right on its own and the sequence is
   * the thing that was designed.
   */
  it("reads as a receipt: a rate, a quantity, a sum", async () => {
    const { __test } = await import("~/ui/BuyOrganisation");
    expect(__test.TEAM.centsPerSeat).toBe(1500);

    const rate = copy.eachSeat(copy.perMonth(__test.money(__test.TEAM.centsPerSeat)));
    expect(rate).toBe("$15/mo each");
    expect(copy.seatsOf(3)).toBe("3 seats");
    expect(copy.perMonth(__test.money(3 * __test.TEAM.centsPerSeat))).toBe("$45/mo");

    const code = source();
    const at = (s: string) => code.indexOf(s);
    expect(at("copy.eachSeat(")).toBeGreaterThan(-1);
    expect(at("copy.seatsOf(seats)")).toBeGreaterThan(at("copy.eachSeat("));
    expect(at('data-testid="seats-total"')).toBeGreaterThan(at("copy.seatsOf(seats)"));
  });

  /**
   * **The total is one line.** It carried `Team · 3 seats` underneath,
   * which was a tier name distinguishing one tier from the one tier there
   * is, and before that the rate — the sum explaining its own arithmetic.
   *
   * A test asserting on the id and the amount is unaffected; one asserting
   * on the sub-line is what changes.
   */
  it("puts one figure under the stepper", () => {
    const code = source();
    const total = code.slice(code.indexOf('data-testid="seats-total"'));
    const line = total.slice(0, total.indexOf("</div>"));
    expect(line).toContain("copy.perMonth(money(total))");
    expect(line).not.toContain("copy.planSeats");
    expect(line).not.toContain("<s>");
  });

  /**
   * **The rows are facts, not choices**, and the markup has to say so.
   *
   * `.r` is the row shape the machine step's radios use. Reusing it without
   * taking the role off would announce *radio group* over four statements,
   * and `.r:hover` would make a fact look pressable.
   */
  it("draws them as statements rather than controls", () => {
    const code = source();
    const fact = code.slice(code.indexOf("function FactRow("), code.indexOf("export function BuyOrganisation"));
    expect(fact).toContain('className="r pointer-events-none"');
    expect(fact).not.toContain('role="radio"');
    expect(fact).not.toContain("aria-checked");
  });

  /**
   * **Retention is rendered, not written down.**
   *
   * `6 months` is `keptFor(180)`, so a catalogue that moves re-words its own
   * card. A test that asserted the literal would pass against a build that
   * had stopped reading the plan.
   */
  it("renders the retention row from the plan's own figure", async () => {
    const { __test } = await import("~/ui/BuyOrganisation");
    expect(__test.TEAM.retentionDays).toBe(180);
    expect(copy.keptFor(__test.TEAM.retentionDays)).toBe("6 months");
    expect(copy.keptFor(365)).toBe("365 days");
    expect(copy.keptFor(30)).toBe("30 days");
    expect(source()).toContain("copy.keptFor(TEAM.retentionDays)");
    /* **And it says analytics data, never history.** Conversations are
       reclaimed within a minute of a workspace ending, so no window of any
       length applies to them; `consumption_events` is what the row names and
       is built to outlive the work that produced it. */
    expect(copy.RETENTION).toBe("Analytics data retention");
    expect(copy.RETENTION.toLowerCase()).not.toContain("history");
  });

  /**
   * **The one priced row prices and excuses itself in the same breath.**
   *
   * Without *(optional)*, a priced row inside a list of what a plan includes
   * reads as part of what is being bought — and the reader has not met the
   * machines step yet.
   */
  it("marks the only row that costs extra as optional", () => {
    expect(copy.optional(machines.from("$18/mo"))).toBe("From $18/mo (optional)");
    expect(source()).toContain("copy.optional(machines.from(pricePerMonth(cheapestShape)))");
    /* Absent when there is no price to put in it, which is also how a test
       tells `no-machines-to-rent` from `ready`. */
    expect(source()).toContain("{cheapestShape && (");
  });
});

/* ── 4b · The ceiling, which moved ──────────────────────────────────── */

describe("the seat ceiling", () => {
  /**
   * **It was 50, and the 50 existed to route larger teams to a line that
   * has been deleted.**
   *
   * The approved artifact let the **+** stop in silence on exactly one
   * argument: the Enterprise line above already said *More than 50 seats*,
   * and that was the answer. The line is gone, so the answer is gone — a
   * team of sixty met a dead control with no destination and no way to say
   * they wanted to pay.
   *
   * Raised rather than explained, because any sentence written under a
   * disabled control would have to end by pointing at the thing that was
   * removed.
   *
   * Asserted as the disabled control at the ceiling **and** as an enabled
   * one below it. Either alone passes against a build that disables the
   * control always or never, which is the same green for opposite reasons.
   */
  it("is raised, and the dead explanation is not replaced by a sentence", async () => {
    const { __test } = await import("~/ui/BuyOrganisation");
    expect(__test.MAX_SEATS).toBeGreaterThan(50);
    expect(__test.MAX_SEATS).toBe(500);

    const buy = source();
    expect(buy, "the + is not bounded by the ceiling").toContain("disabled={seats >= MAX_SEATS}");
    expect(buy, "the − is not bounded at one seat").toContain("disabled={seats <= 1}");
    expect(buy).toContain("Math.min(MAX_SEATS, n + 1)");
    expect(buy).toContain("Math.max(1, n - 1)");
    /* Nothing new appears beside the stop, and nothing old survives. */
    expect(buy).not.toContain("ENTERPRISE");
    expect(buy).not.toContain("enterpriseBody");
    expect(buy).not.toContain("TALK_TO_US");
  });

  /**
   * **The ceiling and the formatter move together, and that is not a
   * coincidence.**
   *
   * `money` was a second local formatter with a hard-coded `$` and no digit
   * grouping. Its one symptom was `$1500` in the Enterprise line, and with
   * that line gone the defect went latent: 50 seats at $15 is `$750`, three
   * digits, so no total the flow could produce reached a separator.
   *
   * Raising the cap puts a four-figure total back on the screen. 500 seats
   * is `$7,500`, which the old formatter printed as `$7500`.
   */
  it("prints a four-figure total with its separator", async () => {
    const { __test } = await import("~/ui/BuyOrganisation");
    expect(__test.money(__test.MAX_SEATS * __test.TEAM.centsPerSeat)).toBe("$7,500");
    expect(__test.money(150_000)).toBe("$1,500");
    /* Through `api/money`, which is where the grouping, the placement and
       *the symbol is never ours* already live. A second formatter is a
       second thing to be wrong. */
    expect(source()).toContain("formatMoney({ cents, currency: PLAN_CURRENCY })");
    expect(source()).not.toMatch(/`\$\$\{/);
    /* **And the currency is the shared constant, not a literal here.** The
       onboarding's `pay` step shows the same seat price and a customer can
       reach both surfaces, so what a seat is denominated in is one value in
       one place. The two assertions above are what proves it still resolves
       to dollars. */
    expect(source()).not.toContain('currency: "USD"');
  });

  /** One seat to start, and the total is then the seat price. */
  it("starts at one seat", async () => {
    const { __test } = await import("~/ui/BuyOrganisation");
    expect(source(), "the flow does not start at one seat").toContain(
      "useState(returning?.seats ?? 1)",
    );
    expect(copy.seatsOf(1)).toBe("1 seat");
    expect(copy.seatsOf(2)).toBe("2 seats");
    expect(copy.perMonth(__test.money(__test.TEAM.centsPerSeat))).toBe("$15/mo");
  });
});

/* ── 5 · The money, and what it is read from ─────────────────────────── */

describe("what the card step says about money", () => {
  /**
   * **The amount is seats times the seat price, and it is integer
   * arithmetic.**
   *
   * Asserted on the function rather than on one render, because the failure
   * is a rounding one and a single case cannot show it. `money` is the only
   * thing in this component that turns cents into a sentence, and a float
   * anywhere in it is a bill that is a penny out.
   */
  it("formats integer cents without a float anywhere near it", async () => {
    const { __test } = await import("~/ui/BuyOrganisation");
    expect(__test.money(1500)).toBe("$15");
    expect(__test.money(4500)).toBe("$45");
    /* **The case that is wrong by forty-five cents if the remainder is not
       padded**, and the one a mutation run showed was missing: five cents
       rendered as `.5` reads as fifty. */
    expect(__test.money(2505)).toBe("$25.05");
    expect(__test.money(2501)).toBe("$25.01");
    expect(__test.money(1)).toBe("$0.01");
    expect(__test.money(0)).toBe("$0");
    /* And a whole number keeps no trailing `.00`, which is what the screens
       beside this one do. */
    expect(__test.money(1500)).not.toContain(".");
  });

  /**
   * **`/mo`, in both of them, because a customer meets both.**
   *
   * `org-copy.perMonth` writes the seat totals on this flow and
   * `api/money.perMonth` writes every machine price in the product.
   * Somebody who buys at `$18/mo` here and lands in a Machines pane saying
   * *$18 a month* has met two products. Changing one and not the other is
   * the failure, so the pair is asserted together.
   */
  it("says the period one way across both modules", async () => {
    const { perMonth: pricePerMonth } = await import("~/api/money");
    expect(copy.perMonth("$45")).toBe("$45/mo");
    expect(pricePerMonth({ cents: 1800, currency: "USD" })).toBe("$18/mo");
    for (const written of [copy.perMonth("$45"), pricePerMonth({ cents: 1800, currency: "USD" })]) {
      expect(written, "one screen says /mo and another says a month").not.toContain("a month");
    }
    /* And the money fact deleted from the machine step reads correctly in
       the place it survives. */
    expect(machines.onceItIsReady(pricePerMonth({ cents: 3200, currency: "USD" }))).toBe(
      "$32/mo, once it is ready",
    );
  });

  /**
   * **Nothing in this component holds a card, and nothing can.**
   *
   * What keeps this repository out of PCI scope. Read off the source,
   * because the claim is about what the file is able to do rather than about
   * one render of it — and because the failure mode is somebody adding a
   * field to "save a redirect".
   */
  it("draws no card field in any state", () => {
    for (const forbidden of ["cardNumber", "cvc", "CVC", "expiry", 'type="password"', "card-number"]) {
      expect(SOURCE, `${forbidden} appears in the flow`).not.toContain(forbidden);
    }
    /* The control on the stripping above: the file does talk about cards,
       in the two refusals that are about one. */
    expect(SOURCE).toContain("CHANGE_CARD");
  });

  /**
   * **A decline and an outage are two different sentences**, and the status
   * is what tells them apart.
   *
   * Giving somebody the wrong one costs: a decline is permanent and wants a
   * different card, an outage is temporary and wants the same button again.
   * A component that read either as the other would show one sentence and be
   * wrong about half the time.
   */
  it("tells a declined card from an unreachable provider", async () => {
    const { __test } = await import("~/ui/BuyOrganisation");
    expect(__test.outcomeOf({ status: 402 })).toBe("declined");
    for (const other of [{ status: 502 }, { status: 400 }, { status: 404 }, {}, null, "x"]) {
      expect(__test.outcomeOf(other), `${JSON.stringify(other)} read as a decline`).toBe("down");
    }
  });

  /**
   * **And the rule is written once.**
   *
   * There are two places a payment can be refused — handing off, and coming
   * back — and a copy of the decision at each is a copy that can be subtly
   * different. A mutation run found exactly that: with the ternary written
   * twice, changing one of them left the assertion above green because the
   * other still matched.
   */
  it("decides it in one place", () => {
    /* **The code, not the prose.** `outcomeOf`'s own comment names the
       status, which is where that fact belongs. */
    const code = SOURCE.replace(/\/\*[\s\S]*?\*\//g, "").replace(/^\s*\/\/.*$/gm, "");
    expect([...code.matchAll(/=== 402/g)], "the rule is written more than once").toHaveLength(1);
    expect([...SOURCE.matchAll(/setPay\(outcomeOf\(/g)]).toHaveLength(2);
    expect(SOURCE).toContain("copy.DECLINED");
    expect(SOURCE).toContain("copy.PROVIDER_SILENT");
    expect(SOURCE).toContain("CHANGE_CARD");
  });

  /**
   * **A refusal that arrived says what it said.**
   *
   * This is the defect the owner hit, and it is worth stating plainly because
   * the screen was the only witness and it lied. Firetower Cloud answered his
   * resubscribe with `409 already_subscribed`, `api::selling::translate`
   * passed its sentence through as a 400 — which is that function's whole
   * documented contract, *"its sentence, not ours"* — and the card step drew
   * *The payment provider didn't answer. Try again.* over the top of it. A day
   * of this investigation went to looking for a timeout, because the sentence
   * on the screen named one.
   *
   * Two things were wrong and **either alone makes this test green over
   * nothing**, which is why both are asserted here:
   *
   * - The card step rendered `copy.PROVIDER_SILENT` unconditionally, so what
   *   `messageOf` returned could not reach it.
   * - `messageOf` read `error.data.message`, and `ApiError` has no `data` —
   *   `ApiError.from` puts the server's sentence on `Error.message`. It
   *   returned `undefined` for every refusal there has ever been.
   */
  it("shows the refusal's own sentence, and PROVIDER_SILENT only for silence", async () => {
    const { __test } = await import("~/ui/BuyOrganisation");
    const { sentenceOf } = __test;

    /* What Firetower Cloud actually answered, through the control plane:
       409 already_subscribed -> ErrorCode::InvalidRequest, its message kept.
       Measured against a local `ft-cloud-api` on 2026-12-20. */
    const refused = Object.assign(
      new Error("This organisation already has a subscription. Nothing was charged."),
      { code: "InvalidRequest", status: 400 },
    );
    expect(sentenceOf(refused)).toBe(
      "This organisation already has a subscription. Nothing was charged.",
    );
    expect(
      sentenceOf(refused),
      "a refusal that arrived still reads as the provider never answering",
    ).not.toBe(copy.PROVIDER_SILENT);

    /* **And the sentence it is actually written for survives.** Three ways
       the provider genuinely does not answer, and all three must still say
       so — a fix that simply swapped the server's words in would put
       "Bad Gateway" and "Failed to fetch" on a payment screen. */
    expect(
      sentenceOf(Object.assign(new Error("some words"), { code: "SupplierUnavailable", status: 502 })),
      "the one code PROVIDER_SILENT is written for stopped using it",
    ).toBe(copy.PROVIDER_SILENT);
    expect(
      sentenceOf(Object.assign(new Error("Bad Gateway"), { code: "Internal", status: 502 })),
      "http.ts's statusText fallback reached the screen",
    ).toBe(copy.PROVIDER_SILENT);
    expect(
      sentenceOf(new TypeError("Failed to fetch")),
      "a request that never completed showed its developer message",
    ).toBe(copy.PROVIDER_SILENT);

    /* A refusal with a code and no sentence is still not silence this screen
       can describe any better. */
    expect(sentenceOf(Object.assign(new Error(""), { code: "InvalidRequest", status: 400 }))).toBe(
      copy.PROVIDER_SILENT,
    );
  });

  /**
   * **And the card step draws it.**
   *
   * `sentenceOf` being right is half of it; the render reading `whyRefused`
   * is the other half, and it is the half that was missing. There is no DOM
   * in this suite, so this is asserted on the source — but on the *render
   * expression*, not on the presence of a name, which is the difference
   * between a ratchet and a check. `{copy.PROVIDER_SILENT}` alone in that
   * slot is the mutation.
   */
  it("draws the refusal's sentence on the card step, not a constant", () => {
    const drawn = SOURCE.match(/pay === "down" && <Bad id="pay-error">\{([^}]*)\}<\/Bad>/);
    expect(drawn, "the card step's refusal line is not where it was").not.toBeNull();
    expect(
      drawn?.[1].trim(),
      "the card step draws a constant and ignores what the server said",
    ).toBe("whyRefused ?? copy.PROVIDER_SILENT");
    /* And every path that reaches it sets one. Three: step 1, the hand-off,
       and the return. */
    expect([...SOURCE.matchAll(/setWhyRefused\(sentenceOf\(/g)]).toHaveLength(3);
  });
});

/* ── 6 · The names a QA pass checks ──────────────────────────────────── */

describe("the ids the approved artifact declares", () => {
  /**
   * **Every one of them, by name.**
   *
   * The artifact declares these and a QA pass compares them character by
   * character; inventing one breaks every downstream check, and so does
   * quietly dropping one with the state it belonged to. Most of these are on
   * screens or in states this suite cannot render — there is no DOM here to
   * press in — so this asks the source, which is the question that can be
   * answered: *is this name still in the file at all.*
   */
  it("are all still declared", () => {
    const declared = [
      "org-step",
      "org-name",
      "org-billing-email",
      "org-create",
      "org-error",
      "plan-seats",
      "plan-machines-own",
      "plan-unmetered",
      "plan-retention",
      "plan-machines-cloud",
      "seats-count",
      "seats-less",
      "seats-more",
      "seats-total",
      "seats-continue",
      "machines-list",
      "machines-continue",
      "machines-skip",
      "pay-state",
      "pay-today",
      "pay-continue",
      "pay-retry",
      "pay-change-card",
      "pay-hosted",
      "pay-total-seats",
      "pay-total-machine",
      "pay-error",
      "org-back",
    ];
    const missing = declared.filter((id) => !SOURCE.includes(`"${id}"`));
    expect(missing, "the artifact declares these and QA checks them by name").toEqual([]);
  });

  /**
   * **And the four that went, went with the thing they named.**
   *
   * Each is a removal rather than a rename, and each takes a state with it:
   * the one-row chooser, the Enterprise line, the empty machine step and
   * the out-of-stock mark. An id left behind would be a name QA still
   * checks for a thing that is not drawn.
   */
  it("and the four that were removed are absent, with what they named", () => {
    const code = source();
    for (const gone of ["plan-team", "plan-enterprise", "machines-none", "data-stock"]) {
      expect(code, `${gone} outlived the thing it named`).not.toContain(gone);
    }
    expect(code).not.toContain("NOTHING_TO_RENT");
    expect(code).not.toContain("NONE_RIGHT_NOW");
  });

  /**
   * **`org-back` keeps its id and loses its visible name.**
   *
   * It was the third control in a stack of three at the bottom of the
   * machine step, under a primary and an `.alt` that looks exactly like it.
   * In the card header it is a glyph of a different shape in a different
   * place, so it stops reading as a third answer to the question the step
   * is asking — and the bottom of that step is two controls of different
   * weight instead of three of the same.
   *
   * Its accessible name is still `BACK`, which is the half a screen reader
   * reads and the half that must not go with the pixels.
   */
  it("moves the way back into the card header", () => {
    const code = source();
    const header = code.slice(code.indexOf("function CardHeader("), code.indexOf("function Bad("));
    expect(header).toContain('data-testid="org-back"');
    expect(header).toContain("aria-label={copy.BACK}");
    expect(header).toContain("ChevronLeft");
    /* One of them, in one place, rather than one per step. */
    expect([...code.matchAll(/data-testid="org-back"/g)]).toHaveLength(1);
    /* And the bottom of the machine step is the primary and the skip, with
       nothing under them. */
    const step = code.slice(code.indexOf('{step === "machines" && ('), code.indexOf('{step === "card" && ('));
    expect(step).not.toContain("org-back");
    expect(step).not.toContain("copy.BACK");
  });

  /**
   * **`pay-hosted` is empty and present only while handing off.**
   *
   * The page it stands for is the provider's. The element exists so the
   * hand-off is a state a test can assert, and an element that were always
   * present would assert nothing.
   */
  it("mark the hand-off as its own state", () => {
    const code = SOURCE.replace(/\/\*[\s\S]*?\*\//g, "").replace(/^\s*\/\/.*$/gm, "");
    expect(code).toContain('{pay === "redirecting" && <span data-testid="pay-hosted" hidden />}');
  });
});

/* ── 6b · How many steps there are, and when that is decided ─────────── */

/**
 * **The indicator, on the component that draws it, reached directly.**
 *
 * These drove `Gate` twice and lost the route twice. First at
 * `/organisation/pay` with no memberships — the first-time purchase, who
 * reaches the onboarding — and then re-seeded as the unpaid administrator,
 * who reaches the onboarding now too: `Gate` mounts the flow for them, with
 * `orgId` seeded so step 1 is skipped rather than refused and the delete
 * escape on `pay`. There is no state left that routes here.
 *
 * **The claim is still the component's and the component is still live**, so
 * they are mounted directly rather than retired. `stepsOf` and
 * `anythingOfferable` are what they are about, and neither moved; what has
 * gone is a gate that can reach them, which is a fact about `Gate` and is
 * asserted there.
 *
 * Mounted on the paywall's own seeding — an `unpaid` organisation — because
 * that is the state the rest of this block's prose is written against:
 * step 1 is done, so the indicator reads *Step 2 of n*. The number after
 * *of* is what every one of these is about and it is unchanged.
 */
describe("the step count", () => {
  /** How many rules the indicator drew, and what it called itself. */
  const rules = (html: string) => [...html.matchAll(/<i data-on=/g)].length;
  const says = (html: string) => html.match(/aria-label="(Step \d of \d)"/)?.[1];


  /**
   * **No supplier: three steps, and machines are never mentioned.**
   *
   * `api::router_for` mounts the rented-machine routes only where the
   * installation has a supplier, so on one without, `GET
   * /api/v1/machines/shapes` is a 404 and not an empty list — the route is
   * not there. **Firetower Cloud is in that state today**, measured against
   * production: the catalogue 404s while `/organizations/for-me` answers
   * 401, which is the pair that tells *not mounted* from *mounted and
   * refusing me*.
   *
   * A step that was never offered needs no explanation.
   */
  it("draws three steps and never mentions machines", async () => {
    const html = await screen("no-supplier");
    expect(says(html)).toBe("Step 2 of 3");
    expect(rules(html), "the indicator drew a rule for a step that does not exist").toBe(3);
    /* **The step's own heading, not the bare word.** The seats step this
       now opens on draws a *Machines you own* row on the receipt, which is
       a different thing and a true one — so the assertion names the
       heading as an element's whole text, the way every other heading in
       this file is asserted. The step is what must not exist. */
    expect(html).not.toContain(`>${copy.MACHINES}<`);
    expect(html).not.toContain(copy.AGENTS_RUN_ON);
    expect(html).not.toContain(machines.NOTHING_TO_RENT);
    /* And the flow still works: this is the step the paywall's route opens
       on, with step 1 behind it — which is what made the organisation
       unpaid in the first place. */
    expect(html).toContain('data-step="2"');
    expect(html).toContain('data-state="resumed"');
  });

  /**
   * **An empty catalogue is now the same answer, and that is the owner's
   * change.**
   *
   * What shipped drew four steps and a third saying there was nothing to
   * rent, on the argument that an empty catalogue is a state and not a
   * skipped step. Reversed on instruction, and the two annotations agree
   * with each other: once out-of-stock rows are hidden, an
   * all-out-of-stock catalogue *is* an empty list, and drawing a step to
   * report a list that is only empty because this screen emptied it is a
   * step about nothing.
   *
   * What is lost is telling the two deployments apart from outside, which
   * was never something a customer could do.
   */
  it("draws three where the catalogue is merely empty", async () => {
    const html = await screen("empty");
    expect(says(html)).toBe("Step 2 of 3");
    expect(rules(html)).toBe(3);
    expect(html).not.toContain(machines.NOTHING_TO_RENT);
  });

  /**
   * **And a catalogue where everything is out of stock is the third way in
   * to the same answer**, which is the half that makes the two annotations
   * one decision rather than two.
   */
  it("draws three where every shape is out of stock", async () => {
    const html = await screen("all-out-of-stock");
    expect(says(html)).toBe("Step 2 of 3");
    expect(rules(html)).toBe(3);
  });

  /** And four where it has something to offer, which is the happy case. */
  it("draws four where there are shapes", async () => {
    const html = await screen("shapes");
    expect(says(html)).toBe("Step 2 of 4");
    expect(rules(html)).toBe(4);
  });

  /**
   * **Not proven absent is not absent**, and **a refused probe is not an
   * answer at all** — the two halves of what a failure means here, and they
   * mean opposite things.
   *
   * A 500, a timeout or a dropped connection from the ask that *can*
   * answer is a deployment that does rent machines and could not say so
   * this second. Dropping the step on one would make the shape of the flow
   * depend on a flaky request — somebody retrying a purchase would be
   * offered three steps and then four.
   *
   * A 403 is different and is the ordinary case: `may_rent` wants an
   * administrator and somebody walking this flow is in no organisation
   * until step 1 finishes. Reading it as *not proven absent* would latch
   * four steps at mount on every signup, and a catalogue that then came
   * back empty would leave a step 3 with no rows on it.
   *
   * Asserted on the rule, because the second ask is only made after a press
   * and there is no DOM in this suite.
   */
  it("tells a failure that answers from one that has not been put yet", async () => {
    const { __test } = await import("~/ui/BuyOrganisation");
    const asked = (settled: "success" | "error" | "pending", error?: unknown, offered = 0) =>
      __test.anythingOfferable(true, { settled, error, offered });

    /* Settled, and it could not say: the step stays. */
    for (const refusal of [{ status: 500 }, { status: 502 }, { status: 504 }, new Error("network")]) {
      expect(asked("error", refusal), `${JSON.stringify(refusal)} dropped the step`).toBe(true);
    }
    /* Settled, and the routes are not there. */
    expect(asked("error", { status: 404 })).toBe(false);
    /* Settled, and it answered. */
    expect(asked("success", undefined, 2)).toBe(true);
    expect(asked("success", undefined, 0)).toBe(false);
    /* Not settled: no answer, and no guess. */
    expect(asked("pending"), "a question in flight was answered anyway").toBeNull();
    /* And no supplier is decided without waiting for anything. */
    expect(__test.anythingOfferable(false, { settled: "pending", offered: 0 })).toBe(false);
  });

  /**
   * **A probe that was refused leaves the count unknown**, which is the
   * render half of the rule above and the ordinary path through this flow.
   */
  it("draws no rules while the question has only been refused", async () => {
    const html = await screen("down");
    expect(rules(html), "the indicator guessed on a refusal").toBe(0);
    expect(says(html)).toBeUndefined();
  });

  /**
   * **Before anything has answered, the indicator draws nothing and says
   * nothing — and holds its height.**
   *
   * This is the change. It used to guess four and correct itself, which is
   * a figure about how much is left changing on the screen before a charge.
   * The honest number of rules while the catalogue is in flight is none, so
   * none is what it draws; `.first .steps { min-height: 3px }` is what stops
   * that moving the card. Measured in WebKit at 390px: step 1 is 307px with
   * the rule whether the count is known or not, and 304px without it.
   */
  it("draws no rules at all until it knows, rather than guessing", async () => {
    const html = await screen("unasked");
    expect(rules(html), "the indicator guessed a number it did not have").toBe(0);
    expect(says(html), "a count was announced before it was known").toBeUndefined();
    /* The row is still there, so the space it will occupy is already held. */
    expect(html).toContain('class="steps mb-0 flex-1"');
    /* And the one place the flow waits on the answer waits rather than
       guessing. It is bounded, and it has had the whole of step 1. */
    expect(source()).toContain("disabled={offerable === null}");
  });

  /**
   * **The height is reserved in the stylesheet, which is the whole of this
   * work's stylesheet ask.**
   *
   * Read out of `styles.css` rather than asserted against a copy of it: a
   * copy would agree with itself for ever, and this rule is load-bearing in
   * a way nothing in the markup says.
   */
  it("reserves the indicator's height in the sheet", () => {
    const sheet = readFileSync(new URL("../styles.css", import.meta.url), "utf8");
    const rule = sheet.slice(sheet.indexOf(".first .steps {"));
    expect(rule.slice(0, rule.indexOf("}"))).toContain("min-height: 3px");
    /* Not a new token: it is `.first .steps i`'s own height, written on the
       parent. A rule that drifted from the children's height would hold the
       wrong amount of space. */
    const child = sheet.slice(sheet.indexOf(".first .steps i {"));
    expect(child.slice(0, child.indexOf("}"))).toContain("height: 3px");
  });

  /**
   * **404 and nothing else is *no supplier***, asserted on the rule rather
   * than on a render.
   *
   * This is the line the whole distinction rests on, and the mutation that
   * breaks it is a wider comparison: `catalogueError != null`, or
   * `status >= 400`, or reading `code === "NotFound"` — each of which turns
   * one flaky request into a flow that silently loses a step. Every status
   * a deployment with a supplier can answer with is named here.
   */
  it("reads only a 404 as no supplier", async () => {
    const { __test } = await import("~/ui/BuyOrganisation");
    expect(__test.rentsMachines({ status: 404 })).toBe(false);
    for (const other of [
      null,
      undefined,
      {},
      "x",
      new Error("network"),
      { status: 0 },
      { status: 400 },
      { status: 401 },
      { status: 403 },
      { status: 408 },
      { status: 500 },
      { status: 502 },
      { status: 504 },
      /* The code without the status: a refusal read by its words rather
         than by its number is the other way to get this wrong, and
         `supplier()` answers `NotFound` for a mounted route too. */
      { code: "NotFound" },
    ]) {
      expect(
        __test.rentsMachines(other),
        `${JSON.stringify(other)} was read as a deployment with no supplier`,
      ).toBe(true);
    }
  });

  /**
   * **A total and a map that disagree is how an indicator draws four rules
   * and lights the wrong one.** Both halves come from one function so that
   * they cannot, and both are asserted — a mutation that left the total at
   * four would leave *Step 3 of 4* on the last step of a three-step flow.
   *
   * And `null` is a third answer rather than a falsy fourth: *not yet
   * known* must not collapse into *three*.
   */
  it("numbers the steps it has, with no gap and no dead number", async () => {
    const { __test } = await import("~/ui/BuyOrganisation");

    const four = __test.stepsOf(true);
    expect(four.total).toBe(4);
    expect(four.number).toEqual({ organisation: 1, seats: 2, machines: 3, card: 4 });

    const three = __test.stepsOf(false);
    expect(three.total).toBe(3);
    const howMany = three.total ?? 0;
    expect(three.number.card, "the last step is numbered past the end of the indicator").toBe(3);
    expect(three.number.organisation).toBe(1);
    expect(three.number.seats).toBe(2);
    /* Every number the flow can draw is a rule the indicator drew. */
    for (const [step, n] of Object.entries(three.number)) {
      if (step === "machines") continue;
      expect(n, `${step} is numbered ${n} of ${howMany}`).toBeLessThanOrEqual(howMany);
    }

    const unknown = __test.stepsOf(null);
    expect(unknown.total, "not yet known was read as three").toBeNull();
  });

  /**
   * **The answer is latched the first time it settles, and this is the
   * actual guarantee.**
   *
   * The query moving to the component's mount and the indicator reserving
   * its height only make the unknown moment short and invisible. What stops
   * the number moving afterwards is that it is written once: a refetch, a
   * reconnect, a window regaining focus or stock arriving while somebody is
   * on step 2 all produce a fresh answer, and none of them may change how
   * many rules are on the screen.
   *
   * Read off the source, because a test with no DOM cannot refocus a window
   * — and because the mutation this is about is somebody deleting the
   * `if (settled.current === null)` guard and leaving everything else
   * right.
   */
  it("writes the answer once and never re-reads it", () => {
    const code = source();
    expect(code).toContain("const settled = useRef<boolean | null>(null);");
    expect(code).toContain("if (settled.current === null) {");
    expect(code).toContain("const offerable = settled.current;");
    expect(code).toContain("const { total: howManySteps, number: NUMBER } = stepsOf(offerable);");
    /* Written in exactly one place, which is what *once* means — and
       written from the rule above rather than from a condition spelled out
       again here, so the two cannot disagree. */
    expect([...code.matchAll(/settled\.current = /g)]).toHaveLength(1);
    expect(code).toContain("settled.current = anythingOfferable(rents, {");
    /* And the indicator is drawn from the latch rather than from whichever
       query answered last. */
    expect(code).not.toContain("stepsOf(rents)");
  });

  /**
   * **The query is in flight from the component's mount**, which is what
   * makes the unknown moment fall inside step 1 — the longest screen in the
   * flow, where somebody is typing an organisation name and an email
   * address.
   */
  it("asks the catalogue before anything is drawn", () => {
    const code = source();
    const body = code.slice(code.indexOf("export function BuyOrganisation("));
    const probe = body.indexOf("const probe = useListShapes(");
    const firstStep = body.indexOf('{step === "organisation" && (');
    expect(probe).toBeGreaterThan(-1);
    expect(probe, "the catalogue is asked for after the first screen is drawn").toBeLessThan(firstStep);
  });

  /**
   * **And the flow walks past the step rather than through it.**
   *
   * Read off the source, because reaching the seats step needs a press and
   * there is no DOM here. Both directions, because a forward route that
   * skipped and a back route that did not would strand somebody on a step
   * the indicator does not have.
   */
  it("walks past the step in both directions", () => {
    const code = source();
    expect(code).toContain('setStep(offerable ? "machines" : "card")');
    expect(code).toContain('setStep(offerable ? "machines" : "seats")');
  });
});

/* ── 7 · The machine step, which is step 3 of four ───────────────────── */

describe("the machines step", () => {
  /**
   * **The indicator counts the steps there are.**
   *
   * Pinned in *the step count* above; this is the step existing at all.
   */
  it("is a step of its own", () => {
    const code = source();
    expect(code).toContain('type Step = "organisation" | "seats" | "machines" | "card";');
    expect(code).toContain('{step === "machines" && (');
    expect(code).toContain("const { total: howManySteps, number: NUMBER } = stepsOf(offerable);");
    expect(code).toContain('setStep(offerable ? "machines" : "card")');
  });

  /**
   * **One kind, one term, and out of stock is not drawn.**
   *
   * Three rules in one function, each of which has a way of being wrong
   * that nothing else on the screen would show:
   *
   * * Apple hardware in a list drawn without a kind card is a machine at
   *   about eight times the price, chosen by somebody who read three rows as
   *   one ladder.
   * * A monthly shape is a price somebody cannot stop, and the step has no
   *   slot for `A_FULL_MONTH`. Offering one without its term is the
   *   expensive surprise in this feature.
   * * Out of stock is **removed**, which reverses the approved artifact on
   *   the owner's instruction. The argument it overturns is a property of
   *   the field rather than a preference — `inStock` under-reports, so every
   *   hidden row is a possible sale nobody is shown — and it is recorded
   *   where the filter is.
   */
  it("offers one kind, one term, and hides what is out of stock", async () => {
    const { __test } = await import("~/ui/BuyOrganisation");
    const shape = (over: Record<string, unknown> = {}) => ({
      code: "standard-4x16",
      cpus: 4,
      diskGb: 160,
      displayName: "4 vCPU · 16 GB",
      inStock: true,
      kind: "general",
      memoryMb: 16_384,
      pricePerMonth: { cents: 3200, currency: "USD" },
      region: "eu",
      term: "prorated",
      ...over,
    });

    const mac = shape({ code: "mac-m4-32", kind: "apple" });
    const monthly = shape({ code: "dedicated-16x64", term: "monthly" });
    const small = shape({ code: "standard-2x8" });
    const gone = shape({ code: "standard-8x32", inStock: false });

    const catalogue = [gone, mac, monthly, small];
    const offered = __test.offeredShapes(catalogue as never);

    expect(offered.map((s) => s.code)).toEqual(["standard-2x8"]);
    expect(offered.every((s) => s.inStock)).toBe(true);
    /* **And the catalogue's own array is not reordered under the cache that
       holds it.** The `sort` that used to put in-stock first is gone with
       the rows it ordered, and nothing replaced it: the catalogue's order is
       the order it is offered in. */
    expect(catalogue.map((s) => s.code)).toEqual([
      "standard-8x32",
      "mac-m4-32",
      "dedicated-16x64",
      "standard-2x8",
    ]);
    /* Scoped to the function rather than the file: a sort somewhere else in
       this component later is not this assertion's business, and a guard
       that fails for a reason it does not name is one people learn to
       ignore. */
    const code = source();
    const fn = code.slice(code.indexOf("export function offeredShapes("));
    expect(fn.slice(0, fn.indexOf("\n}")), "the in-stock sort came back").not.toContain(".sort(");
  });

  /**
   * **Nothing is chosen for somebody**, and nothing counts down.
   *
   * No ceiling is drawn anywhere in this flow: `maxMachines` is 5 on Team
   * and nothing enforces it, so `left(n)` stays in `machines-copy.ts`
   * undrawn. A ceiling the server will not hold is one a customer discovers
   * by renting a sixth.
   */
  it("draws no ceiling and no count", () => {
    const code = source();
    expect(code).not.toContain("machines.left");
    expect(code).not.toContain("maxMachines");
    expect(code).not.toContain("A_FULL_MONTH");
    expect(code).not.toContain("LINUX_FOR");
    /* And the forward control is dead until a row is pressed, which with
       the skip beside it is the whole of how the step says it is optional.
       Nothing on the screen says so in a sentence. */
    expect(code).toContain("disabled={!shape}");
  });

  /**
   * **The empty step is gone, and so is the branch that drew it.**
   *
   * There is no `nothingToRent` left to be wrong about: a catalogue with
   * nothing offerable is not a step, so the step has one shape rather than
   * two. The condition that used to tell an empty catalogue from a slow one
   * is now the latch, which answers the same question once instead of on
   * every render.
   */
  it("has one shape rather than an empty one and a full one", () => {
    const code = source();
    expect(code).not.toContain("nothingToRent");
    expect(code).not.toContain("machines-none");
    expect(code).not.toContain("catalogue-empty");
    /* The list, the heading and the sentence are unconditional on the step,
       because the step only exists when there is something in them. */
    const step = code.slice(code.indexOf('{step === "machines" && ('), code.indexOf('{step === "card" && ('));
    expect(step).toContain("<p>{copy.AGENTS_RUN_ON}</p>");
    expect(step).toContain('data-testid="machines-list"');
  });

  /**
   * **A choice between three things is a radiogroup, and a radiogroup moves
   * under the arrow keys.**
   *
   * Markup that claims the role without the behaviour is the worse of the
   * two options — a screen reader announces *radio group, 3 items* and then
   * the keys that are supposed to work do not. Driven in WebKit against the
   * built bundle rather than asserted here, where there is no DOM: arrowing
   * moves focus and selects, wraps both ways, and a second press on the
   * chosen row clears it.
   */
  it("moves between the rows under the arrow keys", () => {
    const code = source();
    expect(code).toContain("onKeyDown={moveBetweenRows}");
    expect(code).toContain("{ ArrowDown: 1, ArrowRight: 1, ArrowUp: -1, ArrowLeft: -1 }");
    /* Moving selects and never clears, which is the radiogroup's own rule.
       Clearing is what a second press on the row itself is for, and that is
       the one place the toggle lives. */
    expect(code).toContain('if (to.getAttribute("aria-checked") !== "true") to.click();');
    expect([...code.matchAll(/at === s\.code \? null : s\.code/g)]).toHaveLength(1);
  });

  /**
   * **The skip states the choice rather than declining the offer**, and it
   * is the only control in the flow that points at the free row on the card
   * before it.
   *
   * The card leads with *Machines you own · Unlimited* and this is the
   * button for the person that is true of. `machines-skip` keeps its id, so
   * an engineer's diff on that control is copy only.
   */
  it("names the machine somebody already has", () => {
    expect(copy.OWN_MACHINE).toBe("I will use my own machine");
    const code = source();
    expect(code).toContain('data-testid="machines-skip"');
    expect(code).toContain("{copy.OWN_MACHINE}");
    expect(code).not.toContain("NOT_NOW");
    /* And it is live from the moment the step is drawn, while Continue is
       not. That pair is the whole of how the step says it is optional. */
    const skip = code.slice(code.indexOf('data-testid="machines-skip"'));
    expect(skip.slice(0, skip.indexOf("</button>"))).not.toContain("disabled");
  });

  /**
   * **The step can never be a dead end, and that is the latch's safety
   * net.**
   *
   * The count is written once and never re-read, which is the guarantee —
   * but it means the step can outlive the rows that justified it. A
   * catalogue that settles with two shapes latches four steps, and a
   * refetch two minutes later can empty it: stock ran out while somebody
   * was choosing a seat count. The step is then drawn with no rows, and
   * `Continue` can never enable because there is nothing to choose.
   *
   * **So the skip is unconditional**, outside every branch. It was wrapped
   * in `{!nothingToRent && (…)}` when an empty catalogue had a step of its
   * own; with that branch gone, nothing may put it back behind a condition.
   * The alternative to the latch is a step count that moves under somebody
   * on the screen before a charge, which is the thing this whole section
   * refuses — so the honest cost is an occasional empty list, and the thing
   * that must hold is that it is still possible to leave.
   */
  it("always leaves a way off the step, whatever the catalogue did next", () => {
    const code = source();
    const step = code.slice(code.indexOf('{step === "machines" && ('), code.indexOf('{step === "card" && ('));
    const skipAt = step.indexOf('data-testid="machines-skip"');
    expect(skipAt).toBeGreaterThan(-1);
    /* Nothing between the step opening and the skip opens a conditional
       that could hide it. `&&` and a ternary are the two ways this file
       makes an element optional. */
    const button = step.slice(step.lastIndexOf("<button", skipAt), skipAt);
    expect(button, "the skip was put back behind a condition").not.toContain("&&");
    expect(step).not.toContain("{!nothingToRent && (");
    /* The one control that *is* conditional is Continue, and it is
       conditional on a choice rather than on the catalogue. */
    expect(step).toContain("disabled={!shape}");
  });

  /**
   * **`CHARGED_ONCE_READY` is deleted from this step, and the money fact
   * survives one screen later.**
   *
   * Nothing is charged at this step at all: the lease opens after the
   * subscription is recorded. Step 4 draws the machine row as
   * `onceItIsReady(price)`, which puts the rule on the figure it is about,
   * beside the charge, at the moment money is committed.
   *
   * **Which makes that row load-bearing.** If `pay-total-machine` stops
   * drawing `onceItIsReady`, the fact is gone from the product and this
   * deletion becomes a real loss. That is what this asserts, and it is the
   * reason this test exists rather than a comment.
   */
  it("says the charge rule once, on the screen where money is committed", () => {
    const code = source();
    const step = code.slice(code.indexOf('{step === "machines" && ('), code.indexOf('{step === "card" && ('));
    expect(step).not.toContain("CHARGED_ONCE_READY");
    /* And the one place it survives. */
    expect(code).toContain('data-testid="pay-total-machine"');
    expect(code).toContain("machines.onceItIsReady(pricePerMonth(chosenShape.pricePerMonth))");
    expect(machines.CHARGED_ONCE_READY).toBe("Charged once it is ready.");
  });

  /** Every word on the step is one the product already had. */
  it("writes no string of its own", () => {
    expect(copy.MACHINES).toBe("Machines");
    expect(copy.AGENTS_RUN_ON).toBe(
      "Agents run on a machine. Rent one now, or connect your own later.",
    );
    expect(copy.specsOf("ARM", 8, "16 GB", "160 GB")).toBe(
      "ARM · 8 vCPU · 16 GB · 160 GB disk",
    );
    /* A catalogue that does not say its architecture draws no architecture,
       rather than the line claiming an x86 nothing checked. */
    expect(copy.specsOf(null, 8, "16 GB", "160 GB")).toBe("8 vCPU · 16 GB · 160 GB disk");
    expect(machines.onceItIsReady("$32/mo")).toBe("$32/mo, once it is ready");
  });
});

/* ── 8 · What the summary says, now that it is one ───────────────────── */

describe("the last step", () => {
  /**
   * **It stops naming an act it does not perform.**
   *
   * The screen draws no card field in any state and redirects to the
   * provider; *Add a card* was accurate for the `setup`-mode Checkout this
   * was designed as, and Stripe refuses two of the options the owner settled
   * in that mode. The heading is a leftover from a model that no longer
   * exists.
   *
   * The id does not move with the string, so a test asserting on
   * `pay-state` is unaffected and one asserting on the words changes.
   */
  it("names what is under it", () => {
    expect(copy.WHAT_YOU_ARE_BUYING).toBe("What you're buying");
    const code = source();
    expect(code).toContain("copy.WHAT_YOU_ARE_BUYING");
    expect(code).not.toContain("ADD_A_CARD");
    expect(code).toContain('<h1 data-testid="pay-state">');
  });

  /**
   * **Two charges on two clocks, and one sentence between them.**
   *
   * The artifact proposed a second — *The machine is charged once it is
   * ready.* — and it is deliberately never written: `onceItIsReady` puts
   * that rule on the machine row's own figure, so `$45 is charged today.`
   * needs no clause saying which charge it means. A sentence deleted by
   * moving a figure.
   *
   * **And this row is now the only place the fact is said.** The machine
   * step carried `CHARGED_ONCE_READY` and no longer does, so if this stops
   * drawing `onceItIsReady` the fact is gone from the product.
   */
  it("puts the machine's charge rule on the machine's own figure", () => {
    const code = source();
    expect(code).toContain("machines.onceItIsReady(pricePerMonth(chosenShape.pricePerMonth))");
    expect(code).not.toContain("MACHINE_ONCE_READY");
    /* And the money line that survives the edit is still there, and still
       absent while the payment is being recorded. */
    expect(code).toContain("copy.chargedToday(money(total))");
    expect(code).toContain('{pay !== "finishing" && (');
  });
});

/* ── 9 · The hand-off, which now carries one more thing ──────────────── */

describe("the held purchase", () => {
  /**
   * **A value written before this change must read as *none chosen*.**
   *
   * The most expensive failure available here: somebody is mid-purchase at
   * the provider when this build deploys, comes back with
   * `{ orgId, name, seats }` and no `shape`, and a reader that refused it
   * would strand a payment that has already been taken.
   */
  it("reads one written by a build that had no machine step", async () => {
    const { __test } = await import("~/ui/BuyOrganisation");
    const older = __test.heldFrom(JSON.stringify({ orgId: "o_acme", name: "Acme", seats: 3 }));
    expect(older).toEqual({ orgId: "o_acme", name: "Acme", seats: 3 });
    expect(older?.shape ?? null).toBeNull();
  });

  /** And one written by this build carries the shape across. */
  it("carries the chosen shape across the hand-off", async () => {
    const { __test } = await import("~/ui/BuyOrganisation");
    expect(
      __test.heldFrom(
        JSON.stringify({ orgId: "o_acme", name: "Acme", seats: 3, shape: "standard-4x16" }),
      ),
    ).toEqual({ orgId: "o_acme", name: "Acme", seats: 3, shape: "standard-4x16" });

    /* **The write site, pinned on the source.** There is one place the blob
       is written and this is the only check that it writes what the reader
       expects — the reader is a pure function and would go on passing over a
       hand-off that stopped including the shape.

       Re-pointed when the onboarding added `...carry`: the four keys are
       still named here, so dropping one is still red, and `carry` is what
       the step below is about. */
    const code = bare(PURCHASE);
    expect(code).toContain("JSON.stringify({ orgId, name, seats, shape, ...carry } satisfies Held)");
    /* **Written before the browser leaves**, which is the half that cannot
       be driven here: anything after `assign` may never run. */
    expect(code.indexOf("sessionStorage.setItem")).toBeLessThan(
      code.indexOf("window.location.assign"),
    );
  });

  /**
   * **The two keys the onboarding added, and the blob that predates them.**
   *
   * Whether they chose their own computer, and what the machine they chose
   * is called, are answered before `pay` and read after it, so they have to
   * cross the provider. The tolerance is `shape`'s and for `shape`'s reason:
   * somebody mid-purchase when this deploys comes back without either, and
   * absent has to mean *a Firetower machine* and *unnamed* rather than a
   * broken screen over a payment already taken.
   *
   * **There was a third, `ask`, and it is gone with the step that asked for
   * it.** A blob still carrying one is the same case as a blob written
   * before the key existed, from the other side: it is spread through and
   * nothing reads it. Refusing a paid-for purchase over an extra key would
   * be the expensive answer to a cosmetic difference.
   */
  it("carries the own-computer choice and the machine's name, and reads a blob with neither", async () => {
    const { __test } = await import("~/ui/BuyOrganisation");
    expect(
      __test.heldFrom(
        JSON.stringify({
          orgId: "o_acme",
          name: "Acme",
          seats: 3,
          shape: "standard-4x16",
          size: "Standard",
          own: true,
        }),
      ),
    ).toEqual({
      orgId: "o_acme",
      name: "Acme",
      seats: 3,
      shape: "standard-4x16",
      size: "Standard",
      own: true,
    });

    /* The blob written before either existed. Both absent, nothing refused. */
    const older = __test.heldFrom(JSON.stringify({ orgId: "o_acme", name: "Acme", seats: 3 }));
    expect(older?.size).toBeUndefined();
    expect(older?.own).toBeUndefined();
    expect(older?.orgId).toBe("o_acme");

    /* And the blob written by the build before `task` was deleted. The
       purchase still reads; the key is simply never looked at. */
    const withAJob = __test.heldFrom(
      JSON.stringify({ orgId: "o_acme", name: "Acme", seats: 3, ask: "Find a failing test" }),
    );
    expect(withAJob?.orgId).toBe("o_acme");
    expect(withAJob?.seats).toBe(3);
  });

  /**
   * **A wrong type is dropped to absent, not carried and not refused.**
   *
   * `own` is spent rather than displayed: it decides how many steps the
   * flow has, and `JSON.parse` answers `any`, so the string `"false"` —
   * which is truthy — would put somebody on the seven-step path having
   * chosen the six-step one. `size` is only drawn, and is narrowed with it
   * because one key narrowed and one trusted is the inconsistency somebody
   * copies.
   *
   * Neither is worth refusing a paid-for purchase over, which is what the
   * last cases hold: the purchase still reads, with the bad key gone.
   */
  it("drops a held choice or name of the wrong type without losing the purchase", async () => {
    const { __test } = await import("~/ui/BuyOrganisation");
    const base = { orgId: "o_acme", name: "Acme", seats: 3 };

    const badSize = __test.heldFrom(JSON.stringify({ ...base, size: 7 }));
    expect(badSize?.size).toBeUndefined();
    expect(badSize?.orgId).toBe("o_acme");

    const badOwn = __test.heldFrom(JSON.stringify({ ...base, own: "false" }));
    expect(badOwn?.own).toBeUndefined();
    expect(badOwn?.orgId).toBe("o_acme");

    /* The control: the right types do survive, so the two above are about
       the type and not about the keys being dropped wholesale. */
    const good = __test.heldFrom(JSON.stringify({ ...base, size: "Standard", own: false }));
    expect(good?.size).toBe("Standard");
    expect(good?.own).toBe(false);
  });

  /**
   * **And nothing else is a purchase to finish.**
   *
   * The control on the tolerance above: *missing `shape`* is an older build
   * and is read; *missing `orgId`* or *not JSON at all* is somebody who
   * arrived another way, and recording a payment for them would be recording
   * one that may not exist.
   */
  it("refuses anything that is not one", async () => {
    const { __test } = await import("~/ui/BuyOrganisation");
    for (const raw of [
      null,
      "",
      "{",
      "null",
      '"a string"',
      JSON.stringify({ name: "Acme", seats: 3 }),
      JSON.stringify({ orgId: "o_acme", name: "Acme" }),
      JSON.stringify({ orgId: 7, name: "Acme", seats: 3 }),
    ]) {
      expect(__test.heldFrom(raw), `${raw} was read as a purchase`).toBeNull();
    }
  });

  /**
   * **The lease is opened after the subscription is recorded, and a lease
   * that fails does not fail the purchase.**
   *
   * A machine asked for before the subscription exists would belong to an
   * organisation that may never be paid for — which is why the shape travels
   * through `sessionStorage` at all. And once the card has been charged,
   * turning a refused lease into a refusal on this screen would tell
   * somebody their payment went wrong when it did not. Nothing is charged
   * for a machine that was never made.
   */
  it("rents after it records, and does not fail the purchase if it cannot", () => {
    const code = bare(PURCHASE);
    const recorded = code.indexOf("await record(");
    const rented = code.indexOf("rent({ data: { shape } })");
    expect(recorded).toBeGreaterThan(-1);
    expect(rented).toBeGreaterThan(recorded);
    expect(code).toContain("if (shape) await rent({ data: { shape } }).catch(() => undefined);");
    /* And the blob is cleared only once the subscription is recorded, so a
       failure leaves the purchase finishable rather than lost. */
    expect(code.indexOf("sessionStorage.removeItem")).toBeGreaterThan(recorded);
    /* And the two refusals that *are* about the payment are still decided in
       one place, which the suite above holds to one `=== 402`. **Still this
       component's**: `purchase.ts` throws, and which of the five payment
       states a throw becomes is the screen's decision rather than the
       sequence's. */
    expect([...source().matchAll(/setPay\(outcomeOf\(/g)]).toHaveLength(2);
  });
});

/**
 * The component's source with its prose taken out.
 *
 * Several of the assertions above are about code that cannot be driven here
 * — there is no DOM in this suite — and a comment quoting a string would
 * otherwise answer a question about what the component *does*.
 */
function source(): string {
  return bare(SOURCE);
}

/** Any module's source with its prose taken out, for the same reason. */
function bare(text: string): string {
  return text.replace(/\/\*[\s\S]*?\*\//g, "").replace(/^\s*\/\/.*$/gm, "");
}


/* ── 6 · Coming back to an organisation that was never paid for ───────── */

/**
 * **The state this whole change exists for**, on the client side.
 *
 * Step 1 writes the organisation and the membership, so somebody who leaves
 * the flow there — or just reloads — is a full member of an organisation
 * nobody has paid for. The server now refuses every request in it
 * (`crate::billing::paywall`), and this is what the person sees instead of a
 * wall of refusals.
 *
 * **The server is the paywall and this is cosmetic**, which is worth
 * remembering while reading these: a build with every one of these tests
 * deleted still cannot use Firetower Cloud for nothing. What it would have
 * is a broken screen.
 */
describe("an organisation that was never paid for", () => {
  const MEMBER = { id: "o_acme", name: "Acme Probe", role: "member" };
  /**
   * **What `Gate` draws when this gate does not fire, in this cache.**
   *
   * It was the setup wizard — `${WESTLABS} is set up` — because this cache
   * seeds `/setup` as `completed: false` with the installation named, and
   * T10 makes that screen unreachable on a deployment that sells
   * organisations. What is left is **the product**: somebody who already
   * has an organisation does not need one, so neither the buy flow nor the
   * onboarding is theirs, and the honest answer is to let them in.
   *
   * The assertion each case makes is the one it always made — *not the buy
   * flow*; this is only what *instead* turned out to be.
   */
  const ORDINARY = 'data-testid="the-work"';

  /**
   * **The onboarding, opened on the organisation that already exists.**
   *
   * This drew `BuyOrganisation` at its seat step, because the flow could
   * not take this person: walking them forward reached **Continue to
   * Stripe**, which calls `POST /organizations/for-me`, which answers
   * *409 Conflict, you already have an organisation*. `resume.ts` takes an
   * `unpaid` organisation now and seeds `orgId` and `org` from it, so step
   * 1 is **skipped** rather than refused, and `pay` carries the delete
   * escape that person is owed. Both were the conditions `Gate`'s note set
   * for moving them, and both are met.
   *
   * **The step is `where`, and that is not the organisation step being
   * drawn again.** There is no organisation step in this flow — the name
   * lives on `pay`, beside the money — and what is still owed is the
   * machine, which `where` is. The old flow made the same distinction the
   * other way round: it opened at `seats` with `machines` still ahead.
   *
   * What must not be drawn is what it always was: not the work, which the
   * server is refusing request by request, and not the wizard.
   */
  it("opens the onboarding on the organisation that was never paid for", async () => {
    const html = await at("#/", { orgs: [ACME], mustSubscribe: true });
    expect(html).toContain('data-testid="onboarding"');
    expect(html).toContain('data-step="where"');
    /* And not the screen it replaced, at any step of it. */
    expect(html).not.toContain('data-testid="org-step"');
    expect(html).not.toContain('data-testid="seats-count"');
    expect(html).not.toContain('data-testid="the-work"');
    expect(html).not.toContain("is set up");
  });

  /**
   * **And it knows which organisation**, which is the half that makes it a
   * resume rather than a first purchase drawn at the wrong person.
   *
   * Off the gate's own render, because there is no DOM here to walk to
   * `pay` with: what has to be true is that `Gate` hands the flow the
   * organisation `useGate` named, and that the flow spends it on the
   * answers. `resume.test.ts` asserts the seeding itself and
   * `skips-the-organisation.test.tsx` drives the whole walk to the wire.
   */
  it("hands the flow the organisation rather than letting it ask for one", () => {
    const gate = bare(readFileSync(new URL("./Gate.tsx", import.meta.url), "utf8"));
    expect(gate).toMatch(/<Flow[\s\S]*?unpaid=\{unpaid\}/);
    const flow = bare(readFileSync(new URL("./onboarding/Flow.tsx", import.meta.url), "utf8"));
    /* Into the one decision that places a browser, beside the three facts
       that were already there. */
    expect(flow).toMatch(/openingAt\(\{[\s\S]*?unpaid,/);
    /* And the call it skips is skipped rather than guarded after the fact. */
    expect(flow).toContain("answers.orgId ||");
  });

  /**
   * **At whatever address they were on.** This is a state somebody is in
   * rather than a place they were sent to, so it is not conditioned on the
   * path — otherwise a reload onto a deep link lands in the product, which
   * is the state the server is already refusing.
   */
  it("is drawn wherever they opened the app", async () => {
    for (const where of ["#/", "#/sessions/abc", "#/configuration/machines"]) {
      const html = await at(where, { orgs: [ACME], mustSubscribe: true });
      expect(html, `${where} did not draw the onboarding`).toContain('data-step="where"');
    }
  });

  /**
   * **`/account` is left out**, as it is for the two doors either side of
   * this one in `Gate`. Signing out and forgetting the server live there,
   * and both are legitimate answers to being stuck — a gate with no way
   * past it and no way out of it is a trap.
   */
  it("leaves the account page reachable", async () => {
    const html = await at("#/account", { orgs: [ACME], mustSubscribe: true });
    expect(html).not.toContain('data-testid="onboarding"');
    expect(html).toContain('data-testid="the-work"');
  });

  /**
   * **And `/schedules` is left out too, which is the second address and the
   * one that had to be argued for.**
   *
   * An organisation whose subscription lapsed keeps its schedules, and the
   * clock refuses to fire them. The server opens exactly three routes for
   * that person from behind the paywall — the list, one schedule and the
   * delete, in `auth::a_schedule_route_while_unpaid` — and **those three
   * reached nobody**, because this branch held them here on every path but
   * `/account`. The capability existed and no human could get to it, which
   * is a hole an API test cannot see.
   *
   * Asserted on the work being drawn rather than on the flow being absent:
   * *not the buy flow* is also true of a blank screen, and a blank screen is
   * what the hold in front of this branch produces.
   */
  it("leaves the schedules screen reachable", async () => {
    for (const where of ["#/schedules", "#/schedules/s_1", "#/schedules/runs"]) {
      const html = await at(where, { orgs: [ACME], mustSubscribe: true });
      expect(html, `${where} drew the payment screen`).not.toContain('data-testid="onboarding"');
      expect(html, `${where} drew nothing`).toContain('data-testid="the-work"');
    }
  });

  /**
   * **And nothing else moved with it.**
   *
   * The control this opens is one prefix, and a prefix is exactly the shape
   * that quietly covers more than it was meant to. These are the addresses
   * that must still be the buy flow, including the two that start with the
   * same letters — so `/schedulesomething` cannot be reached by relaxing the
   * match, and `/sessions` cannot be reached by relaxing the branch.
   */
  it("still draws the payment screen everywhere else", async () => {
    for (const where of [
      "#/",
      "#/sessions/abc",
      "#/configuration/machines",
      "#/projects",
      /* **The neighbour that shares the first ten letters.** This case was
         claimed in a comment here and never run, and when QA ran it it
         failed: the term was `startsWith("/schedules")`, which this
         satisfies. Nothing was permitted by it — `Routes` matches the same
         prefix and the server's allowlist is a separate decision — but a
         sentence asserting a distinction that nothing checked is the shape
         this whole change is about. */
      "#/schedulesomething",
    ]) {
      const html = await at(where, { orgs: [ACME], mustSubscribe: true });
      expect(html, `${where} escaped the paywall`).toContain('data-step="where"');
    }
  });

  /**
   * **Step 1's answer is filled in.**
   *
   * Somebody who steps back from seats to the first screen finds the name of
   * the organisation that exists rather than an empty field — which is what
   * the approved artifact asks for: *step 2, with step 1's rule already
   * filled*. Asserted as the value of the input, because a component handed
   * the name and drawing it nowhere is the failure this is about.
   */
  it("carries the organisation's name back to the first step", () => {
    /* Off the source, which is this suite's arrangement for anything a
       press reaches: there is no DOM here, so the first step of an unpaid
       flow cannot be navigated to. What has to be true is that `name` and
       `org` are seeded from the organisation rather than left empty, and
       that the step itself is chosen from it. */
    const buy = SOURCE.replace(/\/\*[\s\S]*?\*\//g, "").replace(/^\s*\/\/.*$/gm, "");
    expect(buy, "the first step opens empty for somebody whose organisation exists")
      .toContain('useState(unpaid?.name ?? "")');
    expect(buy, "the flow does not know which organisation it is finishing")
      .toContain("returning ? { orgId: returning.orgId, name: returning.name } : unpaid");
    expect(buy, "the step is not chosen from it").toContain(
      'returning ? "card" : unpaid ? "seats" : "organisation"',
    );
  });

  /**
   * **A member who cannot pay is not sent to a screen that refuses them.**
   *
   * The payment page is behind `administered()` on the server, so an
   * ordinary member routed into this flow would reach the first button and
   * be told no. They get the product instead, refused request by request,
   * which is the honest state.
   *
   * **And it is a state the product cannot actually produce**: every route
   * that could add a second person to an organisation is behind the same
   * paywall, so an unpaid organisation has exactly one member and they
   * administer it. This is what happens if it is reached some other way, not
   * a journey anybody takes.
   */
  it("does not route a member who cannot pay into the payment flow", async () => {
    const html = await at("#/", { orgs: [MEMBER], mustSubscribe: true });
    expect(html).not.toContain('data-testid="org-step"');
    /* **And neither is the onboarding**, which is the half this case
       gained. A member cannot buy an organisation they are already in —
       `api::selling::register_my_organisation` refuses a single `member`
       membership — so routing them into the flow would be the same dead
       end wearing a different screen. They get the product, refused
       request by request, which is the honest state. */
    expect(html).not.toContain('data-testid="onboarding"');
    expect(html).toContain(ORDINARY);
  });

  /**
   * **A self-hoster never sees any of this**, which is the hardest rule in
   * the brief and is held on both sides.
   *
   * The server cannot send `mustSubscribe: true` without a Firetower Cloud
   * to ask — `billing::paywall::Paywall::nothing_is_sold` — so this is the
   * belt to that braces: even handed the field, a deployment with no
   * `billingUrl` draws the product. The two mechanisms are the same pair
   * `Gate`'s header already describes.
   */
  /**
   * **A colleague is let into the product, not walked into a purchase.**
   *
   * Seam B, and the one state the narrowing above did not cover.
   * `useGate().setup` is not role-scoped: a plain member of a cloud
   * organisation whose `/setup` says `completed: false` was mounted at
   * `task` and walked to `pay`, to buy an organisation they are already
   * in. `api::selling::register_my_organisation` refuses a single `member`
   * membership outright — no way forward, and the flow has no way out.
   *
   * **And it is the day-one state, not a corner.** §6 established that
   * `setup.completed` is only ever written by somebody pressing **Open
   * Firetower**, so every cloud organisation whose owner closed that tab
   * answers `completed: false` to every member of it. Every colleague in
   * one would have met this on their first sign-in after the release.
   *
   * Both halves here: not the flow, and not the self-hoster's finishing
   * screen either — which is what the same seeding used to produce.
   */
  it("lets a colleague in an organisation somebody else bought reach the product", async () => {
    const html = await at("#/", { orgs: [MEMBER] });
    expect(html).toContain('data-testid="the-work"');
    expect(html).not.toContain('data-testid="onboarding"');
    expect(html).not.toContain('data-testid="org-step"');
    expect(html).not.toContain("is set up");
  });

  /**
   * **And an administrator who has paid and not finished**, which is the
   * same shape from the other side: `for-me` would *heal* their
   * organisation rather than refuse it, and then send them to the provider
   * for a second subscription on one that already has one.
   */
  it("lets an administrator who already paid reach the product", async () => {
    const html = await at("#/", { orgs: [ACME], mustSubscribe: false });
    expect(html).toContain('data-testid="the-work"');
    expect(html).not.toContain('data-testid="onboarding"');
    expect(html).not.toContain("is set up");
  });

  /**
   * **The control on both.** The one person who does need an organisation
   * still gets the flow — otherwise the two above hold for a `Gate` that
   * had stopped mounting it at all.
   */
  it("still sends somebody with no organisation into the flow", async () => {
    const html = await at("#/");
    expect(html).toContain('data-testid="onboarding"');
    expect(html).not.toContain('data-testid="the-work"');
  });

  it("is never drawn on a deployment that sells nothing", async () => {
    const html = await at("#/", { orgs: [ACME], mustSubscribe: true, billingUrl: null });
    expect(html).not.toContain('data-testid="org-step"');
    /* **And not the onboarding either**, which is the half T10 added to
       this claim. A self-hoster gets the chain they have always had: this
       cache seeds `completed: false` with the installation named, so the
       screen below the gate is the wizard, exactly as before. */
    expect(html).not.toContain('data-testid="onboarding"');
    expect(html).toContain(`${WESTLABS} is set up`);
  });

  /**
   * **The control for the five above.** Nothing about this organisation is
   * different except that it has been paid for, and the product is drawn.
   *
   * Without it, every assertion in this block would hold against a build
   * that drew the buy flow for everybody, or one that drew it for nobody.
   */
  it("the control: a paid organisation gets the product", async () => {
    const html = await at("#/", { orgs: [ACME], mustSubscribe: false });
    expect(html).not.toContain('data-testid="org-step"');
    expect(html).toContain(ORDINARY);
    /* **And not the wizard either**, which is what this seeding used to
       produce and is §6's defect: *"{their own organisation} is set up"*
       over **Open Firetower**, drawn at somebody who has nothing to set
       up. It is unreachable on a deployment that sells organisations now,
       whether or not they ever finish the flow. */
    expect(html).not.toContain("is set up");
    expect(html).not.toContain('data-testid="onboarding"');
    /* The same with onboarding genuinely finished, which is the other end
       of §6 and the half this cache could not show while it seeded
       `completed: false` for every case. */
    const done = await at("#/", { orgs: [ACME], mustSubscribe: false, completed: true });
    expect(done).toContain('data-testid="the-work"');
    expect(done).not.toContain('data-testid="onboarding"');
    expect(done).not.toContain("is set up");
  });
});

/* ── 7 · The way out of the paywall ───────────────────────────────────────

   The owner, on the state this closes:

     When you have a subscription running, you cannot delete your
     organisation. But when you don't have a sub, you cannot access the
     product. So in the end, you can never delete your organisation.

   Both halves were real and they are fixed in two places. The server half
   is `api::selling::delete_my_organisation`, which refused while an
   organisation held a subscription and now ends it instead. This is the
   client half, which is a different fault with the same effect: the only
   delete control in the application is a pane under `#/configuration`, and
   `Gate` replaces every screen except `/account` with this one while an
   organisation is unpaid. So somebody who cancelled in order to delete
   found the button gone.

   **The API door was never shut.** `auth::require` has exempted
   `DELETE /api/v1/organizations/{orgId}` from the paywall since the gate
   was written, so a client that drew the control could always call it.
   Only the drawing was missing, which is why this is the whole of the
   client-side fix. */

/* ── the other thing they may still do with it ───────────────────────────
 *
 * Deleting the organisation is one exit. Taking the standing automation
 * down and keeping it is the other, and until this control existed it was
 * unreachable: `Gate` holds an unpaid administrator at this screen, and the
 * three schedule routes the server opens from behind the paywall had no
 * door in the interface. QA found it by driving a browser, which is the only
 * instrument that could — every one of those routes answers correctly to
 * `curl`. */

describe("seeing the schedules that are still standing", () => {
  const MEMBER = { id: "o_acme", name: "Acme Probe", role: "member" };

  /**
   * **The control is there, and it carries the count.**
   *
   * The count is the whole reason the label is not *See your schedules*:
   * somebody on a payment screen does not know there is automation left in
   * the organisation, and the number is the fact that makes the control
   * worth pressing. `standing.ts` holds the argument.
   */
  it("offers the schedules, counted", async () => {
    const html = await screen("unasked", 3);
    expect(html).toContain('data-testid="paywall-see-schedules"');
    expect(html).toContain("See your 3 schedules");
  });

  /** One is not "1 schedules". */
  it("says it in the singular for one", async () => {
    const html = await screen("unasked", 1);
    expect(html).toContain("See your schedule");
    expect(html).not.toContain("1 schedules");
  });

  /**
   * **Not drawn for somebody with nothing standing**, which is most of the
   * people who see this screen: they abandoned a purchase and never reached
   * the product. A control promising a list of nothing is worse than no
   * control.
   *
   * **This is the control on the two above**, and it is the one that makes
   * them mean something. Without it, a build that drew the button
   * unconditionally would pass every assertion in this block that matters.
   */
  it("is absent when there is nothing standing", async () => {
    const html = await screen("unasked", 0);
    expect(html).not.toContain('data-testid="paywall-see-schedules"');
    /* And the screen is otherwise unchanged — the delete exit is still
       there, so this is the one control missing rather than the block. */
    expect(html).toContain('data-testid="paywall-delete-organisation"');
  });

  /**
   * **And absent when the read has not answered.**
   *
   * *Could not ask* is not *there are none*, and the safe direction for a
   * read whose only job is to offer something extra is silence. A build
   * that treated an unanswered read as zero would be indistinguishable from
   * the one above; a build that treated it as *some* would draw *See your
   * NaN schedules*.
   */
  it("is absent while the count is unknown", async () => {
    const html = await screen("unasked", null);
    expect(html).not.toContain('data-testid="paywall-see-schedules"');
  });

  /**
   * **Nobody but the unpaid administrator sees it.**
   *
   * A member never reaches this screen — `unpaid` is null for anybody who
   * cannot pay — and somebody buying their first organisation has none. The
   * schedules are seeded in both cases, so what is being asserted is the
   * guard rather than an empty cache.
   */
  it("is not drawn for a member, or for a first purchase", async () => {
    for (const orgs of [[MEMBER], []]) {
      const html = await at("#/", { orgs, mustSubscribe: true, schedules: 3 });
      expect(html).not.toContain('data-testid="paywall-see-schedules"');
      /* And the onboarding's copy of the control is not drawn for them
         either, which is where this person's payment screen is now. */
      expect(html).not.toContain('data-testid="ob-see-schedules"');
    }
  });

  /**
   * **It goes to the screen `Gate` opened**, and to no other address.
   *
   * Driven off the source, as the press paths in this file are: there is no
   * DOM here. The address has to be the one the gate's prefix admits, or
   * the control lands somebody back on this screen.
   */
  it("routes to the schedules screen", () => {
    expect(source()).toContain('navigate("/schedules")');
  });
});

describe("deleting the organisation from the paywall", () => {
  /* The same organisation, held by somebody who does not administer it.
     Its own copy rather than the one in the block above, which is scoped to
     that `describe` — and the role is the only field that differs, because
     that is the only field the rule reads. */
  const MEMBER = { id: "o_acme", name: "Acme Probe", role: "member" };

  /**
   * **The control is there, and it names the organisation.**
   *
   * The assertion the ticket turns on. A bare *Delete* under a payment form
   * is the one word somebody should never press by accident, so the name is
   * in it — and the name is also what a QA pass compares against the pane's
   * own button, which reads identically.
   */
  it("offers the way out, named", async () => {
    const html = await screen("unasked");
    expect(html).toContain('data-testid="paywall-delete-organisation"');
    expect(html).toContain(`Delete ${ACME.name}`);
  });

  /**
   * **On every step, not just the one they land on.**
   *
   * `step` is a position in a purchase; wanting to stop paying is not one.
   * An exit that existed only on step 2 would vanish the moment somebody
   * pressed Continue to look at the price, which is a trap with an extra
   * step in front of it rather than no trap.
   *
   * Driven by source because there is no DOM to press Continue with — the
   * arrangement the rest of this file uses — and the control is placed
   * outside every `step === …` block, which is what makes it true of all of
   * them.
   */
  it("stays on the screen through the whole flow", () => {
    const code = source();
    /* Outside the step blocks: the guard is the organisation's state, not
       the position in the purchase. */
    expect(code).toContain("{unpaid && !returning && (");
    expect(code).not.toMatch(/step === "seats" && unpaid/);
  });

  /**
   * **Not for somebody who has just paid.**
   *
   * `returning` is a browser coming back from the provider with a charge
   * already made, waiting for it to be recorded. A delete control on that
   * screen destroys an organisation somebody has this minute paid for, and
   * `/organisation/paid` is a URL that can be reloaded, bookmarked or
   * landed on twice.
   */
  it("is not drawn over a payment that has just been made", async () => {
    const held = JSON.stringify({ orgId: ACME.id, name: ACME.name, seats: 3 });
    const html = await at("#/organisation/paid", {
      orgs: [ACME],
      mustSubscribe: true,
      held,
    });
    /* **The screen that records it is the flow's now**, because `Gate`
       keeps `/organisation/paid` as a term of its own and `Flow` resumes
       the held return — so a payment is recorded in one place whichever
       flow made it. The claim is unchanged and is about destruction: a
       delete control on a screen recording a charge somebody has this
       minute made would destroy the organisation they just paid for, and
       `/organisation/paid` is a URL that can be reloaded or landed on
       twice. The flow has no such control anywhere, which is stronger than
       not drawing it here. */
    expect(html).toContain('data-testid="onboarding"');
    expect(html).toContain('data-step="pay"');
    expect(html).not.toContain('data-testid="paywall-delete-organisation"');
    expect(html).not.toContain(`Delete ${ACME.name}`);
  });

  /**
   * **And not on the first-time purchase**, which has nothing to delete.
   *
   * Somebody at step 1 has no organisation yet. A delete control there
   * would be a destructive button with no object, and `Gate` points that
   * screen's *Back* at the no-organisation door, which is the way out that
   * is true for them.
   */
  it("is not drawn where there is no organisation yet", async () => {
    const html = await at("#/organisation/pay");
    /* Somebody with no organisation reaches the onboarding now, at its
       first step. A delete control there would be a destructive button
       with no object, which is what this case has always been about. */
    expect(html).toContain('data-step="where"');
    expect(html).not.toContain('data-testid="paywall-delete-organisation"');
  });

  /**
   * **An ordinary member is not offered it.**
   *
   * `useGate` answers `unpaid: null` for anybody who is not an
   * administrator of the organisation being looked at, because the payment
   * page is behind `administered()` on the server. The same `null` is what
   * removes this control, so there is one rule rather than two — and the
   * server refuses the delete again regardless.
   */
  it("is not offered to somebody who does not administer it", async () => {
    const html = await at("#/", { orgs: [MEMBER], mustSubscribe: true });
    expect(html).not.toContain('data-testid="paywall-delete-organisation"');
  });

  /**
   * **And a self-hoster sees none of this.**
   *
   * `billingUrl` null is a deployment with no Firetower Cloud: no paywall,
   * nothing sold, and `delete_my_organisation` not mounted at all. The
   * whole screen is absent, and with it the control — asserted here rather
   * than assumed, because this is the regression the house instructions
   * name first.
   */
  it("does not exist on a deployment that sells nothing", async () => {
    const html = await at("#/", { orgs: [ACME], mustSubscribe: true, billingUrl: null });
    expect(html).not.toContain('data-testid="paywall-delete-organisation"');
    expect(html).not.toContain('data-testid="org-step"');
  });
});
