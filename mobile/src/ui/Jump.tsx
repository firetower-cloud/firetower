/**
 * The way back, while somebody is reading up a transcript.
 *
 * The desk's pill in `Chat.tsx`, at phone size. When it is drawn is
 * `ui/follow.ts`; this is only what it looks like and what it says.
 *
 * **A dot, not a count.** The desk's comment argues this at length and the
 * argument is about the transcript rather than about the window, so it carries
 * over whole: this conversation's unit is not a message. The agent writes one
 * long turn with its tool calls hanging off a hairline, so "4 new" would read
 * 0 while a thousand words arrived and then jump to 3 because three greps
 * landed. What somebody who has scrolled up wants to know is narrower —
 * whether anything is still happening down there, and whether it has stopped
 * to ask them something. Both already have a mark in this app, so the pill
 * carries that same mark and its label never changes.
 *
 * **The beat goes in the accessibility label, because a phone has no hover.**
 * On the desk that mark is backed by a `title=`, which is the one place a
 * window can put a sentence nobody has to read. There is no such place here,
 * and the dot is a coloured `View` that VoiceOver has nothing to say about —
 * so a screen reader would get the one thing the pill carries beyond its own
 * name and get it as silence. The label is the only slot read before the
 * person decides whether to tap, which makes it the phone's equivalent: the
 * button's name first, then the fact the dot is drawing. Not a hint, which
 * VoiceOver reads last and can be switched off entirely, and which is for what
 * activating something does rather than for what is true right now.
 */
import { Pressable, Text } from "react-native";
import { ArrowDown } from "lucide-react-native";
import type { SessionStatus } from "~/api/generated/model";
import { Signal } from "~/ui/Signal";
import { useTheme } from "~/design/theme";

/**
 * What VoiceOver is told, which is the pill's own words plus whatever the dot
 * is saying beside them.
 *
 * **The two beat sentences are the desk's own `title=` strings, trimmed — not
 * written again here.** `Chat.tsx` says *The agent is waiting on you below. Go
 * to it* and *The agent is still writing below. Go to the end*, and two things
 * come off each of them:
 *
 * - **`below`**, because the button is already called *Jump to latest*. On the
 *   desk the title is the only text on a control that carries an icon and a
 *   label it does not repeat; here the label is read first, so *below* is the
 *   second time in one breath that the thing is said to be down there.
 * - **the `Go to…` clause**, because VoiceOver appends the `button` trait and
 *   a name that also states the action reads as a stutter — *Jump to latest,
 *   go to the end, button*. A label names the thing; the trait says it can be
 *   pressed.
 *
 * What survives is the half the dot is drawing and a screen reader cannot see,
 * which is the whole reason this slot is being used at all.
 *
 * Idle says nothing extra on purpose: the dot is absent, so there is nothing
 * to translate, and a sentence explaining that the button goes where the
 * button says it goes is the kind of padding a screen reader has to sit
 * through every time.
 */
function label(beat: SessionStatus | null): string {
  if (beat === "NeedsYou") return "Jump to latest. The agent is waiting on you.";
  if (beat === "Working") return "Jump to latest. The agent is still writing.";
  return "Jump to latest";
}

export function Jump({ beat, onPress }: { beat: SessionStatus | null; onPress: () => void }) {
  const { color } = useTheme();
  return (
    <Pressable
      testID="jump-to-latest"
      onPress={onPress}
      accessibilityRole="button"
      accessibilityLabel={label(beat)}
      /* `h-tap` is the 44 pt floor `STYLE.md` puts under anything tappable,
         and this is the one control in the app that floats over a scrolling
         surface — a miss does not do nothing, it scrolls the transcript under
         the thumb that was reaching for the way out of it. */
      className="h-tap flex-row items-center gap-1.5 rounded-full border border-line bg-float pl-3 pr-4"
      style={{
        /* The float shadow, which is a light-theme device: below about 1% of
           luminance there is nothing under a surface to cast into, and what
           draws the boundary in dark is the `float` fill against the page and
           the hairline around it. Kept because over the agent's prose — which
           is the lightest thing on this screen in either theme — it registers.
           `shadowColor: "#000"` is idiomatic React Native and the one colour
           literal `check-style` leaves legal, because the shadow tokens are
           CSS strings a native shadow cannot read. */
        shadowColor: "#000",
        shadowOpacity: 0.22,
        shadowRadius: 14,
        shadowOffset: { width: 0, height: 6 },
        /* Android casts nothing from the four above. */
        elevation: 6,
      }}
    >
      {beat ? <Signal status={beat} size={6} /> : null}
      <ArrowDown color={color.dim} size={15} strokeWidth={1.75} />
      {/* `text-bone` where the desk rests at `text-text` and brightens on
          hover. There is no hover to brighten on, and this is read at arm's
          length over a page of prose it has to stay separable from. */}
      <Text className="font-sans text-ui text-bone">Jump to latest</Text>
    </Pressable>
  );
}
