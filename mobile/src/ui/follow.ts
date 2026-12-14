/**
 * The way back to the end of a transcript, and when it is worth offering.
 *
 * The desk's `ui/follow.ts`, narrowed to the part the phone needs and spoken
 * in the three numbers a `ScrollView` reports rather than the three a DOM
 * element carries. `Chat.tsx` has had this pill all along; this screen had the
 * scroller, the threshold and the stick-to-the-end rule and no way back, so
 * reading up a long conversation meant flicking down by hand to get out of it.
 *
 * ## What this is not
 *
 * **The desk's `follows()` is not ported.** Over there, following the end is
 * *intent* — cleared by the gesture itself and taken up again only on arriving
 * at the true last line — because a proximity band is a magnet you cannot
 * outrun. This phone still decides by proximity, inside {@link STICK}, and
 * that is deliberately left as it was: a band pulls somebody *to* the end, so
 * it is not what stranded anybody at the top, and replacing it means porting
 * the gesture model and rewriting this screen's scroll handling. That is a
 * different change from this one. The band is named here rather than written
 * into the screen so the next person can see both numbers at once, and so the
 * one relationship between them that could actually break has a test.
 *
 * Pure on purpose, like the desk's: all of it is a function of three numbers,
 * so the rule is checkable without a renderer and the screen holds only the
 * wiring. The names differ from the desk's two — `atEnd` and `back` — only
 * because the one file that calls these already has an `atEnd` of its own and
 * calls `router.back()` four lines away.
 */

/**
 * The three numbers a scroll event carries, and the only three this needs.
 *
 * Named off `NativeScrollEvent` rather than borrowed from it, so nothing here
 * imports React Native and the test runs in node. Not to be confused with
 * `ui/edges.ts`'s `Edges`, which is safe-area insets and a different subject.
 */
export type Scroll = {
  /** `contentOffset.y` — how far down the transcript has been scrolled. */
  offset: number;
  /** `layoutMeasurement.height` — the pane the transcript is read through. */
  viewport: number;
  /** `contentSize.height` — the whole transcript, including what is off it. */
  content: number;
};

/**
 * How far the transcript runs on below the pane. 0 is the last line.
 *
 * Clamped at 0, which is what makes a transcript shorter than its pane answer
 * "nothing below the fold" rather than a negative number — the case where
 * neither the stick nor the pill should do anything at all.
 *
 * The viewport is a term in this and leaving it out is the plausible mistake:
 * `content − offset` is "how far down the content the top of the pane is",
 * which at a genuine arrival is a whole pane's worth and would read as being
 * 600 pt from an end you are already standing on.
 */
export const below = (s: Scroll) => Math.max(0, s.content - s.offset - s.viewport);

/**
 * Near enough to the end to be carried along by it — the band this screen has
 * always used, named rather than changed.
 *
 * Inside it, growth scrolls the pane to the new last line; outside it, you are
 * left where you are. See the note at the top of this file for why it is still
 * a band and what the desk replaced its own with.
 */
export const STICK = 80;

/** Whether growth should carry the pane along. */
export const reachedEnd = (s: Scroll) => below(s) <= STICK;

/**
 * How far up before the way back is worth offering.
 *
 * The desk's number, and it survives the trip because the panes are nearly the
 * same size: a window gives the transcript ~700 pt and a 390×844 phone gives
 * it ~590 once the status bar, the header, the changes strip, the composer and
 * the home indicator have had theirs. "About a third of the pane" lands in the
 * same place on both, and two constants a reader has to keep in step would buy
 * nothing measurable. Chosen against flicker rather than measured, which is
 * what the desk says about it too.
 *
 * **It has to clear {@link STICK}, with room.** That is the half of it a phone
 * adds, and it is the one thing here a change could actually break: a pill
 * offered from inside the stick band would be offering a trip the next line of
 * agent output makes for you, and it would flicker on and off as it did.
 * 240 against 80 leaves 160 pt in which you are detached and told nothing,
 * which is the quiet the desk's comment is asking for.
 */
export const BACK = 240;

/**
 * Whether the pill is worth drawing: detached, and far enough up that getting
 * back by hand is real work.
 *
 * `following` is this screen's `atEnd` — the stick rule's own answer, not a
 * second reading of the distance. Both clauses earn their place:
 *
 * - **`!following`** keeps the pill off its own animation. Growth while
 *   somebody is at the end puts a thousand points below the fold for as long
 *   as the scroller takes to catch up, and a rule that looked only at the
 *   distance would flash a pill over every turn the agent wrote.
 * - **`> BACK`** keeps it off a short trip, which is the desk's whole argument
 *   for the constant.
 *
 * A transcript shorter than its pane draws nothing at all, which falls out of
 * {@link below} clamping rather than needing a clause of its own.
 */
export const wayBack = (following: boolean, s: Scroll) => !following && below(s) > BACK;
