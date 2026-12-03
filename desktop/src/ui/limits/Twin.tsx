/**
 * The plan's meter: two windows, stacked, in a fixed order.
 *
 * Shortest window on top, always, and the binding one — the fullest, which is
 * the one the figure beside it answers for — is drawn a pixel taller. Position
 * is the window and height is the answer, so the chip spends no word on *which
 * window*, which is what freed the qualifier slot for the policy.
 *
 * A meter whose rows reorder is a meter nobody can learn, so the order is
 * fixed rather than ranked.
 */
import { binding, byWindow, isStale, tone, type Plan } from "./rules";

export function Twin({ account, now }: { account: Plan; now: number }) {
  const bind = binding(account);
  /* No reading has ever arrived, so there is nothing to draw. The outline is
     the promise that one is coming, which is the whole difference between
     this and a plan on an engine that can never report. */
  if (!bind) {
    return (
      <span className="twin" data-none="true" data-testid="composer-plan-meter">
        <i />
        <i />
      </span>
    );
  }
  return (
    <span className="twin" data-testid="composer-plan-meter">
      {byWindow(account)
        .slice(0, 2)
        .map((l, i) => (
          <i
            key={`${l.scope}-${i}`}
            data-bind={l === bind}
            data-tone={tone(l)}
            data-stale={isStale(l, now)}
          >
            {/* Filled with what is **left**, which is what every new surface
                shows. The Usage pane still says what is used: used where you
                are auditing, left where you are deciding. */}
            <b style={{ width: `${l.usedPercent == null ? 0 : Math.max(0, Math.min(100, 100 - l.usedPercent))}%` }} />
          </i>
        ))}
    </span>
  );
}
