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
 * **And a fourth fact, which arrived late and is the second half of this.**
 * Which of the two step orders the flow is on — `own` — rode across the
 * provider in the same single-use blob, so a reload had the same problem a
 * step further on: the address was true, the organisation was paid for, and
 * nothing left could say whether `computer` belonged between `pay` and
 * `agent`. It was assumed away as *the rented order, which is the default
 * everywhere else*, which sent everybody who had chosen a computer of their
 * own to the step after the one that connects it. The server records the
 * choice now; [`openingAt`]'s `ownMachine` is where it comes in.
 *
 * `BuyOrganisation` opens on the same shape of decision and in the same
 * order, which is not a coincidence — this is that rule, for a flow that
 * has somewhere to be afterwards.
 *
 * ## And a fifth fact: an organisation that exists and owes a subscription
 *
 * [`paid`] is `null` for two people who have nothing else in common — one
 * who is in no organisation, and one whose organisation exists and was
 * never paid for — so it could say *past `pay`* and could not say anything
 * about the second of them. That person was kept out of this flow
 * altogether and sent to `BuyOrganisation`, because walking them forward
 * from the top reached **Continue to Stripe**, which calls
 * `POST /organizations/for-me`, which answers *409 Conflict, you already
 * have an organisation* — step 1 wrote theirs before they abandoned.
 *
 * [`unpaid`] is that fact, named. It does not move the step: they have a
 * payment to make and `where` is still the question in front of it — the
 * machine was never bought, so the screen that chooses one is still owed.
 * What it changes is what the first render **knows**: `orgId` and `org`,
 * so `Flow`'s `buy()` finds an `answers.orgId` and skips the call that
 * would be refused. The organisation is not created a second time and
 * nothing in the flow asks for one.
 *
 * **It does not seed `own` the way [`paid`] does, and that is deliberate.**
 * `ownMachine` is the same server field for both, but `useGate().ready`
 * waits on `/setup` only for somebody it has not already decided about —
 * an unpaid administrator is `ready` the moment `/auth/me` answers, with
 * that read still in flight. So for this person `ownMachine` is `false`
 * until it is not, and `Flow` reads this table once, before the first
 * render. Seeding from it would be the rented order asserted on somebody
 * the server has not been asked about yet — the same guess the section
 * above exists to delete, one person over. They are opening on the step
 * that asks the question, so it is asked.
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
  unpaid,
  ownMachine,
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
  /**
   * The organisation this account is in where a subscription is still owed
   * on it, and this account can pay. `null` for everybody else, which
   * includes somebody in no organisation and somebody whose organisation
   * has nothing outstanding — [`paid`] is that one.
   *
   * **What it is spent on is the answers and never the step.** Step 1 of
   * the purchase already happened for this person, so the flow opens
   * knowing the organisation and skips the call that would make a second
   * one. The payment did not happen, so they open where the payment is
   * still ahead of them.
   */
  unpaid: Organisation | null;
  /**
   * **Whether this organisation's flow is on the own-machine path**, from
   * the server — `GET /api/v1/setup`'s `ownMachine`, which
   * `POST /api/v1/setup/machine` is meant to write at the hand-off to the
   * provider.
   *
   * The fourth fact, and the one that was missing. `own` decides how long the
   * flow is and which step follows `pay`; it rode in the blob, and the blob
   * is spent. So a reload had no way to ask and the answer was assumed. See
   * the section below.
   *
   * **And it is not written today, which is a separate defect and is
   * raised separately.** `POST /api/v1/setup/machine` is not on
   * `permitted_while_unpaid`, so the call answers 402 at exactly the moment
   * the flow makes it — on an organisation that has not paid yet, which is
   * every organisation at that point. `Flow`'s `buy` does not await it into
   * the purchase, deliberately, so nothing is lost but the answer. Until
   * that is fixed this reads `false` for everybody, which is the state the
   * absence has always meant and the behaviour that predates this field.
   */
  ownMachine: boolean;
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
        /* **The blob first, the server behind it.** The blob is what they
           answered a moment ago on this browser, and the two are written at
           the same hand-off, so they agree. Where they cannot — a blob from
           a build before `own` existed — the organisation's own answer is
           what is left, and `NOTHING.own` was a third thing that is neither.
           `heldFrom` drops a non-boolean to absent for exactly this. */
        own: held.own ?? ownMachine,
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
    /* **The step after `pay`, on the order the answers give — and `own` is
       now one of the answers.**

       It rode in the blob and the blob is spent, so nothing here could ask
       and this read `NOTHING.own`: `false`, the rented order, for everybody.
       Somebody who had chosen a computer of their own and reloaded was put on
       `agent` — past the step that connects the machine `agent` then sits
       waiting for. It was written up as *still past `pay`, still moving*,
       with `Configuration → Machines` as the way to finish by hand. That is a
       description of the defect rather than a reason for it: the step they
       were sent past is the one the flow exists to walk them through.

       The organisation is where that answer belongs:
       `POST /api/v1/setup/machine` is made at the hand-off to the provider,
       where the choice is final and where the browser is about to leave this
       origin, and `GET /api/v1/setup` carries it back. Nothing is guessed,
       and nothing else about the purchase is invented: the machine is still
       named from the fleet a render later, and `where`'s row still appears
       when it is.

       **The write does not land today.** That route is not on
       `permitted_while_unpaid`, so it is refused with a 402 on an
       organisation that has not paid — which is every organisation at the
       moment this flow calls it. So this reads `false` for everybody and
       the reload behaves as it did before the field existed. The reading
       half is right and is what is tested here; the writing half is a
       server-side defect raised on its own. */
    const answers = { ...NOTHING, orgId: paid.orgId, org: paid.name, own: ownMachine };
    return { step: next("pay", answers.own), answers, recording: false };
  }

  /* **3 · The top of the flow**, which is everybody else — knowing the
     organisation where one already exists.

     The step is `start` either way, and the two people it is for are a
     first-time signup and somebody whose organisation was never paid for.
     Nothing about the second is further on: they have a machine to choose
     and a subscription to buy, which are the two steps in front of them.
     What is behind them is the organisation, and seeding it here is what
     makes the walk forward reach the provider rather than a 409 — see the
     header's fifth fact. */
  return {
    step: start,
    answers: unpaid ? { ...NOTHING, orgId: unpaid.orgId, org: unpaid.name } : NOTHING,
    recording: false,
  };
}
