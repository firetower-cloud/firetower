/**
 * The one menu: how much is left, and what happens when it is gone.
 *
 * Both halves of one subject, ordered by why anybody opens it — the windows
 * first, because people come here worried about running out, not to audit a
 * policy. It is the app's own `Pop` card with its `.mi` rows, at 400px rather
 * than the default.
 */
import { AlertTriangle } from "lucide-react";
import { Badge, Review } from "~/components/ui";
import { Gauge, GaugeLine } from "./Gauge";
import { COPY } from "./copy";
import {
  ageShort,
  ageText,
  binding,
  canReportLimits,
  checkedAt,
  others,
  staleAccount,
  staleWindow,
  windowShort,
  type Plan,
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
            {!stale && checked != null ? ` · checked ${ageShort(now - checked)}` : ""}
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

        {staleOne && checked != null && (
          <p className="mt-2.5 text-meta text-amber" data-testid="plan-observed">
            {COPY.menu.checkedStale(ageText(now - checked), windowShort(staleOne.scope).toLowerCase())}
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
