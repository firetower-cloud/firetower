/**
 * **The classes, on every surface that draws one.**
 *
 * The catalogue is `platform · architecture · size · region` now —
 * `Linux ARM Large EU` where it was `Standard`. The old codes put the
 * specifications in the name and were already wrong about them, and a name
 * that states its hardware rots the moment the hardware behind a class
 * changes.
 *
 * Two rules decide what this file asserts, and both of them are about
 * something being drawn rather than something being correct:
 *
 * * **Architecture is shown, never substituted.** Large is the only ARM
 *   class and ARM changes what a customer can run — an x86 container image
 *   or a prebuilt x86 binary fails on it, or worse succeeds and produces
 *   the wrong artefact. It must be impossible to pick Large without seeing
 *   it. The name says so and nothing may truncate the name, so `ARM` being
 *   in the rendered markup is asserted on every choosing surface and the
 *   `architecture` field is the oracle the assertion is driven from: a
 *   catalogue whose display name forgot to say ARM fails here rather than
 *   on somebody's build.
 * * **A field that is drawn nowhere is a field nobody has.** A previous
 *   change on this programme put the hourly rate on the wire and drew it
 *   on no screen, and independent QA found it rather than the author. So
 *   every assertion below is on **rendered markup**.
 *
 * The figures are the specification's own table, and they are arithmetic:
 * billing is hourly and a month is 730 hours of it. See `api/money`.
 */
import { describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { getListShapesQueryKey } from "~/api/generated/machines/machines";
import { getMeQueryKey } from "~/api/generated/auth/auth";
import {
  getListInvitationsQueryKey,
  getListUsersQueryKey,
  getReadSubscriptionQueryKey,
} from "~/api/generated/organization/organization";
import type { Host, Me, Shape, Subscription, User } from "~/api/generated/model";
import { HOURS_IN_A_MONTH } from "~/api/money";
import { architectureOf } from "./machines-copy";
import { readFileSync } from "node:fs";
import { ShapeRow } from "./CreateCloudMachine";

/* ── the catalogue ────────────────────────────────────────────────────
   **The specification's four classes, written out, and the shared fixture
   checked against them.**

   `fixtures/machines-v1.json` is committed identically in `backend` and is
   a **contract** fixture: its job is the set of keys, and it carries two
   classes — one of each architecture — rather than the whole catalogue.
   So it cannot be the source of a list, and it does not contain the
   longest name, which is the one a clipping measurement is about. The four
   below are the specification's; `the shared fixture agrees` is what stops
   them drifting from the shape the API actually sends. */
const klass = (
  code: string,
  displayName: string,
  architecture: "x86" | "arm",
  cpus: number,
  memoryMb: number,
  diskGb: number,
  micros: number,
  cents: number,
): Shape => ({
  code,
  region: "eu",
  regionLabel: "Europe",
  kind: "general",
  architecture,
  displayName,
  cpus,
  memoryMb,
  diskGb,
  pricePerMonth: { cents, currency: "USD" },
  pricePerHour: { micros, currency: "USD" },
  term: "prorated",
  inStock: true,
});

const SMALL = klass("linux-x86-small-eu", "Linux x86 Small EU", "x86", 2, 4096, 40, 16_000, 1168);
const STANDARD = klass("linux-x86-standard-eu", "Linux x86 Standard EU", "x86", 4, 8192, 80, 34_000, 2482);
const LARGE = klass("linux-arm-large-eu", "Linux ARM Large EU", "arm", 8, 16_384, 160, 70_000, 5110);
const XLARGE = klass("linux-x86-xlarge-eu", "Linux x86 Extra large EU", "x86", 16, 32_768, 640, 310_000, 22_630);
const CATALOGUE = [SMALL, STANDARD, LARGE, XLARGE];

const FIXTURE = JSON.parse(
  readFileSync(new URL("../../../../fixtures/machines-v1.json", import.meta.url), "utf8"),
) as { machine_catalogue: { shapes: Shape[] } };

/** What each class reads as, from the specification's table. */
const WRITTEN: Record<string, { name: string; specs: string; hour: string; month: string }> = {
  "linux-x86-small-eu": {
    name: "Linux x86 Small EU",
    specs: "x86 · 2 vCPU · 4 GB · 40 GB disk",
    hour: "$0.016/h",
    month: "$11.68/mo",
  },
  "linux-x86-standard-eu": {
    name: "Linux x86 Standard EU",
    specs: "x86 · 4 vCPU · 8 GB · 80 GB disk",
    hour: "$0.034/h",
    month: "$24.82/mo",
  },
  "linux-arm-large-eu": {
    name: "Linux ARM Large EU",
    specs: "ARM · 8 vCPU · 16 GB · 160 GB disk",
    hour: "$0.07/h",
    month: "$51.10/mo",
  },
  "linux-x86-xlarge-eu": {
    name: "Linux x86 Extra large EU",
    specs: "x86 · 16 vCPU · 32 GB · 640 GB disk",
    hour: "$0.31/h",
    month: "$226.30/mo",
  },
};

/* ── 0 · the catalogue itself ─────────────────────────────────────────── */

describe("the classes are the ones the specification describes", () => {
  /**
   * **The server does this arithmetic and this asserts that it did.**
   * Billing is hourly against a Stripe meter and there is no cap on our
   * side, so a month of a machine is exactly 730 of its hours. Nothing on
   * this side multiplies — `api/money` has the constant and no function
   * that uses it — because one figure computed in two places is two places
   * that eventually disagree.
   */
  it.each(CATALOGUE)("prices $code at 730 hours of its rate", (shape) => {
    const hourly = shape.pricePerHour!;
    expect(shape.pricePerMonth.cents).toBe(
      Math.round((hourly.micros * HOURS_IN_A_MONTH) / 10_000),
    );
    expect(shape.pricePerMonth.currency).toBe(hourly.currency);
  });

  /** The name and the field agree, which is what makes the name safe copy. */
  it.each(CATALOGUE)("names $code as the specification writes it", (shape) => {
    expect(architectureOf(shape.architecture)).not.toBeNull();
    expect(shape.displayName).toContain(architectureOf(shape.architecture)!);
  });

  /**
   * **And the shared fixture agrees, class for class.**
   *
   * `fixtures/machines-v1.json` is committed identically in `backend` and
   * carries one class of each architecture rather than the whole catalogue
   * — its job is the set of keys. Where the two overlap they must say the
   * same thing, or this file is asserting a machine the API does not sell.
   */
  it("agrees with the contract fixture wherever the two overlap", () => {
    const published = FIXTURE.machine_catalogue.shapes;
    expect(published.length, "a fixture with no classes checks nothing").toBeGreaterThan(0);
    /* Both architectures, or the fixture cannot catch a client that mishandles
       one of them. */
    expect(new Set(published.map((s) => s.architecture))).toEqual(new Set(["x86", "arm"]));
    for (const theirs of published) {
      const ours = CATALOGUE.find((s) => s.code === theirs.code);
      expect(ours, `${theirs.code} is on the wire and not in the specification`).toBeDefined();
      for (const field of [
        "displayName",
        "architecture",
        "cpus",
        "memoryMb",
        "diskGb",
      ] as const) {
        expect(ours![field], `${theirs.code}.${field}`).toEqual(theirs[field]);
      }
      expect(ours!.pricePerHour).toEqual(theirs.pricePerHour);
      expect(ours!.pricePerMonth).toEqual(theirs.pricePerMonth);
    }
  });
});

function draw(node: React.ReactNode) {
  const cache = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return renderToStaticMarkup(<QueryClientProvider client={cache}>{node}</QueryClientProvider>);
}

/** The markup with its tags taken out, so a string split across them reads. */
const readable = (html: string) => html.replace(/<[^>]*>/g, " ").replace(/\s+/g, " ");

/* ── 1 · the signup machine step ──────────────────────────────────────── */

describe("the signup machine step", () => {
  const row = async (shape: Shape, on = false) => {
    const { __test } = await import("~/ui/BuyOrganisation");
    return draw(<__test.MachineRow shape={shape} on={on} where={false} onPick={() => {}} />);
  };

  it.each(CATALOGUE)("reads $displayName with its specs and both figures", async (shape) => {
    const html = readable(await row(shape));
    const said = WRITTEN[shape.code];
    expect(html).toContain(shape.displayName);
    expect(html).toContain(said.specs);
    /* **The pair, because this is a surface somebody is choosing from.**
       `api/money.perHourAndMonth`'s rule, and four classes one above
       another is its clearest case. */
    expect(html).toContain(`${said.hour} · ${said.month}`);
  });

  /**
   * **The row the rule is about.** `ARM` is the end of the name and the end
   * is what an ellipsis takes, so a truncated name is a customer choosing
   * an ARM machine without being told.
   */
  it("says ARM on the ARM class, in the name and not in a sentence", async () => {
    const html = await row(LARGE);
    expect(readable(html)).toContain("Linux ARM Large EU");
    /* No prose about what ARM is. The name states the fact; somebody who
       needs to know what ARM means will ask. */
    expect(html).not.toMatch(/\bARM\b[^<]*\b(means|processor|architecture|instruction)\b/i);
  });

  /** `/mo`, nowhere `a month` — the owner annotated this specifically. */
  it.each(CATALOGUE)("never says a month on $code", async (shape) => {
    expect(await row(shape)).not.toContain("a month");
  });

  /** A tick is added when a row is chosen, and it may not cost the name. */
  it("keeps the whole name when the row is the chosen one", async () => {
    expect(readable(await row(XLARGE, true))).toContain("Linux x86 Extra large EU");
  });
});

/* ── 2 · the Configuration machine picker ─────────────────────────────── */

describe("the Configuration machine picker", () => {
  it.each(CATALOGUE)("names $displayName and draws both figures", (shape) => {
    const html = readable(draw(<ShapeRow shape={shape} on={false} onPick={() => {}} />));
    const said = WRITTEN[shape.code];
    expect(html).toContain(shape.displayName);
    expect(html).toContain(`${said.hour} · ${said.month}`);
  });

  /**
   * **This row drew no name at all**, which was right while `displayName`
   * held the provider's own SKU and is the defect now that it holds
   * `Linux ARM Large EU`.
   */
  it.each(CATALOGUE)("never truncates the name of $code", (shape) => {
    const html = draw(<ShapeRow shape={shape} on={false} onPick={() => {}} />);
    const span = html.match(new RegExp(`<span class="([^"]*)"[^>]*>${shape.displayName}<`));
    expect(span, "the name is not in a span of its own").not.toBeNull();
    expect(span![1]).not.toContain("truncate");
    expect(span![1]).toContain("col-span-full");
  });

  /**
   * **The architecture, in its own column, from the field.**
   *
   * Not parsed out of the display name: a name is copy and a field is a
   * fact, and reading one out of the other is how a row comes to tell
   * somebody their x86 image will run when it will not. A column rather
   * than a word in a sentence, so that three rows saying `x86` and one
   * saying `ARM` make the odd one out visible at a glance.
   */
  it.each(CATALOGUE)("draws the architecture of $code from the field", (shape) => {
    const html = draw(<ShapeRow shape={shape} on={false} onPick={() => {}} />);
    const said = architectureOf(shape.architecture)!;
    expect(html).toContain(`>${said}</span>`);
  });

  /** A catalogue that does not say draws nothing, rather than `x86`. */
  it("says nothing where the catalogue did not say", () => {
    const quiet = { ...LARGE, architecture: undefined };
    const html = draw(<ShapeRow shape={quiet} on={false} onPick={() => {}} />);
    expect(html).not.toContain(">x86</span>");
    expect(html).not.toContain(">ARM</span>");
    /* And the name still says it, because the name is the catalogue's. */
    expect(readable(html)).toContain("Linux ARM Large EU");
  });
});

/* ── 3 · the rented-machine rows ──────────────────────────────────────── */

describe("a machine somebody is renting", () => {
  const host = (over: Partial<Host> = {}): Host =>
    ({
      id: "h_1",
      name: "atlas",
      path: "/",
      state: "Online",
      compute: { kind: "Server", host: "203.0.113.17" },
      cpus: 8,
      memoryMb: 16_384,
      workerVersion: "0.80.0",
      lease: { reference: "l_1", shape: LARGE.code, region: "eu", state: "ready" },
      ...over,
    }) as Host;

  /**
   * **The class was drawn nowhere once a machine had finished coming up.**
   * A customer with an ARM machine needs to know it is ARM after it exists,
   * not only while they are choosing it: an x86 image that will not run on
   * it fails later, not sooner.
   */
  it("leads its line with the class it was rented as", async () => {
    const { saidOf } = await import("./Machines");
    expect(saidOf(host(), CATALOGUE)).toContain("Linux ARM Large EU");
    /* First, so that it is the part an ellipsis does not reach. */
    expect(saidOf(host(), CATALOGUE).startsWith("Linux ARM Large EU")).toBe(true);
  });

  /** A machine nobody rented has no class, and keeps the line it had. */
  it("says nothing new about a machine nobody rented", async () => {
    const { saidOf } = await import("./Machines");
    const mine = host({ lease: undefined });
    expect(saidOf(mine, CATALOGUE)).toBe("8 vCPU · 16 GB · worker 0.80.0");
  });
});

/* ── 4 · the Billing pane ─────────────────────────────────────────────── */

describe("the Billing pane", () => {
  const KEVIN: User = {
    id: "u_kevin",
    username: "kevin",
    slug: "kevin",
    email: "kevin@acme.com",
    role: "admin",
    orgId: "org_1",
    mustChangePassword: false,
    disabled: false,
  };
  const PLAN: Subscription = {
    plan: "team",
    status: "active",
    seats: 3,
    priceCentsPerSeat: 1500,
    monthlyCents: 4500,
    currency: "USD",
    currentPeriodEnd: "2027-01-14T00:00:00Z",
    cancelAtPeriodEnd: false,
  } as Subscription;
  const ME: Me = {
    user: KEVIN,
    organization: { id: "org_1", name: "Acme" },
    current: { id: "org_1", name: "Acme" },
    organizations: [],
    canManageBilling: true,
  } as Me;

  async function pane(shapes: Shape[] | undefined) {
    const cache = new QueryClient({
      defaultOptions: { queries: { retry: false, refetchOnMount: false } },
    });
    cache.setQueryData(getMeQueryKey(), ME);
    cache.setQueryData(getReadSubscriptionQueryKey("org_1"), PLAN);
    cache.setQueryData(getListUsersQueryKey(), [KEVIN]);
    cache.setQueryData(getListInvitationsQueryKey(), []);
    if (shapes) cache.setQueryData(getListShapesQueryKey(), shapes);
    const { Billing } = await import("./Billing");
    return renderToStaticMarkup(
      <QueryClientProvider client={cache}>
        <Billing />
      </QueryClientProvider>,
    );
  }

  /**
   * **`From`, and the class the floor belongs to.** The figure stands for
   * four shapes, so it is a floor and wears `From`; the name says which of
   * them it is, which is the sentence-free way to stop a lone figure being
   * a number with nothing attached to it.
   */
  it("names the cheapest class beside its floor", async () => {
    const html = readable(await pane(CATALOGUE));
    expect(html).toContain("Linux x86 Small EU");
    expect(html).toContain("From $11.68/mo");
  });

  /**
   * **The monthly figure alone, and that is `perHourAndMonth`'s documented
   * rule.** This pane answers *what does this cost me*; there is nothing on
   * it to compare against, and a lone rate is a figure that then needs a
   * sentence.
   */
  it("draws no hourly rate, because nothing here is being chosen", async () => {
    /* On the text and not the markup: an icon's path data is full of
       `h` commands, and a negative assertion that matches one of those is
       a test that cannot fail for the reason it was written. */
    const text = readable(await pane(CATALOGUE));
    expect(text).not.toContain("/h");
    expect(text).toContain("/mo");
  });

  /**
   * **`A_MONTH` is a caption under a headline figure and stays.** It is not
   * an inline price, so the `/mo` rule does not reach it. Pinned so that a
   * later tidy-up does not "fix" it.
   */
  it("keeps a month as the caption under the total", async () => {
    const html = await pane(CATALOGUE);
    const { A_MONTH } = await import("./billing-copy");
    expect(html).toContain(A_MONTH);
  });

  /** No catalogue, no row — every deployment with no supplier. */
  it("draws no machines row where there is no catalogue", async () => {
    expect(await pane(undefined)).not.toContain('data-testid="plan-machines-cloud"');
  });
});
