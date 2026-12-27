/**
 * *What should we do first?* — the step the whole flow is shaped around.
 *
 * It is second rather than last because the job is the thing somebody came
 * with, and everything after it is configuration for that job. Nothing here
 * can start it: there is no host, no agent account and no repository until
 * `ready`. So the answer is **held** — see `Flow.tsx` for where, and
 * `BuyOrganisation.tsx`'s `Held` for the one place it has to survive a
 * navigation off this origin.
 *
 * A textarea rather than a single line, because *say it the way you would to
 * a colleague* is an instruction somebody takes literally and a one-line
 * field says they should not.
 *
 * ## The three chips fill the field; they do not answer the step
 *
 * Pressing one writes it into the textarea and leaves the cursor there, so
 * it reads as a starting point rather than as a choice. `StartComposer` does
 * the same thing with its own suggestions.
 *
 * ## *I'll decide later* is a real answer
 *
 * It goes forward with nothing held, and `ready` has a line for exactly that
 * state. It is not a skip link: somebody who does not yet know what they
 * want still needs a machine and an agent.
 */
import {
  CONTINUE,
  DECIDE_LATER,
  TASK_HEADING,
  TASK_IDEAS,
  TASK_PLACEHOLDER,
  TASK_SUB,
  YOUR_FIRST_JOB,
} from "~/ui/onboarding/onboarding-copy";

export function Task({
  ask,
  onAsk,
  onContinue,
  onLater,
}: {
  ask: string;
  onAsk: (v: string) => void;
  onContinue: () => void;
  /** Forward with the ask dropped. */
  onLater: () => void;
}) {
  return (
    <>
      <div>
        <h1>{TASK_HEADING}</h1>
        <p>{TASK_SUB}</p>
      </div>

      <textarea
        autoFocus
        rows={4}
        value={ask}
        onChange={(e) => onAsk(e.target.value)}
        placeholder={TASK_PLACEHOLDER}
        aria-label={YOUR_FIRST_JOB}
        data-testid="ob-ask"
        className="fld"
      />

      <div className="ob-chips">
        {TASK_IDEAS.map((idea) => (
          <button
            key={idea}
            onClick={() => onAsk(idea)}
            data-testid={`ob-idea-${TASK_IDEAS.indexOf(idea)}`}
            className="ob-chip"
          >
            {idea}
          </button>
        ))}
      </div>

      <div className="ob-ends">
        <button onClick={onContinue} data-testid="ob-continue" className="go">
          {CONTINUE}
        </button>
        <button onClick={onLater} data-testid="ob-later" className="alt">
          {DECIDE_LATER}
        </button>
      </div>
    </>
  );
}
