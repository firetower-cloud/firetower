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
 * ## What the four notes carry, and why none of them is cut
 *
 * A destructive confirmation is where "fewer words" and "say what matters"
 * pull hardest against each other. Each line here is one fact somebody needs
 * before they can decide, and each would change the decision:
 *
 * - **what goes**, named concretely enough to recognise their own work in,
 *   and that there is no way back;
 * - **the machines**, because this is the only control in Firetower that
 *   destroys a server at a supplier, and somebody who thinks they are
 *   deleting records is not expecting that;
 * - **the money**, because the button ends a subscription and moves an
 *   amount back to a card. It used to be here for the opposite reason —
 *   that an organisation still paying for anything could not be deleted at
 *   all — which is the deadlock this change closes;
 * - **what survives**, because the one thing an administrator will not
 *   predict is whether they are about to destroy a colleague's login.
 *
 * What is deliberately absent: any reassurance, any count of how serious
 * this is, and any explanation of why a word has to be typed. The field
 * carries that instruction as its placeholder, which is where `Confirm`'s
 * own note says it belongs. **And no amount**, anywhere: what comes back is
 * not known until after the deletion, and a figure on this screen would be
 * a guess about somebody's money.
 */
export const copy = {
  HEADING: "Delete organisation",

  /**
   * Named concretely, so somebody can recognise their own work in the list.
   *
   * **Machines came off this list** and have a line of their own below. They
   * were in it when *gone* meant *no longer this organisation's*; they are
   * now destroyed at the supplier, which is a stronger fact and one that
   * reads as an afterthought buried in a list of nine things.
   */
  WHAT_GOES:
    "Everything in it goes: workspaces, sessions and transcripts, agents and profiles, skills, connected repositories, and every stored credential. There is no undo.",

  /**
   * **The machines, and they are destroyed rather than released.**
   *
   * Its own sentence because it is the one consequence of this button that
   * reaches outside Firetower: a server at a supplier stops existing. Ending
   * the subscription is what performs it, which is Firetower Cloud's
   * `subscription_ended` teardown, and that mechanism is deliberately not in
   * the sentence — what the person needs is that the machines go, not which
   * component takes them.
   */
  MACHINES_GO: "Rented machines are destroyed.",

  /**
   * **What this costs and what comes back.**
   *
   * It said *Cancel the subscription and release any rented machines first.
   * Deleting does not stop either of them.* — which was the server's
   * behaviour and is the sentence that documented the deadlock this change
   * closes: the subscription had to be cancelled first, and cancelling it
   * put the paywall in front of the screen holding this button.
   *
   * Before that it said *The subscription ends now. The rest of the month
   * already paid for is not refunded.* The first half is true again. The
   * second is now the opposite, and that is the owner's decision rather than
   * this file's.
   *
   * **"The unused part" rather than an amount**, and rather than a
   * guarantee. The refund is prorated to the second, so an organisation
   * deleted in the last hours of a period gets back little or nothing —
   * which this phrasing is true of without needing a second sentence about
   * the edge. No figure is shown because none is known until after the
   * deletion; the provider's own receipt is where an amount belongs.
   */
  THE_MONEY:
    "The subscription ends now. The unused part of the month is refunded.",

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
   * **The dialog stands on its own, and now it has to.**
   *
   * It said only *Everything in it goes and there is no undo.*, on the
   * reasoning that the notes above it carried the rest. That reasoning was
   * true of one screen and this dialog is now opened from two: the second
   * is the paywall, where **there are no notes above it** — see
   * `BuyOrganisation`. Somebody who has cancelled and is standing at the
   * payment screen reaches this dialog and nothing else, so every
   * consequence that decides has to be in it.
   *
   * Four facts, in two sentences, in the order somebody weighs them: what
   * is destroyed, that it cannot be undone, what stops being billed, and
   * what comes back. Nothing about accounts surviving, which is the one
   * fact here that is not a cost.
   */
  CONFIRM_BODY:
    "Everything in it goes and there is no undo. The subscription ends now, rented machines are destroyed, and the unused part of the month is refunded.",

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
