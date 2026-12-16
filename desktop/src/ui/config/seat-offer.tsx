/**
 * The offer both doors make when there is no seat free.
 *
 * **Two doors, one gate, one shape.** Inviting somebody and adding them
 * directly are the same act with the same cost — they both end in a
 * membership and they both spend a seat — so the approved design has both of
 * them *offer* rather than refuse. They are two components here rather than
 * one sheet with two titles, which is why this is a hook and a component
 * instead of a prop: the reads, the quote, the purchase and the money row
 * are written once, and neither door can come to say something different
 * about the same fact.
 *
 * ## What it is not
 *
 * **Not the gate.** `billing::seats::take` is, inside the transaction that
 * writes the row, and it refuses whatever this draws. This is the screen
 * that stops somebody meeting that refusal: the cost is on screen above the
 * form rather than arriving after it, because sending somebody to a billing
 * page to do arithmetic before a colleague can start work is friction in the
 * wrong place.
 *
 * **Not a thing a self-hoster has.** `canManageBilling` is false wherever
 * organisations are not sold, so there is no subscription to read, no strip,
 * no money row and no changed word. Both sheets are then the ones that ship
 * today.
 */
import { useEffect, useState } from "react";
import { Receipt } from "lucide-react";
import { useQueryClient } from "@tanstack/react-query";
import { Icon } from "~/components/ui";
import { money } from "~/api/money";
import { why } from "~/data";
import { useMe } from "~/api/generated/auth/auth";
import {
  getReadSubscriptionQueryKey,
  useChangeSeats,
  useListInvitations,
  useListUsers,
  useReadSubscription,
} from "~/api/generated/organization/organization";
import type { Invitation } from "~/api/generated/model/invitation";
import type { ProrationPreview } from "~/api/generated/model/prorationPreview";
import type { Subscription } from "~/api/generated/model/subscription";
import type { User } from "~/api/generated/model/user";
import * as copy from "~/ui/config/billing-copy";
import { free, held } from "~/ui/config/seats";

export type SeatOffer = {
  /** Null wherever organisations are not sold. Everything else keys off it. */
  plan: Subscription | null;
  users: User[];
  invitations: Invitation[];
  /** Null when there is no subscription to count against. */
  freeNow: number | null;
  /** Whether this press has to buy the seat it is about to fill. */
  adding: boolean;
  /** The quote is in flight, so the submit is disabled. */
  quoting: boolean;
  /**
   * What the seat costs, as the server computed it.
   *
   * **Null until it lands, and never computed here.** Integer cents,
   * formatted once; `amountDueCents` is negative on a reduction and this
   * side neither clamps it nor changes its sign.
   */
  preview: ProrationPreview | null;
  /** The purchase is in flight. The submit says so and is disabled. */
  buying: boolean;
  /** The seat was bought and the act after it was refused. */
  bought: boolean;
  /** A seat that could not be quoted or could not be bought. */
  failed: unknown;
  /**
   * Buy the seat, then do the thing the door is for.
   *
   * **In that order, and the second is not conditional on being able to undo
   * the first.** It is the only order that never leaves a membership holding
   * a seat nobody paid for, and its bad case — bought, then refused — is a
   * state both doors draw.
   */
  buyThen: (after: () => void) => void;
};

export function useSeatOffer(): SeatOffer {
  const cache = useQueryClient();
  const me = useMe({ query: { staleTime: 60_000 } });
  const orgId = me.data?.current?.id;
  const sells = !!me.data?.canManageBilling && !!orgId;

  /* **The same two reads the pane makes**, already in cache when either
     sheet opens from People, so the strip costs nothing to draw. A third for
     the seat count, and only where organisations are sold. */
  const subscription = useReadSubscription(orgId ?? "", { query: { enabled: sells } });
  const users = useListUsers({ query: { enabled: sells } });
  const invitations = useListInvitations({ query: { enabled: sells } });

  const plan = sells ? (subscription.data ?? null) : null;
  const people = users.data ?? [];
  const outstanding = invitations.data ?? [];
  /** **The whole of the arithmetic.** `seats − held`, and nothing else. */
  const freeNow = plan ? free(plan.seats, held(people, outstanding)) : null;
  const adding = freeNow === 0;

  const quote = useChangeSeats();
  const buy = useChangeSeats();
  const [preview, setPreview] = useState<ProrationPreview | null>(null);
  const [bought, setBought] = useState(false);

  /* **Once, on open.** A sheet does not fetch before drawing — one that did
     would be a spinner where a decision should be — but a figure somebody is
     about to be charged cannot be invented here, so the one call neither
     pane already made is this quote. */
  useEffect(() => {
    if (!adding || !orgId || !plan || preview || quote.isPending) return;
    quote.mutate(
      { orgId, data: { seats: plan.seats + 1, confirm: false } },
      { onSuccess: (quoted) => setPreview(quoted.preview) },
    );
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [adding, orgId, plan?.seats]);

  const buyThen = (after: () => void) => {
    if (!adding || !orgId || !plan || bought) {
      after();
      return;
    }
    buy.mutate(
      { orgId, data: { seats: plan.seats + 1, confirm: true } },
      {
        onSuccess: async () => {
          setBought(true);
          /* Invalidated **between** the two, so the line is right if the
             second act then fails. */
          await cache.invalidateQueries({ queryKey: getReadSubscriptionQueryKey(orgId) });
          after();
        },
      },
    );
  };

  return {
    plan,
    users: people,
    invitations: outstanding,
    freeNow,
    adding,
    quoting: adding && !preview && !quote.error,
    preview,
    buying: buy.isPending,
    bought,
    failed: buy.error ?? quote.error,
    buyThen,
  };
}

/**
 * What the offer draws: two words, a refusal, a skeleton or the money row.
 *
 * `ids` is the one thing that differs between the two doors, because the
 * contract names the invitation sheet's slots and QA checks them by name.
 * The add-person sheet takes its own, built to the same shape.
 */
export function SeatCost({
  offer,
  ids,
  plan,
}: {
  offer: SeatOffer;
  ids: { added: string; error: string; settling: string; cost: string };
  /** The plan's name, as a person reads it. */
  plan: string;
}) {
  if (offer.bought) {
    /* Only after the purchase succeeded and the act after it did not. The
       button reverting shows there is nothing left to buy; nothing on screen
       can show that money moved, so two words do. */
    return (
      <p className="text-ui text-bone" data-testid={ids.added}>
        {copy.SEAT_ADDED}
      </p>
    );
  }
  if (offer.failed) {
    return (
      <p className="text-ui text-brick" data-testid={ids.error}>
        {why(offer.failed)}
      </p>
    );
  }
  if (offer.quoting) {
    return (
      <div data-testid={ids.settling}>
        <span className="settling block h-[62px] rounded-[14px]" />
        <span className="settling mt-2.5 block h-2.5 w-[132px]" />
      </div>
    );
  }
  if (!offer.adding || !offer.preview || !offer.plan) return null;
  return (
    <div>
      {/* Two figures, answering different questions: what the organisation
          pays from now on, and what actually leaves the account now. */}
      <div className="found" data-testid={ids.cost}>
        <span className="text-dim">
          <Icon of={Receipt} size={16} />
        </span>
        <span className="tx">
          <b>
            {copy.perMonth(
              money({ cents: offer.preview.monthlyCents, currency: offer.preview.currency }),
            )}
          </b>
          <s>{copy.planSeats(plan, offer.plan.seats + 1)}</s>
        </span>
      </div>
      <p className="mt-2.5 text-ui text-dim">
        {copy.amountDue(offer.preview.amountDueCents, offer.preview.currency)}
      </p>
    </div>
  );
}

/**
 * The plan's name, as a person reads it.
 *
 * `Subscription.plan` is a code — `team` — and the pricing card calls the
 * same thing *Team*. One capital rather than a table, because there is one
 * plan sold and a lookup with one row goes stale the day there are two.
 */
export function titleOf(plan: string): string {
  return plan.charAt(0).toUpperCase() + plan.slice(1);
}
