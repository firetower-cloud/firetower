/**
 * What the flow has collected, and the two things the chrome reads off it.
 *
 * No React and no I/O, for `scene.ts`'s and `steps.ts`'s reason: the suite
 * has no DOM, so anything that can only be checked by clicking cannot be
 * checked at all. Keeping the derivation here means the rules — which steps
 * have collapsed into a row, what the facts card says — are a table a test
 * can assert whole, and `Flow.tsx` is left holding state and handlers.
 */
import type { Step } from "~/ui/onboarding/steps";
import {
  MY_OWN_COMPUTER,
  NO_CODE_NEEDED,
  YOUR_OWN_COMPUTER,
  machineChosen,
  machineReady,
  machineStarting,
} from "~/ui/onboarding/onboarding-copy";

/**
 * Every answer the flow collects.
 *
 * Empty strings rather than nulls: *nothing was said* and *this was cleared*
 * are the same state everywhere here, and a step that was skipped has no row
 * either way.
 */
export type Answers = {
  /** The job asked for at `task`, or empty where *I'll decide later* was pressed. */
  ask: string;
  /** Whether a computer of their own was chosen at `where`. */
  own: boolean;
  /**
   * The chosen shape's **display name**, which is what every surface shows:
   * *Small*, *Standard*. Empty until one is chosen.
   *
   * Separate from [`shape`] because the two are different strings for
   * different jobs and conflating them puts `standard-4x16` on the facts
   * card. The catalogue is the only source of either.
   */
  size: string;
  /** The chosen shape's code, which is what is rented and what crosses the provider. */
  shape: string;
  /** What they called their Firetower at `pay`. */
  org: string;
  /** The agent signed in to at `agent`, by label, or empty where *Do this later* was pressed. */
  agent: string;
  /** Which agent is chosen, by kind. Separate from the label for `specsOf`'s reason. */
  agentKind: string;
  /** The account row this flow made, once it has one. */
  accountId: string;
  /** The repository chosen at `code`, by slug. Empty until one is. */
  repo: string;
  /** Its id, which is what a session is started against. */
  repoId: string;
  /**
   * Whether *No code for this one* was pressed.
   *
   * **A flag rather than `repo === ""`**, because those are two different
   * states and only one of them is an answer. Somebody who has not reached
   * `code` has no repository either, and reading the absence as a decision
   * puts *No code needed* on the card for a step they never saw. It is
   * reachable: `ready` can go back to `code` and forward again.
   */
  noCode: boolean;
  /** The address typed at `computer`, as `you@your-computer`. */
  address: string;
  /** The host this flow made, once it exists. Empty on the rented path until `pay`. */
  hostId: string;
  /** How many people it is being bought for. One until somebody says otherwise. */
  seats: number;
  /** The organisation this flow made, once `pay` has made it. */
  orgId: string;
  /** Whether the machine has answered yet. */
  up: boolean;
};

export const NOTHING: Answers = {
  ask: "",
  own: false,
  size: "",
  shape: "",
  org: "",
  agent: "",
  agentKind: "",
  accountId: "",
  repo: "",
  repoId: "",
  noCode: false,
  address: "",
  hostId: "",
  seats: 1,
  orgId: "",
  up: false,
};

/** One collapsed row: which step, and what was said. */
export type Said = { step: Step; text: string };

/**
 * The answered steps, collapsed, for the step currently being drawn.
 *
 * **Built from the answers and not from the step index.** A row appears
 * because something was said, not because a screen was walked past — so
 * *I'll decide later* at `task` and *Do this later* at `agent` leave no row,
 * which is right: there is nothing to show and nothing to change back to.
 *
 * `code` is the one step whose *no* is still an answer: *No code for this
 * one* is a decision about the job, and `ready` names it on the facts card,
 * so it gets a row saying so.
 *
 * Each row's text is the answer itself. Nothing here composes a sentence
 * about one.
 */
export function saidSoFar(step: Step, a: Answers, order: readonly Step[]): Said[] {
  const behind = (s: Step) => order.indexOf(s) < order.indexOf(step) && order.indexOf(step) >= 0;
  const rows: Said[] = [];
  if (behind("task") && a.ask.trim()) rows.push({ step: "task", text: a.ask.trim() });
  if (behind("where") && (a.own || a.size)) {
    /* **`MY_OWN_COMPUTER`, which is the option they pressed, and not
       `YOUR_OWN_COMPUTER`, which is what the facts card calls it.** The row
       echoes the answer; the card describes the setup. The two strings are a
       word apart and swapping them puts the interface's voice into a row
       that is supposed to be theirs. */
    rows.push({ step: "where", text: a.own ? MY_OWN_COMPUTER : machineChosen(a.size) });
  }
  if (behind("pay") && a.org.trim()) rows.push({ step: "pay", text: a.org.trim() });
  if (behind("agent") && a.agent) rows.push({ step: "agent", text: a.agent });
  if (behind("code")) {
    if (a.repo) rows.push({ step: "code", text: a.repo });
    else if (a.noCode) rows.push({ step: "code", text: NO_CODE_NEEDED });
  }
  return rows;
}

/**
 * **What has to survive the provider**, which is everything answered before
 * `pay` that the far side still needs.
 *
 * Here rather than inline at the hand-off, and the reason is the mutation
 * that found it: deleting the whole `carry` argument from the flow's call
 * left the entire suite green, because nothing in it ever executed that
 * line. `answers.ts` has no React in it, so this can be asserted directly
 * and round-tripped through the real writer and the real reader — see
 * `answers.test.ts`.
 *
 * Three keys and no more. `orgId`, `name` and `seats` are the purchase's
 * own and `leaveForTheProvider` already takes them; what is here is the
 * onboarding's: the job somebody asked for at step 2, whether they chose a
 * computer of their own, and the machine's display name. Each is read on
 * the far side by something a person can see — the facts card, the step
 * count, the `where` summary row.
 */
export function carried(a: Answers): { ask: string; own: boolean; size: string } {
  return { ask: a.ask, own: a.own, size: a.size };
}

/** One line on the facts card. */
export type Fact = { text: string; ok: boolean; wait?: boolean };

/**
 * The facts card, on the prototype's rules.
 *
 * The machine from `pay` onwards — the step where it has been paid for
 * rather than merely chosen. From `agent` onwards a rented machine is
 * *starting* or *ready* rather than simply named, because by then something
 * is actually being waited for. A computer of your own never says either:
 * it is theirs, and it is on or it is not.
 */
export function factsFor(step: Step, a: Answers, order: readonly Step[]): Fact[] {
  const at = order.indexOf(step);
  const facts: Fact[] = [];
  if (at >= order.indexOf("pay")) {
    if (a.own) {
      facts.push({ text: YOUR_OWN_COMPUTER, ok: true });
    } else if (at > order.indexOf("pay")) {
      facts.push({
        text: a.up ? machineReady(a.size) : machineStarting(a.size),
        ok: a.up,
        wait: !a.up,
      });
    } else {
      facts.push({ text: machineChosen(a.size), ok: true });
    }
  }
  if (a.agent && (step === "code" || step === "ready")) facts.push({ text: a.agent, ok: true });
  if (step === "ready" && (a.repo || a.noCode)) {
    facts.push({ text: a.repo || NO_CODE_NEEDED, ok: true });
  }
  return facts;
}
