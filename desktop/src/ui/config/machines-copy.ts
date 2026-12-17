/**
 * Every string a customer reads about a rented machine, in one file.
 *
 * **Almost none of these are new.** They are lifted verbatim from the
 * approved prototype — `rent-a-machine`, v5 — whose customer-facing strings
 * have already been through `human-ui-copy`. Copying them rather than
 * rewording them is the point: a QA pass compares the two character by
 * character, and "improving" one here is a defect, not a liberty.
 *
 * Here rather than inline for the reason the server's `machines::copy` is:
 * copy is reviewed and replaced as a set, and copy scattered through
 * components is copy nobody can read as copy.
 *
 * ## What is *not* in here
 *
 * **A currency symbol.** Every price comes from the catalogue carrying its
 * own currency and is rendered with `Intl.NumberFormat` — see `money()` in
 * `~/api/money`. The prototype writes `€29 a month` throughout and the
 * provider prices this account in **USD**, so a hard-coded `€` is now a
 * defect: it would put a euro sign in front of a dollar figure, in front of
 * somebody about to pay it.
 *
 * **Anything a self-hoster could read.** There is no "available on Firetower
 * Cloud", no greyed-out verb, and no second line on the empty Compute screen
 * hinting machines can be bought. With no supplier the verb is absent, so
 * none of this is reachable at all. The AGPL build does not advertise.
 */

import type { Architecture } from "~/api/generated/model";

/* ── The two verbs ─────────────────────────────────────────────────────── */

/** The menu's two entries, and the two buttons in the blocked moment. */
export const CONNECT_ONE_YOU_OWN = "Connect one you own";
export const OVER_SSH = "Over ssh";
export const CREATE_A_CLOUD_MACHINE = "Create a cloud machine";

/**
 * The plan quota, **which nothing draws.**
 *
 * Kept because the string is approved and the decision not to draw it may be
 * reversed in one line: `max_machines` is advertised and enforced by
 * nothing, so a remaining-count either starts enforcing a limit nobody
 * decided to enforce or states a ceiling that is not real. `AddMachine.tsx`
 * carries the argument.
 *
 * `2 left` rather than `3 of 5`: a ratio of unnamed things on a control that
 * makes one more. The quantity of the action is the readable figure.
 */
export const left = (n: number) => `${n} left`;

/** Under the create verb, where the cheapest thing in the catalogue goes. */
export const from = (cheapest: string) => `From ${cheapest}`;

/* ── The create sheet ──────────────────────────────────────────────────── */

export const LINUX = "Linux";
/**
 * **What the Linux card says it is for.**
 *
 * It said *"Node, Rust, Python, Docker"* — a list of the image's contents,
 * written before the image existed, and parts of it were not true. What is
 * really on a machine is now published by the catalogue and drawn from data
 * (see `imageIncludes`), so this says what the **kind** is for and leaves
 * the contents to the thing that knows them.
 *
 * Mine, not the prototype's. Through `human-ui-copy`.
 */
export const LINUX_FOR = "Builds, tests and long-running work";
export const MAC = "Mac";
export const MAC_FOR = "Xcode, simulators, iOS and macOS builds";

/**
 * The heading over what comes on the machine.
 *
 * Names the base image, the way every other provider's picker does, with
 * the contents beside it rather than in a sentence.
 *
 * Mine, not the prototype's — it did not draw this. Through
 * `human-ui-copy`.
 */
export const COMES_WITH = "Comes with";

export const CANCEL = "Cancel";
export const CREATE = "Create";
export const DONE = "Done";
export const REGION = "Region";
export const NAME = "Name";
export const OPTIONAL = "optional";

/** On a size that is out of stock, at the moment of choosing. */
/**
 * The processor architecture, as a reader of the catalogue meets it.
 *
 * **The field, never the name.** `Shape.architecture` is `x86` or `arm` and
 * this is the only thing that turns one into the other. The display name
 * says it too — `Linux ARM Large EU` — but a name is copy and a field is a
 * fact: reading the architecture out of a display string is the mistake the
 * chooser already made once with a regex over the same field, and it is a
 * worse mistake here, because getting it wrong tells somebody their x86
 * image will run when it will not.
 *
 * **`ARM` and `x86`, which is how the catalogue's own names write them.**
 * One is an acronym and one is lowercase by universal convention, and the
 * row and its title saying the same word two ways is the failure `/mo`
 * against *a month* is already written down as.
 *
 * **Nothing when the catalogue does not say.** Not `x86`: a default in
 * either direction is a claim about somebody's machine that nothing
 * checked, and this is the one field where a confident wrong answer is
 * worse than an absent one — the owner's rule is that we display ARM when
 * we know we use ARM, and the other half of it is that we do not announce
 * x86 when we do not know.
 *
 * **No sentence anywhere near it.** What ARM means is not this row's to
 * teach; somebody who needs to know will ask, and a line of explanation
 * under a chooser is the thing the whole of this screen is written against.
 */
export const architectureOf = (of: Architecture | null | undefined) =>
  of === "arm" ? "ARM" : of === "x86" ? "x86" : null;

export const NONE_RIGHT_NOW = "none right now";
/** On a size that comes off a different production line. */
export const READY_IN_HOURS = "ready in hours";
/** On the size a machine is already. */
export const CURRENT = "current";

/**
 * In the create footer, on anything with a wait in front of it.
 *
 * Kept against the instinct to cut: without it a machine sitting in a queue
 * looks like money being spent on nothing. It is the billing rule said once,
 * in the place the fear occurs.
 */
export const CHARGED_ONCE_READY = "Charged once it is ready.";

/**
 * In the create footer, on a size sold by the month.
 *
 * The difference between "cancel any time" and "committed for a month" is
 * invisible at the moment of buying, and it is money.
 */
export const A_FULL_MONTH = "A full month, even if you stop sooner.";

/* ── A machine being made ──────────────────────────────────────────────── */

export const COMING_UP = "coming up";
export const WAITING_FOR_STOCK = "waiting for stock";
export const COULD_NOT_BE_MADE = "could not be made";

export const SHAPE = "Shape";
export const WHERE = "Where";
export const PRICE = "Price";

/**
 * On a machine that is still coming up.
 *
 * The four words are what stop a price beside a machine reading as a meter
 * already running. They go the moment it is ready.
 */
export const onceItIsReady = (price: string) => `${price}, once it is ready`;

/**
 * On a provision that failed.
 *
 * The first thing anybody wonders, and no other pixel on that panel answers
 * it.
 */
export const NOTHING_WAS_CHARGED = "Nothing was charged.";
export const TRY_AGAIN = "Try again";
export const TRY_ANOTHER_REGION = "Try another region";
/** On a machine that was never made, so there is no disk to take. */
export const REMOVE = "Remove";

/* ── Resize ────────────────────────────────────────────────────────────── */

export const RESIZE = "Resize";
export const resizeTitle = (name: string) => `Resize ${name}`;
export const resizeTo = (name: string, size: string) => `Resize ${name} to ${size}?`;

/**
 * What a resize costs in work: it interrupts, it does not lose.
 *
 * **The second sentence only exists when there is work to lose.** With
 * nothing running, "0 sessions on it stop" is a clause about nothing, and a
 * dialog that pads itself is one people stop reading — which is the whole
 * reason the live work is named rather than counted.
 */
export const restarts = (sessions: number) =>
  sessions === 0
    ? "It restarts."
    : `It restarts. ${sessions} ${sessions === 1 ? "session" : "sessions"} on it ${sessions === 1 ? "stops" : "stop"}.`;

/**
 * The one irreversible thing in a resize.
 *
 * A fact, not a caution: we absorb the orphaned disk, so a machine that went
 * up and came back down keeps the bigger disk and pays the smaller price.
 * Nothing in the product should draw it as a risk.
 */
export const diskGrows = (to: string) => `The disk grows to ${to} and never shrinks.`;
export const diskStays = (at: string) => `The disk stays at ${at}.`;

/**
 * Both figures, because a change in a recurring charge is the one place the
 * old number still matters. The direction word is the fact.
 *
 * **`from` is the bare amount, not the amount with its unit.** The
 * prototype writes *€99 a month, up from €39* — the period is established by
 * the first figure and repeating it on the second makes the sentence read
 * like a form. Pass `money()` for `from` and `perMonth()` for `to`.
 */
export const priceMoves = (to: string, from: string, up: boolean) =>
  `${to}, ${up ? "up" : "down"} from ${from}.`;

/* ── The two ways a machine leaves ─────────────────────────────────────── */

/** An attached machine. `host-execution.md`'s own sentence, unchanged. */
export const removeTitle = (name: string) => `Remove ${name}?`;
export const NOTHING_ON_THE_MACHINE_IS_TOUCHED = "Nothing on the machine is touched.";

/** One we made. Shares no word with Connect / Remove. */
export const DESTROY = "Destroy";
export const destroyTitle = (name: string) => `Destroy ${name}?`;
/**
 * **The whole of what destroying costs, in one line.**
 *
 * It was four sentences stacked above the field — the disk, the data, the
 * sessions, the charge — and each was individually defensible. Together
 * they were a wall, on the one dialog that has to be read.
 *
 * Two of the four are gone. *The disk goes with it* is covered by
 * *everything on it*, and a charge **stopping** is good news: nothing is
 * decided differently for knowing it, and a confirmation that warns you
 * about good news is one people learn to click through.
 *
 * What survives is what changes the decision: it cannot be undone, and
 * there is live work on it right now. The session count stays because
 * somebody with two agents running closes the dialog; the session *names*
 * do not, which is a departure from the prototype and the cost of getting
 * this to one line.
 */
export const everythingIsGone = (sessions: number) =>
  sessions === 0
    ? "Everything on it is gone for good."
    : `Everything on it is gone for good. ${sessions} ${sessions === 1 ? "session stops" : "sessions stop"}.`;

/**
 * The gate, **in the field rather than above it.**
 *
 * A sentence telling somebody to type a name, above a box to type it in, is
 * a line that narrates the control beside it. As a placeholder it is in the
 * one place it is read and it costs the dialog no height.
 *
 * Lower case: it is an instruction inside a control, not a sentence in the
 * body.
 */
export const typeItsName = (name: string) => `type ${name} to confirm`;
export const running = (sessions: number) =>
  `${sessions} ${sessions === 1 ? "session is" : "sessions are"} running on it.`;

/** On a prorated shape. The charge ends, which is the whole fact. */
export const priceStops = (price: string) => `${price} stops.`;

/**
 * On a shape sold by the month.
 *
 * A date, not a policy — nothing explains what a term is, because the date
 * does the whole job and is the figure somebody actually wants. Six weeks of
 * an unexpected charge is the most expensive surprise in this feature.
 */
export const priceRunsTo = (price: string, until: string) => `${price} runs to ${until}.`;

/* ── Where a machine is chosen for a session ───────────────────────────── */

export const NO_MACHINE_TO_RUN_ON = "No machine to run on";
/**
 * The sentence under it, which goes when there are two verbs.
 *
 * It was explaining the product, and two verbs now say what the options are.
 * **It stays when there is one verb** — on a self-hosted install the
 * explanation is still the thing somebody needs, and removing it there would
 * be a regression dressed as a tidy-up.
 */
export const AGENTS_RUN_OVER_SSH =
  "Agents run on a machine you add over ssh. Firetower does not run them on itself.";

/* ── Things that are not the prototype's ───────────────────────────────── */

/**
 * The catalogue came back with nothing in it.
 *
 * **Not an error state**, which row 5 of the no-regression gate is explicit
 * about: Firetower Cloud may have no sizes published, which is its state
 * while stock is being arranged, and the honest drawing of that is a list
 * with nothing in it rather than a red box.
 *
 * Mine, not the prototype's — it did not draw this state. Through
 * `human-ui-copy`.
 */
export const NOTHING_TO_RENT = "No sizes to rent right now.";
