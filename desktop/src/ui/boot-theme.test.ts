/**
 * @vitest-environment jsdom
 *
 * **The frames before `theme.ts` runs are painted in the colours the app
 * settles on, not in the ones the sheet falls back to.**
 *
 * `styles.css` lifts the desk's own dark ladder — ground `#1d1d1e` against
 * `globals.css`'s `#0b0b0c`, bone `#eaeaeb` against `#f4f4f5` — and scopes it
 * to `[data-theme="dark"]`. That attribute is written by `theme.ts`, which is
 * JavaScript. So every frame between the stylesheet landing and the bundle
 * running resolves `--color-ground` to the *unlifted* value, and the window
 * then steps onto the ladder.
 *
 * The block's own note said `data-theme="dark"` is always written, so scoping
 * to it was safe. It is always written **eventually**. The frames before that
 * are the ones this ticket put a drawing in.
 *
 * ## Why this is a defect here and was not before
 *
 * The same step happens on the build before this one and nobody can see it:
 * the page is empty until React mounts, so the ground changes colour under
 * nothing. This release paints a stationary tower there. A waiting surface
 * whose background changes colour under the artwork is a smaller copy of the
 * defect the whole ticket exists to remove — *do not show somebody something
 * and then change it*.
 *
 * ## What this file can check, and what it cannot
 *
 * **It can check the rule**, which is the cause: every selector that hands
 * the root a ladder token under `data-theme="dark"` must hand it the same
 * token with no attribute at all. That is asked of `Element.matches` — the
 * DOM's own matcher, not a reimplementation of one — against a bare `<html>`
 * and a dark one.
 *
 * **It cannot check the cascade on the page that ships.** The built page is
 * an inline `<style>` and an external stylesheet in one head, and which of
 * two equal-specificity rules in the same layer wins is decided by document
 * order between two files this suite sees only as text. That is not a gap
 * worth pretending away: it is exactly the shape of lie that has now bitten
 * this branch twice — a harness on `retry: false` where the app retries, and
 * an inline `@layer base` block that is inert once the stylesheet arrives.
 *
 * So the measurement is a script rather than an assertion:
 *
 *     pnpm measure:boot
 *
 * It serves `dist/`, holds the bundle, and reports the computed ground before
 * and after `theme.ts` in both themes. **Run it against `dist`, never the dev
 * server** — the dev server injects the stylesheet from JavaScript, so the
 * inline block wins there and a fix can look right and ship inert. That is
 * the difference this finding was made of.
 */
import { readFileSync } from "node:fs";
import { afterEach, beforeEach, describe, expect, it } from "vitest";

const here = process.cwd().endsWith("desktop") ? "." : "desktop";
const bare = (css: string) => css.replace(/\/\*[\s\S]*?\*\//g, " ");
const SHEETS = bare(readFileSync(`${here}/src/styles.css`, "utf8") + "\n" + readFileSync(`${here}/src/globals.css`, "utf8"));

/**
 * Every `selector { … }` in either sheet that hands out a custom property,
 * paired with the properties it hands out.
 *
 * A flat scan rather than a parser: token blocks have no nested braces, so a
 * body that contains none is the whole of what needs matching here. Anything
 * with a nested rule in it is not a token block and is not this file's
 * business.
 */
const handedOut = [...SHEETS.matchAll(/([^{}]*)\{([^{}]*)\}/g)]
  .map(([, prelude, body]) => ({
    selector: prelude.trim().split("\n").pop()!.trim(),
    tokens: [...body.matchAll(/(--color-[a-z0-9-]+)\s*:/g)].map((m) => m[1]),
  }))
  .map((r) => ({
    ...r,
    /* **`@theme` is `:root`**, which is a fact about the build rather than a
       convenience here: Tailwind compiles that block into custom properties
       on `:root`, and it is where `globals.css` keeps the whole token sheet.
       Discarding it as an at-rule left the bare root with no colours at all
       and made every comparison below two empty lists. */
    selector: r.selector === "@theme" ? ":root" : r.selector,
  }))
  .filter((r) => r.tokens.length > 0 && !r.selector.startsWith("@"));

/**
 * The document's own root, wearing the attribute `theme.ts` would have
 * written — or none, which is every frame before it runs.
 *
 * **The real root and not a detached `<html>`.** `:root` matches the root of
 * a document and nothing else, so an element built with `createElement` is
 * handed no tokens by it at all — which looked exactly like the defect being
 * tested and would have gone green the moment the defect was fixed.
 */
function root(theme: "none" | "dark" | "light") {
  const html = document.documentElement;
  if (theme === "none") html.removeAttribute("data-theme");
  else html.setAttribute("data-theme", theme);
  return html;
}

/** Whether a selector reaches the root in this state, asked of the DOM. */
function matching(selector: string, theme: "none" | "dark" | "light") {
  try {
    return root(theme).matches(selector);
  } catch {
    /* A selector this DOM cannot parse hands nothing to anybody here. */
    return false;
  }
}

/** The selectors that hand `token` to a root in this state. */
const reaching = (token: string, theme: "none" | "dark" | "light") =>
  handedOut
    .filter((r) => r.tokens.includes(token) && matching(r.selector, theme))
    .map((r) => r.selector);

/**
 * What the desk lifts for dark, derived from what that means rather than
 * from the selector it is currently written under.
 *
 * **The dark branch is whatever reaches a dark root and not a light one.**
 * Naming the selector instead — it was `[data-theme="dark"]` — makes this
 * list empty the moment somebody rewrites it, and an empty list is five
 * assertions that pass over nothing. The `beforeEach` below is the second
 * guard on the same hazard.
 */
const LADDER = [
  ...new Set(
    handedOut
      .filter((r) => matching(r.selector, "dark") && !matching(r.selector, "light"))
      .flatMap((r) => r.tokens),
  ),
];

beforeEach(() => {
  expect(LADDER.length, "the desk no longer lifts a dark ladder").toBeGreaterThan(5);
});

afterEach(() => {
  document.documentElement.removeAttribute("data-theme");
});

describe("the colours of the frames before the theme is written", () => {
  /**
   * **The rule, which is the cause.**
   *
   * A root with no `data-theme` is a root a moment before `theme.ts` runs,
   * and it has to be handed the same ladder a dark root is. Asserted per
   * token so a failure names the one that drifted rather than the set.
   */
  it.each([["--color-ground"], ["--color-bone"]])(
    "hands %s to a root with no attribute, as it does to a dark one",
    (token) => {
      expect(
        reaching(token, "none"),
        "a frame before theme.ts is painted in a colour the app then steps off",
      ).toEqual(reaching(token, "dark"));
    },
  );

  /** And the whole ladder, so a token added to it cannot be left behind. */
  it("hands the whole ladder to both, token for token", () => {
    for (const token of LADDER) {
      expect(reaching(token, "none"), `${token} is dark-only`).toEqual(reaching(token, "dark"));
    }
  });

  /**
   * **And light is not traded for it.**
   *
   * The ladder is the *dark* branch: a root that says light must not be
   * handed it, or the fix for a step in one theme is a wrong theme in the
   * other. There is still one handover for a light customer — nothing can
   * know the preference before the script that reads it runs — and it is the
   * one they have always had.
   */
  it("hands the dark ladder to nobody who has asked for light", () => {
    for (const token of LADDER) {
      const inLight = reaching(token, "light");
      const inDark = reaching(token, "dark");
      expect(
        inDark.filter((s) => s.includes("dark") || s.includes('not([data-theme="light"])')),
        `${token} has no dark-branch rule at all`,
      ).not.toEqual([]);
      expect(
        inLight.filter((s) => s.includes('not([data-theme="light"])')),
        `${token}: the dark ladder reaches a light window`,
      ).toEqual([]);
    }
  });

  /**
   * **The control on all three**, and the reason they are not vacuous: a
   * sheet that declared these nowhere, or under a selector this DOM cannot
   * match, would satisfy every `toEqual` above with two empty lists.
   */
  it("the control: somebody really does hand these out", () => {
    for (const theme of ["none", "dark", "light"] as const) {
      expect(reaching("--color-ground", theme), `nothing grounds a ${theme} root`).not.toEqual([]);
    }
  });
});
