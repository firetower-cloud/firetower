/**
 * The context window: five upright segments and a percentage, opening to the
 * token counts.
 *
 * Nobody knew the bare `63%` on the desk's old bar was the context window,
 * because nothing said so. Three things changed and all three hold here: the
 * shape is used nowhere else in the product, the figure beside it on the plan
 * control is explicitly worded (`37% left`) so the two can no longer read as
 * a pair of anonymous numbers, and this one opens.
 *
 * **Upright segments beside the plan's lying-down bars, on purpose.** One
 * fills inside a conversation and resets when it ends; the other drains over
 * hours or a week and is shared with everything else running on that plan.
 * Drawing them alike made them siblings, which is exactly what they are not.
 *
 * **The strip is in the composer's bar; the sheet it opens is not.** A
 * `Modal` rendered inside that bar's horizontal `ScrollView` is clipped by
 * it: this one opened to its heading with the counts — the whole reason to
 * open it — missing. So the two halves are exported separately and the
 * composer mounts the sheet at its own root, which is what `SkillSheet` and
 * `AttachMenu` beside it have always done. `PlanControl`'s head has the rest.
 *
 * `contextFigure` in `rules.ts` decides whether there is anything to draw and
 * what the percentage is — not this file, because this client has no renderer
 * in its suite and arithmetic nothing can assert is arithmetic nothing is
 * watching.
 */
import { Pressable, Text, View } from "react-native";
import * as Haptics from "expo-haptics";
import type { Usage } from "~/api/generated/model";
import { Sheet } from "~/ui/Sheet";
import { ContextGauge } from "./Gauge";
import { COPY } from "./copy";
import { contextFigure, contextTone, count, ticks } from "./rules";
import { size } from "~/design/tokens.generated";
import { useTheme } from "~/design/theme";

export function ContextChip({
  usage,
  onOpen,
}: {
  usage: Usage | undefined | null;
  onOpen: () => void;
}) {
  const { color } = useTheme();
  const figure = contextFigure(usage);

  /* No turn has finished, or the agent reports no window. A strip drawn here
     would state a fact about something nobody has measured. */
  if (!figure) return null;

  const { used, window, pct } = figure;
  const t = contextTone(pct);
  /* The same two numbers `tone()` uses — 75 and 90 — so "getting tight"
     reads the same wherever it is said. Amber is not a new hue here; it
     exists precisely to say *still working, but not for much longer*. */
  const lit = t === "brick" ? color.brick : t === "amber" ? color["amber-soft"] : color.dim;
  const word = t === "brick" ? color.brick : t === "amber" ? color.amber : color.mute;

  return (
    <Pressable
      testID="composer-context"
      accessibilityLabel={COPY.context.tip(pct, count(used), count(window))}
      onPress={() => {
        Haptics.selectionAsync();
        onOpen();
      }}
      className="flex-row items-center gap-[7px] px-2 py-2"
      hitSlop={4}
    >
      <View testID="composer-context-ticks" className="flex-row items-end gap-[3px]">
        {ticks(pct).map((on, i) => (
          <View
            key={i}
            style={{
              width: 3,
              height: 12,
              borderRadius: 1,
              /* An empty segment is drawn at the hairline, not at the
                 overlay: on the composer's own surface that token reads as
                 one grey smudge rather than as five things, four of which
                 are empty. A part-filled one is the lit colour at 48%. */
              backgroundColor: on ? lit : color.line,
              opacity: on === "part" ? 0.48 : 1,
            }}
          />
        ))}
      </View>
      {/* The colour carries the state; the word is in the sheet. */}
      <Text
        testID="composer-context-figure"
        className="font-medium"
        style={{ color: word, fontSize: size.ui, fontVariant: ["tabular-nums"] }}
      >
        {COPY.context.figure(pct)}
      </Text>
    </Pressable>
  );
}

/**
 * What the strip opens: the tokens and the figure, and nothing else.
 *
 * The first draft also explained what the count includes and what happens
 * when the window fills. Both were cut: the counts are the reason to open it.
 *
 * Mounted by the composer at its own root rather than by the chip, for the
 * reason at the head of this file.
 */
export function ContextSheet({
  usage,
  onClose,
}: {
  usage: Usage | undefined | null;
  onClose: () => void;
}) {
  const { color } = useTheme();
  const figure = contextFigure(usage);
  if (!figure) return null;

  const { used, window, pct } = figure;
  const t = contextTone(pct);
  const word = t === "brick" ? color.brick : t === "amber" ? color.amber : color.mute;
  /* **The sheet's gauge is not the strip's word.** The strip goes quiet at
     `mute` when there is nothing to say about the fullness; the gauge inside
     is the subject of the sheet and sits at `dim`. Both are the desk's. */
  const gauge = t === "none" ? color.dim : word;

  return (
    <Sheet open onClose={onClose}>
      <Text className="px-5 pb-2 pt-1 font-narrow text-micro uppercase tracking-[0.18em] text-mute">
        {COPY.context.title}
      </Text>
      <View testID="context-menu" className="px-5 pb-4">
        <ContextGauge used={count(used)} window={count(window)} pct={pct} shade={gauge} />
      </View>
    </Sheet>
  );
}
