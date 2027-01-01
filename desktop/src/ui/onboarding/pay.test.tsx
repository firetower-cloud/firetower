/**
 * *Ready when you are* — the purchase as one card, as the owner drew it.
 *
 *     1 seat                                   $15/mo
 *     Linux x86 Small EU          $0.016/h     $11.68/mo
 *     Stop it any time. You pay for the hours it runs.
 *     ─────────────────────────────────────────────────
 *     Today                                       $15
 *
 * The screen is a re-skin; the sequence behind it is `purchase.ts`, which
 * `buy-organisation.test.tsx` already holds. So what is asserted here is the
 * card: which figures are on it, where each of them came from, and the three
 * things that are not on it any more.
 *
 * ## The arithmetic, and it has two sources
 *
 * `$15/mo` is the plan's, from `TEAM.centsPerSeat` in `PLAN_CURRENCY`.
 * `$11.68/mo` and `$0.016/h` are the catalogue's, published by the supplier.
 * **Neither is computed here**, and the monthly figure is never the hourly
 * one times 730 — `money.ts` says so on `HOURS_IN_A_MONTH`, and
 * `machines/fake.rs` prices a month below 730 of its own hours on purpose so
 * that a reader which assumed the relationship could not pass against it.
 *
 * So the fixture below quotes a machine whose hour does **not** multiply up
 * to its month, which is the only fixture that can tell *read* from
 * *derived*.
 */
import { describe, expect, it } from "vitest";
import { readFileSync } from "node:fs";
import { renderToStaticMarkup } from "react-dom/server";
import { Pay } from "~/ui/onboarding/steps/Pay";
import { MAX_SEATS } from "~/ui/BuyOrganisation";
import { HOURS_IN_A_MONTH } from "~/api/money";
import * as copy from "~/ui/onboarding/onboarding-copy";

/** A catalogue price in the currency the committed wire fixture uses. */
const usd = (cents: number) => ({ cents, currency: "USD" });
/** And an hourly rate, which counts millionths rather than cents. */
const perHourUsd = (micros: number) => ({ micros, currency: "USD" });

/**
 * **The two figures the owner's drawing has, and they *do* relate.**
 *
 * $0.016 × 730 = $11.68. This is what a cloud customer is quoted, where the
 * relationship is exact because what they pay has no monthly cap.
 */
const SMALL = { price: usd(1168), rate: perHourUsd(16_000) };

/**
 * **And a shape where they do not**, which is the supplier's own case:
 * `machines/fake.rs` sells a month more cheaply than 730 of its hours, and
 * `Shape::price_per_hour` documents the two as read independently. 2,600
 * micros an hour is $1.90 a month over 730; the catalogue says $16.
 *
 * A card that multiplied would print `$1.90/mo` here and `$11.68/mo` above,
 * so one fixture catches it and the other cannot.
 */
const CAPPED = { price: usd(1600), rate: perHourUsd(2_600) };

const draw = (on: Partial<Parameters<typeof Pay>[0]> = {}) =>
  renderToStaticMarkup(
    <Pay
      org="Kevin's Firetower"
      onOrg={() => {}}
      seats={1}
      onSeats={() => {}}
      machine=""
      machinePrice={null}
      machineRate={null}
      state="summary"
      whyRefused={null}
      onGo={() => {}}
      {...on}
    />,
  ).replace(/&#x27;/g, "'");

describe("the card", () => {
  it("is the prototype's, in the prototype's words", () => {
    const html = draw();
    expect(html).toContain(copy.PAY_HEADING);
    expect(html).toContain(copy.NAME_YOUR_FIRETOWER);
    expect(html).toContain(copy.JUST_YOU);
    expect(html).toContain(copy.TODAY);
    /* **`Continue`, not `Continue to Stripe`** — the same word the three
       steps before this one use. */
    expect(html).toContain(`>${copy.CONTINUE}<`);
    expect(html).not.toContain("Stripe");
  });

  /**
   * **The three things the owner took off this card.**
   *
   * Asserted together, and against the copy module as well as the render,
   * because each was a string that could come back somewhere else on the
   * screen: a sub-line, a heading, a total.
   *
   * * **The monthly total.** It summed a subscription and an hourly meter.
   *   Two figures in a column let a reader add them; a third does the
   *   addition for them, and is wrong whenever the machine runs for fewer
   *   than every hour of the month.
   * * **`Charged once it is ready`.** `BuyOrganisation` deleted it
   *   deliberately and `buy-organisation.test.tsx` pins its absence. It
   *   came back here, under a machine, on a card that does commit money.
   * * **The seat row's grey line**, `$15 a month each`, which restated the
   *   figure on its own row.
   */
  it("carries none of the three the owner removed", () => {
    const html = draw({ seats: 2, machine: "Small", machinePrice: SMALL.price, machineRate: SMALL.rate });
    expect(html).not.toContain("Each month");
    expect(html).not.toContain("Charged once it is ready");
    expect(html).not.toContain("a month each");
    expect(html).not.toContain('data-testid="ob-total"');
    const strings = Object.values(copy).filter((v) => typeof v === "string") as string[];
    expect(strings.join(" ")).not.toContain("Each month");
    expect(strings.join(" ")).not.toContain("Charged once it is ready");
  });

  it("names the stepper's two controls, which are glyphs", () => {
    const html = draw();
    expect(html).toContain(`aria-label="${copy.ONE_PERSON_FEWER}"`);
    expect(html).toContain(`aria-label="${copy.ADD_A_PERSON}"`);
  });

  /** One person is a person, not a 1. */
  it("counts one seat as a person and more as people", () => {
    expect(draw({ seats: 1 })).toContain(copy.JUST_YOU);
    expect(draw({ seats: 1 })).not.toContain(copy.people(1));
    expect(draw({ seats: 4 })).toContain(copy.people(4));
    expect(draw({ seats: 4 })).not.toContain(copy.JUST_YOU);
  });

  /** Neither end of the stepper runs off, and both are asserted. */
  it("holds the stepper at one seat and at the ceiling", () => {
    expect(draw({ seats: 1 })).toMatch(/<button[^>]*disabled[^>]*data-testid="ob-fewer"/);
    expect(draw({ seats: 2 })).not.toMatch(/<button[^>]*disabled[^>]*data-testid="ob-fewer"/);
    expect(draw({ seats: MAX_SEATS })).toMatch(/<button[^>]*disabled[^>]*data-testid="ob-more"/);
    expect(draw({ seats: MAX_SEATS - 1 })).not.toMatch(
      /<button[^>]*disabled[^>]*data-testid="ob-more"/,
    );
  });
});

describe("the money", () => {
  /**
   * **The receipt the owner drew, row by row.**
   *
   * One assertion over the whole card rather than four, because what is
   * being checked is which figure is in which column: a seat with `/h` on
   * it, or a machine with only a month, is the same defect seen from either
   * side.
   */
  it("puts the hour on the machine and the month on both", () => {
    const html = draw({ machine: "Small", machinePrice: SMALL.price, machineRate: SMALL.rate });
    /* The seat: `/mo` and no hour. A seat is sold by the month and there is
       no hour of one to quote. */
    expect(html).toContain("$15/mo");
    expect(html).not.toContain('data-testid="ob-seats-rate"');
    /* The machine: both. */
    expect(html).toContain("$0.016/h");
    expect(html).toContain("$11.68/mo");
    /* And the rule that says what kind of charge the machine is. */
    expect(html).toContain(copy.STOP_IT_ANY_TIME);
  });

  /**
   * **The grey line belongs to the machine and only to the machine.**
   *
   * *Stop it any time* is not true of a seat: a seat is monthly and does not
   * stop. Both halves, because a line drawn under everything and a line
   * drawn under nothing are each satisfied by one of them alone.
   */
  it("says what stops only beside the thing that stops", () => {
    expect(draw({ seats: 3 })).not.toContain(copy.STOP_IT_ANY_TIME);
    expect(
      draw({ seats: 3, machine: "Small", machinePrice: SMALL.price, machineRate: SMALL.rate }),
    ).toContain(copy.STOP_IT_ANY_TIME);
  });

  /**
   * **THE ARITHMETIC. The monthly figure is read, never computed.**
   *
   * `money.ts` is explicit that nothing in it multiplies by
   * `HOURS_IN_A_MONTH`, because the catalogue is where the arithmetic
   * happens and two places computing one figure is two places that
   * eventually disagree.
   *
   * The fixture is a shape whose hour does **not** multiply up to its
   * month — the supplier's own case, which `machines/fake.rs` builds on
   * purpose so that a reader assuming the relationship cannot pass. A card
   * that derived the month would print the derived figure; this asserts it
   * prints the catalogue's and not that one.
   */
  it("reads the month off the catalogue rather than multiplying the hour", () => {
    const html = draw({ machine: "Standard", machinePrice: CAPPED.price, machineRate: CAPPED.rate });
    expect(html).toContain("$16/mo");
    expect(html).toContain("$0.0026/h");
    /* What 730 of that hour would come to, which is what a card doing the
       arithmetic itself would say. */
    const derived = (CAPPED.rate.micros * HOURS_IN_A_MONTH) / 1_000_000;
    expect(derived.toFixed(2)).toBe("1.90");
    expect(html).not.toContain("1.90");
  });

  /**
   * **And the one that does relate still reads right**, which is the
   * control: without it the test above passes against a card that prints
   * the monthly figure of some other shape entirely.
   */
  it("prints the drawn figures for the drawn machine", () => {
    const html = draw({ machine: "Small", machinePrice: SMALL.price, machineRate: SMALL.rate });
    expect((SMALL.rate.micros * HOURS_IN_A_MONTH) / 1_000_000).toBeCloseTo(11.68, 2);
    expect(html).toContain("$11.68/mo");
  });

  /**
   * **A catalogue that quotes no hour gets no hour**, rather than one
   * divided out of the month.
   *
   * `pricePerHour` is optional on the wire — every supplier answered without
   * it before the field existed — so this is a real state and not a
   * hypothetical. The month is still drawn, because that is what was read.
   */
  it("draws the month alone where the catalogue publishes no rate", () => {
    const html = draw({ machine: "Small", machinePrice: SMALL.price, machineRate: null });
    expect(html).toContain("$11.68/mo");
    expect(html).not.toContain('data-testid="ob-machine-rate"');
    /* `/h<`, because a lucide path is `d="M5 12h14"` and a bare `/h` finds
       the minus glyph on the seat stepper. */
    expect(html).not.toContain("/h<");
    /* The control, so this is not green against a card that stopped
       drawing the rate at all. */
    expect(
      draw({ machine: "Small", machinePrice: SMALL.price, machineRate: SMALL.rate }),
    ).toContain('data-testid="ob-machine-rate"');
  });

  /**
   * **What leaves the account today is the seats, and nothing else.**
   *
   * The machine is metered: nothing is charged for hours it has not run.
   * So the `Today` row is not the sum of the rows above it, and the figures
   * differ whenever a machine is in the basket — which is the whole reason
   * the row is worth its line.
   */
  it("charges today for the seats and not for the machine", () => {
    const html = draw({ seats: 2, machine: "Small", machinePrice: SMALL.price, machineRate: SMALL.rate });
    expect(html).toContain(copy.TODAY);
    expect(html).toContain('data-testid="ob-today-amount">$30<');
    /* **And no sum of the two anywhere on the card**, which is the row the
       owner removed: $30 of seats plus $11.68 of machine. */
    expect(html).not.toContain("41.68");
  });

  /** With no machine the two figures agree, which is the other half of the rule. */
  it("makes the two figures agree when there is nothing but seats", () => {
    const html = draw({ seats: 2 });
    expect(html).toContain('data-testid="ob-today-amount">$30<');
    expect(html).toContain("$30/mo");
    expect(html).not.toContain('data-testid="ob-machine-row"');
  });

  /**
   * **A machine with no price gets no row.**
   *
   * `where` runs before there is an organisation to read the catalogue as,
   * so a signup can reach this step having chosen *a Firetower machine* with
   * no figure attached. A row with a name and nothing beside it raises the
   * question it exists to answer; the machine is still bought, and the
   * server prices it.
   */
  it("leaves out a machine row it cannot price", () => {
    const html = draw({ machine: "Small", machinePrice: null, machineRate: SMALL.rate });
    expect(html).not.toContain('data-testid="ob-machine-row"');
    /* And the rule under it goes with the row rather than floating free. */
    expect(html).not.toContain(copy.STOP_IT_ANY_TIME);
    /* The control: with a price, the row is there. */
    expect(draw({ machine: "Small", machinePrice: SMALL.price })).toContain(
      'data-testid="ob-machine-row"',
    );
  });

  /**
   * Every figure carries its currency from the one formatter.
   *
   * **Comments stripped first.** The prose above the component quotes the
   * owner's drawing, symbols and all, and the claim is about the code: no
   * figure on this card is written here.
   */
  it("prints money through api/money and never writes a symbol", () => {
    const src = readPay().replace(/\/\*[\s\S]*?\*\//g, "").replace(/^\s*\/\/.*$/gm, "");
    expect(readPay()).toContain('from "~/api/money"');
    expect(src).not.toMatch(/["'`]\$/);
    /* The control on the stripping: the prose really does carry one. */
    expect(readPay()).toMatch(/\$11\.68/);
  });

  /**
   * **The machine's currency is the catalogue's and the seat's is the
   * plan's, in the same render.**
   *
   * Two prices, two sources. Machines are priced by the supplier — a live
   * figure plus margin, computed on read, and euro-denominated for the eu
   * shapes `offeredShapes` keeps. Seats are priced by Stripe, in whatever
   * the plan's price object says, which the machine catalogue knows
   * nothing about.
   *
   * **This card got it wrong in both directions, one commit apart.** First
   * it hardcoded `"USD"` for everything, so a euro machine read as $29
   * here and €29 one step back on `where`. Then it took the currency from
   * the machine for everything, so a $15 seat read as €15 and disagreed
   * with the buy flow showing the same seat. Both are one value standing
   * in for a different question it happened to agree with.
   *
   * **A mixed render is the only thing that can see either.** On a
   * single-currency catalogue every arrangement of these passes, which is
   * exactly how both got through. So the fixture is a EUR machine beside a
   * USD seat, and the test fails if either is made to follow the other.
   */
  it("prices the machine from the catalogue and the seat from the plan", () => {
    const html = draw({
      seats: 2,
      machine: "Small",
      machinePrice: { cents: 1168, currency: "EUR" },
      machineRate: { micros: 16_000, currency: "EUR" },
    });
    /* The machine, in the supplier's currency, both figures. */
    expect(html).toContain("€11.68/mo");
    expect(html).toContain("€0.016/h");
    /* The seats, and what leaves the account today, in the plan's. */
    expect(html).toContain("$30/mo");
    expect(html).toContain('data-testid="ob-today-amount">$30<');
    /* Neither has followed the other: no euro seat, no dollar machine. */
    expect(html).not.toContain("€30");
    expect(html).not.toContain("€15");
    expect(html).not.toContain("$11.68");
  });

  /**
   * **And the seat price is the one the buy flow shows**, which is the
   * reason the currency is a shared constant rather than a literal in each
   * file: a customer can reach both surfaces, and a seat that costs two
   * different things depending on which screen they are on is the defect
   * this is here to stop.
   */
  it("agrees with the buy flow about what a seat costs", async () => {
    const { money: buyFlowMoney, __test } = await import("~/ui/BuyOrganisation");
    const html = draw({ seats: 1, machine: "", machinePrice: null });
    expect(html).toContain(`${buyFlowMoney(__test.TEAM.centsPerSeat)}/mo`);
    /* The control on the stripping of a shared constant down to one value:
       both really are formatting the same number. */
    expect(buyFlowMoney(__test.TEAM.centsPerSeat)).toBe("$15");
  });

  /**
   * **With no machine the card is the plan's currency throughout**, which
   * is the own-computer path and a deployment with no supplier. Without
   * it, the euro case above holds for a card that had started printing
   * euros for everybody.
   */
  it("prices the own-computer path in the plan's currency", () => {
    const html = draw({ seats: 2, machine: "", machinePrice: null });
    expect(html).toContain('data-testid="ob-today-amount">$30<');
    expect(html).not.toContain("€");
  });
});

describe("while it is leaving", () => {
  /** The button is held through both states that have left the card. */
  it("holds the button while redirecting and while finishing", () => {
    for (const state of ["redirecting", "finishing"] as const) {
      expect(draw({ state })).toMatch(/<button disabled[^>]*data-testid="ob-continue"/);
    }
    expect(draw()).not.toMatch(/<button disabled[^>]*data-testid="ob-continue"/);
  });

  /** And until there is a name to call the organisation. */
  it("holds the button until the Firetower is named", () => {
    expect(draw({ org: "   " })).toMatch(/<button disabled[^>]*data-testid="ob-continue"/);
  });

  /**
   * A refusal is the server's sentence. `sentenceOf` decides which one; this
   * only has to draw it, and to draw nothing when there is none.
   */
  it("shows what the server said, and nothing when it said nothing", () => {
    expect(draw({ state: "declined", whyRefused: "That card was declined." })).toContain(
      "That card was declined.",
    );
    expect(draw()).not.toContain('data-testid="ob-refused"');
  });
});

/**
 * The step's own source, for the one assertion that is about what is *not*
 * in it: a currency symbol. Every figure on this card carries its currency
 * from the catalogue or from `api/money`, and *the symbol is never ours*.
 */
function readPay(): string {
  return readFileSync(new URL("./steps/Pay.tsx", import.meta.url), "utf8");
}

/* ── The two ways off this step that are not paying ───────────────────────

   The owner, on the state these close:

     When you have a subscription running, you cannot delete your
     organisation. But when you don't have a sub, you cannot access the
     product. So in the end, you can never delete your organisation.

   Both controls were `BuyOrganisation`'s — `paywall-delete-organisation` and
   `paywall-see-schedules` — and both moved here with the person. `Gate` now
   mounts this flow for an administrator whose organisation exists and was
   never paid for, and the gate replaces every screen but `/account` and
   `/schedules`: a flow without these would be the whole application, with no
   way forward for somebody who does not want to pay and no way out. The
   server half of the delete is `api::selling::delete_my_organisation`, and
   `DELETE /api/v1/organizations/{orgId}` has been exempt from the paywall
   since the gate was written. Only the drawing was ever missing. */

/** The hook's own shape, which is all this step is handed. */
const leaving = (over: Record<string, unknown> = {}) => ({
  name: "Kevin's Firetower",
  go: async () => {},
  pending: false,
  said: null,
  ...over,
});

describe("the way out of the step", () => {
  /**
   * **It is there, and it names the organisation.**
   *
   * A bare *Delete* under a payment form is the one word somebody should
   * never press by accident, so the name is in it — and the name is also
   * what a QA pass compares against the Configuration pane's own button,
   * which reads identically because both read `delete-organisation`'s
   * `copy.button`.
   */
  it("offers the way out, named", () => {
    const html = draw({ leaving: leaving() });
    expect(html).toContain('data-testid="ob-delete-organisation"');
    expect(html).toContain("Delete Kevin's Firetower");
  });

  /**
   * **The control on that**, and the one that matters most: somebody
   * buying their first organisation has nothing to delete, so a
   * destructive button there would be one with no object. `Flow` passes
   * `null` for them, which is the same `null` `useGate` answers for
   * anybody who cannot pay.
   */
  it("is absent where there is no organisation yet", () => {
    const html = draw();
    expect(html).not.toContain('data-testid="ob-delete-organisation"');
    expect(html).not.toContain("Delete ");
  });

  /** While it runs, the control says so and cannot be pressed twice. */
  it("says it is deleting, and will not take a second press", () => {
    const html = draw({ leaving: leaving({ pending: true }) });
    expect(html).toContain("Deleting…");
    expect(html).toMatch(/data-testid="ob-delete-organisation"[^>]*disabled/);
  });

  /**
   * **A refusal is the server's sentence**, in the shape every other
   * refusal on this step takes. `why` reads the `message` off the
   * `ApiError` and those are written for somebody to read: a delete refused
   * because Firetower Cloud could not be reached says so, and says that
   * nothing was deleted. A client that drew its own *something went wrong*
   * over that would be throwing the only useful half away.
   */
  it("shows what the server said when it refused", () => {
    const html = draw({ leaving: leaving({ said: "Firetower Cloud did not answer. Nothing was deleted." }) });
    expect(html).toContain('data-testid="ob-delete-refused"');
    expect(html).toContain("Firetower Cloud did not answer. Nothing was deleted.");
    /* And nothing is said where nothing failed. */
    expect(draw({ leaving: leaving() })).not.toContain('data-testid="ob-delete-refused"');
  });
});

describe("the schedules still standing in it", () => {
  /**
   * **The count is the whole reason the label is not *See your schedules*.**
   *
   * Somebody on a payment screen does not know there is automation left in
   * the organisation, and the number is the fact that makes the control
   * worth pressing. `standing.ts` holds the argument; this step only draws
   * what it says.
   */
  it("offers the schedules, counted", () => {
    const html = draw({ leaving: leaving(), standing: 3, onSeeSchedules: () => {} });
    expect(html).toContain('data-testid="ob-see-schedules"');
    expect(html).toContain("See your 3 schedules");
  });

  /** One is not "1 schedules". */
  it("says it in the singular for one", () => {
    const html = draw({ leaving: leaving(), standing: 1, onSeeSchedules: () => {} });
    expect(html).toContain("See your schedule");
    expect(html).not.toContain("1 schedules");
  });

  /**
   * **Not drawn for somebody with nothing standing**, which is most of the
   * people who see this step: they abandoned a purchase and never reached
   * the product. A control promising them a list of nothing is worse than
   * no control.
   *
   * **This is the control on the two above.** Without it, a build that drew
   * the button unconditionally would pass every assertion in this block
   * that matters — and the delete is still drawn, so what is asserted is
   * one control missing rather than the block.
   */
  it("is absent when there is nothing standing", () => {
    const html = draw({ leaving: leaving(), standing: 0, onSeeSchedules: () => {} });
    expect(html).not.toContain('data-testid="ob-see-schedules"');
    expect(html).toContain('data-testid="ob-delete-organisation"');
  });

  /**
   * **And never for somebody who has no organisation**, whatever the count
   * says. `Flow` disables the read for them, so a number arriving here at
   * all would be a stale cache entry from another account — and the
   * schedules of an organisation this person is not in is the one list the
   * control must never open.
   */
  it("is not drawn for a first purchase, whatever the count says", () => {
    const html = draw({ standing: 3, onSeeSchedules: () => {} });
    expect(html).not.toContain('data-testid="ob-see-schedules"');
  });

  /**
   * **The lesser act is above the destructive one.** Somebody who came here
   * to stop paying may want to take the automation down and keep the
   * organisation; an exit that offered *delete everything* first would make
   * that the thing they are shown. Asserted as an order rather than as two
   * presences, because two presences is what a build that reversed them
   * would also satisfy.
   */
  it("comes before the delete", () => {
    const html = draw({ leaving: leaving(), standing: 2, onSeeSchedules: () => {} });
    expect(html.indexOf('data-testid="ob-see-schedules"')).toBeLessThan(
      html.indexOf('data-testid="ob-delete-organisation"'),
    );
    /* And both are under the button that pays, which is the first answer
       to the question this step asks. */
    expect(html.indexOf('data-testid="ob-continue"')).toBeLessThan(
      html.indexOf('data-testid="ob-see-schedules"'),
    );
  });
});

/* ── The name, where the organisation already exists ───────────────────── */

/**
 * **A field that accepts a change it cannot make is worse than no field.**
 *
 * `register_my_organisation` is skipped for somebody whose organisation
 * already exists, and nothing else on this step renames one — what was typed
 * went into the held purchase carried across the provider and nowhere else.
 * So the flow's own summary showed the typed name while the server and the
 * rail kept the old one, with nothing on screen to say which was real.
 *
 * It is a bug this onboarding introduced rather than inherited: the screen it
 * replaced opened that person at its *seat* step, with the naming step behind
 * them and deliberately unreachable.
 *
 * **Not a disabled field and not a sentence.** A greyed-out box is a question
 * the screen is refusing to answer, and a line explaining that the name
 * cannot be changed here is the product explaining itself. The organisation
 * is named; the name is shown.
 */
describe("the Firetower's name", () => {
  it("is asked for when this step is the one that makes the organisation", () => {
    const html = draw();
    expect(html).toContain('data-testid="ob-org"');
    expect(html).toContain(copy.NAME_YOUR_FIRETOWER);
    expect(html).not.toContain('data-testid="ob-org-name"');
  });

  /**
   * **And shown when it is not.** Still on the screen, because this is also
   * where a payment is recorded and one that cannot name the organisation it
   * is charging for is the thing it may never be.
   */
  it("is shown, not asked for, once the organisation exists", () => {
    const html = draw({ named: true, org: "Kevin's Firetower" });
    expect(html).toContain('data-testid="ob-org-name"');
    expect(html).toContain("Kevin's Firetower");
    expect(html, "a name field was offered for an organisation that exists").not.toContain(
      'data-testid="ob-org"',
    );
    /* The instruction goes with the field: this one is named, and the only
       thing left to say is which. */
    expect(html).not.toContain(copy.NAME_YOUR_FIRETOWER);
  });

  /**
   * **And nothing is said about it.** The absence of an explanation is the
   * decision, so it is asserted rather than left to whoever edits this next.
   */
  it("says nothing about why it cannot be changed", () => {
    const html = draw({ named: true, org: "Kevin's Firetower" });
    for (const excuse of ["cannot", "can't", "rename", "Contact", "support", "changed"]) {
      expect(html, `the step explains itself: ${excuse}`).not.toContain(excuse);
    }
  });

  /**
   * **The button is not held by a field that is not there.** `Continue` is
   * disabled until the Firetower is named, and for this person it already
   * is — a guard written against the input rather than against the answer
   * would leave them unable to pay.
   */
  it("does not hold Continue when the name is a fact rather than a field", () => {
    /* The whole tag rather than a lookahead: React writes `disabled` before
       `data-testid` here, and a regex that assumed the order would read as
       *not disabled* for every state. */
    const theButton = (html: string) =>
      html.match(/<button[^>]*data-testid="ob-continue"[^>]*>/)?.[0] ?? "";
    expect(theButton(draw({ named: true, org: "Kevin's Firetower" }))).not.toContain("disabled");
    /* The control: an unnamed first purchase is still held. */
    expect(theButton(draw({ org: "" }))).toContain("disabled");
  });
});
