/**
 * Every modal sheet mounts on the body.
 *
 * **What this is defending.** A `z-index` on any ancestor opens a stacking
 * context, and a child cannot escape it however large its own `z-index` is.
 * The sharing sheet is `z-60` and the project page's `.ptop` — the header the
 * chip sits in — is `z-index: 1`, so the sheet painted at the header's level
 * and the composer below it covered the footer. It looked open and its
 * buttons could not be clicked, at 1024, 1180, 1440 and 1680.
 *
 * **What this cannot do.** It cannot see the symptom. The suite renders to
 * static markup in Node with no DOM, so there is no layout, no paint, and
 * nothing to ask whether one box covers another — that needs a browser. What
 * it can do is pin the *cause*: the mount point. A sheet portalled to the
 * body has no ancestor to be trapped by, and a sheet that stops being
 * portalled is the regression.
 *
 * So one half asks `overlay` what it does, and the other reads the sheets to
 * see that they go through it. Reading source as a test is the arrangement
 * `projects/copy.test.ts` already uses to hold two halves of one sentence
 * together, and the reason is the same: the alternative is a second
 * transcription that can drift while the build stays green.
 */
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { overlay } from "~/ui/overlay";

const read = (file: string) => readFileSync(new URL(file, import.meta.url), "utf8");

describe("where a sheet mounts", () => {
  /**
   * The branch the suite itself runs in. `renderToStaticMarkup` cannot render
   * a portal at all, so an unconditional one would make every sheet
   * untestable — and a test that cannot see the thing it is about is the kind
   * that passes while the screen is broken.
   */
  it("returns the sheet in place where there is no document", () => {
    expect(typeof document).toBe("undefined");
    const sheet = <div data-testid="x" />;
    expect(overlay(sheet)).toBe(sheet);
  });

  /** And a portal to the body wherever there is one. */
  it("portals to the body where there is a document", () => {
    const body = { nodeType: 1 } as unknown as HTMLElement;
    (globalThis as { document?: unknown }).document = { body };
    try {
      const out = overlay(<div />) as { $$typeof?: symbol; containerInfo?: unknown };
      expect(out.$$typeof).toBe(Symbol.for("react.portal"));
      expect(out.containerInfo).toBe(body);
    } finally {
      delete (globalThis as { document?: unknown }).document;
    }
  });
});

/**
 * **The half that fails when somebody un-portals a sheet.**
 *
 * Anchored to the modal root rather than to the word `overlay`, so it is
 * about the thing that matters: a full-window scrim at a high `z-index` is a
 * sheet, and a sheet is mounted on the body. Adding one that is not is what
 * this catches, which is how the sharing sheet shipped broken on one of its
 * two surfaces.
 */
describe("the sheets go through it", () => {
  const SHEETS: [string, string][] = [
    ["Sharing.tsx", read("./Sharing.tsx")],
    ["projects/ProjectForm.tsx", read("./projects/ProjectForm.tsx")],
  ];

  it.each(SHEETS)("%s mounts every modal root on the body", (_name, source) => {
    /* A modal root: fixed, covering the window, above the page. `.veil` is
       the same thing written as a class, which is why both spellings count. */
    const roots = [
      ...source.matchAll(/className="(?:fixed inset-0 z-\[\d+\]|veil)[^"]*"/g),
    ];
    expect(roots.length).toBeGreaterThan(0);

    for (const root of roots) {
      /* What returns it. Within the few lines above the root's own element,
         because that is where a `return` for it has to be. */
      const before = source.slice(Math.max(0, root.index - 400), root.index);
      expect(
        before,
        `a modal root in ${_name} is returned in place rather than through overlay()`,
      ).toMatch(/return overlay\(|overlay\(sheet\)|const sheet = \(/);
    }
  });

  /** And the helper is imported rather than each sheet rolling its own. */
  it.each(SHEETS)("%s uses the one helper", (_name, source) => {
    expect(source).toContain('from "~/ui/overlay"');
    expect(source).not.toContain("createPortal");
  });
});
