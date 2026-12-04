/**
 * One plan in a ranked list: mark, name, binding window and reset, and a
 * fixed-width readout.
 *
 * **One shape, three lists** — the account pane, the on-limit chain and the
 * model picker's plans — so a plan reads the same wherever it is compared.
 * Three uses is why this is a component rather than three lists that drift.
 *
 * The right-hand column is a fixed width whatever it holds, so a plan with a
 * figure and a plan with a phrase line up and a mixed list stays a column.
 */
import { Check, ChevronDown, ChevronUp } from "lucide-react";
import { AgentMark, AGENT_LABEL, AGENT_SHORT } from "~/components/AgentMark";
import { Badge } from "~/components/ui";
import type { Agent } from "~/api/generated/model";
import { COPY } from "./copy";
import {
  ageShort,
  binding,
  canReportLimits,
  checkedAt,
  excludedWhy,
  resets,
  staleAccount,
  tone,
  windowTight,
  type Plan,
} from "./rules";

/** Below half an hour the age is noise on a line that already says plenty. */
const OLD_ENOUGH_TO_SAY = 30 * 60_000;

export function PlanRow({
  account,
  now,
  testPrefix = "limit-plan",
  position,
  blankPosition,
  inUse,
  dimmed,
  tag,
  tick,
  next,
  move,
  first,
  last,
  onPick,
  onMove,
}: {
  account: Plan;
  now: number;
  /** `limit-plan`, `account-row`, `selection-plan` — whose list this is. */
  testPrefix?: string;
  /** Its place in the order. Absent under Ask me, which orders nothing. */
  position?: number;
  /** Hold the column open without numbering the row. Excluded rows do this. */
  blankPosition?: boolean;
  inUse?: boolean;
  dimmed?: boolean;
  tag?: string;
  tick?: boolean;
  /** The plan a limit would move to. `data-next`, for the list to be asserted. */
  next?: boolean;
  move?: boolean;
  first?: boolean;
  last?: boolean;
  onPick?: () => void;
  onMove?: (to: "up" | "down") => void;
}) {
  const bind = binding(account);
  const stale = staleAccount(account, now);
  const left = bind?.usedPercent == null ? null : Math.round(100 - bind.usedPercent);
  const why = excludedWhy(account);
  const checked = checkedAt(account);
  const engine = AGENT_LABEL[account.kind as Agent] ?? account.kind;
  const short = AGENT_SHORT[account.kind as Agent] ?? account.kind.toLowerCase();

  /* On an engine that can never report, the reason takes the line instead of
     the window and the reset: a reset answers "when does it come back", and
     this one never went away. The provider name is already in the reason, so
     the short form is dropped rather than said twice. */
  const sub =
    why === "no-signal"
      ? COPY.menu.noSignalWhy(engine)
      : !bind
        ? `${short} — ${COPY.menu.noReadingWhy.toLowerCase()}`
        : [
            `${short} · ${windowTight(bind.scope)}, ${resets(bind.resetsAt, now) ?? "no reset time"}`,
            checked != null && now - checked >= OLD_ENOUGH_TO_SAY ? ageShort(now - checked) : null,
          ]
            .filter(Boolean)
            .join(" · ");

  /* A plan currently refusing says so in the words the chip uses, rather than
     drawing "0% left" and leaving somebody to work out that nought is a stop. */
  const figure =
    left == null
      ? canReportLimits(account)
        ? COPY.plan.noReadingYet
        : COPY.plan.noReading
      : why === "blocked"
        ? COPY.plan.nothingLeft
        : COPY.plan.left(left);

  /* No track at all where no reading can ever arrive. An empty outline is the
     drawing for "none has come in"; using it here would promise one. */
  const noTrack = left == null && !canReportLimits(account);
  const shade = !bind || stale ? "mute" : tone(bind);

  const inside = (
    <>
      {position != null ? (
        <span className="pos">{position}</span>
      ) : blankPosition ? (
        <span className="pos" />
      ) : null}
      <span className="g">
        <AgentMark agent={account.kind as Agent} size={12} />
      </span>
      <span className="tx">
        <b>{account.name}</b>
        <s>{sub}</s>
      </span>
      {tag && <Badge>{tag}</Badge>}
      <span className="rd">
        <span className="pc" data-tone={why === "blocked" ? "brick" : shade}>
          {figure}
        </span>
        {!noTrack && (
          <span className="tk" data-stale={stale} data-none={left == null}>
            {left != null && (
              <i style={{ width: `${left}%`, background: `var(--color-${stale ? "mute" : tone(bind!)})` }} />
            )}
          </span>
        )}
      </span>
      {/* Up and down, never a drag. There is no drag anywhere in this
          product, and a reorder you can do with the keyboard is one more
          person who can do it. */}
      {move && (
        <span className="mv">
          <button
            type="button"
            disabled={first}
            aria-label={COPY.menu.moveUp}
            data-testid={`limit-plan-up-${account.id}`}
            onClick={(e) => {
              e.stopPropagation();
              onMove?.("up");
            }}
          >
            <ChevronUp className="h-[11px] w-[11px]" strokeWidth={2} />
          </button>
          <button
            type="button"
            disabled={last}
            aria-label={COPY.menu.moveDown}
            data-testid={`limit-plan-down-${account.id}`}
            onClick={(e) => {
              e.stopPropagation();
              onMove?.("down");
            }}
          >
            <ChevronDown className="h-[11px] w-[11px]" strokeWidth={2} />
          </button>
        </span>
      )}
      {tick !== undefined && (
        <span className="tick">{tick && <Check className="h-3.5 w-3.5" strokeWidth={2} />}</span>
      )}
    </>
  );

  /* `role="button"` on a div, not a `<button>`: the Manual rows carry their
     own up and down buttons, and a button inside a button is invalid markup
     the parser silently unpicks — the move controls end up as siblings on a
     line of their own. `List.Row` records the same trap with a checkbox
     inside an anchor. */
  return (
    <div
      role={onPick ? "button" : undefined}
      tabIndex={onPick ? 0 : undefined}
      onClick={onPick}
      onKeyDown={(e) => {
        if (!onPick) return;
        if (e.key === "Enter" || e.key === " ") {
          e.preventDefault();
          onPick();
        }
      }}
      className="prow2"
      data-testid={`${testPrefix}-${account.id}`}
      data-in={!!inUse}
      data-off={!!dimmed}
      data-excluded={why ?? undefined}
      data-next={next ? "true" : undefined}
      /* At 374 the sub line is the first thing the ellipsis takes, and on an
         excluded row the sub line is the load-bearing half. The title carries
         it in full. */
      title={why ? `${account.name}. ${sub}` : undefined}
    >
      {inside}
    </div>
  );
}

/**
 * The plans that cannot be an automatic target, below a rule.
 *
 * Two causes — refusing right now, or an engine that can never report — and
 * one vocabulary. Out of the numbering and below the ranking rather than at
 * the bottom of it: last in a ranked list still reads as a candidate, and
 * below a rule does not. Absent entirely when there is nothing to exclude.
 *
 * No move buttons in Manual either. There is nowhere useful to move them to.
 */
export function ExcludedGroup({
  plans,
  now,
  numbered,
  testPrefix,
  onPick,
}: {
  plans: Plan[];
  now: number;
  /** Hold the number column open, so the rows line up with the ranked ones. */
  numbered?: boolean;
  testPrefix?: string;
  onPick?: (account: Plan) => void;
}) {
  if (!plans.length) return null;
  return (
    <>
      <div className="mline" />
      <div data-testid="limit-excluded-list">
        <div className="gsub">{COPY.menu.excluded}</div>
        <div className="px-[3px]">
          {plans.map((a) => (
            <PlanRow
              key={a.id}
              account={a}
              now={now}
              blankPosition={numbered}
              testPrefix={testPrefix}
              onPick={onPick && (() => onPick(a))}
            />
          ))}
        </div>
      </div>
    </>
  );
}
