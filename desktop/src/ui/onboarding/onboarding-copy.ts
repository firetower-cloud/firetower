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
 * The facts card's title.
 *
 * **It was `Your first job`, and that was the promise.** The card headed
 * every screen from `where` onwards with the job somebody typed at step 2,
 * and the flow never started it — so the one line standing over the whole
 * right-hand column was the sentence the owner called misleading. The card
 * below it is a receipt for what has been set up, and this is what to call
 * the thing being set up.
 */
export const YOUR_FIRETOWER = "Your Firetower";

/** A rented machine, before and after it answers. */
export const machineStarting = (size: string) => `${size} machine, starting`;
export const machineReady = (size: string) => `${size} machine, ready`;
/** A rented machine on the step where it has only been chosen. */
export const machineChosen = (size: string) => `${size} machine`;

/**
 * The fact card's line for the own-machine path.
 *
 * **Machine, not computer.** The rest of the product has only ever said
 * machine — `Machines` is the Settings pane, `machineChosen` is three lines
 * up, `A Firetower machine` is the other option on the step this follows —
 * and this path was the one place that said something else. The owner asked
 * for *My own machine* and the register follows it the whole way down.
 */
export const YOUR_OWN_MACHINE = "Your own machine";

/** The fact card's line when the flow finished without a repository. */
export const NO_CODE_NEEDED = "No code needed";

/* ── sign ────────────────────────────────────────────────────────────── */

export const SIGN_HEADING = "Your coding agents, always on";
/**
 * What Firetower is, under the heading.
 *
 * **The owner's own sentence, and the one string on this page that did not
 * come from the prototype.** It replaces *Run Claude Code, Codex and others
 * on a machine that stays awake when your laptop doesn't* — which described
 * one machine staying awake, and said nothing about the two things that
 * actually distinguish this: as many subscriptions as somebody likes, and a
 * choice of where the work runs.
 *
 * It is a contract rather than a draft, like everything above it:
 * `signin-copy-port.test.ts` holds it character for character, because every
 * other check on this line compares the markup against this constant and
 * would stay green through a reword.
 *
 * It is also half as long again as what it replaced, which is a fact about
 * the layout rather than about the words — three lines in the 440px column
 * and four at the narrow breakpoint. `.ob-step p` carries `text-wrap:
 * pretty`, so the last line is never left with one word on it.
 */
export const SIGN_SUB =
  "Run Claude Code, Codex, and other coding agents with as many subscriptions as you like, in cloud sandboxes or on your own infrastructure.";
export const CONTINUE_WITH_GOOGLE = "Continue with Google";
/**
 * The rule between the two ways in.
 *
 * **Upper case, which is `signin-copy.ts`'s reason and now this one's too:
 * it is a divider rather than a word in a sentence.** This said `or` — the
 * prototype's — and it was drawn as a bare lower-case word at the left edge
 * of the card, because the rule either side of it is `.first .or` and the
 * cloud door is not drawn in that card. The owner asked for the ordinary
 * thing, so the word is cased like a label and `.ob-step .or` is the rule.
 *
 * The two modules now agree on this one. They are still two constants, and
 * `signin-copy-port.test.ts` names the pair so that lower-casing this one
 * cannot quietly reword a self-hoster's invitation screen and the phone.
 */
export const OR = "OR";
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

/* ── task: deleted ────────────────────────────────────────────────────
   The step is gone and so are its five strings. It asked for a job, held
   it across the Stripe round trip and spent it at `ready` — and *We will
   have an agent on it in a few minutes* was the promise the flow could not
   keep, because nothing starts when the flow ends. See `steps.ts` for the
   order it left, and `Flow.tsx` for the machinery that went with it. */

/* ── where ───────────────────────────────────────────────────────────── */

/**
 * **`it` had no antecedent once `task` went.**
 *
 * It referred to the job somebody had typed one screen earlier. With that
 * screen gone this was a pronoun pointing at nothing, on the first question
 * the flow asks.
 */
export const WHERE_HEADING = "Where should your agents run?";
export const WHERE_SUB = "They need a machine that stays on.";
export const A_FIRETOWER_MACHINE = "A Firetower machine";

/* **Both price helpers are deleted; `api/money` has them.**

   They were `aMonth` (*$11.68 a month*) and `anHour` (*$0.016 an hour*),
   and the second's note argued for words over symbols *because this
   surface says `a month each` two steps later and a screen should not
   change register halfway down*. `pay` no longer says that: the receipt
   the owner drew carries `$0.016/h` and `$11.68/mo`, which is `perHour`
   and `perMonth` — the vocabulary the rest of the product already uses for
   a machine, from the create sheet to the Machines pane.

   So the argument now points the other way and both helpers go. `where`
   reads `money.ts` directly, and somebody choosing a size here meets the
   same two figures on the card they are about to be charged from. */

export const WE_SET_IT_UP = "We set it up and keep it running.";
/**
 * The owner's words, verbatim.
 *
 * It read *My own computer* against *A Firetower machine* directly above
 * it, which made the two options look like two kinds of thing. They are the
 * same kind of thing and the question is whose.
 */
export const MY_OWN_MACHINE = "My own machine";
export const FREE = "Free";
/* Unchanged: it names three machines and never the word. */
export const OWN_MACHINE_SUB = "A Mac, a Linux box or a server you can reach over SSH.";
export const SIZE_GROUP = "Size";

/* ── pay ─────────────────────────────────────────────────────────────── */

export const PAY_HEADING = "Ready when you are";
export const NAME_YOUR_FIRETOWER = "Name your Firetower";
/** One seat reads as a person rather than as a number. */
export const JUST_YOU = "Just you";
export const people = (n: number) => `${n} people`;
/* **`aMonthEach`, `CHARGED_ONCE_READY` and `EACH_MONTH` are deleted**, and
   the receipt the owner drew is why:

       1 seat                                   $15/mo
       Linux x86 Small EU          $0.016/h     $11.68/mo
       Stop it any time. You pay for the hours it runs.
       ─────────────────────────────────────────────────
       Today                                       $15

   `aMonthEach` was a grey line under the seats saying what one costs. The
   row now carries `/mo` on its own figure, so the sub-line restated the
   row above it.

   `CHARGED_ONCE_READY` was `BuyOrganisation`'s deleted string, back. That
   screen removed it deliberately — *nothing is charged at this step at
   all* — and `buy-organisation.test.tsx` pins its absence with the
   reasoning. The onboarding reintroduced it under a machine on a card that
   does commit money, where it is also wrong: the machine is metered by the
   hour from the moment it comes up.

   `EACH_MONTH` headed a total that added a monthly subscription to an
   hourly meter. The owner removed the row: two numbers in one column let a
   reader add them, and a third invites the misreading it covers.

   `CONTINUE_TO_STRIPE` goes with them. The button says `CONTINUE`, which
   is what the three steps before it say. */

/**
 * The rule under the machine's row.
 *
 * **The owner's words.** It is the only thing on the card that says what
 * kind of charge the machine is — metered, and stoppable — which is the
 * fact `EACH_MONTH` was obscuring by summing it with a subscription.
 *
 * The seats row has no counterpart and does not want one: a seat is
 * monthly and does not stop.
 */
export const STOP_IT_ANY_TIME = "Stop it any time. You pay for the hours it runs.";

/**
 * The last row: what leaves the account today.
 *
 * **It was a sentence under the button** — *$15 is charged today.* — and
 * it is now the row the owner drew, with the figure in the same column as
 * the two above it. The fact is the one that survives every edit on this
 * card: it is money, it is now, and it is not the sum of the rows above,
 * because the machine is not charged until it runs.
 */
export const TODAY = "Today";

export const ONE_PERSON_FEWER = "One person fewer";
export const ADD_A_PERSON = "Add a person";

/* ── machine ─────────────────────────────────────────────────────────── */

export const MACHINE_HEADING = "Connect your machine";
/* Unchanged: `it` is the machine in the heading. */
export const MACHINE_SUB =
  "Firetower reaches it over SSH. Keep it switched on and your agents keep going.";
export const MACHINE_PLACEHOLDER = "you@your-machine";
export const CONNECT = "Connect";
export const MACHINE_FIELD = "Machine address";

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
/**
 * And when there is no machine at all, which `computer`'s *Do this later*
 * now makes reachable.
 *
 * [`CODE_WHEN_READY`] above is true of a machine that is still installing a
 * worker. It is a **promise** about a machine that does not exist — a code
 * that is never coming, under a walking animation, with no way to tell that
 * from a slow one. The two states are different facts and they need
 * different sentences.
 *
 * **It names no route.** Nothing else in this product writes a navigation
 * path into a string, and it does not have to: `WhereItRuns`'s `NoMachine`
 * draws *No machine to run on* over **Connect one you own** at the moment
 * somebody actually tries to run something. The product shows it, so this
 * does not explain it. *Do this later* is directly underneath.
 *
 * Mine, not the prototype's — the prototype has no state for this. Through
 * `human-ui-copy`.
 */
export const AGENT_NEEDS_A_MACHINE = "This agent signs in on a machine, and there isn't one yet.";
export const YOUR_CODE = "Your code";
export const COPY_AND_OPEN = "Copy and open the sign-in page";
export const DO_THIS_LATER = "Do this later";
export const AGENT_GROUP = "Agent";

/* ── code ────────────────────────────────────────────────────────────── */

export const CODE_HEADING = "Import your repositories";
export const CODE_SUB = "Agents can open the ones you import.";
export const CONNECT_GITHUB = "Connect GitHub";
export const GITLAB = "GitLab";
export const GITEA = "Gitea";
export const NOT_NOW = "Not now";

/**
 * The button, counting what is selected.
 *
 * **Counted, because the step takes more than one now.** It was *Use this
 * one*, which is the right words for a single pick and the wrong ones for a
 * list somebody has ticked four things on. The owner's string is *Import 3
 * repositories*; the singular is this file's, and is the same sentence with
 * the one word English changes.
 *
 * There is no zero: the button is **absent** rather than dead when nothing
 * is selected, which is `agent`'s rule and already this step's for the case
 * where there is nothing to list.
 */
export const importRepositories = (n: number) =>
  n === 1 ? "Import 1 repository" : `Import ${n} repositories`;

/**
 * Over the list.
 *
 * **`config/Repos.tsx`'s own field, reused verbatim**, which is the rule
 * the `computer` step's four strings and [`asking`] already follow:
 * somebody who meets this twice in the product should meet the same words.
 * It is the placeholder and the accessible name both, because the field is
 * a magnifying glass and a box with no visible label.
 */
export const FIND_A_REPOSITORY = "Find a repository";

/**
 * When the search matches none of them.
 *
 * `Repos.tsx`'s sentence, with the typed words in it — naming what was
 * searched for is what tells this apart from [`noRepositories`], which is
 * a fact about the account rather than about the box above it.
 */
export const noRepositoryMatches = (typed: string) => `No repository matches ${typed}.`;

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
 * The two second lines, and they are a complete case analysis.
 *
 * An agent was connected, or it was not. Both say the same thing about what
 * happens next, which is **nothing, until somebody asks for it** — and that
 * is now true of this step.
 *
 * **There were three.** The third was *Your agent has started on its first
 * job. You can close this tab and it will keep going.*, and it was the
 * flow's largest untruth: it was drawn whenever a job had been typed at
 * step 2, and the session that would have made it true was started by a
 * call that could fail without changing the line. The step and the job are
 * both gone. These two were already honest and are unchanged.
 */
export const READY_NO_AGENT = "Sign in to an agent whenever you like and it can start working.";
export const READY_CONNECTED = "Everything is connected. Give it a job whenever you like.";
/**
 * **And a third again, because a flow that can skip the machine can finish
 * without one.**
 *
 * Neither line above is true of that person. *Everything is connected* is
 * flatly false, and *sign in to an agent and it can start working* is a
 * promise about an agent with nowhere to run — which is the same shape as
 * the untruth the deleted third line was removed for, arrived at from the
 * other direction.
 *
 * **The machine outranks the agent**, so this is the line whether or not an
 * agent was connected: an agent with no machine cannot start work, so
 * nothing the agent half could say is the thing somebody needs to know.
 *
 * Its register is its two siblings' — *whenever you like*, then what that
 * buys — so the three read as one case analysis rather than as two plus a
 * patch. Mine. Through `human-ui-copy`.
 */
export const READY_NO_MACHINE =
  "Connect a machine whenever you like and your agents have somewhere to run.";

/* ── Shared controls ─────────────────────────────────────────────────── */

/** The forward button on `sign`, `where` and `pay`. */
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
