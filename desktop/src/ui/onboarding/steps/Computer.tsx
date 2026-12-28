/**
 * *Connect your machine* — the eighth step, and the one place the drawing
 * and the product are furthest apart.
 *
 * The prototype is an address and a *Connect* button. Behind that button the
 * product has a public key the person must install on their machine, an ssh
 * probe that does not answer for the first forty seconds on a cold host, a
 * worker to install and a readiness report with three parts to it.
 *
 * ## It hands off rather than blocking, which was the decision to take
 *
 * The alternative is a two-minute wall in the middle of a signup, on a
 * screen with nothing on it but a spinner. So this step does the part that
 * needs the person — the address, and the key to install — and then goes
 * straight on. `agent` is the next step and already has a *waiting for the
 * machine* state reading `useHostReadiness`, so the wait happens somewhere
 * it is not the only thing on the screen.
 *
 * **What they actually see while it runs**: the button says *Reaching it…*
 * while the probe is out, then *Adding…* while the host is saved, and then
 * the step is gone. Neither lasts longer than one request. The worker
 * install is started and not waited for.
 *
 * ## The key is drawn, and that is not optional
 *
 * Leaving it out would make this a button that refuses every time — the
 * probe cannot get in until the key is on the machine. The four strings it
 * needs are `config/Machines.tsx`'s own, reused rather than rewritten.
 *
 * ## Refusals are the server's words
 *
 * `probe_host` answers a `Diagnosis` with a summary, a detail and a remedy,
 * all written on the server. This renders them and invents nothing: a
 * client with its own sentence for *could not reach it* is a second answer
 * to a question the server has already answered.
 *
 * ## *Do this later* — the step no longer blocks the flow
 *
 * It demanded an address **and** an ssh connection that got in before
 * anybody could go on, which is a prerequisite somebody may not be able to
 * meet while signing up: the machine is at the office, the key is not
 * installed yet, the box is asleep. The owner's decision is that they
 * continue and configure it in the product afterwards.
 *
 * It is `agent`'s control, not a new one — the same `DO_THIS_LATER`, the
 * same `.ob-ends` stack, the same quiet `.alt` under the primary — and
 * `Flow` clears what the step *collected* before advancing, as `agent`'s
 * does. Reused rather than invented: two steps that mean *skip this* and
 * draw it two ways is how a flow starts looking assembled.
 *
 * What it clears is the address and a previous attempt's diagnosis, and
 * **not** `hostId`: that one says a host exists on the fleet rather than
 * recording an answer, and dropping it would have `ready` telling somebody
 * to connect a machine they already connected. `Flow`'s handler has the
 * whole of it.
 *
 * **What it costs downstream is handled rather than hoped for.** With no
 * machine the `agent` step says so instead of promising a code, the facts
 * card draws no line for a machine nobody connected, and `ready` has a
 * third sentence that is true of somebody who finished without one.
 */
import { Check, Copy as CopyIcon, Key, Loader2 } from "lucide-react";
import { useState } from "react";
import { useSshKey } from "~/api/generated/hosts/hosts";
import { parseDestination } from "~/api/environments";
import type { Diagnosis } from "~/api/generated/model";
import {
  ADDING_IT,
  CONNECT,
  COPIED,
  COPY,
  DO_THIS_LATER,
  GETS_IN_WITH_THIS_KEY,
  MACHINE_FIELD,
  MACHINE_HEADING,
  MACHINE_PLACEHOLDER,
  MACHINE_SUB,
  REACHING_IT,
  READING_THE_KEY,
} from "~/ui/onboarding/onboarding-copy";

export function Computer({
  address,
  onAddress,
  onConnect,
  onLater,
  stage,
  told,
}: {
  address: string;
  onAddress: (v: string) => void;
  onConnect: () => void;
  /** Go on with no machine. Clears the address, not the fleet — see `Flow`. */
  onLater: () => void;
  /** What the one button is doing. `idle` until it is pressed. */
  stage: "idle" | "probing" | "saving";
  /** The server's diagnosis of a probe that did not get in. */
  told: Diagnosis | null;
}) {
  const key = useSshKey();
  const pub = (key.data as { publicKey?: string } | undefined)?.publicKey;
  const [copied, setCopied] = useState(false);
  const copy = () => {
    void navigator.clipboard?.writeText(pub ?? "");
    setCopied(true);
    setTimeout(() => setCopied(false), 1400);
  };

  /* The same parse `config/Machines.tsx` uses, so `you@your-machine` means
     the same thing on both screens. A host is the one part that is required. */
  const typed = parseDestination(address);
  const busy = stage !== "idle";

  return (
    <>
      <div>
        <h1>{MACHINE_HEADING}</h1>
        <p>{MACHINE_SUB}</p>
      </div>

      <input
        autoFocus
        value={address}
        onChange={(e) => onAddress(e.target.value)}
        onKeyDown={(e) => e.key === "Enter" && typed.host && !busy && onConnect()}
        placeholder={MACHINE_PLACEHOLDER}
        aria-label={MACHINE_FIELD}
        spellCheck={false}
        autoCapitalize="off"
        autoCorrect="off"
        data-testid="ob-address"
        className="fld mono"
      />

      <div className="ob-key" data-testid="ob-ssh-key">
        <b>
          <Key size={14} strokeWidth={1.75} aria-hidden />
          {GETS_IN_WITH_THIS_KEY}
        </b>
        {key.isPending ? (
          <s>
            <Loader2 className="h-3 w-3 animate-spin" aria-hidden />
            {READING_THE_KEY}
          </s>
        ) : (
          <span className="row">
            <code>{pub}</code>
            <button onClick={copy} data-testid="ob-copy-key" className="ob-chip">
              {copied ? (
                <Check size={14} strokeWidth={2} aria-hidden />
              ) : (
                <CopyIcon size={14} strokeWidth={1.75} aria-hidden />
              )}
              {copied ? COPIED : COPY}
            </button>
          </span>
        )}
      </div>

      {/* The server's sentence, its detail and its remedy. Nothing here
          writes one. */}
      {told && (
        <div className="ob-told" data-testid="ob-told">
          <b>{told.summary}</b>
          {told.detail && <code>{told.detail}</code>}
          {told.remedy && <s>{told.remedy}</s>}
        </div>
      )}

      {/* **`agent`'s pair of ends, for the step that now has the same two.**
          The primary stays exactly what it was; the second answer is under
          it, quiet and full width, which is what `.ob-ends` is for. It is
          never disabled — *later* is an answer somebody may give while the
          probe is still out, and a skip you have to wait for is not a skip. */}
      <div className="ob-ends">
        <button
          disabled={!typed.host || busy}
          onClick={onConnect}
          data-testid="ob-connect"
          className="go"
        >
          {stage === "probing" ? REACHING_IT : stage === "saving" ? ADDING_IT : CONNECT}
        </button>
        <button onClick={onLater} data-testid="ob-later" className="alt">
          {DO_THIS_LATER}
        </button>
      </div>
    </>
  );
}
