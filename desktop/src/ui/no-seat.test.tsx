/**
 * The door, for somebody signed in with no seat.
 *
 * ## It is built and it is not yet reachable
 *
 * **Nothing routes to this today, and that is a stated gap rather than an
 * oversight.** The write-side gate is atomic and covers every path that
 * creates a holder — `invitations::invite` and `accounts::create_user`, both
 * under one lock, both counting `members + outstanding invitations` — so
 * `held ≤ seats` holds by construction and no member is ever on the wrong
 * side of it. What the approved design names as the last line is a check at
 * **sign-in**, and that is the one piece of §10.4 not built: it needs a rule
 * for *which* member loses a seat when a count and a membership list
 * disagree, the design does not give one, and inventing it risks locking out
 * a paying customer for a state the write gate makes unreachable. The
 * hand-back carries the decision.
 *
 * So the screen is here, with its two strings and its two ids, drawn the day
 * something provisions a membership outside the gate — a directory, most
 * likely. A door built after the state it answers for is a door somebody
 * writes under pressure.
 *
 * ## An offer needs somebody who can accept it
 *
 * Which is the whole reason this one refuses where the other two offer. The
 * administrator inviting can spend the organisation's money; the person
 * signing in cannot, and has no way to see the bill. So the way forward is a
 * **person** rather than a screen.
 */
import { describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { NoSeat } from "~/ui/NoSeat";
import * as copy from "~/ui/config/billing-copy";

function door() {
  const cache = new QueryClient({
    defaultOptions: { queries: { retry: false, refetchOnMount: false } },
  });
  return renderToStaticMarkup(
    <QueryClientProvider client={cache}>
      <NoSeat org="Acme" onSignOut={() => {}} />
    </QueryClientProvider>,
  );
}

describe("the one hard stop in this design", () => {
  /** States the fact, names the organisation, blames nobody. */
  it("says what is true and asks a person to fix it", () => {
    const html = door();
    expect(html).toContain('data-testid="no-seat"');
    expect(html).toContain(copy.noSeatAt("Acme"));
    expect(html).toContain("Acme has no seat free");
    expect(html).toContain(copy.ASK_FOR_A_SEAT);
  });

  /**
   * **Sign out is the only control on the surface.** There is nothing else
   * this reader can press that would do anything — no buy flow, because they
   * cannot spend their employer's money, and no billing pane, because they
   * cannot reach it.
   */
  it("offers one control, and it is the only one that would work", () => {
    const html = door();
    expect(html).toContain('data-testid="no-seat-signout"');
    expect(html).toContain(copy.SIGN_OUT);
    expect(html.match(/<button/g), "a second control appeared").toHaveLength(1);
  });

  /**
   * **It explains nothing.** Not what a seat is, not why there is none, not
   * what it costs — none of which this reader can act on, and all of which
   * would be the product explaining its billing to somebody who has no part
   * in it.
   */
  it("explains neither seats nor money", () => {
    const html = door().toLowerCase();
    for (const said of ["$", "per seat", "subscription", "upgrade", "billing", "contact support"]) {
      expect(html, `the door says "${said}"`).not.toContain(said);
    }
  });

  /** `NoOrganisation`'s card, so the two read as the same kind of screen. */
  it("is the card the other door already uses", () => {
    expect(door()).toContain('class="first"');
    expect(door()).toContain('class="card"');
  });
});
