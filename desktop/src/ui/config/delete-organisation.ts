/**
 * Who may delete an organisation, every sentence the screen says about it,
 * and where it leaves you.
 *
 * Three things in one file, for `organisation.ts`'s reason and
 * `machines-copy`'s: a rule written at the point a control is drawn is a rule
 * nobody can test and nobody can find again, and a set of sentences scattered
 * through a component is a set nobody can review as a set. The third is here
 * for `arrived`'s reason in `orgs.tsx` — what has to be true after an
 * organisation-shaped transition is asserted against a real `QueryClient`
 * rather than by driving a button there is no DOM to press.
 */
import type { QueryClient } from "@tanstack/react-query";
import { getMeQueryKey } from "~/api/generated/auth/auth";
import { navigate } from "~/shims/next-navigation";

/** An organisation as the switcher lists it. */
export type Named = { id: string; name: string } | null;

/** A membership, with what this person is in it. */
export type Held = { id: string; role: string };

/**
 * The organisation this person may delete from here, or nothing.
 *
 * **Three conditions, and each one is a different kind of no.** A deployment
 * that does not sell organisations has no such route at all; somebody who is
 * not an administrator of this one may not; and the installation's own
 * organisation may not be deleted by anybody, because `installation.org_id`
 * cascades and the deployment would come back up with nothing to be.
 *
 * `role` is read from the **membership**, not from the account. Somebody can
 * administer one organisation and be an ordinary member of another, which is
 * exactly the confusion a single `user.role` cannot hold — and getting it
 * wrong here draws a destroy button for somebody who is not entitled to it.
 */
export function deletableOrganisation({
  sellsOrganisations,
  current,
  installation,
  memberships,
}: {
  sellsOrganisations: boolean;
  /** The organisation this session is looking at. */
  current: Named;
  /** The organisation this Firetower *is*. */
  installation: Named;
  memberships: Held[];
}): { id: string; name: string } | null {
  if (!sellsOrganisations) return null;
  if (!current) return null;
  if (installation && installation.id === current.id) return null;
  const mine = memberships.find((m) => m.id === current.id);
  if (mine?.role !== "admin") return null;
  return { id: current.id, name: current.name };
}

/**
 * Every sentence this screen says.
 *
 * ## What the three notes carry, and why none of them is cut
 *
 * A destructive confirmation is where "fewer words" and "say what matters"
 * pull hardest against each other. Each line here is one fact somebody needs
 * before they can decide, and each would change the decision:
 *
 * - **what goes**, named concretely enough to recognise their own work in,
 *   and that there is no way back;
 * - **the money**, because the subscription ends and nothing comes back —
 *   somebody who expected a refund for the rest of the month has been told
 *   before they type rather than after;
 * - **what survives**, because the one thing an administrator will not
 *   predict is whether they are about to destroy a colleague's login.
 *
 * What is deliberately absent: any reassurance, any count of how serious
 * this is, and any explanation of why a word has to be typed. The field
 * carries that instruction as its placeholder, which is where `Confirm`'s
 * own note says it belongs.
 */
export const copy = {
  HEADING: "Delete organisation",

  /** Named concretely, so somebody can recognise their own work in the list. */
  WHAT_GOES:
    "Everything in it goes: workspaces, sessions and transcripts, agents and profiles, skills, connected repositories and machines, and every stored credential. There is no undo.",

  /**
   * The subscription ends at the moment of the delete and nothing is
   * refunded. Both halves are the server's actual behaviour — see
   * `BillingDriver::cancel_now` — and the second half is the one somebody
   * would otherwise find out about from an invoice.
   */
  THE_MONEY: "The subscription ends now. The rest of the month already paid for is not refunded.",

  /** The one outcome an administrator will not predict. */
  ACCOUNTS_STAY:
    "Sign-ins are not deleted. Anybody who was only in this organisation keeps their account.",

  /** Names which organisation, because somebody may be in several. */
  button: (name: string) => `Delete ${name}`,
  DELETING: "Deleting…",

  /**
   * The word that arms it. The product owner's, and the same gate destroying
   * a rented machine uses.
   */
  WORD: "DELETE",

  confirmTitle: (name: string) => `Delete ${name}?`,

  /**
   * **The dialog stands on its own.** Somebody may have scrolled past the
   * notes above, or arrived from a keyboard shortcut, so the two facts that
   * decide are repeated here — and only those two.
   */
  CONFIRM_BODY: "Everything in it goes and there is no undo. The subscription ends now and is not refunded.",

  CONFIRM_ACTION: "Delete organisation",
} as const;

/**
 * What this client does once the organisation is gone.
 *
 * **The address first.** Every pane under `#/configuration` belongs to an
 * organisation that has ceased to exist, and the one the control is drawn on
 * is the one somebody is standing on when they press it. Left there, the
 * owner of a cloud organisation got *"This Firetower is set up"* over an
 * **Open Firetower** button that went nowhere. The root is where `Gate` draws
 * `NoOrganisation`, which is the only screen that offers this person
 * anything: set one up, or wait for an invitation.
 *
 * It is not announced. Nothing says *your organisation was deleted* on the
 * way out — somebody who has just typed DELETE into a confirmation does not
 * need to be told what they did, and the screen they land on is already the
 * one that is true for them.
 *
 * ## Why `/auth/me` is re-read on its own before the rest
 *
 * `Gate` decides between the door and the wizard from two reads, and
 * invalidating the lot at once leaves no order between them. `/auth/me` is
 * what makes this account memberless; `GET /api/v1/setup` answers
 * `completed: false` to a memberless request — correctly, there is nothing
 * onboarded. Whichever lands first is what gets drawn, so a `/setup` that
 * answered while this client still believed in the membership is the setup
 * wizard, flashed on the way to the door.
 *
 * Settling `/auth/me` first closes that window rather than narrowing it:
 * `useGate` keeps `/setup` **disabled** while the account is memberless, so
 * once this resolves the blanket invalidation below cannot refetch it at all.
 * The cost is one extra `/auth/me`, on an action somebody performs once.
 */
export async function deleted(cache: QueryClient) {
  navigate("/");
  await cache.refetchQueries({ queryKey: getMeQueryKey() });
  /* **Everything, and this is the one place that is right.** `Name`
     invalidates two keys because one word moved; here every cached answer in
     the window is about an organisation that no longer exists. The session
     survives with nothing to look at, which is what `Gate` draws the
     no-organisation door for. */
  await cache.invalidateQueries();
}
