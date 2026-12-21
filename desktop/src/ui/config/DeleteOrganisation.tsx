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
import { useMe } from "~/api/generated/auth/auth";
import { useBootstrap } from "~/api/generated/meta/meta";
import { copy, deletableOrganisation } from "~/ui/config/delete-organisation";
import { useDeleteOrganisation } from "~/ui/config/use-delete-organisation";

export function DeleteOrganisation() {
  const me = useMe();
  const boot = useBootstrap({ query: { staleTime: 60_000 } });

  const deletable = deletableOrganisation({
    sellsOrganisations: !!boot.data?.billingUrl,
    current: me.data?.current ?? null,
    installation: me.data?.organization ?? null,
    memberships: me.data?.organizations ?? [],
  });
  /* **The hook before the early return**, which React requires and which is
     why it takes a nullable organisation rather than being called behind the
     guard. `go` does nothing without one. */
  const { go, pending, said } = useDeleteOrganisation(deletable);
  if (!deletable) return null;

  return (
    <div className="pg !pt-0">
      <section className="lsec" data-testid="delete-organisation">
        <h2>{copy.HEADING}</h2>
        <p className="note">{copy.WHAT_GOES}</p>
        {/* **Before the money, and after what goes.** The order is the order
            somebody weighs these in: what is destroyed, then what it costs,
            then the one thing that survives. The machines line sits with the
            destruction rather than with the billing, even though ending the
            subscription is what performs it. */}
        <p className="note">{copy.MACHINES_GO}</p>
        <p className="note">{copy.THE_MONEY}</p>
        <p className="note">{copy.ACCOUNTS_STAY}</p>
        <div className="card1 flex flex-wrap items-center gap-3">
          <button
            type="button"
            className="btn danger"
            disabled={pending}
            data-testid="delete-organisation-start"
            onClick={() => void go()}
          >
            {pending ? copy.DELETING : copy.button(deletable.name)}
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
