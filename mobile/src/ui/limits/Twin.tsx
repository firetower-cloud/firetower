/**
 * The plan's meter: two windows, stacked, in a fixed order.
 *
 * Shortest window on top, always, and the binding one — the fullest, which is
 * the one the figure beside it answers for — is drawn a point taller.
 * Position is the window and height is the answer, so the chip spends no word
 * on *which window*, which is what frees its one qualifier for the policy.
 *
 * A meter whose rows reorder is a meter nobody can learn, so the order is
 * fixed rather than ranked.
 *
 * **Deliberately not the context strip's shape.** Context is one window that
 * fills and resets with the conversation; a plan is two windows draining on
 * the provider's clock. Two lying-down bars and five upright segments cannot
 * be read as the same object, which is the whole requirement.
 */
import { View } from "react-native";
import { binding, byWindow, isStale, tone, type Plan } from "./rules";
import { useTheme } from "~/design/theme";

/** 26 on the desk; a point wider here, for the same reason every control is. */
const WIDE = 28;

export function Twin({ account, now }: { account: Plan; now: number }) {
  const { color, scheme } = useTheme();
  const bind = binding(account);
  /* The empty track is the hairline in light and the overlay in dark, which
     is the desk's own split: on a floating surface the overlay is the one
     that can be seen, and on paper the hairline is. */
  const track = scheme === "light" ? color.line : color.overlay;

  /* No reading has ever arrived, so there is nothing to draw. The outline is
     the promise that one is coming, which is the whole difference between
     this and a plan on an engine that can never report. */
  if (!bind) {
    return (
      <View style={{ width: WIDE, gap: 3 }}>
        <View style={{ height: 3, borderRadius: 2, borderWidth: 1, borderColor: color.line }} />
        <View style={{ height: 3, borderRadius: 2, borderWidth: 1, borderColor: color.line }} />
      </View>
    );
  }

  return (
    <View style={{ width: WIDE, gap: 3 }}>
      {byWindow(account)
        .slice(0, 2)
        .map((l, i) => {
          const stale = isStale(l, now);
          const shade = tone(l) === "amber" ? color["amber-soft"] : color[tone(l)];
          /* Filled with what is **left**, which is what every new surface
             shows. The Usage pane still says what is used: used where you are
             auditing, left where you are deciding. */
          const left = l.usedPercent == null ? 0 : Math.max(0, Math.min(100, 100 - l.usedPercent));
          return (
            <View
              key={`${l.scope}-${i}`}
              style={{ height: l === bind ? 4 : 3, borderRadius: 2, backgroundColor: track }}
            >
              <View
                style={{
                  height: "100%",
                  width: `${left}%`,
                  borderRadius: 2,
                  /* A reading older than its own window loses its fill and
                     keeps its width: the outline stays where the reading
                     claimed, and we stop vouching for the colour. */
                  ...(stale
                    ? { borderWidth: 1, borderColor: color.mute }
                    : { backgroundColor: shade }),
                }}
              />
            </View>
          );
        })}
    </View>
  );
}
