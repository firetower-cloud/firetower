import { describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { Readout, isReady } from "./HostReadiness";
import { getHostReadinessQueryKey } from "~/api/generated/hosts/hosts";
import type { Diagnosis, Host, Readiness } from "~/api/generated/model";

/**
 * A machine reached over ssh, online unless said otherwise.
 *
 * **`diagnosis` is what the last attempt found, and its absence means there
 * has not been one.** It is a parameter rather than a constant because that
 * absence is a state of its own: a machine nothing has dialled yet has no
 * diagnosis, has failed nothing, and must not be described as though it had.
 * The fixture used to leave it out everywhere, including in the block named
 * for ssh having failed — which left that block asserting against a host that
 * had never tried anything.
 */
const server = (online: boolean | string = true, diagnosis?: Diagnosis): Host => ({
  id: "h1",
  name: "video-vm",
  compute: { type: "Server", host: "192.0.2.10", user: "editor", key: { type: "Managed" } },
  state: online ? "Online" : "Unreachable",
  path: "d/shared/localhost",
  drained: false,
  reconnecting: false,
  docker: { status: "Unknown" },
  diagnosis,
});

/** What a failed attempt leaves behind. */
const refused: Diagnosis = {
  cause: "AuthRefused",
  summary: "192.0.2.10 refused the key.",
  at: "2026-12-29T10:00:00Z",
};

function draw(host: Host, report: Readiness) {
  const cache = new QueryClient({
    defaultOptions: { queries: { retry: false, refetchOnMount: false } },
  });
  cache.setQueryData(getHostReadinessQueryKey(host.id, { agent: "ClaudeCode" }), report);
  return renderToStaticMarkup(
    <QueryClientProvider client={cache}>
      <Readout host={host} agent="ClaudeCode" agentLabel="Claude Code" />
    </QueryClientProvider>,
  );
}

const pass = (name: string, detail = "ok") => ({
  name,
  detail,
  available: true,
  required: true,
});
const fail = (name: string, detail = "not installed", remedy?: string) => ({
  name,
  detail,
  available: false,
  required: true,
  remedy,
});

describe("when everything is ready", () => {
  const report: Readiness = {
    user: "root",
    checks: [pass("Firetower worker", "0.31.0"), pass("Git", "2.47.1"), pass("tmux", "3.5a")],
  };

  it("is one sentence, not a list of things that are fine", () => {
    const out = draw(server(), report);
    expect(out).toContain("Ready — runs as root");
    // The old card put every passing check on screen, on a form people fill in
    // twenty times a day.
    expect(out).not.toContain("2.47.1");
    expect(out).not.toContain("3.5a");
  });

  it("still says how many were checked, and offers them", () => {
    expect(draw(server(), report)).toContain("3 checks");
  });

  /**
   * The address without the account, because the sentence has already named
   * the account: with the user in it this read "runs as editor on
   * editor@192.0.2.10".
   */
  it("names the machine it runs on, and the account only once", () => {
    const out = draw(server(), { ...report, user: "editor" });
    expect(out).toContain("runs as editor on 192.0.2.10");
    expect(out).not.toContain("on editor@192.0.2.10");
  });
});

describe("when there is no worker on the machine yet", () => {
  const sshIn = { name: "SSH", detail: "connected as editor", available: true, required: true };
  const report: Readiness = {
    user: "editor",
    checks: [
      sshIn,
      fail(
        "Worker",
        "Firetower isn't installed on that machine.",
        "curl -fsSL https://usefiretower.com/worker.sh | sh",
      ),
    ],
  };

  it("says that, rather than counting requirements it could not measure", () => {
    const out = draw(server(false), report);
    expect(out).toContain("There is no worker on editor@192.0.2.10 yet");
  });

  it("says ssh got in, told apart from the worker not being there", () => {
    const out = draw(server(false), report);
    expect(out).toContain("SSH · connected as editor");
  });

  it("offers to put one there, because it can", () => {
    const out = draw(server(false), report);
    expect(out).toContain("Install the worker");
    expect(out).toContain("~/.firetower/worker/bin");
    // What was here before: a Rust toolchain on a machine whose whole purpose
    // is to not have things installed on it.
    expect(out).not.toContain("cargo build");
  });

  it("folds the by-hand line away underneath", () => {
    const out = draw(server(false), report);
    expect(out).toContain("Or do it on the machine yourself");
    expect(out).toContain("worker.sh | sh");
  });
});

describe("when ssh itself did not get in", () => {
  const report: Readiness = {
    checks: [
      fail("SSH", "192.0.2.10 refused the key.", "Give the machine Firetower's public key, then check again."),
      { name: "Worker", detail: "not checked", available: false, required: false },
    ],
  };

  it("blames the connection, not the worker", () => {
    const out = draw(server(false, refused), report);
    expect(out).toContain("Firetower can&#x27;t get into editor@192.0.2.10");
    expect(out).toContain("refused the key");
    expect(out).not.toContain("Install the worker");
  });

  it("says the worker was not checked rather than missing", () => {
    const out = draw(server(false, refused), report);
    expect(out).toContain("not checked");
    expect(out).not.toContain("There is no worker");
  });
});

/**
 * **Nothing has tried, which is not the same screen as having failed.**
 *
 * The server answers both rows `not checked` for a host with no diagnosis —
 * see `api::hosts::not_connected`. This panel still read the required `SSH`
 * row as a failure and said *Firetower can't get into …*, which is a claim
 * about an attempt that never happened. The sentence and the remedy under it
 * were acted on by a customer across three machines whose keys were fine.
 *
 * The question the panel asks is of the **host**, not of the shape of the
 * report: `diagnosis` is present exactly when something tried. The two
 * reports are otherwise the same shape, which is the point — nothing in the
 * checks alone can tell these two states apart.
 */
describe("when nothing has tried the machine yet", () => {
  const report: Readiness = {
    checks: [
      { name: "SSH", detail: "not checked", available: false, required: true },
      { name: "Worker", detail: "not checked", available: false, required: false },
    ],
  };

  it("says it has not reached the machine, not that it cannot", () => {
    const out = draw(server(false), report);
    expect(out).toContain("Firetower hasn&#x27;t reached editor@192.0.2.10 yet");
    expect(out).not.toContain("can&#x27;t get into");
  });

  /**
   * **And the same panel still blames the connection when there is a
   * diagnosis**, which is what makes the line above a distinction rather
   * than a replacement.
   */
  it("still says it cannot get in when something actually tried", () => {
    const out = draw(server(false, refused), report);
    expect(out).toContain("Firetower can&#x27;t get into editor@192.0.2.10");
    expect(out).not.toContain("hasn&#x27;t reached");
  });

  it("recommends nothing, having established nothing", () => {
    const out = draw(server(false), report);
    expect(out).not.toContain("public key");
    expect(out).not.toContain("Install the worker");
    expect(out).not.toContain("Not connected yet");
  });

  /** Still not ready. The honest sentence must not become a green one. */
  it("is not ready", () => {
    expect(isReady(report)).toBe(false);
  });

  /**
   * **And the panel must not draw a failure it has just denied in words.**
   *
   * The sentence was fixed first and the presentation was not: *Firetower
   * hasn't reached this machine yet* under a red ✕, inside `role="alert"`,
   * over a brick band headed **Missing**. That is the ticket's own defect
   * moved from the copy into the paint, where it is read first and read by
   * more people — a glyph and a colour are taken in at a glance, and the
   * sentence explaining that this is not a failure is the part somebody
   * skips.
   *
   * `Verdict` already owns `tone="checking"`, which is the state this is.
   */
  it("draws the unanswered mark, not the failure one", () => {
    const out = draw(server(false), report);
    expect(out).toContain("◔");
    expect(out).not.toContain("✕");
  });

  it("announces a state rather than an alert", () => {
    const out = draw(server(false), report);
    expect(out).toContain('role="status"');
    expect(out).not.toContain('role="alert"');
  });

  /**
   * The band under it, which is the other half of the claim: brick is the
   * colour this product fails in, and **Missing** is a verdict on rows that
   * were never measured.
   */
  it("lists the checks without calling them missing", () => {
    const out = draw(server(false), report);
    expect(out).toContain("What Firetower checks");
    expect(out).not.toContain(">Missing<");
    expect(out).not.toContain("bg-brick-tint");
    expect(out).not.toContain("border-brick-deep");
  });

  /**
   * **The control, and it is what makes all three above a distinction.**
   *
   * The same panel, the same report, one diagnosis different: something
   * tried and ssh refused it. That *is* a failure, it is measured, and it
   * keeps every piece of the presentation the three cases above took away.
   * Without this, a panel that had simply stopped drawing failures at all
   * would pass them.
   */
  it("still draws the failure when something actually tried", () => {
    const out = draw(server(false, refused), report);
    expect(out).toContain("✕");
    expect(out).toContain('role="alert"');
    expect(out).toContain(">Missing<");
    expect(out).toContain("bg-brick-tint");
    expect(out).not.toContain("What Firetower checks");
  });
});

describe("when the worker is there and something else is not", () => {
  const report: Readiness = {
    user: "editor",
    checks: [
      pass("Firetower worker", "0.31.0"),
      pass("Git", "2.43.0"),
      fail("tmux", "Missing", "sudo apt install tmux"),
      fail("Claude Code", "no executable"),
      pass("Shell", "/bin/sh"),
    ],
  };

  it("itemises what is missing and collapses what is not", () => {
    const out = draw(server(), report);
    expect(out).toContain("2 things are missing on editor@192.0.2.10");
    expect(out).toContain("tmux");
    expect(out).toContain("Claude Code");
    expect(out).toContain("Firetower worker, Git, Shell — all fine.");
  });

  it("offers the agent as a button, since Firetower can fetch that itself", () => {
    expect(draw(server(), report)).toContain(">Install<");
  });

  it("gives the package manager as something to copy, since that one is yours", () => {
    const out = draw(server(), report);
    expect(out).toContain("sudo apt install tmux");
    expect(out).toContain("Firetower does not run sudo for you");
    // Once. It was in the row's own detail as well, so the same command was
    // printed twice on the same line.
    expect(out.split("sudo apt install tmux")).toHaveLength(2);
  });
});

describe("what counts as ready", () => {
  it("ignores an optional thing that is missing", () => {
    expect(isReady({ checks: [pass("Git"), { ...fail("npm"), required: false }] })).toBe(true);
  });

  it("is not ready on no checks at all, which is what an empty answer is", () => {
    expect(isReady({ checks: [] })).toBe(false);
    expect(isReady(undefined)).toBe(false);
  });
});
