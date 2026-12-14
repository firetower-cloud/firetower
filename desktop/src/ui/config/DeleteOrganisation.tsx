/**
 * Deleting the organisation, and everything filed under it.
 *
 * **Its own file rather than a section inside `Deployment`**, which is where
 * the organisation's *name* is edited and where this would otherwise sit.
 * Two reasons, and the second is the one that matters: a parallel change is
 * rewriting that file, and this is a control whose worst outcome is
 * unbounded — it deserves to be read on its own rather than found halfway
 * down a pane about sign-in modes and build numbers. Moving it inside
 * `Deployment`'s `<Section>` later is one line.
 *
 * ## Who sees it
 *
 * Three conditions, all of them the server's own, and each one removes the
 * control rather than greying it out — a disabled destructive button is an
 * invitation to a support question.
 *
 * | condition | why |
 * |---|---|
 * | `billingUrl` is set | the route exists only on a deployment that sells organisations, so on a self-hosted Firetower this is a 404. `Gate` reads the same flag for the same reason |
 * | an **administrator of the organisation being looked at** | not of any organisation, which is what `memberships` answers per row |
 * | not the installation's own organisation | deleting it would take the `installation` row with it, and the server refuses. A button that exists only to be refused teaches people not to trust the controls |
 *
 * None of the three is a security boundary. `api::selling::delete_my_organisation`
 * refuses all three again and would refuse just as hard if this drew the
 * button anyway.
 *
 * ## Typing the word
 *
 * `useConfirmByName` with `DELETE`, which is the product owner's. It is the
 * same gate destroying a rented machine already uses, and the reason is the
 * one that component states: the cost of being wrong is unbounded and a yes
 * is one pointer movement.
 */
import { useState } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { useMe } from "~/api/generated/auth/auth";
import { useBootstrap } from "~/api/generated/meta/meta";
import { useDeleteMyOrganisation } from "~/api/generated/organization/organization";
import { why } from "~/data";
import { useConfirmByName } from "~/ui/Confirm";
import { copy } from "~/ui/config/delete-organisation";
import { deletableOrganisation } from "~/ui/config/delete-organisation";

export function DeleteOrganisation() {
  const me = useMe();
  const boot = useBootstrap({ query: { staleTime: 60_000 } });
  const confirmByName = useConfirmByName();
  const remove = useDeleteMyOrganisation();
  const cache = useQueryClient();
  const [said, setSaid] = useState<string | null>(null);

  const deletable = deletableOrganisation({
    sellsOrganisations: !!boot.data?.billingUrl,
    current: me.data?.current ?? null,
    installation: me.data?.organization ?? null,
    memberships: me.data?.organizations ?? [],
  });
  if (!deletable) return null;

  const go = async () => {
    if (remove.isPending) return;
    const sure = await confirmByName({
      title: copy.confirmTitle(deletable.name),
      body: copy.CONFIRM_BODY,
      action: copy.CONFIRM_ACTION,
      tone: "danger",
      name: copy.WORD,
      testId: "delete-organisation-confirm",
    });
    if (!sure) return;
    setSaid(null);
    try {
      await remove.mutateAsync({ orgId: deletable.id });
      /* **Everything, and this is the one place that is right.** `Name`
         invalidates two keys because one word moved; here every cached
         answer in the window is about an organisation that no longer
         exists. The session survives with nothing to look at, which is what
         `Gate` draws the no-organisation door for. */
      await cache.invalidateQueries();
    } catch (e) {
      setSaid(why(e));
    }
  };

  return (
    <div className="pg !pt-0">
      <section className="lsec" data-testid="delete-organisation">
        <h2>{copy.HEADING}</h2>
        <p className="note">{copy.WHAT_GOES}</p>
        <p className="note">{copy.THE_MONEY}</p>
        <p className="note">{copy.ACCOUNTS_STAY}</p>
        <div className="card1 flex flex-wrap items-center gap-3">
          <button
            type="button"
            className="btn danger"
            disabled={remove.isPending}
            data-testid="delete-organisation-start"
            onClick={() => void go()}
          >
            {remove.isPending ? copy.DELETING : copy.button(deletable.name)}
          </button>
          {said && (
            <span className="aside1 !text-brick" role="alert" data-testid="delete-organisation-error">
              {said}
            </span>
          )}
        </div>
      </section>
    </div>
  );
}
