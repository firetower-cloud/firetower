/**
 * The plan control in a conversation's composer, and the menu it opens.
 *
 * It is one control where there were three — the plan readout, the on-limit
 * rule and the `Switch` link — because they are one subject: how much is
 * left, and what happens when it is gone. `composer-on-limit` is gone and its
 * contents are on `composer-plan`, whose qualifier now carries the policy.
 */
import { useRef, useState } from "react";
import { useAccounts, usable, useSessionAccount } from "~/api/accounts";
import { useLimitPolicy, NO_POLICY } from "~/api/limit-policy";
import type { Session } from "~/api/generated/model";
import { useAgents } from "~/data";
import { Pop } from "~/ui/Pop";
import { useNow } from "~/ui/clock";
import { NoPlanFace, PlanFace } from "./PlanChip";
import { PlanHeadroom } from "./PlanMenu";
import { COPY } from "./copy";
import { planTitle, readout, windowShort, type ChipState, type Plan } from "./rules";

/**
 * What the composer needs to know about this conversation's plan, read once.
 *
 * Shared by the control and the notices above the input, so the two cannot
 * disagree about which account is in use or whether switching is off.
 */
export function usePlanState(session: Session) {
  const now = useNow();
  const current = useSessionAccount(session.id);
  const accounts = useAccounts();
  const agents = useAgents();
  /* A workspace *is* the session here, and the policy is the workspace's.
     There is no per-session override and none is to be added. */
  const policy = useLimitPolicy(session.id).data ?? NO_POLICY;

  const account = (current.data?.account ?? null) as Plan | null;
  const all = (accounts.data ?? []) as Plan[];
  /* The boundary. Nothing outside the ticks is offered, ranked or reached
     for, including when everything inside them is spent. A policy with an
     empty selection has not been read yet or has been emptied on purpose;
     both mean the same thing here, which is that there is nothing to offer. */
  const pool = all.filter((a) => usable(a) && policy.selection.includes(a.id));
  const switches = Array.isArray(current.data?.switches) ? current.data.switches : [];
  const last = switches.at(-1);

  const state: ChipState = {
    mode: policy.mode,
    stopped: !policy.switchingEnabled,
    switching: last?.state === "switching",
    switched: last?.state === "continued" || last?.state === "switched",
    selectionLabel: policy.selections.find((s) => s.accountIds.length === policy.selection.length && s.accountIds.every((id) => policy.selection.includes(id)))?.name ?? null,
  };

  return {
    now,
    account,
    all,
    pool,
    policy,
    state,
    last,
    loaded: !!current.data,
    engineLabel: (kind: string) => agents.data.find((a) => a.kind === kind)?.label ?? kind,
  };
}

export function PlanControl({ session, compact = 0 }: { session: Session; compact?: number }) {
  const button = useRef<HTMLButtonElement>(null);
  const [open, setOpen] = useState(false);
  const { now, account, pool, policy, state, last, loaded, engineLabel } = usePlanState(session);

  /* Nothing to say until the answer arrives. A control drawn before it would
     report headroom for an account that may not be the one in use. */
  if (!loaded) return null;

  const empty = policy.selection.length === 0;
  const label = account ? engineLabel(account.kind) : "";
  const tone = account && !empty ? readout(account, now).tone : "none";

  return (
    <>
      <button
        ref={button}
        type="button"
        onClick={() => setOpen((was) => !was)}
        aria-haspopup="menu"
        aria-expanded={open}
        data-open={open || undefined}
        data-tone={tone}
        data-testid="composer-plan"
        title={account && !empty ? planTitle(account, state, label, now) : undefined}
        className="control plan min-w-0 shrink overflow-hidden text-mute hover:bg-raise hover:text-bone"
      >
        {account && !empty ? (
          <PlanFace account={account} state={state} now={now} compact={compact} />
        ) : (
          <NoPlanFace />
        )}
      </button>

      {open && button.current && account && (
        <Pop anchor={button.current} onClose={() => setOpen(false)} width={400} align="left">
          <div data-testid="plan-menu">
            <PlanHeadroom
              account={account}
              engineLabel={label}
              history={switchSaid(last, pool, account, now)}
              now={now}
            />
          </div>
        </Pop>
      )}
    </>
  );
}

/**
 * The record of a switch that has happened, which the menu holds for the rest
 * of the conversation.
 *
 * Only for one that landed. A switch in flight is on the chip, and a failed
 * one is a notice above the input with a way to undo it.
 */
function switchSaid(
  last: { state: string; toAccountId: string; detail?: string | null } | undefined,
  pool: Plan[],
  account: Plan,
  now: number,
): string | undefined {
  if (!last || (last.state !== "continued" && last.state !== "switched")) return undefined;
  const from = pool.find((a) => a.id !== account.id && a.id === last.toAccountId);
  const reason = (last as { reason?: string }).reason;
  const at = (last as { at?: string }).at;
  const time = at ? new Date(at).toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" }) : "";
  if (!from || !reason || !time) return last.detail ?? undefined;
  return COPY.menu.history(from.name, `at ${time}`, windowShort(reason).toLowerCase());
}
