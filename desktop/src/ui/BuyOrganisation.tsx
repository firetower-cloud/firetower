/**
 * Three steps, a page on somebody else's domain, and an organisation.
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
 * | 3 Card | nothing on this side | → the provider's page |
 * | return | the subscription, recorded. **Charged** | here |
 *
 * The artifact draws the third step as Checkout in **setup** mode, storing a
 * card, with the charge taken afterwards by the control plane. Stripe refuses
 * two of the options the product owner then settled in that mode — asked of
 * Stripe rather than read off a page — so the page subscribes instead and the
 * return records what it made. Nothing on this surface changes: the screens,
 * the copy and the order are the artifact's.
 *
 * **The artifact's machine step is not built here.** It is optional,
 * skippable, writes nothing, and the brief is explicit that it is out of
 * scope unless it is needed to reach a charge. It is not. So the flow is
 * three steps rather than four, and the indicator says *of 3* — a *Step 2 of
 * 4* over a flow with three steps is a lie about how much is left, on a
 * screen where somebody is about to be charged.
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
import { Building2, Check, Loader2, Mail, Minus, Plus, Receipt } from "lucide-react";
import {
  useCreateMyOrganisation,
  useOpenPaymentPage,
  useRecordSubscription,
} from "~/api/generated/organization/organization";
import { Icon } from "~/components/ui";
import * as copy from "~/ui/org-copy";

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

/** Integer money, formatted. Nothing here multiplies a float by a seat count. */
export function money(cents: number): string {
  const whole = Math.trunc(cents / 100);
  const part = Math.abs(cents % 100);
  return part === 0 ? `$${whole}` : `$${whole}.${String(part).padStart(2, "0")}`;
}

/** Which screen the flow is on. `card` is the third and last. */
type Step = "organisation" | "seats" | "card";

/** What the card step is doing, which the artifact names as its states. */
type Pay = "summary" | "redirecting" | "finishing" | "down" | "declined";

const STEPS = 3;
const NUMBER: Record<Step, number> = { organisation: 1, seats: 2, card: 3 };

/** The four rules, which is three here. See the module note. */
function Steps({ on }: { on: number }) {
  return (
    <div className="steps" role="img" aria-label={copy.stepOf(on, STEPS)}>
      {Array.from({ length: STEPS }, (_, i) => (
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

export function BuyOrganisation({
  /** The account's own address, which pre-fills the billing one. */
  email,
  /** Back to the door, for somebody who changed their mind at the first step. */
  onLeave,
  /** Finished: there is an organisation and it is paid for. */
  onDone,
}: {
  email: string;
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

  const [step, setStep] = useState<Step>(returning ? "card" : "organisation");
  const [name, setName] = useState("");
  const [billingEmail, setBillingEmail] = useState(email);
  const [seats, setSeats] = useState(returning?.seats ?? 1);
  const [org, setOrg] = useState<{ orgId: string; name: string } | null>(
    returning ? { orgId: returning.orgId, name: returning.name } : null,
  );
  const [pay, setPay] = useState<Pay>(returning ? "finishing" : "summary");
  const [whyRefused, setWhyRefused] = useState<string | null>(null);

  const create = useCreateMyOrganisation();
  const openPage = useOpenPaymentPage();
  const record = useRecordSubscription();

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
    void finish(returning.orgId, returning.seats);
    // Once, on arrival. Re-running it would be a second attempt at recording
    // a payment that is already being recorded.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  async function finish(orgId: string, forSeats: number) {
    try {
      await record.mutateAsync({ orgId, data: { plan: PLAN, seats: forSeats } });
      window.sessionStorage.removeItem(HELD);
      onDone();
    } catch (e) {
      // **Declined and unreachable are two different sentences**, and giving
      // somebody the wrong one costs: a decline is permanent and wants a
      // different card, an outage is temporary and wants the same button
      // again. The status is what tells them apart — the server answers 402
      // for one and 502 for the other.
      setPay(outcomeOf(e));
    }
  }

  const total = seats * TEAM.centsPerSeat;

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
        JSON.stringify({ orgId: org.orgId, name: org.name, seats } satisfies Held),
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
        : pay;

  return (
    <div className="first" data-testid="org-step" data-step={number} data-state={state}>
      <div className="card">
        <Steps on={number} />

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
              <button
                className="r w-full"
                role="radio"
                aria-checked="true"
                data-testid="plan-team"
              >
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
                <button
                  className="btn plain h-[30px] w-[30px] justify-center p-0"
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
                  className="btn plain h-[30px] w-[30px] justify-center p-0"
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

            <button onClick={() => setStep("card")} className="btn primary go">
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

        {step === "card" && (
          <>
            <h1 data-testid="pay-state">
              {pay === "finishing" ? copy.settingUp(org?.name ?? "") : copy.ADD_A_CARD}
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
                onClick={() => setStep("seats")}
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
      return finish(org.orgId, seats);
    }
    return goToTheProvider();
  }
}

/** What is carried across the hand-off to the provider's page. */
type Held = { orgId: string; name: string; seats: number };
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
  const held = window.sessionStorage?.getItem(HELD);
  if (!held) return null;
  try {
    return JSON.parse(held) as Held;
  } catch {
    // A value this build cannot read is not a purchase to finish. The card
    // step is where they land, with nothing charged twice.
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
export const __test = { money, isAnAddress, outcomeOf, MAX_SEATS, TEAM };
