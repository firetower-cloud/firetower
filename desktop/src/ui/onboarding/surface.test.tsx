/**
 * The surface, rendered: what the chrome actually draws at each step.
 *
 * The pure tables beside this prove the rules. This proves the component
 * reads them — a `hasBack` that is right and a header that never calls it
 * are two green files and a missing button.
 *
 * `renderToStaticMarkup`, as the rest of `ui/` does; there is no DOM in this
 * suite. The scene comes with it, which is the point of the last block: 223
 * shapes either arrive with a coordinate system or they do not.
 */
import { describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { Onboarding, type Fact, type Summary } from "~/ui/onboarding/Onboarding";
import { ORDER_OWN, counter, hasBack, type Step } from "~/ui/onboarding/steps";
import * as copy from "~/ui/onboarding/onboarding-copy";

const draw = (step: Step, own = false, extra: Partial<Parameters<typeof Onboarding>[0]> = {}) =>
  renderToStaticMarkup(
    <Onboarding step={step} own={own} onBack={() => {}} onSignOut={() => {}} {...extra}>
      <h1>body</h1>
    </Onboarding>,
  );

describe("the header", () => {
  /**
   * **The control is asserted present where it should be, and absent where
   * it should not, in the same test.** QA plan Rule 2: a test that drives
   * the flow by pressing a control it never checked for does nothing and
   * then asserts about a screen that never changed.
   */
  it("draws Back exactly where the step order says it should", () => {
    for (const own of [false, true]) {
      for (const step of ORDER_OWN) {
        if (!own && step === "computer") continue;
        const html = draw(step, own);
        expect([step, own, html.includes('data-testid="ob-back"')]).toEqual([
          step,
          own,
          hasBack(step, own),
        ]);
      }
    }
  });

  it("counts the steps it counts, and names neither end", () => {
    expect(draw("task")).toContain(counter("task", false));
    expect(draw("task")).toContain(">1 of 5<");
    expect(draw("task", true)).toContain(">1 of 6<");
    /* Both ends: no counter, and no Sign out beside it. */
    for (const step of ["sign", "ready"] as const) {
      expect(draw(step)).not.toContain('data-testid="ob-count"');
      expect(draw(step)).not.toContain('data-testid="ob-sign-out"');
    }
    expect(draw("pay")).toContain('data-testid="ob-sign-out"');
  });

  it("always names the product and draws its mark", () => {
    const html = draw("task");
    expect(html).toContain(copy.FIRETOWER);
    expect(html).toContain('class="mk"');
  });

  it("names the back control for a screen reader, since it is a glyph", () => {
    expect(draw("task")).toContain(`aria-label="${copy.BACK}"`);
  });
});

describe("the answered steps", () => {
  const SUMS: Summary[] = [
    { step: "task", text: "Find and fix a failing test", onChange: () => {} },
    { step: "where", text: copy.A_FIRETOWER_MACHINE, onChange: () => {} },
  ];

  it("collapses each to a row with a way back into it", () => {
    const html = draw("pay", false, { summaries: SUMS });
    expect(html).toContain("Find and fix a failing test");
    expect(html).toContain(copy.A_FIRETOWER_MACHINE);
    expect(html).toContain('data-testid="ob-change-task"');
    expect(html).toContain('data-testid="ob-change-where"');
    expect((html.match(new RegExp(`>${copy.CHANGE}<`, "g")) ?? []).length).toBe(2);
  });

  /**
   * **The row echoes the answer; it does not describe it.**
   *
   * The owner's binding is the answer itself, so a row for a job somebody
   * typed is that sentence and nothing else. Asserted as an exact text node
   * rather than a `toContain`, because *contains the answer* is also true of
   * a row that wraps it in a sentence of our own.
   */
  it("shows the answer itself, with nothing added to it", () => {
    const html = draw("pay", false, { summaries: SUMS });
    expect(html).toContain('<span id="ob-said-task">Find and fix a failing test</span>');
    expect(html).toContain(`<span id="ob-said-where">${copy.A_FIRETOWER_MACHINE}</span>`);
  });

  /**
   * Every *Change* is named from the answer beside it.
   *
   * Five identical *Change*s are five identical announcements. The name is
   * composed by `aria-labelledby` out of the word and the row's own answer,
   * so it is unambiguous without a per-step string being written for it.
   */
  it("names every Change link from the row it belongs to", () => {
    const html = draw("pay", false, { summaries: SUMS });
    expect(html).toContain('aria-labelledby="ob-change-task ob-said-task"');
    expect(html).toContain('aria-labelledby="ob-change-where ob-said-where"');
    /* The ids the names point at have to be the ids that exist. */
    expect(html).toContain('id="ob-said-task"');
    expect(html).toContain('id="ob-change-task"');
    /* And no per-step copy crept back in. */
    expect(html).not.toContain("aria-label=\"Change");
  });

  /** A tick per answered row — the owner's shape, and the sign it is settled. */
  it("ticks each answered row", () => {
    const html = draw("pay", false, { summaries: SUMS });
    const rows = html.slice(html.indexOf("ob-summaries"), html.indexOf("ob-step"));
    expect((rows.match(/lucide-check/g) ?? []).length).toBe(2);
  });

  /** Nothing answered yet is no rows, not an empty box with a border. */
  it("draws nothing at all before anything has been answered", () => {
    expect(draw("task")).not.toContain('data-testid="ob-summaries"');
  });
});

describe("the facts card", () => {
  const FACTS: Fact[] = [
    { text: "Small machine, starting", ok: false, wait: true },
    { text: "Claude Code", ok: true },
  ];

  /** Both halves in one test: present past `where`, absent before it. */
  it("appears once something has been decided and not before", () => {
    for (const step of ["sign", "task"] as const) {
      expect(draw(step)).not.toContain('data-testid="ob-facts"');
    }
    for (const step of ["where", "pay", "agent", "code", "ready"] as const) {
      expect(draw(step)).toContain('data-testid="ob-facts"');
    }
  });

  it("heads with the job, or says there is not one yet", () => {
    expect(draw("pay", false, { jobLine: "Draft release notes" })).toContain(
      "Draft release notes",
    );
    expect(draw("pay")).toContain(copy.YOUR_FIRST_JOB);
  });

  /**
   * A fact that is waiting draws three dots instead of a tick, and one that
   * is done draws the tick. Asserted together, because *no tick* is also
   * what a card with no facts at all looks like.
   */
  it("waits with dots and settles with a tick", () => {
    const html = draw("agent", false, { facts: FACTS });
    expect(html).toContain('class="wk"');
    expect(html).toContain("Small machine, starting");
    expect(html).toContain("Claude Code");
    /* One tick, for the one settled fact — not two, and not none. */
    expect((html.match(/<svg[^>]*lucide-check/g) ?? []).length).toBe(1);
  });
});

describe("the tower", () => {
  it("arrives with a coordinate system", () => {
    /* The transplant's first defect: the extractor mangled both of these
       into `sc-camel-…`, and without them the scene draws at 800×860 device
       pixels in the corner rather than filling its column. */
    const html = draw("task");
    expect(html).toContain('viewBox="0 0 800 860"');
    expect(html).toContain('preserveAspectRatio="xMidYMax slice"');
    expect(html).not.toContain("sc-camel");
  });

  it("brings all 223 of its shapes", () => {
    const html = draw("ready");
    const shapes = html.match(/<(circle|path|g|rect|svg)\b/g) ?? [];
    /* The scene's own 223, plus whatever the chrome draws — the mark and the
       tick glyphs. The floor is what matters: a scene that lost its body
       renders a card beside an empty box, and nothing else goes red. */
    expect(shapes.length).toBeGreaterThanOrEqual(223);
  });

  /**
   * The sky is painted on the column, and it changes with the step.
   *
   * Both ends asserted together: the deepest night at the door and the dawn
   * at the end are different strings, so a scene stuck on one palette fails
   * here as well as in `scene.test.ts`.
   */
  it("paints the column with the step's own sky", () => {
    expect(draw("sign")).toContain("background:#101a2c");
    expect(draw("ready")).toContain("background:#f0a873");
    expect(draw("sign")).not.toContain("background:#f0a873");
  });

  it("says nothing to a screen reader", () => {
    expect(draw("task")).toMatch(/<svg class="sc" aria-hidden="true"/);
  });
});
