/**
 * *Ready when you are* — the purchase as one card.
 *
 * The screen is a re-skin; the sequence behind it is `purchase.ts`, which
 * `buy-organisation.test.tsx` already holds. So what is asserted here is the
 * card: that the two figures on it are different numbers, that the one
 * saying what leaves an account **today** is still there, and that a machine
 * with no price does not get a row.
 */
import { describe, expect, it } from "vitest";
import { readFileSync } from "node:fs";
import { renderToStaticMarkup } from "react-dom/server";
import { Pay } from "~/ui/onboarding/steps/Pay";
import { MAX_SEATS } from "~/ui/BuyOrganisation";
import * as copy from "~/ui/onboarding/onboarding-copy";

/** A catalogue price in the currency the committed wire fixture uses. */
const usd = (cents: number) => ({ cents, currency: "USD" });

const draw = (on: Partial<Parameters<typeof Pay>[0]> = {}) =>
  renderToStaticMarkup(
    <Pay
      org="Kevin's Firetower"
      onOrg={() => {}}
      seats={1}
      onSeats={() => {}}
      machine=""
      machinePrice={null}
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
    /* The prototype's line, character for character, on a deployment
       priced in dollars — the figure is formatted rather than written, so
       it follows the catalogue's currency. */
    expect(html).toContain(copy.aMonthEach("$15"));
    expect(html).toContain(copy.EACH_MONTH);
    expect(html).toContain(copy.CONTINUE_TO_STRIPE);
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
   * **Seats are charged today; a machine is charged once it is ready.**
   *
   * So the total and the figure under the button are different numbers
   * whenever a machine is in the basket, and that difference is the whole
   * reason the second line exists.
   */
  it("separates what is charged today from what is charged each month", () => {
    const html = draw({ seats: 2, machine: "Small", machinePrice: usd(1168) });
    expect(html).toContain(copy.chargedToday("$30"));
    expect(html).toContain(copy.CHARGED_ONCE_READY);
    /* $30 of seats plus $11.68 of machine. */
    expect(html).toContain("$41.68");
    /* And the two are not the same figure. */
    expect(copy.chargedToday("$30")).not.toContain("41.68");
  });

  /** With no machine the two agree, which is the other half of the rule. */
  it("makes the two figures agree when there is nothing but seats", () => {
    const html = draw({ seats: 2 });
    expect(html).toContain(copy.chargedToday("$30"));
    expect(html).toContain('data-testid="ob-total"');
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
    const html = draw({ machine: "Small", machinePrice: null });
    expect(html).not.toContain('data-testid="ob-machine-row"');
    /* The control: with a price, the row is there. */
    expect(draw({ machine: "Small", machinePrice: usd(1168) })).toContain(
      'data-testid="ob-machine-row"',
    );
  });

  /** Every figure carries its currency from the one formatter. */
  it("prints money through api/money and never writes a symbol", () => {
    const src = readPay();
    expect(src).toContain('from "~/api/money"');
    expect(src).not.toMatch(/["'`]\$/);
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
    });
    /* The machine, in the supplier's currency. */
    expect(html).toContain("€11.68");
    /* The seat rate and the seat subtotal, in the plan's — and the figure
       leaving the account today is seats, so it is the plan's too. */
    expect(html).toContain(copy.aMonthEach("$15"));
    expect(html).toContain("$30");
    expect(html).toContain(copy.chargedToday("$30"));
    /* Neither has followed the other: no euro seat, no dollar machine. */
    expect(html).not.toContain("€30");
    expect(html).not.toContain("€15");
    expect(html).not.toContain("$11.68");
  });

  /**
   * **And no total across the two**, because cents cannot be added across
   * currencies and a sum under either symbol is a wrong number on the
   * screen where money is committed.
   *
   * Stripe holds one currency per subscription and the machine is billed
   * through it, so this is a misconfiguration rather than a state the
   * product has. The honest answer to it is the two rows, each true, and
   * no sum — the rule this card already applies to a machine it cannot
   * price.
   */
  it("states no monthly total it would have to invent", () => {
    const mixed = draw({
      seats: 2,
      machine: "Small",
      machinePrice: { cents: 1168, currency: "EUR" },
    });
    expect(mixed).not.toContain('data-testid="ob-total"');
    expect(mixed).not.toContain("41.68");

    /* **The control, and the case above is worth nothing without it.**
       Same seats, same machine, one currency: the total is there and it is
       the sum. */
    const agreed = draw({ seats: 2, machine: "Small", machinePrice: usd(1168) });
    expect(agreed).toContain('data-testid="ob-total"');
    expect(agreed).toContain("$41.68");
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
    expect(html).toContain(copy.aMonthEach(buyFlowMoney(__test.TEAM.centsPerSeat)));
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
    expect(html).toContain(copy.chargedToday("$30"));
    expect(html).toContain('data-testid="ob-total"');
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
