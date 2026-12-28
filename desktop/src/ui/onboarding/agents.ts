/**
 * Which agents the flow offers, and which one is chosen.
 *
 * No React and no I/O, for `answers.ts`'s and `finish.ts`'s reason: the
 * suite has no DOM, so a rule that can only be checked by clicking cannot
 * be checked at all. Both of these shipped broken and both were invisible
 * to the whole suite, because `Flow.tsx` is a component and what the tests
 * could reach was its source text.
 *
 * `finish.ts` records what that is worth: making **Open it** a complete
 * no-op left the suite green, because a commented-out line still contains
 * the string somebody was grepping for. These two are functions so a test
 * can run them.
 */
import type { Agent as AgentKind, AgentView } from "~/api/generated/model";

/**
 * The agents this flow offers.
 *
 * Two, by decision. The prototype draws a third — Kimi — and it does not
 * ship; the specification's assumptions record it.
 *
 * **Typed `Set<Agent>`, and it shipped untyped holding the wrong strings.**
 * It held `"claude-code"` and `"codex"`; the wire sends `ClaudeCode` and
 * `Codex`. Every agent was filtered out and the step drew a heading, a
 * sentence and an empty control — the only thing to press was *Do this
 * later*. The call site read `SHIPPED.has(a.kind as string)`, and that cast
 * is what let it through: it threw away the one type that knew the answer.
 * Typed, `tsc` rejects a member that is not an `Agent`, which is a stronger
 * guard than any test of this list could be.
 */
export const SHIPPED: ReadonlySet<AgentKind> = new Set<AgentKind>(["ClaudeCode", "Codex"]);

/**
 * The ones to draw: shipped, enabled, and something this build can run.
 *
 * In the deployment's own order. `/agents` answers in the enum's order,
 * which puts Claude Code first, and that is also the prototype's order —
 * so the one chosen below is the one the drawing opens on without this
 * having to name it.
 */
export function offeredAgents(all: readonly AgentView[]): AgentView[] {
  return all.filter((a) => a.enabled && a.supported && SHIPPED.has(a.kind));
}

/**
 * **Which one is chosen, with the first offered as the answer until
 * somebody says otherwise.**
 *
 * The step drew *Claude Code* and *Codex* both unpressed — a grey track
 * with two grey words and nothing in it. From that state there is no
 * **Connect**, no `claude setup-token` and no device code, because every
 * one of those is behind *which agent*: the only thing to press was *Do
 * this later*.
 *
 * The prototype does not draw that. Its state opens at `agent: 'Claude
 * Code'`, so `on` is true for the first option and `byToken` is true under
 * it, and where the prototype and anything else disagree the prototype
 * wins.
 *
 * **A derivation and not an effect**, which is the whole point of it being
 * a function rather than a `useEffect`. Coming back from Stripe lands on
 * this step directly — it is the ordinary path for a paying customer, not
 * an edge — and an effect cannot run before the first render, so an effect
 * would paint the unanswered bar once and correct it a tick later, on the
 * screen somebody has just been charged for. This is right on the render
 * the options first exist.
 *
 * It never overrides an answer, and it answers with nothing when there is
 * nothing to offer.
 */
export function chosenAgentKind(said: string, offered: readonly AgentView[]): string {
  return said || offered[0]?.kind || "";
}
