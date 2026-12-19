/**
 * What the organisation pays, and the seats somebody sits in.
 *
 * ## Two subscriptions, drawn as two shapes
 *
 * The organisation holds **two**, and they are billed on opposite
 * principles. Seats are a monthly subscription with a renewal date. Cloud
 * machines are **metered**: usage accrues continuously and the provider
 * invoices when it crosses a spend threshold. **There is no renewal date on
 * a meter**, because there is no period to renew.
 *
 * That rule is stated nowhere on the screen. It is the difference between
 * two blocks sitting one above the other, one of which has a renewal date
 * and a per-unit price and one of which has a running total and a line it
 * will be invoiced at. If the two were the same shape with different words
 * in them, the rule would have to be explained. They are not, so it is not.
 *
 * **They are never added together.** `$75 a month` is a rate and `$12.40` is
 * a balance; adding them gives a figure that is true of no moment.
 *
 * ## The head is the customer; the sections are the subscriptions
 *
 * The card, the invoices, the portal and the billing address belong to the
 * **customer** — one of each, however many subscriptions sit under them. So
 * `Billed to` sits in the head under the Stripe line rather than in the seat
 * figures, where it would be quietly claiming to be a seat fact; and there
 * is **one portal control and not two**, because Stripe's portal is per
 * customer and both subscriptions hang off the organisation's one.
 *
 * ## Nothing here computes a proration
 *
 * Every figure is `preview.amountDueCents`, `preview.monthlyCents`,
 * `accruedCents` or `thresholdCents` as the server sent them — integer
 * cents, formatted once by `api/money`. The only arithmetic on this side is
 * `seats − held` and the bar's width, and the second of those produces a
 * length rather than a figure. See `config/seats.ts`.
 *
 * ## Cloud-only, and absent rather than greyed
 *
 * The pane is listed for an administrator of a deployment that sells
 * organisations and for nobody else — `panesFor`, from `/auth/me`'s
 * `canManageBilling`. On a self-hosted Firetower there is no subscription to
 * draw, no route behind it and no feature here to be told you do not have.
 * `Configuration.tsx` answers the address with People for anybody else, the
 * way it already answers the deployment pane.
 */
import { useState } from "react";
import { Building2, Cloud, CreditCard, Server, SquareArrowOutUpRight } from "lucide-react";
import { useQueryClient } from "@tanstack/react-query";
import { Icon } from "~/components/ui";
import { cheapest, money, perMonth } from "~/api/money";
import { why } from "~/data";
import { navigate } from "~/shims/next-navigation";
import {
  getListInvitationsQueryKey,
  getListUsersQueryKey,
  getReadSubscriptionQueryKey,
  useListInvitations,
  useListUsers,
  useOpenBillingPortal,
  useReadSubscription,
} from "~/api/generated/organization/organization";
import { useMe } from "~/api/generated/auth/auth";
import { useListShapes } from "~/api/generated/machines/machines";
import type { Subscription } from "~/api/generated/model/subscription";
import * as copy from "~/ui/config/billing-copy";
import { onDay } from "~/ui/config/invite-copy";
import { MOST_ROWS, type MeteredUsage, meteredUsage } from "~/ui/config/metered";
import { Invite } from "~/ui/config/Invite";
import { ChangeSeats } from "~/ui/config/ChangeSeats";
import { Seats } from "~/ui/config/SeatTiles";
import { filled, free, held } from "~/ui/config/seats";

export function Billing() {
  const cache = useQueryClient();
  const me = useMe({ query: { staleTime: 60_000 } });
  const orgId = me.data?.current?.id;
  /* **Where the invoice goes**, which is a fact about the customer rather
     than about either subscription. Set once at step 1 of the signup and
     never seen again, so it is the fact that most often sends somebody to
     Stripe — which is why it sits beside the control that goes there. */
  const billedTo = me.data?.user?.email;

  /* **Four reads, in parallel, and each block settles on the one it needs.**
     The seat block waits for the subscription and the metered block waits
     for its own; neither waits for the other, which is the point of their
     being two subscriptions. `held` is computed from the last two. */
  const subscription = useReadSubscription(orgId ?? "", { query: { enabled: !!orgId } });
  const users = useListUsers();
  const invitations = useListInvitations();
  const meter = meteredUsage(orgId);
  /* **The one row on this pane whose figure is not the organisation's own**,
     and it is the catalogue's rather than this file's. `retry: false`
     because a deployment with no supplier answers 404 and that is an answer:
     the row is absent, like the card's. */
  const shapes = useListShapes({ query: { retry: false } });
  /* **The floor, and the class it belongs to.** The class is found back
     from the figure rather than picked separately, so `cheapest`'s
     mixed-currency guard decides both rather than one of them guessing. */
  const priced = (shapes.data ?? []).map((shape) => ({ shape, price: shape.pricePerMonth }));
  const cheapestCloud = cheapest(priced.map((p) => p.price));
  const cheapestClass = cheapestCloud
    ? priced.find(
        (p) =>
          p.price.cents === cheapestCloud.cents && p.price.currency === cheapestCloud.currency,
      )?.shape
    : undefined;

  const portal = useOpenBillingPortal();
  const [reducing, setReducing] = useState(false);
  const [inviting, setInviting] = useState(false);

  /* **Every write that moves a member or an invitation moves `held`.** So
     all of them invalidate the two reads the grid and the strip are drawn
     from, which is what makes it safe to put a money decision next to a
     live count. */
  const refresh = () =>
    Promise.all([
      cache.invalidateQueries({ queryKey: getReadSubscriptionQueryKey(orgId ?? "") }),
      cache.invalidateQueries({ queryKey: getListUsersQueryKey() }),
      cache.invalidateQueries({ queryKey: getListInvitationsQueryKey() }),
    ]);

  const head = (
    <div className="pg-head">
      <div>
        <h1 data-testid="billing-title">{copy.BILLING}</h1>
        <p className="sub" data-testid="billing-sub">
          {copy.CARDS_AND_CANCELLING}
        </p>
        {/* **The customer, beside the customer's one control.** The portal
            is per customer and both subscriptions sit on it, so the address
            is the one fact on this pane that belongs to neither of them.
            Under the Stripe line it is the proof that there is one account
            behind two bills. */}
        {billedTo ? (
          <p className="mt-1.5 text-ui" data-testid="billing-figure-email">
            <span className="text-dim">{copy.BILLED_TO}</span>{" "}
            <span className="text-text">{billedTo}</span>
          </p>
        ) : null}
        {portal.error ? (
          /* The server's own sentence, under the sub-head rather than over
             the figure: it is about the control that was pressed, not about
             the bill. */
          <p className="mt-2.5 text-ui text-brick" data-testid="billing-portal-error">
            {why(portal.error)}
          </p>
        ) : null}
      </div>
      <div className="acts">
        <button
          type="button"
          className="out"
          data-testid="billing-portal"
          disabled={portal.isPending || !orgId}
          onClick={() => {
            if (!orgId || portal.isPending) return;
            /* The URL is fetched before the browser moves, so there is a
               second where nothing has happened and the control says so. */
            portal.mutate({ orgId }, { onSuccess: (page) => window.location.assign(page.url) });
          }}
        >
          {portal.isPending ? copy.OPENING : copy.MANAGE_ON_STRIPE}
          {portal.isPending ? null : <Icon of={SquareArrowOutUpRight} size={14} />}
        </button>
      </div>
    </div>
  );

  if (subscription.isPending || users.isPending || invitations.isPending) {
    return (
      <div className="pg" data-testid="billing-pane">
        {head}
        <Settling />
      </div>
    );
  }

  if (subscription.error || !subscription.data) {
    return (
      <div className="pg" data-testid="billing-pane">
        {head}
        <div className="reading">
          <p className="text-ui text-text" data-testid="billing-error">
            {copy.PROVIDER_SILENT}
          </p>
          <button
            type="button"
            className="btn plain mt-3.5"
            data-testid="billing-retry"
            onClick={() => void subscription.refetch()}
          >
            {copy.TRY_AGAIN}
          </button>
        </div>
      </div>
    );
  }

  const plan = subscription.data;
  const people = users.data ?? [];
  const outstanding = invitations.data ?? [];
  const taken = held(people, outstanding);

  return (
    <div className="pg" data-testid="billing-pane">
      {head}
      <PastDue status={plan.status} onPortal={() => orgId && portal.mutate({ orgId }, { onSuccess: (p) => window.location.assign(p.url) })} />

      <div className="reading">
        <div className="headline" data-testid="billing-total">
          <div className="fig" data-testid="billing-total-figure">
            {money({ cents: plan.monthlyCents, currency: plan.currency })}
          </div>
          <div className="cap">{copy.A_MONTH}</div>
        </div>
        <div className="figures">
          <Renewal of={plan} />
          {/* **This is what makes the bill checkable.** `$75` above, `5`
              here and `$15` under it are the whole multiplication, with no
              equals sign drawn anywhere. */}
          <div className="f" data-testid="billing-figure-seats">
            <div className="k">{copy.SEATS}</div>
            <div className="v">{plan.seats}</div>
            {/* **$75 above, 5 here and $15/mo each under it are the whole
                multiplication**, with no equals sign drawn anywhere.

                The approved design wrote this as *$15 per seat a month*,
                from a `PER_SEAT` the pricing card has since deleted: its
                own card now reads downward as a receipt — `$15/mo each`,
                `3 seats`, `$45/mo` — and the two screens name one plan.
                Same fact, the product's current words, and shared rather
                than matched. */}
            <div className="n">
              {copy.eachSeat(
                copy.perMonth(money({ cents: plan.priceCentsPerSeat, currency: plan.currency })),
              )}
            </div>
          </div>
        </div>
      </div>

      <section className="lsec" data-testid="seats-section">
        <h2>
          {copy.SEATS}
          <span className="n" data-testid="seats-available">
            {copy.available(free(plan.seats, taken))}
          </span>
        </h2>
        <Seats
          users={people}
          invitations={outstanding}
          cap={plan.seats}
          seatPrice={money({ cents: plan.priceCentsPerSeat, currency: plan.currency })}
          onAssign={() => setInviting(true)}
        />
        <div className="mt-4">
          {/* **Never absent, at any seat count including a full one.**
              Somebody who came to this page to pay less must find something
              to press, and the sheet is where the truth about why they
              cannot is legible — and somebody who came to buy three ready
              for Monday presses the same control. */}
          <button
            type="button"
            className="btn plain"
            data-testid="seats-reduce"
            onClick={() => setReducing(true)}
          >
            {copy.CHANGE_SEATS}
          </button>
        </div>
      </section>

      <Machines read={meter} />

      <section className="lsec" data-testid="plan-section">
        <h2>{copy.YOUR_PLAN}</h2>
        <div className="lrows">
          <div className="r" data-testid="plan-team">
            <span className="g">
              <Icon of={Building2} size={16} />
            </span>
            <span className="tx">
              <b>{titleOf(plan.plan)}</b>
            </span>
            <span className="said text-bone">
              {copy.eachSeat(
                copy.perMonth(money({ cents: plan.priceCentsPerSeat, currency: plan.currency })),
              )}
            </span>
          </div>
          <div className="r" data-testid="plan-machines-own">
            <span className="g">
              <Icon of={Server} size={16} />
            </span>
            <span className="tx">
              <b>{copy.MACHINES_YOU_OWN}</b>
            </span>
            <span className="said text-bone">{copy.UNLIMITED}</span>
          </div>
          {/* **The cheapest shape the catalogue actually offers**, in the
              pricing card's own words and from the pricing card's own
              source. Absent where there is no price to draw, which is every
              deployment with no supplier.

              **The monthly figure alone, and deliberately not the hourly
              rate beside it.** The approved design drew this row in both
              units; the rule that supersedes it is `api/money`'s
              `perHourAndMonth`, which is that the pair belongs on a surface
              somebody is **choosing** from — two figures beat one where
              there is another shape to compare against. This pane answers
              *what does this cost me*, there is nothing on it to compare,
              and a lone rate is a figure that then needs a sentence.

              **And nothing here invents one.** A rate written down in this
              file would drift from the card the moment the catalogue moved,
              which is the one thing the design says about this row: the two
              screens must not disagree. So it reads the same catalogue and
              composes the same string. */}
          {cheapestCloud ? (
            <div className="r" data-testid="plan-machines-cloud">
              <span className="g">
                <Icon of={Cloud} size={16} />
              </span>
              <span className="tx">
                <b>{copy.CLOUD_MACHINES}</b>
                {/* **The class the floor belongs to, and the only place this
                    pane names one.** A *From …* figure on its own is a
                    number with nothing attached to it, and the fix is the
                    name rather than a sentence explaining what it is the
                    cheapest of. The name carries the architecture and the
                    region — `Linux x86 Small EU` — so the two facts the
                    rest of this pane cannot show arrive with it. */}
                {cheapestClass ? <s>{cheapestClass.displayName}</s> : null}
              </span>
              <span className="said text-bone">
                {copy.optional(copy.from(perMonth(cheapestCloud)))}
              </span>
            </div>
          ) : null}
        </div>
      </section>

      {inviting ? (
        <Invite
          onClose={() => setInviting(false)}
          onInvited={() => {
            setInviting(false);
            void refresh();
          }}
        />
      ) : null}
      {reducing ? (
        <ChangeSeats
          orgId={orgId ?? ""}
          plan={plan}
          users={people}
          invitations={outstanding}
          onClose={() => setReducing(false)}
          onChanged={() => {
            setReducing(false);
            void refresh();
          }}
        />
      ) : null}
    </div>
  );
}

/**
 * The renewal line, which has **three states and not two**.
 *
 * `cancelAtPeriodEnd` is `boolean | null` and **null is not false**:
 * existing rows read null until each subscription is next synchronised,
 * which is up to a month, so null is the ordinary reading in production
 * today rather than an edge case.
 *
 * One slot, one date, three labels. The word *unknown* appears nowhere —
 * narrating a gap in the data at a reader who can do nothing with it is not
 * information.
 *
 * **No date at all draws no cell.** A subscription the provider has not yet
 * supplied a period for has nothing true to put here, and a label over an
 * empty value is worse than an absent figure.
 *
 * **Nor does a cancelled one.** A cancellation Stripe has already carried out
 * leaves `current_period_end` standing and sets `cancel_at_period_end` to
 * `false` — not because money moves again on that date, but because there is
 * no longer a period end to cancel *at*. Read off that field alone this pane
 * said `Renews 18 Jan` to an owner whose access had already stopped. None of
 * the three labels is true of that date once the subscription is gone:
 * `Renews` promises a charge that will not happen, `Ends` promises access
 * that does not exist, and `Paid to` speaks for a refund this pane cannot
 * see. So the cell goes, by the rule directly above it.
 */
function Renewal({ of }: { of: Subscription }) {
  if (!of.currentPeriodEnd) return null;
  if (of.status === "canceled" || of.status === "incomplete_expired") return null;
  const label =
    of.cancelAtPeriodEnd === true
      ? copy.ENDS
      : of.cancelAtPeriodEnd === false
        ? copy.RENEWS
        : copy.PAID_TO;
  return (
    <div className="f" data-testid="billing-figure-renews">
      <div className="k">{label}</div>
      <div className="v">{onDay(of.currentPeriodEnd)}</div>
    </div>
  );
}

/**
 * A declined card.
 *
 * **One row for two subscriptions**, above both figures, because a declined
 * card is the customer's and not either subscription's. The provider marks
 * whichever subscription was being charged and the remedy is the same card
 * either way; two rows saying the same thing with different headings would
 * make one declined card look like two faults. Which subscription failed is
 * not drawn — it does not change what has to be done.
 *
 * **A brick rule, not a brick box**, which is `.first .bad`'s own decision
 * for its own reason: a refusal that fills a panel with colour reads as the
 * app having broken rather than as a card having been declined.
 *
 * **Nothing says what happens next**, because Firetower does not know: the
 * provider's dunning schedule is not on `Subscription`, and a screen that
 * guessed at *access ends in 7 days* would be inventing a deadline.
 */
function PastDue({ status, onPortal }: { status: string; onPortal: () => void }) {
  if (status !== "past_due" && status !== "unpaid") return null;
  return (
    <div className="whereto mt-6 border-l-2 border-l-brick" data-testid="billing-past-due">
      <span className="g">
        <Icon of={CreditCard} size={16} />
      </span>
      <p>
        <b>{copy.PAYMENT_FAILED}</b>
      </p>
      <button type="button" className="btn plain" onClick={onPortal}>
        {copy.CHANGE_CARD}
      </button>
    </div>
  );
}

/**
 * Cloud machines, which are not seats.
 *
 * A running total with no renewal date, the bar it is invoiced at, and what
 * makes the total up. **The empty cells are the design**: a metered
 * subscription draws no renewal cell and the seat block directly above it
 * has one, so the absence is legible rather than merely true. Nothing is
 * greyed, nothing says *not applicable*, and nothing explains that machines
 * are not billed monthly.
 *
 * **Absent when there is no metered subscription**, which is how a test
 * tells that from *nothing accrued*: the first has no `machines-section`,
 * the second has one reading `$0`.
 */
function Machines({ read }: { read: ReturnType<typeof meteredUsage> }) {
  if (read.pending) {
    /* **Settles separately from the seat block**, because they are separate
       reads — a slow meter must not hold the seat figure back. In the shape
       of the figure and the bar, with no word. */
    return (
      <section className="lsec" data-testid="machines-settling">
        <h2>{copy.CLOUD_MACHINES}</h2>
        <span className="settling block h-10 w-[112px] rounded-md" />
        <span className="settling mt-2.5 block h-2.5 w-[96px]" />
        <span className="settling mt-[18px] block h-[7px] rounded-sm" />
      </section>
    );
  }
  if (!read.usage) return null;
  const m = read.usage;
  return (
    <section className="lsec" data-testid="machines-section">
      <h2>{copy.CLOUD_MACHINES}</h2>
      <div className="headline" data-testid="machines-total">
        <div className="fig" data-testid="machines-total-figure">
          {money({ cents: m.accruedCents, currency: m.currency })}
        </div>
        {/* **Never a `span`.** `.headline .cap span` carries a dashed rule
            that promises something behind it, and there is nothing behind
            this. */}
        <div className="cap" data-testid="machines-since">
          {copy.since(onDay(m.periodStart))}
        </div>
      </div>
      <div className="accrual" data-testid="machines-accrual">
        {/* A row of pixels reads as nothing aloud, and **both of its numbers
            are already text** — the figure above it and the threshold below
            — so it is hidden rather than labelled. The opposite call from
            the seat strip's, for the opposite reason. */}
        <div className="fill" aria-hidden="true">
          <i style={{ width: `${filled(m.accruedCents, m.thresholdCents).toFixed(2)}%` }} />
        </div>
        <div className="end" data-testid="machines-threshold">
          {copy.invoicedAt(money({ cents: m.thresholdCents, currency: m.currency }))}
        </div>
      </div>
      <MachineCosts of={m} />
    </section>
  );
}

/**
 * What makes the figure up, and where the rest of it lives.
 *
 * The question a reader is actually asking is not *what did each machine
 * cost*, it is **why is it $21.30 and not $5** — which is a question about
 * concentration. If one machine is three quarters of the bill the top row is
 * the whole answer; if it is spread evenly, three roughly equal rows over a
 * large remainder is also the whole answer. So the top few is the better
 * answer to the question this pane is asked, and the full list is the better
 * answer to a different one.
 *
 * **Every row is inert and there is one door.** A machine is Machines' to
 * manage, and a released machine could not be a door at all — so making the
 * running ones doors would give two rows that look identical two different
 * behaviours.
 *
 * **No bar on a row.** Three or four figures, sorted, right-aligned and
 * tabular are already the concentration answer, so a meter beside them
 * encodes the same fact twice. Usage draws twenty-five rows, where the eye
 * needs the help; this keeps the accrual bar as the one bar in the block,
 * which is what makes it mean something.
 *
 * **Zero new stylesheet rules**: `.lrows`, `.r`, `.r .tx b`, `.r .tx s`,
 * `.r .amt` and `.r .tx .rest` all ship, the last written for Usage's own
 * remainder with the comment *"the remainder is not a row, so it does not
 * read as one."*
 */
function MachineCosts({ of }: { of: MeteredUsage }) {
  if (!of.topMachines.length) return null;
  return (
    <>
      {/* `mt-5` rather than `.lrows`'s own 10px: the figure and the line it
          is measured against are one thing, and what makes the figure up is
          another. */}
      <div className="lrows mt-5" data-testid="machine-costs">
        {of.topMachines.slice(0, MOST_ROWS).map((machine, n) => (
          <div
            key={machine.machineId}
            className="r"
            data-testid={`machine-cost-${n + 1}`}
            data-released={machine.releasedOn ? "true" : undefined}
          >
            <span className="g">
              <Icon of={Cloud} size={16} />
            </span>
            <span className="tx">
              <b>{machine.name}</b>
              {machine.releasedOn ? <s>{copy.releasedOn(onDay(machine.releasedOn))}</s> : null}
            </span>
            <span className="amt">{money({ cents: machine.cents, currency: of.currency })}</span>
          </div>
        ))}
        {of.otherMachinesCount > 0 ? (
          /* **Not a row, and the stylesheet already says so.** `.r .tx .rest`
             is Usage's own remainder, so the one line that is not a machine
             does not read as one. The glyph column is held open and empty:
             there is no machine to put a mark against. */
          <div className="r" data-testid="machine-cost-others">
            <span className="g w-4" />
            <span className="tx">
              <b className="rest">{copy.otherMachines(of.otherMachinesCount)}</b>
            </span>
            <span className="amt">
              {money({ cents: of.otherMachinesCents, currency: of.currency })}
            </span>
          </div>
        ) : null}
      </div>
      {/* The door, and **the only control in this block**. Always drawn,
          including when the column is complete: the column answers *how much
          per machine* and the destination answers *why*. */}
      <button
        type="button"
        className="whereto w-full"
        data-testid="machines-all"
        onClick={() => navigate("/configuration/machines")}
      >
        <span className="g">
          <Icon of={Server} size={16} />
        </span>
        <p>{copy.EVERY_MACHINE_IN_MACHINES}</p>
        <span className="text-dim">
          <Icon of={SquareArrowOutUpRight} size={14} />
        </span>
      </button>
    </>
  );
}

/**
 * The pane before either read has landed.
 *
 * **Blocks in the shape of what is coming**, which is what `.settling` is
 * for, and **two figure cells because two is what arrives** — a skeleton in
 * the shape of something else is a layout that moves when it settles.
 */
function Settling() {
  return (
    <>
      <div
        className="reading"
        role="status"
        aria-label="Loading billing"
        data-testid="billing-settling"
      >
        <span className="settling block h-10 w-[150px] rounded-md" />
        <span className="settling mt-2.5 block h-2.5 w-[64px]" />
        <div className="figures">
          {[0, 1].map((n) => (
            <div key={n} className="f">
              <span className="settling block h-2.5 w-[72px]" />
              <span className="settling mt-2.5 block h-[22px] w-[104px] rounded-md" />
            </div>
          ))}
        </div>
      </div>
      <div className="lsec">
        <h2>{copy.SEATS}</h2>
        <div className="seats">
          {[0, 1, 2, 3, 4].map((n) => (
            <span key={n} className="settling block h-[56px] rounded-xl" />
          ))}
        </div>
      </div>
    </>
  );
}

/**
 * The plan's name, as a person reads it.
 *
 * `Subscription.plan` is a code — `team` — and the pricing card calls the
 * same thing *Team*. One capital rather than a table, because there is one
 * plan sold and a lookup with one row is a lookup that goes stale the day
 * there are two.
 */
function titleOf(plan: string): string {
  return plan.charAt(0).toUpperCase() + plan.slice(1);
}
