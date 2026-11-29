import { readFileSync } from "node:fs";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { matching } from "./StartComposer";
import { replacing, rows, triggerAt } from "./mention";
import { handleFor, rankArtifacts } from "~/mentions";
import { firstMessage } from "~/workspace/outbox";
import type { Artifact } from "~/api/generated/model";

/**
 * Filtering the repository list.
 *
 * The rule is one line, and every way of getting it wrong is invisible until
 * somebody types: a missing fold loses `Firetower` to `firetower`, a prefix
 * match loses `api-gateway` to `firetower-cloud/api-gateway`, and a missing
 * trim loses everything to the space after a word.
 */
const REPOS = [
  { slug: "firetower-cloud/api-gateway" },
  { slug: "firetower-cloud/firetower" },
  { slug: "firetower-cloud/Firetower-CLI" },
  { slug: "other/discord-issue-bot" },
];

describe("which repositories a query leaves", () => {
  it("leaves all of them when nothing has been typed", () => {
    expect(matching(REPOS, "")).toEqual(REPOS);
    expect(matching(REPOS, "   ")).toEqual(REPOS);
  });

  it("matches the half of the slug anybody remembers, not just the owner", () => {
    expect(matching(REPOS, "api").map((r) => r.slug)).toEqual(["firetower-cloud/api-gateway"]);
  });

  it("ignores case on both sides", () => {
    expect(matching(REPOS, "FIRETOWER-CLI").map((r) => r.slug)).toEqual([
      "firetower-cloud/Firetower-CLI",
    ]);
    expect(matching(REPOS, "cli").map((r) => r.slug)).toEqual(["firetower-cloud/Firetower-CLI"]);
  });

  it("ignores the space left by a word somebody typed and went back from", () => {
    expect(matching(REPOS, " discord ").map((r) => r.slug)).toEqual(["other/discord-issue-bot"]);
  });

  it("leaves nothing when nothing matches, so the menu can say so", () => {
    expect(matching(REPOS, "no-such-thing")).toEqual([]);
  });
});

/**
 * `@` before there is a session.
 *
 * The bug this covers: the home composer had no mention code at all, and
 * could not simply be given the conversation's — a pick there calls
 * `mention_artifact`, which puts the page in the workspace and answers with
 * the path the block under the message names, and on this screen there is no
 * workspace until `create_session` has answered.
 *
 * This suite has no DOM, so what is exercised is the chain the component runs
 * rather than the keystrokes that run it: the trigger, the ranking with no
 * session to be *in*, the handle a pick writes into the sentence, and the
 * first message that chain ends up sending. The panel itself is covered in
 * `mention.test.tsx`, and what the outbox does with a mention in
 * `workspace/outbox.test.ts`.
 */
const published = (over: Partial<Artifact> & { slug: string; title: string }): Artifact =>
  ({
    id: `a_${over.slug}`,
    version: 1,
    versionId: null,
    bytes: 1000,
    hasPoster: false,
    mayShare: true,
    mine: true,
    path: `u/kevin/${over.slug}`,
    fromSessionId: "s_elsewhere",
    fromWorkspaceName: "pricing rework",
    updatedAt: "2026-10-28T10:00:00Z",
    firstSeenLine: null,
    url: "",
    posterUrl: "",
    ...over,
  }) as Artifact;

/** A version is a moment, and the block says which — so the clock is held. */
const NOW = Date.parse("2026-10-28T12:00:00Z");
const PRICING = published({ slug: "pricing", title: "Pricing, three tiers", version: 3, updatedAt: "2026-10-28T10:00:00Z" });
const LIBRARY = [
  published({ slug: "onboarding", title: "Onboarding, five screens", fromWorkspaceName: "auth cleanup" }),
  PRICING,
];

/** No session: the home is not in one, which is the whole of this screen's case. */
const NOWHERE = "";

describe("the @ list on the home composer", () => {
  beforeEach(() => {
    vi.useFakeTimers();
    vi.setSystemTime(NOW);
  });
  afterEach(() => vi.useRealTimers());

  it("opens on an `@` wherever the caret is", () => {
    const draft = "Ok I want a quickfix, from the main composer here @";
    const token = triggerAt(draft, draft.length);
    expect(token).toMatchObject({ kind: "@", query: "" });
    expect(rows(rankArtifacts(LIBRARY, token!.query, NOWHERE), []).suggestions).toHaveLength(2);
  });

  it("narrows as the query is typed, with no session to rank against", () => {
    // `rankArtifacts` puts this workspace's first. There is no workspace, so
    // nothing is anybody's and the library's own order stands — the case the
    // session-coupled call could not have been given.
    expect(rankArtifacts(LIBRARY, "pri", NOWHERE).map((a) => a.slug)).toEqual(["pricing"]);
    expect(rankArtifacts(LIBRARY, "zebra", NOWHERE)).toEqual([]);
  });

  it("writes the handle into the sentence where the `@` was", () => {
    const draft = "Make it match @pri — same weight.";
    const token = triggerAt(draft, 18)!;
    const handle = handleFor(PRICING, []);
    expect(handle).toBe("pricing");
    expect(replacing(draft, token, `@${handle} `).text).toBe("Make it match @pricing  — same weight.");
  });

  /**
   * **The half that is not visible on this screen.** A handle with no line
   * under it resolving it is a reference the agent cannot follow, so the
   * first message of the new session has to carry the block — built exactly
   * as `Composer.submit` builds one, which is why both go through
   * `firstMessage`.
   */
  it("carries the mention into the first message of the session it starts", () => {
    const started = "s_new";
    const message = firstMessage(
      "Make it match @pricing — same weight.",
      [".firetower/attachments/notes.md"],
      [{ handle: "pricing", artifact: PRICING, path: ".firetower/attachments/pricing-v3.html" }],
      started,
    );
    expect(message.split("\n")).toEqual([
      "Make it match @pricing — same weight.",
      "",
      ".firetower/attachments/notes.md",
      "",
      "Mentioned artifacts:",
      '- @pricing is "Pricing, three tiers" (v3), published 2h ago from the workspace "pricing rework". Page: .firetower/attachments/pricing-v3.html',
    ]);
  });

  /**
   * The reported bug was a screen that referenced none of this. A chain test
   * passes with the component unwired, so the one thing that cannot be
   * checked without a browser is checked the way `styles-contract.test.ts`
   * checks a screen still wants its rules: the composer has to still mount
   * the shared picker.
   */
  it("still mounts the shared picker", () => {
    const src = readFileSync(new URL("./StartComposer.tsx", import.meta.url), "utf8");
    expect(src).toContain("MentionRows");
    expect(src).toContain("useTrigger");
  });
});
