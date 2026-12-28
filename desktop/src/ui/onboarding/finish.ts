/**
 * Finishing, which no longer spends anything.
 *
 * ## What this did, and why it does not
 *
 * It started the job somebody typed at step 2. That step is deleted: the
 * flow said *we will have an agent on it in a few minutes* and then handed
 * back a configured account, and the owner's words for the whole of it were
 * that *it is making you believe something will run in the end but when you
 * end the onboarding, nothing is starting on its own*. Nothing is, now, and
 * nothing claims to be — `ready`'s two lines both say the next move is
 * theirs.
 *
 * So `createSession` is gone from this module, from `Flow`, and from the
 * `ready` step's refusal line, which existed only to carry a session that
 * would not start.
 *
 * ## What is left is the one call that must still happen
 *
 * **`complete_setup`.** This is the fix for a defect the specification
 * traced: `Setup.tsx` is the only other thing in the product that calls it,
 * and a cloud customer reached that screen on the way back from Stripe —
 * *"{their own organisation} is set up"* over **Open Firetower**, the
 * self-hoster's finishing screen, shown to somebody who had just paid for a
 * subscription. Once this has run, `useGate().setup` is false and `Gate`
 * never draws it for a cloud customer again. `Setup.tsx` is not edited and
 * keeps working for self-hosters, for whom it is the right screen and the
 * only one.
 *
 * ## Why it is still a module rather than a line in `Flow`
 *
 * It was `Flow`'s `open()`, and the tests about it were reads of
 * `Flow.tsx`'s **source text** — because there is no DOM in this suite and
 * this is a network call. A mutation proved what that is worth: making
 * **Open it** a complete no-op left the suite unchanged, since a
 * commented-out line still contains `completeSetup.mutateAsync()`. One
 * call is still one call that can be deleted silently, so it is still
 * passed in and still executed by a test rather than described to one.
 */

export async function finish({
  completeSetup,
}: {
  completeSetup: () => Promise<unknown>;
}): Promise<void> {
  try {
    await completeSetup();
  } catch {
    /* The server refuses this without an organisation, and there is one by
       now. A refusal here is not worth a screen: the worst of it is `Setup`
       drawing once more, which `Gate` handles. */
  }
}
