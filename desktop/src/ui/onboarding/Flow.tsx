/**
 * The seven steps behind the sign-in, and the answers they collect.
 *
 * `sign` is not here. It happens before a session exists — `Connect` draws
 * it, outside `Gate` — so the flow this component owns starts at `task`. The
 * two halves share the surface and the scene and nothing else, which is the
 * whole cost of the split: `Onboarding` takes a step name and `Scene` is a
 * pure function of one.
 *
 * ## The state is client-side, by decision
 *
 * Closing the tab starts over. That was chosen because it is reversible: no
 * migration, no half-finished rows on the server, nothing to clean up if the
 * shape of the flow changes next week. The one exception is the Stripe round
 * trip, which leaves this origin and comes back — `BuyOrganisation`'s `Held`
 * blob carries the answers across, and that is not persistence, it is the
 * same tab finishing the same purchase.
 *
 * ## The held ask
 *
 * The flow asks for the job at step 2 and cannot start it until step 7:
 * there is no host, no agent account and no repository until then. So it is
 * held here, spent at `ready`, and dropped if no agent was ever connected —
 * which is one of the three lines that step has.
 */
import { useState } from "react";
import { Onboarding } from "~/ui/onboarding/Onboarding";
import { Task } from "~/ui/onboarding/steps/Task";
import { factsFor, saidSoFar, NOTHING, type Answers } from "~/ui/onboarding/answers";
import { next, orderFor, previous, type Step } from "~/ui/onboarding/steps";

export function Flow({
  start = "task",
  onSignOut,
}: {
  /**
   * Where to open.
   *
   * The product never passes it — the flow starts at `task`, because `sign`
   * is behind it and `Connect` drew that. It is here so the dev preview can
   * open at a step without walking to it, which is the same thing
   * `Connect`'s `Who` does with `from`.
   */
  start?: Step;
  onSignOut: () => void;
}) {
  const [step, setStep] = useState<Step>(start);
  const [answers, setAnswers] = useState<Answers>(NOTHING);
  const answer = (patch: Partial<Answers>) => setAnswers((a) => ({ ...a, ...patch }));

  const { ask, own } = answers;
  const order = orderFor(own);
  const go = (to: Step) => setStep(to);
  const onward = () => go(next(step, own));

  /* Both derivations are `answers.ts`'s, which has no React in it so the
     tables can be asserted whole. All this adds is where each row goes back
     to. */
  const summaries = saidSoFar(step, answers, order).map((said) => ({
    ...said,
    onChange: () => go(said.step),
  }));

  return (
    <Onboarding
      step={step}
      own={own}
      summaries={summaries}
      facts={factsFor(step, answers, order)}
      jobLine={ask.trim() || undefined}
      onBack={() => go(previous(step, own))}
      onSignOut={onSignOut}
    >
      {step === "task" && (
        <Task
          ask={ask}
          onAsk={(v) => answer({ ask: v })}
          onContinue={onward}
          onLater={() => {
            answer({ ask: "" });
            go(next("task", own));
          }}
        />
      )}
    </Onboarding>
  );
}
