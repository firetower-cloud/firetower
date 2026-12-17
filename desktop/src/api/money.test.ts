import { describe, expect, it } from "vitest";
import {
  HOURS_IN_A_MONTH,
  cheapest,
  cheapestRate,
  money,
  perHour,
  perHourAndMonth,
  perMonth,
  rate,
} from "./money";
import type { Money, Rate } from "~/api/generated/model";

const at = (cents: number, currency: string): Money => ({ cents, currency });
const per = (micros: number, currency: string): Rate => ({ micros, currency });

describe("a price is written in the currency it came in", () => {
  /**
   * **The defect this module exists to prevent.** The prototype writes
   * `€29 a month` and the provider prices this account in USD, so a
   * hard-coded symbol would put a euro sign in front of a dollar figure.
   */
  it("uses the catalogue's currency and not one of ours", () => {
    expect(money(at(2900, "USD"))).toContain("29");
    expect(money(at(2900, "USD"))).not.toContain("€");
    expect(money(at(2900, "EUR"))).not.toContain("$");
    // Two prices with the same number in different currencies must not
    // render identically — which is the whole failure, stated as a test.
    expect(money(at(2900, "USD"))).not.toEqual(money(at(2900, "EUR")));
  });

  /**
   * **`$29`, not `US$29`.** `Intl`'s default qualifies the symbol whenever
   * the reader's locale uses `$` for something else, which on a product
   * selling in one currency is two letters of noise on every price — most
   * visibly inside the button that spends the money.
   */
  it("prints the symbol without a country qualifying it", () => {
    expect(money(at(2900, "USD"))).not.toContain("US$");
    expect(money(at(2900, "USD"))).toContain("$29");
  });

  it("drops the pennies on a whole amount and keeps them otherwise", () => {
    expect(money(at(2900, "USD"))).not.toContain(".00");
    expect(money(at(2950, "USD"))).toContain("29.50");
  });

  /**
   * **`/mo`, and the product says it in one vocabulary.**
   *
   * `ui/org-copy.perMonth` writes the seat totals in the signup flow and
   * this one writes every machine price in the product. Somebody who buys a
   * machine at `$18/mo` and lands in the pane that manages it must not read
   * *$18 a month* there. Both moved together, and the pair is asserted in
   * `buy-organisation.test.tsx`.
   */
  it("says the unit of time once", () => {
    expect(perMonth(at(2900, "USD"))).toBe("$29/mo");
    expect(perMonth(at(2900, "USD")).endsWith("/mo")).toBe(true);
    expect(perMonth(at(2900, "USD"))).not.toContain("a month");
  });

  /**
   * **The four strings composed from it still read as sentences.**
   *
   * `/mo` is shorter than *a month* and sits in the middle of three of
   * these; a unit that only reads correctly on its own is a unit that
   * breaks the lines built from it.
   */
  it("reads correctly inside the strings built on it", async () => {
    const rent = await import("~/ui/config/machines-copy");
    const price = perMonth(at(3200, "USD"));
    expect(rent.onceItIsReady(price)).toBe("$32/mo, once it is ready");
    expect(rent.priceStops(price)).toBe("$32/mo stops.");
    expect(rent.priceRunsTo(price, "3 March")).toBe("$32/mo runs to 3 March.");
    expect(rent.priceMoves(price, money(at(1800, "USD")), true)).toBe("$32/mo, up from $18.");
  });

  /**
   * A currency `Intl` has never heard of still shows its code, because a
   * bare number is a figure with no currency on it at all.
   */
  it("falls back to the code rather than to a naked number", () => {
    const written = money(at(2900, "XYZ"));
    expect(written).toContain("XYZ");
    expect(written).toContain("29");
  });
});

describe("the cheapest of a set", () => {
  it("is the smallest when they share a currency", () => {
    expect(cheapest([at(6900, "USD"), at(2900, "USD"), at(3900, "USD")])).toEqual(at(2900, "USD"));
  });

  it("is nothing at all when they do not", () => {
    // Comparing cents across currencies is comparing numbers that are not
    // comparable, and the wrong answer would be invisible until it was on
    // screen under a verb.
    expect(cheapest([at(2900, "USD"), at(2500, "EUR")])).toBeUndefined();
    expect(cheapest([])).toBeUndefined();
  });
});

describe("an hourly rate keeps the digits a monthly price does not need", () => {
  /**
   * **The reason `Rate` is not `Money`.** The cheapest machine is $0.0149 an
   * hour. In cents that is 1.49, and both ways of forcing it into a cents
   * field are badly wrong: $0.01 is a third under and $0.02 is a third over.
   */
  it("shows a sub-cent rate instead of rounding it to a cent", () => {
    expect(rate(per(14_858, "USD"))).toBe("$0.0149");
    expect(rate(per(22_858, "USD"))).toBe("$0.0229");
  });

  /**
   * Two rungs of the ladder must not render identically. If they do, the
   * figure has stopped telling anybody anything.
   */
  it("tells two rungs apart", () => {
    expect(rate(per(14_858, "USD"))).not.toEqual(rate(per(22_858, "USD")));
  });

  /** `$0.2` reads as a typo on the one kind of string that has to look exact. */
  it("never shows a single decimal place", () => {
    expect(rate(per(200_000, "USD"))).toBe("$0.20");
    expect(rate(per(1_500_000, "USD"))).toBe("$1.50");
  });

  it("uses the catalogue's currency, like every other figure here", () => {
    expect(rate(per(14_858, "USD"))).not.toContain("€");
    expect(rate(per(14_858, "EUR"))).not.toContain("$");
    expect(rate(per(14_858, "USD"))).not.toContain("US$");
  });

  it("falls back to the code rather than to a naked number", () => {
    expect(rate(per(14_858, "XYZ"))).toContain("XYZ");
  });

  it("says the unit of time once, as /h", () => {
    expect(perHour(per(14_858, "USD"))).toBe("$0.0149/h");
    expect(perHour(per(14_858, "USD"))).not.toContain("an hour");
  });
});

describe("what a machine costs, both ways", () => {
  /**
   * **The string the owner asked for.** Two figures, a middot, and no
   * sentence between them saying which one is paid — the figures are the
   * explanation, and a row needing a paragraph would be a row drawn wrongly.
   */
  it("is the hourly rate and the monthly price, in that order", () => {
    expect(perHourAndMonth(per(14_858, "USD"), at(1000, "USD"))).toBe("$0.0149/h · $10/mo");
  });

  /**
   * A catalogue that publishes no hourly rate draws the monthly figure
   * alone. Half a string — a stray middot, or `/h` with nothing before it —
   * is worse than one figure, and `pricePerHour` is optional on the wire
   * precisely so `backend` could add it without this side changing.
   */
  it("falls back to the monthly figure rather than half a string", () => {
    expect(perHourAndMonth(undefined, at(1000, "USD"))).toBe("$10/mo");
    expect(perHourAndMonth(null, at(1000, "USD"))).toBe("$10/mo");
    expect(perHourAndMonth(undefined, at(1000, "USD"))).not.toContain("·");
  });

  /** Both halves carry the catalogue's currency, not one of ours. */
  it("carries the currency through both halves", () => {
    const both = perHourAndMonth(per(14_858, "EUR"), at(1000, "EUR"));
    expect(both).not.toContain("$");
  });
});

describe("the cheapest rate of a set", () => {
  it("is the smallest when they share a currency", () => {
    expect(cheapestRate([per(42_286, "USD"), per(14_858, "USD"), per(22_858, "USD")])).toEqual(
      per(14_858, "USD"),
    );
  });

  /**
   * **A floor is the floor of each column, not one shape's pair.** The
   * supplier prices by the hour and by the month independently, so a *From*
   * line takes the cheapest of each — taking the hourly rate belonging to
   * whichever shape is cheapest monthly would publish, on a ladder where
   * the two ever disagree, a figure nobody can buy.
   */
  it("ignores the ones a catalogue did not publish", () => {
    expect(cheapestRate([undefined, per(22_858, "USD"), null])).toEqual(per(22_858, "USD"));
    expect(cheapestRate([undefined, null])).toBeUndefined();
    expect(cheapestRate([])).toBeUndefined();
  });

  /** Two currencies are not comparable, exactly as in `cheapest`. */
  it("is nothing at all across currencies", () => {
    expect(cheapestRate([per(14_858, "USD"), per(12_000, "EUR")])).toBeUndefined();
  });
});

describe("a month of an hourly machine is 730 of its hours", () => {
  /**
   * **The number, and nothing that multiplies by it.**
   *
   * The catalogue computes `Shape.pricePerMonth` as 730 hours of the rate,
   * and this side draws what it is given: one figure worked out in two
   * places is two places that eventually disagree, and the one on the
   * screen would be the one nobody checked against the invoice. The
   * constant is here so that a test can assert the server did it —
   * `config/machine-classes.test.tsx` is where that happens, against the
   * shared fixture — and so that a reader of `perHourAndMonth` knows what
   * relates its two halves.
   */
  it("is 730, which is a year's hours over twelve", () => {
    expect(HOURS_IN_A_MONTH).toBe(730);
    expect(8760 / 12).toBe(HOURS_IN_A_MONTH);
  });

  /** The pair, end to end, on the ARM class's own figures. */
  it("reads as the pair the chooser draws", () => {
    expect(perHourAndMonth(per(70_000, "USD"), at(5110, "USD"))).toBe("$0.07/h · $51.10/mo");
  });
});
