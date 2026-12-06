/**
 * Every customer-facing string a GitHub trigger shows, in one module.
 *
 * **All of them are from `docs/triggers/pass-one-copy.tsv`, verbatim**, with
 * that sheet's own id beside each — which is also the `data-testid` the thing
 * drawing it carries, so a check by name and a check by character are the
 * same check. One module rather than one per call site, so the set can be
 * reviewed and replaced together, and so that a string which is *not* in the
 * sheet is visible as the one line with no id.
 *
 * `copy.test.ts` asserts every one of these against the file. That is the
 * gate: invented copy is a finding, and three engineers before this one
 * verified theirs with `grep -F` by hand. This does the same thing and cannot
 * be forgotten.
 *
 * ## What is deliberately not here
 *
 * **The five `trg-chip-*` strings**, which stay in the sheet unused. A chip a
 * person places in their own prompt needs a stored representation, every
 * representation is a template language, and "no template syntax in any
 * form" forbids one — so pass one ships the prepended block of identifiers
 * only, which is what D14 requires. `schedules::facts` says so on the server
 * side.
 *
 * **`trg-dead-resolve` and `trg-dead-cert`.** Nothing in pass one can detect
 * either state: a name that does not resolve from outside your network and a
 * certificate signed by your own authority are both questions only GitHub can
 * answer, and `schedules::hooks::Reachable` says so in its own words. The one
 * locally knowable refusal is a loopback address, which is
 * [`DEAD_LOCALHOST`]. Drawing a sentence nothing can produce is the defect
 * that cut three row tags.
 *
 * **Three row tags** — `Signed out of GitHub`, `GitHub turned it off`,
 * `Repository gone` — cut for the same reason, and they are in the sheet's
 * own cut table.
 */

/* ── the list ──────────────────────────────────────────────────────────── */

/** `sch-page-note`. The second sentence is the shipped one. */
export const PAGE_NOTE =
  "Start an agent on a clock, or when something happens on a repository. Each run starts a new workspace and follows the prompt you set.";

/** `trg-sec-github`. */
export const SECTION_GITHUB = "On GitHub";
/** `trg-sec-clock`. Replaces *Your schedules*, which stops distinguishing
 *  anything once a row can be an event. */
export const SECTION_CLOCK = "On a clock";

/** `trg-col-name`. The clock table keeps *Schedule*. */
export const COL_TRIGGER = "Trigger";
/**
 * `trg-col-heard`, and **never `Listening`** (D17).
 *
 * A timestamp is proof — a real moment GitHub spoke — where `Yes` is an
 * assertion, and the same assertion whether the last proof was four minutes
 * or four months old. A column of `Yes` stops being read within a week.
 */
export const COL_HEARD = "Last heard";
/** `trg-col-lastrun`. */
export const COL_LAST_RUN = "Last run";

/**
 * `trg-tag-notlistening`. **The only health tag pass one can set.**
 *
 * A hook exists and GitHub has never come back. Not for a trigger that has
 * never been turned on, which has no hook and is a correct resting state.
 */
export const TAG_NOT_LISTENING = "Not listening";
/** `trg-tag-paused`. A GitHub row needs this; a clock row's *Next run*
 *  column already says it. */
export const TAG_PAUSED = "Paused";

/** `sch-eg-note`. The shipped line said *a prompt and a cadence*, which
 *  stops being true once a card can be an event. */
export const EXAMPLES_NOTE =
  "Each is a prompt and what starts it. Starting from one opens the sheet with it filled in.";

/* ── authoring ─────────────────────────────────────────────────────────── */

/** `trg-fld-when`. Replaces the cadence block for a GitHub cause. */
export const FIELD_WHEN = "When";
/** `trg-ev-merged`. The only event pass one can create. */
export const EVENT_MERGED = "A pull request is merged";
/** `trg-ev-merged-sub`. */
export const EVENT_MERGED_SUB = "any branch, or one you pick";
/** `trg-fld-repo`, the label. */
export const FIELD_REPO = "Repository";
/** `trg-fld-repo`, the tooltip. Mirrors the composer chip's own title, which
 *  reads *Which repositories each run checks out* — the two are different
 *  questions and are labelled for which is which. */
export const FIELD_REPO_TIP = "Which repository Firetower watches";
/** `trg-fld-base`. The prototype carried this as a *Branch* filter row;
 *  filters are a later pass and the base branch is part of the event. */
export const FIELD_BASE = "Merged into";
/** `trg-base-any`. */
export const BASE_ANY = "Any branch";
/** `trg-sheet-create`. Creates it and registers the hook in one act. */
export const CREATE_AND_TURN_ON = "Create and turn on";

/* ── when GitHub will not create the hook ──────────────────────────────── */

/**
 * The create sheet's five refusals.
 *
 * **Each one ends with the draft discarded**, which is what makes `Nothing
 * was created.` true: `Create and turn on` is create-then-activate, so by the
 * time the registration refuses, a schedule exists — and only the client that
 * made it can throw it away. Prototype section 10 is explicit that "GitHub
 * refused to create the hook" and "GitHub created it and never used it" are
 * different states, and that the first never produces a trigger at all.
 *
 * The trigger page's variants are the server's, because there the row is
 * already somebody's and nothing is discarded.
 */
export const ERR_SIGNIN = "GitHub no longer accepts your sign-in. Nothing was created.";
/** `trg-err-admin`. Unguessable from outside: pushing to a repository does
 *  not let you hook it. */
export const errAdmin = (repo: string) =>
  `GitHub needs admin on ${repo} to create a hook, and you do not have it. Nothing was created.`;
/** `trg-err-hooklimit`. The one sentence in the feature that sends somebody
 *  to github.com, because Firetower cannot delete a hook it does not own. */
export const errHookLimit = (repo: string) =>
  `${repo} is at GitHub's limit of 20 hooks for this event. Nothing was created. Delete one on GitHub, or choose another repository.`;
/** `trg-err-nogithub`. Pressing the button again is the way through, and the
 *  button is still there. */
export const ERR_NO_GITHUB = "GitHub did not answer. Nothing was created.";
/** `trg-err-norepo`. */
export const errNoRepo = (repo: string) => `${repo} no longer exists on GitHub.`;
/** `sch-err-write`. */
export const ERR_WRITE = "Firetower could not write that down.";
/** `trg-act-connect`. */
export const CONNECT_GITHUB = "Connect GitHub";

/* ── the three listening states ────────────────────────────────────────── */

/** `trg-state-setup`. Follows the turn-on, not the save. */
export const STATE_SETUP = "Setting up on GitHub.";
/** `trg-state-listening`. */
export const STATE_LISTENING = "Listening.";
/** `trg-state-notlistening`. */
export const STATE_NOT_LISTENING = "Not listening.";
/**
 * `trg-state-notlistening-why`.
 *
 * It survives because pass one still cannot show the difference between a
 * hook GitHub refused and one it created and never used.
 */
export const STATE_NOT_LISTENING_WHY = "GitHub accepted the hook and nothing has arrived from it.";
/** `trg-act-checkagain`. **Nothing periodic behind it in pass one** — this is
 *  the whole of the health story, and somebody has to press it. */
export const CHECK_AGAIN = "Check again";
/** `trg-act-delete`. */
export const DELETE_TRIGGER = "Delete trigger";
/** `trg-state-nohook`. *Delete trigger* is already beside it as the way out. */
export const STATE_NO_HOOK = "GitHub does not have this hook.";
/** The sentence a paused trigger's page shows in place of a listening state. */
export const PAUSED_FULL_STOP = "Paused.";

/* ── what arrived ──────────────────────────────────────────────────────── */

/** `trg-hist-title`. With the total beside it. */
export const HISTORY_TITLE = "What arrived";
/** `trg-hist-all`, `trg-hist-started`, `trg-hist-nothing`. */
export const FILTER_ALL = "All";
export const FILTER_STARTED = "Started";
export const FILTER_NOTHING = "Nothing started";
/** `trg-hist-col-did`, `trg-hist-col-when`, `trg-hist-col-took`. */
export const COL_DID = "What arrived, and what it did";
export const COL_ARRIVED = "Arrived";
export const COL_TOOK = "Took";
/** `trg-hist-older`. */
export const OLDER = "Older";
/** `trg-hist-count`. A count, not a literal: the shape is `{shown} of
 *  {total}`, and the sheet draws `10 of 214`. */
export const countOf = (shown: number, total: number) => `${shown} of ${total}`;

/**
 * `trg-nocapacity`.
 *
 * Replaces the schedule's version, whose last clause — *the next run will be
 * attempted at its usual time* — is false for a trigger.
 */
export const NO_CAPACITY =
  "Runs are being refused rather than started. Nothing is deleted to make room. A refused run is not a failure, so this trigger is not moving towards pausing itself. Each merge that was refused is gone and nothing will go back for it.";

/* ── the facts rail ────────────────────────────────────────────────────── */

/** `trg-facts-github`. Mirrors the list's section heading rather than reusing
 *  *Trigger*, which collides with the destination's own name. */
export const FACTS_GITHUB = "On GitHub";
/** `trg-facts-repo`, `trg-facts-base`, `trg-facts-heard`, `trg-facts-who`. */
export const FACTS_REPO = "Repository";
export const FACTS_BASE = "Merged into";
export const FACTS_HEARD = "Last heard";
/** Whose sign-in registered the hook. One Firetower holds one token per
 *  person per host. */
export const FACTS_WHO = "Connected as";

/** `trg-facts-nothing`, and the four rows under it. */
export const FACTS_NOTHING = "When a merge starts nothing";
export const FACTS_BUSY_K = "If a run is already going";
export const FACTS_BUSY_V = "Nothing starts for the new merge, and nothing goes back for it later.";
export const FACTS_DOWN_K = "If Firetower is not running";
/**
 * **The most load-bearing new sentence in pass one.** Nothing else anywhere
 * says this, and pass one produces no history row for it — a merge that
 * lands while Firetower is not running leaves no trace at all.
 */
export const FACTS_DOWN_V = "The delivery is lost. GitHub does not retry.";
export const FACTS_DISK_K = "If a machine is low on disk";
export const FACTS_DISK_V =
  "The run is refused and nothing starts. It does not count as a failure. The merge is gone.";
/** `trg-facts-paused-k`. Widened from *If this trigger is paused*, so it
 *  covers a trigger waiting for approval as well as one somebody switched
 *  off. Both lose merges the same way. */
export const FACTS_PAUSED_K = "If this trigger is not on";
export const FACTS_PAUSED_V =
  "GitHub keeps delivering and Firetower ignores it. Nothing is kept for when you turn it back on.";

/** `sch-facts-overrun-v`, changed. The shipped sentence adds that the next
 *  run is skipped, which for a trigger is its own row. */
export const FACTS_OVERRUN_V = "It is never stopped. A second overrun pauses this trigger.";

/* ── deleting ──────────────────────────────────────────────────────────── */

/**
 * `trg-del-body`. The shipped body does not mention the hook.
 *
 * Deleting writes to a third party under the person's own account, which is
 * worth stating before a destructive press — and it is best effort (D9), so
 * the sentence says what is attempted rather than promising it.
 */
export const deleteBody = (repo: string) =>
  `The schedule stops and its hook is removed from ${repo} on GitHub. Its run history is deleted and cannot be recovered. Workspaces from past runs are not affected, and a run in progress carries on — to stop that, use Stop the run first.`;

/* ── the reachability dead end ─────────────────────────────────────────── */

/** `trg-dead-head`. */
export const DEAD_HEAD = "GitHub cannot reach this Firetower.";
/**
 * `trg-dead-localhost`. **Kept long on purpose**: a dead end that names what
 * would change it.
 *
 * The only one of the sheet's three second lines pass one can draw — see this
 * module's own header for why the other two are not here.
 */
export const deadLocalhost = (address: string) =>
  `It answers at ${address}, and GitHub refuses localhost and 127.0.0.1 outright. Delivery needs an address GitHub can resolve from the internet and a certificate it can verify.`;
/** `trg-dead-clock`. */
export const DEAD_CLOCK = "A clock works here. A GitHub event does not.";
/** `trg-dead-act`. The only destination pass one offers. */
export const DEAD_ACTION = "Deployment settings";
