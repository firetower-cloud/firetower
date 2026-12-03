/**
 * The one plan control in the composer bar: how much is left, and what
 * happens when it is gone.
 *
 * One button, because it is one subject. What shipped before was two —
 * `on limit: ask me` beside `▬▬ 63%` — and the structure was right while the
 * content was wrong: the number was the *context window*, which has nothing
 * to do with the policy next to it. This is the same control with the right
 * number in it.
 *
 * The mode is always in the qualifier. Whether this will move on its own is a
 * standing fact about the conversation rather than an event, so it does not
 * wait for something to go wrong — and it reads in the segmented control's
 * own words, so the chip and the menu can never disagree.
 */
import { ArrowLeftRight, ChevronDown } from "lucide-react";
import { Twin } from "./Twin";
import { COPY } from "./copy";
import { qualifier, readout, type ChipState, type Plan } from "./rules";

export function PlanFace({
  account,
  state,
  now,
  /** 3 drops the qualifier, leaving the meter and the figure. */
  compact = 0,
}: {
  account: Plan;
  state: ChipState;
  now: number;
  compact?: number;
}) {
  const r = readout(account, now);

  /* A switch in flight replaces the readout entirely: there is no useful
     headroom to report for the seconds it takes, and the name of where the
     work is going is the thing somebody wants. */
  if (state.switching) {
    return (
      <>
        <span className="sw">
          <ArrowLeftRight className="h-3 w-3" strokeWidth={1.6} />
        </span>
        <span className="lbl" data-testid="composer-plan-figure" data-tone={r.tone}>
          {/* **The plan being moved to, not the one being left.** The server
              claims the switch before it moves the session, so during
              `state: "switching"` the session still holds the source plan —
              and the chip read `Moving to Startup plan (Alex)` while moving
              away from Alex. `movingTo` is the destination off the switch
              record; the account in hand is the origin. */}
          {COPY.plan.switchingTo(state.movingTo ?? account.name)}
        </span>
        <ChevronDown className="h-3 w-3 shrink-0" strokeWidth={2} />
      </>
    );
  }

  const qual = compact >= 3 ? "" : qualifier(account, state, now);
  return (
    <>
      {/* The amber pip, and never ember: ember means an agent is waiting on
          you, and a switcher that has turned itself off is not that. */}
      {state.stopped ? (
        <span className="st" data-s="warn" />
      ) : state.switched ? (
        <span className="sw">
          <ArrowLeftRight className="h-3 w-3" strokeWidth={1.6} />
        </span>
      ) : null}
      <Twin account={account} now={now} />
      <span className="fig" data-testid="composer-plan-figure" data-tone={r.tone}>
        {r.fig}
      </span>
      {qual && <span className="qual">· {qual}</span>}
      <ChevronDown className="h-3 w-3 shrink-0" strokeWidth={2} />
    </>
  );
}

/**
 * The control when there is nothing ticked.
 *
 * Not an error and not disabled: the sheet behind it is the way out, so the
 * chip still opens. Work cannot start, which the composer says where work
 * would start.
 */
export function NoPlanFace() {
  return (
    <>
      <span className="fig" data-testid="composer-plan-figure" data-tone="none">
        {COPY.plan.noneTicked}
      </span>
      <ChevronDown className="h-3 w-3 shrink-0" strokeWidth={2} />
    </>
  );
}
