/**
 * The `@` picker, which two composers now draw.
 *
 * `mentions.test.ts` covers the text format. This covers the thing above the
 * box: what counts as a trigger, how many rows the list holds and in what
 * order the arrow keys count along them, where the caret lands after a pick,
 * and what the panel says — including the one way the home's differs from the
 * conversation's, which is that it has no worktree to offer files from and
 * must not pretend otherwise.
 *
 * The list was `Composer.tsx`'s alone and the home screen had none at all;
 * this file is what stops the two drifting now that they share one.
 */
import { describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import type { Artifact } from "~/api/generated/model";
import { MentionRows, replacing, rows, triggerAt, type Suggestion } from "./mention";

function artifact(over: Partial<Artifact> & { slug: string; title: string }): Artifact {
  return {
    id: `a_${over.slug}`,
    version: 1,
    versionId: null,
    bytes: 1000,
    hasPoster: false,
    mayShare: true,
    mine: true,
    path: `u/kevin/${over.slug}`,
    fromSessionId: "s_other",
    fromWorkspaceName: "another workspace",
    updatedAt: "2026-10-28T10:00:00Z",
    firstSeenLine: null,
    url: "",
    posterUrl: "",
    ...over,
  };
}

const SEVEN = Array.from({ length: 7 }, (_, i) =>
  artifact({ slug: `page-${i}`, title: `Page ${i}`, version: i + 1 }),
);
const file = (value: string, hint?: string): Suggestion => ({ kind: "file", value, hint });

describe("what opens the list", () => {
  it("is an `@` standing on its own, read at the caret", () => {
    expect(triggerAt("Make it match @")).toEqual({ kind: "@", at: 14, query: "", end: 15 });
    expect(triggerAt("Make it match @pri")).toMatchObject({ kind: "@", at: 14, query: "pri" });
  });

  it("is read at the caret, so an `@` gone back to is a trigger too", () => {
    // The caret sits just after the `@`, with the rest of the sentence to its
    // right. Reading the end of the draft instead would find nothing at all.
    expect(triggerAt("Match @ — same weight.", 7)).toEqual({ kind: "@", at: 6, query: "", end: 7 });
  });

  it("is not an address, and not an `@` glued to a word", () => {
    expect(triggerAt("write to kevin@firetower")).toBeUndefined();
    expect(triggerAt("v2@3")).toBeUndefined();
  });

  it("is `/` as well, which is the conversation's commands", () => {
    expect(triggerAt("/rev")).toMatchObject({ kind: "/", query: "rev" });
  });
});

describe("the eight rows, and the order the arrows count along", () => {
  it("takes five artifacts at most and lets the files fill the rest", () => {
    const { shownArtifacts, shownFiles, suggestions } = rows(SEVEN, [file("@a.ts"), file("@b.ts"), file("@c.ts"), file("@d.ts")]);
    expect(shownArtifacts).toHaveLength(5);
    expect(shownFiles).toHaveLength(3);
    expect(suggestions).toHaveLength(8);
  });

  it("gives the artifacts the low numbers, which is how they are drawn", () => {
    const { suggestions } = rows(SEVEN.slice(0, 2), [file("@a.ts")]);
    expect(suggestions.map((s) => (s.kind === "artifact" ? s.artifact.slug : s.value))).toEqual([
      "page-0",
      "page-1",
      "@a.ts",
    ]);
  });

  it("lets the files have all eight when there is no artifact to show", () => {
    const files = Array.from({ length: 10 }, (_, i) => file(`@${i}.ts`));
    expect(rows([], files).shownFiles).toHaveLength(8);
  });
});

describe("where a pick leaves the sentence and the caret", () => {
  it("replaces the token in place, keeping what followed it", () => {
    const token = triggerAt("Make it match @pri — same weight.", 18)!;
    expect(replacing("Make it match @pri — same weight.", token, "@pricing ")).toEqual({
      text: "Make it match @pricing  — same weight.",
      caret: 23,
    });
  });

  it("puts the caret after what it wrote, not at the end of the draft", () => {
    const text = "Compare @ with the old one";
    const token = triggerAt(text, 9)!;
    const after = replacing(text, token, "@pricing ");
    expect(after.text).toBe("Compare @pricing  with the old one");
    // Just past "@pricing ", so typing carries straight on from the handle.
    expect(after.text.slice(0, after.caret)).toBe("Compare @pricing ");
  });
});

const draw = (over: Partial<Parameters<typeof MentionRows>[0]> = {}) =>
  renderToStaticMarkup(
    <MentionRows
      artifacts={SEVEN}
      files={[]}
      sessionId=""
      query=""
      libraryEmpty={false}
      offersFiles={false}
      pick={0}
      onHover={() => {}}
      onPick={() => {}}
      {...over}
    />,
  );

describe("what the list says", () => {
  it("heads the section with the whole count, not the shown one", () => {
    const html = draw();
    expect(html).toContain("Artifacts");
    expect(html).toContain(">7<");
    expect(html).toContain("2 more — keep typing");
  });

  it("names the keys where they are used", () => {
    const html = draw();
    expect(html).toContain("move");
    expect(html).toContain("mention");
    expect(html).toContain("leave it");
  });

  it("marks the highlighted row for the keyboard to follow", () => {
    expect(draw({ pick: 2 })).toContain('id="composer-option-2" role="option" aria-selected="true"');
  });

  /* The home has no worktree, so it offers no files — and the line for a
     query that matched nothing must not promise one. The conversation's says
     "not an artifact, not a file" because there it is the truth. */
  it("does not offer a file on a screen that has none", () => {
    expect(draw({ query: "zebra", artifacts: [] })).toContain("No artifact called “zebra”.");
    expect(draw({ query: "zebra", artifacts: [], offersFiles: true })).toContain(
      "Nothing called “zebra” — not an artifact, not a file.",
    );
  });

  it("says an empty library once, and only before anything is typed", () => {
    const empty = { artifacts: [], libraryEmpty: true };
    expect(draw(empty)).toContain("No artifacts yet.");
    expect(draw({ ...empty, query: "pri" })).not.toContain("No artifacts yet.");
  });
});
