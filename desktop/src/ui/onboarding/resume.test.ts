/**
 * Where the flow opens, as a table over the facts that decide it.
 *
 * Three of them are below as all eight of their combinations — the return
 * address, the held purchase, and an organisation with nothing outstanding.
 * The two that arrived later are asserted in blocks of their own, because
 * each is about one person: `ownMachine` is which of the two step orders a
 * reload comes back onto, and `unpaid` is an organisation that exists and
 * owes a subscription.
 *
 * ## The defect, and why a table is what catches it
 *
 * The opening step was `heldReturn()` and nothing else: the provider's
 * return address **and** a held purchase in `sessionStorage`. The two were
 * read as one answer, and they are not the same kind of fact — the address
 * is permanent and the blob is single-use, cleared by `recordAndRent` the
 * moment the subscription is recorded.
 *
 * So the state below marked *the reload* was unreachable to think about: the
 * address was still true, the blob was spent, and the flow answered `where`
 * — step 1, *Where should your agents run?* — to somebody whose card had
 * just been charged. Walking forward from there asks Firetower Cloud for a
 * second checkout and is refused with *This organisation already has a
 * subscription. Nothing was charged.* No way forward and no way out.
 *
 * Every combination is asserted rather than the two that used to be
 * distinguishable, because the bug was a state nobody had a name for.
 * `shoot-onboarding.mjs` section 7 drives the same thing through a real
 * purchase and a real reload; this is the decision on its own.
 */
import { describe, expect, it } from "vitest";
import { openingAt, type Organisation } from "~/ui/onboarding/resume";
import { NOTHING } from "~/ui/onboarding/answers";
import type { Held } from "~/ui/purchase";

const HELD: Held = {
  orgId: "o_acme",
  name: "Kevin's Firetower",
  seats: 3,
  shape: "small-2x8",
  size: "Small",
  own: false,
};
const PAID: Organisation = { orgId: "o_acme", name: "Kevin's Firetower" };
/** The same organisation with the subscription still owed on it. */
const UNPAID: Organisation = { orgId: "o_acme", name: "Kevin's Firetower" };

const open = (
  returned: boolean,
  held: Held | null,
  paid: Organisation | null,
  ownMachine = false,
  unpaid: Organisation | null = null,
) => openingAt({ start: "where", returned, held, paid, unpaid, ownMachine });

describe("where the flow opens", () => {
  /**
   * **All eight, named.** Three booleans' worth of state, and the one that
   * shipped wrong is a single row of it.
   */
  it("answers every combination of the three facts", () => {
    const rows = [false, true].flatMap((returned) =>
      [null, HELD].flatMap((held) =>
        [null, PAID].map((paid) => {
          const o = open(returned, held, paid);
          return [returned, !!held, !!paid, o.step, o.recording].join(" ");
        }),
      ),
    );
    expect(rows).toEqual([
      /* Not on the return address: the top of the flow, whatever else is
         lying around. A held blob without the address is somebody who
         abandoned at the provider; a paid organisation without it is not in
         this flow at all. */
      "false false false where false",
      "false false true where false",
      "false true false pay true",
      "false true true pay true",
      /* On the return address. */
      "true false false where false",
      /* **The reload.** The address is true, the blob is spent, the
         organisation is paid for — and this is the row that read `where`. */
      "true false true agent false",
      /* A purchase to finish beats everything, paid or not: they have been
         charged and the record has not been written. */
      "true true false pay true",
      "true true true pay true",
    ]);
  });

  /**
   * `held` arrives from `heldReturn()`, which already requires the address —
   * so the two rows above where it is held without being returned cannot
   * happen through `Flow`. They are asserted anyway: this function takes
   * them apart, and a caller that one day reads the blob on its own gets the
   * safe answer rather than an undefined one.
   */
  it("finishes a purchase it is handed even without the address", () => {
    expect(open(false, HELD, null).step).toBe("pay");
    expect(open(false, HELD, null).recording).toBe(true);
  });
});

describe("what the first render knows", () => {
  /**
   * **Everything the hand-off carried**, which is the whole point of
   * carrying it: the name on the field, the seats on the stepper, the
   * machine on the card, and which of the two orders the flow is on.
   */
  it("opens a resumed purchase on what was carried across the provider", () => {
    expect(open(true, HELD, null).answers).toEqual({
      ...NOTHING,
      orgId: "o_acme",
      org: "Kevin's Firetower",
      seats: 3,
      shape: "small-2x8",
      size: "Small",
      own: false,
    });
  });

  /**
   * **A blob from a build that did not have every key still opens a
   * screen.** `shape`, `size` and `own` are optional — `heldFrom` tolerates
   * them for a purchase already paid for — and absent must be the state each
   * one's absence meant, not `undefined` on a rendered field.
   */
  it("fills the keys an older hand-off did not carry", () => {
    const old = { orgId: "o_acme", name: "Acme", seats: 1 } as Held;
    expect(open(true, old, null).answers).toEqual({
      ...NOTHING,
      orgId: "o_acme",
      org: "Acme",
      seats: 1,
    });
  });

  /**
   * **A reload opens knowing the organisation and nothing else**, because
   * the organisation is the only thing that is still true. Nothing invents
   * seats, a machine or a path from a blob that is gone.
   */
  it("opens a reload on the organisation alone", () => {
    expect(open(true, null, PAID).answers).toEqual({
      ...NOTHING,
      orgId: "o_acme",
      org: "Kevin's Firetower",
    });
  });

  /** A first-time signup opens on nothing at all. */
  it("opens a fresh flow on nothing", () => {
    expect(open(false, null, null).answers).toEqual(NOTHING);
    expect(
      openingAt({
        start: "code",
        returned: false,
        held: null,
        paid: null,
        unpaid: null,
        ownMachine: false,
      }).step,
    ).toBe("code");
  });
});

describe("the reload is past pay", () => {
  /**
   * **Stated as a position rather than as a step name.**
   *
   * The claim is *after the step that takes the money*, and `agent`
   * happening to be the name is an accident of the cloud order. A flow that
   * opened on some other screen behind the payment would pass a name check
   * and fail this.
   */
  it("opens after the step that already happened", () => {
    const ORDER = ["sign", "where", "pay", "agent", "code", "ready"];
    expect(ORDER.indexOf(open(true, null, PAID).step)).toBeGreaterThan(ORDER.indexOf("pay"));
  });

  /**
   * **And nothing is recorded a second time.**
   *
   * The blob is gone because the subscription is already written. A resumed
   * flow that opened `recording` would put `pay` into `finishing` over a
   * payment nobody is making, and `Flow`'s effect would have a purchase to
   * finish that does not exist.
   */
  it("records nothing, because there is nothing left to record", () => {
    expect(open(true, null, PAID).recording).toBe(false);
  });

  /**
   * **The address is required, and this is the row that says so.**
   *
   * Without it, anybody in a paid organisation who reached this flow would
   * be placed after `pay` — including the memberless first-time signup the
   * moment step 1 writes their organisation, if `paid` were ever answered
   * for them. The address is what makes it a return.
   */
  it("does not move somebody who did not come back from the provider", () => {
    expect(open(false, null, PAID).step).toBe("where");
  });

  /**
   * **And an organisation that still owes a subscription is not moved
   * either**, which is `paid` being null for them rather than a second
   * condition here. That person has a payment to make and `pay` is where
   * they make it.
   */
  it("leaves an unpaid organisation at the top of the flow", () => {
    expect(open(true, null, null).step).toBe("where");
  });
});

/**
 * **Which of the two orders a reload comes back onto.**
 *
 * `own` decides whether `computer` sits between `pay` and `agent`, and it
 * rode across the provider in the held blob. The blob is spent by the time
 * anybody reloads — `recordAndRent` clears it, which must stay — so this
 * read `NOTHING.own`, which is `false`, and answered the rented order to
 * everybody. Somebody who chose a computer of their own and reloaded was put
 * on `agent`: past the step that connects the machine `agent` then waits for.
 *
 * It is a guess in both directions and only one of them was ever noticed. The
 * table below is both, from the same cold state, which is the shape that
 * catches a fix that simply flipped the default.
 */
describe("a reload lands on the order the flow is actually on", () => {
  it("comes back to the machine step when a computer of their own was chosen", () => {
    expect(open(true, null, PAID, true).step).toBe("computer");
  });

  it("comes back to the agent step when a Firetower machine was rented", () => {
    expect(open(true, null, PAID, false).step).toBe("agent");
  });

  /**
   * **And the answer is in what the first render knows, not only in the
   * step.** `own` is what `orderFor` reads, so a resume that moved the step
   * and left `own` false would draw *3 of 4* over a five-step flow, offer the
   * wrong Back, and send the step after `computer` back to `agent` twice.
   */
  it("opens knowing which order it is on, not just which step", () => {
    expect(open(true, null, PAID, true).answers).toEqual({
      ...NOTHING,
      orgId: "o_acme",
      org: "Kevin's Firetower",
      own: true,
    });
    expect(open(true, null, PAID, false).answers.own).toBe(false);
  });

  /**
   * **The held blob still wins while it exists**, and that is not a
   * duplication: it is what they answered a moment ago on this browser, and
   * the server's copy is written at the same hand-off. They agree, and when
   * they cannot — a blob written by a build before `own` existed — the
   * server's answer is what is left.
   */
  it("prefers the blob it is handed, and falls back to the server for an older one", () => {
    expect(open(true, { ...HELD, own: true }, PAID, false).answers.own).toBe(true);
    const old = { orgId: "o_acme", name: "Acme", seats: 1 } as Held;
    expect(open(true, old, PAID, true).answers.own).toBe(true);
  });

  /**
   * **A fresh flow is not moved by it.** Somebody at the top of the flow
   * answers the question on the screen; a stale answer from an organisation
   * they are already in must not pre-empt it.
   */
  it("does not move somebody who has not been anywhere", () => {
    expect(open(false, null, null, true).step).toBe("where");
    expect(open(false, null, null, true).answers).toEqual(NOTHING);
  });
});

/**
 * **The organisation that exists and was never paid for.**
 *
 * The fifth fact, and the state `paid` could not describe: it is `null` for
 * somebody in no organisation *and* for somebody whose organisation owes a
 * subscription, which are two people with nothing in common. The second of
 * them was kept out of this flow entirely, because walking forward from the
 * top reached **Continue to Stripe**, which calls
 * `POST /organizations/for-me`, which answers *409 Conflict, you already
 * have an organisation*. No way forward and — until `pay` carried a delete —
 * no way out.
 *
 * What it buys is the **answers** and never the step: step 1 is behind them
 * and the payment is in front.
 */
describe("an organisation that exists and was never paid for", () => {
  /**
   * **The organisation is what the first render knows.**
   *
   * `orgId` is the whole fix: `Flow`'s `buy()` reads `answers.orgId ||
   * createOrg(…)`, so a seeded id is the call being skipped rather than
   * made and refused. `org` is the name on the field beside it, which is the
   * same organisation the rail is already drawing.
   */
  it("opens knowing the organisation it is finishing", () => {
    expect(open(false, null, null, false, UNPAID).answers).toEqual({
      ...NOTHING,
      orgId: "o_acme",
      org: "Kevin's Firetower",
    });
  });

  /**
   * **And nothing else.** Seats, the machine and the path were held in the
   * browser and the browser is gone; the server knows the organisation and
   * that is all this may say it knows. `own` in particular is **not** taken
   * from `ownMachine` here, unlike the reload above: `useGate` answers
   * `ready` for this person before `/setup` comes back, so the value this
   * table would read is `false`-until-it-is-not rather than an answer. They
   * are opening on the step that asks the question.
   */
  it("invents no machine, no path and no seats", () => {
    const a = open(false, null, null, true, UNPAID).answers;
    expect([a.own, a.shape, a.size, a.seats, a.hostId]).toEqual([false, "", "", 1, ""]);
  });

  /**
   * **The step does not move, and that is the half a fix could get wrong.**
   *
   * Being past step 1 is not being past `pay`: the machine was never bought
   * and the subscription was never taken, so both steps in front of them are
   * still owed. Placing them after `pay` — the shape the `paid` rule has —
   * would walk somebody past the payment this whole screen exists to take.
   */
  it("leaves them at the top of the flow, with the payment still ahead", () => {
    expect(open(false, null, null, false, UNPAID).step).toBe("where");
    expect(open(true, null, null, false, UNPAID).step).toBe("where");
    expect(open(false, null, null, false, UNPAID).recording).toBe(false);
  });

  /**
   * **A held purchase still beats it**, which is the precedence that cannot
   * move: they have been charged and the record is not written. An unpaid
   * administrator who walks to the provider and comes back is exactly this
   * pair of facts at once — `mustSubscribe` is still true until the
   * subscription is recorded — and the blob is what says there is money to
   * account for.
   */
  it("is beaten by a purchase that has not been recorded", () => {
    const o = open(true, HELD, null, false, UNPAID);
    expect([o.step, o.recording]).toEqual(["pay", true]);
    /* And the blob's own organisation is what it opens on, not this one. */
    expect(o.answers.orgId).toBe(HELD.orgId);
  });

  /**
   * **The control: without it, nothing is seeded.** A first-time signup
   * opens on nothing at all, which is the row that makes every assertion
   * above a reading rather than a constant — a build that seeded `orgId`
   * from somewhere else would satisfy them and fail this.
   */
  it("seeds nothing for somebody who has no organisation", () => {
    expect(open(false, null, null).answers).toEqual(NOTHING);
    expect(open(false, null, null).answers.orgId).toBe("");
  });
});
