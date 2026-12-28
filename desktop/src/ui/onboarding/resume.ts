/**
 * Where a browser opening this flow belongs, and what it opens knowing.
 *
 * No React and no I/O, for `steps.ts`'s and `answers.ts`'s reason: the
 * decision is a table, and a table is the only assertion that catches one
 * row of it being wrong. `Flow` calls this once, in a ref, before the first
 * render — see the resume there for why that cannot be an effect.
 *
 * ## The question, and the value that used to stand in for it
 *
 * *Where is this person in the flow* was answered by `heldReturn()`: the
 * return address **and** a held purchase in `sessionStorage`. Held, open on
 * `pay`; not held, open at the top.
 *
 * Those two conditions are not the same kind of fact. The address is
 * permanent — it survives a reload — and the blob is **single-use**:
 * `recordAndRent` clears it the moment the subscription is recorded, which
 * is deliberate and must stay, because a stale held purchase is how
 * somebody gets charged twice. So the first arrival spent the token, and a
 * reload of the same URL had the same address, no blob, and fell through to
 * step 1 — *Where should your agents run?* — for somebody whose
 * organisation existed and was paid for. Walking forward from there asks
 * Firetower Cloud for a second checkout and is refused: *This organisation
 * already has a subscription. Nothing was charged.* No way forward and no
 * way out, on the screen immediately after a payment.
 *
 * So the question is asked of what is true instead. A person on the return
 * address whose organisation is paid for is **past** `pay`, whether or not
 * a blob survived; that is a resumed flow, not a fresh start. The blob is
 * still what decides whether there is a payment to *record*, which is the
 * one question it can answer.
 *
 * ## Three states, and the order is the precedence
 *
 * `BuyOrganisation` opens on the same shape of decision and in the same
 * order, which is not a coincidence — this is that rule, for a flow that
 * has somewhere to be afterwards.
 */
import { NOTHING, type Answers } from "~/ui/onboarding/answers";
import { next, type Step } from "~/ui/onboarding/steps";
import type { Held } from "~/ui/purchase";

/** An organisation this account is already in. */
export type Organisation = { orgId: string; name: string };

/** The first render: which step, what it knows, and what is in flight behind it. */
export type Opening = {
  step: Step;
  /** The answers that render starts from, which are only ever things that are true. */
  answers: Answers;
  /**
   * Whether a payment is being recorded behind that first render.
   *
   * `pay`'s `finishing` state from render one rather than from the effect:
   * a screen that says *summary* for one render shows a live **Continue to
   * Stripe** over a payment already made.
   */
  recording: boolean;
};

export function openingAt({
  start,
  returned,
  held,
  paid,
}: {
  /** Where a flow with nothing behind it opens. `Flow`'s own default is `where`. */
  start: Step;
  /** Whether this browser is on the provider's return address. */
  returned: boolean;
  /** A purchase this browser left with and has not recorded yet. */
  held: Held | null;
  /**
   * The organisation this account is in, where there is nothing left to pay
   * on it. `null` for somebody in no organisation and for one that owes a
   * subscription.
   */
  paid: Organisation | null;
}): Opening {
  /* **1 · A purchase to finish, which beats everything.** They have been
     charged and the record has not been written; nothing may come between
     them and the call that writes it, and `pay` is the step that call
     belongs to — it is where they were when they left, where a refusal
     about it makes sense, and the only step where `payState` means
     anything. The held purchase is what they answered, carried across the
     provider, so it is also what this opens knowing. */
  if (held) {
    return {
      step: "pay",
      answers: {
        ...NOTHING,
        orgId: held.orgId,
        org: held.name,
        seats: held.seats,
        shape: held.shape ?? "",
        size: held.size ?? "",
        own: held.own ?? NOTHING.own,
      },
      recording: true,
    };
  }

  /* **2 · Back on the return address with the purchase already made.**
     Both halves are required and neither is the blob: the address says a
     payment happened here, and the organisation says it was recorded. One
     alone is not this person — the address without a paid organisation is
     somebody who typed it or abandoned at the provider, and a paid
     organisation without the address is not in this flow at all.

     **What they open knowing is the organisation**, because that is what
     is true: it exists, it is named, and this account is in it. Nothing
     else answered before `pay` survived, and nothing here invents it — the
     machine is named from the fleet a render later, and `where`'s row
     appears when it is. */
  if (returned && paid) {
    const answers = { ...NOTHING, orgId: paid.orgId, org: paid.name };
    /* **The step after `pay`, on the order the answers give.** `own` is
       not among the things that survived — it rode in the blob and the
       blob is spent — so this is the rented order, which is both the
       default everywhere else and the path a recorded subscription has
       actually taken. Somebody who chose a computer of their own lands on
       `agent` rather than `computer`; they are still past `pay`, still
       moving, and `Configuration → Machines` is where a computer is
       connected with every control that step leaves out. */
    return { step: next("pay", answers.own), answers, recording: false };
  }

  /* **3 · The top of the flow**, which is everybody else. */
  return { step: start, answers: NOTHING, recording: false };
}
