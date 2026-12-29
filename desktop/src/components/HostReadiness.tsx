"use client";

import { useState } from "react";
import type { Agent, Host, Readiness, Requirement } from "~/api/generated/model";
import {
  useHostReadiness,
  useConnectHost,
  useInstallWorker,
} from "~/api/generated/hosts/hosts";
import { useInstallAgent } from "~/api/generated/agents/agents";
import { useQueryClient } from "@tanstack/react-query";
import { Copyable } from "~/components/ui";
import { connectionLabel, waitForOnline } from "~/api/environments";

export function isReady(report?: Readiness): boolean {
  return (
    !!report &&
    report.checks.length > 0 &&
    report.checks.every((check) => !check.required || check.available)
  );
}

/**
 * The two checks that stand in for all the others when there is no worker yet.
 *
 * Readiness is measured *by* the worker, so a machine without one cannot report
 * which tools it has — the server answers with these two rows instead: whether
 * ssh got in, and whether there is a worker to run. They are different
 * questions with different fixes — the key, or the installer — and the second
 * is the one Firetower can fix from here, which is why it is named rather than
 * matched on a substring.
 */
const SSH = "SSH";
const CONNECTION = "Worker";

/** A machine Firetower can put a worker on: one it reaches over ssh. */
function takesAWorker(host: Host): boolean {
  return host.compute.type === "Server";
}

/**
 * Whether anything has actually dialled this machine.
 *
 * **Asked of the host, because the checks cannot answer it.** A machine
 * nothing has tried and a machine ssh failed on produce the same shape of
 * report — `SSH` required and unavailable, `Worker` not checked — and the
 * only thing that tells them apart is whether there is a diagnosis to read.
 * `diagnosis` is written by an attempt and by nothing else, so its absence
 * is *nobody has looked*, which is a different sentence from *it refused
 * us* and must not borrow that one's remedy. See `api::hosts::not_connected`,
 * which stopped offering the public key on this side of the line.
 */
function anythingTried(host: Host): boolean {
  return !!host.diagnosis;
}

/**
 * What the environment says about itself.
 *
 * ## Why ready is one line
 *
 * This used to be a card of eight rows, every one of them saying `Ready`, open
 * on a form people fill in twenty times a day. On a machine that is set up all
 * eight are ready, so the card spent a third of the dialog proving something
 * nobody doubted, and the one case where the answer is genuinely unknown
 * looked exactly the same as the case where it isn't.
 *
 * So: **problems are shown, readiness is not.** Ready collapses to a sentence
 * with the count beside it; the list is still there, behind the count, for
 * whoever wants to see what was actually checked. Everything that is missing is
 * itemised in full, with what can be done about it.
 *
 */
export function Readout({
  host,
  agent,
  agentLabel,
}: {
  host: Host;
  agent?: Agent;
  /** What the agent's own check is called, so it can be matched to a button. */
  agentLabel?: string;
}) {
  const cache = useQueryClient();
  const [showing, setShowing] = useState(false);

  const report = useHostReadiness(
    host.id,
    { agent },
    {
      query: {
        retry: false,
        staleTime: 5000,
        refetchInterval: (query) => (isReady(query.state.data) ? false : 5000),
      },
    },
  );
  const connect = useConnectHost();
  const installWorker = useInstallWorker();
  const installAgent = useInstallAgent();
  const [settling, setSettling] = useState(false);
  const working = connect.isPending || installWorker.isPending || installAgent.isPending || settling;

  const refresh = async () => {
    await report.refetch();
    await cache.invalidateQueries({ queryKey: ["/api/v1/hosts"] });
    await cache.invalidateQueries({ queryKey: ["/api/v1/agents"] });
  };
  const checkAgain = async () => {
    if (host.state !== "Online") await connect.mutateAsync({ id: host.id });
    await refresh();
  };

  const checks = report.data?.checks ?? [];
  const missing = checks.filter((c) => c.required && !c.available);
  const passed = checks.filter((c) => c.available);
  // Asked of nothing yet: the worker row while ssh has not got in.
  const skipped = checks.filter((c) => !c.required && !c.available);
  const sshOk = checks.some((c) => c.name === SSH && c.available);
  const noWorker = missing.some((c) => c.name === CONNECTION) && sshOk && takesAWorker(host);
  const packageToRun = missing.some(
    (c) =>
      c.name !== CONNECTION &&
      c.name !== SSH &&
      /^(sudo |brew |apt|dnf|yum|pacman|apk|zypper)/.test(c.remedy ?? ""),
  );
  const ready = isReady(report.data);
  const problem = (installWorker.error ?? installAgent.error ?? connect.error)?.message;
  /**
   * **Nothing has been measured, so nothing may be drawn as a failure.**
   *
   * The sentence was fixed and the paint was not: *Firetower hasn't reached
   * this machine yet* was being said under a red ✕, inside `role="alert"`,
   * over a brick band headed **Missing** with a red row under it. The design
   * went on asserting the failure the words had just withdrawn, which is the
   * same defect the ticket is about — moved out of the copy and into the
   * presentation, where it is louder and read first.
   *
   * So it is one decision rather than two. `tone="checking"` already exists
   * on `Verdict` for the state above, which is the honest shape for this
   * one: a question not yet answered. The rows stay — they say which
   * questions went unasked — in the voice the `skipped` rows have always
   * used for exactly that.
   *
   * Read off the same two terms as the sentence below it, so the two cannot
   * come apart again. A machine that answered and is short of `tmux` is not
   * this state: `missing` there holds no `SSH` row, and the third branch's
   * count is a measurement.
   */
  const sshMissing = missing.some((c) => c.name === SSH);
  const untried = !noWorker && sshMissing && !anythingTried(host);

  // Said as one sentence rather than a table of two: where it runs, and who it
  // runs as. Both are things people get wrong about a host they set up weeks
  // ago, and neither is worth a row of its own.
  //
  // The address without the account, because the sentence has already named
  // the account: `connectionLabel` carries the user, so this read "runs as
  // editor on editor@10.0.4.7". It was hidden while a machine could be the
  // control plane's own container, which printed "on this machine" with no
  // user in it at all.
  const where = `on ${host.compute.type === "Server" ? host.compute.host : host.name}`;

  if (report.isFetching && !report.data) {
    return (
      <Verdict tone="checking">
        <span role="status">
          Checking {connectionLabel(host)} for what {agentLabel ?? "an agent"} needs…
        </span>
      </Verdict>
    );
  }

  if (report.error) {
    return (
      <Verdict tone="bad">
        <span role="alert">Couldn&apos;t check {connectionLabel(host)}: {report.error.message}</span>
      </Verdict>
    );
  }

  if (ready) {
    return (
      <>
        <Verdict
          tone="good"
          aside={
            <button
              type="button"
              onClick={() => setShowing(!showing)}
              className="shrink-0 text-meta text-slate hover:text-bone"
            >
              {checks.length} checks {showing ? "▾" : "▸"}
            </button>
          }
        >
          Ready — runs as {report.data?.user ?? "the connection account"} {where}.
        </Verdict>
        {showing && (
          <div className="border-t border-line px-3 py-2.5">
            <Checks checks={checks} />
            <Again onClick={checkAgain} busy={working || report.isFetching} />
          </div>
        )}
      </>
    );
  }

  /**
   * A report with nothing in it.
   *
   * `isReady` requires at least one check, so a server that answers with an
   * empty list — an older one, or a host with nothing to measure — fell
   * through to the branch below and drew a **brick band reading "0 things are
   * missing"**. Nothing is missing. Saying so quietly is the whole of what
   * this screen can honestly say.
   */
  if (checks.length === 0) {
    return (
      <Verdict tone="good">
        <span role="status">Ready — nothing to do before you start.</span>
      </Verdict>
    );
  }

  return (
    <>
      <Verdict tone={untried ? "checking" : "bad"}>
        {/* **`status`, not `alert`.** An alert is for something that has gone
            wrong and interrupts a screen reader to say so. Nothing has gone
            wrong here — nothing has happened at all — and announcing it as a
            failure is the same claim the ✕ was making, made to somebody who
            cannot see the ✕. */}
        <span role={untried ? "status" : "alert"}>
          {noWorker
            ? `There is no worker on ${connectionLabel(host)} yet.`
            : sshMissing
              ? /* **Two sentences, because they are two states.** *Can't get
                   into* is a claim about an attempt, and it was being made
                   about machines nothing had attempted — over a remedy
                   naming the ssh key as the thing to fix. A customer worked
                   through three machines on it whose keys were fine. Where
                   nothing has tried, the honest content is only that
                   Firetower has not got there yet; the rows below say which
                   questions went unasked, and nothing here invents a cause
                   for them. */
                untried
                ? `Firetower hasn't reached ${connectionLabel(host)} yet.`
                : `Firetower can't get into ${connectionLabel(host)}.`
              : `${count(missing.length)} missing on ${connectionLabel(host)}.`}
        </span>
      </Verdict>
      <div
        className={`border-t px-3 py-2.5 ${
          untried ? "border-line" : "border-brick-deep bg-brick-tint"
        }`}
      >
        {/* **The heading names the rows rather than restating them.** Every
            row in this state already reads *not checked*, so a heading
            saying so again is the same fact three times down one column.
            What it has to say is what the list *is*. */}
        <p className={`legend mb-1.5 ${untried ? "text-mute" : "text-brick"}`}>
          {untried ? "What Firetower checks" : "Missing"}
        </p>
        <ul className="space-y-1.5">
          {missing.map((check) => (
            <li key={check.name} className="flex items-start gap-2.5 text-meta">
              {/* The `skipped` rows' glyph, because in this state that is
                  what every row is: a question nothing has asked. */}
              <span aria-hidden className={`font-mono ${untried ? "text-mute" : "text-brick"}`}>
                {untried ? "–" : "✕"}
              </span>
              <span className="min-w-0 flex-1">
                <span className="text-bone">{check.name}</span>
                <span className="ml-2 text-mute">{detail(check)}</span>
              </span>
              {check.name === CONNECTION && sshOk && takesAWorker(host) && (
                <Do
                  busy={installWorker.isPending || settling}
                  label={settling ? "Reconnecting…" : "Install the worker"}
                  onClick={async () => {
                    await installWorker.mutateAsync({ id: host.id });
                    // The binary is there; the machine answers a few seconds
                    // later. Wait for that, so this turns green on its own.
                    setSettling(true);
                    await waitForOnline(host.id);
                    setSettling(false);
                    await refresh();
                  }}
                />
              )}
              {agent && check.name === agentLabel && (
                <Do
                  busy={installAgent.isPending}
                  label="Install"
                  onClick={async () => {
                    await installAgent.mutateAsync({
                      kind: agent,
                      data: { hostId: host.id },
                    });
                    await refresh();
                  }}
                />
              )}
            </li>
          ))}
        </ul>

        {/* What was not asked, because what comes before it failed. */}
        {skipped.map((check) => (
          <p key={check.name} className="mt-1.5 flex items-start gap-2.5 text-meta text-mute">
            <span aria-hidden className="font-mono">–</span>
            <span>
              {check.name} <span className="ml-2">{check.detail}</span>
            </span>
          </p>
        ))}

        {/* What passed, in one line. They are here so it is clear the check ran
            and what it covered — not so anybody reads them. */}
        {passed.length > 0 && (
          <p className="mt-2.5 border-t border-white/5 pt-2 text-meta text-mute">
            <span aria-hidden className="mr-1.5 font-mono text-sage">
              ✓
            </span>
            {passed.map((c) => `${c.name}${c.name === SSH ? ` · ${c.detail}` : ""}`).join(", ")} —
            all fine.
          </p>
        )}

        {noWorker && (
          <>
            <p className="mt-2.5 text-meta leading-[1.5] text-mute">
              Firetower puts the worker built for that machine into{" "}
              <code className="font-mono">~/.firetower/worker/bin</code> over the connection above.
              No sudo, and nothing outside that account&apos;s home.
            </p>
            {/* The by-hand route: the same installer, run from the machine. It
                asks before installing anything the machine is missing. */}
            {missing.find((c) => c.name === CONNECTION)?.remedy && (
              <details className="mt-2 text-meta text-mute">
                <summary className="cursor-pointer hover:text-bone">
                  Or do it on the machine yourself
                </summary>
                <code className="mt-1.5 block break-all rounded-sm bg-black/25 px-3 py-2 font-mono text-meta text-bone">
                  {missing.find((c) => c.name === CONNECTION)?.remedy}
                </code>
              </details>
            )}
          </>
        )}

        {/* One remedy per thing that is genuinely the machine's, and never for
            something there is a button for above. */}
        {missing
          .filter((c) => command(c) && !actionable(c, host, agent, agentLabel))
          .map((check) => (
            <Remedy key={check.name} check={check} />
          ))}

        {packageToRun && (
          <p className="mt-2.5 text-meta leading-[1.5] text-mute">
            Run that on the machine, then check again. Firetower does not run sudo for you.
          </p>
        )}

        {problem && (
          <p role="alert" className="mt-2.5 text-meta text-brick">
            {problem}
          </p>
        )}
        <Again onClick={checkAgain} busy={working || report.isFetching} />
      </div>
    </>
  );
}

/** Whether a button above already answers this one, or it is a sentence. */
function actionable(check: Requirement, host: Host, agent?: Agent, agentLabel?: string) {
  if (check.name === CONNECTION) return takesAWorker(host);
  if (check.name === SSH) return true;
  return !!agent && check.name === agentLabel;
}

/**
 * A remedy that is a command, and worth copying. One that is a sentence is not.
 */
function command(check: Requirement): string | undefined {
  const remedy = (check.remedy ?? "").trim();
  return /^(sudo |apt |brew |dnf |yum |curl |docker |firetower)/.test(remedy) ? remedy : undefined;
}

/**
 * What is wrong with this one, said once.
 *
 * The remedy is part of the sentence only when it *is* a sentence — when it is
 * a command it is shown below, to be copied, and repeating it here printed the
 * same `sudo apt install tmux` twice on the same row.
 */
function detail(check: Requirement) {
  return [check.detail, command(check) ? undefined : check.remedy]
    .filter(Boolean)
    .join(" ")
    .trim();
}

function count(n: number) {
  return n === 1 ? "One thing is" : `${n} things are`;
}

function Remedy({ check }: { check: Requirement }) {
  const fix = command(check);
  if (!fix) return null;
  return (
    <Copyable text={fix} label={`Copy the fix for ${check.name}`} className="mt-2.5">
      <pre className="overflow-x-auto rounded-sm bg-black/25 px-3 py-2 font-mono text-meta text-bone">
        {fix}
      </pre>
    </Copyable>
  );
}

function Do({ label, onClick, busy }: { label: string; onClick: () => void; busy: boolean }) {
  return (
    <button
      type="button"
      disabled={busy}
      onClick={onClick}
      className="shrink-0 rounded-sm border border-line bg-raise px-2.5 py-1 text-micro text-bone transition-colors hover:border-dim disabled:opacity-50"
    >
      {busy ? "Working…" : label}
    </button>
  );
}

function Again({ onClick, busy }: { onClick: () => void; busy: boolean }) {
  return (
    <button
      type="button"
      disabled={busy}
      onClick={onClick}
      className="mt-2.5 text-meta text-slate hover:text-bone disabled:opacity-50"
    >
      {busy ? "Checking…" : "Check again"}
    </button>
  );
}

function Checks({ checks }: { checks: Requirement[] }) {
  return (
    <ul className="space-y-1 text-meta">
      {checks.map((check) => (
        <li key={check.name} className="flex items-baseline gap-2.5">
          <span aria-hidden className={`font-mono ${check.available ? "text-sage" : "text-mute"}`}>
            {check.available ? "✓" : "✕"}
          </span>
          <span className="w-40 shrink-0 truncate text-dim">{check.name}</span>
          <span className="min-w-0 flex-1 truncate text-mute">{check.detail}</span>
        </li>
      ))}
    </ul>
  );
}

function Verdict({
  tone,
  children,
  aside,
}: {
  tone: "good" | "bad" | "checking";
  children: React.ReactNode;
  aside?: React.ReactNode;
}) {
  const mark = tone === "good" ? "✓" : tone === "bad" ? "✕" : "◔";
  return (
    <p
      className={`flex items-center gap-2.5 px-3 py-2.5 text-meta leading-[1.5] ${
        tone === "bad" ? "bg-brick-tint text-brick" : "text-dim"
      }`}
    >
      <span
        aria-hidden
        className={`font-mono ${
          tone === "good" ? "text-sage" : tone === "bad" ? "text-brick" : "text-slate"
        }`}
      >
        {mark}
      </span>
      <span className="min-w-0 flex-1">{children}</span>
      {aside}
    </p>
  );
}

/**
 * The same readout, in a box of its own.
 *
 * For the screens that are about one environment rather than about starting
 * something in it — Compute, and setting one up from there.
 */
export function HostReadiness({ host, agent }: { host: Host; agent?: Agent }) {
  return (
    <section
      aria-label="Environment readiness"
      className="overflow-hidden rounded-md border border-line"
    >
      <p className="border-b border-line px-3 py-2 text-meta text-dim">
        Connection: {connectionLabel(host)}
      </p>
      <Readout host={host} agent={agent} />
    </section>
  );
}
