/**
 * Finishing, which is the only step of the flow that spends anything.
 *
 * Two things happen here and nowhere else, and the order between them is
 * the whole of this module.
 *
 * **The held job is spent.** It was asked for at step 2 and could not be
 * started until now — there was no host, no agent account and no
 * repository. If an agent was connected and something was typed, this is
 * the session that *Your agent has started on its first job* is promising.
 * If no agent was connected the job is dropped, and `ready`'s first line is
 * what says so.
 *
 * **`complete_setup` is called.** This is the fix for the defect the
 * specification traced: `Setup.tsx` is the only other thing in the product
 * that calls it, and a cloud customer reached that screen on the way back
 * from Stripe — *"{their own organisation} is set up"* over **Open
 * Firetower**, the self-hoster's finishing screen, shown to somebody who
 * had just paid for a subscription. Once this has run,
 * `useGate().setup` is false and `Gate` never draws it for a cloud customer
 * again. `Setup.tsx` is not edited and keeps working for self-hosters, for
 * whom it is the right screen and the only one.
 *
 * ## Why it is a module rather than a closure in `Flow`
 *
 * It was `Flow`'s `open()`, and the four tests about it were reads of
 * `Flow.tsx`'s **source text** — because there is no DOM in this suite and
 * both of these are network calls. A mutation proved what that is worth:
 * making **Open it** a complete no-op left the suite unchanged, since a
 * commented-out line still contains `completeSetup.mutateAsync()`.
 *
 * The mutations are passed in, exactly as `purchase.ts` takes them, so each
 * caller keeps its own React Query hooks and this is the order they go in
 * and what is done with the answers. Now the sequence can be executed by a
 * test rather than described to one.
 */
import type { Answers } from "~/ui/onboarding/answers";

/** What a created session needs, narrowed to the fields this flow fills. */
type SessionBody = {
  name: string;
  prompt: string;
  agent: string;
  accountId: string;
  hostId: string | undefined;
  repos: { repoId: string }[];
};

export async function finish({
  answers,
  createSession,
  completeSetup,
  onTrouble,
}: {
  answers: Answers;
  createSession: (args: { data: SessionBody }) => Promise<unknown>;
  completeSetup: () => Promise<unknown>;
  /** Whatever the server said about a session that would not start. */
  onTrouble: (said: unknown) => void;
}): Promise<void> {
  const job = answers.ask.trim();
  if (job && answers.agentKind && answers.accountId) {
    try {
      await createSession({
        data: {
          /* The job, as the workspace is called. 80 is what `StartComposer`
             cuts to. */
          name: job.slice(0, 80),
          prompt: job,
          agent: answers.agentKind,
          accountId: answers.accountId,
          hostId: answers.hostId || undefined,
          repos: answers.repoId ? [{ repoId: answers.repoId }] : [],
        },
      });
    } catch (e) {
      /* **A session that fails does not strand them.** The organisation
         exists and is paid for; the agent and the repository are connected.
         Refusing to let somebody into a working product because one
         workspace would not start would be the worst trade on this screen.
         The refusal is shown and the way in stays open. */
      onTrouble(e);
    }
  }
  /* **After the session, and whether or not it started.** What this marks
     is that onboarding is finished, which it is either way — and leaving it
     unmarked is what puts the self-hoster's finishing screen in front of a
     cloud customer on their next load. */
  try {
    await completeSetup();
  } catch {
    /* The server refuses this without an organisation, and there is one by
       now. A refusal here is not worth a screen: the worst of it is `Setup`
       drawing once more, which `Gate` handles. */
  }
}
