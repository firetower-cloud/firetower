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
 * ## When there are no prices to show yet
 *
 * `list_shapes` is behind `may_rent`, which wants an administrator of an
 * organisation, and this step comes **before** `pay` creates one. So on a
 * signup the catalogue answers 403 and there is nothing to price.
 *
 * The option is still drawn — the deployment does rent, and only this
 * person's standing is missing — but without a figure and without the size
 * grid, because the alternative is inventing a price, and the one kind of
 * string that must never be invented is money. The size is then chosen at
 * `pay`, which is where the purchase flow already draws the catalogue and
 * where it is readable. `machine-catalogue.ts` is where *refused* is kept
 * apart from *absent*, and the hand-back flags this as the one place the
 * drawing and the server's permissions disagree.
 */
import { Check } from "lucide-react";
import type { Shape } from "~/api/generated/model";
import { money } from "~/api/money";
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
} from "~/ui/onboarding/onboarding-copy";

/** The two specifications the prototype's size tiles carry. */
function specOf(shape: Shape): string {
  return `${shape.cpus} cores, ${gb(shape.memoryMb)} GB`;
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
                  {chosen && <span data-testid="ob-cloud-price">{aMonth(money(chosen.pricePerMonth))}</span>}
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
