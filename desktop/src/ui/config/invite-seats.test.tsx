/**
 * What the seat adds to the invitation sheet, and what it costs the sheet
 * that ships.
 *
 * ## The regression that would be worst
 *
 * **A self-hoster must see no change at all.** Almost every Firetower is
 * self-hosted, there is no subscription to read, and a strip or a changed
 * word on the one sheet an administrator uses every week would be the
 * billing feature leaking onto installations that have no billing. So the
 * first test here is negative and specific: no strip, no money row, and the
 * submit says the word it has always said — with all five of the sheet's
 * shipped `data-testid`s still in place.
 *
 * ## And the one it exists for
 *
 * **It offers rather than refuses, and it offers before anybody types.** The
 * sheet knows the seat count when it opens, so the cost is on screen above
 * the address field rather than arriving as a refusal after it. Sending
 * somebody to a billing page to do arithmetic before a colleague can start
 * work is friction in the wrong place.
 *
 * `renderToStaticMarkup`, so what is asserted is what the sheet draws before
 * any effect has run — which is a real state: the quote is in flight, the
 * submit is disabled, and `invite-seat-settling` holds the slot.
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
import * as invite from "./invite-copy";
import * as billing from "./billing-copy";

const ORG = "org_1";

const KEVIN: User = {
  id: "u_kevin",
  username: "Kevin Piacentini",
  slug: "kevin",
  email: "kevin@acme.com",
  role: "admin",
  orgId: ORG,
  mustChangePassword: false,
  disabled: false,
};
const ANA: User = { ...KEVIN, id: "u_ana", username: "Ana Moreau", role: "member" };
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

async function sheet({
  seats,
  sells = true,
}: {
  seats: number;
  /** False is every self-hosted Firetower, which is almost all of them. */
  sells?: boolean;
}) {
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
     subscription anyway is only visible if the answer is sitting in the
     cache waiting to be drawn. */
  cache.setQueryData(getReadSubscriptionQueryKey(ORG), plan(seats));
  cache.setQueryData(getListUsersQueryKey(), [KEVIN, ANA]);
  cache.setQueryData(getListInvitationsQueryKey(), [SAM]);
  const { Invite } = await import("./Invite");
  return renderToStaticMarkup(
    <QueryClientProvider client={cache}>
      <Invite onClose={() => {}} onInvited={() => {}} />
    </QueryClientProvider>,
  );
}

describe("a self-hosted Firetower sees the sheet that ships", () => {
  /**
   * **No strip, no money row, no changed word.** The whole of what this
   * release costs a deployment with no billing.
   */
  it("draws nothing new", async () => {
    const html = await sheet({ seats: 5, sells: false });
    expect(html).not.toContain('data-testid="invite-seats"');
    expect(html).not.toContain('data-testid="invite-seat-strip"');
    expect(html).not.toContain('data-testid="invite-seat-cost"');
    expect(html).not.toContain(billing.ADD_AND_INVITE);
    expect(html).not.toContain(billing.SEATS);
    expect(html).toContain(invite.INVITE_ACTION);
  });

  /** And every id it published is still published. */
  it("keeps all five of the shipped ids", async () => {
    const html = await sheet({ seats: 5, sells: false });
    for (const id of [
      "invite-sheet",
      "invite-email",
      "invite-role",
      "invite-cancel",
      "invite-submit",
    ]) {
      expect(html, `${id} went missing`).toContain(`data-testid="${id}"`);
    }
  });
});

describe("the strip, which says the seat is spent without a word", () => {
  /**
   * **The first child of the form, above Email**, so it is read before the
   * submit rather than under it.
   */
  it("draws one mark per seat, above the address field", async () => {
    const html = await sheet({ seats: 5 });
    expect(html).toContain('data-testid="invite-seats"');
    expect(html).toContain('data-testid="invite-seat-strip"');
    expect(html.indexOf('data-testid="invite-seats"')).toBeLessThan(
      html.indexOf('data-testid="invite-email"'),
    );
    /* Two members and one invitation held; the solid mark is the seat this
       sheet is about to fill; one dashed mark is what is left after it. */
    expect(html).toContain('data-testid="invite-seat-taking"');
    expect(html).toContain('data-testid="invite-seat-free-0"');
    expect(html).not.toContain('data-testid="invite-seat-free-1"');
  });

  /**
   * **`role="img"` with a label, and every mark hidden.** A row of discs
   * reads as nothing at all aloud, so the label is the one place this design
   * states the count and the consequence in words.
   */
  it("says the count aloud, because the drawing cannot", async () => {
    const html = await sheet({ seats: 5 });
    expect(html).toContain('role="img"');
    expect(html).toContain(`aria-label="${billing.freeOfSeats(2, 5)} ${billing.TAKES_ONE}"`);
    /* And it is not in the tab order: there is nothing to do to it. */
    expect(html).not.toMatch(/class="seatline"[^>]*tabindex/i);
  });

  /**
   * **The last free seat, and nothing announces it.** No dashed mark after
   * the solid one is the whole of how the sheet says this is the last.
   */
  it("announces the last free seat with an absence", async () => {
    const html = await sheet({ seats: 4 });
    expect(html).not.toContain('data-testid="invite-seat-free-0"');
    expect(html).toContain('data-testid="invite-seat-taking"');
    expect(html).not.toContain("last seat");
    expect(html.toLowerCase()).not.toContain("this is your last");
  });

  /**
   * **The count is the drawing.** The sentence the house rule exists to not
   * write is named here because it is the obvious thing to reach for.
   */
  it("never counts the seats in visible words", async () => {
    const html = await sheet({ seats: 5 });
    expect(html).not.toContain("leaving 2");
    expect(html).not.toContain("will use one of your");
    /* It survives as the strip's label, where there is nothing to see. */
    expect(html).toContain(billing.freeOfSeats(2, 5));
  });
});

describe("when no seat is free it offers rather than refuses", () => {
  /**
   * **The mark is appended past the end** — the seat the money row
   * underneath is buying — and the submit says both acts.
   */
  it("says what it will do, in five words, before anybody types", async () => {
    const html = await sheet({ seats: 3 });
    expect(html).toContain(billing.ADD_AND_INVITE);
    expect(html).not.toContain('data-testid="invite-seat-free-0"');
    expect(html).toContain('data-testid="invite-seat-taking"');
  });

  /**
   * **The quote is in flight and the submit is disabled**, because nobody
   * presses a button to spend money whose figure has not arrived.
   */
  it("holds the slot while the figure is coming", async () => {
    const html = await sheet({ seats: 3 });
    expect(html).toContain('data-testid="invite-seat-settling"');
    expect(html).toMatch(/data-testid="invite-submit"[^>]*disabled/);
  });

  /** And the strip says the consequence aloud, in the other direction. */
  it("tells a screen reader the invitation adds one", async () => {
    const html = await sheet({ seats: 3 });
    expect(html).toContain(`aria-label="${billing.freeOfSeats(0, 3)} ${billing.ADDS_ONE}"`);
  });

  /**
   * **None of the sentences the copy bar refuses.** Every one of these was
   * drafted on a screen in the approved design and is said nowhere.
   */
  it("explains nothing it can show", async () => {
    const html = (await sheet({ seats: 3 })).toLowerCase();
    for (const cut of [
      "you won't be charged until",
      "changes take effect immediately",
      "firetower never stores your card",
      "seats are billed monthly",
      "an available seat is",
    ]) {
      expect(html, `the sheet says "${cut}"`).not.toContain(cut);
    }
  });
});
