/**
 * @vitest-environment jsdom
 *
 * **The organisation that already exists is not made a second time, and
 * there is a way out of the step that takes the money.**
 *
 * `resume.test.ts` is the seeding as a table and `pay.test.tsx` draws the two
 * exits from props. Neither says anything about the join, which is where this
 * defect lived: deleting `unpaid` from `Flow`'s call to `openingAt` leaves
 * every row of that table green and puts the 409 back whole, because
 * `answers.orgId` is empty again and `buy` falls through to
 * `POST /organizations/for-me`. That is the same hole
 * `chooses-the-machine.test.tsx` was written for — *a call site is not
 * covered by the tests of the two things it joins* — and this is that file's
 * harness, pointed at the other half of the same hand-off.
 *
 * ## Why this goes to `fetch` rather than to a spy
 *
 * What has to be true is narrower than *something was called* and is all
 * wire: **no request reaches `/api/v1/organizations/for-me`**, and the
 * checkout session that is opened is opened on the organisation that already
 * exists. A spy on `useCreateMyOrganisation` asserts that `Flow` did not call
 * something this test handed it; the refusal is the server's and it is the
 * request that earns it, so the request is what is asserted.
 *
 * The scripted control plane below deliberately has **no answer for
 * `/organizations/for-me`** — `fetch` throws on any path it is not given —
 * so a build that asked would fail here rather than quietly succeeding
 * against a fixture that humoured it.
 *
 * ## The person
 *
 * An administrator of an organisation that exists and has no subscription:
 * step 1 wrote it and adopted them into it, and then they closed the tab,
 * which is the default state of every abandoned signup. `Gate` mounts this
 * flow for them now, with `unpaid` naming the organisation `useGate` read off
 * the membership row the rail draws.
 */
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { Flow } from "~/ui/onboarding/Flow";
import { ConfirmProvider } from "~/ui/Confirm";
import { getListShapesQueryKey } from "~/api/generated/machines/machines";
import { getListAgentsQueryKey } from "~/api/generated/agents/agents";
import { getListHostsQueryKey } from "~/api/generated/hosts/hosts";
import { getListSchedulesQueryKey } from "~/api/generated/schedules/schedules";
import { getMeQueryKey } from "~/api/generated/auth/auth";
import { getSetupStateQueryKey } from "~/api/generated/setup/setup";
import { getBootstrapQueryKey } from "~/api/generated/meta/meta";
import { Gate } from "~/ui/Gate";
import { OrgProvider } from "~/ui/orgs";
import { useBackendId } from "~/client/http";
import { HELD } from "~/ui/purchase";
import { copy as removing } from "~/ui/config/delete-organisation";
import type { Shape } from "~/api/generated/model";
import type { Backend } from "~/fleet";

const HERE = { serverId: "s_acme", url: "https://ft.acme.test", org: "Acme", user: "kevin" };

/** The organisation that exists and was never paid for. */
const UNPAID = { orgId: "o_acme", name: "Kevin's Firetower" };

vi.mock("~/servers", async (orig) => ({
  ...(await orig<typeof import("~/servers")>()),
  servers: () => [{ ...HERE, token: "t", addedAt: 0 }],
}));

type Asked = { method: string; path: string; body: unknown };
let asked: Asked[] = [];

/**
 * What each endpoint this walk is allowed to touch answers.
 *
 * **`/api/v1/organizations/for-me` is deliberately absent.** The stub throws
 * on anything it has no answer for, so a flow that asked to make a second
 * organisation fails the test by asking rather than by being checked
 * afterwards.
 */
const ANSWERS: Record<string, unknown> = {
  "/api/v1/setup/machine": undefined,
  "/api/v1/organizations/o_acme/checkout-session": { url: "https://provider.test/pay/1" },
  "/api/v1/organizations/o_acme": undefined,
};

const paths = () => asked.map((a) => a.path);

const SMALL = {
  code: "small-2x4",
  displayName: "Small",
  cpus: 2,
  memoryMb: 4096,
  diskGb: 40,
  kind: "general",
  term: "prorated",
  inStock: true,
  region: "eu",
  regionLabel: null,
  architecture: "arm64",
  pricePerHour: { micros: 16_000, currency: "USD" },
  pricePerMonth: { cents: 1168, currency: "USD" },
} as unknown as Shape;

function cache(schedules = 0) {
  const c = new QueryClient({
    defaultOptions: {
      queries: { retry: false, refetchOnMount: false, enabled: false },
      mutations: { retry: false },
    },
  });
  c.setQueryData(getListShapesQueryKey(), [SMALL]);
  c.setQueryData(getListAgentsQueryKey(), []);
  c.setQueryData(getListHostsQueryKey(), []);
  c.setQueryData(
    getListSchedulesQueryKey(),
    Array.from({ length: schedules }, (_, i) => ({ id: `sch_${i}`, name: `Nightly ${i}` })),
  );
  return c;
}

let root: Root | null = null;
let host: HTMLElement | null = null;

/**
 * **Searched from the body, not from the mount point.**
 *
 * The confirmation is portalled — `~/ui/overlay` puts it on `document.body`
 * and says why — so a query rooted at the flow's own host finds the control
 * that opens the dialog and never the dialog.
 */
const find = (id: string) => document.body.querySelector<HTMLElement>(`[data-testid="${id}"]`);
/** The step on screen, which the chrome writes on the card. */
const stepOn = () => document.body.querySelector("[data-step]")?.getAttribute("data-step");

const press = async (id: string) => {
  const button = find(id);
  if (!button) throw new Error(`no ${id} on screen`);
  if ((button as HTMLButtonElement).disabled) throw new Error(`${id} is disabled`);
  await act(async () => {
    button.click();
  });
};

/** Typing, as React sees it: the native setter, then the event it listens for. */
const type = async (field: HTMLInputElement, text: string) => {
  const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!;
  await act(async () => {
    set.call(field, text);
    field.dispatchEvent(new Event("input", { bubbles: true }));
  });
};

/** The flow as `Gate` mounts it for this person, with nothing else in front. */
async function mount(schedules = 0) {
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
  await act(async () => {
    root!.render(
      <QueryClientProvider client={cache(schedules)}>
        <ConfirmProvider>
          <Flow
            email="kevin@acme.com"
            unpaid={UNPAID}
            onSignOut={() => {}}
            onLanded={() => {}}
          />
        </ConfirmProvider>
      </QueryClientProvider>,
    );
  });
}

/** Let the awaited chain inside `buy` — and the navigation jsdom will not do — drain. */
const settle = () =>
  act(async () => {
    await new Promise((r) => setTimeout(r, 0));
  });

beforeEach(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  asked = [];
  useBackendId(HERE.serverId);
  window.location.hash = "#/";
  window.sessionStorage.clear();
  vi.stubGlobal("fetch", async (url: string, init?: RequestInit) => {
    const path = String(url).replace(HERE.url, "");
    asked.push({
      method: String(init?.method ?? "GET"),
      path,
      body: init?.body ? JSON.parse(String(init.body)) : undefined,
    });
    if (!(path in ANSWERS)) throw new Error(`nothing scripted for ${path}`);
    const body = ANSWERS[path];
    return {
      ok: true,
      status: body === undefined ? 204 : 200,
      headers: new Headers(),
      text: async () => (body === undefined ? "" : JSON.stringify(body)),
      json: async () => body,
    } as unknown as Response;
  });
});

afterEach(() => {
  if (root) act(() => root!.unmount());
  host?.remove();
  root = null;
  host = null;
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe("walking forward in an organisation that already exists", () => {
  /**
   * **The defect, at the wire.**
   *
   * `POST /organizations/for-me` answers *409 Conflict, you already have an
   * organisation* to exactly this person, and that was the end of the flow
   * for them: no way forward, and — before `pay` carried the delete — no way
   * out either. The fix is the call being **skipped** rather than made and
   * handled, so what is asserted is that it never leaves the browser.
   */
  it("never asks for a second organisation", async () => {
    await mount();
    await press("ob-continue"); // where → pay
    await press("ob-continue"); // pay → the provider
    await settle();
    expect(paths()).not.toContain("/api/v1/organizations/for-me");
  });

  /**
   * **And it reaches the provider**, on the organisation that exists.
   *
   * The control on the case above, and the half that makes it a fix rather
   * than a refusal moved one step earlier: *no request* is also true of a
   * flow that stopped at `where`. The checkout session is opened against
   * `o_acme` — the id `Gate` handed in — which is the id a build that
   * invented one, or dropped the seeding and fell back to an empty string,
   * would get wrong.
   */
  it("opens the checkout session on the organisation it was given", async () => {
    await mount();
    await press("ob-continue");
    await press("ob-continue");
    await settle();
    expect(paths()).toEqual([
      "/api/v1/setup/machine",
      "/api/v1/organizations/o_acme/checkout-session",
    ]);
    /* And the purchase carried across the provider names it, so the far
       side of the hand-off is about the same organisation. */
    expect(JSON.parse(window.sessionStorage.getItem(HELD) ?? "{}")).toMatchObject({
      orgId: "o_acme",
      name: UNPAID.name,
    });
  });

  /**
   * **The name on the step is the organisation's own**, not an empty field
   * somebody has to fill in again for an organisation that is already
   * named. It is also what makes the button pressable at all: `pay` holds
   * **Continue** until the Firetower is named.
   */
  it("arrives at the payment step already naming the Firetower", async () => {
    await mount();
    await press("ob-continue");
    /* **Shown, not offered for editing.** The organisation exists and this
       step cannot rename one: what was typed into the field went into the
       blob carried across the provider and nowhere else, so the flow's own
       summary showed a name the server had never heard of. `Pay`'s `named`
       is where that is decided. */
    expect(find("ob-org-name")?.textContent).toBe(UNPAID.name);
    expect(find("ob-org"), "a name field was offered for an organisation that exists").toBeNull();
    /* And the button is not held by a field that is no longer there. */
    expect((find("ob-continue") as HTMLButtonElement).disabled).toBe(false);
  });

  /**
   * **It opens at `where` and not at `pay`**, which is the one thing about
   * this resume that a reader is most likely to get backwards.
   *
   * Step 1 is behind them; the **machine** is not. Nothing was bought, so
   * the step that chooses what to buy is still owed — and opening on `pay`
   * would put a machine on the receipt that they never chose, because the
   * cheapest shape is selected for them the moment a catalogue arrives. The
   * old paywall drew the same distinction the other way round: it opened at
   * `seats` with its own machine step still ahead.
   */
  it("opens at the step that is still owed, not at the payment", async () => {
    await mount();
    expect(find("ob-continue")).toBeTruthy();
    expect(find("ob-org"), "the flow opened on the payment step").toBeNull();
    expect(stepOn()).toBe("where");
  });
});

describe("the way out, driven", () => {
  /**
   * **The owner's sentence, closed at the wire.**
   *
   * > When you have a subscription running, you cannot delete your
   * > organisation. But when you don't have a sub, you cannot access the
   * > product. So in the end, you can never delete your organisation.
   *
   * The control plane half is `api::selling::delete_my_organisation` and
   * `DELETE /api/v1/organizations/{orgId}` has been exempt from the paywall
   * since the gate was written. This is the client half arriving at the
   * screen that replaced the one it used to be on — including the
   * confirmation, which is typed rather than waved past, because the gate
   * is `useConfirmByName` and a delete that went through without it would
   * be a destructive button with no brake.
   */
  it("deletes the organisation it names", async () => {
    await mount();
    await press("ob-continue");
    await press("ob-delete-organisation");

    const dialog = find("delete-organisation-confirm");
    expect(dialog, "nothing asked before destroying an organisation").toBeTruthy();
    /* The word the product owner chose, and the same gate destroying a
       rented machine uses. Anything else leaves the button disabled. */
    await type(dialog!.querySelector("input")!, removing.WORD);
    await press("delete-organisation-confirm-go");
    await settle();

    expect(asked.find((a) => a.path === "/api/v1/organizations/o_acme")).toMatchObject({
      method: "DELETE",
    });
  });

  /**
   * **And the wrong word does not.** The control on the case above: without
   * it, a build whose confirmation was decorative would pass that one,
   * because it also reaches the delete.
   */
  it("does not delete when the name is not typed", async () => {
    await mount();
    await press("ob-continue");
    await press("ob-delete-organisation");
    const dialog = find("delete-organisation-confirm")!;
    await type(dialog.querySelector("input")!, "delete please");
    expect(
      (find("delete-organisation-confirm-go") as HTMLButtonElement).disabled,
      "the confirmation was armed by the wrong word",
    ).toBe(true);
    await settle();
    expect(paths()).not.toContain("/api/v1/organizations/o_acme");
  });

  /**
   * **The schedules still standing are offered, counted**, which is the
   * other exit and the lesser act: an organisation whose subscription
   * lapsed keeps its schedules and the clock refuses to fire them, so the
   * automation is standing, costing nothing, and invisible.
   *
   * Driven because the press is a navigation and a control that draws and
   * goes nowhere is the failure this is about.
   */
  it("offers the schedules that are still standing", async () => {
    await mount(3);
    await press("ob-continue");
    expect(find("ob-see-schedules")?.textContent).toBe("See your 3 schedules");
    await press("ob-see-schedules");
    expect(window.location.hash).toBe("#/schedules");
  });

  /**
   * **Neither exit is drawn for somebody with no organisation**, which is
   * the control on this whole file: `Flow` without `unpaid` is a first-time
   * signup, who has nothing to delete and nothing standing, and a
   * destructive button there would be one with no object.
   */
  it("draws neither exit for a first purchase", async () => {
    host = document.createElement("div");
    document.body.append(host);
    root = createRoot(host);
    await act(async () => {
      root!.render(
        <QueryClientProvider client={cache(3)}>
          <ConfirmProvider>
            <Flow email="kevin@acme.com" onSignOut={() => {}} onLanded={() => {}} />
          </ConfirmProvider>
        </QueryClientProvider>,
      );
    });
    await press("ob-continue");
    expect(find("ob-delete-organisation")).toBeNull();
    expect(find("ob-see-schedules")).toBeNull();
    /* And the step really is `pay`, so this is the controls being absent
       rather than the walk not having got there. */
    expect(find("ob-org")).toBeTruthy();
  });

  /**
   * **And not over a payment that has just been made.**
   *
   * A browser back from the provider holds a charge that is not recorded
   * yet, and `mustSubscribe` is still true until it is — so this person is
   * `unpaid` *and* resuming at once. A delete control there destroys an
   * organisation somebody has this minute paid for, and the return address
   * is a URL that can be reloaded, bookmarked or landed on twice.
   * `BuyOrganisation` held the same line with `!returning`.
   */
  it("is withheld while a payment is being recorded", async () => {
    window.location.hash = "#/organisation/paid";
    window.sessionStorage.setItem(
      HELD,
      JSON.stringify({ orgId: UNPAID.orgId, name: UNPAID.name, seats: 3 }),
    );
    await mount();
    /* The resumed screen is `pay`, which is where the control would be.
       The organisation is named there rather than asked for — it exists. */
    expect(find("ob-org-name")).toBeTruthy();
    expect(find("ob-delete-organisation")).toBeNull();
    expect(find("ob-see-schedules")).toBeNull();
  });
});

/**
 * **And the same walk from one layer out, which is where the wiring lives.**
 *
 * Everything above mounts `Flow` with `unpaid` handed to it, so the path
 * from `/auth/me`'s `mustSubscribe` through `useGate` and `Gate` to that
 * prop is uncovered — and deleting `unpaid={unpaid}` from `Gate.tsx` leaves
 * all of it green while restoring the 409 in full. `Flow`'s own default is
 * `null`, which is the first-time signup, which is the person the refusal is
 * for.
 *
 * `resume-through-the-gate.test.tsx` makes the same argument about
 * `ownMachine` and says more about why nothing here is hand-written. The
 * difference is that this one presses the buttons: the claim is about a
 * request that must not leave the browser, and the only instrument for that
 * is a browser.
 */
describe("from the gate down", () => {
  const ACME = { id: "o_acme", name: "Kevin's Firetower", role: "admin" };
  const BACKEND: Backend = {
    id: HERE.serverId,
    url: HERE.url,
    user: "kevin",
    org: ACME.name,
    mark: "Ke",
    reach: "live",
  };

  /**
   * The gate, seeded as server answers and nothing else.
   *
   * `mustSubscribe: true` against an `admin` membership is the whole of what
   * makes `useGate` answer `unpaid`, and `billingUrl` is what makes this a
   * deployment that sells organisations at all.
   */
  async function gate(mustSubscribe: boolean) {
    const c = cache();
    c.setQueryData(getMeQueryKey(), {
      user: { username: "kevin", email: "kevin@acme.com", mustChangePassword: false },
      organizations: [ACME],
      current: ACME,
      mustSubscribe,
    });
    c.setQueryData(getSetupStateQueryKey(), {
      needsOrganization: false,
      completed: false,
      organization: ACME,
      ownMachine: false,
    });
    c.setQueryData(getBootstrapQueryKey(), {
      version: "0.97.4",
      eventsPath: "/api/v1/events",
      organization: ACME.name,
      authModes: ["code", "google"],
      billingUrl: "https://usefiretower.com/",
    });
    host = document.createElement("div");
    document.body.append(host);
    root = createRoot(host);
    await act(async () => {
      root!.render(
        <QueryClientProvider client={c}>
          <OrgProvider backendId={BACKEND.id} reach="live">
            <ConfirmProvider>
              <Gate backend={BACKEND} onForgot={() => {}}>
                <div data-testid="the-work" />
              </Gate>
            </ConfirmProvider>
          </OrgProvider>
        </QueryClientProvider>,
      );
    });
  }

  /**
   * **The demo line, driven.** Signed in as an account whose organisation
   * exists and has no subscription, at `/`: the onboarding, opened past the
   * call that would be refused, walking forward to the provider without a
   * 409.
   */
  it("walks an unpaid administrator to the provider without asking for a second organisation", async () => {
    await gate(true);
    expect(find("onboarding"), "the gate did not draw the flow").toBeTruthy();
    expect(find("the-work")).toBeNull();
    expect(stepOn()).toBe("where");

    await press("ob-continue");
    /* The organisation's real name, reached through `useGate` rather than
       handed in — which is the link a `Gate` that stopped passing `unpaid`
       would break, and the one nothing else in this file covers. */
    expect(find("ob-org-name")?.textContent).toBe(ACME.name);
    expect(find("ob-delete-organisation")?.textContent).toBe(removing.button(ACME.name));

    await press("ob-continue");
    await settle();
    expect(paths()).not.toContain("/api/v1/organizations/for-me");
    expect(paths()).toContain("/api/v1/organizations/o_acme/checkout-session");
  });

  /**
   * **The control: the same account with the subscription paid for is not
   * routed here at all.**
   *
   * Without it, every assertion above holds for a `Gate` that mounted the
   * flow for everybody — which is the mistake this branch has made three
   * times in other clothes. `mustSubscribe` is the one field that differs.
   */
  it("lets the same administrator into the product once it is paid for", async () => {
    await gate(false);
    expect(find("the-work")).toBeTruthy();
    expect(find("onboarding")).toBeNull();
    expect(find("ob-delete-organisation")).toBeNull();
  });
});
