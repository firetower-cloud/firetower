/**
 * *Your Firetower is up* — the last step, and it no longer spends anything.
 *
 * Three second lines, and they are a complete case analysis of what has
 * happened by the time somebody gets here:
 *
 * * **No machine.** Nothing can run and nothing the agent half could say
 *   would change that, so this is the line whichever way the agent went.
 * * **No agent connected.** Nothing can run, so the line says signing in is
 *   still available and that work follows from it.
 * * **An agent connected.** Everything is connected and it is waiting.
 *
 * ## The first of the three is new, and it is new because the flow changed
 *
 * `computer` can be skipped, so this step can be reached by somebody with
 * an organisation and no machine. Both of the other two assert a machine:
 * *Everything is connected* is flatly false, and *sign in to an agent and
 * it can start working* is a promise about an agent with nowhere to run.
 * That is the shape of the line deleted below, reached from the other
 * direction.
 *
 * ## A different third line was deleted, and it is not this one
 *
 * *Your agent has started on its first job. You can close this tab and it
 * will keep going.* was drawn whenever a job had been typed at step 2, and
 * the owner's whole note about this flow is that it *makes you believe
 * something will run in the end* when nothing starts on its own. The step
 * that asked for the job is deleted and so is the session this one used to
 * create, so that case is gone and there is no promise to keep.
 *
 * The line above replaces it in the count only. It is the opposite kind of
 * sentence: that one claimed work had begun, this one says what is missing
 * before any can.
 *
 * **The refusal line went with it.** `trouble` carried whatever the server
 * said about a session that would not start, and there is no session. What
 * is left of finishing is `complete_setup`, whose failure is not worth a
 * screen — see `finish.ts`.
 *
 * The facts card beside this is the receipt: the machine, the agent and the
 * repositories, built by `answers.ts` from the same answers this line reads.
 */
import { Loader2 } from "lucide-react";
import {
  OPEN_IT,
  READY_CONNECTED,
  READY_HEADING,
  READY_NO_AGENT,
  READY_NO_MACHINE,
} from "~/ui/onboarding/onboarding-copy";

/**
 * Which of the three it is.
 *
 * Exported and pure so the case analysis can be asserted as a table rather
 * than by rendering three screens.
 *
 * **The machine is asked first, and it is not a tie-break.** It outranks
 * the agent because it is the thing that blocks: an agent signed in to a
 * Firetower with no machine still has nowhere to run, so there is no
 * machine-less sentence the agent half could make true.
 */
export function readyLine(agent: string, machine: boolean): string {
  if (!machine) return READY_NO_MACHINE;
  return agent ? READY_CONNECTED : READY_NO_AGENT;
}

export function Ready({
  agent,
  machine,
  busy,
  onOpen,
}: {
  /** The agent that was connected, or empty where *Do this later* was pressed. */
  agent: string;
  /** Whether this flow ends with a machine. False where `computer` was skipped. */
  machine: boolean;
  /** Whether onboarding is being marked finished. */
  busy: boolean;
  onOpen: () => void;
}) {
  return (
    <>
      <div>
        <h1>{READY_HEADING}</h1>
        <p data-testid="ob-ready-line">{readyLine(agent, machine)}</p>
      </div>

      <button disabled={busy} onClick={onOpen} data-testid="ob-open" className="go">
        {busy ? <Loader2 className="h-4 w-4 animate-spin" strokeWidth={2} /> : OPEN_IT}
      </button>
    </>
  );
}
