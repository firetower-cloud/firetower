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
  MY_OWN_MACHINE,
  NO_CODE_NEEDED,
  YOUR_OWN_MACHINE,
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
  /** Whether a machine of their own was chosen at `where`. */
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
  /**
   * The repositories selected at `code`, by slug.
   *
   * **A list, because the step imports as many as were ticked.** It was one
   * slug and one id: *Use this one*. Importing a single repository at
   * signup is the unusual case, and a list of fifteen with one radio button
   * on it is a question the step was not asking.
   */
  repos: string[];
  /** Their ids, once `code` has imported them. Same order as [`repos`]. */
  repoIds: string[];
  /**
   * Whether *Not now* was pressed.
   *
   * **A flag rather than `repos.length === 0`**, because those are two
   * different states and only one of them is an answer. Somebody who has
   * not reached `code` has no repository either, and reading the absence as
   * a decision puts *No code needed* on the card for a step they never saw.
   * It is reachable: `ready` can go back to `code` and forward again.
   */
  noCode: boolean;
  /** The address typed at `computer`, as `you@your-machine`. */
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
  own: false,
  size: "",
  shape: "",
  org: "",
  agent: "",
  agentKind: "",
  accountId: "",
  repos: [],
  repoIds: [],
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
 * *Do this later* at `agent` leaves no row, which is right: there is nothing
 * to show and nothing to change back to.
 *
 * `code` is the one step whose *no* is still an answer: *Not now* is a
 * decision, and `ready` names it on the facts card, so it gets a row saying
 * so.
 *
 * Each row's text is the answer itself. Nothing here composes a sentence
 * about one.
 */
export function saidSoFar(step: Step, a: Answers, order: readonly Step[]): Said[] {
  const behind = (s: Step) => order.indexOf(s) < order.indexOf(step) && order.indexOf(step) >= 0;
  const rows: Said[] = [];
  if (behind("where") && (a.own || a.size)) {
    /* **`MY_OWN_MACHINE`, which is the option they pressed, and not
       `YOUR_OWN_MACHINE`, which is what the facts card calls it.** The row
       echoes the answer; the card describes the setup. The two strings are a
       word apart and swapping them puts the interface's voice into a row
       that is supposed to be theirs.

       **And it stays when `computer` is skipped**, unlike the card's line
       below: this row is what they *said* at `where`, and they did say it.
       Skipping the next step does not unsay it, and the row is the way back
       to change the answer. */
    rows.push({ step: "where", text: a.own ? MY_OWN_MACHINE : machineChosen(a.size) });
  }
  if (behind("pay") && a.org.trim()) rows.push({ step: "pay", text: a.org.trim() });
  if (behind("agent") && a.agent) rows.push({ step: "agent", text: a.agent });
  if (behind("code")) {
    /* **Every slug, not a count.** The row is the answer echoed back, and
       four repositories named is what they chose; *4 repositories* would be
       this file describing it, which is the thing `CHANGE`'s note says this
       section does not do. */
    if (a.repos.length) rows.push({ step: "code", text: a.repos.join(", ") });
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
 * **Two keys now, and it was three.** `ask` was the job somebody typed at
 * step 2 and it is gone with that step; there is nothing on the far side to
 * spend it on. What is left is still load-bearing and still cannot be
 * dropped silently: `own` decides how long the flow is and `size` is the
 * machine's display name, which is the only one of these a person reads —
 * without it the facts card said *" machine, starting"* about a machine
 * they had just paid for. `orgId`, `name` and `seats` are the purchase's
 * own and `leaveForTheProvider` already takes them.
 */
export function carried(a: Answers): { own: boolean; size: string } {
  return { own: a.own, size: a.size };
}

/** One line on the facts card. */
export type Fact = { text: string; ok: boolean; wait?: boolean };

/**
 * The facts card, on the prototype's rules.
 *
 * The machine from `pay` onwards — the step where it has been paid for
 * rather than merely chosen. From `agent` onwards a rented machine is
 * *starting* or *ready* rather than simply named, because by then something
 * is actually being waited for. A machine of your own never says either:
 * it is theirs, and it is on or it is not.
 *
 * **A machine with no name gets no line**, which is `saidSoFar`'s rule one
 * section up — a row appears because something is known, not because a
 * screen was walked past. Every sentence here is built by putting the name
 * in front of a word, so an empty one reads *" machine, starting"*: a
 * leading space where the machine somebody paid for should be. The states
 * that produce it are real — a catalogue that has not answered, and a
 * resumed flow naming the machine off the fleet a render later — and in
 * both of them the honest card says nothing yet rather than something
 * broken.
 */
export function factsFor(step: Step, a: Answers, order: readonly Step[]): Fact[] {
  const at = order.indexOf(step);
  const facts: Fact[] = [];
  if (at >= order.indexOf("pay") && (a.own || a.size)) {
    if (a.own) {
      /* **`hostId` and not `own`**, which are two different questions that
         agreed only while `computer` was compulsory. `own` is *which path
         was chosen*; this card is a receipt for *what was set up*. With the
         step skippable they come apart, and reading the choice as the
         connection drew a ticked line claiming a machine nobody had
         connected — the same class of mistake as the leading space, and
         worse, because this one is legible and wrong rather than visibly
         broken.

         A machine that is not there gets no line, which is this section's
         rule already: a row appears because something is known. */
      if (a.hostId) facts.push({ text: YOUR_OWN_MACHINE, ok: true });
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
  if (step === "ready" && (a.repos.length || a.noCode)) {
    /* One line, however many were imported — the card is a column 340px
       wide over a picture, and fifteen ticks is a list rather than a
       receipt. */
    facts.push({ text: a.repos.join(", ") || NO_CODE_NEEDED, ok: true });
  }
  return facts;
}
