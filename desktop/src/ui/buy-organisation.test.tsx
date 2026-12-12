/**
 * Buying an organisation: the three steps and the hand-off.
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
import * as copy from "~/ui/org-copy";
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

/** Signed in, on a deployment that sells organisations. */
function cache(billingUrl: string | null = BILLING, orgs: (typeof ACME)[] = []) {
  const c = new QueryClient({
    defaultOptions: { queries: { retry: false, refetchOnMount: false, retryOnMount: false } },
  });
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
  } = {},
) {
  vi.resetModules();
  stubWindow(hash, held);
  const [{ Gate }, { OrgProvider }] = await Promise.all([
    import("~/ui/Gate"),
    import("~/ui/orgs"),
  ]);
  return renderToStaticMarkup(
    <QueryClientProvider client={cache(billingUrl, orgs)}>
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
    expect(html).not.toContain(copy.ADD_A_CARD);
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
      held: JSON.stringify({ orgId: "o_acme", name: "Acme", seats: 3 }),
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
       in its heading and its copy. */
    expect(SOURCE).toContain("ADD_A_CARD");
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
      "pay-state",
      "pay-today",
      "pay-continue",
      "pay-retry",
      "pay-change-card",
      "pay-hosted",
      "pay-total-seats",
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
