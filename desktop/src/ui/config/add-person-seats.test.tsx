/**
 * The add-a-person door offers a seat rather than refusing one.
 *
 * ## Why this door at all
 *
 * **It is the same act with the same cost.** Inviting somebody and adding
 * them directly both end in a membership and both spend a seat, so §7 of the
 * approved design has both doors offer. A door that said *"No seat is free.
 * Add one and try again."* where it could sell the seat on the spot is the
 * product telling somebody no at the moment they were willing to pay, which
 * is the thing the owner's ruling refuses: *"never prevent users from
 * paying."*
 *
 * **The gate is untouched.** `accounts::create_user` takes the same
 * `Allowance` and calls the same `billing::seats::take` inside the
 * transaction that writes the membership. What is added here is the offer,
 * and the refusal stays as the fallback for a seat that genuinely cannot be
 * sold.
 *
 * ## The string is not the artifact's
 *
 * §7 describes the behaviour and §8 gives no string, because the artifact
 * took the two doors for one component. `billing-copy.PAY_AND_ADD` is
 * written to §7 rather than copied from §8, and the reasoning is beside it.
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
import * as billing from "./billing-copy";

const ORG = "org_1";

const KEVIN: User = {
  id: "u_kevin",
  username: "kevin",
  slug: "kevin",
  email: "kevin@acme.com",
  role: "admin",
  orgId: ORG,
  mustChangePassword: false,
  disabled: false,
};
const ANA: User = { ...KEVIN, id: "u_ana", username: "ana", role: "member" };
const SAM: Invitation = {
  id: "i_sam",
  email: "sam@acme.com",
  role: "member",
  orgId: ORG,
  invitedBy: "kevin",
  createdAt: "2026-12-06T12:00:00Z",
  expiresAt: "2026-12-20T12:00:00Z",
};

const plan = (seats: number): Subscription => ({
  orgId: ORG,
  stripeSubscriptionId: "sub_1",
  plan: "team",
  seats,
  priceCentsPerSeat: 1500,
  monthlyCents: seats * 1500,
  currency: "USD",
  status: "active",
  currentPeriodEnd: "2027-01-14T12:00:00Z",
  cancelAtPeriodEnd: false,
});

async function sheet({ seats, sells = true }: { seats: number; sells?: boolean }) {
  const cache = new QueryClient({
    defaultOptions: { queries: { retry: false, refetchOnMount: false } },
  });
  const me: Me = {
    user: KEVIN,
    organization: { id: ORG, name: "Acme" },
    current: { id: ORG, name: "Acme" },
    organizations: [],
    canManageBilling: sells,
  };
  cache.setQueryData(getMeQueryKey(), me);
  /* **Seeded whether or not the deployment sells.** A sheet that read the
     subscription anyway is only visible if the answer is waiting for it. */
  cache.setQueryData(getReadSubscriptionQueryKey(ORG), plan(seats));
  cache.setQueryData(getListUsersQueryKey(), [KEVIN, ANA]);
  cache.setQueryData(getListInvitationsQueryKey(), [SAM]);
  const { AddPerson } = await import("./AddPerson");
  return renderToStaticMarkup(
    <QueryClientProvider client={cache}>
      <AddPerson onClose={() => {}} onAdded={() => {}} />
    </QueryClientProvider>,
  );
}

describe("a self-hosted Firetower sees the sheet that ships", () => {
  /** No strip, no money row, no changed word — the whole of what this
   *  release costs a deployment with no billing. */
  it("draws nothing new", async () => {
    const html = await sheet({ seats: 3, sells: false });
    expect(html).not.toContain('data-testid="invite-seats"');
    expect(html).not.toContain('data-testid="add-person-seat-cost"');
    expect(html).not.toContain(billing.PAY_AND_ADD);
    expect(html).toContain(">Add</button>");
  });
});

describe("where there is a seat free, nothing is bought", () => {
  it("keeps the shipped word on the submit", async () => {
    const html = await sheet({ seats: 5 });
    expect(html).toContain(">Add</button>");
    expect(html).not.toContain(billing.PAY_AND_ADD);
    expect(html).not.toContain('data-testid="add-person-seat-cost"');
    /* The strip is still drawn: sending somebody in spends a seat whether or
       not one has to be bought, and that is what the marks say. */
    expect(html).toContain('data-testid="invite-seat-strip"');
    expect(html).toContain('data-testid="invite-seat-taking"');
  });
});

describe("where none is free, it offers", () => {
  /**
   * **The submit names both acts and that money moves now.** `Add a seat and
   * add` doubles the verb, so the purchase takes `payFor`'s own *Pay for* —
   * the words this feature already uses on the one other control that
   * charges a card on press.
   */
  it("says what it will do, before anybody types", async () => {
    const html = await sheet({ seats: 3 });
    expect(html).toContain(billing.PAY_AND_ADD);
    expect(html).toContain("Pay for a seat and add");
    expect(html).not.toContain(">Add</button>");
  });

  /** The mark is appended past the end — the seat the money row is buying. */
  it("draws the seat it is about to buy", async () => {
    const html = await sheet({ seats: 3 });
    expect(html).toContain('data-testid="invite-seat-taking"');
    expect(html).not.toContain('data-testid="invite-seat-free-0"');
  });

  /** Nobody presses a button to spend money whose figure has not arrived. */
  it("holds the slot and the submit while the figure is coming", async () => {
    const html = await sheet({ seats: 3 });
    expect(html).toContain('data-testid="add-person-seat-settling"');
    expect(html).toMatch(/data-testid="add-person-submit"[^>]*disabled/);
  });

  /**
   * **No sentence explaining any of it.** Not what a seat is, not why none
   * is free, not what happens next. The price and the verb are the
   * explanation, and the refusal is not drawn where the offer is.
   */
  it("explains nothing it can show", async () => {
    const html = (await sheet({ seats: 3 })).toLowerCase();
    expect(html).not.toContain("no seat is free");
    for (const cut of ["unused", "you have run out", "upgrade", "what is a seat", "will be charged until"]) {
      expect(html, `the sheet says "${cut}"`).not.toContain(cut);
    }
  });
});
