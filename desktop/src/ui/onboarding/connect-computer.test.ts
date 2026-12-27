/**
 * Connecting a computer of their own: the sequence, executed.
 *
 * `computer.test.tsx` beside this asserts what the step *draws*. This asserts
 * what pressing **Connect** actually does, which is the half that went wrong:
 * a worker install was started and its failure was thrown away, so somebody
 * walked to the end of the flow and the only thing the product ever said
 * about their machine was that there was no worker on it.
 *
 * Four things are load bearing here and each has a case:
 *
 *   1. a probe that did not get in keeps them on the step, and adds nothing;
 *   2. a machine with no worker on it — which is every machine nobody has
 *      connected before — **does** get an install started;
 *   3. an install that fails reaches a person;
 *   4. the flow goes forward without waiting for it, which is the hand-off
 *      the step exists for and the thing a fix for 3 could quietly undo.
 */
import { describe, expect, it, vi } from "vitest";
import { connectComputer } from "~/ui/onboarding/connect-computer";
import { Cause, type Diagnosis, type Reached } from "~/api/generated/model";

const AT = "2026-12-27T12:00:00Z";

/**
 * What `probe_host` answers for a machine that ssh got into and that has no
 * worker on it.
 *
 * **`reached: true` with a diagnosis**, which is the shape that makes this
 * whole path exist: the address, the account and the key are all right, and
 * the one thing left is a command to run over there. `diagnose.rs` writes
 * `WorkerMissing` for it — a shell that could not find `firetower-worker`, or
 * an exit status of 127 — and `Cause::reached_the_machine` is what turns that
 * into `reached: true`.
 */
const NO_WORKER: Reached = {
  reached: true,
  diagnosis: {
    at: AT,
    cause: Cause.WorkerMissing,
    summary: "Firetower isn't installed on that machine.",
    remedy: "curl -fsSL https://usefiretower.com/worker.sh | sh -s -- --version 0.95.2",
  } as Diagnosis,
};

/** A machine that answered as a worker already. Nothing to install. */
const ALREADY_THERE: Reached = { reached: true, diagnosis: null };

/** A machine ssh never got into. */
const REFUSED: Reached = {
  reached: false,
  diagnosis: {
    at: AT,
    cause: Cause.AuthRefused,
    summary: "65.108.85.145 refused the key.",
  } as Diagnosis,
};

type Calls = ReturnType<typeof spy>;

function spy(reached: Reached, install: () => Promise<unknown> = () => Promise.resolve({})) {
  const told: (Diagnosis | null)[] = [];
  const trouble: unknown[] = [];
  const forward = vi.fn();
  const probe = vi.fn(async () => reached);
  const create = vi.fn(async () => ({ id: "h_1" }));
  const installWorker = vi.fn(install);
  const invalidateHosts = vi.fn(async () => undefined);
  const onHost = vi.fn();
  return {
    told,
    trouble,
    forward,
    probe,
    create,
    installWorker,
    invalidateHosts,
    onHost,
    run: () =>
      connectComputer({
        host: "65.108.85.145",
        user: "firetower",
        probe,
        create,
        installWorker,
        invalidateHosts,
        onHost,
        onTold: (d) => told.push(d),
        onWorkerTrouble: (e) => trouble.push(e),
        onForward: forward,
      }),
  };
}

/** The last thing `onTold` was given, which is what the step would draw. */
const showing = (c: Calls) => c.told[c.told.length - 1];

describe("a machine ssh cannot get into", () => {
  /**
   * Nothing is written down, and the server's own sentence is what they see.
   * The negative half matters as much: a host added here is a broken row in
   * Compute that somebody has to find and delete.
   */
  it("keeps them on the step with the server's words, and adds no machine", async () => {
    const c = spy(REFUSED);
    await c.run();
    expect(showing(c)).toEqual(REFUSED.diagnosis);
    expect(c.create).not.toHaveBeenCalled();
    expect(c.installWorker).not.toHaveBeenCalled();
    expect(c.forward).not.toHaveBeenCalled();
  });

  /** A probe that threw rather than answered is still a sentence. */
  it("says what went wrong when the request itself failed", async () => {
    const c = spy(REFUSED);
    c.probe.mockRejectedValueOnce(new Error("the control plane is not answering"));
    await c.run();
    expect(showing(c)?.summary).toBe("the control plane is not answering");
    expect(c.forward).not.toHaveBeenCalled();
  });
});

describe("a machine with no worker on it", () => {
  /**
   * **The condition is true for the ordinary case**, which is the one worth
   * pinning: `WorkerMissing` with `reached: true` is what the server answers
   * for a machine nobody has connected before, and if the install never
   * started then nothing in the flow would ever put a worker there.
   *
   * The pair is the test. A build that installs on every probe passes the
   * first half and fails the second.
   */
  it("is added, and has a worker install started on it", async () => {
    const c = spy(NO_WORKER);
    const { installing } = await c.run();
    await installing;
    expect(c.create).toHaveBeenCalledOnce();
    expect(c.onHost).toHaveBeenCalledWith("h_1");
    expect(c.installWorker).toHaveBeenCalledWith({ id: "h_1" });
    expect(c.forward).toHaveBeenCalledOnce();
    expect(c.trouble).toEqual([]);
  });

  it("installs nothing on a machine that already answered as a worker", async () => {
    const c = spy(ALREADY_THERE);
    await c.run();
    expect(c.create).toHaveBeenCalledOnce();
    expect(c.installWorker).not.toHaveBeenCalled();
    expect(c.forward).toHaveBeenCalledOnce();
  });

  /**
   * **The wire's value, not a name that happens to match it.**
   *
   * A filter holding `"claude-code"` where the wire sends `ClaudeCode` cost
   * this repository a shipped step with nothing in it. This is the same
   * question asked of the same kind of value, so it is asked of the real
   * one: `Cause.WorkerMissing` is the generated enum, and a server that
   * renamed the variant moves it.
   */
  it("reads the cause the server actually sends", async () => {
    expect(Cause.WorkerMissing).toBe("WorkerMissing");
    const other = spy({
      reached: true,
      diagnosis: { at: AT, cause: Cause.ProtocolMismatch, summary: "wrong protocol" } as Diagnosis,
    });
    await other.run();
    expect(other.installWorker).not.toHaveBeenCalled();
  });
});

describe("an install that failed", () => {
  /**
   * **The defect this file exists for.**
   *
   * It was `.catch(() => {})`, under a comment saying the readiness report
   * would read it. It could not: `useInstallWorker()` is a plain
   * `useMutation` and `components/HostReadiness` holds an instance of its own
   * that never ran anything. So the install failed, nothing anywhere held the
   * reason, and the flow carried on.
   *
   * Live on 2026-12-27: firetower-v0.95.2 had no worker tarball published,
   * every install died on a 404, and an own-computer customer saw only
   * *There is no worker on firetower@65.108.85.145 yet.*
   */
  it("reaches a person, with the server's own reason", async () => {
    const refused = new Error(
      "installing the worker: firetower-v0.95.2 published no firetower-worker-linux-x86_64.tar.gz.",
    );
    const c = spy(NO_WORKER, () => Promise.reject(refused));
    const { installing } = await c.run();
    await installing;
    expect(c.trouble).toEqual([refused]);
  });

  /** And it does not take the machine back out, or the flow backwards. */
  it("leaves the machine added and the flow where it was going", async () => {
    const c = spy(NO_WORKER, () => Promise.reject(new Error("no")));
    const { installing } = await c.run();
    await installing;
    expect(c.onHost).toHaveBeenCalledWith("h_1");
    expect(c.forward).toHaveBeenCalledOnce();
    expect(showing(c)).toBeNull();
  });

  /**
   * **Started, not awaited — still.**
   *
   * The failure has to reach somebody, and the obvious way to do that is to
   * await the install and report it here. That would reinstate the
   * two-minute wall the hand-off exists to remove, and it would do it
   * silently: every other assertion in this file passes against an awaiting
   * version.
   *
   * So the install is held open and the sequence is required to have gone
   * forward before it settles.
   */
  it("goes forward while the install is still running", async () => {
    let finish: () => void = () => {};
    const held = new Promise<void>((resolve) => {
      finish = resolve;
    });
    const c = spy(NO_WORKER, () => held);

    const { installing } = await c.run();
    expect(c.forward).toHaveBeenCalledOnce();
    expect(c.trouble).toEqual([]);

    finish();
    await installing;
  });
});
