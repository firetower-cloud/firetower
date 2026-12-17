/**
 * A price, written the way the currency it is in is written.
 *
 * **The symbol is never ours.** The approved prototype writes `€29 a month`
 * throughout, and the provider prices this account in **USD** —
 * `/pricing` reports `currency: USD, vat_rate: 0`, so every euro-signed
 * figure in the scoping documents was a dollar figure wearing the wrong
 * sign. A hard-coded symbol is how that mistake gets made a second time, in
 * front of somebody about to pay.
 *
 * So the amount and its currency travel together from the catalogue
 * (`Money { cents, currency }`) and are rendered together here.
 * `Intl.NumberFormat` knows where a symbol goes, whether there is a space
 * after it, and which separator the reader's locale uses — none of which is
 * worth a table in this repository, and all of which is wrong in at least
 * one locale if we write it ourselves.
 */
import type { Money, Rate } from "~/api/generated/model";

/**
 * `$29`, `€29`, `29,50 €` — whatever that currency looks like here.
 *
 * Minor units in, major units out: cents are integers on the wire because a
 * price is not a float, and `/100` is the only arithmetic this does.
 *
 * **No fraction digits on a whole amount.** Every price in the catalogue is
 * a whole number of units and `$29.00/mo` reads like a form field; a
 * price that is not whole keeps its two digits, because dropping them would
 * be rounding somebody's bill on screen.
 */
export function money(price: Money): string {
  const amount = price.cents / 100;
  /* Both bounds move together. With a minimum of 0 and a maximum of 2,
     `29.5` renders as `$29.5` — a price missing a digit, which reads as a
     typo on the one kind of string that has to look exact. It is 0 and 0 on
     a whole amount, 2 and 2 otherwise. */
  const digits = Number.isInteger(amount) ? 0 : 2;
  try {
    return new Intl.NumberFormat(undefined, {
      style: "currency",
      currency: price.currency,
      /* **`$29`, not `US$29`.** The default qualifies a symbol whenever the
         reader's locale uses it for a different currency — so a product
         selling in one currency prints two letters of disambiguation that
         disambiguate nothing, on every price, including the one inside the
         button somebody is about to press. The currency is still in the
         data and still travels with the amount; it is only the printing
         that drops the qualifier. */
      currencyDisplay: "narrowSymbol",
      minimumFractionDigits: digits,
      maximumFractionDigits: digits,
    }).format(amount);
  } catch {
    /* A currency code `Intl` does not know — a new one, or a catalogue that
       sent something unexpected. The code itself is still the honest answer
       and is better than a bare number, which would be a figure with no
       currency at all: the exact failure this module exists to prevent. */
    return `${price.currency} ${amount}`;
  }
}

/**
 * The same, with the unit of time on it. `$29/mo`.
 *
 * One function rather than callers concatenating, so that the two halves
 * cannot drift apart and so there is one place to change if a shape is ever
 * sold by anything but the month.
 *
 * **`/mo` rather than *a month*, and the reason is a seam rather than a
 * preference.** There are two of these in the product — this one, which
 * feeds the create sheet, `AddMachine`, `RentedMachine` and the Machines
 * pane, and `ui/org-copy.perMonth`, which feeds the two seat totals in the
 * signup flow. They moved together. Somebody who buys a machine at
 * `$18/mo` and lands in the pane that manages it should not read
 * *$18 a month* there: one vocabulary, or two products.
 *
 * Four strings are composed from this and all four read correctly with it —
 * `onceItIsReady` (*$32/mo, once it is ready*), `priceStops`
 * (*$39/mo stops.*), `priceRunsTo` and `priceMoves`. `A_FULL_MONTH` is
 * prose about a term rather than a figure, and does not move.
 */
export function perMonth(price: Money): string {
  return `${money(price)}/mo`;
}

/**
 * A rate, in the currency it is in. `$0.0149`.
 *
 * **Micros in, major units out.** A `Rate` counts millionths of a currency
 * unit rather than cents, because the supplier quotes $0.0104 an hour for the
 * smallest machine and that is not a whole number of cents. See the Rust
 * `Rate` for why it is a separate type from `Money`.
 *
 * **Four decimal places, and two at minimum.** Four is what a rate is quoted
 * to everywhere it is quoted, and it is enough to tell two rungs apart —
 * $0.0149 and $0.0229 are distinct, $0.01 and $0.02 are a rounding that makes
 * the cheapest machine look 34% dearer than it is. Two at minimum because
 * `$0.2` reads as a typo in the one place a figure has to look exact.
 *
 * The displayed figure is rounded, so it can sit a fraction of a cent either
 * side of the rate that is actually charged. That is why what is on the
 * button somebody presses is the monthly price, which is whole.
 */
export function rate(price: Rate): string {
  const amount = price.micros / 1_000_000;
  try {
    return new Intl.NumberFormat(undefined, {
      style: "currency",
      currency: price.currency,
      /* `$0.01`, not `US$0.01` — see `money`. */
      currencyDisplay: "narrowSymbol",
      minimumFractionDigits: 2,
      maximumFractionDigits: 4,
    }).format(amount);
  } catch {
    /* A currency code `Intl` does not know. The code is still the honest
       answer and beats a bare number, exactly as in `money`. */
    return `${price.currency} ${amount}`;
  }
}

/**
 * The same, with the unit of time on it. `$0.0149/h`.
 *
 * The half of `perMonth` its own note anticipated: *"one place to change if a
 * shape is ever sold by anything but the month"*. A shape now publishes both,
 * because the catalogue reads both from the supplier rather than dividing one
 * into the other.
 *
 * `/h` beside `/mo`, for the reason `/mo` exists: one vocabulary.
 */
export function perHour(price: Rate): string {
  return `${rate(price)}/h`;
}

/**
 * What a machine costs, both ways. `$0.0149/h · $10/mo`.
 *
 * **The two figures are the explanation.** There is no sentence here saying
 * which one a customer pays, and adding one would be covering for the
 * design rather than writing copy: the hourly rate is what a prorated shape
 * accrues at and the monthly figure is what it comes to, and a row that
 * needs a paragraph to say that is a row that should be drawn differently.
 * Whether a shape is sold by the month at all is a separate fact with its
 * own string — `machines-copy.A_FULL_MONTH`.
 *
 * ## Where this goes, and where it does not
 *
 * **On a surface somebody is choosing from**, because that is where two
 * figures beat one: a row in the chooser or the resize sheet, bare; a card
 * or verb standing for a whole line, wrapped in `machines-copy.from`,
 * because its figure is a floor and not a price.
 *
 * **Not on a surface about a machine somebody already has or has just
 * committed to** — the Create and Resize buttons, `onceItIsReady`,
 * `priceMoves`, and the Machines pane's own line. Those answer *what does
 * this cost me*, which is a monthly figure; the hourly rate is there to be
 * compared against another shape, and there is no other shape on any of
 * them.
 *
 * **`null` and `undefined` both mean "this catalogue published no hourly
 * rate"**, and the caller draws the monthly figure alone rather than a
 * half-built string. Both, because the generated model says
 * `pricePerHour?: null | Rate` — the field is optional on the wire so that
 * `backend` could add it without this side changing, and narrowing the
 * parameter to one of the two would make every call site assert something
 * the type does not promise.
 */
export function perHourAndMonth(hourly: Rate | null | undefined, monthly: Money): string {
  if (!hourly) return perMonth(monthly);
  return `${perHour(hourly)} · ${perMonth(monthly)}`;
}

/**
 * How many hours a month is, where one is quoted beside a rate.
 *
 * **730, which is a year's hours over twelve** — 8760/12 — and not 720 or
 * 744. Every machine is billed by the hour against a Stripe meter, so a
 * month of one is this many of them, and the number is the same in January
 * as in February.
 *
 * **Nothing in this module multiplies by it.** `Shape.pricePerMonth` is the
 * catalogue's own answer and the catalogue is where the arithmetic happens:
 * two places computing one figure is two places that eventually disagree,
 * and the one on the screen would be the one nobody checked against the
 * invoice. This is here so that a test can assert the server did it, and so
 * that a reader of `perHourAndMonth` knows what relates its two halves.
 *
 * **Not to be confused with the supplier's monthly figure.** A provider
 * quotes an hourly price *and* a monthly one, and its monthly is cheaper
 * than 730 of its hours because it is a cap on what Firetower is charged —
 * which is why `Shape::price_per_hour`'s own note says the two are read
 * independently and never derived from each other. That is about what a
 * machine costs *us*. What a customer pays has no cap, so for them the
 * relationship is exact.
 */
export const HOURS_IN_A_MONTH = 730;

/**
 * The cheapest of a set, for the *From …* line under a verb.
 *
 * **`undefined` when the set is empty or spans currencies.** Picking the
 * smallest `cents` across two currencies compares numbers that are not
 * comparable — 2900 JPY is not more than 2500 USD — and the answer would be
 * wrong in a way nobody would notice until it was wrong on a screen. A
 * catalogue that genuinely offers two currencies needs a decision about
 * which to lead with, and silently guessing is not it.
 */
export function cheapest(prices: Money[]): Money | undefined {
  if (prices.length === 0) return undefined;
  const currency = prices[0].currency;
  if (prices.some((p) => p.currency !== currency)) return undefined;
  return prices.reduce((low, p) => (p.cents < low.cents ? p : low));
}

/**
 * The same, for rates, so a *From …* line can carry both figures.
 *
 * **A separate function rather than a generic one**, because the two types
 * count in different units — cents and micros — and the one bug worth
 * preventing here is comparing one against the other. A shared
 * implementation would take the field name as a string and lose exactly the
 * check that makes this safe.
 *
 * `undefined` on an empty set or a mixed currency, for `cheapest`'s reason:
 * numbers in two currencies are not comparable, and the wrong answer would
 * be invisible until it was on a screen under a verb.
 */
export function cheapestRate(rates: (Rate | null | undefined)[]): Rate | undefined {
  const known = rates.filter((r): r is Rate => r !== undefined && r !== null);
  if (known.length === 0) return undefined;
  const currency = known[0].currency;
  if (known.some((r) => r.currency !== currency)) return undefined;
  return known.reduce((low, r) => (r.micros < low.micros ? r : low));
}
