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
import { useRef, useState } from "react";
import { useListShapes } from "~/api/generated/machines/machines";
import {
  catalogueState,
  notAfterA404,
  offeredShapes,
  offersAMachine,
  type CatalogueState,
} from "~/ui/machine-catalogue";
import { Onboarding } from "~/ui/onboarding/Onboarding";
import { Task } from "~/ui/onboarding/steps/Task";
import { Where } from "~/ui/onboarding/steps/Where";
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
