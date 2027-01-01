/**
 * Deleting the organisation, as a hook, because two screens offer it.
 *
 * `DeleteOrganisation` is the pane in Configuration. The second is the
 * **paywall** — `BuyOrganisation` — and the reason it is there is the whole
 * of this change:
 *
 * > When you have a subscription running, you cannot delete your
 * > organisation. But when you don't have a sub, you cannot access the
 * > product. So in the end, you can never delete your organisation.
 *
 * The server half of that is fixed in `api::selling::delete_my_organisation`,
 * which now ends the subscription instead of refusing. This is the client
 * half, and it is a different fault with the same effect: `Gate` replaces
 * every screen except `/account` with the payment flow once an organisation
 * is unpaid, so the pane holding the only delete control was unreachable for
 * exactly the person who had cancelled in order to reach it. Fixing the
 * server alone would have left somebody with a working endpoint and no
 * button.
 *
 * **Extracted rather than copied**, and the copy is the reason rather than
 * the lines. There are four things to get right after a deletion — the
 * confirmation gate, the mutation, where the window goes, and invalidating
 * every cached answer about an organisation that no longer exists — and a
 * second hand-written copy of them on the paywall is how one screen comes to
 * navigate and the other to sit on a dead page. `deleted` already held the
 * last two; this holds all four.
 *
 * **It takes no decision of its own.** Who may delete is
 * [`deletableOrganisation`] and nothing here second-guesses it, so the
 * paywall cannot draw a control the Configuration pane would not — and
 * neither of them is a security boundary in any case. The server checks all
 * of it again.
 *
 * ## Where it leaves you is the caller's, and that is the third screen's fix
 *
 * It was not a parameter, because the two screens that had this wanted the
 * same thing: [`deleted`] navigates to `/` and re-asks every read, and both
 * of them are *replaced* by what that produces — the pane is inside the
 * app's body, and `Gate` stopped drawing `BuyOrganisation` the moment the
 * organisation went.
 *
 * The onboarding's `pay` step is not replaced by it. `Gate` draws the same
 * `Flow` on either side of the delete — `unpaid` drew it before, `memberless`
 * draws it after — so React keeps the instance, and a component that decided
 * where it was opening **once, in a ref, before its first render** goes on
 * holding a step and an `orgId` that belong to an organisation that no longer
 * exists. Driven: the person stayed on `pay` and **Continue** answered *No
 * such organisation.* The one control that exists to get somebody out of that
 * screen left them on it with less than they started with.
 *
 * So the destination is the caller's now, defaulted to what it has always
 * been.
 *
 * **Why the flow reloads rather than being re-keyed.** A `key` on `<Flow>`
 * is the obvious remount and it was built and rejected: every value available
 * to key on — `unpaid`, the session's organisation, `memberless` — also
 * changes in states where the flow must **not** restart. The sharpest is a
 * browser back from the provider: `mustSubscribe` is still true while the
 * subscription is being recorded, and a `/auth/me` that refetches on window
 * focus mid-write would remount the flow with the held purchase still in
 * `sessionStorage` — which is `recordAndRent` running twice against one
 * payment. `purchase.ts` is explicit that this is the thing that must never
 * happen. A reload cannot misfire: it runs on a delete that succeeded and
 * nowhere else.
 */
import { useState } from "react";
import { useQueryClient, type QueryClient } from "@tanstack/react-query";
import { useDeleteMyOrganisation } from "~/api/generated/organization/organization";
import { why } from "~/data";
import { useConfirmByName } from "~/ui/Confirm";
import { copy, deleted } from "~/ui/config/delete-organisation";

/** What a screen needs to draw the control and run it. */
export type Deleting = {
  /** Open the confirmation, and delete if it is confirmed. */
  go: () => Promise<void>;
  /** The delete is in flight. Both screens disable the control on it. */
  pending: boolean;
  /**
   * Why the last attempt failed, in the server's words.
   *
   * **The server's sentence and not one of ours.** `why` reads the
   * `message` off the `ApiError`, and these are written for somebody to
   * read: a delete refused because Firetower Cloud could not be reached
   * says so, and says that nothing was deleted. A client that drew its own
   * *something went wrong* over that is `PROVIDER_SILENT` again.
   */
  said: string | null;
};

export function useDeleteOrganisation(
  organisation: { id: string; name: string } | null,
  /**
   * Where the screen goes once the organisation is gone.
   *
   * Runs only on a delete that succeeded — it is inside the `try`, after the
   * call — so a caller cannot reach it by cancelling the confirmation or by
   * being refused. `deleted` is what both of the screens that had this
   * before want, and is the default so that neither changed.
   */
  after: (cache: QueryClient) => Promise<void> | void = deleted,
): Deleting {
  const confirmByName = useConfirmByName();
  const remove = useDeleteMyOrganisation();
  const cache = useQueryClient();
  const [said, setSaid] = useState<string | null>(null);

  const go = async () => {
    /* Nothing to delete, or one already running. The second is not just
       tidiness: `mutateAsync` would send a second DELETE for the same
       organisation, and the answer to that is a 404 — which this would then
       draw as "No such organisation." over a deletion that worked. */
    if (!organisation || remove.isPending) return;
    const sure = await confirmByName({
      title: copy.confirmTitle(organisation.name),
      body: copy.CONFIRM_BODY,
      action: copy.CONFIRM_ACTION,
      tone: "danger",
      name: copy.WORD,
      testId: "delete-organisation-confirm",
    });
    if (!sure) return;
    setSaid(null);
    try {
      await remove.mutateAsync({ orgId: organisation.id });
      /* The address and the cache both, and in that order — see `deleted`.
         Every screen that draws this control belongs to the organisation
         that has just gone, so staying on one is the dead end this fixes.
         On a paywall it is the sharper of the two: the screen is drawn by
         `Gate` from `mustSubscribe`, so without this it would redraw the
         payment flow for an organisation that no longer exists.

         Which of those two shapes of *leave* a screen needs is its own —
         see the header. */
      await after(cache);
    } catch (e) {
      setSaid(why(e));
    }
  };

  return { go, pending: remove.isPending, said };
}
