/**
 * The two pieces of window chrome a browser tab should never have been shown,
 * and the second surface beside them.
 *
 * `installed-only.test.tsx` holds the ratchet and the pair for every gated
 * module; this holds the three things that are specific to the bar's removal
 * and would otherwise have no home:
 *
 * 1. **No row and no space.** Not an emptied bar — `Titlebar` drawing an empty
 *    `div` would still be `h-(--chrome-title)` of grey across the top of every
 *    screen, which is the defect exactly as it was reported. The assertion is
 *    the absence of the height, not the absence of the text.
 * 2. **Both of `App.tsx`'s call sites**, the bootstrap window as well as the
 *    main one. The gate is inside the component so that neither has to ask,
 *    and that is the claim: `Starting` is the easy one to forget, because it
 *    is only on screen while a keychain answers.
 * 3. **The second panel is drawn in both clients, without hovering.** This
 *    was *the toggle has a home in both states* — deleting the bar took the
 *    only pointer-driven way to pin the panel, so the panel's head had to
 *    carry both directions. There is no collapsed state to carry a direction
 *    into any more; what is left to protect is that a browser is not quietly
 *    shown one surface fewer than the window.
 *
 * `renderToStaticMarkup` with a seeded cache, as the rest of `ui/` does: no
 * jsdom, no testing-library, no network. The seam is `~/bridge`, which is the
 * only thing `~/installed-app` reads, so what is flipped is the real
 * observable rather than the predicate.
 */
import { readFileSync } from "node:fs";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { getMeQueryKey } from "~/api/generated/auth/auth";
import { getListSessionsQueryKey } from "~/api/generated/sessions/sessions";
import { getGetUpdatesQueryKey, getListRunsQueryKey } from "~/api/generated/updates/updates";
import type { Backend, Fleet } from "~/fleet";

/* The shell, stood in for — a live object, so one test can ask both. */
const shell = vi.hoisted(() => ({
  bridge: {
    native: true,
    setTitle: () => {},
    setBadge: () => {},
    notify: () => {},
    minimize: () => {},
    zoom: () => {},
    close: () => {},
    save: async () => null,
    shoot: async () => null,
    canShoot: async () => false,
    loadArtifact: null,
    secrets: null,
  },
}));
vi.mock("~/bridge", () => shell);

const HERE: Backend = {
  id: "s_acme",
  org: "Acme",
  user: "kevin",
  mark: "Ac",
  url: "https://acme.example",
  reach: "live",
};
const fleet = vi.hoisted(() => ({ rows: [] as unknown[] }));
vi.mock("~/fleet", async (orig) => ({
  ...(await orig<typeof import("~/fleet")>()),
  useFleet: () => fleet.rows,
}));

vi.mock("~/servers", async (orig) => ({
  ...(await orig<typeof import("~/servers")>()),
  servers: () => [{ serverId: HERE.id, url: HERE.url, org: HERE.org, user: HERE.user, token: "t", addedAt: 0 }],
}));

function cache() {
  const c = new QueryClient({ defaultOptions: { queries: { retry: false, refetchOnMount: false } } });
  c.setQueryData(getMeQueryKey(), { user: { username: "kevin", slug: "kevin", role: "admin" }, organization: { name: "Acme" } });
  c.setQueryData(getListSessionsQueryKey(undefined), []);
  c.setQueryData(getListRunsQueryKey(), []);
  c.setQueryData(getGetUpdatesQueryKey(), { current: "0.58.0", updateAvailable: false, hosts: [] });
  return c;
}

/**
 * Enough of a window for the navigation shim.
 *
 * **It used to seed `firetower.panel` as well.** `~/ui/panel` read the pinned
 * answer out of `localStorage` at module load, so a collapsed panel was set up
 * by handing back a stored shape rather than by clicking anything. There is no
 * collapsed panel and no stored shape; the parameter went with them.
 */
function stubWindow({ hash = "#/" }: { hash?: string } = {}) {
  vi.stubGlobal("window", {
    localStorage: {
      getItem: () => null,
      setItem: () => {},
      removeItem: () => {},
    },
    location: { hash, search: "", origin: "https://acme.example", protocol: "https:" },
    history: { pushState: () => {}, replaceState: () => {}, back: () => {}, forward: () => {} },
    addEventListener: () => {},
    removeEventListener: () => {},
    setTimeout: () => 0,
    innerWidth: 1440,
  });
}

type Parts = {
  Titlebar: typeof import("~/ui/Titlebar").Titlebar;
  Rail: typeof import("~/ui/Rail").Rail;
  RailPanel: typeof import("~/ui/RailPanel").RailPanel;
  StartProvider: typeof import("~/start").StartProvider;
};

/**
 * Render once, with or without a shell around it.
 *
 * Re-imported per render because `~/installed-app` is read during the render
 * and `platform.ts` resolves the platform at import, so a pair has to be two
 * imports rather than two calls.
 */
async function draw(
  installed: boolean,
  what: (m: Parts) => React.ReactElement,
  { hash = "#/" }: { hash?: string } = {},
): Promise<string> {
  vi.resetModules();
  vi.stubGlobal("navigator", { platform: "MacIntel" });
  stubWindow({ hash });
  shell.bridge.native = installed;
  fleet.rows = [{ backend: HERE, sessions: [], error: null } satisfies Fleet];
  const [titlebar, rail, railPanel, start] = await Promise.all([
    import("~/ui/Titlebar"),
    import("~/ui/Rail"),
    import("~/ui/RailPanel"),
    import("~/start"),
  ]);
  return renderToStaticMarkup(
    <QueryClientProvider client={cache()}>
      {what({
        Titlebar: titlebar.Titlebar,
        Rail: rail.Rail,
        RailPanel: railPanel.RailPanel,
        StartProvider: start.StartProvider,
      })}
    </QueryClientProvider>,
  );
}

const both = async (what: Parameters<typeof draw>[1], opts?: Parameters<typeof draw>[2]) => ({
  app: await draw(true, what, opts),
  tab: await draw(false, what, opts),
});

beforeEach(() => {
  shell.bridge.native = true;
});

/* ── 1 · The strip of grey across the top ─────────────────────────────── */

describe("the title bar, in a browser", () => {
  /**
   * **The height is the assertion, not the text.**
   *
   * What was reported was not "the bar says the wrong thing" — it was a dead
   * strip across the whole top of the page, about 110px of it on the screen
   * that was sent in. A `Titlebar` that returned an empty `div` would pass
   * every assertion about the words that used to be on it and leave the
   * defect exactly as it is, so what is asked here is whether the row exists.
   */
  it("draws no row, and so no space where one was", async () => {
    const { app, tab } = await both((m) => <m.Titlebar serverId={HERE.id} onSwitch={() => {}} />);
    expect(app).toContain("h-(--chrome-title)");
    expect(tab).toBe("");
  });

  /**
   * **The sentence goes with the row.**
   *
   * `org / user` was the last thing on it, kept on the grounds that a client
   * for several Firetowers has to answer *whose* everywhere. There is one
   * behind a served page, and a constant answers no question.
   */
  it("does not say org / user, because there is nothing it could mean", async () => {
    const { app, tab } = await both((m) => <m.Titlebar serverId={HERE.id} onSwitch={() => {}} />);
    expect(app).toContain("Acme");
    expect(app).toContain("kevin");
    expect(tab).not.toContain("Acme");
    expect(tab).not.toContain("kevin");
  });

  /**
   * **The bootstrap window too, which is the one easy to miss.**
   *
   * `App.tsx` renders the bar twice — once under `Starting`, which is up only
   * while the keychain answers, and once in `Window`. The first is where a
   * gate written at the call site gets forgotten, so the gate is inside the
   * component and this is the assertion that it is: the bar is handed a null
   * server, the shape `Starting` passes, and still draws nothing.
   */
  it("is absent before a Firetower is known, the same as after", async () => {
    const { app, tab } = await both((m) => <m.Titlebar serverId={null} onSwitch={() => {}} />);
    expect(app).toContain("Firetower");
    expect(tab).toBe("");
  });

  /* The window keeps every part of it. The pair is the point: the easy way to
     overdo this is a condition that is wrong in both directions, which reads
     as a clean browser while the installed build has quietly lost its
     chrome. `no-drag` is the half of the drag region a static render can
     see — the region itself is a `mousedown` handler, which
     `installed-only.test.tsx` calls directly. */
  it("is untouched in a window — gutter, drag region and switcher", async () => {
    const { app } = await both((m) => <m.Titlebar serverId={HERE.id} onSwitch={() => {}} />);
    expect(app).toContain("var(--chrome-lights)");
    expect(app).toContain("Switch Firetower");
    expect(app).toContain("server-mark");
    expect(app).toContain("no-drag");
  });

  /* Off a Mac the window has no frame and draws its own buttons — still, and
     still nowhere else. Pinned to Windows rather than inherited from whatever
     machine the suite runs on. */
  it("still draws the window's own buttons off a Mac", async () => {
    vi.resetModules();
    vi.stubGlobal("navigator", { platform: "Win32" });
    stubWindow();
    shell.bridge.native = true;
    fleet.rows = [{ backend: HERE, sessions: [], error: null } satisfies Fleet];
    const { Titlebar } = await import("~/ui/Titlebar");
    const html = renderToStaticMarkup(
      <QueryClientProvider client={cache()}>
        <Titlebar serverId={HERE.id} onSwitch={() => {}} />
      </QueryClientProvider>,
    );
    for (const control of ["Minimize", "Maximize", "Close"]) expect(html).toContain(control);
    expect(html).not.toContain("var(--chrome-lights)");
  });
});

/* ── 2 · The second panel, which a browser now always has ─────────────── */

/**
 * **Retired: the panel's collapse, and the toggle this section was named for.**
 *
 * Six tests stood here. They proved that the panel's head carried *both*
 * directions of a pin — *Hide this panel* when it was open, *Keep this panel
 * open* when it was a hovered preview — because the title bar that used to
 * hold the other half draws nothing at all in a browser, and a panel that
 * could only be closed was a panel with no way back.
 *
 * **The state they were about does not exist.** Retiring hover retired the
 * preview, which was the only pointer route back from a collapsed panel; the
 * honest consequence is that the panel has no collapsed state at all, so its
 * head's toggle, the title bar's toggle and `⌘\` all went with it.
 * `Rail.tsx` carries the argument.
 *
 * Kept as tests rather than deleted, because the half that still matters is
 * the half this file exists for: the panel is drawn in **both** clients, and
 * it is drawn without anybody hovering anything. A browser losing the second
 * surface while the window kept it is exactly the silent asymmetry the file
 * was written against.
 */
describe("the second panel, in both clients", () => {
  const railIn = (m: Parts) => (
    <m.StartProvider>
      <m.Rail backend={HERE} onSwitch={() => {}} onForgot={() => {}} />
    </m.StartProvider>
  );

  /**
   * On an ordinary screen, with nothing pointed at and nothing pressed.
   *
   * **The Dashboard has no panel any more** — its list of workspaces is in
   * the rail — so the surface this file is about is checked where it still
   * is. What the pair protects is unchanged: a browser must not be shown one
   * surface fewer than the window.
   */
  it("is drawn at rest on a destination that has one, in a window and in a tab", async () => {
    const { app, tab } = await both(railIn, { hash: "#/artifacts" });
    for (const html of [app, tab]) {
      expect(html).toContain("data-rail-panel");
      expect(html).toContain("Artifacts");
    }
  });

  /* And the Dashboard draws none, in either client: a panel there would be
     the workspace tree in the rail, drawn twice. */
  it("draws none on the Dashboard, in either client", async () => {
    const { app, tab } = await both(railIn);
    for (const html of [app, tab]) {
      expect(html).not.toContain("data-rail-panel");
      expect(html).toContain('data-testid="rail-projects"');
    }
  });

  /**
   * And no control on it claims to change its width, in either client.
   *
   * The assertion is on the **labels**, because that is what a regression
   * would reintroduce: a glyph saying *Hide this panel* with nothing able to
   * show it again is the one-way door this change removed.
   */
  it("offers no way to collapse it, in either client", async () => {
    const { app, tab } = await both(railIn, { hash: "#/artifacts" });
    for (const html of [app, tab]) {
      expect(html).not.toContain("Hide this panel");
      expect(html).not.toContain("Keep this panel open");
      expect(html).not.toContain("panel-float");
    }
    /* The window's bar held the third door to the same state. */
    const bar = await both((m) => <m.Titlebar serverId={HERE.id} onSwitch={() => {}} />);
    expect(bar.app).not.toContain("Hide the panel");
    expect(bar.app).not.toContain("Show the panel");
  });

  /* The palette's door is what the head keeps, and it is drawn in both — the
     keycap beside it is the half a browser does not get, which
     `installed-only.test.tsx` holds. */
  it("keeps the palette's door on the head in both", async () => {
    const { app, tab } = await both(railIn, { hash: "#/artifacts" });
    for (const html of [app, tab]) expect(html).toContain("Find anything");
  });

  /**
   * **And a workspace still has no panel beside it.** The sheet there is a
   * conversation and the room belongs to it, which is what the panel's
   * per-path answer was really saying before it was a stored preference.
   */
  it("leaves a workspace without one, as it always has", async () => {
    const { app, tab } = await both(railIn, { hash: "#/sessions/w_1" });
    for (const html of [app, tab]) expect(html).not.toContain("data-rail-panel");
  });
});

describe("the space the title bar used to take", () => {
  const css = readFileSync(new URL("../styles.css", import.meta.url), "utf8");
  const gate = readFileSync(new URL("../installed-app.ts", import.meta.url), "utf8");

  it("is zero in a tab, so an overlay that clears it clears nothing", () => {
    const at = css.indexOf('html[data-shell="browser"] {');
    expect(at, "an override keyed on the shell").toBeGreaterThan(-1);
    expect(css.slice(at, css.indexOf("}", at))).toMatch(/--chrome-title:\s*0/);
  });

  /** CSS cannot ask `bridge.native`, so the gate tells it — the same way
      `~/platform` tells it which desktop this is. */
  it("is told to the stylesheet by the gate itself", () => {
    expect(gate).toContain("documentElement.dataset.shell");
    expect(gate).toContain("installedApp() ?");
  });

  /** And the window keeps its gap: the controls it clears are still there. */
  it("is unchanged where there is a window", () => {
    const root = css.slice(css.indexOf("--chrome-title:"));
    expect(root).toMatch(/--chrome-title:\s*40px/);
  });
});
