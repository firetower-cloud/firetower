/**
 * Every word the onboarding says, in one place.
 *
 * The shape `ui/signin-copy.ts` and `ui/org-copy.ts` already use, and for
 * their reason: it is what lets a test compare the built screens against
 * constants rather than against literals scattered through eight step
 * components, so the flow cannot drift from the approved design without a
 * red suite.
 *
 * ## Where these came from, which is not this file
 *
 * The approved prototype, `.firetower/scratch/onboarding-template.html`,
 * extracted character for character. **Nothing in the sections below marked
 * *the prototype's* was written here**, and nothing in them should be
 * improved, reworded or expanded: a QA pass compares them against that
 * template, and an approved string is a contract rather than a draft.
 *
 * Four of them were flagged before this was built, because the brief's prose
 * and the prototype disagreed — `task`, `agent`, `code` and `ready`. The
 * prototype's words were taken, on the rule that the approved artifact wins
 * and that the brief's versions read as shorthand rather than as
 * instructions to reword. The four are listed in the hand-back so they are
 * cheap to overrule now and four files later.
 *
 * ## Nothing here was written by this file
 *
 * Including [`CHANGE`], which is the owner's and comes from a second
 * artifact — the setup markup, where the collapsed rows are drawn. The
 * seven-step template does not draw them, because it is a slideshow showing
 * one step at a time and has nothing to collapse; the setup markup does, and
 * it is one underlined `Change` per row with the person's own answer beside
 * it. Both the brief and the specification carry the rows, so they are
 * built, and that word is the whole of the copy they need.
 *
 * British spelling, as `destinations.ts` has it.
 */

/* ── The chrome: the header, the counter and the facts card ──────────── */

/** The product, beside the mark. */
export const FIRETOWER = "Firetower";

/** Leaves the flow. Top right, beside the counter. */
export const SIGN_OUT = "Sign out";

/**
 * The back chevron's accessible name.
 *
 * It is a glyph, so this is the only thing a screen reader has. See
 * `steps.ts` for which steps draw it, and for the asymmetry in which ones.
 */
export const BACK = "Back";

/**
 * The facts card's first line when no job was typed.
 *
 * Doubles as the `task` textarea's label, which is the prototype's doing and
 * is right: the card is showing you the answer to that field.
 */
export const YOUR_FIRST_JOB = "Your first job";

/** A rented machine, before and after it answers. */
export const machineStarting = (size: string) => `${size} machine, starting`;
export const machineReady = (size: string) => `${size} machine, ready`;
/** A rented machine on the step where it has only been chosen. */
export const machineChosen = (size: string) => `${size} machine`;

/** The fact card's line for the own-computer path. */
export const YOUR_OWN_COMPUTER = "Your own computer";

/** The fact card's line when the flow finished without a repository. */
export const NO_CODE_NEEDED = "No code needed";

/* ── sign ────────────────────────────────────────────────────────────── */

export const SIGN_HEADING = "Your coding agents, always on";
export const SIGN_SUB =
  "Run Claude Code, Codex and others on a machine that stays awake when your laptop doesn't.";
export const CONTINUE_WITH_GOOGLE = "Continue with Google";
/** The rule between the two ways in. Lower case here; `signin-copy.ts` had `OR`. */
export const OR = "or";
export const EMAIL_PLACEHOLDER = "you@company.com";
export const EMAIL_ME_A_CODE = "Email me a code";
export const ENTER_THE_CODE = "Enter the code we just emailed you.";
export const CODE_PLACEHOLDER = "8 digits";
export const USE_A_DIFFERENT_ADDRESS = "Use a different address";
export const BY_CONTINUING = "By continuing you agree to the";
export const TERMS = "terms";
export const PRIVACY_POLICY = "privacy policy";
export const EMAIL_FIELD = "Email address";
export const CODE_FIELD = "Sign-in code";

/* ── task ────────────────────────────────────────────────────────────── */

export const TASK_HEADING = "What should we do first?";
export const TASK_SUB =
  "Say it the way you would to a colleague. We will have an agent on it in a few minutes.";
export const TASK_PLACEHOLDER = "Find out why checkout is slow and fix it";
/** The three chips under the field, in the prototype's order. */
export const TASK_IDEAS = [
  "Find and fix a failing test",
  "Explain a repository to me",
  "Draft release notes",
] as const;
export const DECIDE_LATER = "I'll decide later";

/* ── where ───────────────────────────────────────────────────────────── */

export const WHERE_HEADING = "Where should it run?";
export const WHERE_SUB = "Agents need a computer that stays on.";
export const A_FIRETOWER_MACHINE = "A Firetower machine";
/**
 * The price beside it.
 *
 * **A parameter, never a constant.** Machine prices are computed on read
 * from the supplier's live figure plus margin and are never stored, so the
 * prototype's `$11.68` is what the catalogue happened to answer on the day
 * it was drawn. `api/money.ts` formats it, and the symbol is never ours.
 */
export const aMonth = (price: string) => `${price} a month`;

/**
 * The rate on the chosen machine's row.
 *
 * **The hour, because the hour is what is charged.** `money.ts` is explicit
 * that every machine is billed by the hour against a Stripe meter and that
 * the catalogue's monthly figure is a cap rather than a commitment —
 * releasing stops the charge. A month on its own reads as a month bought.
 *
 * It sits here rather than on the size tiles because the tiles are a
 * comparison and the months compare better: `$11.68 / $24.82 / $51.10 /
 * $226.30` has a spread a person can read at four across, where
 * `$0.0149 / $0.0340 / $0.0700 / $0.3100` does not. And the head is where a
 * choice has been made, which is where what you are actually charged for is
 * worth saying.
 *
 * **It also stopped the head repeating the tile.** Both said `$11.68`, so
 * one of the two was saying nothing.
 *
 * `an hour`, not `/h`, because this surface says `a month each` two steps
 * later and a screen should not change register halfway down.
 */
export const anHour = (price: string) => `${price} an hour`;
export const WE_SET_IT_UP = "We set it up and keep it running.";
export const MY_OWN_COMPUTER = "My own computer";
export const FREE = "Free";
export const OWN_COMPUTER_SUB = "A Mac, a Linux box or a server you can reach over SSH.";
export const SIZE_GROUP = "Size";

/* ── pay ─────────────────────────────────────────────────────────────── */

export const PAY_HEADING = "Ready when you are";
export const NAME_YOUR_FIRETOWER = "Name your Firetower";
/** One seat reads as a person rather than as a number. */
export const JUST_YOU = "Just you";
export const people = (n: number) => `${n} people`;
/**
 * The per-seat rate on the seats row.
 *
 * **The figure is passed in rather than written here**, which is
 * `BuyOrganisation`'s `eachSeat` and its reason: `api/money` places the
 * symbol and groups the digits through `Intl`, and *the symbol is never
 * ours*. It was `"$15 a month each"` — a hardcoded amount **and** a
 * hardcoded symbol on the one card where money is committed, so a
 * deployment whose catalogue prices in euros read `$15 a month each` above
 * a `€41.68` total.
 *
 * On a deployment priced in dollars this still renders the prototype's
 * string character for character, which is what the copy contract asks of
 * it.
 */
export const aMonthEach = (price: string) => `${price} a month each`;
export const CHARGED_ONCE_READY = "Charged once it is ready";
export const EACH_MONTH = "Each month";
export const CONTINUE_TO_STRIPE = "Continue to Stripe";
/**
 * What leaves the account today, which is the seats and not the machine.
 *
 * It survives every edit: it is money, and it is the one number on the
 * screen that differs from the monthly total.
 */
export const chargedToday = (amount: string) => `${amount} is charged today.`;
export const ONE_PERSON_FEWER = "One person fewer";
export const ADD_A_PERSON = "Add a person";

/* ── computer ────────────────────────────────────────────────────────── */

export const COMPUTER_HEADING = "Connect your computer";
export const COMPUTER_SUB =
  "Firetower reaches it over SSH. Keep it switched on and your agents keep going.";
export const COMPUTER_PLACEHOLDER = "you@your-computer";
export const CONNECT = "Connect";
export const COMPUTER_FIELD = "Computer address";

/* ── computer: the key, which the prototype does not draw ────────────────
   The drawing is one field and a button. The product is a public key the
   person has to install on their machine first, then an ssh probe. The key
   cannot be left out — without it the probe refuses every time and the step
   is a button that always fails — so these four are **reused verbatim from
   `config/Machines.tsx`**, which is the screen that already does this. Not
   written here, and not reworded: somebody who meets this twice should meet
   the same words. */

/** Over the key. The product's sentence, from the Add-a-machine sheet. */
export const GETS_IN_WITH_THIS_KEY = "Firetower gets in with this key";

/** While the key is being read. */
export const READING_THE_KEY = "Reading the key…";

/** The Connect button, while the ssh probe is out. */
export const REACHING_IT = "Reaching it…";

/** And while the machine is being saved. */
export const ADDING_IT = "Adding…";

/* ── computer: a worker install that failed, which the prototype has no
   state for ───────────────────────────────────────────────────────────────
   The drawing hands off and the flow goes on, so the only screen left to say
   this on is `agent` — the step the hand-off lands on, which already has a
   line for whatever the server said. **Written here**, not taken from the
   prototype, because the prototype does not draw a failed install.

   Two facts and the server's own sentence. The second fact is why it is two:
   without a worker that machine cannot run an agent, which is what makes the
   *Your sign-in code appears here as soon as the machine is ready* above it
   stop being a promise and start being an explanation. */

/**
 * @param address What they typed on the step before.
 * @param said The server's own words. Not rewritten here.
 */
export const workerDidNotInstall = (address: string, said: string) =>
  `The worker didn't install on ${address}, so that machine can't run an agent yet. ${said}`;

/* ── agent ───────────────────────────────────────────────────────────── */

export const AGENT_HEADING = "Sign in to your agent";
export const AGENT_SUB = "Use the plan you already pay for.";
/**
 * The two that ship.
 *
 * The prototype draws a third, Kimi. It is dropped by decision and is not
 * built — see the specification's assumptions.
 */
export const CLAUDE_CODE = "Claude Code";
export const CODEX = "Codex";
export const RUN_THIS_IN_A_TERMINAL = "Run this in a terminal and sign in when it asks";
export const SETUP_TOKEN_COMMAND = "claude setup-token";
export const COPY = "Copy";
export const COPIED = "Copied";
export const PASTE_WHAT_IT_GIVES_YOU = "Paste what it gives you";
export const TOKEN_FIELD = "Token";
export const CODE_WHEN_READY = "Your sign-in code appears here as soon as the machine is ready";
export const YOUR_CODE = "Your code";
export const COPY_AND_OPEN = "Copy and open the sign-in page";
export const DO_THIS_LATER = "Do this later";
export const AGENT_GROUP = "Agent";

/* ── code ────────────────────────────────────────────────────────────── */

export const CODE_HEADING = "Does it need your code?";
export const CODE_SUB = "Only if this job is about a project you already have.";
export const CONNECT_GITHUB = "Connect GitHub";
export const GITLAB = "GitLab";
export const GITEA = "Gitea";
export const NO_CODE_FOR_THIS_ONE = "No code for this one";
export const USE_THIS_ONE = "Use this one";
export const REPOSITORY_GROUP = "Repository";

/* ── code: the three states the prototype does not draw ─────────────────
   The drawing is a slideshow with three repositories already in it, so it
   has a list and nothing else. A real host is a request: it is out, it
   answered with nothing, or it refused. All three were drawn as the same
   empty outlined box with a dead *Use this one* under it, and that is the
   defect this section exists for.

   The refusal has no string here on purpose — it is the server's own
   sentence, through `why`, like `agent`'s `ob-agent-trouble`. */

/**
 * While the connected host is being asked.
 *
 * **`config/Repos.tsx`'s line, reused verbatim**, which is the same rule
 * the `computer` step's four strings follow: somebody who meets this state
 * twice in the product should meet the same words. That screen says
 * `Asking GitHub…` over its *Not imported yet* group, and this is the same
 * question to the same host.
 */
export const asking = (host: string) => `Asking ${host}…`;

/**
 * When it answers with none.
 *
 * It names the account rather than only the absence, because *which*
 * account was asked is the one fact that decides what somebody does next:
 * a token scoped to a personal account sees no work repositories, and
 * *GitHub has no repositories* on its own reads as a dead end rather than
 * as something they can go and change.
 */
export const noRepositories = (host: string) =>
  `${host} has no repositories for the account you connected.`;

/* ── ready ───────────────────────────────────────────────────────────── */

export const READY_HEADING = "Your Firetower is up";
export const OPEN_IT = "Open it";

/**
 * The three second lines, and they are a complete case analysis.
 *
 * No agent was connected, so nothing can start; an agent and a job, so
 * something already has; an agent and no job, so it is waiting. There is no
 * fourth — a job with no agent is the first line, which is why it says
 * *whenever you like* rather than naming the job.
 */
export const READY_NO_AGENT = "Sign in to an agent whenever you like and it can start working.";
export const READY_STARTED =
  "Your agent has started on its first job. You can close this tab and it will keep going.";
export const READY_CONNECTED = "Everything is connected. Give it a job whenever you like.";

/* ── Shared controls ─────────────────────────────────────────────────── */

/** The forward button on `sign`, `task` and `where`. */
export const CONTINUE = "Continue";

/* ── The collapsed summaries ─────────────────────────────────────────── */

/**
 * The link on an answered step.
 *
 * The owner's, from the setup markup: one word, an underlined text button at
 * the right of the row. **It is the only string this section has**, and that
 * is the design rather than an economy — the row's other half is the
 * person's own answer, echoed back verbatim.
 *
 * An earlier draft of this file composed a sentence *about* each answer
 * ("Kevin's Firetower · Just you") and a separate accessible name per step.
 * Both are gone. A summary that describes the answer instead of showing it
 * is the interface narrating itself, and the five accessible names were
 * copy invented to patch a problem that `aria-labelledby` solves with no
 * copy at all: `Onboarding.tsx` names each button from this word plus the
 * answer beside it, so a screen reader hears *Change — find and fix a
 * failing test* without anybody writing that sentence.
 */
export const CHANGE = "Change";
