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
 */
type Catalogue = "unasked" | "no-supplier" | "empty" | "shapes" | "down";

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
) {
  const c = new QueryClient({
    defaultOptions: { queries: { retry: false, refetchOnMount: false, retryOnMount: false } },
  });
  seedCatalogue(c, catalogue);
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
    completed: false,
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
  } = {},
) {
  vi.resetModules();
  stubWindow(hash, held);
  const [{ Gate }, { OrgProvider }] = await Promise.all([
    import("~/ui/Gate"),
    import("~/ui/orgs"),
  ]);
  return renderToStaticMarkup(
    <QueryClientProvider client={cache(billingUrl, orgs, catalogue, mustSubscribe)}>
      <OrgProvider backendId={BACKEND.id} reach="live">
        <Gate backend={BACKEND} onForgot={() => {}}>
          <main data-testid="the-work">the work</main>
        </Gate>
      </OrgProvider>
    </QueryClientProvider>,
  );
}

const SOURCE = readFileSync(new URL("./BuyOrganisation.tsx", import.meta.url), "utf8");

/* ── 1 · Step 1, which is where the flow starts ──────────────────────── */

describe("the first step", () => {
  it("is what the control routes to", async () => {
    const html = await at("#/organisation/pay");
    expect(html).toContain('data-testid="org-step"');
    expect(html).toContain('data-step="1"');
    expect(html).toContain(`>${copy.YOUR_ORGANISATION}<`);
    for (const id of ["org-name", "org-billing-email", "org-create"]) {
      expect(html, `${id} is missing`).toContain(`data-testid="${id}"`);
    }
    /* The door is gone: this is the same guard one step through, not a
       screen beside it. */
    expect(html).not.toContain('data-testid="org-unplaced"');
    expect(html).not.toContain('data-testid="the-work"');
  });

  /**
   * **The billing address is pre-filled with the account's own**, which is
   * the artifact's: *it is pre-filled with the account's own address and may
   * be changed*.
   *
   * Asserted as the value of the field rather than as a prop, because a
   * component handed the right address and drawing it nowhere is the failure
   * this is about.
   */
  it("offers the account's own address to bill", async () => {
    const html = await at("#/organisation/pay");
    expect(html).toMatch(/data-testid="org-billing-email"[\s\S]*?value="ana@acme\.com"/);
  });

  /** Nothing can be created until there is a name. */
  it("cannot continue with no name", async () => {
    const html = await at("#/organisation/pay");
    expect(html).toMatch(/data-testid="org-create"[^>]*disabled/);
    expect(html).toContain('data-state="empty"');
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
    expect(html).toContain('data-testid="org-step"');
    expect(html).not.toContain('data-testid="org-unplaced"');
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
    expect(html).toContain('data-step="1"');
    expect(html).not.toContain(copy.settingUp("Acme"));
  });

  /** While it is recording, the heading names the organisation. */
  it("names the organisation while it records the payment", async () => {
    const html = await at("#/organisation/paid", {
      held: JSON.stringify({ orgId: "o_acme", name: "Acme", seats: 3, shape: "standard-4x16" }),
    });
    expect(html).toContain(copy.settingUp("Acme"));
    expect(html).toContain('data-state="finishing"');
    /* **No money line while it is in flight.** The amount is about to be
       confirmed by the provider's own invoice, and showing *charged today*
       beside a spinner says it has already happened. */
    expect(html).not.toContain('data-testid="pay-today"');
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
    expect(html).toContain('data-testid="org-step"');
    expect(html).toContain(copy.settingUp(ACME.name));
    expect(html).not.toContain("Name this Firetower");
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

/* ── 4 · The seat count, and the ceiling it stops at ─────────────────── */

describe("the seats step", () => {
  /**
   * **The stepper stops at fifty**, which is `Subscribe.seats`' maximum on
   * the far side and is a product decision about when a purchase should be a
   * conversation instead.
   *
   * Asserted as the disabled control at the ceiling **and** as an enabled one
   * below it. Either alone passes against a build that disables the control
   * always or never, which is the same green for opposite reasons.
   *
   * Nothing new appears to explain the stop: the Enterprise line above
   * already says *More than 50 seats*, and that is the answer.
   */
  it("stops at the ceiling and says why above it", async () => {
    const { __test } = await import("~/ui/BuyOrganisation");
    expect(__test.MAX_SEATS).toBe(50);

    /* The Enterprise line is the explanation, and it names the same
       ceiling. A line that said a different number would leave a disabled
       **+** with nothing on screen explaining it. */
    expect(copy.enterpriseBody(__test.MAX_SEATS, "$1500")).toBe(
      "More than 50 seats. From $1500 a month.",
    );

    /* The rest off the source: the seats step is reached by pressing and
       there is no DOM here to press in. Both bounds, each named. */
    const buy = SOURCE.replace(/\/\*[\s\S]*?\*\//g, "").replace(/^\s*\/\/.*$/gm, "");
    expect(buy, "the + is not bounded by the ceiling").toContain(
      "disabled={seats >= MAX_SEATS}",
    );
    expect(buy, "the − is not bounded at one seat").toContain("disabled={seats <= 1}");
    expect(buy).toContain("Math.min(MAX_SEATS, n + 1)");
    expect(buy).toContain("Math.max(1, n - 1)");
    /* And the line that explains the stop is on the same screen as the stop,
       with its own id. */
    expect(buy).toContain('data-testid="plan-enterprise"');
    expect(buy).toContain("copy.enterpriseBody(MAX_SEATS");
  });

  /** One seat to start, and the total is the seat price. */
  it("starts at one seat", async () => {
    const { __test } = await import("~/ui/BuyOrganisation");
    expect(__test.TEAM.centsPerSeat).toBe(2500);
    const buy = SOURCE.replace(/\/\*[\s\S]*?\*\//g, "").replace(/^\s*\/\/.*$/gm, "");
    expect(buy, "the flow does not start at one seat").toContain(
      "useState(returning?.seats ?? 1)",
    );
    expect(copy.planSeats("Team", 1)).toBe("Team · 1 seat");
    expect(copy.planSeats("Team", 3)).toBe("Team · 3 seats");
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
    expect(__test.money(2500)).toBe("$25");
    expect(__test.money(7500)).toBe("$75");
    expect(__test.money(150_000)).toBe("$1500");
    /* **The case that is wrong by forty-five cents if the remainder is not
       padded**, and the one a mutation run showed was missing: five cents
       rendered as `.5` reads as fifty. */
    expect(__test.money(2505)).toBe("$25.05");
    expect(__test.money(2501)).toBe("$25.01");
    expect(__test.money(1)).toBe("$0.01");
    expect(__test.money(0)).toBe("$0");
    /* And a whole number keeps no trailing `.00`, which is what the screens
       beside this one do. */
    expect(__test.money(2500)).not.toContain(".");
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
   *
   * `plan-business` is **deliberately absent** and is asserted as absent:
   * the artifact draws two plans and the product owner's instruction is one.
   * Drawing it would be selling something this change cannot price.
   */
  it("are all still declared, and the one that is not is absent on purpose", () => {
    const declared = [
      "org-step",
      "org-name",
      "org-billing-email",
      "org-create",
      "org-error",
      "plan-team",
      "plan-enterprise",
      "seats-count",
      "seats-less",
      "seats-more",
      "seats-total",
      "machines-list",
      "machines-none",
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

    expect(
      SOURCE.includes('"plan-business"'),
      "Business is drawn, and this change prices one plan",
    ).toBe(false);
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

/* ── 6b · A deployment with no machine supplier at all ───────────────── */

describe("a deployment that rents no machines", () => {
  /** How many rules the indicator drew, and what it called itself. */
  const rules = (html: string) => [...html.matchAll(/<i data-on=/g)].length;
  const says = (html: string) => html.match(/aria-label="(Step 1 of \d)"/)?.[1];

  /**
   * **The step is not drawn, and the flow is three steps.**
   *
   * `api::router_for` mounts the rented-machine routes only where the
   * installation has a supplier, so on one without, `GET
   * /api/v1/machines/shapes` is a 404 and not an empty list — the route is
   * not there. **Firetower Cloud is in that state today**, measured against
   * production: the catalogue 404s while `/organizations/for-me` answers
   * 401, which is the pair that tells *not mounted* from *mounted and
   * refusing me*.
   *
   * So the indicator says three, draws three, and nothing anywhere mentions
   * a machine. A step that was never offered needs no explanation, and a
   * screen saying *there is nothing to rent* on a deployment that rents
   * nothing is an answer to a question nobody was asked.
   */
  it("draws three steps and never mentions machines", async () => {
    const html = await at("#/organisation/pay", { catalogue: "no-supplier" });
    expect(says(html)).toBe("Step 1 of 3");
    expect(rules(html), "the indicator drew a rule for a step that does not exist").toBe(3);
    expect(html).not.toContain(copy.MACHINES);
    expect(html).not.toContain(copy.AGENTS_RUN_ON);
    expect(html).not.toContain(machines.NOTHING_TO_RENT);
    /* And the flow still works: this is the ordinary first step. */
    expect(html).toContain('data-step="1"');
    expect(html).toContain(`>${copy.YOUR_ORGANISATION}<`);
  });

  /**
   * **The control, and it is the whole point of the pair.**
   *
   * A supplier that has published nothing is four steps and a third step
   * that says so. Without this assertion the one above passes against a
   * build that simply deleted the machine step.
   */
  it("still draws four where the catalogue is merely empty", async () => {
    const html = await at("#/organisation/pay", { catalogue: "empty" });
    expect(says(html)).toBe("Step 1 of 4");
    expect(rules(html)).toBe(4);
  });

  /** And four where it has something to offer, which is the happy case. */
  it("draws four where there are shapes", async () => {
    const html = await at("#/organisation/pay", { catalogue: "shapes" });
    expect(says(html)).toBe("Step 1 of 4");
    expect(rules(html)).toBe(4);
  });

  /**
   * **Not proven absent is not absent.**
   *
   * A 502, a timeout or a dropped connection is a deployment that does rent
   * machines and could not say so this second. Dropping the step on one
   * would make the shape of the flow depend on a flaky request — somebody
   * retrying a purchase would be offered three steps and then four — so the
   * step stays and the failure is drawn the way an empty catalogue is.
   */
  it("keeps the step when the question merely failed", async () => {
    const html = await at("#/organisation/pay", { catalogue: "down" });
    expect(says(html)).toBe("Step 1 of 4");
    expect(rules(html)).toBe(4);
  });

  /** And before the question has been answered at all, which is every
   *  first paint: the step is there until something says otherwise. */
  it("keeps the step before anything has answered", async () => {
    const html = await at("#/organisation/pay", { catalogue: "unasked" });
    expect(says(html)).toBe("Step 1 of 4");
    expect(rules(html)).toBe(4);
  });

  /**
   * **404 and nothing else**, asserted on the rule rather than on a render.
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
   */
  it("numbers the steps it has, with no gap and no dead number", async () => {
    const { __test } = await import("~/ui/BuyOrganisation");

    const four = __test.stepsOf(true);
    expect(four.total).toBe(4);
    expect(four.number).toEqual({ organisation: 1, seats: 2, machines: 3, card: 4 });

    const three = __test.stepsOf(false);
    expect(three.total).toBe(3);
    expect(three.number.card, "the last step is numbered past the end of the indicator").toBe(3);
    expect(three.number.organisation).toBe(1);
    expect(three.number.seats).toBe(2);
    /* Every number the flow can draw is a rule the indicator drew. */
    for (const [step, n] of Object.entries(three.number)) {
      if (step === "machines") continue;
      expect(n, `${step} is numbered ${n} of ${three.total}`).toBeLessThanOrEqual(three.total);
    }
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
    expect(code).toContain('setStep(rents ? "machines" : "card")');
    expect(code).toContain('setStep(rents ? "machines" : "seats")');
    /* And the empty-catalogue state cannot be reached without a supplier,
       which is what stops *no sizes to rent right now* being the answer on
       a deployment that rents nothing at all. */
    expect(code).toContain(
      "const nothingToRent = rents && !reading.isPending && offered.length === 0;",
    );
  });
});

/* ── 7 · The machine step, which is step 3 of four ───────────────────── */

describe("the machines step", () => {
  /**
   * **The indicator counts the steps there are.**
   *
   * It said *of 3* while the machine step was unbuilt, on the argument that
   * a *Step 2 of 4* over a flow with three steps is a lie about how much is
   * left on a screen where somebody is about to be charged. The step is
   * built, so where there is a supplier the total is four — and where there
   * is not, the same argument puts it back to three. Both are pinned in
   * *a deployment that rents no machines* above; this is the step existing
   * at all.
   */
  it("is a step of its own", () => {
    const code = source();
    expect(code).toContain('type Step = "organisation" | "seats" | "machines" | "card";');
    expect(code).toContain('{step === "machines" && (');
    expect(code).toContain("const { total: howManySteps, number: NUMBER } = stepsOf(rents);");
    /* The flow walks through it rather than past it, where there is one. */
    expect(code).toContain('setStep(rents ? "machines" : "card")');
    expect(code).not.toContain('<button onClick={() => setStep("card")} className="btn primary go">');
  });

  /**
   * **Every row the catalogue answers with, and no row it does not.**
   *
   * Three rules in one function, each of which has a way of being wrong that
   * nothing else on the screen would show:
   *
   * * Apple hardware in a list drawn without a kind card is a machine at
   *   about eight times the price, chosen by somebody who read three rows as
   *   one ladder.
   * * A monthly shape is a price somebody cannot stop, and the step draws
   *   one line under the rows — `CHARGED_ONCE_READY` — with no slot for
   *   `A_FULL_MONTH`. Offering one without its term is the expensive
   *   surprise in this feature.
   * * Out of stock **orders** the list and never empties it: the flag is
   *   documented as under-reporting, so a screen that hid a row on the
   *   strength of it would be hiding a machine that works.
   */
  it("offers one kind, one term, and hides nothing", async () => {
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

    expect(offered.map((s) => s.code)).toEqual(["standard-2x8", "standard-8x32"]);
    /* In stock first, and the one that is not is still there. */
    expect(offered.at(-1)?.inStock).toBe(false);
    /* **And the catalogue's own array is not reordered under the cache that
       holds it.** `sort` mutates, and the query cache hands out the array it
       is holding; a sort applied to it would reorder the Machines pane's
       list as a side effect of opening a signup step. */
    expect(catalogue.map((s) => s.code)).toEqual([
      "standard-8x32",
      "mac-m4-32",
      "dedicated-16x64",
      "standard-2x8",
    ]);
  });

  /**
   * **Nothing is chosen for somebody**, and nothing counts down.
   *
   * No ceiling is drawn anywhere in this flow: `maxMachines` is 5 on Team
   * and 30 on Business and nothing enforces either, so `left(n)` stays in
   * `machines-copy.ts` undrawn. A ceiling the server will not hold is one a
   * customer discovers by renting a sixth.
   */
  it("draws no ceiling and no count", () => {
    const code = source();
    expect(code).not.toContain("machines.left");
    expect(code).not.toContain("maxMachines");
    expect(code).not.toContain("A_FULL_MONTH");
    expect(code).not.toContain("LINUX_FOR");
    /* And the forward control is dead until a row is pressed, which with
       **Not now** beside it is the whole of how the step says it is
       optional. Nothing on the screen says so in a sentence. */
    expect(code).toContain("disabled={!nothingToRent && !shape}");
  });

  /**
   * **An empty catalogue is a state, not a failure, and not a skipped
   * step.**
   *
   * Firetower Cloud publishes nothing while stock is being arranged. The
   * indicator may not say four and deliver three on the screen before a
   * charge, so the step draws — with *Continue* rather than *Not now*,
   * because *not now* is a word for declining something offered and nothing
   * is offered.
   *
   * And it is told apart from a **slow** catalogue: `machines-list` is
   * absent only when the catalogue has settled empty, which is the whole of
   * how a test tells the two apart.
   */
  it("draws an empty catalogue rather than skipping it", () => {
    const code = source();
    expect(code).toContain(
      "const nothingToRent = rents && !reading.isPending && offered.length === 0;",
    );
    expect(code).toContain('<p data-testid="machines-none">{machines.NOTHING_TO_RENT}</p>');
    /* No list and no skip where there is nothing to decline, and no
       `AGENTS_RUN_ON`: *Rent one now* is false when there is nothing to
       rent. */
    expect(code).toContain("{!nothingToRent && (");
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
    expect(code).toContain('{ ArrowDown: 1, ArrowRight: 1, ArrowUp: -1, ArrowLeft: -1 }');
    /* Moving selects and never clears, which is the radiogroup's own rule.
       Clearing is what a second press on the row itself is for, and that is
       the one place the toggle lives. */
    expect(code).toContain('if (to.getAttribute("aria-checked") !== "true") to.click();');
    expect([...code.matchAll(/at === s\.code \? null : s\.code/g)]).toHaveLength(1);
  });

  /** Every word on the step is one the product already had. */
  it("writes no string of its own", () => {
    expect(copy.MACHINES).toBe("Machines");
    expect(copy.AGENTS_RUN_ON).toBe(
      "Agents run on a machine. Rent one now, or connect your own later.",
    );
    expect(copy.NOT_NOW).toBe("Not now");
    expect(copy.diskOf(160)).toBe("160 GB disk");
    /* The other four come from the machines module unchanged, and the one
       that matters most is the charge rule: without it a machine sitting in
       a queue with a price beside it looks like money being spent on
       nothing. */
    expect(machines.CHARGED_ONCE_READY).toBe("Charged once it is ready.");
    expect(machines.NONE_RIGHT_NOW).toBe("none right now");
    expect(machines.NOTHING_TO_RENT).toBe("No sizes to rent right now.");
    expect(machines.onceItIsReady("$32 a month")).toBe("$32 a month, once it is ready");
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
   * that rule on the machine row's own figure, so `$75 is charged today.`
   * needs no clause saying which charge it means. A sentence deleted by
   * moving a figure.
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

    const code = source();
    expect(code).toContain(
      "JSON.stringify({ orgId: org.orgId, name: org.name, seats, shape } satisfies Held)",
    );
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
    const code = source();
    const recorded = code.indexOf("record.mutateAsync");
    const rented = code.indexOf("rent.mutateAsync");
    expect(recorded).toBeGreaterThan(-1);
    expect(rented).toBeGreaterThan(recorded);
    expect(code).toContain(
      "await rent.mutateAsync({ data: { shape: forShape } }).catch(() => undefined);",
    );
    /* And the two refusals that *are* about the payment are still decided in
       one place, which the suite above holds to one `=== 402`. */
    expect([...code.matchAll(/setPay\(outcomeOf\(/g)]).toHaveLength(2);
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
  return SOURCE.replace(/\/\*[\s\S]*?\*\//g, "").replace(/^\s*\/\/.*$/gm, "");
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
  /** What `Gate` draws when this gate does not fire, in this cache. */
  const ORDINARY = `${WESTLABS} is set up`;

  /**
   * **Step 2, not step 1 and not step 4.**
   *
   * Step 1 is done: the organisation exists, it has a billing identity, and
   * the only thing missing is what it is buying. Seats and machines were
   * never written anywhere — they are held in the component until the
   * hand-off — so there is nothing earlier to return to and nothing later to
   * restore.
   */
  it("opens the buy flow at the step that was not finished", async () => {
    const html = await at("#/", { orgs: [ACME], mustSubscribe: true });
    expect(html).toContain('data-testid="org-step"');
    expect(html).toContain('data-step="2"');
    expect(html).toContain('data-testid="seats-count"');
    /* Not the work, and not the wizard. Both are what this used to draw. */
    expect(html).not.toContain('data-testid="the-work"');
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
      expect(html, `${where} did not draw the buy flow`).toContain('data-step="2"');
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
    expect(html).not.toContain('data-step="2"');
    expect(html).toContain('data-testid="the-work"');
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
    /* What they get instead is the ordinary chain, which this cache seeds
       as `completed: false` — so the screen below this gate is the setup
       wizard. What matters is that the flow they cannot finish is not
       drawn; which screen is next is the rest of `Gate`'s business. */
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
  it("is never drawn on a deployment that sells nothing", async () => {
    const html = await at("#/", { orgs: [ACME], mustSubscribe: true, billingUrl: null });
    expect(html).not.toContain('data-testid="org-step"');
    expect(html).toContain(ORDINARY);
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
  });
});
