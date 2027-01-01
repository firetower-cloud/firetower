/**
 * @vitest-environment jsdom
 *
 * **Nothing of the product is revealed before the gate has decided, and the
 * screen that says so is never the last one.**
 *
 * The defect was a default rather than a branch. Every branch in `Gate` was
 * guarded by `ready &&` and the function's last line was
 * `return <>{children}</>`, so *the gate has not decided* fell through to the
 * product — and on a signed-in load that is `/auth/me` and then `/setup`, two
 * sequential round trips, which is long enough to paint an application and
 * take it away again. The owner reported the yank, not the wait.
 *
 * ## Two halves, and the second is the one a fix usually forgets
 *
 * **It must not reveal the product**, which is the first half and the easy
 * one. **And it must not become a trap**, which is the second: a waiting
 * surface is only an improvement on a flash if every way the backend can
 * fail ends somewhere a person can act. React Query leaves `isPending` false
 * once a read settles, including when it settles as an error — so the claim
 * is that a refusal resolves the gate. That is asserted by driving it: a 503
 * in front of each read in turn, through a real `QueryClient` against a
 * stubbed `fetch`, with the screen read at the end.
 *
 * It found a term that had to be added. With `/auth/me` refused, `memberless`
 * is false and `unpaid` is null, so `ready` was left waiting on `/setup` —
 * a read whose answer cannot change anything once the read in front of it
 * has failed, and one that holds the surface for ever if it never settles at
 * all. `useGate` reads a refused `/auth/me` as an answer now.
 *
 * ## And the copy of it that has no React
 *
 * `desktop/index.html` paints the same surface inside `#root` before any
 * JavaScript runs, because the alternative to an app flash is otherwise a
 * white gap — a different ugly, not a repair. Two copies of one picture is
 * two things to keep correct, so the geometry of both is compared here.
 */
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { readFileSync } from "node:fs";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { getMeQueryKey } from "~/api/generated/auth/auth";
import { getSetupStateQueryKey } from "~/api/generated/setup/setup";
import { getBootstrapQueryKey } from "~/api/generated/meta/meta";
import { Gate } from "~/ui/Gate";
import { Loading } from "~/ui/Loading";
import { LoadingMark } from "~/ui/LoadingMark";
import { OrgProvider } from "~/ui/orgs";
import { useBackendId } from "~/client/http";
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

/* ── Half one: while the gate is asking ──────────────────────────────── */

/**
 * The gate with its reads still in flight.
 *
 * `enabled: false` with nothing seeded is what a query in flight reports —
 * `isPending` with no data — and it is the state this whole change is about.
 * Seeded statically rather than driven, because what is under test is the
 * **first** render: the frame the product used to be drawn in.
 */
function asking({ me = false, setup = false, boot = true } = {}) {
  const c = new QueryClient({
    defaultOptions: { queries: { retry: false, staleTime: Infinity, enabled: false } },
  });
  if (me) {
    c.setQueryData(getMeQueryKey(), {
      user: { username: "kevin", email: "kevin@acme.test", mustChangePassword: false },
      organizations: [{ id: "o_acme", name: "Acme", role: "admin" }],
      current: { id: "o_acme", name: "Acme" },
      mustSubscribe: false,
    });
  }
  if (setup) {
    c.setQueryData(getSetupStateQueryKey(), {
      needsOrganization: false,
      completed: true,
      organization: { id: "o_acme", name: "Acme" },
    });
  }
  if (boot) {
    c.setQueryData(getBootstrapQueryKey(), {
      version: "0.97.4",
      eventsPath: "/api/v1/events",
      organization: "Acme",
      authModes: ["password"],
      billingUrl: null,
    });
  }
  return renderToStaticMarkup(
    <QueryClientProvider client={c}>
      <OrgProvider backendId={BACKEND.id} reach="live">
        <Gate backend={BACKEND} onForgot={() => {}}>
          <main data-testid="the-work">the work</main>
        </Gate>
      </OrgProvider>
    </QueryClientProvider>,
  );
}

describe("while the gate is still asking", () => {
  /**
   * **The defect, at the frame it happened in.**
   *
   * Both reads in flight is the first paint of every signed-in load. It
   * drew the product.
   */
  it("draws the waiting surface and no part of the product", () => {
    const html = asking();
    expect(html).toContain('data-testid="loading"');
    expect(html).not.toContain('data-testid="the-work"');
  });

  /**
   * **And through the second read as well**, which is the half a fix that
   * only waited on `/auth/me` would miss. `ready` is two round trips, not
   * one: `/setup` is only asked once `/auth/me` has said who this is.
   */
  it("keeps drawing it once /auth/me has answered and /setup has not", () => {
    const html = asking({ me: true });
    expect(html).toContain('data-testid="loading"');
    expect(html).not.toContain('data-testid="the-work"');
  });

  /**
   * **The control, and without it every case here holds for a `Gate` that
   * drew the surface for ever.** The same account with both reads answered
   * is in the product.
   */
  it("gets out of the way the moment both have answered", () => {
    const html = asking({ me: true, setup: true });
    expect(html).toContain('data-testid="the-work"');
    expect(html).not.toContain('data-testid="loading"');
  });

  /**
   * **A state, not a sentence.**
   *
   * No explanation of what is loading or what will happen next. The one
   * string on the surface is the accessible name, which is not visible text
   * and exists because a page that has gone silent has to tell a screen
   * reader that something is happening — there is nothing else here to tell
   * it.
   *
   * Asserted on the rendered surface rather than on the source, so a
   * sentence added to the mark or to the wrapper is caught wherever it is
   * written.
   */
  it("says nothing it could show instead", () => {
    const html = renderToStaticMarkup(<Loading />);
    /* Everything outside a tag: the text a person reads. */
    const words = html.replace(/<[^>]*>/g, "").trim();
    expect(words, "the waiting surface is explaining itself").toBe("");
    expect(html).toContain('role="status"');
    expect(html).toContain('aria-label="Loading"');
  });
});

/* ── Half two: the ways the backend can fail ─────────────────────────── */

let root: Root | null = null;
let host: HTMLElement | null = null;

const refusal = {
  ok: false,
  status: 503,
  headers: new Headers(),
  json: async () => ({ code: "Unavailable", message: "The control plane did not answer." }),
  text: async () => '{"code":"Unavailable","message":"The control plane did not answer."}',
} as unknown as Response;

const answered = (body: unknown) =>
  ({
    ok: true,
    status: 200,
    headers: new Headers(),
    json: async () => body,
    text: async () => JSON.stringify(body),
  }) as unknown as Response;

/**
 * The gate against a real client and a stubbed control plane, with `down`
 * deciding which reads refuse.
 *
 * Driven rather than seeded, for the reason the header gives: *React Query
 * leaves `isPending` false on an error* is a claim about a library, and a
 * hand-built cache entry is this file asserting its own idea of what that
 * looks like.
 */
async function backend(
  down: (path: string) => boolean,
  /** Reads that never answer at all, which is not the same as refusing. */
  hangs: (path: string) => boolean = () => false,
) {
  vi.stubGlobal("fetch", async (url: string) => {
    const path = String(url).replace(HERE.url, "");
    if (hangs(path)) return new Promise<Response>(() => {});
    if (down(path)) return refusal;
    if (path.startsWith("/api/v1/bootstrap"))
      return answered({
        version: "0.97.4",
        eventsPath: "/api/v1/events",
        organization: "Acme",
        authModes: ["password"],
        billingUrl: null,
      });
    if (path.startsWith("/api/v1/auth/me"))
      return answered({
        user: { username: "kevin", email: "kevin@acme.test", mustChangePassword: false },
        organizations: [{ id: "o_acme", name: "Acme", role: "admin" }],
        current: { id: "o_acme", name: "Acme" },
        mustSubscribe: false,
      });
    if (path.startsWith("/api/v1/setup"))
      return answered({
        needsOrganization: false,
        completed: true,
        organization: { id: "o_acme", name: "Acme" },
      });
    return answered({});
  });

  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
  await act(async () => {
    root!.render(
      <QueryClientProvider client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}>
        <OrgProvider backendId={BACKEND.id} reach="live">
          <Gate backend={BACKEND} onForgot={() => {}}>
            <main data-testid="the-work">the work</main>
          </Gate>
        </OrgProvider>
      </QueryClientProvider>,
    );
  });
  /* Long enough for both reads and anything they unlock to settle. The
     claim is about where this *ends up*, so it is read after it stops
     moving rather than on a frame. */
  for (let i = 0; i < 8; i++) {
    await act(async () => {
      await new Promise((r) => setTimeout(r, 20));
    });
  }
  return host!;
}

beforeEach(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  useBackendId(HERE.serverId);
  window.location.hash = "#/";
  window.sessionStorage.clear();
});

afterEach(() => {
  if (root) act(() => root!.unmount());
  host?.remove();
  root = null;
  host = null;
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe("a backend that refuses", () => {
  /**
   * **The waiting surface is never where a refusal ends.**
   *
   * Each read in turn, and then all of them: whatever is on screen
   * afterwards, it is not this. A `ready` that waited on a read which had
   * already failed is how a loading state becomes the application.
   *
   * `/bootstrap` is the one that draws nothing rather than something, and
   * that is the hold this file did not change: `Gate` returns `null` while
   * that read is pending **or failed**, because `boot.data` is undefined
   * either way and neither is *this deployment sells nothing*. It retries
   * four times with backoff, it is unauthenticated and cheap, and
   * `onboarding/self-hosted-gate.test.tsx` records the trade. What matters
   * here is that it is not the spinner either.
   */
  it.each([
    ["/auth/me", (p: string) => p.startsWith("/api/v1/auth/me")],
    ["/setup", (p: string) => p.startsWith("/api/v1/setup")],
    ["/bootstrap", (p: string) => p.startsWith("/api/v1/bootstrap")],
    ["everything", () => true],
  ])("does not leave somebody waiting when %s refuses", async (_what, down) => {
    const screen = await backend(down);
    expect(screen.querySelector('[data-testid="loading"]')).toBeNull();
  });

  /**
   * **And a refused `/auth/me` reaches the product**, which is the state
   * that is actually owed: every request in it is refused by the server
   * and says so, which is an application somebody can read, retry and sign
   * out of. The alternative is a screen with nothing on it.
   *
   * This is the case that needed the `me.isError` term. Without it `ready`
   * waits on `/setup` — which, once the read in front of it has failed,
   * can tell the gate nothing — and a `/setup` that never settles holds
   * the surface for ever.
   */
  it("lets somebody into the product when /auth/me refuses", async () => {
    const screen = await backend((p) => p.startsWith("/api/v1/auth/me"));
    expect(screen.querySelector('[data-testid="the-work"]')).toBeTruthy();
  });

  /**
   * **And the shape that is neither pending nor settled: a read that never
   * answers.**
   *
   * This is the one the `me.isError` term exists for, and it is the only
   * place it can be seen. With `/auth/me` refused, `memberless` is false and
   * `unpaid` is null, so the old `ready` fell through to `!setup.isPending`
   * — and `/setup` is asked *because* those two are false. A control plane
   * that accepts the connection and never answers leaves that read pending
   * for ever, which left this surface on screen for ever: a spinner over a
   * question that had already been answered, badly, one read earlier.
   *
   * A refusal settles; a black hole does not. Both have to end somewhere a
   * person can act, and for this one that is the product — refused request
   * by request, which says what is wrong and can be signed out of.
   */
  it("does not wait on /setup once /auth/me has refused", async () => {
    const screen = await backend(
      (p) => p.startsWith("/api/v1/auth/me"),
      (p) => p.startsWith("/api/v1/setup"),
    );
    expect(
      screen.querySelector('[data-testid="loading"]'),
      "a /setup that never answers held the waiting surface for ever",
    ).toBeNull();
    expect(screen.querySelector('[data-testid="the-work"]')).toBeTruthy();
  });

  /**
   * **The control on the case above**, and the reason it is not simply
   * *never wait on `/setup`*: while `/auth/me` is answering normally, a
   * `/setup` that has not come back is a gate that genuinely has not
   * decided, and the surface is the right screen for it. Same hung read,
   * different read in front of it, opposite answer.
   */
  it("does wait on /setup while /auth/me is answering", async () => {
    const screen = await backend(
      () => false,
      (p) => p.startsWith("/api/v1/setup"),
    );
    expect(screen.querySelector('[data-testid="loading"]')).toBeTruthy();
    expect(screen.querySelector('[data-testid="the-work"]')).toBeNull();
  });

  /**
   * **The control on all five.** With nothing refusing, the same stack
   * reaches the product too — so a `Gate` that had stopped drawing the
   * surface at all would satisfy every case above and fail nothing.
   * `while the gate is still asking` above is the other end of that pair.
   */
  it("the control: nothing refusing reaches the product as well", async () => {
    const screen = await backend(() => false);
    expect(screen.querySelector('[data-testid="the-work"]')).toBeTruthy();
    expect(screen.querySelector('[data-testid="loading"]')).toBeNull();
  });
});

/* ── The copy of it that runs before React ───────────────────────────── */

/* **Read from the project root and not from `import.meta.url`.** This file
   runs in jsdom, where `import.meta.url` is an `http:` address the module
   graph was served from rather than a path on disk — `readFileSync` refuses
   it outright. Every other file in `ui/` that quotes a source is a node
   environment and can use the URL form; this one cannot, and it needs a DOM
   because half of what it asserts is what React does to a container. */
const here = process.cwd().endsWith("desktop") ? "." : "desktop";
const INDEX = readFileSync(`${here}/index.html`, "utf8");
const GLOBALS = readFileSync(`${here}/src/globals.css`, "utf8");

/** The geometry of a drawing, in the order it is written. */
const shapeOf = (svg: string) => ({
  viewBox: svg.match(/viewBox="([^"]+)"/)?.[1],
  paths: [...svg.matchAll(/\sd="([^"]+)"/g)].map((m) => m[1]),
  classes: [...svg.matchAll(/class(?:Name)?="([^"]+)"/g)].map((m) => m[1]),
  gradient: svg.match(/id="([^"]+)"/)?.[1],
  lamp: svg.match(/cx="([^"]+)"\s+cy="([^"]+)"\s+r="([^"]+)"/)?.slice(1, 4),
});

describe("the surface that is painted before JavaScript runs", () => {
  /**
   * **One picture, written twice, and they have to be the same picture.**
   *
   * The boot copy cannot import anything, so it is markup rather than a
   * component — and two hand-maintained copies of a drawing is exactly the
   * arrangement that drifts. Compared on geometry rather than byte for
   * byte, because React writes `className` and an HTML file writes `class`
   * and neither is a difference anybody can see.
   */
  it("draws the same tower as the component", () => {
    const inIndex = INDEX.match(/<svg[\s\S]*?<\/svg>/)?.[0] ?? "";
    const inReact = renderToStaticMarkup(<LoadingMark />);
    expect(inIndex, "index.html paints no tower at all").toContain("<svg");
    expect(shapeOf(inIndex)).toEqual(shapeOf(inReact));
  });

  /**
   * **And sits in the same wrapper**, which is what makes the stylesheet's
   * `.load` rules — the centring, the ground and the animation — apply to
   * it the moment that stylesheet lands. A boot copy under a different
   * class is a still tower in the corner of the page.
   */
  it("sits in the same wrapper the component uses", () => {
    expect(INDEX).toContain('<div class="load" role="status" aria-label="Loading">');
    expect(renderToStaticMarkup(<Loading />)).toContain('class="load"');
    /* Inside `#root`, so React's first commit replaces it rather than
       leaving two of them on the page. */
    expect(INDEX.replace(/\s+/g, " ")).toMatch(/<div id="root"> <div class="load"/);
  });

  /**
   * **React clears it on the first commit**, which is the whole reason two
   * copies of one `ft-loading-glow` can never both be on the page. Driven,
   * because it is a fact about a library version rather than about this
   * code, and the consequence of being wrong about it is two elements
   * claiming one id.
   */
  it("is replaced rather than added to when React mounts", async () => {
    const container = document.createElement("div");
    container.innerHTML = INDEX.match(/<div class="load"[\s\S]*?<\/div>\s*<\/div>/)?.[0] ?? "";
    document.body.append(container);
    expect(container.querySelector(".load"), "the fixture is not the boot shell").toBeTruthy();
    const r = createRoot(container);
    await act(async () => {
      r.render(<p data-testid="after">after</p>);
    });
    expect(container.querySelectorAll(".load")).toHaveLength(0);
    expect(container.querySelector('[data-testid="after"]')).toBeTruthy();
    act(() => r.unmount());
    container.remove();
  });

  /**
   * **The two colours it hardcodes are the tokens it is standing in for.**
   *
   * Nothing resolves a custom property before the stylesheet lands, so the
   * boot shell carries literals — and a literal copied out of a token is a
   * literal that goes stale in silence. These are `:root`'s, which is
   * `globals.css`'s dark branch and what `html` resolves to until
   * `theme.ts` writes `data-theme`.
   */
  it("paints the ground and the ink the sheet's own default would", () => {
    const token = (name: string) =>
      GLOBALS.match(new RegExp(`--color-${name}:\\s*(#[0-9a-f]{3,8})`, "i"))?.[1];
    const ground = token("ground");
    const bone = token("bone");
    expect(ground, "globals.css no longer declares --color-ground").toBeTruthy();
    expect(INDEX, `the boot shell's ground is not ${ground}`).toContain(`background: ${ground}`);
    expect(INDEX, `the boot shell's ink is not ${bone}`).toContain(`color: ${bone}`);
    /* And the ember the lamp falls back to, for the frames before the
       stylesheet can answer `var(--color-ember)`. */
    expect(INDEX).toContain(`var(--color-ember, ${token("ember")})`);
  });

  /**
   * **And it carries nothing else.** Everything that moves is the
   * stylesheet's, so that there is one copy of the animation rather than
   * two — `styles-contract.test.ts` is what holds that copy in place. A
   * keyframe appearing here is the beginning of a second one.
   */
  it("leaves the motion to the stylesheet", () => {
    expect(INDEX).not.toContain("@keyframes");
    expect(INDEX).not.toContain("animation:");
  });
});
