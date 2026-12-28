/**
 * *Sign in to your agent* — one decision, and the step where the waiting
 * stops being theatre.
 *
 * Two agents. **Kimi is dropped**: the prototype draws a third option and it
 * does not ship, by decision.
 *
 * ## Which half draws is the server's answer, not a name comparison
 *
 * `agent.signsInWithACode` is what decides. Claude Code prints a token on
 * your own machine from `claude setup-token` and you paste it; Codex shows a
 * device code you approve in a browser and the credential comes back to the
 * server from there. A client that switched on `kind === "claude-code"`
 * would be a second answer to a question `/agents` already answers, and
 * would be wrong the first time an agent changed how it signs people in.
 *
 * ## The waiting is real
 *
 * The prototype arms a six-second timer. A device code genuinely needs a
 * machine — the agent has to be installed on one before a code can be asked
 * for — so the waiting state reads the host's readiness instead. *Your
 * sign-in code appears here as soon as the machine is ready* is then true
 * rather than a sentence over a countdown, and on the own-machine path it
 * is where `computer`'s hand-off lands.
 *
 * ## Waiting for a machine, and having no machine, are two states
 *
 * `computer` can be skipped now, so this step has to be able to meet
 * somebody with no machine at all. [`machineReady`] alone cannot tell them
 * apart: it is false for a worker that is still installing *and* false for
 * a machine that does not exist, and the walking animation over *as soon as
 * the machine is ready* reads as the first in both. The second is a code
 * that is never coming.
 *
 * So the step takes [`machine`] as well — whether there is one — and says
 * which it is. The token half is untouched and still works with no machine:
 * `claude setup-token` runs on the person's own computer and the credential
 * is the thing they paste.
 *
 * ## *Do this later* is a real answer
 *
 * It goes forward with no agent connected, and `ready` has a line for
 * exactly that state: *Sign in to an agent whenever you like and it can
 * start working.* The held job is dropped, because there is nothing to
 * start it with.
 */
import { Check, Copy as CopyIcon, Loader2 } from "lucide-react";
import { useState } from "react";
import type { AgentView } from "~/api/generated/model";
import { AgentMark } from "~/components/AgentMark";
import { Segmented } from "~/components/ui/Segmented";
import {
  AGENT_GROUP,
  AGENT_HEADING,
  AGENT_NEEDS_A_MACHINE,
  AGENT_SUB,
  CODE_WHEN_READY,
  CONNECT,
  COPIED,
  COPY,
  COPY_AND_OPEN,
  DO_THIS_LATER,
  PASTE_WHAT_IT_GIVES_YOU,
  RUN_THIS_IN_A_TERMINAL,
  TOKEN_FIELD,
  YOUR_CODE,
} from "~/ui/onboarding/onboarding-copy";

export function Agent({
  agents,
  chosen,
  onChoose,
  token,
  onToken,
  code,
  machine,
  machineReady,
  busy,
  trouble,
  onConnect,
  onLater,
}: {
  /** The agents this deployment offers, already reduced to the two that ship. */
  agents: AgentView[];
  /** The chosen agent's kind, or empty before one is. */
  chosen: string;
  onChoose: (kind: string) => void;
  token: string;
  onToken: (v: string) => void;
  /** The device code, once one has been asked for and answered. */
  code: { userCode: string; verificationUri: string } | null;
  /**
   * Whether there is a machine at all.
   *
   * Separate from [`machineReady`] because *not yet* and *not at all* are
   * different sentences and only one of them is worth waiting through.
   */
  machine: boolean;
  /** Whether the machine the code needs has answered yet. */
  machineReady: boolean;
  busy: boolean;
  /** Whatever the server said went wrong. Its words. */
  trouble: string | null;
  onConnect: () => void;
  onLater: () => void;
}) {
  const [copied, setCopied] = useState("");
  const copy = (what: string, text: string) => {
    void navigator.clipboard?.writeText(text);
    setCopied(what);
    setTimeout(() => setCopied(""), 1400);
  };

  const agent = agents.find((a) => a.kind === chosen);
  const byCode = !!agent?.signsInWithACode;
  /* Waiting on a machine, which is the one thing on this flow that is
     genuinely waiting on something somewhere else. **A machine that exists**
     — `!machineReady` was standing in for this, and with `computer`
     skippable it stopped agreeing: no machine is also not ready, and the
     walker then promised a code against nothing. */
  const codeWait = byCode && machine && !machineReady;
  /* And the other half of what `machineReady` used to answer on its own. */
  const noMachine = byCode && !machine;
  /* **The control is absent until it can do something**, which the
     prototype draws and the tests assert both halves of. */
  const canConnect = !!agent && (byCode ? !!code : token.trim().length > 0);

  return (
    <>
      <div>
        <h1>{AGENT_HEADING}</h1>
        <p>{AGENT_SUB}</p>
      </div>

      {/* **`Segmented`, not a fourth hand-rolled `.seg`.** The control
          already exists, and `components/ui/reuse.test.ts` pins it there
          because three screens drew their own and one drifted far enough
          that somebody reported it. `testId` names the group and each
          option as `ob-agent-{kind}`.

          **The mark beside the name, and neither component was widened to
          do it.** The step drew two bare words and was reported for it. The
          option's label slot is already a `ReactNode` — `Segmented` took
          one so the preview's width picker could put icons in it — and
          `AgentMark` is the product's own glyph for a kind, drawn on nine
          other screens. So this is the fourth *use* of two existing
          components rather than the fourth *drawing* of either, which is
          the distinction `reuse.test.ts` exists to keep.

          Not `Segmented`'s `data-icons` mode: that one replaces the words
          with the glyph and shrinks the segments to 24px discs, which is
          right for a three-way appearance switch in a menu and wrong for
          the one decision on a full-page step. The marks are *added to* the
          names here. `.seg button` is already `inline-flex` with a 6px gap,
          so it needs no style of its own.

          `AgentMark` is `aria-hidden`, so the accessible name of each
          segment is still its label. */}
      <Segmented
        options={agents.map(
          (a) =>
            [
              a.kind,
              <>
                <AgentMark agent={a.kind} size={16} />
                {a.label}
              </>,
              a.label,
            ] as const,
        )}
        value={chosen}
        onChange={onChoose}
        label={AGENT_GROUP}
        testId="ob-agent"
        className="ob-pick-agent"
      />

      {agent && !byCode && agent.tokenCommand && (
        <ol className="ob-steps">
          <li>
            <span>{RUN_THIS_IN_A_TERMINAL}</span>
            <span className="cmd">
              <code>{agent.tokenCommand}</code>
              <button
                onClick={() => copy("cmd", agent.tokenCommand!)}
                data-testid="ob-copy-command"
              >
                {copied === "cmd" ? COPIED : COPY}
              </button>
            </span>
          </li>
          <li>
            <label htmlFor="ob-token">{PASTE_WHAT_IT_GIVES_YOU}</label>
            <input
              id="ob-token"
              type="password"
              value={token}
              onChange={(e) => onToken(e.target.value)}
              placeholder={TOKEN_FIELD}
              data-testid="ob-token"
              className="fld"
            />
          </li>
        </ol>
      )}

      {codeWait && (
        <div className="ob-wait" data-testid="ob-code-wait">
          <span className="wk" aria-hidden>
            <i />
            <i />
            <i />
          </span>
          <span>{CODE_WHEN_READY}</span>
        </div>
      )}

      {/* **The same box and no walker**, which is the whole difference: the
          panel is where this step says there is no code on screen, and the
          three marks mean something is in progress. Nothing is. Not
          `.ob-told` either — that carries a brick rule for a refusal, and
          this is a consequence of an answer they gave, not a failure. */}
      {noMachine && (
        <div className="ob-wait" data-testid="ob-no-machine">
          <span>{AGENT_NEEDS_A_MACHINE}</span>
        </div>
      )}

      {byCode && !codeWait && code && (
        <div className="ob-code" data-testid="ob-device-code">
          <s>{YOUR_CODE}</s>
          <b>{code.userCode}</b>
          <button
            onClick={() => {
              copy("code", code.userCode);
              window.open(code.verificationUri, "_blank", "noopener");
            }}
            data-testid="ob-copy-code"
            className="ob-chip"
          >
            {copied === "code" ? (
              <Check size={14} strokeWidth={2} aria-hidden />
            ) : (
              <CopyIcon size={14} strokeWidth={1.75} aria-hidden />
            )}
            {COPY_AND_OPEN}
          </button>
        </div>
      )}

      {trouble && (
        <div className="ob-told" data-testid="ob-agent-trouble">
          <b>{trouble}</b>
        </div>
      )}

      <div className="ob-ends">
        {canConnect && (
          <button disabled={busy} onClick={onConnect} data-testid="ob-connect" className="go">
            {busy ? <Loader2 className="h-4 w-4 animate-spin" strokeWidth={2} /> : CONNECT}
          </button>
        )}
        <button onClick={onLater} data-testid="ob-later" className="alt">
          {DO_THIS_LATER}
        </button>
      </div>
    </>
  );
}
