/**
 * @vitest-environment jsdom
 *
 * **The Files tab marks what this session changed, and that comes off the
 * diff.**
 *
 * `Inspector` called `useDiff` twice. One call was the Diff tab's — the whole
 * `since=Base` patch set — and one is the tree's: `since=Head`, names only,
 * a few hundred bytes on an eight-second poll against megabytes of patches.
 * The Diff tab is gone and its call went with it.
 *
 * Deleting the other one instead is the quiet way to break this panel. The
 * tree still draws, every row still opens, `tsc` is happy and every test in
 * the suite stays green — and the one thing the panel is for, saying *where
 * the work is* without opening anything, is gone. Nothing asserted on these
 * marks before, which is why this file exists.
 *
 * ## What a mark is
 *
 * - A file the session created: `A`, in sage.
 * - A file it changed: `M`, in sage.
 * - A directory with either of those anywhere inside it: `•`, so a folded
 *   tree still says which way to open.
 *
 * ## Why it mounts
 *
 * The tree reads one directory at a time off `list_files` and a folded
 * directory has not been read at all, so reaching the file marks means
 * opening two directories — which is two clicks. The directory mark at the
 * root is reachable without one, and is asserted first for that reason: it
 * is the half that cannot be blamed on the harness.
 */
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import type { Session } from "~/api/generated/model";

const SESSION = "s_1";

/** One checkout, which is what puts `repo/` in front of every path below. */
const WORK = {
  id: SESSION,
  workspaceId: "w_1",
  name: "the auth refactor",
  agent: "ClaudeCode",
  status: "Working",
  hostId: "h_1",
  path: "u.kevin.the-auth-refactor",
  createdAt: "2026-12-29T10:00:00Z",
  branch: "fix/auth",
  checkouts: [{ path: "repo", repo: "firetower" }],
  mayWrite: true,
  maySpeak: true,
} as unknown as Session;

/**
 * What the worker says changed.
 *
 * **`since=Head`, `namesOnly`** — the exact parameters the surviving
 * `useDiff` call passes, because the cache is keyed on them. Seeded under any
 * other key this fixture answers nothing and the test goes green against a
 * tree with no marks at all, which is the failure it is here to catch.
 */
const CHANGED = [
  { path: "src/auth.rs", added: 40, removed: 2, patch: "", fresh: true },
  { path: "README.md", added: 1, removed: 1, patch: "", fresh: false },
];

const dir = (name: string) => ({ name, directory: true, size: 0, link: false });
const file = (name: string) => ({ name, directory: false, size: 100, link: false });

/**
 * The worker, as the one hand-written thing every generated hook goes
 * through.
 *
 * **Seeding the cache is not enough on its own.** The tree invalidates every
 * `…/files` key the moment the set of changed paths lands — a file the agent
 * just made is in no listing already read, so that invalidation is the
 * feature — and an invalidated *active* query refetches whatever its
 * `staleTime` says. So the fixture has to be something the panel can ask
 * again, not a value put into the cache once. Unseeded, the mutator throws
 * `no Firetower is selected` and the tree draws that instead of a row, which
 * is how this was first found.
 */
const WORKER: Record<string, unknown> = {
  [`/api/v1/sessions/${SESSION}/diff?since=Head&namesOnly=true`]: CHANGED,
  [`/api/v1/sessions/${SESSION}/files?path=`]: [dir("repo")],
  [`/api/v1/sessions/${SESSION}/files?path=repo`]: [dir("src"), file("README.md"), file("notes.txt")],
  [`/api/v1/sessions/${SESSION}/files?path=repo%2Fsrc`]: [file("auth.rs")],
};

const http = vi.hoisted(() => vi.fn());
vi.mock("~/client/http", async (orig) => ({
  ...(await orig<typeof import("~/client/http")>()),
  http,
}));

let root: Root | null = null;
let host: HTMLElement | null = null;

/**
 * Let the panel finish.
 *
 * React Query notifies its observers off its own scheduler, so one turn of
 * the macrotask queue can return before the render it caused — and this
 * panel is a chain of them: the diff lands, that invalidates the listings,
 * the listings come back. Several turns, which is still instant and is
 * deterministic where one turn was not.
 */
const settle = async () => {
  for (let i = 0; i < 5; i++) {
    await act(async () => {
      await new Promise((r) => setTimeout(r, 0));
    });
  }
};

/**
 * Every row on screen, as the DOM runs it together.
 *
 * The name and the mark are two adjacent spans with no text between them, so
 * this reads `repo•` and `auth.rsA` rather than `repo •`. Read off the text
 * rather than off a class, so a row that keeps its mark through a restyle
 * keeps passing and one that loses it does not.
 */
function rows(): string[] {
  return [...host!.querySelectorAll("button")].map((b) => (b.textContent ?? "").trim());
}

async function open(name: string) {
  const hit = [...host!.querySelectorAll("button")].find((b) => (b.textContent ?? "").trim().startsWith(name));
  if (!hit) throw new Error(`no row for ${name} — the tree drew ${rows().join(" · ")}`);
  await act(async () => {
    hit.click();
  });
  await settle();
}

async function mount() {
  vi.resetModules();
  const { Inspector } = await import("~/ui/Inspector");
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });

  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
  await act(async () => {
    root!.render(
      <QueryClientProvider client={client}>
        <Inspector
          session={WORK}
          workspace="w_1"
          tab="files"
          onTab={() => {}}
          onOpenFile={() => {}}
          onClose={() => {}}
        />
      </QueryClientProvider>,
    );
  });
  await settle();
}

beforeEach(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  http.mockReset();
  /* Unknown to this fixture is an empty answer, not a throw: a directory the
     test never opens must not turn into a refusal somewhere on screen. */
  http.mockImplementation((url: string) => Promise.resolve(WORKER[url] ?? []));
});

afterEach(() => {
  if (root) act(() => root!.unmount());
  host?.remove();
  root = null;
  host = null;
});

describe("the Files tab, after the Diff tab went", () => {
  /* The one assertion that needs no click, and the one that fails first if
     the tree's `useDiff` call is the one that got deleted. */
  it("marks the checkout before anything is unfolded", async () => {
    await mount();
    expect(rows()).toContain("repo•");
  });

  it("carries the mark down to the directory the work is in", async () => {
    await mount();
    await open("repo");
    expect(rows()).toContain("src•");
  });

  /* `A` for what the session made, `M` for what it changed, and nothing at
     all beside a file it never touched — the third is what stops a mark that
     is drawn on every row passing the first two. */
  it("tells an added file from a modified one, and leaves the rest alone", async () => {
    await mount();
    await open("repo");
    await open("src");
    expect(rows()).toContain("auth.rsA");
    expect(rows()).toContain("README.mdM");
    expect(rows()).toContain("notes.txt");
    expect(rows()).not.toContain("notes.txtM");
    expect(rows()).not.toContain("notes.txtA");
  });
});
