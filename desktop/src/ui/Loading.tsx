/**
 * What is drawn while the gate is still asking.
 *
 * ## The defect, which is a default rather than a branch
 *
 * Every branch in `Gate` was guarded by `ready &&` and the function's last
 * line was `return <>{children}</>`. So while `ready` was false — while the
 * gate was still *asking* — the answer was the product. On a signed-in load
 * that is `/auth/me` and then `/setup`, two sequential round trips, and what
 * a person saw was the application painting and then being taken away again.
 * The owner reported the yank, not the wait.
 *
 * It is the same mistake the rest of that file is about, one level up: *the
 * gate has not answered* and *the gate answered, let them through* were one
 * value, and the value was the answer to the second question. `Gate` now
 * returns this before anything else, so the unanswered state has a screen of
 * its own and nothing of the product is revealed before the decision.
 *
 * ## A state, not a sentence
 *
 * No copy. Nothing explaining what is loading or what will happen next — a
 * waiting state that narrates itself is a product talking about its own
 * plumbing to somebody who asked for none of it. The tower and its turning
 * light are the whole of it.
 *
 * `role="status"` with a name is the exception, and it is not visible text:
 * a screen reader on a page that has gone silent needs to be told that
 * something is happening, and there is nothing else here to tell it.
 *
 * ## And the same surface before JavaScript runs
 *
 * `desktop/index.html` paints this, in plain markup, inside `#root`. Without
 * it the fix trades an app flash for an empty page, which is a different
 * ugly rather than a repair: the renderer is served by the control plane, so
 * the bundle that mounts this component is a network away and the first
 * painted frame is not. `createRoot` clears the container on its first
 * commit — driven, in `loading-surface.test.tsx` — so the hand-over is the
 * same picture replacing itself rather than two of them.
 *
 * ## Not the hold at `/bootstrap`, which still draws nothing
 *
 * `Gate` returns `null` for a deployment whose `/bootstrap` is pending or
 * failed while `ready` is already true. That stays: a self-hoster's goldens
 * record a blank there, it is the answer `onboarding/self-hosted-gate.test.tsx`
 * pins, and this change is about the default rather than about that hold.
 */
import { LoadingMark } from "~/ui/LoadingMark";

/** The one thing said out loud, and the only string on this surface. */
const WAITING = "Loading";

export function Loading() {
  return (
    <div className="load" role="status" aria-label={WAITING} data-testid="loading">
      <LoadingMark />
    </div>
  );
}
