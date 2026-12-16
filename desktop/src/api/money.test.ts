import { describe, expect, it } from "vitest";
import { cheapest, money, perMonth } from "./money";
import type { Money } from "~/api/generated/model";

const at = (cents: number, currency: string): Money => ({ cents, currency });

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
