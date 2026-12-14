/**
 * One window of one plan, drawn the way the desk draws it.
 *
 * Ported rather than redrawn: `tone()` and `windowSaid()` are `rules.ts`'s
 * unchanged, and so is the rule that a window reporting no percentage gets no
 * track at all — the empty space is the finding, not a gap to fill with a
 * word-shaped box.
 *
 * Every surface here says what is **left**, because it is asking whether you
 * can keep going. The Usage pane says what is used, because it is a record of
 * spend. Both carry the word, so neither is a bare percentage.
 */
import { Text, View } from "react-native";
import { COPY } from "./copy";
import { isStale, resets, tone, windowSaid, type Limit } from "./rules";
import { size } from "~/design/tokens.generated";
import { useTheme } from "~/design/theme";
import type { Palette } from "~/design/tokens.generated";

/** The shade a window's figure and fill wear, and whether we vouch for it. */
function figures(limit: Limit, now: number, color: Palette) {
  const stale = isStale(limit, now);
  const shade = stale ? color.mute : tone(limit) === "amber" ? color["amber-soft"] : color[tone(limit)];
  const left = limit.usedPercent == null ? null : Math.round(100 - limit.usedPercent);
  return { stale, shade, left };
}

/** The window's name, when it resets, and how much is left — on one line. */
function Line({ limit, now, shade, left }: { limit: Limit; now: number; shade: string; left: number | null }) {
  return (
    <View className="flex-row items-baseline gap-2">
      <Text className="font-sans text-meta text-dim">{windowSaid(limit.scope)}</Text>
      <Text numberOfLines={1} className="min-w-0 shrink font-sans text-meta text-mute">
        {resets(limit.resetsAt, now) ?? COPY.menu.noResetTime}
      </Text>
      <View className="flex-1" />
      <Text
        className="font-sans text-meta"
        style={{ color: shade, fontVariant: ["tabular-nums"] }}
      >
        {left == null ? COPY.menu.noPercentage : COPY.plan.left(left)}
      </Text>
    </View>
  );
}

/** The binding window: the subject, and the one that keeps its bar. */
export function Gauge({ limit, now }: { limit: Limit; now: number }) {
  const { color } = useTheme();
  const { stale, shade, left } = figures(limit, now, color);
  return (
    <View className="mt-3">
      <Line limit={limit} now={now} shade={shade} left={left} />
      {left != null ? (
        <View className="mt-1.5 h-[3px] overflow-hidden rounded-full" style={{ backgroundColor: color.overlay }}>
          {/* A reading older than its own window loses its fill and its
              colour and keeps its number: the outline stays at the width the
              reading claimed, and we stop vouching for it. */}
          <View
            style={{
              height: "100%",
              width: `${left}%`,
              borderRadius: 999,
              ...(stale ? { borderWidth: 1, borderColor: color.mute } : { backgroundColor: shade }),
            }}
          />
        </View>
      ) : null}
    </View>
  );
}

/**
 * A window that is not the binding one: the same facts on one line, without a
 * track.
 *
 * The binding window is the subject and keeps its bar; a second full gauge
 * under it spent 12 points saying "and this one is fine".
 */
export function GaugeLine({ limit, now }: { limit: Limit; now: number }) {
  const { color } = useTheme();
  const { shade, left } = figures(limit, now, color);
  return (
    <View className="mt-3">
      <Line limit={limit} now={now} shade={shade} left={left} />
    </View>
  );
}

/**
 * The context window's own gauge, which is one window and not a plan's two.
 *
 * `size.meta` is read rather than written because `check-style` rejects a
 * literal `fontSize:` in a `.tsx` — the file tree and the diff carried their
 * own sizes for months and a phone-wide type scale went up around them.
 */
export function ContextGauge({ used, window, pct, shade }: { used: string; window: string; pct: number; shade: string }) {
  const { color } = useTheme();
  return (
    <View className="mt-1">
      <View className="flex-row items-baseline gap-2">
        <Text className="font-sans text-meta text-dim">{COPY.context.tokens(used, window)}</Text>
        <View className="flex-1" />
        <Text className="font-sans" style={{ color: shade, fontSize: size.meta, fontVariant: ["tabular-nums"] }}>
          {COPY.context.full(pct)}
        </Text>
      </View>
      <View className="mt-1.5 h-[3px] overflow-hidden rounded-full" style={{ backgroundColor: color.overlay }}>
        <View style={{ height: "100%", width: `${pct}%`, borderRadius: 999, backgroundColor: shade }} />
      </View>
    </View>
  );
}
