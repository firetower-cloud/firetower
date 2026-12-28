/**
 * *Where should your agents run?* — the fork, the prices, and the three
 * states the catalogue can be in.
 *
 * The catalogue half is the part worth the words. `GET
 * /api/v1/machines/shapes` is behind `may_rent`, which wants an
 * administrator of an organisation, and this step runs **before** `pay`
 * creates one. So on a real signup it is refused, and *refused* has to be a
 * different screen from *this deployment rents nothing* — one of them still
 * offers the machine and the other must not.
 */
import { describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { Where } from "~/ui/onboarding/steps/Where";
import { catalogueState, offeredShapes, offersAMachine } from "~/ui/machine-catalogue";
import type { Shape } from "~/api/generated/model";
import * as copy from "~/ui/onboarding/onboarding-copy";

/**
 * **The hourly rate is a parameter, and it was a constant.** Every shape
 * carried `16_000` micros, so a reader that took the chosen row's rate from
 * the wrong shape — or from a constant — passed. It is not the month over
 * 730 either: the catalogue reads both from its supplier because a month is
 * sold more cheaply than 730 hours of the same machine, and deriving one
 * from the other here would let that assumption pass too.
 */
const shape = (
  code: string,
  name: string,
  cents: number,
  micros: number,
  cpus: number,
  mb: number,
): Shape =>
  ({
    code,
    displayName: name,
    cpus,
    memoryMb: mb,
    diskGb: 40,
    kind: "general",
    term: "prorated",
    inStock: true,
    region: "eu",
    regionLabel: null,
    architecture: "arm64",
    pricePerHour: { micros, currency: "USD" },
    pricePerMonth: { cents, currency: "USD" },
  }) as unknown as Shape;

/** Four sizes, priced the way the catalogue prices them: computed on read. */
const SHAPES = [
  shape("small-2x4", "Small", 1168, 16_000, 2, 4096),
  shape("standard-4x8", "Standard", 2482, 34_000, 4, 8192),
  shape("large-8x16", "Large", 5110, 70_000, 8, 16384),
  shape("xl-16x32", "Extra large", 22630, 310_000, 16, 32768),
];

const draw = (on: Partial<Parameters<typeof Where>[0]> = {}) =>
  renderToStaticMarkup(
    <Where
      shapes={SHAPES}
      offersAMachine
      own={false}
      size=""
      onCloud={() => {}}
      onOwn={() => {}}
      onSize={() => {}}
      onContinue={() => {}}
      {...on}
    />,
  ).replace(/&#x27;/g, "'");

describe("the fork", () => {
  it("asks the prototype's question and offers both answers", () => {
    const html = draw();
    expect(html).toContain(copy.WHERE_HEADING);
    expect(html).toContain(copy.WHERE_SUB);
    expect(html).toContain(copy.A_FIRETOWER_MACHINE);
    expect(html).toContain(copy.WE_SET_IT_UP);
    expect(html).toContain(copy.MY_OWN_MACHINE);
    expect(html).toContain(copy.FREE);
    expect(html).toContain(copy.OWN_MACHINE_SUB);
  });

  /** Which one is chosen, both ways round, in one test. */
  it("shows which of the two was chosen", () => {
    const cloud = draw({ size: "small-2x4" });
    expect(cloud).toContain('data-testid="ob-pick-cloud"');
    expect(cloud).toMatch(/ob-pick" data-on="true"[\s\S]*?ob-pick-cloud/);

    const own = draw({ own: true });
    expect(own).toMatch(/ob-pick" data-on="true"[\s\S]*?ob-pick-own/);
    /* And the sizes are gone with it: they belong to the other answer. */
    expect(own).not.toContain('data-testid="ob-size-small-2x4"');
    expect(cloud).toContain('data-testid="ob-size-small-2x4"');
  });

  /**
   * **Nothing may be continued past until something has been answered.**
   *
   * Both halves, because a disabled button is also what a broken render
   * produces.
   */
  it("holds Continue until one of them is picked", () => {
    expect(draw()).toMatch(/<button disabled[^>]*data-testid="ob-continue"/);
    expect(draw({ size: "small-2x4" })).not.toMatch(
      /<button disabled[^>]*data-testid="ob-continue"/,
    );
    expect(draw({ own: true })).not.toMatch(/<button disabled[^>]*data-testid="ob-continue"/);
  });
});

describe("the prices", () => {
  /**
   * **Every figure is the catalogue's.**
   *
   * The prototype's `$11.68` is what the catalogue answered on the day it
   * was drawn, not a constant. This asserts the rendered figures come from
   * the shapes handed in — change the fixture and the screen changes.
   */
  it("prints what the catalogue said, and nothing written down here", () => {
    const html = draw({ size: "small-2x4" });
    for (const s of SHAPES) {
      expect(html).toContain(`data-testid="ob-size-price-${s.code}"`);
    }
    /* **The tiles carry the unit now.** They printed a bare `$11.68` under
       a head reading `$0.016 an hour`, so the one figure being compared
       four ways was the one with nothing saying what it was per. `/mo` and
       `/h` are `api/money`'s, which is what the create sheet, the Machines
       pane and the `pay` card all say about the same machine. */
    expect(html).toContain("$11.68/mo");
    expect(html).toContain("$24.82/mo");
    expect(html).toContain("$226.30/mo");
    /* **The chosen one's row carries the hour, and the tiles the month.**
       Both said `$11.68` before, so the row was repeating the tile and one
       of the two was saying nothing. The hour is also what is actually
       charged — `money.ts` says every machine is metered by it — so the row
       where a choice has been made is where it belongs. */
    expect(html).toContain("$0.016/h");
    /* And the screen has one register for a month, not two. */
    expect(html).not.toContain("a month");
    expect(html).not.toContain("an hour");

    /* **A second size, because one cannot fail.** Drawn with only the Small
       selected, a row that ignored the choice and printed a constant read
       the same as one that followed it — the first version of this did
       exactly that and passed a mutation to a literal `16_000`. Two sizes
       with different rates is what makes the assertion about *the chosen
       shape* rather than about a number. */
    const big = draw({ size: "xl-16x32" });
    expect(big).toContain("$0.31/h");
    expect(big).not.toContain("$0.016/h");

    /* **The control that makes the three figures above mean something**:
       a different catalogue prints different figures. Without it they are
       assertions about a constant somewhere. */
    const dearer = renderToStaticMarkup(
      <Where
        shapes={[shape("small-2x4", "Small", 9999, 99_000, 2, 4096)]}
        offersAMachine
        own={false}
        size="small-2x4"
        onCloud={() => {}}
        onOwn={() => {}}
        onSize={() => {}}
        onContinue={() => {}}
      />,
    );
    expect(dearer).toContain("$99.99");
    expect(dearer).not.toContain("$11.68");
  });

  it("names each size as the catalogue names it, and says what is in it", () => {
    const html = draw();
    for (const name of ["Small", "Standard", "Large", "Extra large"]) {
      expect(html).toContain(name);
    }
    expect(html).toContain("2 cores, 4 GB");
    expect(html).toContain("16 cores, 32 GB");
    /* **The unit, once.** `gb()` returns *4 GB* and the row appended a
       second *GB* to it, so every tile read *4 GB GB* — and both assertions
       above stayed green, because the right string is a prefix of the wrong
       one. A `toContain` over a line that ends in a unit has to say what
       comes after it. */
    expect(html).not.toContain("GB GB");
  });

  it("groups the sizes for a screen reader", () => {
    expect(draw()).toContain(`aria-label="${copy.SIZE_GROUP}"`);
  });
});

describe("what the catalogue is able to say", () => {
  /**
   * The four answers, as a table.
   *
   * `later` and `none` are the pair this exists for: both are failures, and
   * one of them still offers the machine.
   */
  it("tells a refusal from an absence from a wait", () => {
    const at = (isSuccess: boolean, isError: boolean, status?: number) =>
      catalogueState({ isSuccess, isError, error: status ? { status } : undefined });

    expect({
      answered: at(true, false),
      noSupplier: at(false, true, 404),
      notAnAdministratorYet: at(false, true, 403),
      brokenRightNow: at(false, true, 500),
      inFlight: at(false, false),
    }).toEqual({
      answered: "ready",
      noSupplier: "none",
      notAnAdministratorYet: "later",
      brokenRightNow: "waiting",
      inFlight: "waiting",
    });
  });

  /**
   * **Only a proven 404 takes the option away.**
   *
   * A 403 is this person's standing, not the deployment's; a 500 and a
   * timeout are deployments that do rent and could not say so this second.
   * Dropping the option on any of them would hide the thing a cloud
   * customer came to buy.
   */
  it("keeps the Firetower machine on the menu for everything but a 404", () => {
    expect({
      ready: offersAMachine("ready"),
      later: offersAMachine("later"),
      waiting: offersAMachine("waiting"),
      none: offersAMachine("none"),
    }).toEqual({ ready: true, later: true, waiting: true, none: false });
  });

  /**
   * A deployment with no supplier draws one option, and the person can
   * still finish. The opposite case is beside it, because *one card* is
   * also what a broken render looks like.
   */
  it("draws one option where nothing is rented and two where something is", () => {
    const nothing = draw({ offersAMachine: false, shapes: [] });
    expect(nothing).not.toContain(copy.A_FIRETOWER_MACHINE);
    expect(nothing).toContain(copy.MY_OWN_MACHINE);
    expect(nothing).not.toContain('data-testid="ob-pick-cloud"');

    expect(draw()).toContain('data-testid="ob-pick-cloud"');
  });

  /**
   * **Refused: the option, with no figure and no grid.**
   *
   * This is every real signup, because `where` runs before there is an
   * organisation to read the catalogue as. The option has to be there — the
   * deployment does rent — and a price must not be, because the only
   * honest number is the one the catalogue gave and it gave none.
   */
  it("offers the machine without a price where the catalogue is not readable yet", () => {
    const html = draw({ shapes: [] });
    expect(html).toContain(copy.A_FIRETOWER_MACHINE);
    expect(html).toContain(copy.WE_SET_IT_UP);
    expect(html).not.toContain('data-testid="ob-cloud-price"');
    expect(html).not.toContain("ob-size-");
    expect(html).not.toContain("$");
  });

  /** Out of stock and the wrong kind never reach the step. */
  it("offers only what is general, prorated and in stock", () => {
    const hidden = [
      { ...SHAPES[0], inStock: false },
      { ...SHAPES[1], kind: "gpu" },
      { ...SHAPES[2], term: "monthly" },
      SHAPES[3],
    ] as Shape[];
    expect(offeredShapes(hidden).map((s) => s.code)).toEqual(["xl-16x32"]);
    /* The control: with nothing hidden, all four are offered. */
    expect(offeredShapes(SHAPES)).toHaveLength(4);
  });
});

/**
 * **The tick wears no ember**, which is a rule rather than a taste.
 *
 * `.ob-pick .dot` named itself after the home's workspace mark. `.dot`
 * carries `background: var(--color-ember)` and a pulsing ember `::after` on
 * `:not([data-t])`, and the onboarding rule overrode the width, the height
 * and the radius but never the background — so the unselected radio was a
 * solid ember disc and **both** radios wore the halo, on the first screen
 * of the flow.
 *
 * `STYLE.md`: *Nothing else may use ember. Not a badge, not a hover, not a
 * chart.* `design-handoff.md`: one accent per screen, and ember means an
 * agent is waiting on you.
 *
 * Asserted on the class name rather than on a colour, because the colour is
 * not in this component — it arrives through a stylesheet this suite does
 * not load, which is exactly why it survived here. The name is the whole
 * defect: anything under `.ob-pick` called `dot` inherits it again. The
 * driven pass reads the computed colour in a real browser.
 */
describe("the tick", () => {
  it("does not reuse the home's ember dot class", () => {
    const html = draw();
    expect(html).toContain('class="tick"');
    expect(html).not.toMatch(/class="[^"]*\bdot\b[^"]*"/);
    /* Both of them, in both states — the halo was on the selected card too,
       so a fix that only reached the unselected one is not a fix. */
    expect(draw({ own: true })).not.toMatch(/class="[^"]*\bdot\b[^"]*"/);
    expect([...draw().matchAll(/class="tick"/g)]).toHaveLength(2);
  });
});
