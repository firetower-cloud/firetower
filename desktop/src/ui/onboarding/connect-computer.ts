/**
 * Connecting a computer of their own: probe, add, start the worker install,
 * and go on without waiting for it.
 *
 * The order is `config/Machines.tsx`'s, which is the screen that already does
 * this in the product. Probe first, because a host saved before ssh has got
 * in is a row that looks broken; then create; then the worker.
 *
 * ## The install is started and not awaited, and that part is right
 *
 * Installing takes about a minute. `agent` is the next step and it reads
 * `useHostReadiness`, so the waiting happens on a screen that has something
 * else on it. Blocking here is the two-minute wall the hand-off exists to
 * avoid.
 *
 * **What was wrong was where the failure went, which was nowhere.** The call
 * was `void installWorker.mutateAsync({ id: host.id }).catch(() => {})`, with
 * a comment saying the readiness report would read it. It cannot:
 * `useInstallWorker()` is a plain `useMutation`, so its error lives on the
 * hook instance that called it, and `components/HostReadiness` has an
 * instance of its own that never ran anything. Its `problem` line was
 * therefore always empty for an install started here.
 *
 * So somebody whose install failed walked the rest of the flow and arrived at
 * a machine with no worker on it and no sentence anywhere saying why — which
 * is what happened on 2026-12-27 to an own-computer customer, while
 * firetower-v0.95.2 had no worker tarball published at all. `onWorkerTrouble`
 * is the half that was missing.
 *
 * ## Why it is a module rather than a closure in `Flow`
 *
 * `finish.ts`'s reason, and it was paid for the same way: there is no DOM in
 * this suite, so a sequence living inside a component can only be tested by
 * reading `Flow.tsx`'s source text, and a commented-out line still contains
 * the words a source read looks for. Passed its mutations, the sequence can
 * be executed — including the thing that is hardest to assert from outside,
 * that it goes forward *before* the install finishes.
 */
import { Cause, type Compute, type Diagnosis, type Reached } from "~/api/generated/model";

/** What `POST /hosts` answers with, narrowed to the one field this reads. */
type Made = { id: string };

export type Connected = {
  /**
   * The worker install this started, when it started one.
   *
   * Nothing awaits it — the hand-off is the design. It is handed back so a
   * test can wait for the thing the product deliberately does not.
   */
  installing?: Promise<void>;
};

export async function connectComputer({
  host,
  user,
  probe,
  create,
  installWorker,
  invalidateHosts,
  onHost,
  onTold,
  onWorkerTrouble,
  onForward,
}: {
  /** The address, already parsed. Empty is refused by the caller, not here. */
  host: string;
  user?: string;
  probe: (args: { data: { compute: Compute } }) => Promise<Reached>;
  create: (args: { data: { compute: Compute } }) => Promise<Made>;
  installWorker: (args: { id: string }) => Promise<unknown>;
  invalidateHosts: () => Promise<unknown>;
  /** The machine that was added, for the rest of the flow to use. */
  onHost: (id: string) => void;
  /** A probe that did not get in, in the server's own words. */
  onTold: (said: Diagnosis | null) => void;
  /**
   * A worker install that failed, in the server's own words.
   *
   * Separate from `onTold` because they land on different screens: a probe
   * that failed keeps somebody on `computer`, and an install that failed is
   * read a step later, on `agent`.
   */
  onWorkerTrouble: (said: unknown) => void;
  onForward: () => void;
}): Promise<Connected> {
  onTold(null);
  const body = {
    compute: { type: "Server", host, user, key: { type: "Managed" } } as Compute,
  };

  try {
    const reached = await probe({ data: body });
    if (!reached.reached) {
      onTold(reached.diagnosis ?? null);
      return {};
    }

    const made = await create({ data: body });
    await invalidateHosts();
    onHost(made.id);

    /* **`Cause.WorkerMissing`, not the string.** This is the ordinary answer
       for a machine nobody has connected before: ssh gets in, the shell
       cannot find `firetower-worker`, and `diagnose.rs` names it — with
       `reached: true`, because the address, the account and the key are all
       right. A literal here would be a second copy of a wire value, and the
       generated enum is the one that moves when the server's does. */
    const installing =
      reached.diagnosis?.cause === Cause.WorkerMissing
        ? installWorker({ id: made.id }).then(
            () => undefined,
            /* **Not swallowed.** See the header: this is the only place the
               failure exists, and `agent` is where it is read. */
            (e: unknown) => onWorkerTrouble(e),
          )
        : undefined;

    /* Forward now, with the install still in flight. */
    onForward();
    return { installing };
  } catch (e) {
    onTold({ summary: (e as Error).message } as Diagnosis);
    return {};
  }
}
