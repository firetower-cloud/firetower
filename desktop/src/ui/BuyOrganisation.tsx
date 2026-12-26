/**
 * Four steps, or three, a page on somebody else's domain, and an organisation.
 *
 * What replaces `openExternal(billingUrl)`. The control on the
 * no-organisation door used to open a browser at a billing site; there was
 * nothing useful on the other end, and the one thing that was tried — a
 * Stripe Payment Link — is a single static URL shared by everybody, so it
 * carries no identity and nothing reconciles a payment back to a person.
 *
 * `billingUrl` stops being an address to open and becomes what it already
 * effectively was: the one flag that says this deployment sells
 * organisations.
 *
 * ## The order, and where it came from
 *
 * The approved onboarding artifact's, with one substitution it could not have
 * known about.
 *
 * | step | what it writes | where the person is |
 * |---|---|---|
 * | 1 Organisation | the organisation, the membership, one customer at the provider. **Nothing charged** | here |
 * | 2 Seats | nothing. Held in this component until the hand-off | here |
 * | 3 Machines | nothing. Optional, skippable, held with the seats — **and absent where there is nothing offerable** | here |
 * | 4 Summary | nothing on this side | → the provider's page |
 * | return | the subscription, recorded. **Charged.** Then the machine, if one was chosen | here |
 *
 * The artifact draws the last step as Checkout in **setup** mode, storing a
 * card, with the charge taken afterwards by the control plane. Stripe refuses
 * two of the options the product owner then settled in that mode — asked of
 * Stripe rather than read off a page — so the page subscribes instead and the
 * return records what it made. Nothing on this surface changes: the screens,
 * the copy and the order are the artifact's.
 *
 * **Which is why that step is no longer called *Add a card*.** The heading
 * described the `setup`-mode model and outlived it; the screen draws no card
 * field in any state and leaves for the provider, so it names what is under
 * it instead. See [`copy.WHAT_YOU_ARE_BUYING`].
 *
 * **The machine step is `config/CreateCloudMachine` reduced to one
 * decision.** It reads `GET /v1/machines/shapes`, writes nothing, and is
 * skippable. It draws no region, no name, no image contents and **no machine
 * ceiling**: `maxMachines` is advertised and enforced by nothing, and a
 * ceiling the server will not hold gets discovered by a customer who rented
 * a sixth.
 *
 * **And where there is nothing to rent the step does not exist.** The
 * rented-machine routes are mounted only on an installation that has a
 * supplier, so the catalogue answers 404 rather than an empty list — which
 * is what Firetower Cloud answers today. Three cases, two outcomes:
 *
 * | the catalogue answers | the flow |
 * |---|---|
 * | 404, no supplier | three steps, and machines are never mentioned |
 * | 200 with nothing offerable | three steps, and nobody is told a step was removed |
 * | anything else | *not proven absent*: four steps, and the step stays |
 *
 * The middle row is the owner's change. What ships distinguished *no
 * supplier* from *a supplier with nothing in stock*, and drew a step saying
 * there was nothing to rent. They are now one condition, because once
 * out-of-stock rows are hidden an all-out-of-stock catalogue is an empty
 * list, and drawing a step to report a list that is only empty because this
 * screen emptied it is a step about nothing. What is lost is telling those
 * two deployments apart from outside, which was never something a customer
 * could do. See [`rentsMachines`] and [`offeredShapes`].
 *
 * **And the number of steps is decided once.** A four that becomes a three
 * while somebody is reading it is a figure about how much is left changing
 * on the screen before a charge, which is worse than either answer. See
 * [`stepsOf`] and the `settled` ref inside the component.
 *
 * **The lease is opened after the subscription is recorded**, which is the
 * artifact's order and the right one — a machine asked for before the
 * subscription exists would belong to an organisation that may never be paid
 * for. That is why [`Held`] carries the chosen shape across the hand-off,
 * and why a held value written by an older build, which has no shape in it,
 * has to read as *none chosen* rather than fail.
 *
 * **One plan, and step 2 stops pretending otherwise.** It was a
 * `radiogroup` holding one row that was checked before anybody arrived, an
 * Enterprise line, a stepper and a total — a tier ladder with one rung, and
 * the rung marked *90 days of history*. It is a card now: five facts about
 * what the plan includes, then the seat control, then the sum. Read
 * downwards it is a receipt — `$15/mo each`, `3 seats`, `$45/mo` — and the
 * only thing on it that is a limit is the retention row.
 *
 * **The Enterprise line is removed**, on the owner's instruction, and it
 * took the only explanation the seat ceiling had with it. See
 * [`MAX_SEATS`].
 *
 * ## Where the money is, and is not
 *
 * **Firetower draws no card field in any state.** The only thing that comes
 * back from the server is a URL, and the only thing this component does with
 * it is navigate. That is what keeps this repository out of PCI scope.
 */
import { useEffect, useRef, useState } from "react";
import {
  Building2,
  Check,
  ChevronLeft,
  Clock,
  HardDrive,
  Layers,
  Loader2,
  Mail,
  Minus,
  Plus,
  Receipt,
  Server,
  Users,
} from "lucide-react";
import type { LucideIcon } from "lucide-react";
import {
  useCreateMyOrganisation,
  useOpenPaymentPage,
  useRecordSubscription,
} from "~/api/generated/organization/organization";
import {
  getListShapesQueryKey,
  useListShapes,
  useRentMachine,
} from "~/api/generated/machines/machines";
import type { Shape, ShapeCode } from "~/api/generated/model";
import {
  cheapest,
  money as formatMoney,
  perHourAndMonth,
  perMonth as pricePerMonth,
} from "~/api/money";
import { disk, gb } from "~/ui/config/CreateCloudMachine";
import { Icon } from "~/components/ui";
import * as copy from "~/ui/org-copy";
import * as machines from "~/ui/config/machines-copy";
/* **The delete screen's own sentences, not a second set written here.** The
   confirmation this opens is the same one Configuration opens, word for
   word, because it is the same irreversible thing — and a paywall with its
   own phrasing of *everything in it goes* is a second thing to keep correct.
   Aliased because this file already has a `copy`. */
import { copy as removing } from "~/ui/config/delete-organisation";
import { useDeleteOrganisation } from "~/ui/config/use-delete-organisation";

/**
 * The seat ceiling, which is `Subscribe.seats`' maximum on the far side.
 *
 * **It was 50, and the 50 lost its reason.** It was never a technical limit:
 * it was the edge of self-serve, drawn there to push a larger team into a
 * sales conversation, and the Enterprise line above the stepper was what
 * told them where to go. The owner removed that line. What was left was a
 * dead **+** at fifty seats with nothing on the screen explaining it and
 * nowhere to say you wanted to pay — a cap refusing money for no surviving
 * reason.
 *
 * So it is raised rather than explained. A sentence under a disabled control
 * would have to end by pointing somewhere, and the destination is the thing
 * that was deleted.
 *
 * **500 rather than no ceiling at all.** A bound still earns its place as
 * the shape of the request: a seat count with a digit too many is a
 * subscription nobody meant to buy, and the server refuses it rather than
 * billing it. 500 is far past any team that buys without talking to anybody,
 * so nobody meets it who should not. `tenants::MAX_SEATS` and the
 * `organisation_subscriptions` check constraint are the same number on the
 * far side; a client ceiling above either would be a **+** that works and a
 * purchase that is then refused.
 *
 * **It also takes `money` past three digits**, which is why the local
 * formatter below stopped being one — 500 seats is $7,500 and wants its
 * separator.
 */
const MAX_SEATS = 500;

/** The only plan sold here today. */
const PLAN = "team";

/**
 * What a seat costs, and how long analytics data is kept, as the catalogue
 * has it.
 *
 * **Held here rather than read**, and that is a known limitation rather than
 * a decision: `GET /v1/plans` is Firetower Cloud's and there is no Firetower
 * route that proxies it, so there is nothing on this surface to read. The
 * figure the customer is actually charged is the provider's and comes back on
 * the invoice — `pay-today` shows what *will* be charged and the organisation
 * is created against what *was*. A catalogue that moved would make this
 * screen quote the old price, which is why it is named here and why the
 * follow-on ticket is a plans proxy.
 *
 * **Which makes `centsPerSeat` a release step and not only an edit.** This
 * screen now says `$15/mo each`. What a customer is billed is the Stripe
 * price, and `plans.price_cents_per_seat` in the backend is the figure the
 * *console* draws beside it — all three are separate numbers today, and the
 * backend's `the_catalogue_and_stripe_agree_on_every_price` exists because a
 * price moved on one side only shows one number and charges another. **Do
 * not ship this screen until the Stripe price for Team is $15 and
 * `plans.price_cents_per_seat` is 1500.** Until then this card quotes a
 * price nothing charges, which is the one failure on a purchase screen worth
 * holding a release for.
 *
 * **`retentionDays` is back, and now it is a promise three places have to
 * keep.** It was removed when the card said *90 days of history* and nothing
 * anywhere kept anything for ninety days — a limit advertised and not held.
 * The card says *Analytics data retention · 6 months* instead, which names
 * `consumption_events`, the one long-lived thing a window can honestly
 * bound. The three that have to agree are this constant,
 * `plans.retention_days` on Team in the backend, and the read filter on
 * `consumption_events` in `ft-server`. Change one and the other two are
 * wrong with nothing failing to say so.
 *
 * Rendered through `copy.keptFor` rather than written as *6 months*, so a
 * catalogue that moves re-words its own card.
 */
const TEAM = { name: "Team", centsPerSeat: 1500, retentionDays: 180 };

/**
 * The sizes step 3 offers, in the order it offers them.
 *
 * **One kind.** `LINUX_FOR` and `MAC_FOR` belong to the kind card the create
 * sheet draws first, and onboarding draws no kind card: Apple hardware is a
 * different production line carrying `READY_IN_HOURS`, at about eight times
 * the price, and it is not a first-ninety-seconds decision.
 *
 * **And one term.** `A_FULL_MONTH` is the one string that tells a price you
 * cannot stop from a price you can, and this step has no slot for it — the
 * approved drawing has a single line under the rows and it is
 * `CHARGED_ONCE_READY`. Firetower Cloud's catalogue is prorated throughout,
 * so this removes nothing today; the day it carries a monthly shape, that
 * shape is rented from the full sheet with its term beside it rather than
 * offered here without one.
 *
 * **And out of stock is not drawn at all.** The owner's instruction, and it
 * reverses the approved artifact, which refused exactly this and gave a
 * reason that is a property of the field rather than a preference: `inStock`
 * under-reports — a size reported unavailable has been created successfully
 * and the machine booted — so a screen that hides a row on the strength of
 * it is hiding a machine that works. Every hidden row is a possible sale the
 * customer is never shown, nothing logs that it was removed, and a lease
 * that waits is `awaiting_stock`, which is not a failure and charges nothing
 * while it waits. The reversal is drawn the owner's way and written down
 * here so the next reader meets a decision rather than an oversight.
 *
 * The middle option, offered and not taken, is one word either way: `.sort`
 * on `inStock` instead of `.filter`, which keeps every sale while putting
 * the doubtful rows where nobody lands first.
 *
 * **It is what decides whether the step exists.** Nothing offerable means no
 * step 3, which is why this returns the list the step would draw rather than
 * a list something else then filters.
 *
 * `filter` only, so the catalogue's own array is never reordered under the
 * query cache that holds it.
 */
export function offeredShapes(shapes: Shape[]): Shape[] {
  return shapes.filter((s) => s.kind === "general" && s.term === "prorated" && s.inStock);
}

/**
 * Integer money, formatted. Nothing here multiplies a float by a seat count.
 *
 * **Through `api/money` rather than written out here.** This was a second
 * formatter with a hard-coded `$` and no digit grouping, and its one symptom
 * was `$1500` in the Enterprise line. That line is gone, and raising
 * [`MAX_SEATS`] put a four-figure total back on the screen: 500 seats is
 * `$7,500`, which the old one printed as `$7500`. `money()` does the
 * grouping, the placement and the symbol through `Intl`, and that is also
 * where *the symbol is never ours* is written down.
 *
 * **`USD` is stated here and is the same known limitation as the price
 * above.** The catalogue is what should say which currency a plan is
 * denominated in, and `GET /v1/plans` is not proxied — the backend's
 * `organisation_subscriptions::CURRENCY` is the constant this mirrors. The
 * machine prices on the next step carry their own currency from the
 * catalogue and do not go through this.
 */
export function money(cents: number): string {
  return formatMoney({ cents, currency: "USD" });
}

/** Which screen the flow is on. `card` is the last, third or fourth. */
type Step = "organisation" | "seats" | "machines" | "card";

/** What the last step is doing, which the artifact names as its states. */
type Pay = "summary" | "redirecting" | "finishing" | "down" | "declined";

/**
 * Whether this deployment rents machines at all, read off the catalogue's
 * own refusal.
 *
 * **404 and nothing else.** `api::router_for` mounts the rented-machine
 * routes only where the installation has a supplier, so on one without, the
 * route is not there and the request never reaches a handler. Production is
 * in exactly that state today: `GET /api/v1/machines/shapes` answers
 * `404 NotFound` while `/api/v1/organizations/for-me` answers 401, which is
 * the pair that tells *not mounted* from *mounted and refusing me*.
 *
 * **Every other refusal means not proven absent**, and that is the half
 * worth writing down. A 500, a timeout, a dropped connection and a
 * `Forbidden` are all deployments that do rent machines and could not say so
 * this second; reading any of them as *no supplier* would make the shape of
 * the flow depend on a flaky request, so somebody retrying a purchase would
 * be offered three steps and then four. The step stays, and an answer that
 * never arrives is drawn the way an empty catalogue is.
 */
export function rentsMachines(catalogueError: unknown): boolean {
  return statusOf(catalogueError) !== 404;
}

/**
 * How a settled catalogue answers *is there anything to rent*.
 *
 * **Three cases, two outcomes, and a third answer that is not an outcome.**
 *
 * * No supplier — the routes are not mounted, the question 404s, and there
 *   is nothing to rent anywhere on this deployment.
 * * A catalogue that answered — the step exists if [`offeredShapes`] left
 *   anything in it. An empty list and a list emptied by hiding out-of-stock
 *   rows are the same answer, which is the owner's change.
 * * A catalogue that could not answer — **not proven absent**. A 500, a
 *   timeout and a dropped connection are deployments that do rent machines
 *   and could not say so this second; dropping the step on one would make
 *   the shape of the flow depend on a flaky request.
 * * Anything still in flight is `null`, which is *not yet known* and is a
 *   third answer rather than a falsy fourth.
 *
 * **A refused probe is in flight, not an error.** `may_rent` wants an
 * administrator of an organisation and somebody walking this flow is in
 * none until step 1 finishes, so a 403 before then is the question not
 * having been put yet by somebody entitled to ask it. Reading it as *not
 * proven absent* would latch four steps at mount on every signup, and a
 * catalogue that then came back empty would leave a step 3 with no rows on
 * it. That is why the probe's refusal leaves this `null` and the ask after
 * step 1 is what settles it — the one case that cannot be a source-read.
 */
export function anythingOfferable(
  rents: boolean,
  answer: { settled: "success" | "error" | "pending"; error?: unknown; offered: number },
): boolean | null {
  if (!rents) return false;
  if (answer.settled === "success") return answer.offered > 0;
  if (answer.settled === "error") return rentsMachines(answer.error);
  return null;
}

/**
 * How many rules the indicator draws, and which one each step lights.
 *
 * **Both halves move together or neither does.** A total of four over a
 * flow that delivers three is the lie this flow's copy module already
 * argues against; a total of three with the last step still numbered four
 * is a dead number and an unlit rule. They are returned from one place so
 * that they cannot disagree.
 *
 * **It takes *is there anything offerable*, not *does this deployment
 * rent*.** Those were two questions and are now one: a catalogue where
 * every shape is out of stock is an empty list once [`offeredShapes`] has
 * run, and a step drawn to report a list that is only empty because this
 * screen emptied it is a step about nothing.
 *
 * **`null` is *not yet known*.** The indicator draws no rules and holds its
 * height — `.first .steps { min-height: 3px }` — so that learning the
 * number does not move the card under somebody. The alternative is
 * guessing, and a guess that is corrected is the one outcome worse than
 * either answer: a figure about how much is left, changing, on the screen
 * before a charge.
 */
export function stepsOf(offerable: boolean | null): {
  total: number | null;
  number: Record<Step, number>;
} {
  return {
    total: offerable === null ? null : offerable ? 4 : 3,
    number: { organisation: 1, seats: 2, machines: 3, card: offerable ? 4 : 3 },
  };
}

/**
 * The client retries once by default; a 404 is not worth the second ask.
 *
 * It is a fact about the deployment rather than a request that went wrong,
 * and asking again doubles how long the indicator spends drawing a step
 * that does not exist.
 */
const notAfterA404 = (count: number, error: unknown) =>
  statusOf(error) !== 404 && count < 1;

/**
 * Where you are, and the way back, as one row at the top of the card.
 *
 * **`org-back` used to be the third control in a stack of three**, under a
 * primary and an `.alt` that looks exactly like it. On the machines step
 * that read as a third answer to the question the step was asking. Up here
 * it is a glyph, a different shape in a different place, and the bottom of
 * that step is two controls of different weight instead of three of the
 * same one.
 *
 * No new component and no new size: `.btn.plain` at 30px, 44px under 560px,
 * which is the seat stepper's own button. `mb-6` on the row replaces
 * `.steps`' own `margin-bottom`, which `mb-0` takes off — a 24px margin
 * inside a centred flex row is a gap in the wrong place.
 *
 * **`of` may be null**, which is the step count not yet known. The row
 * draws no rules and no label, and `min-height: 3px` on `.first .steps`
 * holds the space so that learning the number does not move the card —
 * measured at 390px in WebKit, step 1 is 307px either way.
 *
 * **Moving `org-back` up here shrank that problem before the rule fixed
 * it.** `.steps` carried its own 24px `margin-bottom`, so the whole element
 * coming and going moved the card 27px; with the margin on this row, which
 * is always drawn, only the rules' 3px can collapse. Both are a heading
 * moving under somebody who is typing, and the rule removes what is left.
 */
function CardHeader({ on, of, back }: { on: number; of: number | null; back?: () => void }) {
  return (
    <div className="mb-6 flex items-center gap-3">
      {back && (
        <button
          className="btn plain h-[30px] w-[30px] max-[560px]:h-11 max-[560px]:w-11 justify-center p-0"
          data-testid="org-back"
          aria-label={copy.BACK}
          onClick={back}
        >
          <Icon of={ChevronLeft} size={16} />
        </button>
      )}
      {of === null ? (
        /* No rules and no name. A count a screen reader is given and then
           told again is worse than one it is given once, and there is
           nothing true to say yet. */
        <div className="steps mb-0 flex-1" aria-hidden="true" />
      ) : (
        <div className="steps mb-0 flex-1" role="img" aria-label={copy.stepOf(on, of)}>
          {Array.from({ length: of }, (_, i) => (
            <i key={i} data-on={i + 1 <= on ? "true" : "false"} />
          ))}
        </div>
      )}
    </div>
  );
}

/**
 * A refusal: a brick rule, never a brick box.
 *
 * `role="alert"` so a screen reader is told without the focus moving — the
 * remedy is the control under it and that is where focus belongs.
 */
function Bad({ id, children }: { id: string; children: React.ReactNode }) {
  return (
    <div className="bad" role="alert" data-testid={id}>
      {children}
    </div>
  );
}

/**
 * Arrow keys between the rows of a radiogroup, which is what a radiogroup
 * is for.
 *
 * **A choice between three things is a radiogroup, not a stack of buttons**,
 * and a radiogroup where the arrow keys do nothing is the markup claiming
 * something the behaviour does not do. Tab still reaches every row — they
 * are real buttons and the roving `tabindex` that would stop it buys
 * nothing here — so this adds the movement and nothing else.
 *
 * Moving **selects**, which is what a radiogroup does and is also what the
 * prototype demonstrates: arrowing onto a row chooses it. It never clears,
 * which is the one case the two differ in and only with a single row —
 * clearing a choice is what a second press on the row itself is for.
 */
function moveBetweenRows(e: React.KeyboardEvent<HTMLDivElement>) {
  const by = { ArrowDown: 1, ArrowRight: 1, ArrowUp: -1, ArrowLeft: -1 }[e.key];
  if (by === undefined) return;
  const rows = [...e.currentTarget.querySelectorAll<HTMLButtonElement>('[role="radio"]')];
  const at = rows.indexOf(e.target as HTMLButtonElement);
  if (at < 0 || rows.length === 0) return;
  e.preventDefault();
  const to = rows[(at + by + rows.length) % rows.length];
  to.focus();
  if (to.getAttribute("aria-checked") !== "true") to.click();
}

/**
 * One size, as the row shape every pane in this product uses.
 *
 * **Three lines rather than a line and a figure beside it**, and the reason
 * is the names. A class is called `Linux ARM Large EU` now, where it was
 * called `Standard`: platform, architecture, size and region, because
 * specifications in a name rot when the hardware behind a class changes.
 * The name is therefore both longer and more load-bearing than it was —
 * `ARM` in it is the fact that decides whether somebody's x86 container
 * image runs at all — so it gets the width of the row to itself, and what
 * used to sit to its right sits under it.
 *
 * **Measured rather than argued.** With the name and the pair on one line
 * at 390px, `scripts/measure-onboarding.mjs` reports the name ellipsised:
 * `.r .tx` is `min-width: 0` and `.r .said` is `flex: none`, so every
 * character the price gains is a character the name loses, and the
 * characters at the end of `Linux ARM Large EU` are the ones that cannot be
 * lost. Stacked, the name has the row.
 *
 * **Both figures, because this is a surface somebody is choosing from.**
 * That is `api/money.perHourAndMonth`'s rule and this step is its clearest
 * case: four classes, one above the other, being compared. The monthly
 * figure is the catalogue's own `pricePerMonth`, which it computes as 730
 * hours of the rate beside it — the arithmetic is the server's, so that one
 * figure is not worked out in two places. The two figures are their own
 * explanation, and there is no sentence under them.
 *
 * **Out of stock is not here**, because [`offeredShapes`] has already
 * removed it. That is the owner's reversal of the approved artifact and the
 * argument it overturns is written down there.
 */
function MachineRow({
  shape,
  on,
  where,
  onPick,
}: {
  shape: Shape;
  on: boolean;
  /** Whether the catalogue answered with more than one region. */
  where: boolean;
  onPick: () => void;
}) {
  /* **Every specification, because the name no longer carries any of
     them.** `Standard · 8 vCPU · 16 GB` said two of them in the title;
     `Linux ARM Large EU` says none, so the line under it is the whole
     machine rather than the one fact the title left out. The architecture
     leads it and comes from the field — see `org-copy.specsOf`.

     The region stays conditional on the catalogue having more than one, as
     it always has. Every class in the hosted catalogue ends in its region,
     so this is empty there — it is kept for a catalogue whose display names
     do not say, which is what every catalogue did before this scheme. */
  const said = [
    copy.specsOf(
      machines.architectureOf(shape.architecture),
      shape.cpus,
      gb(shape.memoryMb),
      disk(shape.diskGb),
    ),
    where ? shape.regionLabel || shape.region : null,
  ]
    .filter(Boolean)
    .join(" · ");

  return (
    <button
      className="r"
      role="radio"
      aria-checked={on}
      data-testid={`machine-shape-${shape.code}`}
      onClick={onPick}
    >
      <span className="g">
        <Icon of={Server} size={16} />
      </span>
      <span className="tx">
        <b>{shape.displayName}</b>
        <s>{said}</s>
        {/* The price, under the machine rather than beside it. One dim line,
            which is how `Configuration → Machines` already draws a machine's
            price — so the row chosen here is the row seen there. The amounts
            carry their own currency from the catalogue; there is no symbol
            written down in this file. */}
        <s data-testid={`machine-price-${shape.code}`}>
          {perHourAndMonth(shape.pricePerHour, shape.pricePerMonth)}
        </s>
      </span>
      {/* **The fill is the state, and the tick is the confirmation.** A tick
          at the end of a row is the last thing read on a phone and the row
          is being pressed by a thumb that is covering it, so
          `.first .r[aria-checked="true"]` fills the row as well. */}
      {on && (
        <span className="g text-bone">
          <Icon of={Check} size={16} />
        </span>
      )}
    </button>
  );
}

/**
 * One line of the pricing card: a fact, not a choice.
 *
 * **The same `.r` the machine rows use, with the role taken off.** No
 * `role`, no `aria-checked`, and `pointer-events-none` so that `.r:hover`
 * cannot make a statement look like a control. Same glyph, same `.tx b`,
 * same `.said` on the right — the slot that carried *$25 / per seat a
 * month* now carries the fact's value.
 *
 * **`said` rather than a second label**, and the colour is the hierarchy:
 * what you buy and what you are given answer in `--color-bone`, what
 * nothing meters and what costs extra answer in `--color-dim`. That is the
 * whole of it, done with surfaces rather than with type sizes, which is why
 * there is no sentence anywhere on this card.
 */
function FactRow({
  id,
  icon,
  label,
  said,
  loud,
}: {
  id: string;
  icon: LucideIcon;
  label: string;
  said: string;
  /** Bone rather than dim: what is bought, and what is given away. */
  loud?: boolean;
}) {
  return (
    <div className="r pointer-events-none" data-testid={id}>
      <span className="g">
        <Icon of={icon} size={16} />
      </span>
      <span className="tx">
        <b>{label}</b>
      </span>
      <span className="said text-right">
        {loud ? <b className="font-medium text-bone">{said}</b> : said}
      </span>
    </div>
  );
}

export function BuyOrganisation({
  /** The account's own address, which pre-fills the billing one. */
  email,
  /**
   * An organisation that exists and has never been paid for: **start at
   * step 2**.
   *
   * Step 1 writes the organisation, the membership and the customer at the
   * provider, and the server refuses everything else until there is a
   * subscription. So somebody coming back to finish is coming back to the
   * step after the one that is already done — and there is nothing earlier
   * to return to and nothing later to restore, because seats and machines
   * are held in this component and were never written anywhere.
   *
   * `null` is the ordinary first-time flow, which starts at step 1.
   */
  unpaid = null,
  /** Back to the door, for somebody who changed their mind at the first step. */
  onLeave,
  /** Finished: there is an organisation and it is paid for. */
  onDone,
  /**
   * Anything the onboarding needs back on the other side of the provider.
   *
   * The job somebody asked for at step 2, and whether they chose a computer
   * of their own. Both are the onboarding's state and neither means anything
   * to a purchase — this component does not read them, it only puts them in
   * the blob it already writes and `heldFrom` hands them back.
   *
   * Absent everywhere this flow is reached on its own, which is every
   * self-hosted path and the unpaid-administrator one.
   */
  carry,
}: {
  email: string;
  unpaid?: { orgId: string; name: string } | null;
  onLeave: () => void;
  onDone: () => void;
  carry?: { ask?: string; own?: boolean };
}) {
  /**
   * **Read before the first render, not in an effect.**
   *
   * Somebody landing on the return address has paid. An effect runs *after*
   * the first paint, so initialising this later would show them step 1 —
   * *Your organisation*, an empty name field — for a frame, which to somebody
   * who has just been charged reads as the purchase having been lost. The
   * held purchase is on the window before React renders anything, so the
   * first render can be the right one.
   */
  const returning = useState(heldReturn)[0];

  /**
   * **Step 1 happened, and it did not happen here.**
   *
   * Two ways in, and they are the same fact about the screen. Somebody who
   * came back from the provider has an organisation — it was written at the
   * end of step 1, because Checkout needs a customer — and if recording the
   * subscription fails, the summary's way back walks them to step 2.
   * Somebody routed here by [`Gate`] with an `unpaid` organisation is in the
   * same place by a different door: it exists, it is named, it has a billing
   * address, and it was never paid for.
   *
   * **So there is no chevron on step 2 in either case**, and the card header
   * is the indicator alone. The step before this one is done, and the only
   * button on it is `org-create` — which is not guarded, so a way back leads
   * to a form whose one control makes a *second* organisation for somebody
   * who already has one they have not paid for. The name being pre-filled
   * below makes that likelier rather than safer: the form looks finished and
   * the button reads as *continue*.
   *
   * **And nothing announces it.** No banner, no *finish setting up*, no
   * amber anything. Rule 1 is still filled, and that is the whole of what
   * the screen says about what already happened — a screen that announces
   * the abandonment is a screen that tells somebody off for closing a tab.
   *
   * **What this takes away, named so the decision is made with it in view.**
   * The paywall gives an unpaid administrator one route off this flow:
   * step 1's *Back*, which `Gate` points at `/account`. Removing the chevron
   * removes the only way to reach step 1, so a resumed step 2 now goes
   * forward or nowhere. That is the open question the approved artifact
   * flagged rather than decided — whether *Sign out* belongs here, the way
   * it does on the no-organisation door — and it is a routing decision
   * rather than a drawing one. It is one line either way.
   */
  const stepOneIsDone = returning !== null || unpaid !== null;

  /**
   * **Three places this can open, and the order is the precedence.**
   *
   * `returning` wins: somebody arriving on the return address has been
   * charged, and nothing may come between them and the call that records
   * it. `unpaid` is next: an organisation that exists and was never paid
   * for, so step 1 is behind them. Otherwise it is the first step of a
   * first-time purchase.
   */
  const [step, setStep] = useState<Step>(
    returning ? "card" : unpaid ? "seats" : "organisation",
  );
  /* Step 1's answer, filled in, for the first-time flow that can still reach
     it. The billing address is not kept anywhere on this side — it went to
     Firetower Cloud — so the account's own is the honest default. */
  const [name, setName] = useState(unpaid?.name ?? "");
  const [billingEmail, setBillingEmail] = useState(email);
  const [seats, setSeats] = useState(returning?.seats ?? 1);
  /**
   * The machine chosen at step 3, if one was.
   *
   * `?? null` and not `?.shape`: a build that returns from the provider
   * holding a purchase written **before this step existed** has no `shape`
   * key at all, and somebody mid-purchase when this deploys must come back
   * to a finished organisation rather than a broken screen. No shape is
   * *none chosen*, which is a state the step already has.
   */
  const [shape, setShape] = useState<ShapeCode | null>(returning?.shape ?? null);
  const [org, setOrg] = useState<{ orgId: string; name: string } | null>(
    returning ? { orgId: returning.orgId, name: returning.name } : unpaid,
  );
  const [pay, setPay] = useState<Pay>(returning ? "finishing" : "summary");
  const [whyRefused, setWhyRefused] = useState<string | null>(null);

  const create = useCreateMyOrganisation();
  const openPage = useOpenPaymentPage();
  const record = useRecordSubscription();
  const rent = useRentMachine();

  /**
   * **The way out, for somebody who is here because they cancelled.**
   *
   * `unpaid` is an organisation that exists and is not being paid for, and
   * the person looking at it is its administrator — `useGate` has already
   * decided both. They are the one person this screen can trap: there is no
   * step 1 behind them to go *Back* from, every other screen in the
   * application is replaced by this one, and the thing they came here to do
   * may be to leave rather than to pay.
   *
   * `returning` is deliberately **not** offered this. Somebody on the
   * return address has just been charged and is waiting for it to be
   * recorded; a delete control on that screen is a control that destroys an
   * organisation somebody has this minute paid for.
   */
  const leaving = useDeleteOrganisation(
    unpaid && !returning ? { id: unpaid.orgId, name: unpaid.name } : null,
  );

  /**
   * **Does this deployment rent machines at all?**
   *
   * Asked before anything is drawn, because the answer decides how many
   * steps the flow has and an indicator that said four and then three would
   * have lied to somebody about to be charged. It does not need an
   * organisation and does not need to succeed: the routes are not mounted
   * without a supplier, so the 404 arrives without a handler ever running.
   *
   * Firetower Cloud is in exactly that state today, which is why this
   * exists — see [`rentsMachines`].
   */
  const probe = useListShapes({ query: { retry: notAfterA404 } });

  /**
   * **Does this deployment rent anything at all**, read off the probe alone.
   *
   * Read off the probe and never off whichever ask answered last, which is
   * what keeps it steady: a second query is a fresh cache entry with no
   * error in it, so a deployment with no supplier would otherwise answer
   * *no* and then *unknown* and then *no* again, and the indicator would
   * count 3, 4, 3 on the way. The probe is asked once, keeps its 404, and
   * never moves.
   */
  const rents = rentsMachines(probe.error);

  /**
   * **And what does it offer?**
   *
   * Asked again, and **only where the probe could not answer**. `may_rent`
   * wants an *administrator of an organisation* — *"what it costs is a
   * price list for a purchase only an administrator can make"* — and
   * somebody walking this flow is in no organisation until step 1 finishes
   * and administers one the moment it does. So the probe is usually
   * refused, and this is the same question put again by somebody now
   * entitled to an answer.
   *
   * **The list itself is not organisation-scoped**: `list_shapes` reads the
   * installation's own supplier, so a probe that did succeed already holds
   * exactly what this would fetch. Hence `!probe.isSuccess` — a person who
   * was already an administrator of something is not asked twice for a
   * list they have. And not asked at all where the route is not mounted,
   * because a second 404 answers nothing.
   */
  const catalogue = useListShapes({
    query: {
      queryKey: [...getListShapesQueryKey(), org?.orgId ?? ""],
      enabled: rents && org !== null && !probe.isSuccess,
      retry: notAfterA404,
    },
  });

  /** Whichever ask has an answer, or is going to have one. */
  const reading = probe.isSuccess ? probe : catalogue;

  /** The sizes this step would draw, which is also what decides it exists. */
  const offered = offeredShapes(reading.data ?? []);

  /**
   * **Is there anything to rent — asked once, answered once, never again.**
   *
   * Three conditions collapse into one. A 404 with no supplier, a 200 with
   * an empty array and a catalogue where every shape is out of stock are
   * the same thing to somebody signing up: nothing offerable, so no step.
   *
   * `null` until it is known. Four where there is something, three where
   * there is not.
   *
   * **And then latched, which is the actual guarantee.** The two things
   * above only make the unlatched moment short: the query is in flight from
   * the component's mount, and the indicator holds its height while it is.
   * This is what stops the number moving afterwards. A refetch, a
   * reconnect, a window regaining focus, or stock arriving while somebody
   * is on step 2 all produce a fresh answer, and none of them may change
   * how many rules are on the screen — that is a figure about how much is
   * left before a charge, and it may not move under the person reading it.
   *
   * A ref rather than state because writing it must not schedule a render:
   * the value it holds is the one already being rendered.
   */
  const settled = useRef<boolean | null>(null);
  if (settled.current === null) {
    settled.current = anythingOfferable(rents, {
      settled: reading.isSuccess ? "success" : reading.isError ? "error" : "pending",
      error: reading.error,
      offered: offered.length,
    });
  }
  const offerable = settled.current;
  const { total: howManySteps, number: NUMBER } = stepsOf(offerable);

  /**
   * **Coming back from the provider's page.**
   *
   * The return URL is this origin with `#/organisation/paid` on it, which the
   * control plane serves because the fragment never reaches it. Landing there
   * means the card was charged and the subscription exists at the provider;
   * what is left is to record it, which is one call and is safe to repeat.
   *
   * `sessionStorage` is what carries the organisation across the hand-off:
   * the browser leaves this origin entirely and comes back with no component
   * state at all. It is cleared once the subscription is recorded, so a
   * second visit to this screen does not try to finish somebody else's
   * purchase.
   */
  const started = useRef(false);
  useEffect(() => {
    if (started.current || !returning) return;
    started.current = true;
    void finish(returning.orgId, returning.seats, returning.shape ?? null);
    // Once, on arrival. Re-running it would be a second attempt at recording
    // a payment that is already being recorded.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  async function finish(orgId: string, forSeats: number, forShape: ShapeCode | null) {
    try {
      await record.mutateAsync({ orgId, data: { plan: PLAN, seats: forSeats } });
    } catch (e) {
      // **Declined and unreachable are two different sentences**, and giving
      // somebody the wrong one costs: a decline is permanent and wants a
      // different card, an outage is temporary and wants the same button
      // again. The status is what tells them apart — the server answers 402
      // for one and 502 for the other.
      //
      // And a refusal carries its own words, which is the third case: the
      // server answers 400 with Firetower Cloud's sentence, written for a
      // customer to read. `sentenceOf` is what keeps it.
      setWhyRefused(sentenceOf(e));
      setPay(outcomeOf(e));
      return;
    }
    /* **The machine is asked for after the subscription exists**, which is
       the artifact's order: a lease opened before it would belong to an
       organisation that may never be paid for.

       **And a lease that fails does not fail the purchase.** The
       subscription is recorded and the card has been charged; nothing is
       charged for a machine that was never made, the step it was chosen on
       was optional, and `Configuration → Machines` is where one is rented
       with every control this step left out. Turning that into a refusal on
       this screen would tell somebody their payment went wrong when it did
       not. */
    if (forShape) {
      await rent.mutateAsync({ data: { shape: forShape } }).catch(() => undefined);
    }
    window.sessionStorage.removeItem(HELD);
    onDone();
  }

  const total = seats * TEAM.centsPerSeat;

  /**
   * The cheapest thing on offer, for the card's one priced row.
   *
   * **No price, no row.** `cheapest` has no answer for an empty set, and a
   * row saying *Cloud machines* with nothing beside it is a row that raises
   * the question it exists to answer. Absent while the catalogue is in
   * flight for the same reason, and absent for ever where there is nothing
   * offerable — which is also how a test tells `no-machines-to-rent` from
   * `ready`.
   */
  const cheapestShape = cheapest(offered.map((s) => s.pricePerMonth));

  /** The chosen size, for the row the summary draws. */
  const chosenShape = offered.find((s) => s.code === shape) ?? null;

  /**
   * Whether a row has to say where it is.
   *
   * One shared control plane, so there is no region to pick and no region
   * control on this step. Where the catalogue does answer with more than
   * one, the row carries `regionLabel` — the choice being made is then a
   * choice about a place, and it should be visible rather than silent.
   */
  const manyRegions = new Set(offered.map((s) => s.region)).size > 1;

  // ── step 1 ───────────────────────────────────────────────────────────────
  async function createOrganisation() {
    setWhyRefused(null);
    if (!isAnAddress(billingEmail)) {
      setWhyRefused(copy.NOT_AN_EMAIL);
      return;
    }
    try {
      const made = await create.mutateAsync({
        data: { name: name.trim(), billingEmail: billingEmail.trim() },
      });
      setOrg({ orgId: made.orgId, name: made.name });
      setStep("seats");
    } catch (e) {
      setWhyRefused(sentenceOf(e));
    }
  }

  // ── step 3 ───────────────────────────────────────────────────────────────
  async function goToTheProvider() {
    if (!org) return;
    setPay("redirecting");
    try {
      const page = await openPage.mutateAsync({
        orgId: org.orgId,
        data: { plan: PLAN, seats },
      });
      // **Held before leaving, not after.** The browser is about to leave this
      // origin; anything written after `assign` may never run.
      window.sessionStorage.setItem(
        HELD,
        JSON.stringify({
          orgId: org.orgId,
          name: org.name,
          seats,
          shape,
          /* **Whatever the onboarding handed down, carried across.** Spread
             rather than two named keys, so this call site does not have to
             change again when a third thing has to survive the round trip —
             and absent when this flow is reached on its own, which is every
             self-hosted path and the unpaid-administrator one. */
          ...carry,
        } satisfies Held),
      );
      window.location.assign(page.url);
    } catch (e) {
      setPay(outcomeOf(e));
      setWhyRefused(sentenceOf(e));
    }
  }

  /**
   * Where the chevron goes from here, or nothing where there is nowhere.
   *
   * **Three places it is absent, and each is a different reason.** Step 1
   * has no step before it. A resumed step 2 has one, and it is done —
   * going there would make a second organisation. And the summary while the
   * payment is being recorded has one, but the money has moved and the flow
   * is no longer somebody's to walk.
   *
   * The machine step is skipped in both directions, so somebody on a
   * three-step flow is never offered a step the indicator does not have.
   */
  function backFrom(at: Step): (() => void) | undefined {
    if (at === "organisation") return undefined;
    if (at === "seats") return stepOneIsDone ? undefined : () => setStep("organisation");
    if (at === "machines") return () => setStep("seats");
    return pay === "finishing" ? undefined : () => setStep(offerable ? "machines" : "seats");
  }

  const number = NUMBER[step];
  const state =
    step === "organisation"
      ? create.isPending
        ? "busy"
        : name.trim()
          ? "ready"
          : "empty"
      : step === "seats"
        ? /* Six states, ordered rather than independent, widest first.
             `resumed` is about how the screen was reached and changes a
             control; the two catalogue ones change what is on the card —
             the priced row is absent in both — and the three seat ones
             only change which stepper button is live. */
          stepOneIsDone
          ? "resumed"
          : offerable === null
            ? "catalogue-pending"
            : !offerable
              ? "no-machines-to-rent"
              : seats >= MAX_SEATS
                ? "at-ceiling"
                : seats <= 1
                  ? "one-seat"
                  : "ready"
        : step === "machines"
          ? /* Three where there were five. `catalogue-empty` is gone because
               that catalogue is no longer a step, and `out-of-stock-row` is
               gone because those rows are not drawn. */
            shape
            ? "chosen"
            : manyRegions
              ? "many-regions"
              : "none-chosen"
          : /* The summary says whether it has a second row, because that is
               the difference a test is asserting about it. */
            pay === "summary" && chosenShape
            ? "summary-with-machine"
            : pay;

  return (
    <div className="first" data-testid="org-step" data-step={number} data-state={state}>
      <div className="card">
        {/* **The way back is a chevron up here, on every step that has
            one.** Step 1's own *Back* leaves the flow rather than going
            back a step, so it stays where it is, at the bottom, named. */}
        <CardHeader on={number} of={howManySteps} back={backFrom(step)} />

        {step === "organisation" && (
          <>
            <h1>{copy.YOUR_ORGANISATION}</h1>
            <label className="in" data-testid="org-name">
              <Icon of={Building2} size={16} className="shrink-0 text-mute" />
              <input
                autoFocus
                value={name}
                onChange={(e) => setName(e.target.value)}
                placeholder={copy.ORG_NAME}
                aria-label={copy.ORG_NAME}
                className="bg-transparent placeholder:text-mute focus:outline-none"
              />
            </label>
            <label className="in mt-2.5" data-testid="org-billing-email">
              <Icon of={Mail} size={16} className="shrink-0 text-mute" />
              <input
                value={billingEmail}
                onChange={(e) => setBillingEmail(e.target.value)}
                placeholder={copy.BILLING_EMAIL}
                aria-label={copy.BILLING_EMAIL}
                spellCheck={false}
                autoCapitalize="off"
                autoCorrect="off"
                className="bg-transparent placeholder:text-mute focus:outline-none"
              />
            </label>
            {whyRefused && <Bad id="org-error">{whyRefused}</Bad>}
            <button
              data-testid="org-create"
              disabled={!name.trim() || create.isPending}
              onClick={() => void createOrganisation()}
              className="btn primary go"
            >
              {create.isPending ? <Loader2 className="h-4 w-4 animate-spin" /> : copy.CONTINUE}
            </button>
            <button
              onClick={onLeave}
              className="alt block w-full bg-transparent hover:text-bone"
            >
              {copy.BACK}
            </button>
          </>
        )}

        {step === "seats" && (
          <>
            <h1>{copy.YOUR_PLAN}</h1>

            {/* **Five facts, and every one of them is enforced or true.**
                Checked against the server rather than assumed, because a
                restriction the server does not hold is one that can never be
                introduced later — the same argument that took retention off
                this card the first time. `max_concurrent_sessions` is null on
                every plan on purpose, no workspace ceiling exists at all, and
                `plans.max_machines` bounds nothing: a test rents three
                machines against a ceiling of zero.

                No `w-full` on the rows. `.r` is `width: calc(100% + 28px);
                margin: 0 -14px` — a deliberate symmetric bleed — and a
                utility class beats a component-layer rule, so `w-full` takes
                the width back to 100% and leaves the negative margin behind.
                Invisible inside 40px of desk padding, and not at 16px. */}
            <div className="mt-5">
              <FactRow
                id="plan-seats"
                icon={Users}
                label={copy.SEATS}
                said={copy.eachSeat(copy.perMonth(money(TEAM.centsPerSeat)))}
                loud
              />
              <FactRow
                id="plan-machines-own"
                icon={HardDrive}
                label={copy.MACHINES_YOU_OWN}
                said={copy.UNLIMITED}
              />
              <FactRow
                id="plan-unmetered"
                icon={Layers}
                label={copy.WORKSPACES_AND_AGENTS}
                said={copy.UNLIMITED}
              />
              {/* Fourth, so the generous facts land first and the one bound
                  on the card is read after them. Dim rather than bone, which
                  would make the single limit the loudest thing on a card
                  whose subject is that there are almost none. */}
              <FactRow
                id="plan-retention"
                icon={Clock}
                label={copy.RETENTION}
                said={copy.keptFor(TEAM.retentionDays)}
              />
              {/* Last, because it is the only row that costs anything, so it
                  sits where money starts — immediately above the seat
                  control. Absent where there is no price to draw. */}
              {cheapestShape && (
                <FactRow
                  id="plan-machines-cloud"
                  icon={Server}
                  label={copy.CLOUD_MACHINES}
                  said={copy.optional(machines.from(pricePerMonth(cheapestShape)))}
                />
              )}
            </div>

            <div className="mt-5 flex items-center gap-3">
              <div className="flex items-center gap-1 rounded-[11px] bg-overlay p-[3px]">
                {/* 30px is right for a pointer and is under half the area
                    of a fingertip. The variant and not a stylesheet rule,
                    because the size is already an arbitrary utility here and
                    a rule in the sheet cannot win against one. */}
                <button
                  className="btn plain h-[30px] w-[30px] max-[560px]:h-11 max-[560px]:w-11 justify-center p-0"
                  data-testid="seats-less"
                  aria-label={copy.FEWER_SEATS}
                  disabled={seats <= 1}
                  onClick={() => setSeats((n) => Math.max(1, n - 1))}
                >
                  <Minus className="h-[15px] w-[15px]" strokeWidth={2} />
                </button>
                <span
                  data-testid="seats-count"
                  aria-live="polite"
                  aria-label={copy.SEATS}
                  className="min-w-[42px] text-center font-narrow text-title tabular-nums text-bone"
                >
                  {seats}
                </span>
                <button
                  className="btn plain h-[30px] w-[30px] max-[560px]:h-11 max-[560px]:w-11 justify-center p-0"
                  data-testid="seats-more"
                  aria-label={copy.MORE_SEATS}
                  disabled={seats >= MAX_SEATS}
                  onClick={() => setSeats((n) => Math.min(MAX_SEATS, n + 1))}
                >
                  <Plus className="h-[15px] w-[15px]" strokeWidth={2} />
                </button>
              </div>
              <span className="text-ui text-dim">{copy.seatsOf(seats)}</span>
            </div>

            {/* **One line, and it is the total.** The rate is a row in the
                list above; repeating it under the sum was the sum explaining
                its own arithmetic. Read downwards the card is a receipt. */}
            <div className="found" data-testid="seats-total">
              <span className="text-dim">
                <Icon of={Receipt} size={16} />
              </span>
              <span className="tx">
                <b>{copy.perMonth(money(total))}</b>
              </span>
            </div>

            {/* **The one place in the flow that waits on the catalogue.**
                It is the single point where the answer is load-bearing and
                not yet known, it is bounded, and it has had the whole of
                step 1 to resolve. Guessing here is the one thing that would
                put a wrong number of rules on the screen and then correct
                it. Where there is nothing offerable this hands straight to
                the summary and the indicator has said three all along —
                nobody is told a step was removed, because a step that was
                never offered needs no explanation. */}
            <button
              data-testid="seats-continue"
              disabled={offerable === null}
              onClick={() => setStep(offerable ? "machines" : "card")}
              className="btn primary go gap-2"
            >
              {offerable === null ? (
                <Loader2 className="h-4 w-4 animate-spin" />
              ) : (
                copy.CONTINUE
              )}
            </button>
          </>
        )}
        {step === "machines" && (
          <>
            <h1>{copy.MACHINES}</h1>

            {/* Two sentences on a step that now has one control pair at the
                bottom. The first is the referent somebody ninety seconds
                into a signup does not have; the second is the only thing on
                the screen telling a person who already owns a machine that
                they need not rent one. */}
            <p>{copy.AGENTS_RUN_ON}</p>
            <div
              role="radiogroup"
              aria-label={copy.MACHINES}
              data-testid="machines-list"
              className="mt-5"
              onKeyDown={moveBetweenRows}
            >
              {offered.map((s) => (
                <MachineRow
                  key={`${s.code}:${s.region}`}
                  shape={s}
                  on={shape === s.code}
                  where={manyRegions}
                  /* A second press on the chosen row clears it, which is
                     what makes this a choice somebody can take back
                     without leaving the step. */
                  onPick={() => setShape((at) => (at === s.code ? null : s.code))}
                />
              ))}
            </div>

            {/* **`CHARGED_ONCE_READY` was here and is deleted.** Nothing is
                charged at this step at all: the lease opens after the
                subscription is recorded and billing starts at
                `POST /v1/machines/{ref}/installed`. The fact survives one
                screen later, where `pay-total-machine` draws the row as
                `onceItIsReady(price)` — the rule on the figure it is about,
                beside the charge, at the moment money is committed. Said
                here as well it was said twice, and this was the weaker one.

                **Which makes that row load-bearing.** If `pay-total-machine`
                ever stops drawing `onceItIsReady`, the fact is gone from the
                product and this deletion becomes a real loss. Nothing in the
                code will say so, so it is said here. */}

            <button
              data-testid="machines-continue"
              disabled={!shape}
              onClick={() => setStep("card")}
              className="btn primary go"
            >
              {copy.CONTINUE}
            </button>
            {/* **A dead Continue beside a live alternative is the whole of
                how the step says it is optional.** No sentence underneath
                says so: a line explaining that a button does what it says is
                reassurance about something the interface demonstrates.

                And the alternative states the choice rather than declining
                the offer. It is the only control in the flow that points at
                the free row on the card before it. */}
            <button
              data-testid="machines-skip"
              onClick={() => {
                setShape(null);
                setStep("card");
              }}
              className="alt block w-full bg-transparent hover:text-bone"
            >
              {copy.OWN_MACHINE}
            </button>
          </>
        )}

        {step === "card" && (
          <>
            <h1 data-testid="pay-state">
              {pay === "finishing" ? copy.settingUp(org?.name ?? "") : copy.WHAT_YOU_ARE_BUYING}
            </h1>

            <div className="found" data-testid="pay-total-seats">
              <span className="text-dim">
                <Icon of={Receipt} size={16} />
              </span>
              <span className="tx">
                <b>{copy.perMonth(money(total))}</b>
                <s>{copy.planSeats(TEAM.name, seats)}</s>
              </span>
            </div>

            {/* **Two charges on two clocks, and no second sentence.** The
                artifact proposed one — *The machine is charged once it is
                ready.* — and it is not written: `onceItIsReady` puts the
                rule on the machine's own figure, so the line under these
                rows needs no clause saying which charge it means. It is also
                the row `Configuration → Machines` draws five minutes later,
                so the machine chosen here is the machine seen there. */}
            {chosenShape && (
              <div className="found" data-testid="pay-total-machine">
                <span className="text-dim">
                  <Icon of={Server} size={16} />
                </span>
                <span className="tx">
                  <b>{machines.onceItIsReady(pricePerMonth(chosenShape.pricePerMonth))}</b>
                  <s>{chosenShape.displayName}</s>
                </span>
              </div>
            )}

            {pay !== "finishing" && (
              <p className="alt mt-3 text-left" data-testid="pay-today">
                {copy.chargedToday(money(total))}
              </p>
            )}

            {/* **The refusal's own words where there are any.** This drew
                `PROVIDER_SILENT` unconditionally, and `whyRefused` was set
                beside it and never read — so every refusal that was not a
                402 read as *the payment provider didn't answer*, including
                the ones where it answered and said no. The cost was not
                cosmetic: the owner's resubscribe screen drew it for a
                `409 already_subscribed` the server had translated into a
                400 carrying *This organisation already has a subscription.
                Nothing was charged.*, and a day went into looking for a
                timeout that was never there.

                `translate` on the server states the contract this now
                keeps: Firetower Cloud's refusals are written for a customer
                to read and are passed through rather than rephrased. */}
            {pay === "down" && <Bad id="pay-error">{whyRefused ?? copy.PROVIDER_SILENT}</Bad>}
            {pay === "declined" && <Bad id="pay-error">{copy.DECLINED}</Bad>}

            {pay === "finishing" ? (
              <button className="btn primary go gap-2" disabled>
                <Loader2 className="h-4 w-4 animate-spin" />
              </button>
            ) : pay === "down" ? (
              <button
                data-testid="pay-retry"
                onClick={() => void (org ? finishOrPay() : undefined)}
                className="btn primary go"
              >
                {copy.TRY_AGAIN}
              </button>
            ) : pay === "declined" ? (
              <button
                data-testid="pay-change-card"
                onClick={() => void goToTheProvider()}
                className="btn primary go"
              >
                {copy.CHANGE_CARD}
              </button>
            ) : (
              <button
                data-testid="pay-continue"
                disabled={pay === "redirecting"}
                onClick={() => void goToTheProvider()}
                className="btn primary go"
              >
                {copy.CONTINUE_TO_STRIPE}
              </button>
            )}

            {/* **Empty, and present only while handing off.** The page it
                stands for is the provider's, and this element exists so the
                hand-off is a state a test can assert. */}
            {pay === "redirecting" && <span data-testid="pay-hosted" hidden />}
          </>
        )}

        {/* **The exit, on every step rather than on one.**
            `step` is where somebody is in a purchase; wanting to stop
            paying for an organisation is not a step in it, and an exit that
            existed only on step 2 would vanish the moment somebody pressed
            Continue to look at the price. It is last in the card for the
            reason step 1's *Back* is last: it leaves, rather than moving.

            **Quiet, and not a danger button.** The red one belongs in
            Configuration, where somebody went looking for it. Here it is
            the alternative to paying and should not read as the thing to
            press — but it is named with the organisation, because a bare
            *Delete* under a payment form is the one word somebody should
            never press by accident. The confirmation carries the rest. */}
        {unpaid && !returning && (
          <>
            <button
              type="button"
              data-testid="paywall-delete-organisation"
              disabled={leaving.pending}
              onClick={() => void leaving.go()}
              className="alt block w-full bg-transparent hover:text-brick"
            >
              {leaving.pending ? removing.DELETING : removing.button(unpaid.name)}
            </button>
            {leaving.said && <Bad id="paywall-delete-error">{leaving.said}</Bad>}
          </>
        )}
      </div>
    </div>
  );

  /**
   * **Try again**, which means two different things depending on where it
   * failed.
   *
   * Coming back from the provider, the money has moved and what failed is
   * recording it — so the retry is the recording. Before leaving, nothing has
   * moved and the retry is the hand-off. Reading the held purchase is what
   * tells them apart, and getting it wrong would either charge somebody twice
   * or strand a payment nobody wrote down.
   */
  function finishOrPay() {
    if (!org) return;
    if (window.sessionStorage.getItem(HELD)) {
      setPay("finishing");
      return finish(org.orgId, seats, shape);
    }
    return goToTheProvider();
  }
}

/**
 * What is carried across the hand-off to the provider's page.
 *
 * **`shape` is optional because an older one does not have it.** Somebody
 * mid-purchase when this build deploys left with `{ orgId, name, seats }`
 * and comes back to a reader that knows about machines; reading that as a
 * failure would strand a payment that has already been taken. Absent is
 * *none chosen*, which is what it was.
 */
/**
 * What a browser carries across the provider and back.
 *
 * Four keys the purchase has always had, and two the onboarding added. The
 * two are optional for the same reason `shape` is: a build that returns
 * holding a blob written before they existed must come back to a finished
 * organisation rather than a broken screen. See [`heldFrom`].
 */
type Held = {
  orgId: string;
  name: string;
  seats: number;
  shape?: ShapeCode | null;
  /**
   * The job somebody asked for at step 2 of the onboarding, held because
   * nothing can start it until the last step.
   *
   * It leaves this origin in `sessionStorage` and comes back, which is the
   * only part of the flow that is not simply client-side state. Progress is
   * client-side by decision; this is not persistence, it is the same tab
   * finishing the same purchase.
   */
  ask?: string;
  /** Whether a computer of their own was chosen, which is what makes the flow eight steps. */
  own?: boolean;
};
const HELD = "firetower.buying-an-organisation";

/**
 * The purchase this browser left with, if it has just come back from paying.
 *
 * Two conditions and **both are required**. The address says a payment
 * succeeded; the held purchase says which one, and is the only thing that
 * survives the browser leaving this origin. Either alone is somebody who
 * arrived another way, and finishing a purchase for them would record a
 * payment that may not exist.
 */
function heldReturn(): Held | null {
  if (typeof window === "undefined") return null;
  if (!window.location.hash.startsWith("#/organisation/paid")) return null;
  return heldFrom(window.sessionStorage?.getItem(HELD) ?? null);
}

/**
 * The held purchase, read from what `sessionStorage` has.
 *
 * **A value written by an older build still reads.** Somebody mid-purchase
 * when a build deploys left with `{ orgId, name, seats }` and comes back to
 * a reader that also knows about machines; `shape` is absent, which is
 * *none chosen* and is exactly what it was. Refusing it would strand a
 * payment that has already been taken, on the one screen where that is the
 * most expensive thing this product can do.
 *
 * A value that cannot be parsed at all is a different thing and is still
 * refused: it is not a purchase to finish, and the summary step is where
 * they land with nothing charged twice.
 */
export function heldFrom(raw: string | null): Held | null {
  if (!raw) return null;
  try {
    const held = JSON.parse(raw) as Held;
    /* The three the hand-off has always written. Anything missing one of
       them is not a purchase this build left with. */
    if (typeof held?.orgId !== "string" || typeof held?.seats !== "number") return null;
    /* **The onboarding's two, narrowed rather than trusted.** They are
       optional, so absent is a state — a blob from a build before the
       onboarding, or a purchase that did not come through it. Absent means
       *no job was asked for* and *a Firetower machine*, which is what both
       meant before they existed.

       Narrowed because `JSON.parse` answers `any` and these two are
       *spent*: `ask` becomes the first message of a real session and `own`
       decides how many steps the flow has. A number where a string belongs
       would be rendered into a session; `"false"` is truthy and would put
       somebody on the wrong path. Neither is worth refusing a paid-for
       purchase over, so the wrong type is dropped to absent rather than
       failing the parse. */
    return {
      ...held,
      ask: typeof held.ask === "string" ? held.ask : undefined,
      own: typeof held.own === "boolean" ? held.own : undefined,
    };
  } catch {
    return null;
  }
}

/**
 * The shape of an address, checked here only so the refusal arrives without a
 * round trip.
 *
 * **The server's check is the one that decides.** This is the same shape its
 * refusals are about, and a second rule here that disagreed would refuse
 * addresses the server accepts.
 */
function isAnAddress(value: string): boolean {
  const trimmed = value.trim();
  return /^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(trimmed);
}

/** The status on a refusal, where the client put one there. */
function statusOf(error: unknown): number | undefined {
  return typeof error === "object" && error && "status" in error
    ? (error as { status?: number }).status
    : undefined;
}

/**
 * Which card-step state a refusal leaves the screen in.
 *
 * **One function rather than a ternary at each call site**, and that is the
 * point: there are two places a payment can be refused — handing off and
 * coming back — and a copy of this rule at each is a copy that can be
 * subtly, silently different. A mutation run found exactly that: with the
 * decision written twice, changing one of them left a source-level
 * assertion green.
 *
 * **402 and nothing else is a decline.** A decline is permanent and wants a
 * different card; everything else is temporary and wants the same button
 * again. Reading either as the other is the mistake
 * `machines::copy::MACHINE_REFUSED` was rewritten to stop making: somebody
 * told their card was declined replaces a perfectly good card.
 */
export function outcomeOf(error: unknown): Pay {
  return statusOf(error) === 402 ? "declined" : "down";
}

/** The code on a refusal, where the client put one there. */
function codeOf(error: unknown): string | undefined {
  const code =
    typeof error === "object" && error && "code" in error
      ? (error as { code?: unknown }).code
      : undefined;
  return typeof code === "string" && code ? code : undefined;
}

/**
 * The codes this screen answers with a sentence of its own.
 *
 * **Read off the code and never off the prose**, which is the rule
 * `ErrorCode::ConnectorNeedsClient` states one repository over: a screen that
 * told two refusals apart by their words works until somebody rewords one of
 * them, and then it silently stops.
 *
 * - `SupplierUnavailable` is the exact condition `PROVIDER_SILENT` is written
 *   for — `translate` answers it for a Firetower Cloud that could not be
 *   reached, timed out, or sent a body this build cannot read.
 * - `Internal` is `client/http.ts`'s own code for a response it could not
 *   parse, where the message it carries is `res.statusText` — *Bad Gateway* is
 *   not a sentence for somebody holding a card.
 *
 * `PaymentDeclined` is not here because it never reaches this function: 402
 * is the one status `outcomeOf` reads as a decline, and that state draws
 * `DECLINED` with **Change card** beside it.
 */
const OUR_OWN_SENTENCE = ["SupplierUnavailable", "Internal"];

/**
 * What a refusal says on the card step.
 *
 * **The server's sentence where it sent one, and `PROVIDER_SILENT` where
 * nobody answered.** One function rather than the same `??` at each call
 * site, for `outcomeOf`'s reason one comment up: there are three places a
 * refusal reaches this screen and a copy of the rule at each is a copy that
 * can drift. It already had — and worse, the card step held no copy of it at
 * all and drew `PROVIDER_SILENT` whatever the server had said.
 *
 * That is what the owner's resubscribe screen showed him. Firetower Cloud
 * answered `409 already_subscribed`, `translate` passed its sentence through
 * as a 400, and the screen drew *the payment provider didn't answer* over the
 * top of it. The provider answered; nobody read it.
 *
 * **A refusal with no code is a provider that did not answer**, which is the
 * fetch that never completed and the timeout. `PROVIDER_SILENT` is the true
 * sentence for those, which is why it stays as the fallback rather than being
 * replaced.
 */
function sentenceOf(error: unknown): string {
  const code = codeOf(error);
  if (!code || OUR_OWN_SENTENCE.includes(code)) return copy.PROVIDER_SILENT;
  return messageOf(error) ?? copy.PROVIDER_SILENT;
}

/**
 * The server's own sentence, where it sent one.
 *
 * Preferred over anything written here: Firetower Cloud's refusals about
 * plans and seat counts are already written for a customer to read, and a
 * second phrasing of one refusal is a second thing to keep right.
 * `api::selling::translate` passes its `message` through unchanged for
 * exactly this to draw.
 *
 * **It reads `message`, which is where the sentence is.** It used to read
 * `error.data.message`, and `ApiError` has no `data`: `ApiError.from` builds
 * `new ApiError(body.code, body.message, status)`, so the server's words land
 * on `Error.message` — the property every other screen in this app draws,
 * `CreateCloudMachine`'s `rent.error.message` among them. So this returned
 * `undefined` for every refusal there has ever been, and the one caller that
 * did read it fell back to `PROVIDER_SILENT` every time. The field it was
 * looking for existed in no version of this client.
 */
function messageOf(error: unknown): string | undefined {
  if (typeof error !== "object" || !error) return undefined;
  const { message } = error as { message?: unknown };
  return typeof message === "string" && message ? message : undefined;
}

/**
 * What the suite reaches in rather than re-implementing.
 *
 * One named export instead of several, so what a test may see is a list in
 * this file rather than whatever happens to be exported.
 */
export const __test = {
  /* The machine step's row, so that what it draws can be asserted on the
     markup it draws rather than on the source that draws it. `ShapeRow` is
     exported from `CreateCloudMachine` for the same reason. */
  MachineRow,
  money,
  isAnAddress,
  outcomeOf,
  sentenceOf,
  offeredShapes,
  rentsMachines,
  stepsOf,
  anythingOfferable,
  heldFrom,
  MAX_SEATS,
  TEAM,
};
