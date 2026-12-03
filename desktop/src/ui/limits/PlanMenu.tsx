/**
 * The one menu: how much is left, and what happens when it is gone.
 *
 * Both halves of one subject, ordered by why anybody opens it — the windows
 * first, because people come here worried about running out, not to audit a
 * policy. It is the app's own `Pop` card with its `.mi` rows, at 400px rather
 * than the default.
 */
import { AlertTriangle, ChevronLeft, ChevronRight } from "lucide-react";
import { Badge, Review, Segmented } from "~/components/ui";
import { ExcludedGroup, PlanRow } from "./PlanRow";
import { Gauge, GaugeLine } from "./Gauge";
import { COPY } from "./copy";
import {
  ageText,
  binding,
  canReportLimits,
  canTarget,
  cannotTarget,
  chainExcluded,
  chainTargets,
  checkedAt,
  modeSaid,
  others,
  reorder,
  staleAccount,
  staleWindow,
  windowShort,
  type LimitMode,
  type Plan,
  type RankedPlan,
} from "./rules";

/**
 * The headroom half: every window the provider reports, binding one first and
 * at full strength, the others directly under it. Nothing behind a disclosure.
 */
export function PlanHeadroom({
  account,
  engineLabel,
  history,
  now,
}: {
  account: Plan;
  /** `Claude Code`, as this install names it. Never the stored `ClaudeCode`. */
  engineLabel: string;
  /** The record of a switch that has happened, for the rest of the conversation. */
  history?: string;
  now: number;
}) {
  const bind = binding(account);
  const checked = checkedAt(account);
  const stale = staleAccount(account, now);
  const staleOne = staleWindow(account, now);
  const reports = canReportLimits(account);

  return (
    <>
      <div className="mhead flex items-center gap-2.5">
        <span className="min-w-0 flex-1">
          <b>{account.name}</b>
          <s>
            {engineLabel}
            {account.isDefault ? ` · ${COPY.menu.isDefault}` : ""}
          </s>
        </span>
        <Badge>{COPY.menu.inUse}</Badge>
      </div>

      <div className="px-2.5 pb-2.5 pt-0.5">
        {bind ? (
          <Gauge account={account} limit={bind} binding now={now} />
        ) : (
          <div className="gauge">
            <div className="ln">
              <span className="w">{reports ? COPY.menu.noReadingWhy : COPY.plan.noReading}</span>
            </div>
          </div>
        )}
        {others(account).map((l, i) => (
          <GaugeLine key={`${l.scope}-${i}`} account={account} limit={l} now={now} />
        ))}

        {/* The dangerous case: a Kimi plan draws a healthy gauge and a mode
            that says Smart, and neither is false. What is false is the
            inference — that something will catch this when it runs out.
            Amber, in the slot the stale-reading line uses, because it is the
            same class of statement: a fact that invalidates what is above it. */}
        {!reports && (
          <p className="mt-2.5 text-meta text-amber" data-testid="plan-no-signal">
            {COPY.menu.noSignalLine(engineLabel)}
          </p>
        )}

        {/* **The reading's age, in one place and in both of its forms.** It
            was in the heading as `· checked 25m ago` *and* here when stale,
            so the Copy table's fresh form — `Checked 4 minutes ago` — was
            never rendered at all and the short lowercase one it was rendered
            as is not in the table. One line, two readings: amber when the
            reading has outlived the window it describes, because that is a
            fact which invalidates the gauges above it, and quiet when it has
            not. */}
        {checked != null && (
          <p
            className={`mt-2.5 text-meta ${staleOne ? "text-amber" : "text-mute"}`}
            data-testid="plan-observed"
          >
            {staleOne
              ? COPY.menu.checkedStale(
                  ageText(now - checked),
                  windowShort(staleOne.scope).toLowerCase(),
                )
              : COPY.menu.checked(ageText(now - checked))}
          </p>
        )}

        {history && (
          <p className="mt-2 text-meta text-dim" data-testid="plan-history">
            {history}
          </p>
        )}
      </div>
    </>
  );
}

/**
 * The notices above the composer, at their existing tones.
 *
 * Three states the product has today and does not draw: a window that is full
 * without being a stop, a selection with nothing left in it, and a switcher
 * that has turned itself off.
 */
export function LimitNotice({
  title,
  sub,
  actions,
  tone = "amber",
}: {
  title: string;
  sub?: string;
  actions?: React.ReactNode;
  tone?: "amber" | "brick" | "slate" | "sage";
}) {
  return (
    <Review
      tone={tone}
      className="mt-0 mb-2"
      testId="composer-notice"
      mark={<AlertTriangle className="h-4 w-4" strokeWidth={1.75} />}
      acts={actions}
    >
      <p className="mt-0">{title}</p>
      {sub && <p className="text-meta text-dim">{sub}</p>}
    </Review>
  );
}

/**
 * The on-limit half, which is collapsed by default.
 *
 * The common reason to open this card is *how much have I got left*, and the
 * policy is a standing setting somebody set once. So the second half is one
 * row that answers both questions a glance asks — what happens on a limit,
 * and which plan is next — and opens for the rest.
 */
export function OnLimit({
  account,
  pool,
  chain,
  mode,
  order,
  selection,
  stopped,
  open,
  now,
  onToggle,
  onMode,
  onOrder,
}: {
  account: Plan;
  /** Only what is ticked **and runnable**, for looking a row's plan up. */
  pool: Plan[];
  /**
   * What this session would try, in order, **as the server computed it**.
   *
   * `accounts::ranked_chain`, which is the same call the sweep picks its
   * target from. Nothing here sorts it, renumbers it or decides which row is
   * next: a client that worked any of that out for itself is how the menu
   * came to label one plan and the sweep take another.
   *
   * Null on a surface with no session to ask about — the new-workspace bar,
   * where no chain exists because no workspace does. There the list is not
   * drawn rather than invented.
   */
  chain: RankedPlan[] | null;
  mode: LimitMode;
  order: string[];
  /**
   * Every ticked plan, runnable or not.
   *
   * The order may hold a plan that is ticked and temporarily not runnable,
   * and that plan is still somebody's deliberate second choice — so it has to
   * survive a reorder even though no row is drawn for it. `pool` cannot
   * answer that, because being drawable is exactly what it filters on.
   */
  selection: string[];
  stopped?: boolean;
  open: boolean;
  now: number;
  onToggle: () => void;
  onMode: (mode: LimitMode) => void;
  onOrder: (order: string[]) => void;
}) {
  /* The plan in use is **not** in this list — the card's own heading is that
     plan, three lines up. The server leaves it out of the chain for the same
     reason, so there is nothing to filter here. */
  const rows = chain ?? [];
  const plan = (row: RankedPlan) => pool.find((a) => a.id === row.accountId);
  /* Targets and exclusions are the server's split, read off `excluded`.
     Numbered rows and rows below the rule, in the order they arrived. */
  const targets = chainTargets(rows);
  const out = chainExcluded(rows);
  const shown = targets.slice(0, 3);
  const more = targets.length - shown.length;

  const move = (id: string, to: "up" | "down") => {
    /* The move is applied to the chain as drawn, and `reorder` puts back what
       the drawing left out — the plan in use, and anything ticked but not
       runnable right now. Writing the rendered rows straight back is what
       walked the plan in use to the bottom one press at a time. */
    const next = reorder(rows.map((r) => r.accountId), id, to, order, selection);
    if (next) onOrder(next);
  };

  return (
    <>
      <div className="mline" />
      <button
        type="button"
        className="mi"
        onClick={onToggle}
        aria-expanded={open}
        data-testid="limit-summary"
        title={COPY.menu.onLimitTitle}
      >
        <span className="tx">
          <b>{COPY.menu.onLimit}</b>
          {!open && (
            <s>
              {/* The only one of the four readings with a mark on it. */}
              {stopped && <span className="st mr-1.5 align-[1px]" data-s="warn" />}
              {stopped ? COPY.mode.stopped : modeSaid(mode)}
            </s>
          )}
        </span>
        <span className="ic" style={{ transform: open ? "rotate(90deg)" : undefined }}>
          <ChevronRight className="h-3.5 w-3.5" strokeWidth={2} />
        </span>
      </button>

      {open && (
        <>
          <div className="flex items-center gap-2.5 px-2.5 pt-1 pb-1.5">
            <Segmented
              testId="limit-order"
              label={COPY.menu.orderLabel}
              value={mode}
              onChange={onMode}
              options={[
                ["smart", COPY.mode.smart, COPY.menu.smartHint],
                ["manual", COPY.mode.manual, COPY.menu.manualHint],
                ["ask", COPY.mode.ask, COPY.menu.askHint],
              ] as const}
            />
          </div>

          {/* Ask me orders nothing in advance, so the list loses its numbers
              and says what it is instead. */}
          {mode === "ask" && <div className="gsub pt-0">{COPY.menu.askList}</div>}

          {shown.length > 0 && (
            <div className="px-[3px]" data-testid="limit-order-list">
              {shown.map((row, i) => {
                const a = plan(row);
                if (!a) return null;
                return (
                  <PlanRow
                    key={row.accountId}
                    account={a}
                    now={now}
                    /* The server's own number, which counts from nought.
                       Ask me orders nothing in advance, so it has none. */
                    position={mode === "ask" ? undefined : (row.position ?? 0) + 1}
                    dimmed={mode === "ask"}
                    move={mode === "manual"}
                    first={i === 0}
                    last={i === shown.length - 1}
                    /* **`next`, never "the first row".** A plan already tried
                       this episode keeps its place and is skipped as the
                       target, so the two are not the same row. */
                    next={row.next && mode !== "ask"}
                    onMove={(to) => move(row.accountId, to)}
                  />
                );
              })}
              {more > 0 && (
                <div className="gsub pt-0.5" data-testid="limit-order-more">
                  {COPY.menu.more(more)}
                </div>
              )}
            </div>
          )}

          <ExcludedGroup
            plans={out.map(plan).filter((a): a is Plan => !!a)}
            now={now}
            numbered={mode !== "ask"}
          />
        </>
      )}
    </>
  );
}

/**
 * The account pane, which replaces the card rather than opening a second one.
 *
 * Same split as the ordered list, and the rows below the rule stay clickable:
 * the pane says what Smart *would* do, and picking one of these is a thing a
 * person may do and Smart may not.
 */
export function AccountPane({
  pool,
  chain,
  currentId,
  now,
  onBack,
  onPick,
  onChoosePlans,
}: {
  pool: Plan[];
  /** The server's order. See `OnLimit` — nothing here sorts it either. */
  chain: RankedPlan[];
  currentId?: string;
  now: number;
  onBack: () => void;
  onPick: (account: Plan) => void;
  onChoosePlans?: () => void;
}) {
  /* The plan in use leads, because it is the one you are on and the pane is
     about leaving it. Everything else is the chain, in the chain's order —
     which is the same order the sweep would try them in, and not one worked
     out here. A plan in the pool that the chain does not mention is still
     offered: a person may pick what the switcher may not. */
  const current = pool.filter((a) => a.id === currentId);
  const ranked = chain.map((r) => pool.find((a) => a.id === r.accountId)).filter((a): a is Plan => !!a);
  const rest = pool.filter((a) => a.id !== currentId && !ranked.includes(a));
  const list = canTarget([...current, ...ranked, ...rest]);
  const out = cannotTarget([...ranked, ...rest]);
  const row = (a: Plan) => (
    <PlanRow
      key={a.id}
      account={a}
      now={now}
      testPrefix="account-row"
      inUse={a.id === currentId}
      tick={a.id === currentId}
      tag={a.isDefault ? COPY.menu.isDefault : undefined}
      onPick={() => onPick(a)}
    />
  );

  return (
    <div data-testid="account-menu">
      <button type="button" className="mi gap-1.5" onClick={onBack}>
        <span className="ic">
          <ChevronLeft className="h-3.5 w-3.5" strokeWidth={2} />
        </span>
        <span className="tx text-ui text-dim">{COPY.accounts.back}</span>
      </button>
      <div className="px-[3px]">{list.map(row)}</div>
      <ExcludedGroup plans={out} now={now} testPrefix="account-row" onPick={onPick} />
      <div className="mline" />
      <div className="px-2.5 pb-1.5 text-meta text-mute" data-testid="account-outside-note">
        {COPY.accounts.outsideNote}
      </div>
      {onChoosePlans && (
        <button type="button" className="mi" onClick={onChoosePlans}>
          <span className="tx">
            <b>{COPY.menu.choosePlans}</b>
          </span>
          <span className="ic">
            <ChevronRight className="h-3.5 w-3.5" strokeWidth={2} />
          </span>
        </button>
      )}
    </div>
  );
}
