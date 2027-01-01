/**
 * The five steps behind the sign-in, and the answers they collect.
 *
 * `sign` is not here. It happens before a session exists — `Connect` draws
 * it, outside `Gate` — so the flow this component owns starts at `where`.
 * The two halves share the surface and the scene and nothing else, which is
 * the whole cost of the split: `Onboarding` takes a step name and `Scene` is
 * a pure function of one.
 *
 * ## The state is client-side, by decision
 *
 * Closing the tab starts over. That was chosen because it is reversible: no
 * migration, no half-finished rows on the server, nothing to clean up if the
 * shape of the flow changes next week. The one exception is the Stripe round
 * trip, which leaves this origin and comes back — `purchase.ts`'s `Held`
 * blob carries the answers across, and that is not persistence, it is the
 * same tab finishing the same purchase.
 *
 * ## What this flow does and does not do
 *
 * **It configures. It does not start anything.** It opened on *What should
 * we do first?*, held that answer across the Stripe round trip and spent it
 * at `ready` on a session — and the owner's note on the whole of it was that
 * the wording *makes you believe something will run in the end but when you
 * end the onboarding, nothing is starting on its own*. The step is deleted
 * and so is everything that existed to serve it: `Answers.ask`, `Held.ask`,
 * the `carry` key, `useCreateSession`, the refusal line on `ready` that
 * carried a session that would not start, and the sentence on that step
 * promising one had.
 *
 * What is left is an organisation, a machine, an agent and some
 * repositories — and `complete_setup`, which is the one call `ready` still
 * makes. See `finish.ts`.
 */
import { useEffect, useRef, useState } from "react";
import { useQueries, useQueryClient } from "@tanstack/react-query";
import { useListShapes } from "~/api/generated/machines/machines";
import {
  getListHostsQueryKey,
  useCreateHost,
  useInstallWorker,
  useProbeHost,
} from "~/api/generated/hosts/hosts";
import type {
  Agent as AgentKind,
  Compute,
  Diagnosis,
  ProviderStatus,
  ShapeCode,
} from "~/api/generated/model";
import {
  useCreateMyOrganisation,
  useOpenPaymentPage,
  useRecordSubscription,
} from "~/api/generated/organization/organization";
import { useRentMachine } from "~/api/generated/machines/machines";
import { useListSchedules } from "~/api/generated/schedules/schedules";
import { outcomeOf, sentenceOf } from "~/ui/BuyOrganisation";
/* **The delete screen's own hook and the paywall's own sentence**, not a
   second copy of either. `useDeleteOrganisation` holds the four things
   there are to get right after a deletion, and `standing.ts` holds the one
   label the schedules control carries. Both were written for
   `BuyOrganisation`, which is where this person used to be sent. */
import { useDeleteOrganisation } from "~/ui/config/use-delete-organisation";
import {
  heldReturn,
  leaveForTheProvider,
  recordAndRent,
  returnedFromTheProvider,
} from "~/ui/purchase";
import {
  catalogueState,
  notAfterA404,
  offeredShapes,
  offersAMachine,
  type CatalogueState,
} from "~/ui/machine-catalogue";
import { Onboarding } from "~/ui/onboarding/Onboarding";
import { Where } from "~/ui/onboarding/steps/Where";
import { Computer } from "~/ui/onboarding/steps/Computer";
import { Pay, type PayState } from "~/ui/onboarding/steps/Pay";
import { Agent } from "~/ui/onboarding/steps/Agent";
import { Code } from "~/ui/onboarding/steps/Code";
import { Ready } from "~/ui/onboarding/steps/Ready";
import { useChooseMachine, useCompleteSetup } from "~/api/generated/setup/setup";
import { useConnect } from "~/ui/config/connect";
import { getListReposQueryKey, useCreateRepo, useListRepos } from "~/api/generated/repos/repos";
import {
  getListProviderReposQueryOptions,
  useListProviders,
} from "~/api/generated/providers/providers";
import { useHostReadiness, useListHosts } from "~/api/generated/hosts/hosts";
import { useSignAgentIn } from "~/api/generated/agents/agents";
import { useCreateAccount, useUpdateAccount } from "~/api/generated/accounts/accounts";
import { useAgents, why } from "~/data";
import { isReady } from "~/components/HostReadiness";
import { carried, factsFor, saidSoFar, type Answers } from "~/ui/onboarding/answers";
import { finish } from "~/ui/onboarding/finish";
import { connectAgent } from "~/ui/onboarding/connect-agent";
import { connectComputer } from "~/ui/onboarding/connect-computer";
import { workerDidNotInstall } from "~/ui/onboarding/onboarding-copy";
import { parseDestination } from "~/api/environments";
import { navigate } from "~/shims/next-navigation";
import { next, orderFor, previous, type Step } from "~/ui/onboarding/steps";
import { openingAt, type Opening, type Organisation } from "~/ui/onboarding/resume";
import { chosenAgentKind, offeredAgents } from "~/ui/onboarding/agents";
import { alreadyHeld, offeredRepos } from "~/ui/onboarding/repositories";

/**
 * A stand-in host, for the render before `/providers` has answered.
 *
 * `useConnect` is a hook and must be called on every render, so it needs a
 * host before there is one. Nothing is ever started against this: the step
 * only draws a host it actually found in the list.
 */
const FALLBACK_HOST = {
  id: "",
  kind: "github",
  label: "GitHub",
  connected: false,
  auth: "device" as const,
  authModes: [],
} as unknown as ProviderStatus;

export function Flow({
  start = "where",
  email = "",
  paid = null,
  unpaid = null,
  ownMachine = false,
  onSignOut,
  onLanded,
}: {
  /**
   * Where to open.
   *
   * The product never passes it — the flow starts at `where`, because `sign`
   * is behind it and `Connect` drew that. It is here so the dev preview can
   * open at a step without walking to it, which is the same thing
   * `Connect`'s `Who` does with `from`.
   */
  start?: Step;
  /** The account's own address, which pre-fills the billing one. */
  email?: string;
  /**
   * The organisation this account is already in, where there is nothing
   * left to pay on it.
   *
   * **What places somebody who reloads the provider's return address.**
   * `Gate` reads it from `useGate`, which reads it off the same membership
   * row the rail names. `null` for a first-time signup, who is in no
   * organisation, and `null` for one that owes a subscription — so the
   * only person it moves is the one it is for. See
   * `onboarding/resume.ts`, which is where it is spent.
   *
   * Defaulted, because the dev preview mounts this flow without a `Gate`
   * in front of it and has no organisation to hand it.
   */
  paid?: Organisation | null;
  /**
   * The organisation this account is in where a subscription is still owed,
   * and this account is the one that can pay it.
   *
   * **The person step 1 already happened to.** They named an organisation,
   * the call wrote it and adopted them into it, and then they closed the
   * tab — which is the default state of every abandoned signup, because
   * nothing else ever writes `completed`. Walking them forward from the top
   * used to reach **Continue to Stripe** and a `409 Conflict, you already
   * have an organisation`, so `Gate` kept them out of this flow entirely
   * and sent them to `BuyOrganisation` instead.
   *
   * Two things are spent on it and nothing else is:
   *
   * - `openingAt` seeds `orgId` and `org`, so [`buy`] finds an
   *   `answers.orgId` and **skips** the call rather than being refused by
   *   it. They can reach the provider.
   * - `pay` carries the way out — the delete, and the schedules still
   *   standing in there. Without it this screen is the whole application
   *   for somebody whose answer may be *neither*, and the only other
   *   delete control in the product lives under `#/configuration`, which
   *   this gate replaces.
   *
   * `Gate` reads it from `useGate`, off the same membership row the rail
   * names, and it is already `null` for anybody who cannot pay — the
   * payment page is behind `administered()` on the server, so an ordinary
   * member routed here would meet a refusal at the first button.
   *
   * Defaulted with [`paid`], because the dev preview mounts this flow
   * without a `Gate` in front of it.
   */
  unpaid?: Organisation | null;
  /**
   * **Whether this organisation's flow is on the own-machine path**, as the
   * server has it.
   *
   * The other half of what [`paid`] answers, for the same person: `own`
   * decides whether `computer` sits between `pay` and `agent`, it rode
   * across the provider in the held blob, and the blob is spent by the time
   * anybody reloads. A reload therefore guessed — the rented order, for
   * everybody — and sent whoever had chosen a computer of their own to the
   * step *after* the one that connects it. `buy` below records the answer at
   * the hand-off; this is it coming back. See `onboarding/resume.ts`.
   *
   * Defaulted with `paid`, because the dev preview mounts this flow without
   * a `Gate` in front of it and has no organisation to ask about.
   */
  ownMachine?: boolean;
  onSignOut: () => void;
  /**
   * Out of the flow and into the product.
   *
   * By the time this runs the organisation is paid for, the agent is
   * connected, the chosen repositories are imported, and `complete_setup`
   * has recorded that onboarding is finished. Nothing is running: this flow
   * sets an account up and the product is where work is started.
   */
  onLanded: () => void;
}) {
  /**
   * **Where this browser opens, decided before the first render.**
   *
   * The resume below is an effect, so it cannot run before the first
   * render — and that render used to be `start`, which is step 1. Somebody
   * who had just been charged therefore saw the first question of the flow
   * while their payment was being recorded behind it, and only jumped
   * forward once the write came back. On a slow record that is the wrong
   * screen for as long as it takes; on a failed one it is the wrong screen
   * followed by a refusal about a step they are not on. So it is read in a
   * ref, which is on the window before React renders anything.
   *
   * **What it is read *from* is `resume.ts`, and that is the fix here.**
   * This asked `heldReturn()` — the return address *and* a held purchase —
   * and used it as the whole answer to *where is this person*. The blob is
   * single-use: `recordAndRent` clears it once the subscription is
   * recorded, which must stay, because a stale held purchase is how
   * somebody gets charged twice. The address is permanent. So a reload
   * after a successful purchase had the address, no blob, and fell through
   * to step 1 — a customer who had just paid, back at *Where should your
   * agents run?* and refused by Firetower Cloud if they walked forward.
   *
   * `openingAt` asks each half for what it can answer: the blob for
   * *is there a payment to record*, and the organisation for *where is
   * this person*. Somebody on the return address whose organisation is
   * paid for is past `pay` whether or not a blob survived.
   */
  const opening = useRef<Opening>(undefined as never);
  if (opening.current === (undefined as never)) {
    opening.current = openingAt({
      start,
      returned: returnedFromTheProvider(),
      held: heldReturn(),
      paid,
      unpaid,
      ownMachine,
    });
  }
  const [step, setStep] = useState<Step>(() => opening.current.step);
  const [answers, setAnswers] = useState<Answers>(() => opening.current.answers);
  const answer = (patch: Partial<Answers>) => setAnswers((a) => ({ ...a, ...patch }));

  const { own } = answers;
  const order = orderFor(own);
  const go = (to: Step) => setStep(to);

  /**
   * **What this deployment rents, asked once and latched.**
   *
   * The purchase flow latches the same answer in a ref and
   * `BuyOrganisation` says why: a refetch, a reconnect, a window regaining
   * focus or stock arriving mid-flow all produce a fresh answer, and none
   * of them may change what is on the screen under somebody about to be
   * charged. **That rule now has to hold across a step boundary** rather
   * than inside one component, which is what this ref is — the flow outlives
   * every step in it.
   *
   * Only the *shape of the step* is latched. The prices are not: they are
   * read on every answer, because a price that went stale is a price, and
   * the one thing this screen must never show is a figure the catalogue has
   * stopped agreeing with.
   */
  const catalogue = useListShapes({ query: { retry: notAfterA404 } });
  const state = catalogueState(catalogue);
  const latched = useRef<CatalogueState | null>(null);
  if (latched.current === null || latched.current === "waiting") latched.current = state;
  const shapes = offeredShapes(catalogue.data ?? []);

  /**
   * **The cheapest size is chosen for them, once there is a catalogue.**
   *
   * The prototype opens on *Small* — `size: 0` — so arriving at `where`
   * shows a price rather than a question with no answer. The catalogue is a
   * request, so there is a render before it answers; this fills the choice
   * in on the render it arrives, and only if nothing has been chosen.
   *
   * It never overrides a choice and it never fires on the own-machine
   * path, which are the two ways an auto-selection goes wrong: changing
   * somebody's answer under them, and answering a question they have
   * already answered differently.
   */
  const first = shapes[0];
  useEffect(() => {
    if (!first || answers.shape || answers.own) return;
    setAnswers((a) =>
      a.shape || a.own ? a : { ...a, shape: first.code, size: first.displayName },
    );
  }, [first, answers.shape, answers.own]);

  /**
   * **Connecting a computer of their own, and handing off rather than
   * waiting.**
   *
   * The product's own sequence, in `config/Machines.tsx`'s order: probe
   * first, because a host saved before ssh has got in is a row that looks
   * broken; then create; then start the worker install **without awaiting
   * it**. `agent` is the next step and reads `useHostReadiness`, so the
   * minute or two the worker takes happens on a screen that has something
   * else on it.
   *
   * A probe that does not get in leaves them here with the server's own
   * diagnosis. Nothing invents a sentence for it.
   */
  const cache = useQueryClient();
  const probe = useProbeHost();
  const create = useCreateHost();
  const installWorker = useInstallWorker();
  const [told, setTold] = useState<Diagnosis | null>(null);
  /**
   * A worker install that was started on `computer` and failed.
   *
   * Held here rather than read off `installWorker.error`, because the thing
   * that reads it is a step away and React Query keeps a mutation's error on
   * the hook instance that ran it. That is the whole of the old defect: the
   * comment said the readiness report would read it, and
   * `components/HostReadiness` has its own `useInstallWorker()` which never
   * ran anything, so there was nothing on it to read.
   */
  const [workerTrouble, setWorkerTrouble] = useState<string | null>(null);

  /**
   * **The purchase, which is `BuyOrganisation`'s four calls in its order.**
   *
   * `purchase.ts` holds the two that move money so that there is one copy of
   * the order they go in. What is here is the three-state walk around them:
   * make the organisation if there is not one, leave for the provider, and
   * — on the way back — record what was paid for.
   */
  const createOrg = useCreateMyOrganisation();
  const chooseMachine = useChooseMachine();
  const openPage = useOpenPaymentPage();
  const record = useRecordSubscription();
  const rent = useRentMachine();
  /* **`finishing` from the first render for a resumed return**, not from
     the effect below. The write is already in flight by the time anything
     is drawn — see the resume — and a screen that says *summary* for one
     render shows a live **Continue to Stripe** over a payment already
     made. */
  const [payState, setPayState] = useState<PayState>(
    opening.current.recording ? "finishing" : "summary",
  );
  const [whyRefused, setWhyRefused] = useState<string | null>(null);

  /**
   * **The way out of `pay`, for somebody who is here because they stopped.**
   *
   * `BuyOrganisation` drew this and it is the client half of the owner's
   * *"in the end, you can never delete your organisation"*: the only other
   * delete control is a pane under `#/configuration`, and `Gate` replaces
   * that with this flow. Routing an unpaid administrator in here without it
   * would reinstate a fix that has shipped — which is exactly why `Gate`
   * did not route them in until now.
   *
   * `useDeleteOrganisation` is the same hook the pane and the paywall call,
   * so the confirmation, the mutation, the navigation and the cache
   * invalidation are one copy. **Not a second deletion path**: nothing here
   * decides who may delete, and the server checks all of it again.
   *
   * **And not while a payment is being recorded**, which is the one state
   * that makes the same control catastrophic. `recording` is a browser back
   * from the provider with a charge made and not yet written; a delete
   * there destroys an organisation somebody has this minute paid for, and
   * the return address is a URL that can be reloaded or landed on twice. It
   * stays withheld after a failed record, because the money has still
   * moved. `BuyOrganisation` holds the same line with `!returning`.
   */
  /**
   * **Whether the organisation this step is about has been destroyed.**
   *
   * `assign` starts a navigation; it does not stop this page. Everything on
   * the step stays mounted and pressable for as long as the reload takes —
   * tens of milliseconds for a local document, longer for a renderer a
   * control plane has to serve — and in that window **Continue** would post
   * a checkout session for an organisation that has just been deleted, and
   * draw its refusal on a screen that is disappearing.
   *
   * **A flag rather than a disabled control**, which is the decision rather
   * than the shortcut. Greying **Continue** out on a payment screen says
   * *your payment is in progress*, and that is not what is happening: the
   * organisation is gone and the page is being replaced. The screen reads
   * exactly as it did; the controls simply decline to act, because there is
   * nothing left to act on.
   *
   * **A ref and not state**, because the whole point is a race. State is
   * visible on the render after it is set; a ref is true the moment the
   * delete resolves, which is the moment the window opens.
   *
   * It is deliberately **not** in `useDeleteOrganisation`. Guarding there on
   * the mutation's own success would reach the Configuration pane, which
   * keeps one hook instance across an organisation switch — so deleting one
   * organisation would silently refuse to delete the next. The window
   * belongs to the screen that has it.
   */
  const destroyed = useRef(false);
  /** Nothing on this step may act once the organisation it is about is gone. */
  const stillThere = () => !destroyed.current;

  const theWayOut = opening.current.recording ? null : unpaid;
  const leaving = useDeleteOrganisation(
    theWayOut ? { id: theWayOut.orgId, name: theWayOut.name } : null,
    /**
     * **And where it leaves them, which is not where the other two screens
     * go.**
     *
     * `useDeleteOrganisation`'s default navigates to `/` and re-asks every
     * read, which is right for a screen that is *replaced* by the result.
     * This one is not. `Gate` draws this same `Flow` on either side of the
     * delete — `unpaid` drew it a moment ago, `memberless` draws it now —
     * so React keeps the instance, and [`opening`] above is read **once,
     * in a ref, before the first render**. Everything downstream of that
     * decision survives: the step is still `pay` and `answers.orgId` is
     * still the organisation that has just been destroyed. Driven, not
     * reasoned: **Continue** answered *No such organisation.*, on the one
     * control whose whole job is to get somebody off this screen.
     *
     * A reload is the smallest honest way to re-ask every read at once, and
     * it is what `Gate`'s `onDone` and `onLanded` already do for the same
     * reason one step on. What comes back is a `Gate` that finds this
     * account in no organisation and mounts the flow **fresh** at its first
     * step — which is where the screen this replaced left people, by the
     * same mechanism: a component that had never been mounted before.
     *
     * It is a page somebody reaches once in the life of an account, and
     * every piece of state on it is about a thing that no longer exists.
     */
    () => {
      destroyed.current = true;
      window.location.assign("/");
    },
  );
  /**
   * **What is still set up in the organisation they are not paying for.**
   *
   * The other thing an unpaid administrator may do with it, and the lesser
   * act: an organisation whose subscription lapsed keeps its schedules and
   * the clock refuses to fire them, so the automation is standing, costing
   * nothing, and invisible. `GET /api/v1/schedules` is one of the three
   * routes `auth::a_schedule_route_while_unpaid` opens, so this read is
   * answered rather than refused — and it is the only read on this step
   * that is.
   *
   * It moved here with the person. `Gate` lets `/schedules` through for
   * exactly them, and until `BuyOrganisation` drew this control the address
   * was reachable only by typing it; routing them into the flow without it
   * would shut that door again.
   *
   * **Only for them, and a failure is silence.** Somebody buying their
   * first organisation has none, and firing an organisation-scoped read for
   * them would be a refusal on a screen whose job is to take money. If the
   * read cannot be answered the control is simply not drawn, which leaves
   * the step exactly as it was — the safe direction for a read whose only
   * job is to offer something extra.
   */
  const standing = useListSchedules({
    query: { enabled: !!theWayOut, staleTime: 60_000, retry: false },
  });

  const buy = async () => {
    /* **Before anything is posted and before the screen says it is busy.**
       The organisation this would buy a subscription for has been deleted
       and the window is reloading; there is nothing to send and nothing to
       report. See [`destroyed`]. */
    if (!stillThere()) return;
    setWhyRefused(null);
    setPayState("redirecting");
    try {
      /* Step 1 writes the organisation and the membership. Only once: a
         second press would make a second organisation. */
      const orgId =
        answers.orgId ||
        (await createOrg.mutateAsync({
          data: { name: answers.org.trim(), billingEmail: email },
        }).then((made) => {
          answer({ orgId: made.orgId });
          return made.orgId;
        }));
      /* **Which machine, told to the organisation before the browser
         leaves.** The same answer `carry` takes across the provider, written
         where it can outlive the blob that carries it: `recordAndRent`
         clears that blob the moment the subscription is recorded, and
         somebody who reloads after that has nothing left to read. Here
         rather than at `createOrg` above, because `createOrg` is skipped on
         a second press — the flow has a Back from this step to the one that
         asks, so the answer as of *this* hand-off is the one that counts.

         **Not awaited into the purchase's success.** Nothing may come
         between somebody and the page that takes their card, least of all a
         bookkeeping write; a failure here leaves the resume where it was
         before this field existed, which is a wrong step rather than a lost
         payment. It is still awaited, because the page is about to go. */
      await chooseMachine
        .mutateAsync({ data: { ownMachine: answers.own } })
        .catch(() => undefined);
      await leaveForTheProvider({
        openPage: (args) => openPage.mutateAsync(args),
        orgId,
        name: answers.org.trim(),
        seats: answers.seats,
        shape: (answers.shape || null) as ShapeCode | null,
        /* The answers that have to survive the round trip. `heldFrom`
           tolerates them being absent, which is every purchase not made
           through this flow. */
        /* **And the machine's display name**, which is the only one of
           these a person reads. See `Held.size`: without it the facts card
           on the far side says *" machine, starting"* about a machine they
           have just paid for. */
        carry: carried(answers),
      });
    } catch (e) {
      setPayState(outcomeOf(e));
      setWhyRefused(sentenceOf(e));
    }
  };

  /**
   * **Coming back from the provider, which is the only part of this flow
   * that leaves the origin.**
   *
   * Everything answered before `pay` rode across in the held blob. Landing
   * on the return address means the card was charged, so this records it
   * before anything else happens — once, because a second attempt would be a
   * second attempt at recording a payment already being recorded.
   */
  const resumed = useRef(false);
  useEffect(() => {
    const held = heldReturn();
    if (resumed.current || !held) return;
    resumed.current = true;
    /* The answers and the step are already the held ones — they are the
       initial state above, so the first render is the resumed screen rather
       than step 1 corrected a tick later. What is left here is the part
       that cannot happen during a render: recording the payment. */
    void (async () => {
      try {
        await recordAndRent({
          record: (args) => record.mutateAsync(args),
          rent: (args) => rent.mutateAsync(args),
          orgId: held.orgId,
          seats: held.seats,
          shape: held.shape ?? null,
        });
      } catch (e) {
        setPayState(outcomeOf(e));
        setWhyRefused(sentenceOf(e));
        setStep("pay");
        return;
      }
      setPayState("summary");
      setStep(held.own ? "computer" : "agent");
    })();
    // Once, on arrival. See above.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  /**
   * **Signing in to an agent, and the one honest wait in this flow.**
   *
   * `ConnectAccount`'s sequence, reduced to one decision: make the named
   * account, then attach the credential, then make it the default. Which
   * half of the step draws is `agent.signsInWithACode` — the server's
   * answer — and never a comparison against a name.
   *
   * **Kimi is dropped.** The prototype's third option does not ship.
   */
  const allAgents = useAgents();
  const agents = offeredAgents(allAgents.data);
  /**
   * **Which agent is chosen, with the first offered as the answer until
   * somebody says otherwise.**
   *
   * `agents.ts` holds the rule and says why it is a derivation rather than
   * an effect: coming back from Stripe lands on this step directly, and an
   * effect would paint an unanswered picker once on the screen somebody has
   * just been charged for.
   */
  const agentKind = chosenAgentKind(answers.agentKind, agents);
  const chosenAgent = agents.find((a) => a.kind === agentKind);
  const createAccount = useCreateAccount();
  const updateAccount = useUpdateAccount();
  const signIn = useSignAgentIn();
  const [token, setToken] = useState("");
  const [agentTrouble, setAgentTrouble] = useState<string | null>(null);

  /**
   * **Whether the machine a device code needs has answered.**
   *
   * The prototype arms a six-second timer; this is the readiness report for
   * the host the flow actually made. On the own-machine path it is where
   * `computer`'s hand-off lands — the worker is still installing while
   * somebody reads this step — and on the rented path it is the machine the
   * purchase asked for.
   *
   * A host that is not ours yet means not ready, which is the honest
   * answer and is also what the step says.
   */
  const hosts = useListHosts({ query: { enabled: step === "agent", refetchInterval: 4000 } });
  /**
   * **The host this flow made, and on the own-machine path it is the only
   * one it may be.**
   *
   * `hosts.data?.[0]?.id` answers *the first machine on the fleet*, which
   * is not the question. The two agreed while `computer` was compulsory —
   * `hostId` was always set by then, so the fallback never ran on this path
   * — and `computer` is now skippable, which makes `hostId` empty by
   * design and hands the fallback a question it cannot answer.
   *
   * What it would have answered is worse than nothing. `/hosts` is not
   * empty for a fresh cloud account: `accounts.rs` calls
   * `ensure_host("localhost", …)`, so the control plane's own container is
   * on the list, and the mock carries it for exactly that reason. Skipping
   * the step would have pointed readiness at Firetower's own container,
   * found it ready, and asked for a device code to install an agent on it.
   *
   * The fallback stays for the rented path, where it is the right answer:
   * nothing records the id of a machine the purchase rented, and the
   * machine on the fleet is the machine that was just bought.
   */
  const theHost = answers.hostId || (own ? "" : (hosts.data?.[0]?.id ?? ""));
  const readiness = useHostReadiness(
    theHost,
    chosenAgent ? { agent: chosenAgent.kind } : undefined,
    { query: { enabled: step === "agent" && !!theHost && !!chosenAgent, retry: false } },
  );
  /* **`isReady` rather than a rule of our own.** `components/HostReadiness`
     already decides what *ready* means — every required check available,
     and at least one check, so an empty report is not ready — and a second
     answer here would be free to disagree with the panel the rest of the
     product draws. */
  const machineReady = isReady(readiness.data);

  const connectTheAgent = async () => {
    if (!chosenAgent) return;
    setAgentTrouble(null);
    try {
      /* **One account, and `connect-agent.ts` is where that is kept.**
         This created a second on the device-code path — `secret: null`,
         never signed in — and made it the default and the id the first
         session runs under. The sequence is a module so the count can be
         executed by a test rather than read off this file, which is
         `finish.ts`'s reason and the second time it has been the right
         one. */
      const id = await connectAgent({
        agent: chosenAgent,
        /* The account the effect below made and signed in, where it did. */
        signedInAccountId: answers.accountId,
        token,
        createAccount: (args) => createAccount.mutateAsync(args as never),
        updateAccount: (args) => updateAccount.mutateAsync(args as never),
      });
      if (!id) return;
      /* **The kind as well as the label**, because which agent is chosen
         is a derivation until somebody presses the segment — `chosenAgentKind`
         falls back to the first offered — and this is where that
         derivation is written down as an answer.

         It was recorded for `finish`, which started the first session with
         it; nothing starts now, and `answers.agentKind` is still what the
         picker reads on a second visit to this step. Without it, coming
         back through a summary row re-derives the choice instead of
         showing the one that was made. */
      answer({ agent: chosenAgent.label, agentKind: chosenAgent.kind, accountId: id });
      go(next("agent", own));
    } catch (e) {
      setAgentTrouble(why(e));
    }
  };

  /* A device code is asked for once the machine can run the agent, which is
     what makes *your sign-in code appears here as soon as the machine is
     ready* a statement rather than a countdown. */
  const [deviceCode, setDeviceCode] = useState<{
    userCode: string;
    verificationUri: string;
  } | null>(null);
  const asked = useRef("");
  useEffect(() => {
    if (!chosenAgent?.signsInWithACode || !machineReady || deviceCode) return;
    if (asked.current === chosenAgent.kind) return;
    asked.current = chosenAgent.kind;
    void (async () => {
      try {
        const row = await createAccount.mutateAsync({
          data: {
            kind: chosenAgent.kind,
            name: chosenAgent.label,
            mode: "Subscription" as never,
            secret: null,
          },
        });
        answer({ accountId: row.id });
        const out = await signIn.mutateAsync({
          kind: chosenAgent.kind,
          data: { accountId: row.id },
        });
        setDeviceCode({ userCode: out.userCode, verificationUri: out.verificationUri });
      } catch (e) {
        setAgentTrouble(why(e));
      }
    })();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [chosenAgent?.kind, machineReady]);

  /**
   * **The git hosts, and the one hook that connects any of them.**
   *
   * `useConnect` returns a node rather than a component precisely so it can
   * be dropped into a screen that draws its own rows, which is what `code`
   * is. Both ways in come across unchanged: a device code takes over the
   * screen and a pasted token stays inline.
   *
   * It wants a host, so the hook is called for whichever one is being
   * connected — GitHub where nothing has been pressed yet, because that is
   * the primary and the hook has to be called unconditionally.
   */
  const providers = useListProviders({ query: { enabled: step === "code" } });
  const gitHosts = providers.data ?? [];
  const [connectingKind, setConnectingKind] = useState("github");
  const gitHost =
    gitHosts.find((h) => h.kind === connectingKind) ?? gitHosts[0] ?? FALLBACK_HOST;
  const connect = useConnect(gitHost);

  /**
   * **The repositories the connected hosts offer, and not the ones this
   * Firetower already holds.**
   *
   * This was `useListRepos` — `GET /repos`, which is the list of
   * repositories *imported into Firetower*. On a cloud account twenty
   * minutes old that list is empty and stays empty however long anybody
   * waits, so connecting GitHub here gave an empty outlined box and a dead
   * **Use this one**. It was never a slow load and never a swallowed
   * error: it was the wrong list, and no amount of waiting was going to
   * turn it into the right one.
   *
   * What this step means by *your repositories* is the ones the account
   * they just authorised can see, which is `/providers/{id}/repos`.
   * `config/Repos.tsx` already reads exactly that, with `useQueries` over
   * the connected hosts and for the same reason: the rows interleave, so
   * they cannot be a component per host, and each host keeps its own cache
   * entry.
   */
  const connectedHosts = gitHosts.filter((h) => h.connected);
  const offered = useQueries({
    queries: connectedHosts.map((h) => ({
      ...getListProviderReposQueryOptions(h.id),
      enabled: step === "code",
    })),
  });
  /* The rows, the wait and the refusal are `repositories.ts`'s, so the
     four outcomes of asking a host can be asserted as a table rather than
     read off this file. */
  const { rows, waiting: reposWaiting, refused } = offeredRepos(offered, connectedHosts);

  /**
   * **Importing what was ticked, which is what the step is for.**
   *
   * A remote repository is a row on GitHub; a repository in a Firetower is
   * a row this product holds, with a provider against it so a checkout
   * knows which token opens it. Importing is `Repos.tsx`'s `take`, and it
   * is now a loop rather than one row: the step takes a selection.
   *
   * **In order, and it stops at the first refusal.** A host that refuses
   * one repository will usually refuse the next, and four refusals in a row
   * is four screens of the same sentence. What was already imported stays
   * imported — nothing is rolled back, because a repository in the account
   * is not a thing anybody wants undone — and the refusal names what
   * happened. Pressing the button again re-imports nothing: `alreadyHeld`
   * finds the rows that landed.
   *
   * A repository already held is reused rather than imported twice. That
   * is not only the second-visit case any more: with a selection, one that
   * failed last time sits beside three that did not.
   */
  const imported = useListRepos({
    query: { enabled: step === "code" && connectedHosts.length > 0 },
  });
  const createRepo = useCreateRepo();
  const [repoTrouble, setRepoTrouble] = useState<string | null>(null);
  const [importing, setImporting] = useState(false);
  /* **The search box's state, here rather than in the step**, so that
     *filtered to nothing* is a state `Code` can be rendered in. The suite
     has no DOM; a `useState` inside the step would be a state only a
     browser could reach. Both ways off the step clear it — see
     `importTheRepos` and `onNotNow`. */
  const [repoQuery, setRepoQuery] = useState("");

  const importTheRepos = async () => {
    const picked = rows.filter(({ repo }) => answers.repos.includes(repo.slug));
    if (picked.length === 0) return;
    setRepoTrouble(null);
    setImporting(true);
    /* **The held list grows as the loop runs**, so a selection that names
       the same remote twice — two hosts offering one repository — imports
       it once. `imported.data` is the cache, and the cache is a render
       behind by definition. */
    const held = [...(imported.data ?? [])];
    const ids: string[] = [];
    try {
      for (const { repo, host } of picked) {
        const already = alreadyHeld(held, repo.remote);
        const row =
          already ??
          (await createRepo.mutateAsync({
            data: {
              slug: repo.slug,
              remote: repo.remote,
              provider: host.id,
              defaultBranch: repo.defaultBranch,
            },
          }));
        ids.push(row.id);
        if (!already) held.push(row);
      }
      answer({ repoIds: ids });
      /* **The list is left behind with the step.** Coming back through a
         summary row must not land on a list hiding most of itself behind a
         query somebody typed four screens ago. */
      setRepoQuery("");
      go(next("code", own));
    } catch (e) {
      /* What landed before the refusal is kept, so pressing again does not
         import it twice and the rows are not lost. */
      answer({ repoIds: ids });
      setRepoTrouble(why(e));
    } finally {
      /* **Whichever way it ended.** A retry reads the imported list again,
         so the rows that did land are found by `alreadyHeld` rather than
         asked for a second time. Without this the cache is still the one
         from before the import and a second press duplicates them. */
      void cache.invalidateQueries({ queryKey: getListReposQueryKey() });
      setImporting(false);
    }
  };

  /**
   * **Finishing, which no longer spends anything.**
   *
   * It started the job asked for at step 2. There is no step 2 and no job:
   * see the header. One call is left.
   *
   * **`complete_setup`.** This is the fix for a defect the specification
   * traced: `Setup.tsx` is the only other thing in the product that calls
   * it, and a cloud customer reached that screen on the way back from
   * Stripe — *"{their own organisation} is set up"* over **Open Firetower**,
   * the self-hoster's finishing screen, shown to somebody who had just paid
   * for a subscription. Once this has run, `useGate().setup` is false and
   * `Gate` never draws it for a cloud customer again. `Setup.tsx` is not
   * edited and keeps working for self-hosters, for whom it is the right
   * screen and the only one.
   */
  const completeSetup = useCompleteSetup();
  const [finishing, setFinishing] = useState(false);

  const open = async () => {
    setFinishing(true);
    /* Still `finish.ts`'s, so that one call can be executed by a test
       rather than read off this file's source — one call is still one call
       that can be deleted silently. */
    await finish({ completeSetup: () => completeSetup.mutateAsync() });
    setFinishing(false);
    onLanded();
  };

  /* The sequence is `connect-computer.ts`'s, so that it can be executed by a
     test rather than read off this file's source — `finish.ts`'s reason, and
     the same one that caught a no-op `open()`. What is here is the React
     state around it. */
  const connectTheirComputer = async () => {
    const typed = parseDestination(answers.address);
    if (!typed.host) return;
    setWorkerTrouble(null);
    await connectComputer({
      host: typed.host,
      user: typed.user,
      probe: (args) => probe.mutateAsync(args as never),
      create: (args) => create.mutateAsync(args as never),
      installWorker: (args) => installWorker.mutateAsync(args),
      invalidateHosts: () => cache.invalidateQueries({ queryKey: getListHostsQueryKey() }),
      onHost: (hostId) => answer({ hostId }),
      onTold: setTold,
      /* **Where a failed worker install surfaces.** It is started here and
         read a step later: `agent` is the screen the hand-off lands on, and
         the one where somebody is otherwise watching a sign-in code that is
         never going to arrive. */
      onWorkerTrouble: (e) => setWorkerTrouble(workerDidNotInstall(answers.address, why(e))),
      /* **`own`, not a literal `true`.** It is the same answer — `computer`
         is only in `ORDER_OWN`, so `next("computer", false)` has no index
         to move from and returns `computer` — but *the order this person is
         walking* and *the order this step happens to be in* are two
         questions, and writing the constant is how the second gets mistaken
         for the first. The skip below asks the same way. */
      onForward: () => go(next("computer", own)),
    });
  };

  /**
   * **The chosen machine's name, from the catalogue where nothing carried
   * one.**
   *
   * `size` rides across the provider in the held purchase, and a blob
   * written before that key existed — or by a build that did not know about
   * it — has only `shape`, the code. The code is enough: the catalogue is
   * what named it in the first place. Without this the facts card read
   * *" machine, starting"* and the `where` summary row vanished, for
   * somebody who had just paid.
   *
   * **And `shape` is itself absent for a resumed flow**, which is the
   * second source below. A browser that reloaded the return address has no
   * held purchase to read either key off — the subscription is recorded and
   * the blob is spent — but the machine it bought is on the fleet, with the
   * shape it was rented under on its lease. `useListHosts` is already being
   * read at `agent`, which is where that person lands.
   *
   * **Fallbacks and not the source, in that order.** `where` takes the name
   * at the moment of choosing because *the row they pressed is the row they
   * saw*, and a price list that moved under a resumed purchase must not
   * rename the machine on the receipt. So what was carried wins, then what
   * was chosen, then what is actually rented — each answering only when
   * everything in front of it is absent.
   */
  /**
   * **Whether this flow ends with a machine**, which `own` does not answer.
   *
   * `ready` and the facts card both need it. On the rented path the
   * purchase rents one, so arriving anywhere past `pay` means there is one.
   * On the own path it is `hostId` and nothing else — `own` is the answer
   * to *which path was taken*, and `computer`'s *Do this later* is what
   * makes the two disagree.
   */
  const hasAMachine = !own || !!answers.hostId;

  const leased = hosts.data?.find((h) => h.lease)?.lease?.shape ?? "";
  const named =
    answers.size ||
    shapes.find((s) => s.code === (answers.shape || leased))?.displayName ||
    "";
  const shown = named === answers.size ? answers : { ...answers, size: named };

  /* Both derivations are `answers.ts`'s, which has no React in it so the
     tables can be asserted whole. All this adds is where each row goes back
     to. */
  const summaries = saidSoFar(step, shown, order).map((said) => ({
    ...said,
    onChange: () => go(said.step),
  }));

  return (
    <Onboarding
      step={step}
      own={own}
      summaries={summaries}
      facts={factsFor(step, shown, order)}
      /* **No way back while the payment is being recorded**, which is
         `BuyOrganisation`'s rule kept rather than re-derived: they have been
         charged and the write has not come back, and leaving the screen
         mid-write is the one navigation here that can lose money. The
         organisation is named on the step throughout — it is the value in
         the name field, restored from the held purchase — so the screen
         still says what it is doing. */
      onBack={payState === "finishing" ? undefined : () => go(previous(step, own))}
      onSignOut={onSignOut}
    >
      {step === "ready" && (
        <Ready
          agent={answers.agent}
          machine={hasAMachine}
          busy={finishing}
          onOpen={() => void open()}
        />
      )}

      {step === "code" && (
        <Code
          hosts={gitHosts}
          repos={rows.map(({ repo }) => repo)}
          loading={reposWaiting}
          /* The host's refusal, or the import's. Whichever happened, in
             whoever's words. */
          trouble={repoTrouble ?? (refused ? why(refused) : null)}
          chosen={answers.repos}
          query={repoQuery}
          onQuery={setRepoQuery}
          busy={importing}
          onConnect={(host) => {
            setConnectingKind(host.kind);
            /* The hook is bound to `theHost`, which this render has just
               changed — so the start is deferred by one render rather than
               firing against the host that was selected a moment ago. */
            setTimeout(() => connect.start(), 0);
          }}
          /* **No ids here.** A `RemoteRepo` has no id — it is a row on
             GitHub, not a row in Firetower — and the ones this flow carries
             arrive when the button imports them. Toggling clears them, so a
             selection changed after a partial import is not holding rows
             that are no longer in it. */
          onToggle={(repo) => {
            setRepoTrouble(null);
            answer({
              repos: answers.repos.includes(repo.slug)
                ? answers.repos.filter((slug) => slug !== repo.slug)
                : [...answers.repos, repo.slug],
              repoIds: [],
              noCode: false,
            });
          }}
          onImport={() => void importTheRepos()}
          onNotNow={() => {
            setRepoQuery("");
            answer({ repos: [], repoIds: [], noCode: true });
            go(next("code", own));
          }}
          connecting={connect.node}
        />
      )}

      {step === "agent" && (
        <Agent
          agents={agents}
          chosen={agentKind}
          onChoose={(kind) => {
            setAgentTrouble(null);
            setDeviceCode(null);
            asked.current = "";
            answer({ agentKind: kind });
          }}
          token={token}
          onToken={setToken}
          code={deviceCode}
          machine={hasAMachine}
          machineReady={machineReady}
          busy={createAccount.isPending || updateAccount.isPending}
          /* **Both, and the agent's first.** They are different failures of
             different things and neither clears the other: choosing another
             agent clears `agentTrouble`, and must not clear the fact that
             the machine has no worker on it. */
          trouble={agentTrouble ?? workerTrouble}
          onConnect={() => void connectTheAgent()}
          onLater={() => {
            answer({ agent: "", accountId: "" });
            go(next("agent", own));
          }}
        />
      )}

      {step === "pay" && (
        <Pay
          org={answers.org}
          onOrg={(v) => answer({ org: v })}
          seats={answers.seats}
          onSeats={(n) => answer({ seats: n })}
          /* **Already named**, which is `answers.orgId` and nothing else:
             it holds an id exactly when an organisation exists that this
             step did not create — seeded from `unpaid`, carried in the
             held purchase, or written by a `buy()` whose hand-off then
             failed. In all three, typing in a name field would change the
             blob and rename nothing. */
          named={!!answers.orgId}
          machine={answers.size}
          /* **The catalogue's own price object, currency and all.** It was
             `.cents`, and the card then chose `"USD"` — so a euro-priced
             machine read as dollars here and as euros one step back. Prices
             are computed live from the supplier; the currency is the
             supplier's. */
          machinePrice={shapes.find((s) => s.code === answers.shape)?.pricePerMonth ?? null}
          /* **The catalogue's own hourly rate, or nothing.** Optional on
             the wire, and never divided out of the monthly figure — see
             `Pay`'s note and `money.ts`'s `HOURS_IN_A_MONTH`. */
          machineRate={shapes.find((s) => s.code === answers.shape)?.pricePerHour ?? null}
          state={payState}
          whyRefused={whyRefused}
          onGo={() => void buy()}
          /* **The two exits, and only for the person they belong to.**
             `theWayOut` is null for a first-time signup — who has nothing
             to delete and nothing standing — and for a browser recording a
             payment. The step draws neither without it. */
          /* **The same guard on the exit itself.** `go` is re-entrant by
             design — the hook holds it against a delete already in flight —
             but a delete that has already *succeeded* is a second `DELETE`
             for an organisation that is gone, and the answer to that is a
             404 the hook would draw as *No such organisation.* over a
             deletion that worked. Its own note says so. */
          leaving={
            theWayOut
              ? {
                  name: theWayOut.name,
                  ...leaving,
                  go: () => (stillThere() ? leaving.go() : Promise.resolve()),
                }
              : null
          }
          /* **Nothing rather than zero while the read is unanswered.**
             *Could not ask* is not *there are none*, and a control that
             appeared on a bad read would promise a list nobody can open.
             `?? 0` is the same silence said once. */
          standing={standing.data?.length ?? 0}
          /* And the lesser exit, which navigates rather than posting: a
             hash change racing a document load is a page that may or may
             not go where either of them said. */
          onSeeSchedules={() => {
            if (stillThere()) navigate("/schedules");
          }}
        />
      )}

      {step === "computer" && (
        <Computer
          address={answers.address}
          onAddress={(v) => {
            setTold(null);
            answer({ address: v });
          }}
          onConnect={() => void connectTheirComputer()}
          /**
           * **`agent`'s *Do this later*: drop what the step collected,
           * then go on.**
           *
           * `address` is what the step collected — a half-typed one coming
           * back is an answer to a question they have declined to answer.
           * `told` and the worker trouble go with it: both are a previous
           * attempt's, they are component state rather than answers, and a
           * diagnosis surviving the skip would reappear on `agent` as a
           * refusal about a machine nobody is connecting any more.
           *
           * **`hostId` is deliberately left**, and it is the one key here
           * that is not an answer. It means *this flow made a host and it
           * is on the fleet* — written only after `create` succeeds — so
           * clearing it on a skip would be the flow forgetting something
           * true, and `ready` would then tell somebody to connect a
           * machine they already have. *I will do this later* and *there
           * is no machine* are two facts, and this is the step where it
           * would be easiest to let one stand in for the other.
           *
           * **It makes no difference today and that is not the reason.**
           * Nothing routes back onto `computer` — no summary row names it,
           * `hasBack` excludes it, and the only walk-forward route is
           * through `pay`, which refuses an organisation that has already
           * paid. So `hostId` is always empty here and the two spellings
           * are indistinguishable: a mutation swapping them passes every
           * check in the suite and the driven pass, because there is no
           * reachable state that tells them apart. Written for the meaning
           * rather than for the state that happens to exist.
           */
          onLater={() => {
            setTold(null);
            setWorkerTrouble(null);
            answer({ address: "" });
            go(next("computer", own));
          }}
          stage={probe.isPending ? "probing" : create.isPending ? "saving" : "idle"}
          told={told}
        />
      )}

      {step === "where" && (
        <Where
          shapes={shapes}
          offersAMachine={offersAMachine(latched.current ?? state)}
          own={own}
          size={answers.shape}
          onCloud={() => answer({ own: false })}
          onOwn={() => answer({ own: true, size: "", shape: "" })}
          onSize={(code) =>
            answer({
              own: false,
              shape: code,
              /* The name is taken from the catalogue at the moment of
                 choosing rather than looked up again later: the row they
                 pressed is the row they saw. */
              size: shapes.find((s) => s.code === code)?.displayName ?? "",
            })
          }
          onContinue={() => go(next("where", own))}
        />
      )}
    </Onboarding>
  );
}
