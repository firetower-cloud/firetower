/**
 * What an installed app offers and a served page does not — both ways round,
 * for **every** module that asks the question.
 *
 * **Every assertion here is a pair, and the pair is the test.** Taking a
 * control away in a browser is easy to get right and easy to overdo, and the
 * way it is overdone is silent: a condition that is wrong in both directions
 * reads as a passing "it is absent in a browser" while the Tauri build has
 * quietly lost the same control. Ticket 06's hardest acceptance criterion is
 * that the installed build behaves *identically*, so each test renders or
 * calls the same thing twice with the one observable flipped.
 *
 * The seam is `~/bridge`, which is the only thing `~/installed-app` reads — so
 * what is flipped is the real observable and everything above it follows,
 * keycaps included. Nothing stubs the predicate itself.
 *
 * ## The first version of this covered five of fourteen, and nothing said so
 *
 * That is the defect this file's own shape now exists to prevent, and it is
 * not hypothetical: it is the third time on this branch that something passed
 * while asserting nothing — the cache rule that ran without a bundle, the
 * collision guard that asked a narrower question than the router, and this.
 * So `COVERED` below is checked against the source, the way
 * `destinations.test.ts` checks its two pane tables against each other: a
 * fifteenth module that reads `~/installed-app` and is not listed here fails
 * this file, and a listed module that stops reading it fails too.
 *
 * **Three gates cannot be reached by a render at all** — `App`'s dock badge
 * is inside a `useEffect`, `Shell`'s key claim is inside xterm's own handler,
 * and `Rail`'s keyboard is in an effect too. One more is drawn *and* asks the
 * question somewhere a render cannot see: `Workbench` keeps its keyboard in
 * an effect. Each exports its decision as a pure function for the half that
 * is out of reach, the way `Inspector.tsx` exports `tabsFor` and `shownTab`
 * for `inspector-tabs.test.ts`. The handlers call them; they do not
 * re-implement them.
 *
 * **Nothing is left uncovered, and that was not true an hour ago.** This file
 * recorded `Workbench` as impossible to render — "six `useSyncExternalStore`
 * sites with no server snapshot" — and marked it *measured*. It was not: five
 * of the six pass one, and the only blockers are `useSocket`, which throws
 * outside its provider, and `useConversation`, which is the single store in
 * the app without a server snapshot. Both are stood in for above and the
 * workbench draws. A comment in this codebase that says *measured* and is
 * wrong is worse than one that says nothing, so the claim is corrected here
 * rather than quietly dropped.
 *
 * `renderToStaticMarkup` with a seeded cache, as the earlier tickets
 * established: no jsdom, no testing-library, no network.
 */
import { beforeEach, describe, expect, it, vi } from "vitest";
import { readFileSync, readdirSync } from "node:fs";
import { join, sep } from "node:path";
import { fileURLToPath } from "node:url";
import { renderToStaticMarkup } from "react-dom/server";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { getMeQueryKey } from "~/api/generated/auth/auth";
import { getGetSessionQueryKey, getListSessionsQueryKey } from "~/api/generated/sessions/sessions";
import { getListHostsQueryKey } from "~/api/generated/hosts/hosts";
import { getGetUpdatesQueryKey, getListRunsQueryKey } from "~/api/generated/updates/updates";
import type { Backend, Fleet } from "~/fleet";
import type { Session, UpdateStatus } from "~/api/generated/model";

/* The shell, stood in for. A live object, so one test can ask the same thing
   both questions. */
const shell = vi.hoisted(() => ({
  bridge: {
    native: true,
    setTitle: () => {},
    setBadge: vi.fn(),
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

/* The shell's own API, so `update-shell.ts`'s installed branch can be seen
   reaching for it rather than only its browser branch returning early. Both
   halves matter: "asks nothing" means something only beside "asks". */
const tauri = vi.hoisted(() => ({ invoke: vi.fn(), getVersion: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: (...a: unknown[]) => tauri.invoke(...a) }));
vi.mock("@tauri-apps/api/app", () => ({ getVersion: () => tauri.getVersion() }));

/* The fleet is module state fed by a registry in `localStorage`; the screens
   here only ever read it, so it is handed over rather than hydrated. One
   Firetower, which is what a served page always has — and the installed half
   of each pair draws the switcher from that *same* fleet, so nothing here
   passes because the fleet is empty. */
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

/**
 * The two things a workspace needs that are not data.
 *
 * `useSocket` throws outside its provider, and `useConversation` is the one
 * `useSyncExternalStore` in the app with no server snapshot — React refuses a
 * static render outright for that, which is why `Workbench` could not be
 * drawn here before. Both are stood in for rather than worked around in
 * shipped code: giving `useConversation` a server snapshot would be changing
 * the app for a test's benefit, and it is a live subscription to a socket
 * that is genuinely absent here.
 */
vi.mock("~/api/socket", async (orig) => ({
  ...(await orig<typeof import("~/api/socket")>()),
  useSocket: () => ({ follow: () => () => {}, live: true }),
}));
vi.mock("~/api/conversation", async (orig) => {
  const real = await orig<typeof import("~/api/conversation")>();
  return {
    ...real,
    useConversation: () => ({
      conversation: real.nothing,
      echo: () => {},
      settle: () => {},
      remember: () => {},
      stopping: false,
      older: { more: false, loading: false, load: () => {} },
    }),
  };
});

/** The registry, which `Account` reads for the address it signed in on. */
vi.mock("~/servers", async (orig) => ({
  ...(await orig<typeof import("~/servers")>()),
  servers: () => [{ serverId: HERE.id, url: HERE.url, org: HERE.org, user: HERE.user, token: "t", addedAt: 0 }],
  forget: () => {},
}));

const STATUS: UpdateStatus = {
  current: "0.58.0",
  updateAvailable: false,
  hosts: [{ hostId: "h_1", name: "studio", online: true, drained: false, sessions: [], upgradable: false, mayUpgrade: false }],
  controlPlane: {
    version: "0.58.0",
    upgradable: true,
    mayUpgrade: true,
    updater: { configured: true, reachable: true },
  },
  channel: {
    channel: "general",
    recognised: true,
    switchable: true,
    pinned: false,
    tag: "general",
    offers: [],
    manifest: { packages: [], url: "https://releases.example/manifest.json" },
  } as unknown as UpdateStatus["channel"],
};

/** One workspace, so the workbench has something to draw. */
const WORK = {
  id: "s_1",
  agent: "ClaudeCode",
  hostId: "h_1",
  title: "A task",
  name: "work",
  branch: "main",
  status: "Idle",
  createdAt: "2026-11-01T00:00:00Z",
  mayWrite: true,
  path: "u/kevin",
} as unknown as Session;

function cache() {
  const c = new QueryClient({ defaultOptions: { queries: { retry: false, refetchOnMount: false } } });
  c.setQueryData(getMeQueryKey(), { user: { username: "kevin", role: "admin" }, organization: { name: "Acme" } });
  c.setQueryData(getGetUpdatesQueryKey(), STATUS);
  c.setQueryData(getListRunsQueryKey(), []);
  c.setQueryData(getListSessionsQueryKey(undefined), []);
  return c;
}

/**
 * Enough of a window for the navigation shim and the preferences.
 *
 * `hash` because the rail now draws a different thing at different addresses:
 * the Dashboard has no second panel and a `/configuration` address replaces
 * the rail with the Settings menu, so a render that wants one of those has to
 * say which address it is at.
 */
function stubWindow(hash = "#/") {
  vi.stubGlobal("window", {
    localStorage: { getItem: () => null, setItem: () => {}, removeItem: () => {} },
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
  Profile: typeof import("~/ui/ProfileMenu").Profile;
  SettingsMenu: typeof import("~/ui/ProfileMenu").SettingsMenu;
  RailFoot: typeof import("~/ui/ProfileMenu").RailFoot;
  Account: typeof import("~/ui/Account").Account;
  Updates: typeof import("~/ui/Updates").Updates;
  Rail: typeof import("~/ui/Rail").Rail;
  Resize: typeof import("~/ui/Resize").Resize;
  Workbench: typeof import("~/ui/Workbench").Workbench;
  StartProvider: typeof import("~/start").StartProvider;
  Who: typeof import("~/ui/Connect").Who;
};

/**
 * Render something once, with or without a shell around it.
 *
 * The modules are reset and re-imported per render because `~/installed-app`
 * is read during the render and `platform.ts` resolves the platform at
 * import — so a pair has to be two imports, not two calls.
 */
async function draw(
  installed: boolean,
  what: (m: Parts) => React.ReactElement,
  {
    platform = "MacIntel",
    here = HERE,
    hash = "#/",
    seed,
  }: { platform?: string; here?: Backend; hash?: string; seed?: (c: QueryClient) => void } = {},
): Promise<string> {
  vi.resetModules();
  vi.stubGlobal("navigator", { platform });
  stubWindow(hash);
  shell.bridge.native = installed;
  fleet.rows = [{ backend: here, sessions: [], error: null } satisfies Fleet];
  const [titlebar, menu, account, updates, rail, resize, workbench, start, connect] =
    await Promise.all([
      import("~/ui/Titlebar"),
      import("~/ui/ProfileMenu"),
      import("~/ui/Account"),
      import("~/ui/Updates"),
      import("~/ui/Rail"),
      import("~/ui/Resize"),
      import("~/ui/Workbench"),
      import("~/start"),
      import("~/ui/Connect"),
    ]);
  const client = cache();
  seed?.(client);
  return renderToStaticMarkup(
    <QueryClientProvider client={client}>
      {what({
        Titlebar: titlebar.Titlebar,
        Profile: menu.Profile,
        SettingsMenu: menu.SettingsMenu,
        RailFoot: menu.RailFoot,
        Account: account.Account,
        Updates: updates.Updates,
        Rail: rail.Rail,
        Resize: resize.Resize,
        Workbench: workbench.Workbench,
        StartProvider: start.StartProvider,
        Who: connect.Who,
      })}
    </QueryClientProvider>,
  );
}

/** Both answers for one rendering, so every assertion below is a pair. */
async function both(
  what: Parameters<typeof draw>[1],
  opts?: Parameters<typeof draw>[2],
): Promise<{ app: string; tab: string }> {
  return { app: await draw(true, what, opts), tab: await draw(false, what, opts) };
}

/** The same, for a module asked directly rather than rendered. */
async function bothOf<T>(ask: () => Promise<T> | T): Promise<{ app: T; tab: T }> {
  const run = async (installed: boolean) => {
    vi.resetModules();
    vi.stubGlobal("navigator", { platform: "MacIntel" });
    stubWindow();
    shell.bridge.native = installed;
    tauri.invoke.mockReset().mockResolvedValue(null);
    tauri.getVersion.mockReset().mockResolvedValue("0.58.0");
    shell.bridge.setBadge.mockReset();
    return ask();
  };
  return { app: await run(true), tab: await run(false) };
}

const titlebar = () => both((m) => <m.Titlebar serverId={HERE.id} onSwitch={() => {}} />);
/** The person's menu: Account, Updates, Appearance, Sign out. */
const profile = () =>
  both((m) => (
    <m.Profile
      backend={HERE}
      who="kevin"
      updates={{ label: "Updates", dot: false }}
      onClose={() => {}}
      onForgot={() => {}}
    />
  ));
/** The gear's menu, which is where the two switchers' doors are. */
const gear = (elsewhere = false) =>
  both((m) => (
    <m.SettingsMenu
      backend={HERE}
      elsewhere={elsewhere}
      onSwitchFiretower={() => {}}
      onSwitchOrganisation={() => {}}
      onGetTheApp={() => {}}
      onClose={() => {}}
    />
  ));
const rail = (hash = "#/") =>
  both(
    (m) => (
      <m.StartProvider>
        <m.Rail backend={HERE} onSwitch={() => {}} onForgot={() => {}} />
      </m.StartProvider>
    ),
    { hash },
  );

beforeEach(() => {
  shell.bridge.native = true;
});

/* ── The list that cannot be fallen out of ─────────────────────────────── */

/**
 * Every module that asks the question, and how this file answers for it.
 *
 * `rendered` — drawn twice by `renderToStaticMarkup`, asserted on both.
 * `called` — a module function invoked twice, with the bridge flipped.
 * `rule` — the gate lives in an effect or in xterm's key handler, which a
 * static render cannot reach, so the module exports its decision as a pure
 * function and that is asserted instead. Named per module rather than left to
 * be inferred, because *how* a thing is covered is the part that rots.
 *
 * `but` says what is **not** reached, where something is not. Nothing has one
 * today; the field stays because the next thing that cannot be covered should
 * be written down rather than left out, and the test below counts them so an
 * unexplained gap cannot appear silently.
 */
const COVERED: Record<string, { how: "rendered" | "called" | "rule"; by: string; but?: string }> = {
  "src/App.tsx": { how: "rule", by: "dockBadge — the gate is inside a useEffect" },
  "src/drag.ts": { how: "called", by: "drag.onMouseDown, which is a plain object's handler" },
  "src/update-shell.ts": { how: "called", by: "check, version and install, against a mocked shell API" },
  "src/update.ts": { how: "called", by: "look, then currentBuild" },
  "src/ui/Account.tsx": { how: "rendered", by: "the Forget control" },
  "src/ui/ProfileMenu.tsx": { how: "rendered", by: "the avatar's ember dot, and SettingsMenu for the Firetower switcher's door" },
  /* **It was `rendered`, and the thing that was rendered has gone.** The
     destinations carried `⌘1`–`⌘8` keycaps, withheld in a browser because
     Safari never delivers those chords; the numbers are deleted, so the rail
     draws nothing that depends on the predicate. What is left reads it inside
     a `useEffect`, which a static render cannot reach — so this is a `rule`
     now, covered by `railKey` the way `App` and `Shell` are. Changed rather
     than left saying `rendered`: a note about coverage that is no longer true
     is the same defect as a test that no longer checks anything. */
  "src/ui/Rail.tsx": { how: "rule", by: "railKey — the gate is inside a useEffect" },
  "src/ui/Resize.tsx": { how: "rendered", by: "the window's own resize strips" },
  "src/ui/Shell.tsx": { how: "rule", by: "terminalKey — the gate is inside xterm's key handler" },
  "src/ui/Titlebar.tsx": { how: "rendered", by: "the whole bar — it draws nothing at all in a browser" },
  "src/ui/Updates.tsx": { how: "rendered", by: "the This app section" },
  "src/ui/Connect.tsx": {
    how: "rendered",
    /* The Google button. It is the one control in the product whose gate is
       not *this window can do more* but *this window can do a thing the app
       cannot*, so the pair reads the other way round from every other row
       here: present in a browser, absent in the app. The reason is the one
       `Connect`'s own proxy branch has said in prose since it was written —
       a redirect needs somewhere to land, and an installed app has no
       address bar. */
    by: "the Continue with Google button, which only a browser can finish",
  },
  "src/ui/Workbench.tsx": {
    how: "rendered",
    /* The terminal button is the one of its three keycaps a render at rest
       reaches — the other two are behind the shell panel being open and the
       rail being collapsed, which a static render has no way to set. All
       three are the same call to the same function in one file, so what is
       asserted is the file reading it. The handler is `workbenchKey`. */
    by: "the terminal button's keycap; workbenchKey for the handler",
  },
};

describe("the list of gated modules", () => {
  /* The same walk `components/ui/reuse.test.ts` does, and for the same
     reason: the question is about imports rather than pixels, and a check
     that runs in two seconds is one people keep. `fileURLToPath` rather than
     `.pathname`, and posix separators, because both have broken a Windows
     runner in this repository before. */
  const ROOT = fileURLToPath(new URL("../", import.meta.url));
  const asking: string[] = [];
  const walk = (dir: string) => {
    for (const entry of readdirSync(dir, { withFileTypes: true })) {
      const path = join(dir, entry.name);
      if (entry.isDirectory()) {
        if (entry.name !== "generated") walk(path);
      } else if (/\.tsx?$/.test(entry.name) && !/\.test\.tsx?$/.test(entry.name)) {
        if (/from "~\/installed-app"/.test(readFileSync(path, "utf8"))) {
          asking.push(`src/${path.slice(ROOT.length).split(sep).join("/")}`);
        }
      }
    }
  };
  walk(ROOT);

  /**
   * **The ratchet.** The first version of this file covered five of fourteen
   * and nothing failed, because what a test file covers is invisible to every
   * other test. This makes it visible: add a fifteenth gate without a row
   * here and this fails on the next run, and take a gate away without
   * removing its row and it fails too.
   */
  it("is exactly the modules that read the predicate", () => {
    expect(asking.sort()).toEqual(Object.keys(COVERED).sort());
  });

  it("says how each one is covered, so the answer cannot be none", () => {
    for (const [module, { how, by }] of Object.entries(COVERED)) {
      expect(by, `${module} has no note saying how it is covered`).not.toBe("");
      expect(["rendered", "called", "rule"]).toContain(how);
    }
  });

  /* The gaps, counted. None — and the count is the assertion rather than the
     absence, so a gap arriving has to be written into the table to pass
     rather than simply going unmentioned. */
  it("reaches everything it lists, and says so where it does not", () => {
    const gaps = Object.entries(COVERED).filter(([, c]) => c.but);
    expect(gaps.map(([m]) => m)).toEqual([]);
  });
});

/* ── 1 · Multi-installation switching ──────────────────────────────────── */

describe("switching between Firetowers", () => {
  /* **Re-pointed from the person's menu to the gear's.** The row moved there
     to sit beside *Switch organisation* — the same question asked about a
     different object — and nothing about its gate changed: a served page has
     one Firetower, which is the origin it came from. */
  it("is the gear menu's second page, and its door is gone in a browser", async () => {
    const { app, tab } = await gear();
    expect(app).toContain("Switch Firetower");
    expect(app).toContain("In Acme");
    expect(tab).not.toContain("Switch Firetower");
    expect(tab).not.toContain("In Acme");
  });

  it("takes the menu's server mark with it", async () => {
    const { app, tab } = await gear();
    expect(app).toContain("server-mark");
    expect(tab).not.toContain("server-mark");
  });

  /* The rest of the two menus is untouched: the point is that one row went,
     not that a menu did. Checked in the browser render, because that is the
     one a mistake here would empty.

     **The four the owner's list does not name are the ones to hold onto.**
     Account, Updates, Appearance and Sign out are the person's menu, and
     dropping Sign out in a reshuffle would be a regression nobody asked
     for. */
  it("leaves everything else in both menus alone", async () => {
    const { tab } = await profile();
    for (const row of ["Account", "Updates", "Appearance", "Sign out"]) {
      expect(tab).toContain(row);
    }
    const cog = await gear();
    for (const row of ["Settings", "Get the mobile app"]) {
      expect(cog.tab).toContain(row);
    }
  });

  /* **The row names no organisation.** Signing out ends a session on a
     *Firetower*; with three memberships, *Sign out of Acme* is wrong about
     what ends and about which organisation it names — `backend.org` is the
     one that was signed in to, not the one being looked at. The Firetower is
     said in the confirmation, where the act is committed to. */
  it("signs out of a Firetower rather than of an organisation", async () => {
    const { app, tab } = await profile();
    for (const html of [app, tab]) {
      expect(html).toContain("Sign out");
      expect(html).not.toContain("Sign out of Acme");
    }
  });

  /* **The bar goes with the switcher, rather than keeping its sentence.** It
     kept `org / user` as text for a while, on the grounds that it is what a
     client for several Firetowers has to answer everywhere. With one, it
     answers nothing — and it was the last thing holding up a 40px row whose
     every other job is the window's. What the row has to be is *absent*,
     not merely emptied: the space across the top is the defect. */
  it("takes the whole title bar, mark, sentence and row alike", async () => {
    const { app, tab } = await titlebar();
    expect(app).toContain("server-mark");
    expect(app).toContain("Switch Firetower");
    expect(app).toContain("Acme");
    expect(app).toContain("kevin");
    expect(tab).toBe("");
  });

  it("takes the avatar's ember dot, because there is no elsewhere to be waited on in", async () => {
    const { app, tab } = await both((m) => (
      <m.RailFoot backend={HERE} waitingElsewhere onSwitch={() => {}} onForgot={() => {}} />
    ));
    expect(app).toContain('class="wait"');
    expect(app).toContain("someone is waiting elsewhere");
    expect(tab).not.toContain('class="wait"');
    expect(tab).not.toContain("someone is waiting elsewhere");
  });

  it("takes Forget off the account screen and leaves Sign out", async () => {
    const { app, tab } = await both((m) => <m.Account backend={HERE} onForgot={() => {}} />);
    expect(app).toContain("Forget this Firetower");
    expect(tab).not.toContain("Forget this Firetower");
    for (const html of [app, tab]) expect(html).toContain("Sign out");
  });

  /**
   * **Retired: the palette's Connect command.**
   *
   * It asked `commands()` for `c:connect` and asserted the entry present in
   * the window and absent in a browser. The palette was the one surface left
   * that still offered to go and find another Firetower, because it stayed
   * openable in a tab while the second panel's Search glyph existed. Both are
   * gone, so there is no list to ask and the assertion would have had no
   * subject.
   *
   * **The claim is unchanged and is already a pair, one describe up.**
   * `/connect`'s only door is *Connect a Firetower…* at the foot of the
   * Firetower switcher, and the switcher itself is reached through a gear-menu
   * row that *"is the gear menu's second page, and its door is gone in a
   * browser"* asserts present in the window and absent in a tab. Making a
   * second pair here would have been that one restated on a component that
   * draws the row in both clients — a test that passes because the gate is
   * somewhere else.
   *
   * The other half of what it checked — that every other address is offered
   * in both clients — is `nav-reachability.test.tsx`'s, which presses the
   * rows rather than reading a list of ids.
   */
});

/* ── 2 · What only a window can do ─────────────────────────────────────── */

describe("what only a window can do", () => {
  /* The traffic-light gutter, which needs a shell *and* a Mac — the two
     questions `~/installed-app` and `platform.ts` answer separately, read
     side by side at one call site. */
  it("reserves the traffic lights' gutter only inside the app", async () => {
    const { app, tab } = await titlebar();
    expect(app).toContain("var(--chrome-lights)");
    expect(tab).not.toContain("var(--chrome-lights)");
  });

  /* Off a Mac the window has no frame and draws its own buttons. Pinned to
     Windows rather than inherited from whatever machine the suite runs on,
     because the assertion is about the shell and not about the platform. */
  it("draws the window's own buttons off a Mac, and never in a browser", async () => {
    const { app, tab } = await both((m) => <m.Titlebar serverId={HERE.id} onSwitch={() => {}} />, { platform: "Win32" });
    for (const control of ["Minimize", "Maximize", "Close"]) expect(app).toContain(control);
    for (const control of ["Minimize", "Maximize", "Close"]) expect(tab).not.toContain(control);
  });

  /* The strips that resize a frameless window. Windows for the same reason as
     above: on a Mac the platform draws its own margin and these are never
     there, which would make the browser half pass for the wrong reason. */
  it("draws the resize strips only around a window that is ours", async () => {
    const { app, tab } = await both((m) => <m.Resize />, { platform: "Win32" });
    expect(app).toContain('data-resize="South"');
    expect(tab).not.toContain("data-resize");
  });

  it("answers nothing from a drag region in a browser", async () => {
    const pressed = await bothOf(async () => {
      const { drag } = await import("~/drag");
      let stopped = false;
      drag.onMouseDown({
        button: 0,
        preventDefault: () => void (stopped = true),
        target: { closest: () => null },
      } as unknown as React.MouseEvent<HTMLElement>);
      return stopped;
    });
    // The window is ours: the press starts a drag and stops the text cursor.
    expect(pressed.app).toBe(true);
    // The window is the browser's: the press is left alone entirely.
    expect(pressed.tab).toBe(false);
  });

  /**
   * The dock, through the rule the effect calls.
   *
   * `bridge.setBadge` is already a no-op in a browser, so this gate changes
   * nothing visible — it is the call site F4 deletes. Three answers, and the
   * third is the point: `null` means *take the badge off*, `undefined` means
   * *say nothing at all*, and collapsing them would put the gate back.
   */
  it("tells the dock a count, a clear, or nothing at all", async () => {
    const { dockBadge } = await import("~/App");
    expect(dockBadge(3, true)).toBe(3);
    expect(dockBadge(0, true)).toBe(null);
    expect(dockBadge(3, false)).toBe(undefined);
    expect(dockBadge(0, false)).toBe(undefined);
  });
});

/* ── 2b · The one thing only a browser can do ─────────────────────────── */

/**
 * **The pair that runs the other way round**, and the only one in this file.
 *
 * Every other row here is *the app can do more than the tab*. This is the
 * opposite: Google sign-in is a redirect out of this origin and back, and
 * the thing that receives it is an address bar. An installed app has none,
 * which is the same fact `Connect`'s proxy branch states in prose — *that
 * needs a browser, and the app cannot do it yet*.
 *
 * It is a pair for this file's whole reason. *The button is absent in the
 * app* passes just as well against a build where it is absent everywhere,
 * which is the shipped-nothing failure, so the browser half is what says
 * the feature exists at all.
 */
describe("signing in with Google", () => {
  /** A cloud deployment: the two passwordless ways, and no password. */
  const cloud = {
    version: "0.91.1",
    authModes: ["code", "google"],
    organization: "Acme",
    billingUrl: "https://acme.example/buy",
  };

  const door = (modes: string[]) =>
    both((m) => (
      <m.Who
        url="https://acme.example"
        boot={{ ...cloud, authModes: modes } as never}
        onIn={() => {}}
        onLocked={() => {}}
      />
    ));

  it("draws the Google button in a browser and not in the app", async () => {
    const { app, tab } = await door(["code", "google"]);
    expect(tab).toContain("Continue with Google");
    expect(app).not.toContain("Continue with Google");
  });

  /**
   * **And the email half is drawn on both**, which is what makes the row
   * above a statement about Google rather than about the whole page.
   *
   * Without this, a build that drew nothing at all in the installed app
   * would satisfy the pair — and that is a real failure mode here, because
   * the installed app reaching a cloud Firetower has to have a way in.
   */
  it("draws the address field in both, so the app is not left with nothing", async () => {
    const { app, tab } = await door(["code", "google"]);
    for (const half of [app, tab]) {
      /* The cloud door's heading, which the new onboarding took: it is the
         flow's first step, so the words are the flow's. Still the thing
         being asserted — that both halves draw the cloud page at all. */
      expect(half).toContain("Your coding agents, always on");
      expect(half).toContain("you@company.com");
    }
  });

  /* A deployment that offers Google and no code is the one where the app
     genuinely has nothing — and it must still not draw a button it cannot
     finish. The browser half is the control. */
  it("draws no button where Google is all there is, rather than a dead one", async () => {
    const { app, tab } = await door(["google"]);
    expect(tab).toContain("Continue with Google");
    expect(app).not.toContain("Continue with Google");
    expect(app).not.toContain("you@company.com");
  });

  /* And a deployment offering neither draws the password form it always
     drew, in both. The self-hoster's half of this release. */
  it("is the password form on a deployment that offers neither", async () => {
    const { app, tab } = await door(["password"]);
    for (const half of [app, tab]) {
      expect(half).toContain("Who are you here?");
      expect(half).not.toContain("Continue with Google");
      expect(half).not.toContain("Your coding agents, always on");
    }
  });
});

/* ── 3 · The app updating itself ───────────────────────────────────────── */

describe("the app updating itself", () => {
  it("draws This app only where there is an app to update", async () => {
    const { app, tab } = await both((m) => <m.Updates />);
    expect(app).toContain("This app");
    expect(tab).not.toContain("This app");
  });

  /* The half of that screen the ticket is explicit about keeping: it is about
     the control plane and the machines, which a browser is as entitled to as
     a window. */
  it("keeps the control plane and the machines either way", async () => {
    const { app, tab } = await both((m) => <m.Updates />);
    for (const html of [app, tab]) {
      expect(html).toContain("This Firetower");
      expect(html).toContain("Machines");
      expect(html).toContain("studio");
      expect(html).toContain("Check again");
    }
  });

  /* The shell's half of the update path, asked outright. "Asks nothing" means
     something only beside "asks": the installed answer has to reach the
     shell's own API, or a browser returning null would pass against a module
     that had stopped working altogether. */
  it("asks the shell for a release only where there is a build to move", async () => {
    const asked = await bothOf(async () => {
      const { check } = await import("~/update-shell");
      const answer = await check(null);
      return { answer, invoked: tauri.invoke.mock.calls.map((c) => c[0]) };
    });
    expect(asked.app.invoked).toContain("update_check");
    expect(asked.tab.invoked).toEqual([]);
    expect(asked.tab.answer).toBeNull();
  });

  it("says which build this is only where there is one", async () => {
    const said = await bothOf(async () => {
      const { version } = await import("~/update-shell");
      return version();
    });
    expect(said.app).toBe("0.58.0");
    expect(said.tab).toBeNull();
  });

  it("refuses an install in a browser rather than reaching for a shell", async () => {
    const tried = await bothOf(async () => {
      const { install } = await import("~/update-shell");
      return install().then(
        () => "installed" as const,
        (e: Error) => e.message,
      );
    });
    expect(tried.app).toBe("installed");
    expect(tried.tab).toBe("There is nothing to install — check again.");
  });

  /* And the watch above it, which is what would light the avatar's `.news`
     mark for this app's own build. In a browser it never finds anything,
     which is what leaves that mark to the deployment alone. */
  it("never finds a newer build of itself in a browser", async () => {
    const found = await bothOf(async () => {
      tauri.invoke.mockResolvedValue({ version: "0.59.0", currentVersion: "0.58.0", notes: null, channel: null });
      const { look, currentBuild } = await import("~/update");
      await look();
      return currentBuild().newer;
    });
    expect(found.app).toBe("0.59.0");
    expect(found.tab).toBeNull();
  });
});

/* ── 4 · The shortcuts ─────────────────────────────────────────────────── */

describe("the shortcuts, where they are drawn", () => {
  /**
   * **Re-pointed: the bar has no keycap left to withhold.**
   *
   * It asserted `Hide the panel  ⌘\` in the window against an empty string in
   * a browser. The toggle has gone with the panel's collapsed state — there
   * was one pointer route back from a collapsed panel, the hover preview, and
   * retiring hover retired it — so the window half would fail and the browser
   * half would have gone on passing over an empty string, which it does for
   * every reason at once.
   *
   * What the pair is about is unchanged and is now stated without a shortcut
   * in it: the bar is the window's and a browser is given no emptied version
   * of it. The two controls that are left on it are named, so "draws
   * something" cannot be satisfied by a stray wrapper.
   */
  it("draws the bar in a window and nothing at all in a browser", async () => {
    const { app, tab } = await titlebar();
    expect(app).toContain("Switch Firetower");
    expect(app).toContain("server-mark");
    /* And no keycap on it, in the client that would have had one. */
    expect(app).not.toContain("⌘\\");
    expect(tab).toBe("");
  });

  /**
   * **Settings is a row again, and it still advertises no key.**
   *
   * This used to read *there being no Settings to open* and asserted the word
   * absent from the person's menu. Settings is a place again — its own page
   * with a sixteen-row menu — so the row is back, in the gear's menu, and
   * what survives of the old assertion is the half that was really about the
   * keyboard: `railKey` claims no `⌘,`, so nothing may draw one. A keycap for
   * a key nothing listens for is `STYLE.md`'s fifth rule inverted.
   */
  it("advertises no ⌘, anywhere, on a row that is a place again", async () => {
    const { app, tab } = await gear();
    expect(app).not.toContain("⌘,");
    expect(tab).not.toContain("⌘,");
    for (const html of [app, tab]) expect(html).toContain("Settings");
    const person = await profile();
    expect(person.app).not.toContain("⌘,");
    expect(person.tab).not.toContain("⌘,");
  });

  /**
   * **Re-pointed, because its subject was deleted rather than gated.**
   *
   * This read `for n of [1..8]` twice: the window had to draw `⌘1`–`⌘8` and a
   * browser had to draw none of them. The numbers are gone from both, so the
   * first half fails outright and the second half would have passed over
   * nothing — the exact shape this file was written against.
   *
   * What is worth asserting now is the pair the other way up: **no number
   * appears on the rail in either client**, and every row is still a named,
   * labelled control in both. A digit creeping back as a keycap is the
   * regression, and it would arrive in the window first.
   *
   * The panel beside the rail is pinned by default, so one render reaches
   * both surfaces and a stray keycap anywhere in the pair fails this.
   */
  it("draws no number keycap on the rail in either client, and keeps every row named", async () => {
    const { app, tab } = await rail();
    for (const n of [1, 2, 3, 4, 5, 6, 7, 8]) {
      expect(app).not.toContain(`⌘${n}`);
      expect(tab).not.toContain(`⌘${n}`);
    }
    for (const html of [app, tab]) {
      for (const label of ["New", "Artifacts", "Schedules"]) {
        expect(html).toContain(`aria-label="${label}"`);
      }
      /* And none of the ones that left is still drawn as a row. **Tasks is
         on this list rather than quietly off the one above it**: dropping a
         label from a loop leaves a test that passes without checking the row
         is gone, which is how a row survives being removed on paper. */
      for (const label of ["Dashboard", "Customize", "Repositories", "Machines", "Organisation", "Tasks"]) {
        expect(html).not.toContain(`aria-label="${label}"`);
      }
    }
  });

  /**
   * **Retired: the second panel's two keycaps.**
   *
   * It was three keycaps and three controls, then two, then one. *Hide this
   * panel* and the backslash went when the panel stopped being collapsible;
   * *New workspace* and the `N` chord went with the Dashboard's panel,
   * because the row was the same address as the rail's own **New**. What was
   * left was the palette's door on the panel's head — and the panel has gone
   * too.
   *
   * **The `N` chord is still bound and is advertised nowhere**, which is the
   * state the whole rewrite ends in: the rail draws no keycaps, and the two
   * surfaces that used to carry one — the panel's head and the palette's New
   * row — have both gone. `railKey` claiming it in a window and nothing in a
   * browser is the pair that matters, and the describe below holds it.
   *
   * Asserted here so that a keycap reappearing on a surface that cannot
   * listen for one fails.
   */
  it("draws no panel keycap anywhere, there being no panel", async () => {
    const { app, tab } = await rail("#/artifacts");
    for (const html of [app, tab]) {
      expect(html).not.toContain("Find anything");
      expect(html).not.toContain("New workspace");
      expect(html).not.toContain("Hide this panel");
      expect(html).not.toContain("⌘K");
      expect(html).not.toContain("⌘\\");
    }
  });

  /**
   * The workbench, which is where the window's other three keys are named.
   *
   * It needs a workspace, a socket and a conversation to draw at all — the
   * first is seeded, the other two are stood in for above. The terminal
   * button is the one of its three keycaps a render at rest reaches: the
   * other two are behind state a static render has no way to set, the shell
   * panel being open and the rail being collapsed. All three are the same
   * call to the same function in the same file, so what is asserted here is
   * the file reading it, not one of three independent decisions.
   */
  it("takes ⌘J off the terminal button and leaves the button", async () => {
    const { app, tab } = await both(
      (m) => <m.Workbench backend={HERE} workspace="s_1" />,
      {
        seed: (c) => {
          c.setQueryData(getListSessionsQueryKey(undefined), [WORK]);
          c.setQueryData(getGetSessionQueryKey("s_1"), WORK);
          /* `compute.type` rather than a bare row: `useHosts` filters on it,
             and a host without one is what `machineGone` reads as retired. */
          c.setQueryData(getListHostsQueryKey(), [
            { hostId: "h_1", name: "studio", state: "Online", compute: { type: "Server" } },
          ]);
        },
      },
    );
    expect(app).toContain('title="Terminal  ⌘J"');
    expect(tab).toContain('aria-label="Terminal"');
    expect(tab).toContain('title="Terminal"');
    expect(tab).not.toContain("⌘J");
  });

  /**
   * **Retired: the palette's keycaps, which had already been down to one.**
   *
   * It asserted `⌘1` and `⌘N` on the window render against no `⌘` at all in a
   * browser. `⌘1` went with the number keys in T1 and the half checking it
   * was re-pointed then; `⌘N` was the one hint the palette had left. The
   * palette is deleted, so there is no render to put either half on and
   * nothing would have failed if the keycaps had quietly come back.
   *
   * **The chord it advertised is still bound**, and the pair that matters
   * moved with it: `railKey` claims `⌘N` in a window and nothing in a
   * browser, which the describe below asserts. The one place the keycap was
   * drawn has gone, so there is nothing left to draw it wrong.
   */
});

/**
 * The shortcuts, where they are *listened for*.
 *
 * Three handlers, none of which a static render can reach — they are built
 * inside a `useEffect` or inside xterm's key handler. Each exports its
 * decision; the handler calls it and does the `preventDefault` for whatever
 * it claims, so a key this answers `null` for is a key nothing prevents.
 */
describe("the shortcuts, where they are listened for", () => {
  const chord = (key: string) => ({ key, metaKey: true, ctrlKey: false, altKey: false });
  const local = (key: string) => ({ key, metaKey: false, ctrlKey: true, altKey: false });
  const where = (installed: boolean) => ({ installed, inTerminal: () => false, path: "/" });

  /**
   * **Retired: the eight numbers are not gated in a browser, they do not
   * exist.**
   *
   * This asserted that `⌘1` and `⌘8` claimed an address in the window and
   * nothing in a tab. `railKey` has no `{ at: "go" }` variant to return and
   * `DESTINATIONS` has no `key` field to match, so both halves would have
   * answered `null` for the trivial reason and the test would have gone on
   * passing while checking nothing in either client. Replaced by the
   * assertion that the digits are claimed by **nobody**, which is the fact
   * that is now true and the one a regression would break.
   *
   * The installed/browser pair this file exists for has not been given up:
   * the test below holds it for every key the rail still binds.
   */
  it("claims no digit at all, in either client", async () => {
    const { railKey } = await import("~/ui/Rail");
    for (const n of ["1", "2", "3", "4", "5", "6", "7", "8"]) {
      expect(railKey(chord(n), where(true))).toBeNull();
      expect(railKey(chord(n), where(false))).toBeNull();
    }
  });

  /**
   * **One chord left, and the two that went are asserted unbound rather than
   * dropped.**
   *
   * `⌘\` was the rail's toggle for the second panel's width and `⌘K` opened
   * the palette; neither surface exists. A window that still swallowed either
   * would be preventing a keystroke on behalf of nothing — `STYLE.md`'s fifth
   * rule inverted, and the same defect as a keycap for a key nothing listens
   * for.
   *
   * Inside a workspace the backslash is the workbench's and always was, and
   * inside the terminal `⌘K` clears the buffer; both are other handlers' and
   * are asserted in their own pairs below.
   */
  it("and ⌘N with them, and neither ⌘K nor ⌘\\ with anyone", async () => {
    const { railKey } = await import("~/ui/Rail");
    expect(railKey(chord("n"), where(true))).toEqual({ at: "new" });
    expect(railKey(chord("n"), where(false))).toBeNull();
    for (const gone of ["k", "\\"]) {
      for (const installed of [true, false]) {
        expect(railKey(chord(gone), where(installed)), gone).toBeNull();
      }
    }
  });

  /**
   * **⌘, is claimed by nothing, in the app and in a browser alike.**
   *
   * It meant Settings, and Settings' last pane was the Vault — so the key
   * opened one pane under a name for a category, which is the profile-menu
   * row this change removed, one keystroke along. The Vault is the
   * Organisation destination's now and ⌘8 reaches it. Both of those have
   * since gone too: the Vault is a row in the Settings menu, and no key
   * opens it.
   *
   * Asserted rather than deleted: a key the rail answers `null` for is a key
   * the handler does not `preventDefault`, so ⌘, reaches the page and the
   * browser instead of being swallowed by a window that does nothing with it.
   */
  it("claims ⌘, for nothing, now that Settings is not a place", async () => {
    const { railKey } = await import("~/ui/Rail");
    expect(railKey(chord(","), where(true))).toBeNull();
    expect(railKey(chord(","), where(false))).toBeNull();
  });

  /**
   * **Re-pointed again, `⌘K` → `⌘N`, and this is the file's named case.**
   *
   * It has now been re-pointed twice for the same reason, which is why the
   * reasoning is kept rather than replaced. It first pressed `⌘8` on three of
   * its four assertions: each proved a *real* claim being refused by the
   * guard it names. When the number keys went, `railKey` answered `null` for
   * the trivial reason and the wrong-modifier and focused-terminal guards
   * stopped being checked at all — silently, with the suite green. It was
   * re-pointed to `⌘K`, which was then the clearest bound chord.
   *
   * The palette has gone and `⌘K` is unbound, so the same thing would have
   * happened a second time. **`⌘N` is the replacement and is the last chord
   * this handler claims**, which makes this the one key left that can prove a
   * guard at all.
   *
   * The paired line showing the claim being refused *from* is what caught it
   * both times: when the chord goes dead the pairing fails first, so the
   * refusals cannot go quietly vacuous. If `⌘N` is ever unbound, this test
   * fails rather than thins — and at that point `railKey` claims nothing and
   * the guards have nothing left to guard.
   */
  it("still refuses what it always refused inside the app", async () => {
    const { railKey } = await import("~/ui/Rail");
    // The claim these guards are refusing, so none of them can go vacuous.
    expect(railKey(chord("n"), where(true))).toEqual({ at: "new" });
    // Not the window's modifier.
    expect(railKey(local("n"), where(true))).toBeNull();
    // A focused terminal owns the keyboard.
    expect(railKey(chord("n"), { installed: true, inTerminal: () => true, path: "/" })).toBeNull();
    // And a chord nothing binds is nobody's.
    expect(railKey(chord("z"), where(true))).toBeNull();
  });

  it("the workbench keeps ⌃2 in both clients and loses ⌘\\ ⌘J ⌘W in a browser", async () => {
    const { workbenchKey } = await import("~/ui/Workbench");
    const at = (installed: boolean) => ({ installed, inTerminal: false });
    /* **The local modifier is not what was being argued about.** No browser
       claims Ctrl with a digit on a Mac, so the inspector's tab is as real on
       a served page as in the window.

       **⌃1 and ⌃3 are in the loop as `null` rather than dropped from it.**
       ⌃1 was Diff and ⌃3 was Ship; both tabs were removed on the owner's
       instruction and both chords are left deliberately unbound rather than
       pointed at whatever is still in the strip — ⌘P's argument, above, and
       the same one. A key that is refused on every surface is exactly the
       claim this file exists to make, and "it does nothing" is the kind of
       claim that rots silently if nobody presses it. */
    for (const installed of [true, false]) {
      expect(workbenchKey(local("1"), at(installed))).toBeNull();
      expect(workbenchKey(local("2"), at(installed))).toEqual({ at: "side", side: "files" });
      expect(workbenchKey(local("3"), at(installed))).toBeNull();
    }
    expect(workbenchKey(chord("\\"), at(true))).toEqual({ at: "panel" });
    expect(workbenchKey(chord("j"), at(true))).toEqual({ at: "terminal" });
    expect(workbenchKey(chord("w"), at(true))).toEqual({ at: "close" });
    for (const k of ["\\", "j", "w"]) expect(workbenchKey(chord(k), at(false))).toBeNull();
  });

  it("still refuses what the workbench always refused", async () => {
    const { workbenchKey } = await import("~/ui/Workbench");
    /* **One of these used to be a viewer being refused ⌃3**, the Commit
       panel's chord, and `where` carried a `mayAct` for it alone. The tab has
       gone and nothing this function decides turns on who is looking any
       more; what a viewer may not do is still asserted, on the controls that
       still read `mayAct`, in `workbench-keys.test.tsx`. */
    // A focused terminal owns everything but ⌘J, which is about the panel.
    expect(workbenchKey(chord("\\"), { installed: true, inTerminal: true })).toBeNull();
    expect(workbenchKey(chord("j"), { installed: true, inTerminal: true })).toEqual({ at: "terminal" });
    /* **⌃2, not ⌃1.** This line read ⌃1 until the Diff tab went, and the
       merge left it asserting that an unbound chord does nothing in a
       terminal — which it also does everywhere else, so the terminal gate
       could have been deleted with this still green. The claim is that a
       *bound* pane chord is refused while the terminal has the keyboard, and
       ⌃2 is the only one left that can make it. */
    expect(workbenchKey(local("2"), { installed: true, inTerminal: true })).toBeNull();
  });

  /* The one shortcut a served page keeps, and the one removal with no button
     behind it — the door there is the one every terminal has, `clear`. */
  it("the terminal keeps ⌘F in both and loses ⌘K in a browser", async () => {
    const { terminalKey } = await import("~/ui/Shell");
    expect(terminalKey("f", true)).toBe("find");
    expect(terminalKey("f", false)).toBe("find");
    expect(terminalKey("k", true)).toBe("clear");
    expect(terminalKey("k", false)).toBeNull();
    /* Copy is claimed in both, and that is not an installed-only decision: no
       platform can copy an xterm selection, because xterm never makes a DOM
       one. Paste still is the browser's — it needs no help in either. */
    for (const installed of [true, false]) {
      expect(terminalKey("c", installed)).toBe("copy");
      expect(terminalKey("v", installed)).toBeNull();
    }
  });
});

/* ── What must not change ──────────────────────────────────────────────── */

describe("what must not change", () => {
  /* Dimmed, never red, and never gone. One control plane can still be out of
     reach — a VPN that is off is the case the memo predicts — and that rule
     was about reachability rather than about having several, so neither the
     bar's button becoming text nor the bar going entirely may take the dark
     case with it. */
  it("still names a Firetower that cannot be reached, where there is a bar", async () => {
    const dark: Backend = { ...HERE, reach: "unreachable" };
    const { app } = await both((m) => <m.Titlebar serverId={dark.id} onSwitch={() => {}} />, { here: dark });
    expect(app).toContain("Acme");
    expect(app).toContain("kevin");
    expect(app).not.toContain("brick");
    // The mark says so in the one allowed way.
    expect(app).toContain('data-reach="unreachable"');
  });

  /**
   * **And the rule itself is the rows', which is where a browser still has
   * it.** The title bar went, so this is the pair that matters now: a dark
   * Firetower's work stays on screen in both clients, dimmed by `.stale` and
   * not by anything red, because a list that empties itself when the network
   * drops reads as work being lost. Nothing in this file may be read as
   * licence to gate that on the shell — `~/installed-app` says so in as many
   * words — and with the bar gone this is the assertion standing behind it.
   */
  it("keeps a dark Firetower's rows on screen in both, dimmed and never red", async () => {
    const dark: Backend = { ...HERE, reach: "unreachable" };
    const { app, tab } = await both(
      (m) => (
        <m.StartProvider>
          <m.Rail backend={dark} onSwitch={() => {}} onForgot={() => {}} />
        </m.StartProvider>
      ),
      { here: dark },
    );
    for (const html of [app, tab]) {
      expect(html).toContain("stale");
      /* **The rows, which are the rail's now.** This read *Workspaces* — the
         head of the panel the list used to sit in — and that head has gone
         with the panel. The claim is about the rows staying on screen when a
         Firetower is dark, so it is asked of the tree that holds them. */
      expect(html).toContain('data-testid="rail-projects"');
      expect(html).not.toContain("brick");
    }
  });

  /**
   * `platform.ts` decides what a modifier is *called* and is untouched by any
   * of this — which is only visible off a Mac, where the window's modifier is
   * Ctrl and is written out. The pair is the point: the name is the
   * platform's, and whether there is a shortcut at all is this ticket's.
   *
   * **Re-pointed off the title bar, which has no shortcut left to name.** Its
   * `⌘\` went with the panel's collapsed state. The rail's panel is where
   * `⌘K` is written now, and it is the same `advertisedKey` reading the same
   * `~/platform` — so the question is unchanged and the surface asking it is
   * one that still asks.
   */
  it("leaves the modifier's name to the platform", async () => {
    const { app, tab } = await bothOf(async () => {
      vi.stubGlobal("navigator", { platform: "Win32" });
      const { advertisedKey } = await import("~/installed-app");
      return advertisedKey("N") ?? "nothing";
    });
    expect(app).toBe("Ctrl+N");
    expect(tab).toBe("nothing");
  });
});
