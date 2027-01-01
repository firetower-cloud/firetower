/**
 * @vitest-environment jsdom
 *
 * **Clicking a file in the transcript opens that file.**
 *
 * This is where the Diff tab's clicks went. An `Edited` row's path and a
 * `FileChange` tool row both used to call `onOpenDiff`, which swung the right
 * rail round to a panel drawing the branch's whole patch in 344px. The panel
 * is gone; both rows now resolve the path against the workspace and open the
 * file in a tab, which is the same gesture landing somewhere with room for
 * it.
 *
 * ## Why this file mounts rather than asserting on markup
 *
 * What is being checked is a *click* — the one thing
 * `renderToStaticMarkup` cannot produce, and the rows' handlers are the whole
 * of the change. A test that found the button and asserted on its class would
 * have passed against `onOpenDiff` unchanged, which is the shape of the
 * checks-that-check-nothing this codebase keeps finding. So: jsdom,
 * `createRoot`, real clicks, and the assertion is what `onOpenFile` was
 * handed. Same harness as `workbench-keys.test.tsx`, which mounts the
 * workbench for the same reason.
 *
 * ## And the path is resolved first
 *
 * An agent writes `/work/repo/src/auth.rs`; the tab wants `src/auth.rs`.
 * `resolvePath` asks the workspace which file was meant and answers with
 * nothing when none was, so the two cases here are a path that is in the
 * workspace and one that is not — the second drawing a sentence rather than
 * a tab that could only ever spin.
 */
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { getMeQueryKey } from "~/api/generated/auth/auth";
import type { Item } from "~/api/conversation";
import type { Session } from "~/api/generated/model";

const SESSION = "s_1";

/** What the workspace has in it, for `find_files` to answer out of. */
const FILES = ["crates/ft-core/src/auth.rs"];

const findFiles = vi.hoisted(() => vi.fn());

vi.mock("~/api/generated/sessions/sessions", async (orig) => ({
  ...(await orig<typeof import("~/api/generated/sessions/sessions")>()),
  findFiles,
}));

vi.mock("~/bridge", () => ({
  bridge: {
    native: false,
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

/* The two a conversation cannot do without: `useSocket` throws outside its
   provider, and `useConversation` is the one store in the app with no server
   snapshot — so it is also where the transcript is seeded from. */
vi.mock("~/api/socket", async (orig) => ({
  ...(await orig<typeof import("~/api/socket")>()),
  useSocket: () => ({ follow: () => () => {}, live: true }),
}));

const items = vi.hoisted(() => ({ value: [] as unknown[] }));
vi.mock("~/api/conversation", async (orig) => {
  const real = await orig<typeof import("~/api/conversation")>();
  return {
    ...real,
    useConversation: () => ({
      conversation: { ...real.nothing, items: items.value },
      echo: () => {},
      settle: () => {},
      remember: () => {},
      stopping: false,
      older: { more: false, loading: false, load: () => {} },
    }),
  };
});

/** An `Edit` the card can read: a path, and both halves of the change. */
const edited = (path: string): Item => ({
  id: "i_1",
  kind: "FileChange",
  status: "Completed",
  text: "",
  output: "",
  input: { file_path: path, old_string: "let a = 1;", new_string: "let a = 2;" },
});

/**
 * A `FileChange` the card *cannot* read, which falls through to `ToolRow`.
 *
 * No `old_string` and no `new_string`, so `editFrom` returns nothing — a
 * delete, or a tool whose arguments we have not learnt. This is the row that
 * used to open the Diff tab from `ToolRow`'s own handler.
 */
const touched = (path: string): Item => ({
  id: "i_2",
  kind: "FileChange",
  status: "Completed",
  text: "",
  output: "",
  input: { file_path: path },
});

const SESSION_ROW = {
  id: SESSION,
  workspaceId: "w_1",
  name: "the auth refactor",
  agent: "ClaudeCode",
  status: "Working",
  hostId: "h_1",
  path: "u.kevin.the-auth-refactor",
  createdAt: "2026-12-29T10:00:00Z",
  branch: "fix/auth",
  checkouts: [],
  mayWrite: true,
  maySpeak: true,
} as unknown as Session;

let root: Root | null = null;
let host: HTMLElement | null = null;

type Mounted = {
  /** Click the row whose label is `label`, and let the resolve settle. */
  click: (label: string) => Promise<void>;
  /** Every path `onOpenFile` has been handed, in order. */
  opened: () => string[];
  /** What the transcript is saying under the rows, if anything. */
  notice: () => string | null;
};

async function mount(transcript: Item[]): Promise<Mounted> {
  vi.resetModules();
  items.value = transcript;

  const { Chat } = await import("~/ui/Chat");
  const client = new QueryClient({
    /* Nothing here is about the network: the transcript is seeded above and
       every other read a conversation makes is chrome around it. */
    defaultOptions: { queries: { retry: false, refetchOnMount: false, enabled: false } },
  });
  client.setQueryData(getMeQueryKey(), { user: { username: "kevin", slug: "kevin", role: "admin" } });

  const opened: string[] = [];
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);

  await act(async () => {
    root!.render(
      <QueryClientProvider client={client}>
        <Chat session={SESSION_ROW} onOpenFile={(path) => opened.push(path)} />
      </QueryClientProvider>,
    );
  });

  return {
    click: async (label) => {
      const hit = [...host!.querySelectorAll("button")].find((b) => b.textContent === label);
      if (!hit) throw new Error(`no row reading ${label} — the transcript drew ${[...host!.querySelectorAll("button")].map((b) => b.textContent).join(" · ")}`);
      await act(async () => {
        hit.click();
        /* `resolvePath` is a promise and the state it settles into is a
           render. Draining microtasks alone lands before React has drawn. */
        await new Promise((r) => setTimeout(r, 0));
      });
    },
    opened: () => opened,
    notice: () => host!.querySelector("p.text-meta")?.textContent ?? null,
  };
}

/**
 * The two browser APIs the transcript watches itself with, which jsdom has
 * neither of.
 *
 * Both are about *following the end of the conversation* — the scroller
 * resizing, and the sentinel above the transcript coming into view. Neither
 * is what this file is asking about, and standing them up as no-ops is
 * honest: nothing here asserts on scrolling, so nothing here can pass because
 * of a stub.
 */
const idle = class {
  observe() {}
  unobserve() {}
  disconnect() {}
  takeRecords() {
    return [];
  }
};

beforeEach(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  vi.stubGlobal("ResizeObserver", idle);
  vi.stubGlobal("IntersectionObserver", idle);
  findFiles.mockReset();
  findFiles.mockResolvedValue(FILES);
});

afterEach(() => {
  if (root) act(() => root!.unmount());
  host?.remove();
  root = null;
  host = null;
  vi.unstubAllGlobals();
});

describe("an Edited row", () => {
  /**
   * **The absolute path the agent wrote, against the workspace-relative one
   * the tab wants.** The row draws what the agent said; `find_files` is what
   * turns it into something openable, and the assertion is on the resolved
   * path rather than on the written one so a row that opened a tab by
   * handing it the worker's own path would fail here.
   */
  it("opens the file it names", async () => {
    const w = await mount([edited("/work/repo/crates/ft-core/src/auth.rs")]);
    await w.click("/work/repo/crates/ft-core/src/auth.rs");
    expect(w.opened()).toEqual(["crates/ft-core/src/auth.rs"]);
  });

  /* A relative path is the same question asked of the same endpoint. */
  it("opens it from a path written relative to the checkout", async () => {
    const w = await mount([edited("crates/ft-core/src/auth.rs")]);
    await w.click("crates/ft-core/src/auth.rs");
    expect(w.opened()).toEqual(["crates/ft-core/src/auth.rs"]);
  });

  /**
   * **And says so rather than opening a tab that cannot load.**
   *
   * An agent works on `/tmp` and on container paths the worker will not hand
   * back, and before anything asked, those became a tab that spent twenty
   * seconds failing. The sentence belongs to the row that was clicked.
   */
  it("says so when the file is not in this workspace", async () => {
    findFiles.mockResolvedValue([]);
    const w = await mount([edited("/tmp/scratch.rs")]);
    await w.click("/tmp/scratch.rs");
    expect(w.opened()).toEqual([]);
    expect(w.notice()).toBe("/tmp/scratch.rs is not in this workspace.");
  });
});

describe("a FileChange the edit card cannot read", () => {
  /**
   * It falls through to `ToolRow`, which is the other row that used to open
   * the Diff tab — from a branch on `item.kind` that ran before the path was
   * even looked at. It is a path like any other now.
   */
  it("opens the file too", async () => {
    const w = await mount([touched("crates/ft-core/src/auth.rs")]);
    await w.click("crates/ft-core/src/auth.rs");
    expect(w.opened()).toEqual(["crates/ft-core/src/auth.rs"]);
  });
});
