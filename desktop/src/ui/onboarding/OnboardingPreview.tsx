/**
 * The onboarding surface, on its own, for developing it.
 *
 * **A dev build's own screen, like `StylePage`.** It is behind
 * `import.meta.env.DEV` at its one call site in `App.tsx`, so it is not in a
 * production bundle and there is no address to type on a deployment. It
 * exists because the surface lands before any of the steps do, and a surface
 * nobody can look at is a surface nobody has checked.
 *
 * `?step=` walks the flow and `?own=1` switches to the eight-step order, so
 * the counter, the Back chevron, the summaries, the facts card and the
 * tower can all be seen changing without a server, a session or a payment.
 *
 * The bodies are placeholders. The real ones arrive with their own tickets
 * and this file does not grow with them — what it is for is the chrome.
 */
import { navigate, useSearchParams } from "~/shims/next-navigation";
import { Onboarding, type Fact, type Summary } from "~/ui/onboarding/Onboarding";
import { Flow } from "~/ui/onboarding/Flow";
import { ORDER_OWN, at, orderFor, previous, type Step } from "~/ui/onboarding/steps";
import {
  A_FIRETOWER_MACHINE,
  CLAUDE_CODE,
  MY_OWN_COMPUTER,
  NO_CODE_FOR_THIS_ONE,
  NO_CODE_NEEDED,
  machineChosen,
  machineReady,
  machineStarting,
} from "~/ui/onboarding/onboarding-copy";

const STEPS = new Set<string>(ORDER_OWN);
const ASK = "Find and fix a failing test";

export function OnboardingPreview() {
  const params = useSearchParams();
  /* **`?live=1` mounts the real flow**, which is the thing worth looking at
     once a step has landed. Without it this file draws the chrome at any
     step with stand-in answers, which is what it is for before they have. */
  const asked = params.get("step") ?? "sign";
  const step = (STEPS.has(asked) ? asked : "sign") as Step;
  const own = params.get("own") === "1";
  const go = (s: Step) => navigate(`/onboarding-preview?step=${s}${own ? "&own=1" : ""}`);
  const i = at(step, own);

  if (params.get("live") === "1") {
    return (
      <Flow
        start={step === "sign" ? "task" : step}
        onSignOut={() => go("sign")}
        onLanded={() => go("sign")}
      />
    );
  }

  /* The answered steps, as the real flow will build them: a row per step
     already behind you, carrying **what they said** and the way back to
     saying it differently. Every one of these is either the person's own
     typing or the label of the option they pressed. Nothing here is a
     sentence composed about an answer. */
  const summaries: Summary[] = [];
  if (i > 1) summaries.push({ step: "task", text: ASK, onChange: () => go("task") });
  if (i > 2)
    summaries.push({
      step: "where",
      text: own ? MY_OWN_COMPUTER : A_FIRETOWER_MACHINE,
      onChange: () => go("where"),
    });
  if (i > 3) summaries.push({ step: "pay", text: "Kevin's Firetower", onChange: () => go("pay") });
  if (step === "code" || step === "ready")
    summaries.push({ step: "agent", text: CLAUDE_CODE, onChange: () => go("agent") });
  if (step === "ready")
    summaries.push({ step: "code", text: NO_CODE_FOR_THIS_ONE, onChange: () => go("code") });

  /* The facts card, on the prototype's rules: the machine from `pay`, the
     agent once it is signed in, the repository at the end. */
  const facts: Fact[] = [];
  if (i >= 3) {
    if (i >= 4 && !own) {
      const up = step === "ready";
      facts.push({ text: up ? machineReady("Small") : machineStarting("Small"), ok: up, wait: !up });
    } else {
      facts.push({ text: own ? "Your own computer" : machineChosen("Small"), ok: true });
    }
  }
  if (step === "code" || step === "ready") facts.push({ text: "Claude Code", ok: true });
  if (step === "ready") facts.push({ text: NO_CODE_NEEDED, ok: true });

  return (
    <Onboarding
      step={step}
      own={own}
      summaries={summaries}
      facts={facts}
      jobLine={i > 1 ? ASK : undefined}
      onBack={() => go(previous(step, own))}
      onSignOut={() => go("sign")}
    >
      <h1>{step}</h1>
      <p>
        The step itself lands with its own ticket. {orderFor(own).length} steps in this order.
      </p>
    </Onboarding>
  );
}
