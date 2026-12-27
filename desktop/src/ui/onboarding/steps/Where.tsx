/**
 * *Where should it run?* — the fork that decides how long the flow is.
 *
 * Two options. A Firetower machine, which is rented and charged for, and a
 * computer of your own, which is free and inserts the eighth step. Choosing
 * the second is the only thing in the flow that changes the step count, and
 * the counter changes with it the moment it is pressed.
 *
 * ## Prices are read and never written
 *
 * Every figure on this screen comes from `GET /api/v1/machines/shapes`,
 * which computes it on read from the supplier's live rate plus margin and
 * stores nothing. The prototype's `$11.68` is what the catalogue happened to
 * answer on the day it was drawn and is not a constant to copy. Formatting
 * goes through `api/money.ts`, where *the symbol is never ours* is written
 * down.
 *
 * ## When there are no prices to show
 *
 * `list_shapes` is readable here — it takes `State` rather than `Acting`
 * and asks `may_read_the_catalogue`, which wants only that somebody is
 * signed in, because a price list is not a purchase. That change was made
 * for this step: it comes **before** `pay` creates an organisation, and
 * under `may_rent` it had a catalogue it could not read.
 *
 * **The refusal path stays, because a refusal is still possible.** The
 * supplier can be unreachable, a deployment can lose its configuration, and
 * a self-hosted installation never mounts these routes at all. Where the
 * catalogue cannot be read the option is still drawn — the deployment does
 * rent, and what is missing is the answer rather than the capability — but
 * without a figure and without the size grid, because the alternative is
 * inventing a price and money is the one string that must never be
 * invented. The size is then chosen at `pay`.
 *
 * `machine-catalogue.ts` is where *refused* is kept apart from *absent*.
 */
import { Check } from "lucide-react";
import type { Shape } from "~/api/generated/model";
import { money, rate } from "~/api/money";
import { gb } from "~/ui/config/CreateCloudMachine";
import {
  A_FIRETOWER_MACHINE,
  CONTINUE,
  FREE,
  MY_OWN_COMPUTER,
  OWN_COMPUTER_SUB,
  SIZE_GROUP,
  WE_SET_IT_UP,
  WHERE_HEADING,
  WHERE_SUB,
  aMonth,
  anHour,
} from "~/ui/onboarding/onboarding-copy";

/**
 * The two specifications the prototype's size tiles carry.
 *
 * **`gb()` carries its own unit**, so appending a second one printed *4 GB
 * GB* on every row of the one screen where somebody chooses what to pay
 * for. Found by driving the flow; the test above it read
 * `toContain("2 cores, 4 GB")`, which is a prefix of the wrong string and
 * so was green against it.
 */
function specOf(shape: Shape): string {
  return `${shape.cpus} cores, ${gb(shape.memoryMb)}`;
}

export function Where({
  shapes,
  offersAMachine,
  own,
  size,
  onCloud,
  onOwn,
  onSize,
  onContinue,
}: {
  /** The catalogue, already filtered to what is offerable. Empty where it could not be read. */
  shapes: Shape[];
  /** Whether to draw the Firetower machine option at all. False only on a deployment with no supplier. */
  offersAMachine: boolean;
  own: boolean;
  /** The chosen shape's code, or empty. */
  size: string;
  onCloud: () => void;
  onOwn: () => void;
  onSize: (code: string) => void;
  onContinue: () => void;
}) {
  const chosen = shapes.find((s) => s.code === size);
  /* Nothing is chosen until something is pressed, so somebody who has only
     arrived cannot continue past a question they have not answered. */
  const answered = own || (!own && (chosen !== undefined || shapes.length === 0));

  return (
    <>
      <div>
        <h1>{WHERE_HEADING}</h1>
        <p>{WHERE_SUB}</p>
      </div>

      <div className="ob-picks">
        {offersAMachine && (
          <div className="ob-pick" data-on={!own}>
            <button
              aria-pressed={!own}
              onClick={onCloud}
              data-testid="ob-pick-cloud"
              className="hd"
            >
              <span className="dot" aria-hidden>
                <Check size={14} strokeWidth={2.6} />
              </span>
              <span className="tx">
                <b>
                  <span>{A_FIRETOWER_MACHINE}</span>
                  {/* **No figure where there is no price**, rather than a
                      placeholder. See the header: this step runs before
                      there is an organisation to read the catalogue as. */}
                  {chosen?.pricePerHour ? (
                    <span data-testid="ob-cloud-price">{anHour(rate(chosen.pricePerHour))}</span>
                  ) : (
                    chosen && (
                      <span data-testid="ob-cloud-price">{aMonth(money(chosen.pricePerMonth))}</span>
                    )
                  )}
                </b>
                <s>{WE_SET_IT_UP}</s>
              </span>
            </button>

            {!own && shapes.length > 0 && (
              <div role="group" aria-label={SIZE_GROUP} className="ob-sizes">
                {shapes.map((shape) => (
                  <button
                    key={shape.code}
                    aria-pressed={shape.code === size}
                    onClick={() => onSize(shape.code)}
                    data-testid={`ob-size-${shape.code}`}
                    className="ob-size"
                    data-on={shape.code === size}
                  >
                    <b>
                      <span>{shape.displayName}</span>
                      <span data-testid={`ob-size-price-${shape.code}`}>
                        {money(shape.pricePerMonth)}
                      </span>
                    </b>
                    <s>{specOf(shape)}</s>
                  </button>
                ))}
              </div>
            )}
          </div>
        )}

        <div className="ob-pick" data-on={own}>
          <button aria-pressed={own} onClick={onOwn} data-testid="ob-pick-own" className="hd">
            <span className="dot" aria-hidden>
              <Check size={14} strokeWidth={2.6} />
            </span>
            <span className="tx">
              <b>
                <span>{MY_OWN_COMPUTER}</span>
                <span>{FREE}</span>
              </b>
              <s>{OWN_COMPUTER_SUB}</s>
            </span>
          </button>
        </div>
      </div>

      <button
        disabled={!answered}
        onClick={onContinue}
        data-testid="ob-continue"
        className="go"
      >
        {CONTINUE}
      </button>
    </>
  );
}
