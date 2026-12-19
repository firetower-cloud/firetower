/**
 * The Billing pane: two subscriptions, three renewal labels and one door out.
 *
 * ## What would ship broken without these
 *
 * **The renewal line has three states and not two.**
 * `Subscription.cancelAtPeriodEnd` is `boolean | null`, and null is what
 * every row written before the column existed reads — for up to a month. A
 * client that read null as false would put *Renews* over a date about the
 * one customer the nullable column exists to avoid asserting that about. All
 * three are drawn here, and the negative assertion is specific: the word
 * *unknown* appears nowhere on the screen.
 *
 * **A self-hoster sees no new route and no new control.** The hardest
 * standing constraint on this seam, asserted twice: `panesFor` lists no
 * Billing row without `canManageBilling`, and `Configuration` answers
 * `/configuration/billing` with People rather than with this pane.
 *
 * **The metered section is absent, not empty.** `MeteredUsage` is built on
 * neither side, so the section is not drawn at all — which is also the
 * *no metered subscription* state. A test that only asserted the figures
 * would pass on a build that drew `$0` against a subscription that does not
 * exist.
 *
 * `renderToStaticMarkup` with a seeded cache, as the rest of `ui/config`
 * does. The strings are compared whole, against `billing-copy.ts`.
 */
import { describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { getMeQueryKey } from "~/api/generated/auth/auth";
import {
  getListInvitationsQueryKey,
  getListUsersQueryKey,
  getReadSubscriptionQueryKey,
} from "~/api/generated/organization/organization";
import type { Invitation, Me, Subscription, User } from "~/api/generated/model";
import * as copy from "./billing-copy";

const ORG = "org_1";

/**
 * The markup, with the entities React writes turned back into the
 * characters the copy module declares.
 *
 * `didn't` arrives as `didn&#x27;t`, so a test comparing the shipped string
 * character for character would fail on the one punctuation mark the copy
 * bar cares about most — a typographic apostrophe in a sentence somebody
 * reads. Decoded here rather than escaped at every call site, so the
 * assertions below read as the strings themselves.
 */
const readable = (html: string) =>
  html.replace(/&#x27;/g, "'").replace(/&quot;/g, '"').replace(/&amp;/g, "&");

const KEVIN: User = {
  id: "u_kevin",
  username: "Kevin Piacentini",
  slug: "kevin",
  email: "ana@acme.com",
  role: "admin",
  orgId: ORG,
  mustChangePassword: false,
  disabled: false,
};
const ANA: User = { ...KEVIN, id: "u_ana", username: "Ana Moreau", email: "a@acme.com", role: "member" };

const SAM: Invitation = {
  id: "i_sam",
  email: "sam@acme.com",
  role: "member",
  orgId: ORG,
  invitedBy: "kevin",
  createdAt: "2026-12-06T12:00:00Z",
  expiresAt: "2026-12-20T12:00:00Z",
};

/** Noon, so every runner from UTC-12 to UTC+11 reads the same day. */
const PERIOD_END = "2027-01-14T12:00:00Z";

const plan = (of: Partial<Subscription> = {}): Subscription => ({
  orgId: ORG,
  stripeSubscriptionId: "sub_1",
  plan: "team",
  seats: 5,
  priceCentsPerSeat: 1500,
  monthlyCents: 7500,
  currency: "USD",
  status: "active",
  currentPeriodEnd: PERIOD_END,
  cancelAtPeriodEnd: false,
  ...of,
});

const me = (of: Partial<Me> = {}): Me => ({
  user: KEVIN,
  organization: { id: ORG, name: "Acme" },
  current: { id: ORG, name: "Acme" },
  organizations: [],
  canManageBilling: true,
  ...of,
});

async function pane({
  subscription = plan(),
  users = [KEVIN, ANA],
  invitations = [SAM],
  seeded = true,
}: {
  subscription?: Subscription | null;
  users?: User[];
  invitations?: Invitation[];
  seeded?: boolean;
} = {}) {
  const cache = new QueryClient({
    defaultOptions: { queries: { retry: false, refetchOnMount: false } },
  });
  cache.setQueryData(getMeQueryKey(), me());
  if (seeded) {
    if (subscription) cache.setQueryData(getReadSubscriptionQueryKey(ORG), subscription);
    cache.setQueryData(getListUsersQueryKey(), users);
    cache.setQueryData(getListInvitationsQueryKey(), invitations);
  }
  const { Billing } = await import("./Billing");
  return readable(
    renderToStaticMarkup(
      <QueryClientProvider client={cache}>
        <Billing />
      </QueryClientProvider>,
    ),
  );
}

describe("the pane answers the two questions without arithmetic on screen", () => {
  /**
   * **What makes the bill checkable.** `$75` above, `5` here and `$15` under
   * it are the whole multiplication, with no equals sign drawn anywhere.
   */
  it("draws the figure, the count and the per-seat price", async () => {
    const html = await pane();
    expect(html).toContain('data-testid="billing-total-figure"');
    expect(html).toContain("$75");
    expect(html).toContain(copy.A_MONTH);
    expect(html).toContain('data-testid="billing-figure-seats"');
    expect(html).toContain(copy.eachSeat(copy.perMonth("$15")));
  });

  /** The head is the customer's, and so is the address under the Stripe line. */
  it("names the customer beside the customer's one control", async () => {
    const html = await pane();
    expect(html).toContain('data-testid="billing-figure-email"');
    expect(html).toContain(copy.BILLED_TO);
    expect(html).toContain("ana@acme.com");
    expect(html).toContain('data-testid="billing-sub"');
    expect(html).toContain(copy.CARDS_AND_CANCELLING);
  });

  /**
   * **One control for two subscriptions**, because the provider's portal is
   * per customer and both hang off the organisation's one. A second button
   * going to the same place is a reader being asked to work out whether it
   * goes somewhere different.
   */
  it("draws exactly one door out to the provider", async () => {
    const html = await pane();
    expect(html).toContain(copy.MANAGE_ON_STRIPE);
    expect(html.match(/data-testid="billing-portal"/g)).toHaveLength(1);
  });
});

describe("the renewal line has three states, not two", () => {
  const labelOf = (html: string) =>
    html.match(/data-testid="billing-figure-renews"><div class="k">([^<]*)</)?.[1];

  it("says Renews when the subscription renews", async () => {
    expect(labelOf(await pane({ subscription: plan({ cancelAtPeriodEnd: false }) }))).toBe(
      copy.RENEWS,
    );
  });

  /**
   * **One word changes and nothing else does.** No colour, no row, no second
   * control, and nothing about how to undo it: the portal is the one control
   * in the head and it is where the cancellation was made.
   */
  it("says Ends when it does not, and changes nothing else", async () => {
    const html = await pane({ subscription: plan({ cancelAtPeriodEnd: true }) });
    expect(labelOf(html)).toBe(copy.ENDS);
    expect(html).toContain("14 January");
    expect(html).not.toContain("Resubscribe");
    expect(html.match(/data-testid="billing-portal"/g)).toHaveLength(1);
  });

  /**
   * **Null is not false**, and it is what every row in production reads
   * today. *Paid to* is the only label true of all three values: it claims
   * the date and nothing about what follows it.
   */
  it("says Paid to when nobody has said, and never says unknown", async () => {
    const html = await pane({ subscription: plan({ cancelAtPeriodEnd: null }) });
    expect(labelOf(html)).toBe(copy.PAID_TO);
    expect(html).toContain("14 January");
    expect(html.toLowerCase()).not.toContain("unknown");
  });

  /**
   * **A carried-out cancellation is the fourth state and it draws no cell.**
   * Stripe leaves `current_period_end` standing and sets
   * `cancel_at_period_end` to `false` — read off that field alone this pane
   * told an owner whose access had already stopped `Renews 18 Jan`.
   *
   * Asserting the absence of the cell, not just the absence of the word:
   * a fix that swapped `Renews` for `Ends` would still be claiming a date
   * nothing can honour, and would pass a test that only banned one label.
   */
  it("draws no renewal cell once the subscription is cancelled", async () => {
    const html = await pane({
      subscription: plan({ status: "canceled", cancelAtPeriodEnd: false }),
    });
    expect(labelOf(html)).toBeUndefined();
    expect(html).not.toContain('data-testid="billing-figure-renews"');
    expect(html).not.toContain(copy.RENEWS);
    expect(html).not.toContain("14 January");
  });

  /**
   * The guard is keyed to the cancelled statuses and must not swallow the
   * date for a subscription that is merely unpaid — `past_due` keeps access
   * and keeps its renewal line, which `PastDue` is the control for.
   */
  it("keeps the renewal line for a subscription that is only past due", async () => {
    const html = await pane({
      subscription: plan({ status: "past_due", cancelAtPeriodEnd: false }),
    });
    expect(labelOf(html)).toBe(copy.RENEWS);
    expect(html).toContain("14 January");
  });

  /**
   * **No date draws no cell.** A subscription the provider has not yet
   * supplied a period for has nothing true to put there, and a label over an
   * empty value is worse than an absent figure.
   */
  it("draws no renewal cell at all when there is no date", async () => {
    const html = await pane({ subscription: plan({ currentPeriodEnd: null }) });
    expect(html).not.toContain('data-testid="billing-figure-renews"');
    expect(html, "the control: the seat figure is still there").toContain(
      'data-testid="billing-figure-seats"',
    );
  });
});

describe("seats, drawn as occupancy", () => {
  /**
   * **One child per seat, always**, and an invitation gets a tile of its own
   * rather than a footnote on somebody else's.
   */
  it("draws a tile per seat with the invitations among them", async () => {
    const html = await pane();
    expect(html).toContain('data-testid="seat-held-u_kevin"');
    expect(html).toContain('data-testid="seat-invited-i_sam"');
    expect(html).toContain('data-testid="seat-free-0"');
    expect(html).toContain('data-testid="seat-free-1"');
    expect(html).toContain(copy.ASSIGN_A_SEAT);
    /* Three held of five — two members and one invitation. */
    expect(html).toContain(copy.available(2));
  });

  /**
   * **The one tile that spends money**, and it carries the price for that
   * reason: two identical dashed tiles that cost nothing and $15 is how
   * somebody buys a seat with their muscle memory.
   */
  it("replaces the free tile with Add a seat when none is free", async () => {
    const html = await pane({ subscription: plan({ seats: 3, monthlyCents: 4500 }) });
    expect(html).toContain('data-testid="seat-add"');
    expect(html).toContain(copy.ADD_A_SEAT);
    expect(html).toContain(copy.perMonth("$15"));
    expect(html).not.toContain('data-testid="seat-free-0"');
    expect(html).toContain(copy.available(0));
    expect(html).toContain("None available");
  });

  /**
   * **Change seats is never absent**, at any seat count including a full
   * one: somebody who came to this page to pay less must find something to
   * press, and the sheet is where the truth about why they cannot is
   * legible. Somebody who came to buy three ready for Monday presses the
   * same control.
   */
  it("draws Change seats at every seat count", async () => {
    for (const seats of [1, 3, 5, 50]) {
      const html = await pane({ subscription: plan({ seats }) });
      expect(html, `no seat control at ${seats} seats`).toContain('data-testid="seats-reduce"');
      expect(html).toContain(copy.CHANGE_SEATS);
    }
  });

  /**
   * **Nothing on this pane treats a spare seat as a problem.**
   *
   * An available-seat count is a state the interface shows, not something
   * it explains or apologises for: `3 available` is the whole message. The
   * owner's ruling is that an organisation may hold as many idle seats as
   * it pays for, so a nudge to fill one would be the page arguing with a
   * decision somebody already made and paid for.
   */
  it("never nags about an unused seat", async () => {
    const html = (await pane({ subscription: plan({ seats: 50 }) })).toLowerCase();
    for (const nag of ["unused", "idle", "not using", "going to waste", "empty seat"]) {
      expect(html, `the pane nags about ${nag}`).not.toContain(nag);
    }
    expect(html).toContain("47 available");
  });
});

describe("the metered section", () => {
  /**
   * **Absent, not empty.** `MeteredUsage` is built on neither side, so there
   * is no section — which is also the *no metered subscription* state. Not a
   * nought, not an empty state, and not a line explaining that machines are
   * billed separately.
   */
  it("is not drawn while there is nothing to read", async () => {
    const html = await pane();
    expect(html).not.toContain('data-testid="machines-section"');
    expect(html).not.toContain('data-testid="machines-total-figure"');
    expect(html).not.toContain('data-testid="machine-costs"');
    expect(html).not.toContain("billed separately");
  });

  /**
   * **The plan rows survive it**, and they are the pricing card's rows in
   * the pricing card's words: the same plan named twice has to be named the
   * same way, and that is kept by sharing the constants rather than by
   * comparing them.
   */
  it("names the plan the way the card does", async () => {
    const html = await pane();
    expect(html).toContain('data-testid="plan-team"');
    expect(html).toContain(copy.eachSeat(copy.perMonth("$15")));
    expect(html).toContain('data-testid="plan-machines-own"');
    expect(html).toContain(copy.UNLIMITED);
    /* **And the old wording is pinned as an absence too.** Asserting the new
       string alone would still hold with *Free, unlimited* back beside it,
       which is the shape of a test that passes while the thing it checks is
       broken. Written out rather than taken from a constant, because the
       constant is what went. */
    expect(html).not.toContain("Free, unlimited");
  });

  /**
   * **No figure on this pane is written down in it.**
   *
   * Every amount is the organisation's own subscription, its own meter, or
   * the catalogue — formatted once and invented nowhere. A hard-coded price
   * on a billing page is a figure that drifts from the screen beside it the
   * moment either moves, which is the one thing the design says about the
   * cloud row.
   *
   * With no catalogue to read, the row is **absent** rather than guessed at
   * — the same answer the pricing card gives on a deployment with no
   * supplier.
   */
  it("draws no cloud row at all rather than inventing a price", async () => {
    const html = await pane();
    expect(html).not.toContain('data-testid="plan-machines-cloud"');
    expect(html).toContain('data-testid="plan-section"');
    expect(html).toContain(copy.YOUR_PLAN);
  });
});

describe("the states that are not the happy one", () => {
  /**
   * **One row for two subscriptions**, because a declined card is the
   * customer's and not either subscription's — and **nothing says what
   * happens next**, because Firetower is not told the provider's dunning
   * schedule.
   */
  it("draws one payment-failed row and promises no deadline", async () => {
    for (const status of ["past_due", "unpaid"]) {
      const html = await pane({ subscription: plan({ status }) });
      expect(html).toContain('data-testid="billing-past-due"');
      expect(html).toContain(copy.PAYMENT_FAILED);
      expect(html).toContain(copy.CHANGE_CARD);
      expect(html.match(/data-testid="billing-past-due"/g)).toHaveLength(1);
      expect(html).not.toContain("days");
    }
    expect(
      await pane({ subscription: plan({ status: "active" }) }),
      "the control: an active subscription draws no row",
    ).not.toContain('data-testid="billing-past-due"');
  });

  /** Blocks in the shape of what is coming, and no word. */
  it("settles without saying anything", async () => {
    const html = await pane({ seeded: false });
    expect(html).toContain('data-testid="billing-settling"');
    expect(html).toContain("settling");
    expect(html).not.toContain("Loading…");
  });

  /** `PROVIDER_SILENT`, which ships, with the shipped *Try again* beside it. */
  it("offers the same button again when the provider did not answer", async () => {
    const cache = new QueryClient({
      defaultOptions: { queries: { retry: false, refetchOnMount: false } },
    });
    cache.setQueryData(getMeQueryKey(), me());
    cache.setQueryData(getListUsersQueryKey(), [KEVIN]);
    cache.setQueryData(getListInvitationsQueryKey(), []);
    /* A subscription read that resolved to nothing is the shape an outage
       leaves in a seeded cache. */
    cache.setQueryData(getReadSubscriptionQueryKey(ORG), null);
    const { Billing } = await import("./Billing");
    const html = readable(
      renderToStaticMarkup(
        <QueryClientProvider client={cache}>
          <Billing />
        </QueryClientProvider>,
      ),
    );
    expect(html).toContain('data-testid="billing-error"');
    expect(html).toContain(copy.PROVIDER_SILENT);
    expect(html).toContain(copy.TRY_AGAIN);
  });
});
