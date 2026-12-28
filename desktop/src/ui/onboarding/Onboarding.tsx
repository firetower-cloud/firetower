/**
 * The surface the whole flow is drawn on: a question on the left, the tower
 * on the right.
 *
 * It owns the chrome and nothing else — the header, the answered-step rows,
 * the facts card and the scene. Each step supplies its own body and knows
 * nothing about any of this. That split is what lets the sign-in step be
 * drawn on the far side of authentication from the rest: `sign` happens in
 * `Connect`, before a session exists, and `where` through `ready` happen
 * behind `Gate`. The scene crosses that boundary as a step name and nothing
 * else does.
 *
 * ## Why the answered steps stay on screen
 *
 * A wizard is a sequence of pages you have left behind. This is one surface:
 * every answered step collapses to a row saying what was said, with the way
 * back to saying it differently. That is the brief's shape, and it is what
 * makes a step reversible without a page of its own: the machine chosen at
 * `where` is still on screen, and still changeable, from the card where it
 * is paid for.
 *
 * **The prototype does not draw these.** It is a slideshow with an *Opens
 * on* control, so it shows one step at a time and has nothing to collapse.
 * The brief and the specification both carry them, so they are built, and
 * the strings are in `onboarding-copy.ts` under the one section of that file
 * that is ours rather than the prototype's.
 *
 * ## The scene is handed a string
 *
 * `Scene` is memoised on the step name, so the 223 shapes are not touched
 * when a character is typed into a textarea. The sky is painted on the
 * column rather than on the SVG so the rounded corners survive, and it takes
 * the same 1.4s crossfade the shapes do.
 */
import { Check, ChevronLeft } from "lucide-react";
import { Mark } from "~/ui/Mark";
import { TowerScene } from "~/ui/onboarding/TowerScene";
import { sceneValues } from "~/ui/onboarding/scene";
import { at, counted, counter, hasBack, type Step } from "~/ui/onboarding/steps";
import { BACK, CHANGE, FIRETOWER, SIGN_OUT, YOUR_FIRETOWER } from "~/ui/onboarding/onboarding-copy";

/**
 * One answered step, collapsed.
 *
 * **`text` is the person's own answer, echoed back — not a sentence about
 * it.** The owner's binding is `S.ans[n]`: whatever they said, shown. A row
 * reading *Kevin's Firetower · Just you* where they typed a name is the
 * interface narrating itself, and it was built that way once and corrected.
 * A step that was skipped has no row, rather than a row saying so.
 */
export type Summary = {
  /** Which step this is, so React can key the rows and tests can find them. */
  step: Step;
  /** What they answered, verbatim. */
  text: string;
  onChange: () => void;
};

/**
 * One line on the facts card.
 *
 * `wait` is the only thing on this flow that is genuinely waiting on a
 * machine somewhere else, and it is drawn as three dots in place of the
 * tick rather than as a second row.
 *
 * Declared in `answers.ts`, which is what builds them, and re-exported here
 * because this is what draws them.
 */
export type { Fact } from "~/ui/onboarding/answers";
import type { Fact } from "~/ui/onboarding/answers";

export function Onboarding({
  step,
  own,
  summaries = [],
  facts = [],
  onBack,
  onSignOut,
  children,
}: {
  step: Step;
  /** Whether a computer of your own was chosen, which is what makes it seven steps. */
  own: boolean;
  summaries?: Summary[];
  facts?: Fact[];
  /**
   * Back, and signing out. **Both optional, because `sign` draws neither** —
   * it is index 0, so `hasBack` and `counted` are false and the header is the
   * mark alone. `Connect` mounts this surface for the door without having a
   * step to go back to or a session to leave.
   *
   * **No handler, no control.** A step that has a position to go back to can
   * still withhold the way there, and one does: `pay`, while a payment is
   * being recorded. `BuyOrganisation` took the chevron away for that window
   * and said why — a browser coming back from the provider has been charged
   * and is waiting for it to be written down, and leaving the screen mid-write
   * is the one navigation on this flow that can lose money. Drawing a button
   * whose handler is absent would be the same trap with a dead control on it.
   */
  onBack?: () => void;
  onSignOut?: () => void;
  /** The live step's own body. */
  children: React.ReactNode;
}) {
  const back = hasBack(step, own) && !!onBack;
  /* **From `pay`, which is index 2 — and it was index 2 before, when that
     was `where`.** The number is the prototype's and has not moved; what
     moved is the step under it, because `task` is gone from both orders.

     That is the right step for it. The card's rule was *nothing to say
     before something has been decided*, and what it used to say at `where`
     was the job somebody had typed one screen earlier — the heading this
     card no longer has. `factsFor` puts its first line on the card at
     `pay`, so drawing it at `where` now would be a title over nothing,
     which is the empty panel this condition exists to prevent.

     The other half of the prototype's condition, *not narrow*, is the media
     query in the sheet: it is a question about the viewport, and asking it
     in JavaScript means asking `matchMedia`, which does not exist on a
     server render. */
  const showCard = at(step, own) >= 2;

  return (
    <div className="ob" data-testid="onboarding" data-step={step}>
      <section className="ob-side">
        <header className="ob-head">
          {back && (
            <button className="bk" aria-label={BACK} onClick={onBack} data-testid="ob-back">
              <ChevronLeft size={20} strokeWidth={1.7} aria-hidden />
            </button>
          )}
          <span className="mk">
            <Mark size={22} />
          </span>
          <strong className="nm">{FIRETOWER}</strong>
          {counted(step, own) && (
            <>
              <span className="n" data-testid="ob-count">
                {counter(step, own)}
              </span>
              <button className="out" onClick={onSignOut} data-testid="ob-sign-out">
                {SIGN_OUT}
              </button>
            </>
          )}
        </header>

        <div className="ob-body">
          <div className="ob-card">
            {summaries.length > 0 && (
              <div className="ob-sums" data-testid="ob-summaries">
                {summaries.map((s) => (
                  <div className="ob-sum" key={s.step} data-testid={`ob-summary-${s.step}`}>
                    <i aria-hidden>
                      <Check size={18} strokeWidth={2} />
                    </i>
                    <span id={`ob-said-${s.step}`}>{s.text}</span>
                    {/* **Named from what is already on the row.** Five bare
                        *Change*s are five identical announcements, and the
                        answer beside each is the only thing telling them
                        apart. `aria-labelledby` composes the name out of the
                        word and that answer — *Change, find and fix a
                        failing test* — so the control is unambiguous without
                        anybody writing a per-step string for it. */}
                    <button
                      className="ch"
                      id={`ob-change-${s.step}`}
                      aria-labelledby={`ob-change-${s.step} ob-said-${s.step}`}
                      onClick={s.onChange}
                      data-testid={`ob-change-${s.step}`}
                    >
                      {CHANGE}
                    </button>
                  </div>
                ))}
              </div>
            )}
            <div className="ob-step">{children}</div>
          </div>
        </div>
      </section>

      {/* The sky is the column's background rather than the SVG's, so the
          22px corners clip the picture instead of being painted over by it. */}
      <div className="ob-scene" style={{ background: sceneValues(step).c.sky }}>
        <TowerScene step={step} />
        {showCard && (
          <div className="ob-facts" data-testid="ob-facts">
            {/* **`Your Firetower`, and it was `Your first job`.** The title
                held the flow's promise over every screen from `pay`
                onwards: the job somebody typed at step 2, headlining a card
                that is a receipt for what has been set up and over a flow
                that never started it. The card lists what exists; this is
                what to call the thing it belongs to. */}
            <b>{YOUR_FIRETOWER}</b>
            {facts.map((f) => (
              <div className="f" key={f.text}>
                <i>
                  {f.wait ? (
                    <span className="wk" aria-hidden>
                      <i />
                      <i />
                      <i />
                    </span>
                  ) : (
                    f.ok && <Check size={16} strokeWidth={2.2} aria-hidden />
                  )}
                </i>
                <span>{f.text}</span>
              </div>
            ))}
          </div>
        )}
      </div>
    </div>
  );
}
