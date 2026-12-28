/**
 * *Your Firetower is up* — the last step, and it no longer spends anything.
 *
 * Two second lines, and they are a complete case analysis of what has
 * happened by the time somebody gets here:
 *
 * * **No agent connected.** Nothing can run, so the line says signing in is
 *   still available and that work follows from it.
 * * **An agent connected.** Everything is connected and it is waiting.
 *
 * ## There were three, and the third was the promise
 *
 * *Your agent has started on its first job. You can close this tab and it
 * will keep going.* was drawn whenever a job had been typed at step 2, and
 * the owner's whole note about this flow is that it *makes you believe
 * something will run in the end* when nothing starts on its own. The step
 * that asked for the job is deleted and so is the session this one used to
 * create, so there is no third case and no promise to keep.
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
} from "~/ui/onboarding/onboarding-copy";

/**
 * Which of the two it is.
 *
 * Exported and pure so the case analysis can be asserted as a table rather
 * than by rendering two screens.
 */
export function readyLine(agent: string): string {
  return agent ? READY_CONNECTED : READY_NO_AGENT;
}

export function Ready({
  agent,
  busy,
  onOpen,
}: {
  /** The agent that was connected, or empty where *Do this later* was pressed. */
  agent: string;
  /** Whether onboarding is being marked finished. */
  busy: boolean;
  onOpen: () => void;
}) {
  return (
    <>
      <div>
        <h1>{READY_HEADING}</h1>
        <p data-testid="ob-ready-line">{readyLine(agent)}</p>
      </div>

      <button disabled={busy} onClick={onOpen} data-testid="ob-open" className="go">
        {busy ? <Loader2 className="h-4 w-4 animate-spin" strokeWidth={2} /> : OPEN_IT}
      </button>
    </>
  );
}
