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
 * | 3 Machines | nothing. Optional, skippable, held with the seats — **and absent where the deployment rents no machines** | here |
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
 * **And where there is no supplier the step does not exist.** The
 * rented-machine routes are mounted only on an installation that has one,
 * so the catalogue answers 404 rather than an empty list — which is what
 * Firetower Cloud answers today. Those are two different facts and the flow
 * draws them differently: no supplier is three steps and no mention of
 * machines, an empty catalogue is four steps and a step that says there is
 * nothing to rent. Anything else that goes wrong is *not proven absent* and
 * keeps the step. See [`rentsMachines`].
 *
 * **The lease is opened after the subscription is recorded**, which is the
 * artifact's order and the right one — a machine asked for before the
 * subscription exists would belong to an organisation that may never be paid
 * for. That is why [`Held`] carries the chosen shape across the hand-off,
 * and why a held value written by an older build, which has no shape in it,
 * has to read as *none chosen* rather than fail.
 *
 * **One plan.** The artifact draws Team and Business; the product owner's
 * instruction is one plan for now, so only Team is purchasable. The
 * Enterprise line above the stepper stays, because it is what explains the
 * ceiling the **+** stops at without a second message appearing to explain
 * it.
 *
 * ## Where the money is, and is not
 *
 * **Firetower draws no card field in any state.** The only thing that comes
 * back from the server is a URL, and the only thing this component does with
 * it is navigate. That is what keeps this repository out of PCI scope.
 */
import { useEffect, useRef, useState } from "react";
import { Building2, Check, Loader2, Mail, Minus, Plus, Receipt, Server } from "lucide-react";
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
import { perMonth as pricePerMonth } from "~/api/money";
import { Icon } from "~/components/ui";
import * as copy from "~/ui/org-copy";
import * as machines from "~/ui/config/machines-copy";

/**
 * The seat ceiling, which is `Subscribe.seats`' maximum on the far side.
 *
 * At the ceiling the **+** is disabled and nothing new appears to explain it,
 * because the Enterprise line above already says *More than 50 seats* and
 * that is the answer. A team of sixty cannot buy self-serve, and the screen
 * that tells them so is the one they are already looking at.
 */
const MAX_SEATS = 50;

/** The only plan sold here today. */
const PLAN = "team";

/**
 * What a seat costs, and how long history is kept, as the catalogue has it.
 *
 * **Held here rather than read**, and that is a known limitation rather than
 * a decision: `GET /v1/plans` is Firetower Cloud's and there is no Firetower
 * route that proxies it, so there is nothing on this surface to read. The
 * figure the customer is actually charged is the provider's and comes back on
 * the invoice — `pay-today` shows what *will* be charged and the organisation
 * is created against what *was*. A catalogue that moved would make this
 * screen quote the old price, which is why it is named here and why the
 * follow-on ticket is a plans proxy.
 */
const TEAM = { name: "Team", centsPerSeat: 2500, retentionDays: 90 };

/** Enterprise, for the line that explains the ceiling. Not purchasable. */
const ENTERPRISE_FLOOR_CENTS = 150_000;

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
 * **In stock first, and nothing is hidden.** `inStock` is documented as a
 * hint that under-reports — a size reported unavailable has been created
 * successfully and the machine booted — so it orders the list and labels the
 * row. The row stays choosable, and a lease that waits is `awaiting_stock`,
 * which is not a failure and charges nothing.
 *
 * `filter` before `sort`, so the catalogue's own array is never reordered
 * under the query cache that holds it.
 */
export function offeredShapes(shapes: Shape[]): Shape[] {
  return shapes
    .filter((s) => s.kind === "general" && s.term === "prorated")
    .sort((a, b) => Number(b.inStock) - Number(a.inStock));
}

/** Integer money, formatted. Nothing here multiplies a float by a seat count. */
export function money(cents: number): string {
  const whole = Math.trunc(cents / 100);
  const part = Math.abs(cents % 100);
  return part === 0 ? `$${whole}` : `$${whole}.${String(part).padStart(2, "0")}`;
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
 * How many rules the indicator draws, and which one each step lights.
 *
 * **Both halves move together or neither does.** A total of four over a
 * flow that delivers three is the lie this flow's copy module already
 * argues against; a total of three with the last step still numbered four
 * is a dead number and an unlit rule. They are returned from one place so
 * that they cannot disagree.
 */
export function stepsOf(rents: boolean): { total: number; number: Record<Step, number> } {
  return {
    total: rents ? 4 : 3,
    number: { organisation: 1, seats: 2, machines: 3, card: rents ? 4 : 3 },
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

/** The rules. Three of them where this deployment rents no machines. */
function Steps({ on, of }: { on: number; of: number }) {
  return (
    <div className="steps" role="img" aria-label={copy.stepOf(on, of)}>
      {Array.from({ length: of }, (_, i) => (
        <i key={i} data-on={i + 1 <= on ? "true" : "false"} />
      ))}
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
 * **`CreateCloudMachine`'s six columns reduced to three facts**, because the
 * decision here is not the decision there. The full sheet is for somebody
 * choosing a machine; this is somebody ninety seconds into a signup, on a
 * phone, who wants to know how big and how much. So: the catalogue's own
 * display name, the disk under it — the one specification the name leaves
 * out — and the price.
 *
 * **Out of stock is marked, never hidden and never disabled.** The flag
 * under-reports, a row that vanishes says the size does not exist, and
 * asking for one is how a lease comes to be waiting for stock. Nothing is
 * charged while it waits.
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
  const said = [
    copy.diskOf(shape.diskGb),
    where ? shape.regionLabel || shape.region : null,
    shape.inStock ? null : machines.NONE_RIGHT_NOW,
  ]
    .filter(Boolean)
    .join(" · ");

  return (
    <button
      className="r"
      role="radio"
      aria-checked={on}
      data-testid={`machine-shape-${shape.code}`}
      data-stock={shape.inStock ? undefined : "none"}
      onClick={onPick}
    >
      <span className="g">
        <Icon of={Server} size={16} />
      </span>
      <span className="tx">
        <b>{shape.displayName}</b>
        <s>{said}</s>
      </span>
      {/* One dim line, which is how `Configuration → Machines` already draws
          a machine's price — so the row chosen here is the row seen there.
          The amount carries its own currency from the catalogue; there is no
          symbol written down in this file. */}
      <span className="said text-right">{pricePerMonth(shape.pricePerMonth)}</span>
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
}: {
  email: string;
  unpaid?: { orgId: string; name: string } | null;
  onLeave: () => void;
  onDone: () => void;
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
  /* Step 1's answer, filled in. It is the name on the organisation that was
     created, so somebody who steps *back* to the first screen finds what
     they typed rather than an empty field. The billing address is not kept
     anywhere on this side — it went to Firetower Cloud — so the account's
     own is the honest default, which is what the first-time flow uses. */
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
   * **Three steps or four**, decided by the probe alone.
   *
   * Read off the probe and never off whichever ask answered last, which is
   * what keeps it steady: a second query is a fresh cache entry with no
   * error in it, so a deployment with no supplier would otherwise answer
   * *no* and then *unknown* and then *no* again, and the indicator would
   * count 3, 4, 3 on the way. The probe is asked once, keeps its 404, and
   * never moves.
   */
  const rents = rentsMachines(probe.error);
  const { total: howManySteps, number: NUMBER } = stepsOf(rents);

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

  const offered = offeredShapes(reading.data ?? []);

  /**
   * An empty catalogue, **told apart from a slow one**.
   *
   * Firetower Cloud publishes nothing while stock is being arranged, which
   * is a state and not an error. A catalogue still in flight is not that
   * state, so the question is only asked once the query has settled.
   */
  const nothingToRent = rents && !reading.isPending && offered.length === 0;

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
      setWhyRefused(messageOf(e) ?? copy.PROVIDER_SILENT);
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
        JSON.stringify({ orgId: org.orgId, name: org.name, seats, shape } satisfies Held),
      );
      window.location.assign(page.url);
    } catch (e) {
      setPay(outcomeOf(e));
      setWhyRefused(messageOf(e) ?? copy.PROVIDER_SILENT);
    }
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
        ? seats >= MAX_SEATS
          ? "at-ceiling"
          : "team"
        : step === "machines"
          ? /* Four states, and they are ordered rather than independent: an
               empty catalogue has no rows to choose from, a chosen row is
               what the step is for, and an out-of-stock row is a fact about
               the list that only shows while nothing is chosen. A catalogue
               still in flight is `none-chosen`, because nothing is. */
            nothingToRent
            ? "catalogue-empty"
            : shape
              ? "chosen"
              : offered.some((s) => !s.inStock)
                ? "out-of-stock-row"
                : "none-chosen"
          : /* The summary says whether it has a second row, because that is
               the difference a test is asserting about it. */
            pay === "summary" && chosenShape
            ? "summary-with-machine"
            : pay;

  return (
    <div className="first" data-testid="org-step" data-step={number} data-state={state}>
      <div className="card">
        <Steps on={number} of={howManySteps} />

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
            <h1>{copy.SEATS}</h1>

            <div role="radiogroup" aria-label="Plan" className="mt-5">
              {/* **No `w-full`.** `.r` is `width: calc(100% + 28px); margin:
                  0 -14px` — a deliberate symmetric bleed, so the row's fill
                  reaches past the text. A utility class beats a
                  component-layer rule, so `w-full` took the width back to
                  100% and left the negative margin: the row sat 14px left of
                  everything around it and stopped 14px short on the right.
                  Invisible inside 40px of desk padding, and not at 16px. */}
              <button className="r" role="radio" aria-checked="true" data-testid="plan-team">
                <span className="g">
                  <Icon of={Building2} size={16} />
                </span>
                <span className="tx">
                  <b>{TEAM.name}</b>
                  <s>{copy.historyOf(TEAM.retentionDays)}</s>
                </span>
                <span className="said text-right">
                  <b className="font-medium text-bone">{money(TEAM.centsPerSeat)}</b>
                  <br />
                  <span className="text-meta">{copy.PER_SEAT}</span>
                </span>
                <span className="g text-bone">
                  <Icon of={Check} size={16} />
                </span>
              </button>
            </div>

            {/* The line that explains the ceiling the stepper stops at. */}
            <div className="whereto mt-3.5" data-testid="plan-enterprise">
              <span className="g">
                <Icon of={Building2} size={16} />
              </span>
              <p>
                <b>{copy.ENTERPRISE}</b>{" "}
                {copy.enterpriseBody(MAX_SEATS, money(ENTERPRISE_FLOOR_CENTS))}
              </p>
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
              <span className="text-ui text-dim">{copy.planSeats(TEAM.name, seats)}</span>
            </div>

            <p className="alt mt-3 text-left">{copy.WHAT_A_SEAT_IS}</p>

            <div className="found" data-testid="seats-total">
              <span className="text-dim">
                <Icon of={Receipt} size={16} />
              </span>
              <span className="tx">
                <b>{copy.perMonth(money(total))}</b>
                <s>{copy.planSeats(TEAM.name, seats)}</s>
              </span>
            </div>

            {/* **Where there is no supplier there is no step 3**, so the
                seats step hands straight over to the summary and the
                indicator above has already said three all along. Nobody is
                told anything: a step that was never offered needs no
                explanation. */}
            <button
              onClick={() => setStep(rents ? "machines" : "card")}
              className="btn primary go"
            >
              {copy.CONTINUE}
            </button>
            <button
              data-testid="org-back"
              onClick={() => setStep("organisation")}
              className="alt block w-full bg-transparent hover:text-bone"
            >
              {copy.BACK}
            </button>
          </>
        )}

        {step === "machines" && (
          <>
            <h1>{copy.MACHINES}</h1>

            {nothingToRent ? (
              /* **Not an error, and not a skipped step.** The indicator may
                 not say four and deliver three, on the screen before a
                 charge. The forward control is Continue rather than Not now
                 — *not now* is a word for declining something offered, and
                 nothing is offered. `AGENTS_RUN_ON` goes with the list:
                 *Rent one now* is false when there is nothing to rent. */
              <p data-testid="machines-none">{machines.NOTHING_TO_RENT}</p>
            ) : (
              <>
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
                <p className="alt mt-3 text-left">{machines.CHARGED_ONCE_READY}</p>
              </>
            )}

            <button
              data-testid="machines-continue"
              disabled={!nothingToRent && !shape}
              onClick={() => setStep("card")}
              className="btn primary go"
            >
              {copy.CONTINUE}
            </button>
            {/* **A dead Continue beside a live Not now is the whole of how
                the step says it is optional.** No sentence underneath says
                so: a line explaining that a button does what it says is
                reassurance about something the interface demonstrates. */}
            {!nothingToRent && (
              <button
                data-testid="machines-skip"
                onClick={() => {
                  setShape(null);
                  setStep("card");
                }}
                className="alt block w-full bg-transparent hover:text-bone"
              >
                {copy.NOT_NOW}
              </button>
            )}
            <button
              data-testid="org-back"
              onClick={() => setStep("seats")}
              className="alt block w-full bg-transparent hover:text-bone"
            >
              {copy.BACK}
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

            {pay === "down" && <Bad id="pay-error">{copy.PROVIDER_SILENT}</Bad>}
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

            {pay !== "finishing" && (
              <button
                data-testid="org-back"
                onClick={() => setStep(rents ? "machines" : "seats")}
                className="alt block w-full bg-transparent hover:text-bone"
              >
                {copy.BACK}
              </button>
            )}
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
type Held = { orgId: string; name: string; seats: number; shape?: ShapeCode | null };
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
    return held;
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

/**
 * The server's own sentence, where it sent one.
 *
 * Preferred over anything written here: Firetower Cloud's refusals about
 * plans and seat counts are already written for a customer to read, and a
 * second phrasing of one refusal is a second thing to keep right.
 */
function messageOf(error: unknown): string | undefined {
  if (typeof error !== "object" || !error) return undefined;
  const body = (error as { data?: { message?: string } }).data;
  return typeof body?.message === "string" && body.message ? body.message : undefined;
}

/**
 * What the suite reaches in rather than re-implementing.
 *
 * One named export instead of several, so what a test may see is a list in
 * this file rather than whatever happens to be exported.
 */
export const __test = {
  money,
  isAnAddress,
  outcomeOf,
  offeredShapes,
  rentsMachines,
  stepsOf,
  heldFrom,
  MAX_SEATS,
  TEAM,
};
