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
    expect(draw("where")).toContain(counter("where", false));
    expect(draw("where")).toContain(">1 of 4<");
    expect(draw("where", true)).toContain(">1 of 5<");
    /* Both ends: no counter, and no Sign out beside it. */
    for (const step of ["sign", "ready"] as const) {
      expect(draw(step)).not.toContain('data-testid="ob-count"');
      expect(draw(step)).not.toContain('data-testid="ob-sign-out"');
    }
    expect(draw("pay")).toContain('data-testid="ob-sign-out"');
  });

  it("always names the product and draws its mark", () => {
    const html = draw("where");
    expect(html).toContain(copy.FIRETOWER);
    expect(html).toContain('class="mk"');
  });

  /**
   * Drawn at `pay` and not at `where`: the first step this flow draws has
   * no Back, so there is no glyph on it to name. See `steps.ts`'s `FIRST`.
   */
  it("names the back control for a screen reader, since it is a glyph", () => {
    expect(draw("pay")).toContain(`aria-label="${copy.BACK}"`);
  });

  /**
   * **And the first step a customer sees has no way back to a blank one.**
   *
   * Beside the table above rather than folded into it: that test compares
   * the header against `hasBack`, so a `hasBack` that drifted would move
   * both halves together and stay green. This names the screen.
   */
  it("draws no Back on the first step", () => {
    for (const own of [false, true]) {
      expect(draw("where", own)).not.toContain('data-testid="ob-back"');
    }
  });
});

describe("the answered steps", () => {
  const SUMS: Summary[] = [
    { step: "where", text: copy.A_FIRETOWER_MACHINE, onChange: () => {} },
    { step: "pay", text: "Kevin's Firetower", onChange: () => {} },
  ];

  it("collapses each to a row with a way back into it", () => {
    const html = draw("agent", false, { summaries: SUMS });
    expect(html).toContain("Kevin&#x27;s Firetower");
    expect(html).toContain(copy.A_FIRETOWER_MACHINE);
    expect(html).toContain('data-testid="ob-change-pay"');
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
    const html = draw("agent", false, { summaries: SUMS });
    expect(html).toContain('<span id="ob-said-pay">Kevin&#x27;s Firetower</span>');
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
    const html = draw("agent", false, { summaries: SUMS });
    expect(html).toContain('aria-labelledby="ob-change-pay ob-said-pay"');
    expect(html).toContain('aria-labelledby="ob-change-where ob-said-where"');
    /* The ids the names point at have to be the ids that exist. */
    expect(html).toContain('id="ob-said-pay"');
    expect(html).toContain('id="ob-change-pay"');
    /* And no per-step copy crept back in. */
    expect(html).not.toContain("aria-label=\"Change");
  });

  /** A tick per answered row — the owner's shape, and the sign it is settled. */
  it("ticks each answered row", () => {
    const html = draw("agent", false, { summaries: SUMS });
    const rows = html.slice(html.indexOf("ob-summaries"), html.indexOf("ob-step"));
    expect((rows.match(/lucide-check/g) ?? []).length).toBe(2);
  });

  /** Nothing answered yet is no rows, not an empty box with a border. */
  it("draws nothing at all before anything has been answered", () => {
    expect(draw("where")).not.toContain('data-testid="ob-summaries"');
  });
});

describe("the facts card", () => {
  const FACTS: Fact[] = [
    { text: "Small machine, starting", ok: false, wait: true },
    { text: "Claude Code", ok: true },
  ];

  /**
   * Both halves in one test: present from `pay`, absent before it.
   *
   * **It was present from `where`, and the step under index 2 moved when
   * `task` was deleted.** `factsFor` puts its first line on the card at
   * `pay`, and what the card used to say at `where` was the job typed one
   * screen earlier — the heading it no longer has. Drawing it at `where`
   * now would be a title over nothing.
   */
  it("appears once something has been decided and not before", () => {
    for (const step of ["sign", "where"] as const) {
      expect(draw(step)).not.toContain('data-testid="ob-facts"');
    }
    for (const step of ["pay", "agent", "code", "ready"] as const) {
      expect(draw(step)).toContain('data-testid="ob-facts"');
    }
  });

  /**
   * **It is headed `Your Firetower`, and it was headed `Your first job`.**
   *
   * The job somebody typed at step 2 stood over every screen of the
   * right-hand column — over a card that lists what has been set up, in a
   * flow that never started it. That title held the promise for the whole
   * of the flow.
   */
  it("heads the card with what the card is about", () => {
    expect(draw("pay")).toContain(copy.YOUR_FIRETOWER);
    expect(draw("pay")).not.toContain("Your first job");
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
    const html = draw("where");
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
    expect(draw("where")).toMatch(/<svg class="sc" aria-hidden="true"/);
  });
});
