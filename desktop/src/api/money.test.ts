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

  it("says the unit of time once", () => {
    expect(perMonth(at(2900, "USD")).endsWith(" a month")).toBe(true);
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
