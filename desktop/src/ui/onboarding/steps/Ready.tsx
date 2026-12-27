/**
 * *Your Firetower is up* — the last step, and the only one that spends
 * anything.
 *
 * Three second lines, and they are a complete case analysis of what has
 * happened by the time somebody gets here:
 *
 * * **No agent connected.** Nothing can start, so the line says signing in
 *   is still available and that work follows from it. The held job is
 *   dropped — there is nothing to run it with.
 * * **An agent and a job.** Something has already started, and the line says
 *   the tab can be closed. That is a promise this step keeps by actually
 *   creating the session.
 * * **An agent and no job.** Everything is connected and it is waiting.
 *
 * There is no fourth. A job with no agent is the first line, which is why it
 * says *whenever you like* rather than naming the job.
 *
 * The facts card beside this is the receipt: the machine, the agent and the
 * repository, built by `answers.ts` from the same answers these lines read.
 */
import { Loader2 } from "lucide-react";
import {
  OPEN_IT,
  READY_CONNECTED,
  READY_HEADING,
  READY_NO_AGENT,
  READY_STARTED,
} from "~/ui/onboarding/onboarding-copy";

/**
 * Which of the three it is.
 *
 * Exported and pure so the case analysis can be asserted as a table rather
 * than by rendering three screens — and so that *there is no fourth* is a
 * property a test can check over every combination.
 */
export function readyLine(agent: string, ask: string): string {
  if (!agent) return READY_NO_AGENT;
  return ask.trim() ? READY_STARTED : READY_CONNECTED;
}

export function Ready({
  agent,
  ask,
  busy,
  trouble,
  onOpen,
}: {
  /** The agent that was connected, or empty where *Do this later* was pressed. */
  agent: string;
  /** The job held since step 2, or empty. */
  ask: string;
  /** Whether the held job is being started. */
  busy: boolean;
  /** Anything that went wrong finishing. The server's words. */
  trouble: string | null;
  onOpen: () => void;
}) {
  return (
    <>
      <div>
        <h1>{READY_HEADING}</h1>
        <p data-testid="ob-ready-line">{readyLine(agent, ask)}</p>
      </div>

      {trouble && (
        <div className="ob-told" data-testid="ob-ready-trouble">
          <b>{trouble}</b>
        </div>
      )}

      <button disabled={busy} onClick={onOpen} data-testid="ob-open" className="go">
        {busy ? <Loader2 className="h-4 w-4 animate-spin" strokeWidth={2} /> : OPEN_IT}
      </button>
    </>
  );
}
