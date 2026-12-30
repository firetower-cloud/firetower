/**
 * What a workspace says when a page the agent wrote did not become an
 * artifact — and, mostly, what it does not say.
 *
 * **The second set is the larger one, and that is the point.** The defect
 * this covers is an absence, and the first fix for it treated every
 * non-empty outcome as an error: an ended session, a machine that is off, a
 * folder with no HTML page and one unreadable folder among several all drew
 * a red failure. Overview is the default tab, so that put "Firetower can't
 * read this workspace" on most of the workspaces in the product. Worse than
 * the silence it replaced.
 *
 * So the rule is one sentence — *this workspace is here, this folder is a
 * page, and we still could not publish it* — and the tests come in pairs: a
 * build that narrated everything passes every "it says so" test here, and
 * one that narrated nothing passes every "it stays quiet" test. Both sets
 * have to hold at once.
 */
import { describe, expect, it, vi } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { OverviewTab } from "~/ui/OverviewTab";
import { COPY, codeOf, troubleFrom, worthSaying, type Unpublished } from "~/ui/artifacts/publishing";
import type { ErrorCode, Session } from "~/api/generated/model";

/* The two things the Overview needs that are not data: `useSocket` throws
   outside its provider, and `useConversation` is the one store in the app
   with no server snapshot. Same pair `overview-project-artifacts.test.tsx`
   stands up. */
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

const SESSION = {
  id: "s_1",
  name: "ledger rounding",
  status: "Working",
  agent: "ClaudeCode",
  createdAt: "2026-11-07T09:00:00Z",
  projectId: null,
} as Session;

/** The overview, rendered with nothing behind it but what is handed in. */
function drawn(publishing?: Unpublished[]): string {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false, gcTime: 0 } },
  });
  return renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <OverviewTab
        session={SESSION}
        lead={null}
        team={[]}
        artifacts={[]}
        publishing={publishing}
        onOpenArtifact={() => {}}
      />
    </QueryClientProvider>,
  );
}

describe("what the overview draws", () => {
  /**
   * **The control, and the one that matters most.**
   *
   * Most workspaces publish nothing and nothing is wrong with them. A panel
   * that said "Could not publish" on all of them would pass every other
   * test in this file and would be a worse product than the silence it
   * replaced.
   */
  it("nothing_is_drawn_when_nothing_is_wrong", () => {
    const html = drawn(undefined);
    expect(html).not.toContain("publishing-trouble");
    expect(html).not.toContain(COPY.heading);
  });

  /** A page that would not publish: named, once, with one line under it. */
  it("a_page_that_would_not_publish_is_named", () => {
    const html = drawn([{ folder: "the-mock-up" }, { folder: "second-page" }]);

    expect(html).toContain("publishing-trouble");
    expect(html).toContain(COPY.heading);
    expect(html).toContain("the-mock-up");
    expect(html).toContain("second-page");
    // Said once, under the list, rather than on every row.
    expect(html.split(COPY.retrying).length - 1).toBe(1);
  });

  /**
   * **No server string reaches the screen.**
   *
   * `publish_artifact` returned the database's own words through
   * `ApiError::from`, so a customer read `duplicate key value violates
   * unique constraint "artifacts_by_path"` — a schema detail, on a screen,
   * in a product whose surrounding work is about one tenant learning
   * nothing about the deployment. The server no longer sends it and the
   * panel has nowhere to put it: the only thing it draws from the API is a
   * folder name.
   */
  it("nothing_the_server_said_is_drawn", () => {
    const html = drawn([{ folder: "the-mock-up" }]);

    for (const leak of [
      "artifacts_by_path",
      "duplicate key",
      "unique constraint",
      "os error",
      "Permission denied",
      ".firetower",
    ]) {
      expect(html).not.toContain(leak);
    }
    expect(html).not.toContain("undefined");
  });
});

describe("what is ordinary and says nothing", () => {
  /**
   * **A finished workspace.**
   *
   * `session_context` refuses a read of an ended session with
   * `SessionEnded` before it attempts a listing, and Overview is the
   * default tab — so narrating that drew a red line on most of the
   * workspaces anybody opens. A workspace that is over is not a workspace
   * that failed.
   */
  it("an_ended_run_says_nothing", () => {
    expect(troubleFrom(true, { "the-mock-up": "Internal" })).toBeUndefined();
    expect(troubleFrom(true, { "the-mock-up": "SessionEnded" })).toBeUndefined();
  });

  /**
   * **A folder that was never an artifact.**
   *
   * A slug that is not a slug, a folder over the size cap, a folder with no
   * HTML page: all three are `InvalidRequest`, and
   * `capture_session_artifacts` passes over all three without comment. The
   * first version of this drew the third as a permanent failure, retried
   * every three seconds for as long as the workspace stayed open.
   */
  it("a_folder_that_is_not_a_page_says_nothing", () => {
    expect(troubleFrom(false, { assets: "InvalidRequest" })).toBeUndefined();
  });

  /**
   * **A machine that is off, and a session that ended mid-poll.**
   *
   * Both are refused before a listing is attempted. The machine's state is
   * already on screen in its own right; the session's is the race between
   * two reads a few seconds apart.
   */
  it("a_machine_or_session_condition_says_nothing", () => {
    for (const code of ["HostUnreachable", "SessionEnded", "NotFound", "ActionFailed"] as const) {
      expect(troubleFrom(false, { "the-mock-up": code })).toBeUndefined();
    }
    // And a rejection that carried no code at all, which is a connection
    // that went away before an answer.
    expect(troubleFrom(false, { "the-mock-up": undefined })).toBeUndefined();
  });

  /**
   * The control for the three above, and it is not optional: returning
   * `undefined` for everything passes all of them and is the silence this
   * whole ticket exists to end.
   */
  it("a_write_that_failed_still_says_so", () => {
    expect(troubleFrom(false, { "the-mock-up": "Internal" })).toEqual([{ folder: "the-mock-up" }]);
    // And alongside things that say nothing, rather than instead of them.
    expect(
      troubleFrom(false, {
        assets: "InvalidRequest",
        "the-mock-up": "Internal",
        notes: "HostUnreachable",
      }),
    ).toEqual([{ folder: "the-mock-up" }]);
  });

  /**
   * One code, named.
   *
   * `Internal` is the write failing, which is the only point at which the
   * folder is known to be a page and the publish is known not to have
   * happened. It is also both halves of the owner's bug.
   */
  it("names_the_one_code_worth_saying_and_no_others", () => {
    expect(worthSaying("Internal")).toBe(true);
    for (const code of [
      "InvalidRequest",
      "ActionFailed",
      "HostUnreachable",
      "SessionEnded",
      "NotFound",
      "Forbidden",
      "Unauthorized",
    ] as const) {
      expect(worthSaying(code)).toBe(false);
    }
    expect(worthSaying(undefined)).toBe(false);
  });
});

describe("what the watcher reads off a rejection", () => {
  /**
   * The code is on the error object.
   *
   * `ApiError.from` builds `new ApiError(body.code, body.message, status)`,
   * so a screen reading `error.data.code` draws nothing — a mistake this
   * app has already made once, in `BuyOrganisation`.
   */
  it("reads_the_code", () => {
    expect(codeOf(Object.assign(new Error("boom"), { code: "Internal" }))).toBe("Internal");
    expect(codeOf({ code: "ActionFailed" })).toBe("ActionFailed");
    expect(codeOf({ data: { code: "Internal" } })).toBeUndefined();
    expect(codeOf(new Error("boom"))).toBeUndefined();
    expect(codeOf(undefined)).toBeUndefined();
  });

  it("says_nothing_when_nothing_failed", () => {
    expect(troubleFrom(false, {})).toBeUndefined();
  });

  /** And the empty list is `undefined`, so the panel has one value to test. */
  it("an_empty_result_is_undefined_rather_than_an_empty_list", () => {
    const all: Record<string, ErrorCode | undefined> = { assets: "InvalidRequest" };
    expect(troubleFrom(false, all)).toBeUndefined();
  });
});
