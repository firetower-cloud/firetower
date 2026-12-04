/**
 * One window of one plan, drawn the way the Usage pane draws it.
 *
 * Lifted whole rather than redrawn: `.gauge`'s markup is that pane's, `tone()`
 * and `windowSaid()` are `usage-rules.ts`'s unchanged, and so is the rule that
 * a window reporting no percentage gets no track at all — the empty space is
 * the finding, not a gap to fill with a word-shaped box.
 *
 * The one difference is the figure. The Usage pane says what is **used**,
 * because it is a record of spend; every surface here says what is **left**,
 * because it is asking whether you can keep going. Both carry the word, so
 * neither is a bare percentage.
 */
import { isStale, resets, tone, windowSaid, type Limit, type Plan } from "./rules";
import { COPY } from "./copy";

function figures(account: Plan, limit: Limit, now: number) {
  const stale = isStale(limit, now);
  const shade = stale ? "mute" : tone(limit);
  const left = limit.usedPercent == null ? null : Math.round(100 - limit.usedPercent);
  return { stale, shade, left, colour: `var(--color-${shade})` };
}

/** The binding window: the subject, and the one that keeps its bar. */
export function Gauge({
  account,
  limit,
  binding,
  now,
}: {
  account: Plan;
  limit: Limit;
  binding?: boolean;
  now: number;
}) {
  const { stale, left, colour } = figures(account, limit, now);
  return (
    <div className="gauge" data-bind={!!binding} data-testid={`plan-window-${limit.scope}`}>
      <div className="ln">
        <span className="w">{windowSaid(limit.scope)}</span>
        <span className="when">{resets(limit.resetsAt, now) ?? COPY.menu.noResetTime}</span>
        <span className="sp" />
        <span className="pc" style={{ color: colour }}>
          {left == null ? COPY.menu.noPercentage : COPY.plan.left(left)}
        </span>
      </div>
      {left != null && (
        <div className="track" style={{ background: `color-mix(in srgb, ${colour} 20%, var(--color-overlay))` }}>
          {/* A reading older than its own window loses its fill and its
              colour and keeps its number: the outline stays at the width the
              reading claimed, and we stop vouching for it. */}
          <i
            style={{
              width: `${left}%`,
              background: stale ? "transparent" : colour,
              boxShadow: stale ? "inset 0 0 0 1px var(--color-mute)" : "none",
            }}
          />
        </div>
      )}
    </div>
  );
}

/**
 * A window that is not the binding one: the same facts on one line, without a
 * track.
 *
 * The binding window is the subject and keeps its bar; a second full gauge
 * under it spent 12px saying "and this one is fine".
 */
export function GaugeLine({ account, limit, now }: { account: Plan; limit: Limit; now: number }) {
  const { left, colour } = figures(account, limit, now);
  return (
    <div className="gauge mt-2" data-testid={`plan-window-${limit.scope}`}>
      <div className="ln">
        <span className="w">{windowSaid(limit.scope)}</span>
        <span className="when">{resets(limit.resetsAt, now) ?? COPY.menu.noResetTime}</span>
        <span className="sp" />
        <span className="pc" style={{ color: colour }}>
          {left == null ? COPY.menu.noPercentage : COPY.plan.left(left)}
        </span>
      </div>
    </div>
  );
}
