/**
 * @vitest-environment jsdom
 *
 * **The hand-off tells the server which machine was chosen.**
 *
 * `resume.test.ts` is the decision as a table and `resume-cold.test.tsx`
 * drives `Flow` into it, so between them the *reading* half of this fix is
 * covered from both ends. Neither says anything about the **writing** half:
 * deleting the `chooseMachine` call from `Flow`'s `buy` leaves 198 files and
 * 3,660 tests green and puts the defect back in full, because `ownMachine`
 * then stays `false` on every organisation for ever and the resume reads a
 * field nothing ever wrote.
 *
 * That is the same hole `purchase.ts` records against `carry` — dropping the
 * whole argument from the hand-off left the entire suite passing — and the
 * same hole `workbench-keys.test.tsx` was written for. A call site is not
 * covered by the tests of the two things it joins.
 *
 * ## Why this goes to `fetch` rather than to a mocked hook
 *
 * A spy on `useChooseMachine` asserts that `Flow` calls *something this test
 * handed it*. What has to be true is narrower and is all wire: the request
 * goes to `POST /api/v1/setup/machine`, its body is `{ "ownMachine": … }`,
 * and the boolean in it is the answer the person actually gave at `where`.
 * A prior onboarding bug in this area — `SHIPPED.has(a.kind as string)` —
 * was a cast that satisfied the compiler over a value that never matched the
 * wire format, and every test stayed green because none of them looked at
 * the wire. So the stub here is `fetch`, and what is asserted is what left
 * the browser.
 *
 * ## And the order, which is the other half of the decision
 *
 * The write is deliberately best-effort — `.catch(() => undefined)` — because
 * nothing may come between somebody and the page that takes their card. What
 * that buys is only worth something if the write is *attempted* before the
 * browser leaves, so the order of the two requests is asserted rather than
 * just their presence: a write moved after `leaveForTheProvider` never
 * happens at all.
 */
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { Flow } from "~/ui/onboarding/Flow";
import { getListShapesQueryKey } from "~/api/generated/machines/machines";
import { getListAgentsQueryKey } from "~/api/generated/agents/agents";
import { getListHostsQueryKey } from "~/api/generated/hosts/hosts";
import { useBackendId } from "~/client/http";
import { HELD } from "~/ui/purchase";
import type { Shape } from "~/api/generated/model";

const HERE = { serverId: "s_acme", url: "https://ft.acme.test", org: "Acme", user: "kevin" };

vi.mock("~/servers", async (orig) => ({
  ...(await orig<typeof import("~/servers")>()),
  servers: () => [{ ...HERE, token: "t", addedAt: 0 }],
}));

/* ── The control plane, as a list of what was asked of it ───────────────── */

type Asked = { method: string; path: string; body: unknown };
let asked: Asked[] = [];

/** What each endpoint the purchase touches answers, keyed by path. */
const ANSWERS: Record<string, unknown> = {
  "/api/v1/organizations/for-me": { orgId: "o_acme" },
  "/api/v1/setup/machine": undefined,
  "/api/v1/organizations/o_acme/checkout-session": { url: "https://provider.test/pay/1" },
};

/** Every path this test's flow is allowed to reach, in the order it reached them. */
const paths = () => asked.map((a) => a.path);

/** The one request this file is about, or `undefined` where it never went. */
const theChoice = () => asked.find((a) => a.path === "/api/v1/setup/machine");

/* ── The catalogue ──────────────────────────────────────────────────────── */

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

function cache() {
  /* `enabled: false` on every read, so the only thing that reaches `fetch`
     is a mutation — which makes the recorded list below the hand-off itself
     rather than the hand-off among a dozen page loads. */
  const c = new QueryClient({
    defaultOptions: {
      queries: { retry: false, refetchOnMount: false, enabled: false },
      mutations: { retry: false },
    },
  });
  c.setQueryData(getListShapesQueryKey(), [SMALL]);
  c.setQueryData(getListAgentsQueryKey(), []);
  c.setQueryData(getListHostsQueryKey(), []);
  return c;
}

/* ── A browser on the flow ──────────────────────────────────────────────── */

let root: Root | null = null;
let host: HTMLElement | null = null;

const find = (id: string) => host!.querySelector<HTMLElement>(`[data-testid="${id}"]`);

const press = async (id: string) => {
  const button = find(id);
  if (!button) throw new Error(`no ${id} on screen`);
  if ((button as HTMLButtonElement).disabled) throw new Error(`${id} is disabled`);
  await act(async () => {
    button.click();
  });
};

/** Typing, as React sees it: the native setter, then the event it listens for. */
const type = async (id: string, text: string) => {
  const field = find(id) as HTMLInputElement | null;
  if (!field) throw new Error(`no ${id} on screen`);
  const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!;
  await act(async () => {
    set.call(field, text);
    field.dispatchEvent(new Event("input", { bubbles: true }));
  });
};

async function mount() {
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
  await act(async () => {
    root!.render(
      <QueryClientProvider client={cache()}>
        <Flow email="kevin@acme.com" onSignOut={() => {}} onLanded={() => {}} />
      </QueryClientProvider>,
    );
  });
}

/**
 * A whole purchase, from the question that decides the two orders to the
 * press that hands off to the provider.
 *
 * Driven through the screens rather than seeded, because what is under test
 * is whether the answer **somebody gave** is the one that is written: a
 * fixture that set `own` directly would pass against a `Flow` that sent a
 * constant.
 */
async function buyAMachine(pick: "ob-pick-own" | "ob-pick-cloud") {
  await mount();
  await press(pick);
  await press("ob-continue");
  await type("ob-org", "Kevin's Firetower");
  await press("ob-continue");
  /* The three calls are awaited one after another inside `buy`, and the last
     of them ends in a navigation jsdom will not perform. Let the microtasks
     and the macrotask queue drain so the list below is the finished sequence. */
  await act(async () => {
    await new Promise((r) => setTimeout(r, 0));
  });
}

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

describe("handing off to the payment provider", () => {
  /**
   * **The defect's other half.** `openingAt` reads `ownMachine` off the
   * organisation; nothing ever wrote it, so every resumed flow read `false`
   * — the rented order — including for the person who chose a computer of
   * their own, who is the one the whole fix is for.
   */
  it("tells the organisation that a computer of their own was chosen", async () => {
    await buyAMachine("ob-pick-own");
    expect(theChoice()).toEqual({
      method: "POST",
      path: "/api/v1/setup/machine",
      body: { ownMachine: true },
    });
  });

  /**
   * And the rented order, which is the branch a write that sent a constant
   * `true` would fail and a write that sent a constant `false` would pass.
   * Both are here because either one alone is satisfied by a constant.
   */
  it("tells it when a Firetower machine was rented instead", async () => {
    await buyAMachine("ob-pick-cloud");
    expect(theChoice()).toEqual({
      method: "POST",
      path: "/api/v1/setup/machine",
      body: { ownMachine: false },
    });
  });

  /**
   * **Before the browser leaves, which is the whole of what the write can
   * rely on.**
   *
   * `leaveForTheProvider` ends in `window.location.assign`. A write placed
   * after it is a write that does not happen — not sometimes, always — and
   * nothing about the organisation afterwards would say so, because the
   * field simply stays at the value its absence has always meant.
   */
  it("writes the choice before it opens the payment page", async () => {
    await buyAMachine("ob-pick-own");
    expect(paths()).toEqual([
      "/api/v1/organizations/for-me",
      "/api/v1/setup/machine",
      "/api/v1/organizations/o_acme/checkout-session",
    ]);
  });

  /**
   * **A refused write does not cost somebody their payment.**
   *
   * The `.catch(() => undefined)` is deliberate and QA accepted it: nothing
   * may come between somebody and the page that takes their card, so a
   * failure here degrades to the wrong-step behaviour this fix removes
   * rather than risking the purchase. Asserted rather than described,
   * because the quiet `catch` is exactly the shape of line somebody deletes
   * while tidying.
   */
  it("still hands off when the choice cannot be written", async () => {
    vi.stubGlobal("fetch", async (url: string, init?: RequestInit) => {
      const path = String(url).replace(HERE.url, "");
      asked.push({
        method: String(init?.method ?? "GET"),
        path,
        body: init?.body ? JSON.parse(String(init.body)) : undefined,
      });
      if (path === "/api/v1/setup/machine") {
        return {
          ok: false,
          status: 500,
          headers: new Headers(),
          json: async () => ({ code: "Internal", message: "no" }),
        } as unknown as Response;
      }
      const body = ANSWERS[path];
      return {
        ok: true,
        status: 200,
        headers: new Headers(),
        text: async () => JSON.stringify(body),
        json: async () => body,
      } as unknown as Response;
    });

    await buyAMachine("ob-pick-own");
    /* It was attempted — without this the case passes against a build with
       no write in it at all, which is the mutation the file is for. */
    expect(theChoice()?.body).toEqual({ ownMachine: true });
    expect(paths()).toContain("/api/v1/organizations/o_acme/checkout-session");
    /* And the purchase is carried across the provider as it was before this
       field existed, so the refused write costs the resume and nothing else. */
    expect(JSON.parse(window.sessionStorage.getItem(HELD) ?? "{}")).toMatchObject({
      orgId: "o_acme",
      own: true,
    });
  });
});
