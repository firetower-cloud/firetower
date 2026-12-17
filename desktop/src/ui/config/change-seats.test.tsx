/**
 * Moving a seat count either way, and the one thing that must never be
 * drawn backwards.
 *
 * ## The trap
 *
 * `preview.amountDueCents` comes back **negative** on a reduction. The far
 * side says so twice, once on the field and once on the route. A screen that
 * rendered it as a charge would tell somebody lowering their bill that money
 * is about to be taken from them — on a billing page, about their own card.
 *
 * So the sign is read in exactly one place, `billing-copy.amountDue`, and it
 * is tested as a function rather than through a render: there is no DOM in
 * this suite, and a pure decision tested purely is a decision a mutation
 * cannot slip past. The two sentences are built to each other's shape on
 * purpose — the same part-period, the same amount, opposite directions —
 * which is why the verb has to be the thing that tells them apart and not a
 * minus sign somebody can miss.
 *
 * ## And the floor
 *
 * The sheet's floor is `held`, so a seat with an invitation out cannot be
 * released any more than one with a person in it. **No sentence explains the
 * dead control**: the grid shrinking to a row of faces is the
 * demonstration, and what appears instead is a way forward.
 */
import { describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import type { Invitation, Subscription, User } from "~/api/generated/model";
import * as copy from "./billing-copy";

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

async function sheet(seats: number) {
  const cache = new QueryClient({
    defaultOptions: { queries: { retry: false, refetchOnMount: false } },
  });
  const { ChangeSeats } = await import("./ChangeSeats");
  return renderToStaticMarkup(
    <QueryClientProvider client={cache}>
      <ChangeSeats
        orgId={ORG}
        plan={plan(seats)}
        users={[KEVIN, ANA]}
        invitations={[SAM]}
        onClose={() => {}}
        onChanged={() => {}}
      />
    </QueryClientProvider>,
  );
}

describe("a reduction is a credit and is never drawn as a charge", () => {
  /**
   * **The one assertion this whole sheet exists to make true.** Negative in,
   * *credited* out, and the figure positive.
   */
  it("says credited, to the next invoice, with a positive figure", () => {
    expect(copy.amountDue(-1403, "USD")).toBe("$14.03 is credited to your next invoice.");
  });

  /**
   * **The same part-period, the same amount, opposite directions.** Adding
   * one seat charges $14.03 and giving one back credits $14.03: the verb is
   * the only thing that tells them apart.
   */
  it("says charged today for the same figure the other way round", () => {
    expect(copy.amountDue(1403, "USD")).toBe("$14.03 is charged today.");
  });

  /** **Never a minus sign**, which is a glyph somebody can miss. */
  it("never draws a sign in front of an amount", () => {
    for (const cents of [-1403, -1, -100_000]) {
      const said = copy.amountDue(cents, "USD");
      expect(said, `${cents} drew a sign`).not.toContain("-");
      expect(said).not.toContain("−");
    }
  });

  /**
   * **…to your next invoice is kept long, deliberately.** Stripe applies a
   * downgrade proration to the balance rather than to the card, and four
   * words stop somebody waiting for money that is not coming.
   */
  it("names the destination, because it is not the card", () => {
    const said = copy.amountDue(-1403, "USD");
    expect(said).toContain("to your next invoice");
    expect(said).not.toContain("refund");
    expect(said).not.toContain("card");
  });

  /** Nought is not a credit. It is nothing moving, and it reads as a charge
   *  of nothing — which is the honest reading of a change that costs nought. */
  it("treats nought as a charge rather than a credit", () => {
    expect(copy.amountDue(0, "USD")).toBe("$0 is charged today.");
  });

  /** The currency travels with the amount, as it does everywhere else. */
  it("writes the currency the catalogue priced it in", () => {
    expect(copy.amountDue(-1403, "EUR")).toContain("14.03");
    expect(copy.amountDue(-1403, "EUR")).toContain("is credited to your next invoice.");
  });
});

describe("the sheet", () => {
  it("draws the stepper, the grid and the submit", async () => {
    const html = await sheet(5);
    expect(html).toContain('data-testid="reduce-seats-sheet"');
    expect(html).toContain('data-testid="reduce-less"');
    expect(html).toContain('data-testid="reduce-count"');
    expect(html).toContain('aria-live="polite"');
    expect(html).toContain('data-testid="reduce-more"');
    expect(html).toContain('data-testid="reduce-grid"');
    expect(html).toContain('data-testid="reduce-cancel"');
    expect(html).toContain('data-testid="reduce-submit"');
    expect(html).toContain(copy.reduceTo(5));
  });

  /**
   * **The floor is `held`**, which is members *plus* outstanding
   * invitations. Three held in three seats is a sheet that opens with **−**
   * already dead — and a build that counted only members would draw it
   * live, offering to release a seat somebody has been invited to.
   */
  it("opens at the floor when every seat is held, invitations included", async () => {
    const html = await sheet(3);
    expect(html).toMatch(/data-testid="reduce-less"[^>]*disabled/);
    expect(html).toContain('data-testid="reduce-floor"');
    expect(html).toContain(copy.REMOVE_SOMEBODY_IN_PEOPLE);
    expect(
      await sheet(5),
      "the control: with free seats the floor row is not drawn",
    ).not.toContain('data-testid="reduce-floor"');
  });

  /**
   * **No sentence narrates the dead control.** *"Only empty seats can be
   * released"* was written and cut: the grid shrinking to a row of faces is
   * the demonstration.
   */
  it("explains the floor with the grid rather than with a line", async () => {
    const html = await sheet(3);
    expect(html).not.toContain("Only empty seats");
    expect(html).not.toContain("cannot be released");
    expect(html).not.toContain("occupied");
  });

  /**
   * **+ is never disabled**, because the ceiling binds consumption and never
   * purchase. An organisation may hold more seats than it has people, by any
   * amount — the owner's ruling, and the product's own signup already works
   * that way. A sheet that stopped at the count it opened on would refuse
   * somebody who wants three ready for Monday.
   *
   * **And nothing invents a ceiling on this side.** The far side refuses
   * past its own `MAX_SEATS` and says so in its own sentence, which arrives
   * on the quote before anybody presses.
   */
  it("lets the count go up with no ceiling of its own", async () => {
    const html = await sheet(5);
    expect(html).not.toMatch(/data-testid="reduce-more"[^>]*disabled/);
    expect(html).toContain('data-testid="reduce-more"');
  });

  /**
   * **Nothing here treats a spare seat as a problem.** An idle seat is a
   * paid-for state rather than something to warn about or nudge away from.
   */
  it("never warns about a seat with nobody in it", async () => {
    const html = (await sheet(50)).toLowerCase();
    for (const nag of ["unused", "idle", "nobody", "not using", "going to waste"]) {
      expect(html, `the sheet nags about ${nag}`).not.toContain(nag);
    }
  });

  /**
   * **No sub-head.** Everything one could say — what reduces, how far, what
   * it is worth — is drawn below it as a control, a grid and a figure.
   */
  it("carries no sub-head", async () => {
    const html = await sheet(5);
    expect(html).toContain(copy.CHANGE_SEATS);
    expect(html).not.toContain("text-micro text-mute\">R");
  });
});
