import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

/**
 * **`.ob` must declare a width, and this exists because it once did not.**
 *
 * It shipped with `height: 100%` and no width. Height had a parent to resolve
 * against; width had nothing — so inside a row-flex parent the rule
 * shrink-to-fit its content, and at 1440px the whole surface drew 315px wide.
 * The question column broke to one word a line and the tower became a strip.
 *
 * Measured in Chrome, both ways: without a width `.ob` is 315px in a 1440px
 * window and each half 153px; with one it is 1440 and 716/716.
 *
 * **A source read, and it is honest about being one.** It cannot say the
 * surface fills the window — only a browser can, and the suite has none. What
 * it can say is that the two declarations whose absence caused this are
 * present, which is the thing that regressed. The full check is
 * `scripts/assert-design.mjs`, which needs a running app.
 */
describe("the onboarding surface", () => {
  const ob = (() => {
    const css = readFileSync(new URL("../../styles.css", import.meta.url), "utf8");
    const at = css.indexOf("\n  .ob {");
    expect(at, ".ob is no longer a rule in styles.css").toBeGreaterThan(-1);
    const end = css.indexOf("\n  }", at);
    expect(end, ".ob's rule does not close").toBeGreaterThan(at);
    return css.slice(at, end);
  })();

  it("takes a width, so it cannot shrink to its content", () => {
    expect(ob).toMatch(/\bwidth:\s*100%/);
  });

  it("grows in a flex parent, which is what Gate renders it in", () => {
    expect(ob).toMatch(/\bflex:\s*1\b/);
  });

  it("keeps a floor of zero, so a card's width cannot become the pane's", () => {
    expect(ob).toMatch(/\bmin-width:\s*0/);
  });
});
