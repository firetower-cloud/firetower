/**
 * @vitest-environment jsdom
 *
 * **The watcher, as the effect that publishes.**
 *
 * `publishing.test.tsx` beside this asserts what the panel draws when it is
 * handed a failure, and `troubleFrom` is a pure function with a table. Both
 * were green against the shipped code, because the shipped code never
 * produced a failure to hand over: `publishArtifact(...).catch(() => {})`
 * discarded it where it happened, inside a `useEffect`.
 *
 * None of that is reachable without running the effect.
 * `renderToStaticMarkup` does not run effects, so a test built on it passes
 * with the `catch` still there — which is the shape of the
 * checks-that-check-nothing this repository keeps finding. So: jsdom,
 * `createRoot`, a real rejected promise from the real call site, and the
 * assertion is what the workbench hands its rail afterwards.
 *
 * The rail is stood in for, and reports one prop. What is under test is
 * which value reaches it; `OverviewTab` drawing that value is the file
 * next door.
 */
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, describe, expect, it, vi } from "vitest";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { getGetSessionQueryKey, getListSessionsQueryKey } from "~/api/generated/sessions/sessions";
import { getMeQueryKey } from "~/api/generated/auth/auth";
import { getListProjectsQueryKey } from "~/api/generated/projects/projects";
import { getListReposQueryKey } from "~/api/generated/repos/repos";
import { getListProvidersQueryKey } from "~/api/generated/providers/providers";
import { getListArtifactsQueryKey } from "~/api/generated/artifacts/artifacts";
import { Workbench } from "~/ui/Workbench";
import type { Trouble } from "~/ui/artifacts/publishing";
import type { Backend } from "~/fleet";
import type { Session } from "~/api/generated/model";

const WORKSPACE = "w_1";
const SLUG = "the-mock-up";
/** What the control plane refuses a publish with, verbatim from the handler. */
const WHY = "nothing in .firetower/artifacts/the-mock-up is an HTML page. An artifact needs an index.html";

/* ── what the watcher talks to ───────────────────────────────────────── */

const artifacts = vi.hoisted(() => ({
  /** What the poll answers with. Set per test before mounting. */
  folders: { data: undefined, error: undefined } as {
    data?: { name: string; fingerprint: string }[];
    error?: unknown;
  },
  /** What `POST /sessions/{id}/artifacts` does. Set per test. */
  publish: vi.fn(),
}));

vi.mock("~/api/generated/artifacts/artifacts", async (orig) => {
  const real = await orig<typeof import("~/api/generated/artifacts/artifacts")>();
  return {
    ...real,
    useSessionArtifactFolders: () => artifacts.folders,
    publishArtifact: (...args: unknown[]) => artifacts.publish(...args),
  };
});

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

/* The rail, stood in for: it reports the one prop this file is about. */
vi.mock("~/ui/Inspector", () => ({
  Inspector: ({ publishing }: { publishing?: Trouble }) => (
    <div
      data-testid="inspector"
      data-publishing={publishing ? JSON.stringify(publishing) : "none"}
    />
  ),
}));
vi.mock("~/ui/Shell", () => ({ Shell: () => null }));
vi.mock("~/ui/Chat", () => ({ Chat: () => null }));
vi.mock("~/ui/Repositories", () => ({ Repositories: () => null }));
vi.mock("~/ui/AddAgent", () => ({ AddAgent: () => null }));
vi.mock("~/ui/PortPicker", () => ({ PortPicker: () => null }));
vi.mock("~/ui/FileTab", () => ({ FileTab: () => null }));
vi.mock("~/ui/ImageTab", () => ({ ImageTab: () => null }));
vi.mock("~/ui/PreviewTab", () => ({ PreviewTab: () => null }));
vi.mock("~/ui/ArtifactTab", () => ({ ArtifactTab: () => null }));
vi.mock("~/ui/Sharing", () => ({ WhoCanAccess: () => null }));

const HERE: Backend = {
  id: "s_acme",
  org: "Acme",
  user: "kevin",
  mark: "Ac",
  url: "https://acme.example",
  reach: "live",
};

const SESSION = {
  id: WORKSPACE,
  workspaceId: WORKSPACE,
  name: "the readiness panel",
  agent: "ClaudeCode",
  status: "Working",
  hostId: "h_1",
  path: "u.kevin.the-readiness-panel",
  createdAt: "2026-12-29T10:00:00Z",
  checkouts: [],
  mayWrite: true,
  maySpeak: true,
} as unknown as Session;

let root: Root | null = null;
let host: HTMLElement | null = null;

afterEach(() => {
  act(() => root?.unmount());
  host?.remove();
  root = null;
  host = null;
  artifacts.publish.mockReset();
  artifacts.folders = { data: undefined, error: undefined };
});

/** A workbench on screen, with its effects run. */
async function mounted(): Promise<{ publishing: () => Trouble | null }> {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false, refetchOnMount: false, enabled: false } },
  });
  client.setQueryData(getListSessionsQueryKey(undefined), []);
  client.setQueryData(getMeQueryKey(), {
    user: { username: "kevin", slug: "kevin", role: "admin" },
  });
  client.setQueryData(getListProjectsQueryKey(), []);
  client.setQueryData(getListReposQueryKey(), []);
  client.setQueryData(getListProvidersQueryKey(), []);
  client.setQueryData(getListArtifactsQueryKey(), []);
  client.setQueryData(getGetSessionQueryKey(WORKSPACE), SESSION);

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
  // The publish is a promise the effect started. Let the macrotask queue run
  // so its rejection has landed before anything is asserted.
  await act(async () => {
    await new Promise((settle) => setTimeout(settle, 0));
  });

  return {
    publishing: () => {
      const said = host!
        .querySelector('[data-testid="inspector"]')
        ?.getAttribute("data-publishing");
      return !said || said === "none" ? null : (JSON.parse(said) as Trouble);
    },
  };
}

describe("a publish that failed", () => {
  /**
   * **The assertion the `.catch(() => {})` exists to defeat.**
   *
   * The folder is in the workspace, the control plane refuses to publish it,
   * and the workspace has to carry that fact to somewhere a person can read
   * it. Before this it carried nothing: the rejection was caught and
   * dropped, the folder was retried every three seconds for as long as the
   * workspace stayed open, and the only visible difference from an agent
   * that published nothing was that there was no artifact.
   */
  it("reaches_the_rail_with_the_servers_own_reason", async () => {
    artifacts.folders = { data: [{ name: SLUG, fingerprint: "a" }] };
    artifacts.publish.mockRejectedValue(Object.assign(new Error(WHY), { code: "InvalidRequest" }));

    const it_ = await mounted();

    expect(artifacts.publish).toHaveBeenCalledTimes(1);
    expect(it_.publishing()).toEqual({ kind: "folders", folders: [{ folder: SLUG, why: WHY }] });
  });

  /**
   * The control. A publish that worked says nothing, which is the ordinary
   * case and the one every open workspace is in.
   */
  it("says_nothing_when_the_publish_worked", async () => {
    artifacts.folders = { data: [{ name: SLUG, fingerprint: "a" }] };
    artifacts.publish.mockResolvedValue({ id: "art_1" });

    const it_ = await mounted();

    expect(artifacts.publish).toHaveBeenCalledTimes(1);
    expect(it_.publishing()).toBeNull();
  });

  /** And a workspace with nothing in it says nothing either. */
  it("says_nothing_when_there_is_nothing_to_publish", async () => {
    artifacts.folders = { data: [] };

    const it_ = await mounted();

    expect(artifacts.publish).not.toHaveBeenCalled();
    expect(it_.publishing()).toBeNull();
  });

  /**
   * A listing that failed is the workspace's own failure, and reaches the
   * rail as that rather than as a folder.
   *
   * It could not arrive at all before the control plane stopped answering a
   * failed listing with `200 []`: there was no error for `useQuery` to
   * carry.
   */
  it("a_listing_that_failed_reaches_the_rail_as_the_workspaces", async () => {
    artifacts.folders = {
      error: new Error("reading .firetower/artifacts: Not a directory (os error 20)"),
    };

    const it_ = await mounted();

    expect(artifacts.publish).not.toHaveBeenCalled();
    expect(it_.publishing()).toEqual({
      kind: "workspace",
      why: "reading .firetower/artifacts: Not a directory (os error 20)",
    });
  });
});
