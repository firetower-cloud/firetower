/**
 * Every word the organisation switcher says, in one place.
 *
 * Here rather than inline so the set can be read, reviewed and replaced
 * without reading the components — and because an approved prototype declared
 * all but one of these, character for character, and a QA pass compares them
 * that way. Six of them are the product's own, lifted unchanged from
 * `ProfileMenu`, `Dashboard`, `Servers.tsx` and `AccountLine` so the two
 * switchers read alike.
 *
 * British spelling, as `destinations.ts` has it.
 *
 * ## Where these came from, which is not this file
 *
 * The approved prototype, `.firetower/artifacts/org-switcher/index.html`.
 * Nineteen strings, every one of them already through the `human-ui-copy`
 * skill, and six reused verbatim from elsewhere in the product — *— you are
 * here* from `FiretowerSwitcher`, *Nothing matches.* from `Dashboard.tsx`,
 * *Switching…* from `AccountSwitcher`, *Switch Firetower* and *Firetowers*
 * from the fleet switcher — so that the two switchers read alike.
 *
 * **Say that plainly, because the check beside this one cannot.**
 * `org-copy-port.test.ts` holds the desk's copy and the phone's in agreement
 * with each other, and nothing anchors either to what was designed: a word
 * changed in both stays green while both have moved. Anchoring it is not
 * cheap — the prototype is a session artifact and is not in this repository,
 * so a test reading it would pass on the machine that has it and fail
 * everywhere else. So the anchor is this sentence: **there is a source, and
 * it is not these two files agreeing.**
 *
 * ## The one string that is not the prototype's
 *
 * [`RUNNING_CARRIES_ON`]. The prototype cut a sentence promising that
 * switching does not stop your agents, on the grounds that the activity count
 * beside each row — *2 running* against the organisation you left — shows the
 * same fact instead of saying it. Those counts need an API that can answer
 * *what is waiting for me where I am not*, and it cannot; they are not built
 * here. So the sentence comes back, which is what the designer asked for if
 * the counts were left out. Without either, the question the design was
 * handling goes unanswered.
 */

/**
 * What the control does, as the prototype's table of strings names it.
 *
 * Nothing renders it on its own — the control composes it with the
 * organisation's name through [`switchOrganisationFrom`], which is lowercase
 * after the dash. It is here because this module is the set of strings, and a
 * set with a member missing is not reviewable as one.
 */
export const SWITCH_ORGANISATION = "Switch organisation";

/**
 * The other axis, unchanged: which Firetower.
 *
 * Rendered on its own by the desk's title bar, and composed by the phone's
 * chip where there is one organisation — see [`switchFiretowerFrom`].
 */
export const SWITCH_FIRETOWER = "Switch Firetower";

/**
 * The control's tooltip and label, composed.
 *
 * Lowercase after the dash, which is how the prototype's markup renders it —
 * the entry in its table of strings is capitalised because it is naming the
 * string, not quoting the attribute.
 */
export const switchOrganisationFrom = (org: string) => `${org} — switch organisation`;

/** The same, where there is one organisation and the axis is the Firetower. */
export const switchFiretowerFrom = (org: string) => `${org} — switch Firetower`;

/**
 * After the name of the organisation you are in. From `FiretowerSwitcher`.
 *
 * **Declared here and no longer drawn here.** The desk's popover puts the
 * organisation you are in above the list rather than in it, so there is no
 * row left to append this to; the phone's sheet still draws it, and
 * `org-copy-port.test.ts` requires both modules to declare the same names.
 *
 * So it keeps its export. That is a third deliberate difference between the
 * two clients and a different kind from the two that file already lists —
 * theirs are about which module *declares* a name, and this is about which
 * client *draws* one. Nothing can check it, which is why it is written down
 * in both places.
 */
export const YOU_ARE_HERE = " — you are here";

/** Your role in an organisation. Both words are shown; neither is the
 *  default that goes unsaid. */
export const ROLE = { admin: "Administrator", member: "Member" } as const;

/** Replaces the role while a switch is in flight. From `AccountLine`. */
export const SWITCHING = "Switching…";

/**
 * A switch the server refused.
 *
 * Said from the client's own list rather than by repeating the server, whose
 * message is deliberately indistinguishable from *no such organisation* so it
 * cannot be used to enumerate. Every row offered came from `organizations`,
 * so a refusal can only mean the membership has gone.
 */
export const noLongerAMember = (org: string) => `You are no longer a member of ${org}.`;

/** The rows are last known and cannot be acted on. Dimmed, never red. */
export const UNREACHABLE = "Can’t reach this Firetower.";

/** The filter, above eight organisations. */
export const FIND_AN_ORGANISATION = "Find an organisation";

/** Nothing the filter matched. From `Dashboard.tsx`. */
export const NOTHING_MATCHES = "Nothing matches.";

/** Names the list on the surface that replaces the work. */
export const YOUR_OTHER_ORGANISATIONS = "Your other organisations";

/** Only when there are none. The empty space would otherwise read as loading. */
export const NO_OTHER_ORGANISATION = "You are not in any other organisation.";

/** The only control left on that surface. */
export const SIGN_OUT = "Sign out";

/** One per organisation, in ⌘K. No new keyboard shortcut is spent. */
export const switchTo = (org: string) => `Switch to ${org}`;

/** What the control is, for a screen reader, before it is opened. */
export const WHICH_ORGANISATION = "Which organisation you are in";

/**
 * What switching does not do.
 *
 * See the header: this is the sentence the activity counts were going to
 * replace, and they are not built.
 */
export const RUNNING_CARRIES_ON = "Agents keep running in the organisation you leave.";

/* ── Signed in, and in no organisation ────────────────────────────────── */

/**
 * The heading on the no-organisation door, where there is something to do
 * about it.
 *
 * **The act, not the absence**, which is the approved prototype's own
 * reasoning: *You are not in any organisation* was cut because the empty
 * surface is already the finding, and leading with a negative makes a normal
 * first minute read as a fault. Lifted from `cloud-journeys`, character for
 * character.
 */
export const SET_UP_AN_ORGANISATION = "Set up an organisation";

/**
 * The other fork, and the address it names is the point.
 *
 * Somebody signing up may have a colleague who is already here, and without
 * this they buy an organisation their company already has. It also confirms
 * which account they are signed in to, which nothing else on this surface
 * does.
 */
export const orWait = (email: string) => `Or wait for an invitation to ${email}.`;

/** The action. *One* rather than repeating the heading three inches below it. */
export const SET_ONE_UP = "Set one up";

/* `paidOn(site)` was here, and is **deleted rather than reworded**.
   *You pay for it on firetower.com.* stopped being true: the control no
   longer opens a browser at a billing site, it routes to step 1 of a flow on
   this surface. The money fact it carried now lives on the card step, where
   the amount is known and can be named. `siteOf()` went with it. */

/**
 * The heading where there is **nothing to do about it**.
 *
 * Reached on any deployment that sells no organisations — every self-hosted
 * one — by somebody whose invitation was withdrawn or expired between their
 * code and their password, which `api::auth::choose_first_password` logs
 * today. It is also the whole of the phone's version of this surface, because
 * signing up is web-only for now.
 *
 * **The prototype does not draw this state**, and its heading cannot be
 * borrowed: *Set up an organisation* over a screen with no way to set one up
 * is a promise the surface does not keep. So this one states what is true and
 * the line under it carries the remedy.
 */
export const NO_ORGANISATION = "You are not in an organisation";

/**
 * And who can fix it.
 *
 * Names the address for [`orWait`]'s reason — it is also which account this
 * is — and names a person rather than a screen, because there is no screen
 * the reader can reach.
 */
export const askForAnInvitation = (email: string) => `Ask an administrator to invite ${email}.`;


/* ── Buying an organisation ──────────────────────────────────────────────
   Every string the four steps say, from the approved onboarding artifact
   and the `pricing-and-machines` artifact that redrew steps 2 and 3, and
   **character for character** from their copy tables. Each one is in a table
   with the reasoning that put it there; what is repeated below is only the
   part a reader of this file needs.

   **Step 2 has no sentences left on it.** The card is four labels, four
   values, a number and a total, and the two sentences it used to carry are
   gone: `WHAT_A_SEAT_IS` went because a card listing machines on their own
   rows cannot be read as one where a seat is a machine, and `historyOf`
   went because nothing was keeping history for the length it claimed. The
   two that are kept long are money or consent, which the standard says
   survive the edit: `chargedToday` and `AGENTS_RUN_ON`. */

/** Step 1. Names what is being made, rather than repeating the button. */
export const YOUR_ORGANISATION = "Your organisation";

/** Placeholder and `aria-label`, as every field on the `.first` card is. */
export const ORG_NAME = "Organisation name";

/**
 * Where the bill goes, said without a sentence saying it.
 *
 * Pre-filled with the account's own address and changeable: two organisations
 * may legitimately share one, and somebody signing up with their own address
 * routinely wants the invoice to go somewhere else.
 */
export const BILLING_EMAIL = "Billing email";

/** One word. The steps indicator says where it goes. */
export const CONTINUE = "Continue";

/** The only other direction. */
export const BACK = "Back";

/**
 * The stepper's name, for a screen reader.
 *
 * It was the heading of step 2 and is not any more — a heading names what is
 * under it, and what is under it is now a price, three facts and a seat
 * control. See [`YOUR_PLAN`]. The export survives because the job it still
 * does is the one it does best: the seat count is a bare number on screen
 * and this is what announces it.
 */
export const SEATS = "Seats";

/**
 * Step 2. Names the card, and is parallel to step 1's *Your organisation*.
 *
 * Not *Choose a plan*, which would promise a choice that is not there, and
 * not *Pricing*, which is a page on a marketing site.
 */
export const YOUR_PLAN = "Your plan";

/* ── The five rows of the card ──────────────────────────────────────────
   Facts, not choices: four labels on the left and four values on the right,
   and no sentence under any of them. The hierarchy is in the colour rather
   than in prose — what you buy and what you are given answer in bone, what
   nothing meters and what costs extra answer in dim. */

/**
 * The free row, and the headline of the card.
 *
 * *Own* is the product's own word for this — `machines-copy`'s verb is
 * *Connect one you own*. *Bring your own* is an acronym with a sentence
 * attached.
 */
export const MACHINES_YOU_OWN = "Machines you own";

/**
 * Two words in the slot a price lives in: the price, and the ceiling, which
 * is none.
 *
 * **A boundary rather than an adjective.** Nothing counts these machines and
 * nothing refuses the next one — `plans.max_machines` is advertised and
 * enforced by nothing, and a test pins that down — so the word is the
 * behaviour rather than a claim about it.
 */
export const FREE_UNLIMITED = "Free, unlimited";

/**
 * Two facts in one row, because the answer is the same word twice.
 *
 * Two rows both reading *Unlimited* is a list padded to look generous; one
 * row carrying both is a statement that these things are not metered. Both
 * are checked against the server rather than assumed:
 * `max_concurrent_sessions` is null on every plan on purpose, and no
 * workspace ceiling exists at all. *Parallel agents* is the console's
 * existing phrase, not a new coinage.
 */
export const WORKSPACES_AND_AGENTS = "Workspaces and parallel agents";
export const UNLIMITED = "Unlimited";

/**
 * The one bounded fact on the card, and the owner's own wording.
 *
 * **It deliberately does not say *history*.** `reclaim.rs` takes a workspace
 * within a minute of its last session ending and the conversation goes with
 * it, so no window of any length applies to one. `consumption_events` is the
 * opposite — built to be *kept after everything that produced it is gone* —
 * and it is the one long-lived thing a retention window could honestly
 * bound. Somebody who reads *analytics data* and loses analytics has been
 * told the truth; somebody who reads *history* and goes looking for last
 * Tuesday's conversation has not.
 */
export const RETENTION = "Analytics data retention";

/**
 * Rendered from the plan's own figure rather than written down, so a
 * catalogue that moves re-words the card.
 *
 * Months where the number divides into them, because *180 days* is a figure
 * somebody has to do arithmetic on and *6 months* is the same fact already
 * done.
 */
export const keptFor = (days: number) =>
  days % 30 === 0 && days >= 60 ? `${days / 30} months` : `${days} days`;

/** The priced row. The product's own term — *Create a cloud machine*. */
export const CLOUD_MACHINES = "Cloud machines";

/**
 * The row does two jobs: it prices the thing and it says you need not buy
 * it.
 *
 * Without the second half, a priced row inside a list of what a plan
 * includes reads as part of what is being bought — and the reader has not
 * met the machines step yet.
 *
 * The word is `config/machines-copy.ts`'s `OPTIONAL`, where it already
 * labels an optional field, and it is written out here rather than composed
 * from it: this module is held character for character against
 * `mobile/src/ui/org-copy.ts`, which is in a package with no
 * `machines-copy` to import.
 */
export const optional = (price: string) => `${price} (optional)`;

/**
 * The rate, in the feature list, where the total can stay a total.
 *
 * It replaced a sub-line under the sum saying *$25 per seat a month*, which
 * was the sum explaining its own arithmetic. Up here the card reads downward
 * as a receipt — `$15/mo each`, then `3 seats`, then `$45/mo` — and the
 * arithmetic is legible without an equals sign on it.
 */
export const eachSeat = (amount: string) => `${amount} each`;

/**
 * Beside the stepper, giving the number its unit.
 *
 * Without it the card has a bare `3` on it, which is the
 * figure-that-needs-a-sentence failure in miniature.
 *
 * **Checked for `/mo` and deliberately left without one.** A seat count
 * carries no period, and *3 seats/mo* would be a different and false claim.
 */
export const seatsOf = (seats: number) => `${seats} ${seats === 1 ? "seat" : "seats"}`;

/** An `.out` link, so the arrow says it opens out. Drawn by nothing today. */
export const TALK_TO_US = "Talk to us";

/**
 * Per month, under the running total and beside each price.
 *
 * **`/mo`, not *a month*, and the change reaches past these two screens.**
 * There are two of these — this one for the seat totals, and
 * `api/money.perMonth` for every machine price in the product — and both
 * say it this way. A customer who buys at `$18/mo` and then reads
 * *$18 a month* in the Machines pane has met two products.
 */
export const perMonth = (amount: string) => `${amount}/mo`;

/**
 * The plan and the count, as the total's second line.
 *
 * **Not drawn on step 2 any more.** A tier name tells one tier from another
 * and there is one tier, so the stepper's label is [`seatsOf`] and the total
 * is one line. Step 4's two summary rows still draw it, and if the tier name
 * goes from there it should go in the same change.
 */
export const planSeats = (plan: string, seats: number) =>
  `${plan} · ${seats} ${seats === 1 ? "seat" : "seats"}`;

/**
 * The last step, which is a summary.
 *
 * **It replaced `ADD_A_CARD`, and that was a leftover rather than a wording
 * preference.** The step was designed as Checkout in `setup` mode — store a
 * card, charge later from the control plane — and *Add a card* described it
 * accurately. Stripe refuses `allow_promotion_codes` and `automatic_tax` in
 * that mode, so the page subscribes directly instead; the screen draws no
 * card field in any state and redirects to the provider. The model the old
 * heading described no longer exists.
 *
 * This one names the information under it, which is what a heading is for,
 * and the information under it is the summary. The export is renamed with
 * the string, because an identifier called `ADD_A_CARD` holding *What
 * you're buying* is the next person's confusion.
 */
export const WHAT_YOU_ARE_BUYING = "What you're buying";

/**
 * Money, so it survives the edit.
 *
 * The amount and the fact that it is today. The row above it says *$45/mo*,
 * and a monthly figure does not say whether the first one is taken now or at
 * the end of a trial nobody mentioned.
 *
 * **It needs no clause saying which charge it means**, even on the step that
 * shows two. The artifact proposed a second sentence for the machine —
 * *The machine is charged once it is ready.* — and it is deliberately not
 * written: `machines-copy.ts`'s `onceItIsReady(price)` puts that fact on the
 * machine row's own figure, which scopes it by position instead of by naming
 * its subject.
 */
export const chargedToday = (amount: string) => `${amount} is charged today.`;

/* ── Step 3, the machines ───────────────────────────────────────────────
   Four strings, character for character from the two artifacts' copy
   tables. The rest of the step's words are already in the product:
   `onceItIsReady` comes from `config/machines-copy.ts` unchanged, and
   `perMonth`, `CONTINUE` and `BACK` are above.

   **Three of that module's strings this step used to draw, it no longer
   does.** `CHARGED_ONCE_READY` is deleted from here and read one screen
   later on the machine's own figure; `NONE_RIGHT_NOW` marked out-of-stock
   rows, which are not drawn; `NOTHING_TO_RENT` labelled an empty step,
   which no longer exists. All three stay in `machines-copy.ts`, where the
   create sheet and the Machines pane still draw them. */

/** The step, and the pane it hands over to after the purchase. */
export const MACHINES = "Machines";

/**
 * Why the step exists, and the one fact that stops an unnecessary purchase.
 *
 * **Two sentences on a step that could have none, and the second one earns
 * it.** *Connect your own later* is the only thing on the screen that tells
 * somebody who already has a machine that they do not need to rent one. The
 * ssh route it points at is three clicks away in Configuration and is not a
 * thing anybody does during a signup on a phone, so it is named rather than
 * offered.
 */
export const AGENTS_RUN_ON = "Agents run on a machine. Rent one now, or connect your own later.";

/**
 * The step's own forward control, for somebody not buying a machine.
 *
 * **It is the whole of how the step says it is optional.** No sentence
 * underneath says so: a line explaining that this button does what it says
 * is reassurance about something the interface already demonstrates.
 *
 * **It replaced *Not now*, and the six words do work the two could not.**
 * *Not now* was about postponing. This is about a machine somebody already
 * has, and it is the second half of a sentence the card before it started:
 * *Machines you own · Free, unlimited*. The only route on this screen to the
 * free thing is the control that leaves it, and now that control says so.
 *
 * The owner's wording, and it came through `human-ui-copy` unchanged.
 * `machines-skip` keeps its id, so the diff on that control is copy only.
 */
export const OWN_MACHINE = "I will use my own machine";

/**
 * The second line of a shape row: what the machine is.
 *
 * **It used to be the disk alone** — *160 GB disk* — because the old class
 * names carried the processor and the memory in them and the disk was the
 * one thing they left out. The new names carry none of it: they are
 * platform, architecture, size and region, so *Linux ARM Large EU* says
 * what kind of machine and where, and says nothing at all about how big.
 * All of the specifications are therefore new information rather than a
 * repeat of the line above, which is why all of them are here.
 *
 * **The architecture leads.** Of the four facts on this line it is the only
 * one that can make a machine *unusable* rather than smaller or slower: an
 * x86 container image or a prebuilt x86 binary fails on ARM, or worse
 * succeeds and produces the wrong artefact. The standard this product
 * writes to says to lead with the user's concern, and on this line that is
 * it. It comes from `Shape.architecture` through
 * `machines-copy.architectureOf` — the field and never the name — and is
 * **absent rather than guessed** on a catalogue that does not say.
 *
 * **`disk` stays on the last figure and the memory goes bare.** Two numbers
 * both reading *GB* on one line are two numbers that need telling apart,
 * and the product already tells them apart this way — the Machines pane and
 * the create sheet both write a bare `GB` for memory and `GB disk` for the
 * disk. One vocabulary, and the alternative was a second noun on the memory
 * figure that nothing else in the product uses.
 *
 * Composed from the catalogue rather than written down, so a re-sized class
 * re-words itself. `vCPU` without the `cores` alternative the create sheet
 * carries: `offeredShapes` is prorated-only, so nothing below the hairline
 * reaches this step.
 */
export const specsOf = (
  architecture: string | null,
  cpus: number,
  memory: string,
  disk: string,
) => [architecture, `${cpus} vCPU`, memory, `${disk} disk`].filter(Boolean).join(" · ");

/** Naming the destination before a page with somebody else's branding on it. */
export const CONTINUE_TO_STRIPE = "Continue to Stripe";

/**
 * Replaces the heading while the subscription is being recorded.
 *
 * Seconds, and it names the thing so the screen is not a bare spinner.
 */
export const settingUp = (org: string) => `Setting up ${org}`;

/**
 * What is wrong, and what would be right.
 *
 * Used at step 1 and on the return, **because it is one condition**. Nothing
 * was charged either time.
 */
export const PROVIDER_SILENT = "The payment provider didn't answer. Try again.";

/** Four words. The remedy is the button beside it rather than a second clause. */
export const DECLINED = "Your card was declined.";

/** Opens the provider's own portal, which is where a card is changed. */
export const CHANGE_CARD = "Change card";

/** The shape of the server's own refusals on this path. */
export const NOT_AN_EMAIL = "That isn't an email address.";

/** From `machines-copy.ts`, and the only string here the product already had. */
export const TRY_AGAIN = "Try again";

/* ── For a screen reader ─────────────────────────────────────────────────
   The steps indicator is a shape, so the shape needs a name, and the
   stepper's two controls are glyphs.

   **Four, or three, and whichever it is it is decided once.** A *Step 2 of
   4* over a flow with three steps is a lie about how much is left, on a
   screen where somebody is about to be charged — and a four that turns into
   a three while somebody is reading it is worse than either number on its
   own. The total is latched the first time the machine catalogue settles
   and never read again, so the indicator counts the steps there are and
   goes on counting the same ones. `BuyOrganisation`'s `stepsOf` is where
   that happens. */
export const stepOf = (n: number, total: number) => `Step ${n} of ${total}`;
export const FEWER_SEATS = "Fewer seats";
export const MORE_SEATS = "More seats";
