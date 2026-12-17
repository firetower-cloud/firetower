/**
 * Moving the seat count, in both directions, and the figure either way.
 *
 * A sheet, because there is a number to move and a figure to read before
 * anything is applied. `POST …/subscription/seats` with `confirm: false` on
 * every step of the stepper and `confirm: true` once — **the same endpoint
 * for the preview and the change**, which is the far side's own reason: *"a
 * preview reached by a different path from the change it previews is a
 * preview of something else."*
 *
 * ## It buys seats as well as giving them back
 *
 * **The ceiling binds consumption, never purchase.** An organisation may
 * hold more seats than it has people, by any amount, at any time, and
 * nothing here refuses a seat increase for want of somebody to fill it —
 * the owner's ruling, and the product's own first screen already works that
 * way: somebody picks a seat count at signup, pays, and invites nobody for
 * days. An idle seat is a paid-for state rather than a problem, so nothing
 * on this sheet warns about one.
 *
 * This reverses the design's own §5, which drew **+** stopping at the count
 * the sheet opened on. What that section named as the cost of reversing it
 * is exactly what this costs: a second title, and a submit for the other
 * direction. The seat grid needs no fourth tile state — an empty paid-for
 * seat *is* a free tile, which is what it already draws.
 *
 * **The ids did not move.** Every `reduce-*` in the contract is unchanged,
 * including `reduce-credit`, which now holds a charge when the count goes
 * up: none of them ever carried the word on screen, and renaming a contract
 * to match a label is how a QA pass goes red for nothing.
 *
 * ## Out immediately, back as credit
 *
 * Seat changes bill **immediately** — `always_invoice`, not
 * `create_prorations`. Adding a seat charges the card when the seat is
 * added. Giving one back **does not refund the card**; it lands as credit
 * against the next invoice.
 *
 * **The asymmetry is real and it is not an oversight**: you cannot take
 * money back for a seat somebody sat in for three weeks, so the only honest
 * direction for a reduction is forward. It needs no sentence, because each
 * string already names its own timing — *today* against *to your next
 * invoice*. `billing-copy.amountDue` is where that is decided, once.
 *
 * ## An occupied seat cannot be released, and the sheet shows it
 *
 * The grid shrinks as you press. Each **−** takes an empty seat off the end;
 * when only held ones are left the control is dead, and the reason is the
 * row of faces. **No sentence accompanies it.** *"Only empty seats can be
 * released"* was written and cut: the grid is the demonstration, and a line
 * narrating a disabled control is the failure the copy bar names by example.
 * What appears at the floor is a way forward rather than a reason.
 *
 * ## What it still refuses
 *
 * **Going below `held`.** That is consumption, and a seat with an invitation
 * out cannot be released any more than one with a person in it. **−** stops
 * there and the grid is the explanation.
 *
 * **Nothing caps the other end here.** The far side refuses past its own
 * `MAX_SEATS` and says so in its own sentence, which arrives on the quote
 * before anybody presses — so a ceiling invented on this side would be a
 * second ceiling nobody decided.
 */
import { useEffect, useRef, useState } from "react";
import { Minus, Plus, Receipt, SquareArrowOutUpRight, UsersRound } from "lucide-react";
import { Icon } from "~/components/ui";
import { money } from "~/api/money";
import { why } from "~/data";
import { navigate } from "~/shims/next-navigation";
import { useChangeSeats } from "~/api/generated/organization/organization";
import type { Invitation } from "~/api/generated/model/invitation";
import type { ProrationPreview } from "~/api/generated/model/prorationPreview";
import type { Subscription } from "~/api/generated/model/subscription";
import type { User } from "~/api/generated/model/user";
import { Sheet } from "~/ui/config/AddPerson";
import * as copy from "~/ui/config/billing-copy";
import { CANCEL } from "~/ui/config/invite-copy";
import { Seats } from "~/ui/config/SeatTiles";
import { held } from "~/ui/config/seats";

/**
 * How long after the last press the quote goes.
 *
 * **And the in-flight one is abandoned rather than awaited**: a quote for a
 * count nobody is on any more is a figure that will be wrong when it lands.
 */
const QUOTE_AFTER_MS = 250;

export function ChangeSeats({
  orgId,
  plan,
  users,
  invitations,
  onClose,
  onChanged,
}: {
  orgId: string;
  plan: Subscription;
  users: User[];
  invitations: Invitation[];
  onClose: () => void;
  onChanged: () => void;
}) {
  /** **The floor is `held`**, so a seat with an invitation out cannot be
   *  released any more than one with a person in it. */
  const floor = held(users, invitations);
  const [to, setTo] = useState(plan.seats);
  const [preview, setPreview] = useState<ProrationPreview | null>(null);
  const quote = useChangeSeats();
  const apply = useChangeSeats();
  const less = useRef<HTMLButtonElement>(null);

  const atFloor = to <= floor;
  /* Nothing to quote at the count the sheet opened on: no change, no
     figure, and a preview of nought would read as a charge of nought. */
  const changing = to !== plan.seats;

  /* **Debounced, and the in-flight one is abandoned.** React Query keeps the
     latest mutation's state, so a quote that lands for a count that has
     since moved is discarded here rather than drawn. */
  useEffect(() => {
    if (!changing) {
      setPreview(null);
      return;
    }
    setPreview(null);
    const at = window.setTimeout(() => {
      quote.mutate(
        { orgId, data: { seats: to, confirm: false } },
        { onSuccess: (quoted) => setPreview(quoted.preview) },
      );
    }, QUOTE_AFTER_MS);
    return () => window.clearTimeout(at);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [to, orgId, changing]);

  /* **Focus the control somebody opened this to press.** At the floor it is
     disabled, so focus falls to `reduce-more`. */
  useEffect(() => {
    less.current?.focus();
  }, []);

  const quoting = changing && !preview && !quote.error;
  const failed = quote.error ?? apply.error;

  const go = () => {
    if (!changing || atFloor || quoting || apply.isPending || failed) return;
    /* **Re-quote first.** The figure the administrator read may be older
       than the seat count — and `confirm: true` is what moves the money, so
       it is sent against the count on screen now. */
    apply.mutate(
      { orgId, data: { seats: to, confirm: true } },
      { onSuccess: () => onChanged() },
    );
  };

  return (
    <Sheet
      label={copy.CHANGE_SEATS}
      title={copy.CHANGE_SEATS}
      /* **No sub-head.** Everything one could say — what reduces, how far,
         what it is worth — is drawn below it as a control, a grid and a
         figure. */
      says=""
      testId="reduce-seats-sheet"
      onClose={onClose}
    >
      <div className="dbody scroll-slim">
        <div className="form !gap-4">
          <div className="flex items-center gap-3">
            <div className="flex items-center gap-1 rounded-[11px] bg-overlay p-[3px]">
              <button
                ref={less}
                type="button"
                className="btn plain h-[30px] w-[30px] max-[560px]:h-11 max-[560px]:w-11 justify-center p-0"
                data-testid="reduce-less"
                aria-label={copy.FEWER_SEATS}
                disabled={atFloor}
                onClick={() => setTo((n) => Math.max(floor, n - 1))}
              >
                <Icon of={Minus} size={16} />
              </button>
              <span
                data-testid="reduce-count"
                aria-live="polite"
                aria-label={copy.SEATS}
                className="min-w-[42px] text-center font-narrow text-title tabular-nums text-bone"
              >
                {to}
              </span>
              {/* **No ceiling on this side.** An organisation may buy
                  spare seats, and the only limit is the far side's own,
                  which arrives as its own sentence on the quote. */}
              <button
                type="button"
                className="btn plain h-[30px] w-[30px] max-[560px]:h-11 max-[560px]:w-11 justify-center p-0"
                data-testid="reduce-more"
                aria-label={copy.MORE_SEATS}
                onClick={() => setTo((n) => n + 1)}
              >
                <Icon of={Plus} size={16} />
              </button>
            </div>
            <span className="text-ui text-dim">{copy.planSeats(titleOf(plan.plan), to)}</span>
          </div>

          {/* The same grid the pane draws, shrinking. Inert: here an empty
              seat is the thing being given back rather than a door to fill
              it. */}
          <div className="!mt-0">
            <Seats users={users} invitations={invitations} cap={to} testId="reduce-grid" />
          </div>

          {atFloor ? (
            /* **The way forward rather than the reason.** The row is the
               navigation, and nothing narrates the dead control above it. */
            <button
              type="button"
              className="whereto !mt-1 w-full"
              data-testid="reduce-floor"
              onClick={() => navigate("/configuration/people")}
            >
              <span className="g">
                <Icon of={UsersRound} size={16} />
              </span>
              <p>{copy.REMOVE_SOMEBODY_IN_PEOPLE}</p>
              <span className="text-dim">
                <Icon of={SquareArrowOutUpRight} size={14} />
              </span>
            </button>
          ) : null}

          {failed ? (
            /* The far side's own three sentences, and the middle one is the
               money fact — *the seat count has not changed*. Reworded here
               it would stop being checkable against the Rust. */
            <p className="mt-1 text-ui text-brick" data-testid="reduce-error">
              {why(failed)}
            </p>
          ) : quoting ? (
            <div data-testid="reduce-settling">
              <span className="settling block h-[62px] rounded-[14px]" />
              <span className="settling mt-2.5 block h-2.5 w-[188px]" />
            </div>
          ) : preview ? (
            <div>
              <div className="found" data-testid="reduce-preview">
                <span className="text-dim">
                  <Icon of={Receipt} size={16} />
                </span>
                <span className="tx">
                  <b>{copy.perMonth(money({ cents: preview.monthlyCents, currency: preview.currency }))}</b>
                  <s>{copy.planSeats(titleOf(plan.plan), to)}</s>
                </span>
              </div>
              {/* **Positive figure, direction in the verb.** The sign is read
                  in one place and turned into one of two sentences there. */}
              <p className="mt-2.5 text-ui text-dim" data-testid="reduce-credit">
                {copy.amountDue(preview.amountDueCents, preview.currency)}
              </p>
            </div>
          ) : null}
        </div>
      </div>

      <div className="sh-foot">
        <button type="button" data-testid="reduce-cancel" onClick={onClose} className="btn quiet ml-auto">
          {CANCEL}
        </button>
        <button
          type="button"
          data-testid="reduce-submit"
          disabled={!changing || atFloor || quoting || apply.isPending || !!failed}
          onClick={go}
          className="btn primary disabled:opacity-50"
        >
          {apply.isPending ? copy.CHANGING : to > plan.seats ? copy.payFor(to) : copy.reduceTo(to)}
        </button>
      </div>
    </Sheet>
  );
}

/** @see `Billing.titleOf` — one plan is sold and a lookup with one row goes
 *  stale the day there are two. */
function titleOf(plan: string): string {
  return plan.charAt(0).toUpperCase() + plan.slice(1);
}
