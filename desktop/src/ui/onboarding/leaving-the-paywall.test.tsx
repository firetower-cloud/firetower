/**
 * @vitest-environment jsdom
 *
 * **Where deleting the organisation leaves somebody.**
 *
 * The control was drawn, it named the right organisation, it opened the right
 * confirmation and it destroyed the organisation — and then left the person
 * exactly where they were: on `pay`, holding the id of a thing that no longer
 * existed, with **Continue** answering *No such organisation.* QA drove it.
 * The one control whose whole job is to get somebody off that screen left
 * them on it with less than they arrived with, which is worse than the dead
 * end it was built to replace.
 *
 * ## One cause, and the other candidate is provably not it
 *
 * **It was not a stale membership read**, and that was established on the
 * broken build before anything was changed. `deleted()` re-asked `/auth/me`
 * and then invalidated the rest, and it did: the wire carried two `/auth/me`
 * reads and a blanket refetch, and `useGate` re-derived from them —
 * `ob-delete-organisation` stopped being drawn, which is only true once
 * `unpaid` has gone null. The cache was right and the screen was wrong.
 *
 * That diagnosis is why the fix is a reload rather than an invalidation:
 * there was nothing left to invalidate. It is recorded here because the two
 * candidates are indistinguishable from the symptom, and the next person to
 * meet this will otherwise start by looking at the cache. What is asserted
 * below is the half of it that survives the fix — that the flow makes no
 * further request about an organisation it has destroyed, and that the
 * window which replaces it reads the membership from nothing.
 *
 * **It is that `Gate` draws the same `Flow` on either side of the delete.**
 * `unpaid` drew it a moment ago and `memberless` draws it now — same
 * component, same position in the tree — so React keeps the instance, and
 * `Flow` decides where it is opening **once, in a ref, before its first
 * render**. The step and the answers survive a transition that invalidates
 * both.
 *
 * The screen this replaced landed cleanly by accident rather than by design:
 * there the unpaid person was on `BuyOrganisation`, so when the gate stopped
 * drawing it, `Flow` mounted for the very first time. The fix makes that
 * mechanism deliberate — the flow asks for a reload, and what comes back
 * mounts fresh. `config/use-delete-organisation.ts` has why it is not a
 * `key` on the component.
 *
 * ## What is driven here
 *
 * The landing, not the state transition. The delete is performed through the
 * real confirmation, and then the tree is mounted again against a control
 * plane where the organisation is **gone** — which is what the reload does —
 * and the question asked of that screen is whether somebody can act on it:
 * what step is it, does it still hold the dead id, and what does the first
 * button actually send.
 */
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { Gate } from "~/ui/Gate";
import { OrgProvider } from "~/ui/orgs";
import { ConfirmProvider } from "~/ui/Confirm";
import { useBackendId } from "~/client/http";
import { copy as removing } from "~/ui/config/delete-organisation";
import type { Backend } from "~/fleet";

const HERE = { serverId: "s_acme", url: "https://ft.acme.test", org: "Acme", user: "kevin" };

vi.mock("~/servers", async (orig) => ({
  ...(await orig<typeof import("~/servers")>()),
  servers: () => [{ ...HERE, token: "t", addedAt: 0 }],
}));

const BACKEND: Backend = {
  id: HERE.serverId,
  url: HERE.url,
  user: "kevin",
  org: "Acme",
  mark: "Ac",
  reach: "live",
};

const ACME = { id: "o_acme", name: "Kevin's Firetower", role: "admin" };

/* ── A control plane with a before and an after ──────────────────────────
   One stub, holding the one piece of state this file is about: whether the
   organisation still exists. Every read answers from it, so the screen after
   the delete is the screen a real reload would get rather than a second
   fixture somebody wrote to match. */

let gone = false;
let asked: { method: string; path: string; body: unknown }[] = [];
const paths = () => asked.map((a) => a.path);

const body = (b: unknown, status = 200) =>
  ({
    ok: true,
    status: b === undefined ? 204 : status,
    headers: new Headers(),
    json: async () => b,
    text: async () => (b === undefined ? "" : JSON.stringify(b)),
  }) as unknown as Response;

/** What the server says about an organisation that has been destroyed. */
const noSuchOrganisation = {
  ok: false,
  status: 404,
  headers: new Headers(),
  json: async () => ({ code: "NotFound", message: "No such organisation." }),
  text: async () => '{"code":"NotFound","message":"No such organisation."}',
} as unknown as Response;

function controlPlane(url: string, init?: RequestInit) {
  const path = String(url).replace(HERE.url, "");
  const method = String(init?.method ?? "GET");
  asked.push({ method, path, body: init?.body ? JSON.parse(String(init.body)) : undefined });

  if (path === "/api/v1/organizations/o_acme" && method === "DELETE") {
    gone = true;
    return body(undefined);
  }
  if (path.startsWith("/api/v1/bootstrap"))
    return body({
      version: "0.97.4",
      eventsPath: "/api/v1/events",
      organization: "Acme",
      authModes: ["code"],
      billingUrl: "https://usefiretower.com/",
    });
  if (path.startsWith("/api/v1/auth/me"))
    return body(
      gone
        ? {
            user: { username: "kevin", email: "kevin@acme.test", mustChangePassword: false },
            organizations: [],
            current: null,
            mustSubscribe: false,
          }
        : {
            user: { username: "kevin", email: "kevin@acme.test", mustChangePassword: false },
            organizations: [ACME],
            current: ACME,
            mustSubscribe: true,
          },
    );
  if (path.startsWith("/api/v1/setup/machine")) return body(undefined);
  if (path.startsWith("/api/v1/setup"))
    return body({
      needsOrganization: false,
      completed: false,
      organization: gone ? null : ACME,
      ownMachine: false,
    });
  /* **Automation left standing in it**, which is what draws the other exit
     on this step. One of the three routes the server opens from behind the
     paywall, so it is answered rather than refused — and empty once the
     organisation it belongs to has gone. */
  if (path.startsWith("/api/v1/schedules"))
    return body(gone ? [] : [{ id: "sch_1", name: "Nightly" }, { id: "sch_2", name: "Weekly" }]);
  /* **The organisation the flow would make next**, which is the whole of
     what *somewhere a person can act* means here: a memberless account at
     the top of the flow buys a new one, and this is the call that does it. */
  if (path === "/api/v1/organizations/for-me" && method === "POST") return body({ orgId: "o_new" });
  if (path.includes("/checkout-session")) {
    /* The refusal QA reported, from the server that issues it. */
    if (path.includes("o_acme") && gone) return noSuchOrganisation;
    return body({ url: "https://provider.test/pay/1" });
  }
  return body([]);
}

/* ── A browser ───────────────────────────────────────────────────────── */

let root: Root | null = null;
let host: HTMLElement | null = null;
/** Every address the app asked the window to go to. */
let went: string[] = [];

const find = (id: string) => document.body.querySelector<HTMLElement>(`[data-testid="${id}"]`);
const stepOn = () => document.body.querySelector("[data-step]")?.getAttribute("data-step");

const press = async (id: string) => {
  const button = find(id);
  if (!button) throw new Error(`no ${id} on screen`);
  if ((button as HTMLButtonElement).disabled) throw new Error(`${id} is disabled`);
  await act(async () => {
    button.click();
  });
};

const type = async (field: HTMLInputElement, text: string) => {
  const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!;
  await act(async () => {
    set.call(field, text);
    field.dispatchEvent(new Event("input", { bubbles: true }));
  });
};

/** Long enough for the delete, the re-read and the blanket invalidation. */
const settle = async () => {
  for (let i = 0; i < 8; i++) {
    await act(async () => {
      await new Promise((r) => setTimeout(r, 15));
    });
  }
};

/**
 * The whole app, from the gate down, against the stub above.
 *
 * Called twice in the landing case: once for the session that deletes, and
 * once for what a reload produces. Nothing is carried between them but the
 * server's own state, which is the point.
 */
async function open() {
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  });
  await act(async () => {
    root!.render(
      <QueryClientProvider client={client}>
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
  await settle();
}

/** Close this window, as a reload does, so nothing of it can survive. */
function close() {
  if (root) act(() => root!.unmount());
  host?.remove();
  root = null;
  host = null;
}

/**
 * **The reload the app asked for, and only if it asked.**
 *
 * A browser does not reload because a test would like it to. Tearing the
 * tree down unconditionally would make the landing case pass against the
 * broken build — the defect is precisely that the app never asks — so the
 * request is checked first and the new window is a consequence of it.
 */
async function theReloadItAskedFor() {
  expect(went, "the app never asked the window to start over").toContain("/");
  close();
  asked = [];
  went = [];
  await open();
}

/** Walk to `pay` and destroy the organisation, through the real confirmation. */
async function deleteIt() {
  await press("ob-delete-organisation");
  const dialog = find("delete-organisation-confirm");
  expect(dialog, "nothing asked before destroying an organisation").toBeTruthy();
  await type(dialog!.querySelector("input")!, removing.WORD);
  await press("delete-organisation-confirm-go");
  await settle();
}

beforeEach(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  gone = false;
  asked = [];
  went = [];
  useBackendId(HERE.serverId);
  window.sessionStorage.clear();
  /* **The window's own address, replaced rather than spied on.** jsdom will
     not perform a navigation and `location.assign` is not configurable on
     its own, so the whole object is swapped for one that records. `hash` is
     writable here, which the routing shim reads. */
  Object.defineProperty(window, "location", {
    configurable: true,
    value: {
      hash: "#/",
      search: "",
      origin: HERE.url,
      protocol: "https:",
      href: `${HERE.url}/`,
      assign: (to: string) => went.push(String(to)),
      replace: (to: string) => went.push(String(to)),
      reload: () => went.push("reload"),
    },
  });
  vi.stubGlobal("fetch", controlPlane);
});

afterEach(() => {
  close();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe("deleting the organisation from the payment step", () => {
  /**
   * **The landing, driven all the way.**
   *
   * The delete is performed, and then the app is opened again against a
   * control plane where the organisation is gone — which is what the reload
   * the flow asks for produces. Three things have to be true of what comes
   * back, and the third is the one that was broken: it has to be a screen
   * whose controls do something.
   */
  it("lands somebody at the top of a flow they can actually walk", async () => {
    await open();
    await press("ob-continue");
    expect(stepOn()).toBe("pay");
    await deleteIt();
    expect(asked.find((a) => a.method === "DELETE")).toBeTruthy();

    /* What the reload does — and it happens because the app asked for it,
       not because this test would like a fresh tree. */
    await theReloadItAskedFor();

    /* **The top of the flow, not the payment step.** */
    expect(stepOn(), "the reload came back onto the payment step").toBe("where");
    /* **And nothing of the destroyed organisation on it.** */
    expect(document.body.innerHTML).not.toContain(ACME.name);
    expect(find("ob-delete-organisation"), "still offering to delete what is gone").toBeNull();

    /* **The controls do something**, which is the whole claim. Walking
       forward names a Firetower and buys it: `for-me` is called, because
       this account has no organisation — and the dead id is nowhere near
       the wire. */
    await press("ob-continue");
    expect(stepOn()).toBe("pay");
    await type(find("ob-org") as HTMLInputElement, "Second Firetower");
    await press("ob-continue");
    await settle();

    expect(paths()).toContain("/api/v1/organizations/for-me");
    expect(paths()).toContain("/api/v1/organizations/o_new/checkout-session");
    expect(
      paths().some((p) => p.includes("o_acme")),
      "the destroyed organisation was still on the wire",
    ).toBe(false);
    expect(find("ob-refused")?.textContent ?? null).toBeNull();
  });

  /**
   * **The defect, stated as what it did rather than as what it failed to
   * do.**
   *
   * Without the fix the flow stays on `pay` holding `o_acme`, and the first
   * button sends a checkout session for an organisation that no longer
   * exists. This asserts the gesture ends with a reload asked for — which is
   * what stops that — and that the delete really happened, so it cannot pass
   * against a control that reloads and destroys nothing.
   */
  it("asks the window to start over, having destroyed the organisation", async () => {
    await open();
    await press("ob-continue");
    await deleteIt();
    expect(asked.find((a) => a.path === "/api/v1/organizations/o_acme")).toMatchObject({
      method: "DELETE",
    });
    expect(went, "the flow went on holding an organisation it had destroyed").toEqual(["/"]);
  });

  /**
   * **The cause that was not the cause, checked rather than claimed.**
   *
   * The header says the membership read was never the problem. This is that,
   * as behaviour: between destroying the organisation and the reload the
   * flow makes **no further request about it** — it does not try to repair
   * itself in place, which is what every version of the broken build did —
   * and the window that comes back reads the membership afresh and finds
   * none.
   *
   * It is the half that tells a reload apart from a patch. A build that
   * reset `answers.orgId` and left the person on `pay` would satisfy the
   * landing case only by accident and would fail this: it would still be
   * the same window, and it would not have asked.
   */
  it("makes no further request about an organisation it has destroyed", async () => {
    await open();
    await press("ob-continue");
    await deleteIt();
    const after = paths().slice(paths().indexOf("/api/v1/organizations/o_acme") + 1);
    expect(
      after.filter((p) => p.includes("o_acme")),
      "the flow kept talking about an organisation it had just destroyed",
    ).toEqual([]);

    /* And the window that replaces it asks again, from nothing. */
    await theReloadItAskedFor();
    expect(paths()).toContain("/api/v1/auth/me");
    expect(find("ob-delete-organisation"), "still offering to delete what is gone").toBeNull();
    expect(stepOn()).toBe("where");
  });
});

/**
 * **The same gesture from everywhere else it can be made.**
 *
 * A destination that is right in one state and absent in the next is the
 * shape this defect already took once. There are four places this control
 * exists, and each needs an answer.
 */
describe("the same gesture, from everywhere else it can be made", () => {
  /**
   * **From a payment the provider refused.**
   *
   * `pay` is not a screen somebody passes through — a refused hand-off
   * leaves them on it with a refusal drawn, and that is exactly the state
   * somebody decides to stop in. The control has to be there and has to
   * land in the same place.
   */
  it("works from a payment step that has already been refused", async () => {
    await open();
    await press("ob-continue");
    /* The provider's page cannot be opened. */
    vi.stubGlobal("fetch", async (url: string, init?: RequestInit) => {
      if (String(url).includes("checkout-session")) {
        asked.push({ method: "POST", path: "/api/v1/organizations/o_acme/checkout-session", body: null });
        return {
          ok: false,
          status: 502,
          headers: new Headers(),
          json: async () => ({ code: "Upstream", message: "The payment provider did not answer." }),
          text: async () => '{"code":"Upstream","message":"The payment provider did not answer."}',
        } as unknown as Response;
      }
      return controlPlane(url, init);
    });
    await press("ob-continue");
    await settle();
    expect(find("ob-refused"), "the refusal is not on screen, so this is not that state").toBeTruthy();

    vi.stubGlobal("fetch", controlPlane);
    expect(find("ob-delete-organisation"), "the way out went when the payment failed").toBeTruthy();
    await deleteIt();
    expect(asked.find((a) => a.method === "DELETE")).toBeTruthy();
    expect(went).toEqual(["/"]);
  });

  /**
   * **From the step somebody came back to after looking at their
   * schedules.**
   *
   * `ob-see-schedules` is the other exit on this step and it navigates out
   * of the flow — `Gate` lets an unpaid administrator onto `/schedules`.
   * Coming back is a fresh mount of the flow, which is a different instance
   * from the one that drew the control a moment ago, and the gesture has to
   * end in the same place from it.
   */
  it("works after a trip to the schedules and back", async () => {
    gone = false;
    await open();
    await press("ob-continue");
    expect(stepOn()).toBe("pay");

    /* Out to the schedules, which for this person is the product shell. */
    window.location.hash = "#/schedules";
    await act(async () => {
      window.dispatchEvent(new Event("hashchange"));
    });
    await settle();

    /* And back. */
    window.location.hash = "#/";
    await act(async () => {
      window.dispatchEvent(new Event("hashchange"));
    });
    await settle();

    await press("ob-continue");
    expect(stepOn()).toBe("pay");
    await deleteIt();
    expect(asked.find((a) => a.method === "DELETE")).toBeTruthy();
    expect(went).toEqual(["/"]);
  });

  /**
   * **And the two screens that had this control before keep what they had.**
   *
   * `deleted` is still the default, so the Configuration pane and
   * `BuyOrganisation` navigate and re-ask rather than reloading. Neither is
   * replaced-in-place the way the flow is: the pane lives inside the body
   * `Gate` swaps out wholesale, and `BuyOrganisation` is a component the
   * gate stops drawing.
   *
   * Asserted off the call sites, because what is being checked is that they
   * were **not** changed — a second destination passed to either is the
   * regression this guards, and there is no screen-level symptom of it until
   * somebody is standing on a reloaded page they did not ask for.
   */
  it("leaves the pane and the old paywall on the destination they had", async () => {
    const { readFileSync } = await import("node:fs");
    const here = process.cwd().endsWith("desktop") ? "." : "desktop";
    const bare = (s: string) =>
      s.replace(/\/\*[\s\S]*?\*\//g, "").replace(/^\s*\/\/.*$/gm, "");

    const pane = bare(readFileSync(`${here}/src/ui/config/DeleteOrganisation.tsx`, "utf8"));
    expect(pane).toContain("useDeleteOrganisation(deletable)");

    const paywall = bare(readFileSync(`${here}/src/ui/BuyOrganisation.tsx`, "utf8"));
    expect(paywall).toMatch(
      /useDeleteOrganisation\(\s*unpaid && !returning \? \{ id: unpaid\.orgId, name: unpaid\.name \} : null,\s*\)/,
    );

    /* And the hook's own default is the one they are relying on. */
    const hook = bare(readFileSync(`${here}/src/ui/config/use-delete-organisation.ts`, "utf8"));
    expect(hook).toMatch(/after:\s*\(cache: QueryClient\) => Promise<void> \| void = deleted/);
  });
});

/**
 * **The window between the delete and the reload.**
 *
 * `window.location.assign` starts a navigation; it does not stop this page.
 * Every control on the step stays mounted and pressable for as long as the
 * reload takes — tens of milliseconds for a local document, longer for a
 * renderer a control plane has to serve — and all three of them act on an
 * organisation that has just been destroyed.
 *
 * It is a transient on a page that is disappearing, and it was nearly left
 * alone. What settled it is that the refusal is *legible*: somebody who
 * presses **Continue** in that window watches the screen say *No such
 * organisation.* about the thing they meant to delete, which reads as the
 * delete having gone wrong. The deletion worked.
 *
 * **The controls are not disabled.** Greying **Continue** out on a payment
 * screen says *your payment is in progress*, and no payment is in progress.
 * The screen reads exactly as it did and the handlers decline to act.
 *
 * jsdom performs no navigation, so the window here is permanent rather than
 * sub-second — which is the right shape for the assertion: what is being
 * checked is that the guard holds, not how long it has to hold for.
 */
describe("the window between the delete and the reload", () => {
  /** Walk to `pay`, destroy the organisation, and stay on the dead page. */
  async function afterTheDelete() {
    await open();
    await press("ob-continue");
    await deleteIt();
    expect(went, "the reload was never asked for, so this is not that window").toEqual(["/"]);
    expect(find("ob-continue"), "the step is gone, so there is no window to test").toBeTruthy();
    asked = [];
  }

  /**
   * **Continue posts nothing**, which is the one that matters: it is the
   * control that would otherwise reach `checkout-session` for a destroyed
   * organisation and draw the 404 as a refusal.
   */
  it("starts no purchase for an organisation that is gone", async () => {
    await afterTheDelete();
    await press("ob-continue");
    await settle();
    expect(paths(), "a purchase was started against a deleted organisation").toEqual([]);
    /* And it does not pretend to be working, either: no refusal drawn and
       no spinner, because nothing was attempted. */
    expect(find("ob-refused")).toBeNull();
  });

  /**
   * **And the exit does not delete it twice.** `go` is held against a delete
   * already *in flight* by the hook, which is not this: this is one that has
   * already succeeded, and a second `DELETE` answers 404 — which the hook
   * would draw as *No such organisation.* over a deletion that worked. Its
   * own note says exactly that about the in-flight case.
   */
  it("does not send a second delete for what it has already deleted", async () => {
    await afterTheDelete();
    await press("ob-delete-organisation");
    await settle();
    expect(
      find("delete-organisation-confirm"),
      "it asked again about an organisation it had already destroyed",
    ).toBeNull();
    expect(paths()).toEqual([]);
    expect(find("ob-delete-refused")).toBeNull();
  });

  /**
   * **And the lesser exit does not navigate.** A hash change racing a
   * document load is a page that may or may not go where either of them
   * said, and the schedules it would open belong to an organisation that no
   * longer has any.
   */
  it("does not go to the schedules of an organisation that is gone", async () => {
    gone = false;
    await open();
    await press("ob-continue");
    expect(find("ob-see-schedules"), "nothing standing, so there is no control").toBeTruthy();
    await deleteIt();
    /* Everything from here on is the window, so the delete itself is not
       counted against it. */
    asked = [];
    const at = window.location.hash;
    await press("ob-see-schedules");
    await settle();
    expect(window.location.hash, "it navigated out of a page that is reloading").toBe(at);
    expect(paths().filter((p) => p.includes("o_acme"))).toEqual([]);
  });

  /**
   * **The control on all three**, and it is what makes them assertions
   * rather than a build that has stopped responding to anything. The same
   * presses on the same screen **before** the delete all act.
   */
  it("the control: every one of them acts while the organisation exists", async () => {
    gone = false;
    await open();
    await press("ob-continue");
    expect(find("ob-see-schedules")).toBeTruthy();

    await press("ob-see-schedules");
    expect(window.location.hash).toBe("#/schedules");
    window.location.hash = "#/";
    await act(async () => {
      window.dispatchEvent(new Event("hashchange"));
    });
    await settle();

    await press("ob-continue");
    asked = [];
    await press("ob-continue");
    await settle();
    expect(paths(), "Continue did nothing on a live organisation").toContain(
      "/api/v1/organizations/o_acme/checkout-session",
    );

    await press("ob-delete-organisation");
    expect(find("delete-organisation-confirm")).toBeTruthy();
  });
});
