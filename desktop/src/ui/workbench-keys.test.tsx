/**
 * @vitest-environment jsdom
 *
 * The workbench's keyboard, **as the effect that registers it**.
 *
 * ## Why this file has a DOM when nothing else in `ui/` does
 *
 * `workbenchKey` is pure and exported and already has a table beside it in
 * `inspector-tabs.test.ts`. That table was green while every chord in the
 * product threw.
 *
 * The listener is registered in a `useEffect` above `if (!place) return`, and
 * it closed over `const mayAct`, which is declared a hundred lines *below*
 * that return. The first render of a workbench is the loading one — `place`
 * is undefined until `get_session` answers — so that render leaves the scope
 * before `mayAct` is initialised, and the effect, which runs after the render
 * returns either way, captures a binding stuck in the temporal dead zone for
 * the life of the component. `[]` as the dependency list is what makes it for
 * the life of the component: the listener from render one is the only one
 * there is ever going to be.
 *
 * Every keystroke on `window` then threw `ReferenceError: Cannot access
 * 'mayAct' before initialization`, because the object handed to
 * `workbenchKey` is built — and `mayAct` read — before the function that
 * would have ignored the key is even called. Not three shortcuts: every key,
 * including the ones that reach something else afterwards.
 *
 * None of that is reachable without running the effect. `renderToStaticMarkup`
 * does not run effects, and a test that asserts `addEventListener` was called
 * passes against this bug with the handler still broken — which is the shape
 * of the sixteen checks-that-check-nothing found this fortnight. So: jsdom,
 * one file, `createRoot`, real `keydown` events on the real `window`, and the
 * assertions are what the workbench *draws* afterwards.
 *
 * ## The loading render is the fixture, not an edge case
 *
 * `mount` renders once with `get_session` unanswered and then answers it. A
 * fixture that seeded the session up front would reach `const mayAct` on the
 * first render, initialise the binding, and pass against the shipped code.
 *
 * ## `mayAct` is no longer in the listener, and this file did not shrink
 *
 * `⌃3` opened the inspector's Ship tab and was the one chord that asked who
 * was looking; the tab has been removed and the chord with it, so
 * `workbenchKey` takes no `mayAct` and the dependency list is `[]` again.
 * **That does not make the shape of the bug unreachable** — anything else
 * declared below the early return and read by this hook lands in the same
 * dead zone — so every case here still presses a real key and still asserts
 * `thrown()` is empty, which is the assertion that actually caught it.
 *
 * And `mayAct` is still asserted, further down, on the three header controls
 * that read it. A test deleted with its subject is how a suite stops checking
 * anything while staying green, and this was the only place a viewer's
 * workbench was ever drawn.
 */
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { getGetSessionQueryKey, getListSessionsQueryKey } from "~/api/generated/sessions/sessions";
import { getMeQueryKey } from "~/api/generated/auth/auth";
import { getListProjectsQueryKey } from "~/api/generated/projects/projects";
import { getListReposQueryKey } from "~/api/generated/repos/repos";
import { getListProvidersQueryKey } from "~/api/generated/providers/providers";
import {
  getListArtifactsQueryKey,
  getSessionArtifactFoldersQueryKey,
} from "~/api/generated/artifacts/artifacts";
import type { Backend } from "~/fleet";
import type { Session } from "~/api/generated/model";

/* ── The shell, which is what gates every chord but the inspector's ──────── */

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

/* ── The panes, stood in for ─────────────────────────────────────────────
 *
 * Each one reports the state the keyboard moves and nothing else. The
 * question here is which state a chord lands on, and mounting xterm, a
 * conversation and a file tree to ask it would be mounting most of the
 * application to read two booleans and a string.
 */
vi.mock("~/ui/Inspector", () => ({
  Inspector: ({ tab }: { tab: string }) => <div data-testid="inspector" data-tab={tab} />,
}));
vi.mock("~/ui/Shell", () => ({
  Shell: ({ showing }: { showing: boolean }) => (
    <div data-testid="shell" data-showing={String(showing)} />
  ),
}));
/* The conversation reports that it is on screen, and carries the one control
   the close chord needs something to act on. ⌘W closes the tab in front, and
   a file opened from the conversation is the only way a workspace gets a
   second tab at all — so the stub has to offer that and nothing else. */
vi.mock("~/ui/Chat", () => ({
  Chat: ({ onOpenFile }: { onOpenFile: (path: string, keep?: boolean) => void }) => (
    <div data-testid="chat">
      <button data-testid="open-a-file" onClick={() => onOpenFile("src/lib.rs", true)} />
    </div>
  ),
}));
vi.mock("~/ui/Repositories", () => ({ Repositories: () => null }));
vi.mock("~/ui/AddAgent", () => ({ AddAgent: () => null }));
vi.mock("~/ui/PortPicker", () => ({ PortPicker: () => null }));
vi.mock("~/ui/FileTab", () => ({ FileTab: () => null }));
vi.mock("~/ui/ImageTab", () => ({ ImageTab: () => null }));
vi.mock("~/ui/PreviewTab", () => ({ PreviewTab: () => null }));
vi.mock("~/ui/ArtifactTab", () => ({ ArtifactTab: () => null }));
vi.mock("~/ui/Sharing", () => ({ WhoCanAccess: () => null }));

/* ── The workspace ───────────────────────────────────────────────────────── */

const HERE: Backend = {
  id: "s_acme",
  org: "Acme",
  user: "kevin",
  mark: "Ac",
  url: "https://acme.example",
  reach: "live",
};

const WORKSPACE = "w_1";

const session = (mayWrite: boolean): Session =>
  ({
    id: WORKSPACE,
    workspaceId: WORKSPACE,
    name: "the readiness panel",
    agent: "ClaudeCode",
    status: "Working",
    hostId: "h_1",
    path: "u.kevin.the-readiness-panel",
    createdAt: "2026-12-29T10:00:00Z",
    branch: "fix/readiness",
    checkouts: [],
    mayWrite,
    maySpeak: mayWrite,
  }) as unknown as Session;

function cache(mayWrite: boolean) {
  const c = new QueryClient({
    defaultOptions: { queries: { retry: false, refetchOnMount: false, enabled: false } },
  });
  c.setQueryData(getListSessionsQueryKey(undefined), []);
  c.setQueryData(getMeQueryKey(), { user: { username: "kevin", slug: "kevin", role: "admin" } });
  c.setQueryData(getListProjectsQueryKey(), []);
  c.setQueryData(getListReposQueryKey(), []);
  c.setQueryData(getListProvidersQueryKey(), []);
  c.setQueryData(getListArtifactsQueryKey(), []);
  c.setQueryData(getSessionArtifactFoldersQueryKey(WORKSPACE), []);
  /* **`get_session` is deliberately left unanswered.** It is what `place` is
     built from, so the first render returns early — which is the render that
     registers the listener and the whole of why this bug exists. It is
     answered in `mount`, after that render has happened. */
  return c;
}

type Chord = { key: string; meta?: boolean; ctrl?: boolean; alt?: boolean };

type Mounted = {
  press: (chord: Chord) => Promise<void>;
  /** The rail, as the inspector's current tab, or `null` when it is shut. */
  rail: () => string | null;
  /** The terminal, as whether it is showing, or `null` when there is none. */
  terminal: () => string | null;
  /** Open `src/lib.rs` from the conversation, kept rather than previewed. */
  openAFile: () => Promise<void>;
  /**
   * The tab strip, by label.
   *
   * Empty where there is no strip — it is drawn only above one tab, so a
   * workspace with nothing but the conversation has none, which is both the
   * opening state and what closing the last file goes back to.
   */
  tabs: () => string[];
  /** Which tab is in front, or `null` where there is no strip. */
  inFront: () => string | null;
  /** Whether the conversation is the pane being drawn. */
  conversation: () => boolean;
  /**
   * The header controls that read `mayAct`, in the order they are drawn, by
   * the name each is offered under. Empty is a viewer's workbench.
   */
  acts: () => string[];
  /** The workspace's name in the header, however it is drawn. */
  name: () => string | null;
  thrown: () => Error[];
};

let root: Root | null = null;
let host: HTMLElement | null = null;

/**
 * A workbench on screen, through the render that used to break it.
 *
 * `platform` decides which modifier is the window's: `isGlobalMod` reads
 * `navigator`, and `platform.ts` resolves it at import, so the pair has to be
 * two module graphs rather than two calls. `browser-chrome.test.tsx` does the
 * same thing for the same reason.
 */
async function mount({ platform = "MacIntel", mayWrite = true } = {}): Promise<Mounted> {
  vi.resetModules();
  vi.stubGlobal("navigator", { platform, userAgent: platform });

  const thrown: Error[] = [];
  /* A listener that throws does not stop the page, it reports — so the
     failure this file is about reaches a test only if that report is caught.
     `jsdom` routes an uncaught listener error through `window.onerror`. */
  const onError = (e: ErrorEvent) => {
    thrown.push((e.error as Error) ?? new Error(e.message));
    e.preventDefault();
  };
  window.addEventListener("error", onError);

  const { Workbench } = await import("~/ui/Workbench");
  const client = cache(mayWrite);

  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);

  await act(async () => {
    root!.render(
      <QueryClientProvider client={client}>
        <Workbench backend={HERE} workspace={WORKSPACE} />
      </QueryClientProvider>,
    );
  });

  /* The session arrives, and the workbench draws. The listener registered
     during the render above is the one that is still on `window`. */
  await act(async () => {
    client.setQueryData(getGetSessionQueryKey(WORKSPACE), session(mayWrite));
    /* React Query notifies its observers off its own scheduler, so a `act`
       that only drains microtasks can return before the render it caused.
       Letting the macrotask queue run is what makes this deterministic —
       without it the workbench was still *Opening…* for some of the tests
       in this file and not others. */
    await new Promise((r) => setTimeout(r, 0));
  });

  const find = (id: string) => host!.querySelector(`[data-testid="${id}"]`);
  return {
    press: async (chord) => {
      await act(async () => {
        window.dispatchEvent(
          new KeyboardEvent("keydown", {
            key: chord.key,
            metaKey: !!chord.meta,
            ctrlKey: !!chord.ctrl,
            altKey: !!chord.alt,
            bubbles: true,
            cancelable: true,
          }),
        );
      });
    },
    rail: () => find("inspector")?.getAttribute("data-tab") ?? null,
    terminal: () => find("shell")?.getAttribute("data-showing") ?? null,
    openAFile: async () => {
      const open = find("open-a-file") as HTMLButtonElement | null;
      if (!open) throw new Error("the conversation is not on screen");
      await act(async () => {
        open.click();
      });
    },
    tabs: () =>
      [...host!.querySelectorAll('[role="tab"]')].map(
        (tab) => tab.querySelector(".nm")?.textContent ?? "",
      ),
    inFront: () =>
      host!.querySelector('[role="tab"][aria-selected="true"] .nm')?.textContent ?? null,
    conversation: () => !!find("chat"),
    /* `aria-label` for the two glyphs and `title` for the name, which is how
       each is actually named on screen — `IconButton` sets both, the rename
       is a bare `<button title="Rename">`, and a viewer's name is a `<span>`
       with neither. Filtered rather than asserted one at a time so that the
       viewer's answer is the empty list and cannot pass by drawing something
       this forgot to look for. */
    acts: () =>
      ["Another agent here", "Terminal", "Rename"].filter(
        (of) => !!host!.querySelector(`[aria-label="${of}"], [title="${of}"]`),
      ),
    name: () => host!.querySelector(".whead .nm")?.textContent ?? null,
    thrown: () => thrown,
  };
}

beforeEach(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  shell.bridge.native = true;
});

afterEach(() => {
  if (root) act(() => root!.unmount());
  host?.remove();
  root = null;
  host = null;
  vi.unstubAllGlobals();
});

/* On a Mac the window's modifier is ⌘ and the pane's is ⌃. */
const CMD = (key: string): Chord => ({ key, meta: true });
const CTRL = (key: string): Chord => ({ key, ctrl: true });

describe("the workbench keyboard, once the effect has run", () => {
  /**
   * **The workbench opens with the rail out and no terminal**, which is what
   * every assertion below is a change from. Stated once, so a mount that
   * silently drew nothing cannot make the rest of this file vacuous.
   */
  it("draws the rail and no terminal to begin with", async () => {
    const w = await mount();
    expect(w.rail()).toBe("overview");
    expect(w.terminal()).toBe(null);
  });

  /** ⌘J. The one chord a focused terminal does not own. */
  it("opens the terminal on the terminal chord", async () => {
    const w = await mount();
    await w.press(CMD("j"));
    expect(w.terminal()).toBe("true");
    expect(w.thrown()).toEqual([]);
  });

  /** ⌘\ — `Ctrl+\` off a Mac, which the last test in this file is about. */
  it("toggles the rail on the panel chord", async () => {
    const w = await mount();
    await w.press(CMD("\\"));
    expect(w.rail()).toBe(null);
    await w.press(CMD("\\"));
    expect(w.rail()).toBe("overview");
    expect(w.thrown()).toEqual([]);
  });

  /**
   * ⌃2, the inspector's one remaining tab chord, on the pane's modifier.
   *
   * In the same file as the chords above because they go through the same
   * listener and were broken by the same binding — the pure table beside
   * `workbenchKey` says nothing about whether anything calls it.
   *
   * It is the only one of the three left, which makes it the only chord that
   * can prove the local modifier reaches this listener at all. The other two
   * are the case below.
   */
  it("switches the rail's tab on the pane chord", async () => {
    const w = await mount();
    await w.press(CTRL("2"));
    expect(w.rail()).toBe("files");
    expect(w.thrown()).toEqual([]);
  });

  /**
   * **⌃1 and ⌃3 are gaps, and nothing has moved into either.**
   *
   * ⌃1 was Diff and ⌃3 was Ship. Both tabs were removed on the owner's
   * instruction, on two branches, and Files was left where it was on ⌃2
   * rather than sliding down into the hole — a shortcut that quietly starts
   * meaning something else is worse than one that has stopped meaning
   * anything. So the assertion is that both keys do *nothing*, which is a
   * decision and not an oversight, and it is here rather than only in the
   * pure table because that table was green while every chord in the product
   * threw.
   *
   * **Pressed from Files, not from the tab a workspace opens on.** Read off
   * the opening state, "nothing happened" is indistinguishable from a rail
   * that was never going to move; landing on Files first means a chord that
   * reached anything at all would be sitting somewhere else by now.
   */
  it("leaves ⌃1 and ⌃3 unbound, and does not slide ⌃2 into either", async () => {
    const w = await mount();
    await w.press(CTRL("2"));
    expect(w.rail()).toBe("files");
    await w.press(CTRL("1"));
    expect(w.rail()).toBe("files");
    await w.press(CTRL("3"));
    expect(w.rail()).toBe("files");
    expect(w.thrown()).toEqual([]);
  });

  /**
   * **`mayAct` itself, which is the binding that was in the dead zone.**
   *
   * This asked it of `⌃3` — the Commit panel, which is not a viewer's —
   * because that chord was the only thing in the product that read `mayAct`
   * through the listener. The Ship tab has been removed and the chord is
   * unbound, so the question moves to what still reads it: the three
   * controls in the workbench header. Adding an agent, opening a terminal
   * and renaming the workspace are all a writer's, and a viewer is offered
   * none of them — the read-only state being the *absence* of the control
   * rather than a greyed one, which is why this counts what is drawn.
   *
   * **Both answers, and that is the half that matters.** A component that
   * read `mayAct` as a constant — or as whatever the loading render left
   * behind — satisfies one of them. Keeping the pair is what makes this fail
   * when the value is wrong rather than merely absent, which was the
   * original defect and is the reason this case is still here at all.
   *
   * **And each half presses a key, which it did not when this was rehomed.**
   * `thrown()` is fed by `window.onerror`, so it only ever sees an error
   * raised *inside the listener* — and a case that presses nothing collects
   * an empty array whatever the listener does. Both halves asserted it and
   * neither could fail: the two assertions read as coverage of the defect
   * this file exists for while covering nothing at all. ⌃2 is the chord,
   * because it is the one left that reaches the listener and it is not
   * gated, so a viewer must get the same answer a writer does — which is
   * itself worth saying: the inspector's tabs are not a writer's privilege.
   *
   * The viewer's mount is the half worth pressing. It is the only fixture in
   * this file with `mayWrite: false`, so it is where a permission read put
   * back into the listener, and got wrong on the loading render, would
   * throw.
   */
  it("offers a writer the workspace's controls and a viewer none of them", async () => {
    const writer = await mount({ mayWrite: true });
    expect(writer.acts()).toEqual(["Another agent here", "Terminal", "Rename"]);
    expect(writer.name()).toBe("the readiness panel");
    await writer.press(CTRL("2"));
    expect(writer.rail()).toBe("files");
    expect(writer.thrown()).toEqual([]);

    await act(() => root!.unmount());
    host?.remove();

    const viewer = await mount({ mayWrite: false });
    expect(viewer.acts()).toEqual([]);
    /* The workspace is still named — it is the control that has gone, not
       the fact. A viewer who cannot tell which workspace they are in is a
       worse screen than one who cannot rename it. */
    expect(viewer.name()).toBe("the readiness panel");
    await viewer.press(CTRL("2"));
    expect(viewer.rail()).toBe("files");
    expect(viewer.thrown()).toEqual([]);
  });

  /**
   * **Esc, and an ordinary letter.**
   *
   * Neither is this listener's, and that is the point: the read that threw
   * happened while building `workbenchKey`'s argument, before the function
   * that ignores them was called. So every keystroke anywhere in a workspace
   * threw — typing in the composer, Esc out of a rename — and the screen
   * sat still while the console filled. Nothing may change here, and nothing
   * may be reported.
   */
  it("passes keys it does not claim through without throwing", async () => {
    const w = await mount();
    for (const key of ["Escape", "a", "Enter"]) {
      await w.press({ key });
    }
    expect(w.thrown()).toEqual([]);
    expect(w.rail()).toBe("overview");
    expect(w.terminal()).toBe(null);
  });

  /**
   * **⌘W, which this fix changed the behaviour of and which nothing pressed.**
   *
   * The close chord reads the tab in front through `activeRef.current`, and
   * it used to be the `active` the listener closed over. Those are the same
   * value only on the render the listener was attached on — which is the
   * loading render, where the conversation is the only tab there is. So the
   * keyboard removed the tab and left the selection pointing at it, and the
   * pane the workbench then looked for was not in the list any more.
   *
   * **The × on the tab cannot catch it.** `onClose={closeTab}` is a fresh
   * closure every render, so by that route `active` is current and the two
   * spellings agree. The keyboard is the one caller that outlives its
   * render, which is why the assertion has to be a keystroke.
   *
   * It is not reachable on the shipped surface — see the last case in this
   * file — and it was changed anyway, so it is pinned anyway.
   */
  it("closes the tab in front on the close chord, and puts the conversation back", async () => {
    const w = await mount();
    await w.openAFile();
    expect(w.tabs()).toEqual(["Conversation", "lib.rs"]);
    expect(w.inFront()).toBe("lib.rs");

    await w.press(CMD("w"));

    /* One tab left, so there is no strip — and the conversation is what is
       drawn, which is the half that fails when the selection is left behind
       on a tab that has gone. */
    expect(w.tabs()).toEqual([]);
    expect(w.conversation()).toBe(true);
    expect(w.thrown()).toEqual([]);
  });

  /**
   * **And over the conversation it is claimed and does nothing.** The
   * conversation is pinned — `Tabs.tsx` has the argument — so ⌘W there is
   * swallowed rather than passed to the window, which on a native shell
   * would close it.
   */
  it("does not close the conversation, which is pinned", async () => {
    const w = await mount();
    await w.press(CMD("w"));
    expect(w.conversation()).toBe(true);
    expect(w.tabs()).toEqual([]);
    expect(w.thrown()).toEqual([]);
  });

  /**
   * **What the cloud actually sees, which is ⌃2 and nothing else.**
   *
   * `bridge.native` is false in a browser, and `workbenchKey` returns null
   * for every window chord before it looks at the key — so ⌘J, ⌘\ and ⌘W
   * are all off on `cloud.usefiretower.com`, and the inspector's own tabs,
   * which are decided above that line, are not.
   *
   * It is here because it is the whole reason the ⌘W change above is a
   * behaviour change nobody could have reported: the surface it ships on
   * cannot press it. Stated as a test rather than in a commit message, so
   * that a build which starts claiming those chords in a browser is a red
   * suite rather than a surprise.
   */
  it("leaves the window's chords alone in a browser, and keeps the pane's", async () => {
    shell.bridge.native = false;
    const w = await mount();

    await w.press(CMD("j"));
    expect(w.terminal()).toBe(null);
    await w.press(CMD("\\"));
    expect(w.rail()).toBe("overview");

    await w.openAFile();
    await w.press(CMD("w"));
    expect(w.tabs()).toEqual(["Conversation", "lib.rs"]);

    /* The control: the pane's own chords are decided before `installed` is
       read, so they are live on every surface. ⌃2 because ⌃1 is unbound —
       this has to be a chord that lands somewhere, or the browser leg proves
       nothing. */
    await w.press(CTRL("2"));
    expect(w.rail()).toBe("files");
    expect(w.thrown()).toEqual([]);
  });

  /**
   * **`Ctrl+\` off a Mac is the same gesture**, which is the spelling the
   * defect was reported in. `isGlobalMod` is what decides, and it resolves
   * at import — so this is a second module graph rather than a second event.
   */
  it("takes the window's modifier on the platform it is running on", async () => {
    const w = await mount({ platform: "Linux x86_64" });
    await w.press({ key: "\\", ctrl: true });
    expect(w.rail()).toBe(null);
    expect(w.thrown()).toEqual([]);
  });
});
