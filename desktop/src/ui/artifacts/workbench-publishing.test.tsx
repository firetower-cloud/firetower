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
import type { Unpublished } from "~/ui/artifacts/publishing";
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
  /** Whether the workbench asked for the poll at all. */
  enabled: undefined as boolean | undefined,
}));

vi.mock("~/api/generated/artifacts/artifacts", async (orig) => {
  const real = await orig<typeof import("~/api/generated/artifacts/artifacts")>();
  return {
    ...real,
    useSessionArtifactFolders: (_id: string, opts?: { query?: { enabled?: boolean } }) => {
      /* Recorded, because "does not report" and "does not ask" are two
         different fixes and a finished workspace needs both: without the
         second it is a refusal every three seconds for as long as somebody
         has it open. */
      artifacts.enabled = opts?.query?.enabled;
      return artifacts.folders;
    },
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
  Inspector: ({ publishing }: { publishing?: Unpublished[] }) => (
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

const session = (status: "Working" | "Ended"): Session =>
  ({
    id: WORKSPACE,
    workspaceId: WORKSPACE,
    name: "the readiness panel",
    agent: "ClaudeCode",
    status,
    hostId: "h_1",
    path: "u.kevin.the-readiness-panel",
    createdAt: "2026-12-29T10:00:00Z",
    checkouts: [],
    mayWrite: true,
    maySpeak: true,
  }) as unknown as Session;

let root: Root | null = null;
let host: HTMLElement | null = null;

afterEach(() => {
  act(() => root?.unmount());
  host?.remove();
  root = null;
  host = null;
  artifacts.publish.mockReset();
  artifacts.folders = { data: undefined, error: undefined };
  artifacts.enabled = undefined;
});

/** A workbench on screen, with its effects run. */
async function mounted(
  status: "Working" | "Ended" = "Working",
): Promise<{ publishing: () => Unpublished[] | null }> {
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
  client.setQueryData(getListSessionsQueryKey(undefined), [session(status)]);
  client.setQueryData(getGetSessionQueryKey(WORKSPACE), session(status));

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
      return !said || said === "none" ? null : (JSON.parse(said) as Unpublished[]);
    },
  };
}

describe("a publish that failed", () => {
  /**
   * **The assertion the `.catch(() => {})` exists to defeat.**
   *
   * The folder is a page, the write failed, and the workspace has to carry
   * that fact to somewhere a person can read it. Before this it carried
   * nothing: the rejection was caught and dropped, the folder was retried
   * every three seconds for as long as the workspace stayed open, and the
   * only visible difference from an agent that published nothing was that
   * there was no artifact.
   *
   * `Internal` because that is what the write answers with — both halves
   * of the owner's bug were that write.
   */
  it("a_failed_write_reaches_the_rail", async () => {
    artifacts.folders = { data: [{ name: SLUG, fingerprint: "a" }] };
    artifacts.publish.mockRejectedValue(
      Object.assign(new Error(WHY), { code: "Internal" }),
    );

    const it_ = await mounted();

    expect(artifacts.publish).toHaveBeenCalledTimes(1);
    expect(it_.publishing()).toEqual([{ folder: SLUG }]);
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
   * **A folder that was never an artifact says nothing**, through the real
   * watcher rather than through `troubleFrom` alone.
   *
   * `nothing in .firetower/artifacts/notes is an HTML page` is an
   * `InvalidRequest`, and `capture_session_artifacts` skips exactly this
   * folder without comment. Drawing it was a permanent red line on a
   * directory of assets, repeated every three seconds.
   */
  it("a_folder_that_is_not_a_page_reaches_the_rail_as_nothing", async () => {
    artifacts.folders = { data: [{ name: "assets", fingerprint: "a" }] };
    artifacts.publish.mockRejectedValue(
      Object.assign(new Error(WHY), { code: "InvalidRequest" }),
    );

    const it_ = await mounted();

    expect(artifacts.publish).toHaveBeenCalledTimes(1);
    expect(it_.publishing()).toBeNull();
  });

  /**
   * **A listing that failed reaches the rail as nothing at all.**
   *
   * Every way the listing can fail is a session or machine condition:
   * ended, not found, unreachable, or a workspace the worker could not
   * read. None is a page that would not publish, and the first two are
   * most of the workspaces anybody has open.
   */
  it("a_listing_that_failed_reaches_the_rail_as_nothing", async () => {
    for (const code of ["ActionFailed", "HostUnreachable", "SessionEnded"] as const) {
      artifacts.folders = {
        error: Object.assign(new Error("something"), { code }),
      };

      const it_ = await mounted();

      expect(artifacts.publish).not.toHaveBeenCalled();
      expect(it_.publishing()).toBeNull();
      act(() => root?.unmount());
      host?.remove();
      artifacts.publish.mockReset();
    }
  });
});

describe("a workspace that has ended", () => {
  /**
   * **A finished workspace is most of what anybody has open.**
   *
   * `session_context` refuses a read of one with `SessionEnded` before it
   * attempts a listing, so the first version of this drew a red failure on
   * every single one of them, on the default tab. Two things have to hold
   * and this asserts both: the poll stops, and nothing is said.
   */
  it("is_not_polled_and_reports_nothing", async () => {
    artifacts.folders = {
      error: Object.assign(new Error("that session has ended"), { code: "SessionEnded" }),
    };

    const it_ = await mounted("Ended");

    expect(it_.publishing()).toBeNull();
    expect(artifacts.publish).not.toHaveBeenCalled();
    expect(artifacts.enabled).toBe(false);
  });

  /**
   * The control: a run that is still going is polled, and a write that
   * failed in it does reach the rail.
   */
  it("a_live_run_is_polled_and_reports", async () => {
    artifacts.folders = { data: [{ name: SLUG, fingerprint: "a" }] };
    artifacts.publish.mockRejectedValue(Object.assign(new Error(WHY), { code: "Internal" }));

    const it_ = await mounted("Working");

    expect(artifacts.enabled).toBe(true);
    expect(it_.publishing()).toEqual([{ folder: SLUG }]);
  });

  /**
   * And the beat where the list has not caught up: the run still reads as
   * live, and the control plane has already stopped answering for it.
   */
  it("a_session_that_ended_mid_poll_reports_nothing", async () => {
    artifacts.folders = { data: [{ name: SLUG, fingerprint: "a" }] };
    artifacts.publish.mockRejectedValue(
      Object.assign(new Error("that session has ended"), { code: "SessionEnded" }),
    );

    const it_ = await mounted("Working");

    expect(artifacts.enabled).toBe(true);
    expect(it_.publishing()).toBeNull();
  });
});
