/**
 * The context window: five upright segments and a percentage, opening to the
 * token counts.
 *
 * Nobody knew the bare `63%` on the old bar was the context window, because
 * nothing said so. Three things changed: the shape is used nowhere else in
 * the product, the figure beside it on the plan control is explicitly worded
 * (`37% left`) so the two can no longer read as a pair of anonymous numbers,
 * and this one opens.
 *
 * Upright segments beside the plan's lying-down bars, on purpose. One fills
 * inside a conversation and resets when it ends; the other drains over hours
 * or a week and is shared with everything else running on that plan. The old
 * drawing made them siblings, which is exactly what they are not.
 */
import { useRef, useState } from "react";
import { Pop } from "~/ui/Pop";
import { count } from "~/ui/config/usage-rules";
import { contextTone, ticks } from "./rules";
import { COPY } from "./copy";

export function ContextStrip({
  used,
  window: windowSize,
  /** 2 and above drops the percentage, leaving the segments. See `compactLevel`. */
  compact = 0,
}: {
  used: number;
  window: number;
  compact?: number;
}) {
  const button = useRef<HTMLButtonElement>(null);
  const [open, setOpen] = useState(false);
  const pct = Math.max(0, Math.min(100, Math.round((used / windowSize) * 100)));
  const t = contextTone(pct);

  return (
    <>
      <button
        ref={button}
        type="button"
        onClick={() => setOpen((was) => !was)}
        aria-haspopup="menu"
        aria-expanded={open}
        className="ctxbar"
        data-tone={t}
        data-testid="composer-context"
        title={COPY.context.tip(pct, count(used), count(windowSize))}
      >
        <span className="ticks" data-testid="composer-context-ticks">
          {ticks(pct).map((on, i) => (
            <i key={i} data-on={on || undefined} />
          ))}
        </span>
        {/* The colour carries the state; the word is in the tooltip and the
            menu. At 520px and below the figure goes and the shape stays. */}
        {compact < 2 && (
          <span className="word" data-testid="composer-context-figure">
            {COPY.context.figure(pct)}
          </span>
        )}
      </button>

      {open && button.current && (
        <Pop anchor={button.current} onClose={() => setOpen(false)} width={320} align="left">
          <ContextMenu used={used} window={windowSize} />
        </Pop>
      )}
    </>
  );
}

/**
 * What the strip opens: the tokens and the figure, and nothing else.
 *
 * The first draft also explained what the count includes and what happens
 * when the window fills. Both were cut: the counts are the reason to open it.
 */
export function ContextMenu({ used, window: windowSize }: { used: number; window: number }) {
  const pct = Math.max(0, Math.min(100, Math.round((used / windowSize) * 100)));
  const t = contextTone(pct);
  const colour = t === "none" ? "var(--color-dim)" : `var(--color-${t})`;
  return (
    <div data-testid="context-menu">
      <div className="mhead">
        <b>{COPY.context.title}</b>
      </div>
      <div className="px-2.5 pb-2.5 pt-0.5">
        <div className="gauge">
          <div className="ln">
            <span className="w">{COPY.context.tokens(count(used), count(windowSize))}</span>
            <span className="sp" />
            <span className="pc" style={{ color: colour }}>
              {COPY.context.full(pct)}
            </span>
          </div>
          <div className="track" style={{ background: `color-mix(in srgb, ${colour} 20%, var(--color-overlay))` }}>
            <i style={{ width: `${pct}%`, background: colour }} />
          </div>
        </div>
      </div>
    </div>
  );
}
