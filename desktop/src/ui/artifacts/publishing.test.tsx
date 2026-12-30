/**
 * What a workspace says when a page the agent wrote did not become an
 * artifact.
 *
 * **Every assertion here is about something being said.** The defect this
 * covers is an absence: the watcher's `.catch(() => {})` and the control
 * plane's "every failure is an empty list" agreed to report nothing, so a
 * page that could not be published and a session that published nothing
 * drew the identical screen. A test that only checked the happy path would
 * have passed throughout.
 *
 * So each one asserts the sentence, and
 * [`nothing_is_said_when_nothing_is_wrong`] is the control: a panel that
 * narrated publishing on every workspace would pass all the others.
 */
import { describe, expect, it, vi } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { OverviewTab } from "~/ui/OverviewTab";
import { COPY, reasonOf, troubleFrom, type Trouble } from "~/ui/artifacts/publishing";
import type { Session } from "~/api/generated/model";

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
function drawn(publishing?: Trouble): string {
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

describe("what the overview says about publishing", () => {
  /**
   * **The control, and it is the one that matters most.**
   *
   * Most workspaces publish nothing and nothing is wrong with them. A panel
   * that said "Not published" on all of them would pass every other test in
   * this file and would be a worse product than the silence it replaced.
   */
  it("nothing_is_said_when_nothing_is_wrong", () => {
    const html = drawn(undefined);
    expect(html).not.toContain("publishing-trouble");
    expect(html).not.toContain(COPY.heading);
  });

  /**
   * A folder that is in the workspace and is not an artifact: named, with
   * the server's own reason under it.
   */
  it("a_folder_that_did_not_publish_is_named_with_its_reason", () => {
    const html = drawn({
      kind: "folders",
      folders: [
        {
          folder: "the-mock-up",
          why: "nothing in .firetower/artifacts/the-mock-up is an HTML page. An artifact needs an index.html",
        },
      ],
    });

    expect(html).toContain("publishing-trouble");
    expect(html).toContain(COPY.heading);
    expect(html).toContain("the-mock-up");
    expect(html).toContain("An artifact needs an index.html");
    // Said once, under the list, rather than on every row.
    expect(html.split(COPY.retrying).length - 1).toBe(1);
  });

  /** A refusal that arrived without words still says the attempt failed. */
  it("a_folder_that_failed_silently_still_says_so", () => {
    const html = drawn({ kind: "folders", folders: [{ folder: "the-mock-up" }] });

    expect(html).toContain("the-mock-up");
    expect(html).toContain(COPY.noReason);
  });

  /**
   * The workspace, which is a different fact: nothing will be found at all.
   *
   * And the folders are **not** listed under it. They cannot have been
   * found on this poll, so drawing them beneath a line that says nothing
   * will be found is the panel disagreeing with itself.
   */
  it("a_workspace_that_cannot_be_read_says_so", () => {
    const html = drawn({
      kind: "workspace",
      why: "reading .firetower/artifacts: Permission denied (os error 13)",
    });

    expect(html).toContain("Firetower can&#x27;t read this workspace");
    expect(html).toContain("Permission denied");
  });

  /**
   * And it says so when the failure arrived without words.
   *
   * The shape that made this a union: a rejection with no message was
   * `{ workspace: undefined, folders: [] }` under the old type, which the
   * panel read as "nothing to report about the workspace, and no folders"
   * and drew as a heading with nothing underneath.
   */
  it("a_workspace_that_cannot_be_read_says_so_without_a_reason", () => {
    const html = drawn({ kind: "workspace" });

    expect(html).toContain("Firetower can&#x27;t read this workspace");
    // And not a heading over a blank.
    expect(html).toContain(COPY.heading);
    expect(html).not.toContain("undefined");
  });
});

describe("what the watcher makes of a failure", () => {
  /**
   * The server's sentence is on `Error.message`.
   *
   * `ApiError.from` builds `new ApiError(body.code, body.message, status)`,
   * so a screen reading `error.data.message` draws nothing — which is a
   * mistake this app has already made once, in `BuyOrganisation`.
   */
  it("reads_the_servers_own_sentence", () => {
    expect(reasonOf(new Error("that artifact is over 5 MB"))).toBe("that artifact is over 5 MB");
    expect(reasonOf({ message: "the host didn't answer in time" })).toBe(
      "the host didn't answer in time",
    );
    // Nothing to say, rather than a sentence invented here.
    expect(reasonOf({ data: { message: "nowhere near the right place" } })).toBeUndefined();
    expect(reasonOf(undefined)).toBeUndefined();
    expect(reasonOf({ message: "" })).toBeUndefined();
  });

  /** Nothing wrong is `undefined`, so the panel has one value to test. */
  it("says_nothing_when_nothing_failed", () => {
    expect(troubleFrom(undefined, {})).toBeUndefined();
    expect(troubleFrom(null, {})).toBeUndefined();
  });

  it("carries_each_folder_that_failed", () => {
    expect(troubleFrom(undefined, { "the-mock-up": "no index.html", notes: undefined })).toEqual({
      kind: "folders",
      folders: [
        { folder: "the-mock-up", why: "no index.html" },
        { folder: "notes", why: undefined },
      ],
    });
  });

  /**
   * A listing that failed is the workspace's failure and hides the folders.
   *
   * Before the control plane told the two apart, a failed listing arrived
   * as `200 []` — no error, no folders, nothing for this function to be
   * given. The branch exists because the server's answer now distinguishes
   * them.
   */
  it("a_failed_listing_is_the_workspaces_failure", () => {
    expect(
      troubleFrom(new Error("reading .firetower/artifacts: Not a directory (os error 20)"), {
        "the-mock-up": "no index.html",
      }),
    ).toEqual({
      kind: "workspace",
      why: "reading .firetower/artifacts: Not a directory (os error 20)",
    });
  });

  /**
   * A listing that failed with no words is still the workspace's failure.
   *
   * There is no value of `Trouble` that means "nothing is wrong" — that is
   * `undefined` — so this cannot collapse into silence the way it did
   * while the two cases shared one object.
   */
  it("a_listing_that_failed_without_words_still_reports", () => {
    expect(troubleFrom({}, {})).toEqual({ kind: "workspace", why: undefined });
  });
});
