/**
 * **The self-hosting gate, in the interface.**
 *
 * `machines-components`'s no-regression table has seven rows and two of them
 * are drawn rather than served. This file is those two:
 *
 * - **Row 2 — the menu collapses.** With no supplier, *Add a machine* is one
 *   button that goes straight to the connect sheet. Not a menu with one item
 *   in it, which adds a click to something that was immediate, and not a
 *   chevron suggesting there is a second thing.
 * - **Absent, not disabled.** No greyed-out verb, no "available on Firetower
 *   Cloud", and no second line on an empty screen hinting machines can be
 *   bought. The AGPL build does not advertise.
 *
 * Both are asserted on **rendered markup** rather than on a prop, because
 * what is being promised is what a self-hoster sees.
 */
import { describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { AddMachineVerb } from "./AddMachine";
import { ComesWith, ShapeRow, CreateCloudMachine } from "./CreateCloudMachine";
import { saidClass } from "./Machines";
import { getListShapesQueryKey } from "~/api/generated/machines/machines";
import { NoMachine } from "~/components/WhereItRuns";
import * as copy from "./machines-copy";
import {
  hasNoAddressYet,
  isBeingMade,
  isStillSettling,
  stateLabel,
  stateMark,
  stillSettling,
} from "~/api/environments";
import type { Host, Shape } from "~/api/generated/model";

const AT = "2026-12-06T00:00:00Z";

/**
 * The ARM class, because it is the one with a rule attached to it.
 *
 * `$0.070` an hour, and `pricePerMonth` is 730 of them — the figure drawn
 * beside a class is `api/money.monthlyOf`, which multiplies, so a fixture
 * whose monthly field disagreed with its rate would be asserting a price
 * nothing draws.
 */
const shape = (over: Partial<Shape> = {}): Shape => ({
  code: "linux-arm-large-eu",
  region: "eu",
  kind: "general",
  architecture: "arm",
  displayName: "Linux ARM Large EU",
  cpus: 8,
  memoryMb: 16384,
  diskGb: 160,
  pricePerMonth: { cents: 5110, currency: "USD" },
  pricePerHour: { micros: 70_000, currency: "USD" },
  term: "prorated",
  inStock: true,
  ...over,
});

function draw(node: React.ReactNode) {
  const cache = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return renderToStaticMarkup(<QueryClientProvider client={cache}>{node}</QueryClientProvider>);
}

const machine = (over: Partial<Host> = {}): Host => ({
  id: "h_1",
  name: "build-box",
  compute: { type: "Server", host: "192.0.2.10", key: { type: "Managed" } },
  state: "Online",
  path: "u.kev.build-box",
  drained: false,
  reconnecting: false,
  docker: { status: "Unknown" },
  ...over,
});

describe("with no supplier, nothing about renting exists", () => {
  const verb = () =>
    draw(<AddMachineVerb canRent={false} shapes={[]} onConnect={() => {}} onCreate={() => {}} />);

  /** Row 2. The regression a self-hoster reports is the extra click. */
  it("is one button, not a menu with one item in it", () => {
    const html = verb();
    expect(html).toContain("Add a machine");
    // No menu machinery of any kind: not open, not openable, no hint there
    // is a second thing behind it.
    expect(html).not.toContain("aria-haspopup");
    expect(html).not.toContain("aria-expanded");
  });

  /** Absent, not disabled, and not advertised. */
  it("draws no rent verb, greyed out or otherwise", () => {
    const html = verb();
    expect(html).not.toContain(copy.CREATE_A_CLOUD_MACHINE);
    expect(html).not.toContain(copy.CONNECT_ONE_YOU_OWN);
    expect(html).not.toContain("disabled");
    expect(html.toLowerCase()).not.toContain("firetower cloud");
  });

  /**
   * The blocked moment keeps its sentence and its one verb.
   *
   * The prototype drops "Agents run on a machine you add over ssh" because
   * two verbs answer the question it answered. With one verb the question is
   * still asked, so dropping it here too would be a regression dressed as a
   * tidy-up.
   */
  it("keeps the sentence under the heading in the blocked moment", () => {
    const html = draw(<NoMachine onAddMachine={() => {}} />);
    expect(html).toContain(copy.NO_MACHINE_TO_RUN_ON);
    expect(html).toContain(copy.AGENTS_RUN_OVER_SSH);
    expect(html).toContain("Add a machine");
    expect(html).not.toContain(copy.CREATE_A_CLOUD_MACHINE);
  });

  /**
   * **Row 2's other half, and the one most likely to rot.** Every machine
   * in a self-hosted installation has no lease, so every one of them reads
   * exactly what it read before any of this existed.
   */
  it("says the same four words about a machine it always said", () => {
    expect(stateLabel(machine())).toBe("ready");
    expect(stateLabel(machine({ state: "Draining" }))).toBe("draining");
    expect(stateLabel(machine({ state: "Unreachable" }))).toBe("not answering");
    expect(
      stateLabel(machine({ state: "Unreachable", diagnosis: { cause: "WorkerMissing", summary: "", at: "2026-12-06T00:00:00Z" } })),
    ).toBe("needs setup");
  });
});

describe("with a supplier, there are two verbs", () => {
  const verb = (over: { shapes?: Shape[]; attachedLeft?: number } = {}) =>
    draw(
      <AddMachineVerb
        canRent
        shapes={over.shapes ?? [shape()]}
        attachedLeft={over.attachedLeft}
        onConnect={() => {}}
        onCreate={() => {}}
      />,
    );

  it("is a menu", () => {
    expect(verb()).toContain("aria-haspopup");
  });

  /**
   * **The rent verb carries the weight in the blocked moment.** The one
   * decision the prototype left open, settled: on a self-hosted install the
   * verb does not exist, so the only people who see both are Cloud tenants
   * with no hardware.
   */
  it("fills the rent verb and not the connect one", () => {
    const html = draw(<NoMachine canRent onAddMachine={() => {}} onCreate={() => {}} />);
    const rent = html.indexOf(copy.CREATE_A_CLOUD_MACHINE);
    const connect = html.indexOf(copy.CONNECT_ONE_YOU_OWN);
    expect(rent).toBeGreaterThan(-1);
    expect(connect).toBeGreaterThan(-1);
    // The filled one is `btn primary`, and it is the rent verb.
    const filled = html.slice(0, rent).lastIndexOf("btn primary");
    const plain = html.slice(0, connect).lastIndexOf("btn plain");
    expect(filled).toBeGreaterThan(-1);
    expect(plain).toBeGreaterThan(-1);
    // The sentence goes, because two verbs now say what the options are.
    expect(html).not.toContain(copy.AGENTS_RUN_OVER_SSH);
  });
});

describe("the price on a verb and on a row", () => {
  /**
   * **No remaining-count is drawn, and that is the decision rather than an
   * omission.**
   *
   * `max_machines` is advertised and enforced by nothing — seeded, copied
   * onto the tenant, drawn on a plan card, and never checked. A badge that
   * stopped somebody at zero would start enforcing a limit nobody decided
   * to enforce; one that did not stop them would be a lie. The distinction
   * the badge existed to draw goes unstated rather than stated wrongly.
   *
   * The string stays in `machines-copy` because it is approved and because
   * reversing this is one line if the ceiling is ever made real.
   */
  it("draws no remaining-machine count", () => {
    const html = draw(
      <AddMachineVerb canRent shapes={[shape()]} onConnect={() => {}} onCreate={() => {}} />,
    );
    expect(html).not.toContain("left");
    expect(html).not.toContain("3 of 5");
    // Still approved, still unused.
    expect(copy.left(2)).toBe("2 left");
  });

  /**
   * **No hard-coded currency symbol anywhere.** The prototype writes `€29`
   * throughout and the provider prices this account in USD, so a euro sign
   * in the build is a defect rather than a detail.
   */
  it("has no currency symbol in the strings", () => {
    const strings = (Object.values(copy) as unknown[]).filter(
      (v): v is string => typeof v === "string",
    );
    for (const line of strings) {
      expect(line).not.toContain("€");
      expect(line).not.toContain("$");
      expect(line).not.toContain("£");
    }
  });
});

describe("the hourly rate is on the screen, not only on the wire", () => {
  /**
   * The chooser's first step: one card per line, each carrying the floor of
   * that line. `AddMachineVerb` draws the same *From* line, but inside a
   * menu that a static render leaves closed — so the assertion is made here,
   * where the markup actually contains it.
   */
  const onKindCards = (all: Shape[]) => {
    const cache = new QueryClient({ defaultOptions: { queries: { retry: false } } });
    cache.setQueryData(getListShapesQueryKey(), all);
    return renderToStaticMarkup(
      <QueryClientProvider client={cache}>
        <CreateCloudMachine onClose={() => {}} onMade={() => {}} />
      </QueryClientProvider>,
    );
  };

  /**
   * **The defect this exists to stop.** `pricePerHour` was added to the
   * catalogue, a renderer was written for it, and nothing called the
   * renderer — so a field that costs a network round trip to publish reached
   * no reader at all. Asserted on **rendered markup** for that reason: a
   * test of the formatter passes whether or not anybody draws it.
   *
   * The owner's instruction is *"show the from $x/h - $x per month"*.
   */
  it("draws both figures on a shape row", () => {
    const html = draw(<ShapeRow shape={shape()} on={false} onPick={() => {}} />);
    expect(html).toContain("$0.07/h");
    /* 730 hours of $0.07, which is what a month of an hourly machine costs.
       Not `pricePerMonth` off the wire — see `api/money.monthlyOf`. */
    expect(html).toContain("$51.10/mo");
    expect(html).toContain("·");
  });

  /**
   * **The name, which this row drew nowhere at all.**
   *
   * It was deliberately omitted while `displayName` held the provider's own
   * SKU. The names are the product's own now — platform, architecture, size
   * and region — and `ARM` in one of them decides whether a customer's x86
   * container image runs, so the row that an ARM machine is chosen from may
   * not be silent about it. Asserted on rendered markup, for the reason the
   * test above it is: a formatter nobody calls passes a test of the
   * formatter.
   */
  it("names the class on the row an ARM machine is chosen from", () => {
    const html = draw(<ShapeRow shape={shape()} on={false} onPick={() => {}} />);
    expect(html).toContain("Linux ARM Large EU");
    /* **And the whole of it.** `truncate` on this span is the one way the
       architecture leaves the screen while the row still looks right. */
    expect(html).not.toMatch(/class="[^"]*\btruncate\b[^"]*"[^>]*>Linux ARM Large EU/);
  });

  /**
   * **`From` belongs to a floor and not to a figure.** The kind card stands
   * for every shape on that line, so its figure is the cheapest of each
   * column; a row names one shape, so its figure is that shape's own, with
   * no `From` in front of it.
   */
  it("says From on the card that stands for a line, and not on a row", () => {
    const cheap = shape({
      code: "linux-x86-small-eu",
      architecture: "x86",
      displayName: "Linux x86 Small EU",
      pricePerMonth: { cents: 1168, currency: "USD" },
      pricePerHour: { micros: 16_000, currency: "USD" },
    });
    expect(onKindCards([shape(), cheap])).toContain("From $0.016/h · $11.68/mo");

    const row = draw(<ShapeRow shape={cheap} on={false} onPick={() => {}} />);
    expect(row).toContain("$0.016/h · $11.68/mo");
    expect(row).not.toContain("From");
  });

  /**
   * **The floor of each column, not one shape's pair.**
   *
   * **The catalogue this is about changed, and the rule did not.** While a
   * supplier quoted an hourly figure and a monthly one independently, two
   * hourly shapes could disagree about which was cheapest. They cannot any
   * more: a month is 730 of the hour, so for two hourly shapes the two
   * floors are always the same shape.
   *
   * They can still disagree, and this is the catalogue where they do — an
   * hourly class beside a shape sold **by the month**, which publishes no
   * rate at all. `cheapestRate` cannot see the monthly one and `cheapest`
   * can, so the hour comes off the class and the month off the shape with
   * no rate. Taking either shape's pair whole would publish a figure
   * nobody can buy, which is the defect the two functions exist to stop.
   */
  it("takes the lowest of each figure, even when they belong to different shapes", () => {
    const hourly = shape({
      code: "linux-x86-standard-eu",
      architecture: "x86",
      displayName: "Linux x86 Standard EU",
      pricePerMonth: { cents: 2482, currency: "USD" },
      pricePerHour: { micros: 34_000, currency: "USD" },
    });
    const byTheMonth = shape({
      code: "dedicated-16x64",
      displayName: "Dedicated",
      term: "monthly",
      pricePerMonth: { cents: 2000, currency: "USD" },
      pricePerHour: undefined,
    });
    /* $20 is the cheaper month and belongs to the monthly shape; $0.034 is
       the only hour there is and belongs to the other. One from each. */
    expect(onKindCards([hourly, byTheMonth])).toContain("From $0.034/h · $20/mo");
  });

  /**
   * A catalogue that publishes no hourly rate draws the monthly figure
   * alone. The field is optional on the wire so `backend` could add it
   * without this side changing, and a row with a stray middot in it would
   * be worse than a row with one figure.
   */
  it("draws the monthly figure alone when no rate was published", () => {
    const html = draw(
      <ShapeRow shape={shape({ pricePerHour: undefined })} on={false} onPick={() => {}} />,
    );
    /* No rate to multiply, so `monthlyOf` falls back to what the catalogue
       published — which is the whole of a monthly shape's price. */
    expect(html).toContain("$51.10/mo");
    expect(html).not.toContain("/h");
    expect(html).not.toContain("·");
  });

  /**
   * **`/mo`, nowhere `a month`.** The approved artifact's words: *a screen
   * that says both is worse than one that says either*.
   */
  it("never says a month", () => {
    const html = draw(<ShapeRow shape={shape()} on={false} onPick={() => {}} />);
    expect(html).not.toContain("a month");
    expect(html).not.toContain("an hour");
  });
});

describe("the fifty-five seconds a machine takes to arrive", () => {
  const leased = (state: NonNullable<Host["lease"]>["state"], over: Partial<Host> = {}) =>
    machine({
      state: "Unreachable",
      lease: { reference: "l_1", shape: "linux-arm-large-eu", region: "eu", state },
      ...over,
    });

  /**
   * **The defect this is about: a healthy provision wore the failure mark.**
   *
   * Measured on a real `cx23` — ssh at 39 s, worker hello at 54, Online at
   * 55 — and for all of it the host row is `Unreachable`, which the dot read
   * as `bad`. Brick means something failed; nothing had.
   */
  it("draws an outline rather than the brick dot while it is coming up", () => {
    expect(stateMark(leased("provisioning"))).toBe("making");
    expect(stateMark(leased("installing"))).toBe("making");
    expect(stateMark(leased("awaiting_stock"))).toBe("queued");
    // Only the two that are genuinely being made. A failure is still a
    // failure, and a ready machine is still ready.
    expect(stateMark(leased("failed"))).toBe("bad");
    expect(stateMark(leased("ready", { state: "Online" }))).toBe("ok");
  });

  /**
   * Breathing means something is happening; still means nothing is. The two
   * are told apart by `making` against `queued` and by nothing else — no
   * word on either row.
   */
  it("tells a machine on its way from one waiting for stock", () => {
    expect(stateMark(leased("provisioning"))).not.toBe(stateMark(leased("awaiting_stock")));
  });

  /** And every machine without a lease is marked exactly as it always was. */
  it("marks a machine somebody added themselves the way it always did", () => {
    expect(stateMark(machine())).toBe("ok");
    expect(stateMark(machine({ state: "Draining" }))).toBe("warn");
    expect(stateMark(machine({ state: "Unreachable" }))).toBe("bad");
  });

  /**
   * **A documentation address is worse than no address.**
   *
   * The row carries TEST-NET-3 until the provisioning watcher writes the
   * real one. A blank reads as *not yet*; `203.0.113.0` reads as *this is
   * where your machine is*.
   */
  it("withholds the address until there is a real one", () => {
    const nowhere = leased("provisioning", {
      compute: { type: "Server", host: "203.0.113.0", key: { type: "Managed" } },
    });
    expect(hasNoAddressYet(nowhere)).toBe(true);

    const somewhere = leased("installing", {
      compute: { type: "Server", host: "203.0.113.17", user: "firetower", key: { type: "Managed" } },
    });
    expect(hasNoAddressYet(somewhere)).toBe(false);

    // And a machine nobody rented is never withheld from, whatever it is
    // called — the predicate is about a lease, not about an address.
    expect(hasNoAddressYet(machine())).toBe(false);
  });

  /** `installing` is being made until the worker actually arrives. */
  it("stops being made when the worker says hello", () => {
    expect(isBeingMade(leased("installing"))).toBe(true);
    expect(isBeingMade(leased("installing", { state: "Online" }))).toBe(false);
    expect(isBeingMade(machine())).toBe(false);
  });
});

describe("what the chooser may and may not say", () => {
  const withShapes = (all: Shape[]) => {
    const cache = new QueryClient({ defaultOptions: { queries: { retry: false } } });
    cache.setQueryData(getListShapesQueryKey(), all);
    return renderToStaticMarkup(
      <QueryClientProvider client={cache}>
        <CreateCloudMachine onClose={() => {}} onMade={() => {}} />
      </QueryClientProvider>,
    );
  };

  /**
   * **We do not tell customers whose hardware it is.**
   *
   * The row drew `displayName`, which the catalogue filled with the
   * provider's own SKU, so the chooser read the supplier's name next to its
   * part number — a company we do not name and a code that means nothing. `code` is a SKU too
   * and is a key and a test id, never text.
   */
  it("names no provider and no part number", () => {
    const html = withShapes([
      shape({ code: "sku-23", displayName: "Acme Cloud sku-23" }),
    ]);
    expect(html.toLowerCase()).not.toContain("acme");
    // The SKU may appear as a key or a test id; it must not be text.
    expect(html).not.toContain(">sku-23<");
    expect(html).not.toContain("Acme Cloud sku-23");
  });

  /**
   * **A region code is a provider address, not a place.**
   *
   * `hel1` is how the supplier is told which building to use. It is the same
   * leak as the supplier's own name, in a smaller font: it names nothing a person
   * choosing where their machine goes could act on. The catalogue sends
   * `regionLabel` for the half a reader reads.
   */
  it("says where the machine is, not how the provider is addressed", () => {
    const html = renderToStaticMarkup(
      <ShapeRow
        shape={shape({ region: "hel1", regionLabel: "Europe" })}
        on={false}
        onPick={() => {}}
      />,
    );
    expect(html).toContain("Europe");
    expect(html).not.toContain("hel1");
  });

  /**
   * **A catalogue with no label draws the code rather than nothing.**
   *
   * Every catalogue answered without this field before it existed, and a
   * blank where the region was is worse than a code somebody can at least
   * search for.
   */
  it("falls back to the code when the catalogue sends no label", () => {
    const html = renderToStaticMarkup(
      <ShapeRow shape={shape({ region: "hel1" })} on={false} onPick={() => {}} />,
    );
    expect(html).toContain("hel1");
  });

  /** And the shape's own copy carries no provider either. */
  it("has no provider name in any string", () => {
    const strings = (Object.values(copy) as unknown[]).filter(
      (v): v is string => typeof v === "string",
    );
    for (const line of strings) {
      for (const named of ["hetzner", "scaleway", "aws", "digitalocean"]) {
        expect(line.toLowerCase()).not.toContain(named);
      }
    }
  });

  /**
   * **What is on the machine comes from the catalogue, not from a
   * sentence.** The line it replaced was written before the image existed
   * and some of it was untrue.
   */
  it("shows the image and what is on it, from data", () => {
    /* The block lives on the shape step, which is behind a press, so this
       is the unit rather than the sheet's first frame. */
    const html = draw(
      <ComesWith
        shapes={[
          shape({
            image: {
              base: "Ubuntu 24.04",
              tools: [
                { name: "docker", version: "29.10.1" },
                { name: "git" },
                { name: "go", version: "1.25.4" },
                { name: "pnpm" },
              ],
            },
          }),
        ]}
      />,
    );
    expect(html).toContain("Ubuntu 24.04");
    for (const tool of ["docker", "git", "go", "pnpm"]) {
      expect(html).toContain(tool);
    }
    // **The version rides with the name when the image said one.** A chip
    // reading `docker` leaves "which Docker" open, which is the question
    // somebody choosing a machine is actually asking.
    expect(html).toContain("29.10.1");
    expect(html).toContain("1.25.4");
  });

  /**
   * **An image that does not name a base draws no base**, rather than the
   * word "unknown" or a guess. The tools are the substance and they stand
   * on their own.
   */
  it("draws the tools without a base when the image does not name one", () => {
    const html = draw(
      <ComesWith shapes={[shape({ image: { tools: [{ name: "docker" }] } })]} />,
    );
    expect(html).toContain(copy.COMES_WITH);
    expect(html).toContain("docker");
  });

  /** A catalogue with no image draws nothing rather than a placeholder. */
  it("draws nothing at all when the catalogue sends no image", () => {
    expect(draw(<ComesWith shapes={[shape()]} />)).not.toContain(copy.COMES_WITH);
    // And an image with an empty list is the same absence, not a heading
    // over nothing.
    expect(
      draw(<ComesWith shapes={[shape({ image: { base: "Ubuntu 24.04", tools: [] } })]} />),
    ).not.toContain(copy.COMES_WITH);
  });

  /** The invented line is gone. */
  it("no longer claims the image has things it may not have", () => {
    const strings = (Object.values(copy) as unknown[]).filter(
      (v): v is string => typeof v === "string",
    );
    expect(strings).not.toContain("Node, Rust, Python, Docker");
  });
});

describe("what keeps asking, and what stops", () => {
  const ok = { required: true, available: true };
  const missing = { required: true, available: false };

  /**
   * **A panel that says *loading* for ever reads as broken.**
   *
   * Readiness was fetched once on mount and never again, so a panel opened
   * while a machine was coming up kept that first answer: `ssh` and
   * `Worker` unanswered long after the machine was up and the worker had
   * said hello.
   */
  it("keeps asking while anything is unsettled", () => {
    // Not up yet.
    expect(stillSettling(machine({ state: "Unreachable" }), [ok])).toBe(true);
    // Up, but nothing has answered — the state the stuck panel was in.
    expect(stillSettling(machine(), [])).toBe(true);
    // Up, and something required is still missing.
    expect(stillSettling(machine(), [ok, missing])).toBe(true);
  });

  /**
   * **And stops.** A settled machine asking once a second for ever is the
   * thing `backend.tsx` turned polling off to avoid, and it would be every
   * machine on every installation.
   */
  it("stops the moment there is nothing left to settle", () => {
    expect(stillSettling(machine(), [ok, ok])).toBe(false);
    // An optional check that never arrives does not hold it open.
    expect(stillSettling(machine(), [ok, { required: false, available: false }])).toBe(false);
  });

  /**
   * The host list is the same discipline: it polls while a machine is being
   * made and is silent otherwise — which on an installation that does not
   * rent is always, because no host has a lease.
   */
  it("polls the fleet only while a machine is being made", () => {
    const leased = machine({
      state: "Unreachable",
      lease: { reference: "l_1", shape: "s", region: "eu", state: "provisioning" },
    });
    expect([leased].some(isStillSettling)).toBe(true);
    expect([machine(), machine({ state: "Unreachable" })].some(isStillSettling)).toBe(false);
  });

  /**
   * **The fifteen seconds the list went quiet in.**
   *
   * ssh answers at 39 s and the worker at 54, and in between the host
   * carries a `WorkerMissing` diagnosis — which made `isBeingMade` false.
   * The list polled on that, so it stopped asking while the worker was
   * still installing: the row froze on *needs setup* and *worker not
   * installed* and stayed there until somebody reloaded the page.
   *
   * A lease that is still `installing` means more is coming, whatever ssh
   * is currently saying.
   */
  it("keeps asking after ssh answers and before the worker does", () => {
    const sshAnswered = machine({
      state: "Unreachable",
      diagnosis: { cause: "WorkerMissing", summary: "no worker there yet", at: AT },
      lease: { reference: "l_1", shape: "s", region: "eu", state: "installing" },
    });
    // The old predicate is exactly why it stopped — kept here so the gap
    // cannot quietly reopen.
    expect(isBeingMade(sshAnswered)).toBe(false);
    expect(isStillSettling(sshAnswered)).toBe(true);
  });

  /** And it does stop, once the lease has an answer either way. */
  it("stops when the lease is ready or has failed", () => {
    for (const state of ["ready", "failed"] as const) {
      expect(
        isStillSettling(
          machine({ lease: { reference: "l_1", shape: "s", region: "eu", state } }),
        ),
      ).toBe(false);
    }
  });
});

describe("a machine that is still being made", () => {
  const leased = (state: NonNullable<Host["lease"]>["state"], over: Partial<Host> = {}) =>
    machine({
      state: "Unreachable",
      lease: { reference: "l_1", shape: "linux-arm-large-eu", region: "eu", state },
      ...over,
    });

  /**
   * **The word is lit, not only the dot.**
   *
   * Seven pixels changing opacity is what *coming up* looked like, and on a
   * row somebody watches for a minute it reads as still. The sheen is the
   * product's existing way of saying work is happening, so the mark and the
   * word move together and neither is the only evidence.
   */
  it("lights the state word while a machine is being made", () => {
    expect(saidClass(leased("provisioning"))).toContain("text-sheen");
    expect(saidClass(leased("installing"))).toContain("text-sheen");
    // And a machine that has come to rest does not shimmer at anybody.
    expect(saidClass(machine())).toBe("said");
    expect(saidClass(leased("failed"))).toBe("said");
    expect(saidClass(leased("ready", { state: "Online" }))).toBe("said");
    // Waiting for stock is a stop, and the phone's rule is that the state
    // which is stuck is the one that does not move.
    expect(saidClass(leased("awaiting_stock"))).toBe("said");
  });

  it("says the three new words and only on a leased machine", () => {
    expect(stateLabel(leased("provisioning"))).toBe("coming up");
    expect(stateLabel(leased("awaiting_stock"))).toBe("waiting for stock");
    expect(stateLabel(leased("failed"))).toBe("could not be made");
  });

  /**
   * **`needs setup` is reused, not duplicated.** A machine we made whose
   * worker did not take is in exactly the state an attached one is, with the
   * same words and the same button. Giving it its own recovery path is how
   * one product becomes two.
   */
  it("falls into the attached machine's own state when the worker did not take", () => {
    expect(
      stateLabel(leased("installing", { diagnosis: { cause: "WorkerMissing", summary: "", at: "2026-12-06T00:00:00Z" } })),
    ).toBe("needs setup");
  });

  it("is ready once it is, with nothing of the lease showing through", () => {
    expect(stateLabel(leased("ready", { state: "Online" }))).toBe("ready");
  });
});
