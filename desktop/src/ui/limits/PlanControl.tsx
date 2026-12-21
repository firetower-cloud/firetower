/**
 * The plan control in a conversation's composer, and the one menu it opens.
 *
 * It is one control where there were three — the plan readout, the on-limit
 * rule and the `Switch` link — because they are one subject: how much is
 * left, and what happens when it is gone. `composer-on-limit` is gone and its
 * contents are on `composer-plan`, whose qualifier now carries the policy.
 *
 * `Switch now` **replaces the card** with the account pane rather than
 * opening a second floating card over the first. One card at a time, with a
 * way back, is how every other nested menu in this product behaves.
 */
import { useRef, useState } from "react";
import { ChevronRight } from "lucide-react";
import { useAccounts, usable, useSessionAccount } from "~/api/accounts";
import { consistent, useLimitPolicy, useSaveLimitPolicy } from "~/api/limit-policy";
import type { Session, Switch } from "~/api/generated/model";
import { useAgents, why } from "~/data";
import { Pop } from "~/ui/Pop";
import { useNow } from "~/ui/clock";
import { useAccountSwitch } from "~/ui/AccountSwitcher";
import { NoPlanFace, PlanFace } from "./PlanChip";
import { useIsMine } from "./mine";
import { SelectionSheet } from "./SelectionSheet";
import { AccountPane, OnLimit, PlanHeadroom } from "./PlanMenu";
import { COPY, clockSaid } from "./copy";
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
  /* **Null until it has been read**, never an empty default. The two are
     different sentences — *I do not know yet* and *you have nothing ticked*
     — and a surface cannot tell them apart once the fallback has happened. */
  const policy = useLimitPolicy(session).data ?? null;

  const account = (current.data?.account ?? null) as Plan | null;
  const all = (accounts.data ?? []) as Plan[];
  /* The boundary. Nothing outside the ticks is offered, ranked or reached
     for, including when everything inside them is spent. */
  const pool = all.filter((a) => usable(a) && !!policy?.selection.includes(a.id));
  const switches = Array.isArray(current.data?.switches) ? current.data.switches : [];
  /* **The order the sweep will actually take**, computed server-side by
     `accounts::ranked_chain` and read, never re-derived. Guarded on shape
     the way `switches` beside it is: an answer that is there but is not this
     shape used to take the whole workspace down. */
  const chain = Array.isArray(current.data?.chain) ? current.data.chain : [];
  const last = switches.at(-1);

  /* The saved selection whose plans are exactly the ones in force, if there
     is one. It is in the tooltip and the menu and never on the chip: removed
     at review, and recorded in the prototype as the one requirement the
     drawing no longer meets. */
  const named = policy?.selections.find(
    (s) =>
      s.accountIds.length === policy.selection.length &&
      s.accountIds.every((id) => policy.selection.includes(id)),
  );

  const state: ChipState = {
    mode: policy?.mode ?? "smart",
    stopped: !!policy && !policy.switchingEnabled,
    switching: last?.state === "switching",
    /* Where it is going. The session still holds the plan it is leaving
       until the move lands, so the account in hand is the wrong one to name. */
    movingTo:
      last?.state === "switching"
        ? (all.find((a) => a.id === last.toAccountId)?.name ?? null)
        : null,
    switched: last?.state === "continued" || last?.state === "switched",
    selectionLabel: named?.name ?? null,
  };

  return {
    now,
    account,
    all,
    pool,
    chain,
    policy,
    state,
    last,
    /* Both reads, because the chip reports on both. An unanswered policy is
       not an empty selection, and a chip drawn on one would tell somebody
       `No plan ticked` — that work cannot start — on every reload. */
    loaded: !!current.data && !!policy,
    engineLabel: (kind: string) => agents.data.find((a) => a.kind === kind)?.label ?? kind,
  };
}

export function PlanControl({
  session,
  compact = 0,
  onChoosePlans,
}: {
  session: Session;
  compact?: number;
  /** Opens the selection sheet. The one place the boundary is changed. */
  onChoosePlans?: () => void;
}) {
  const button = useRef<HTMLButtonElement>(null);
  const mine = useIsMine(session);
  const [open, setOpen] = useState(false);
  /* Which half of the card is showing. `null` is the menu; `account` is the
     pane `Switch now` swaps to. */
  const [pane, setPane] = useState<"account" | null>(null);
  /* Closed is the default and is the headroom answer. The on-limit half is
     one click, and stays open while the order is changed. */
  const [limitOpen, setLimitOpen] = useState(false);
  const { now, account, pool, chain, policy, state, last, loaded, engineLabel } = usePlanState(session);
  const save = useSaveLimitPolicy(session);
  const switcher = useAccountSwitch();

  /* Nothing to say until the answer arrives. A control drawn before it would
     report headroom for an account that may not be the one in use. */
  if (!loaded || !policy) return null;

  /* **Not drawn at all in somebody else's workspace.** The plan is the
     owner's: a colleague cannot tick one, cannot switch, and may not even be
     told which subscriptions exist. A control that opens onto all three is a
     control the server will refuse, which reads as the product being broken
     rather than as a permission somebody does not have
     (`docs/permissions.md` §9). The work still runs — on the owner's plan,
     which is what sharing at writer means. */
  if (!mine) return null;

  const empty = policy.selection.length === 0;
  const label = account ? engineLabel(account.kind) : "";
  const shut = () => {
    setOpen(false);
    setPane(null);
  };

  return (
    <>
      <button
        ref={button}
        type="button"
        onClick={() => (open ? shut() : setOpen(true))}
        aria-haspopup="menu"
        aria-expanded={open}
        data-open={open || undefined}
        data-tone={account && !empty ? readout(account, now).tone : "none"}
        data-testid="composer-plan"
        title={account && !empty ? planTitle(account, state, label, now) : COPY.plan.cannotStart}
        className="control plan min-w-0 shrink overflow-hidden text-mute hover:bg-raise hover:text-bone"
      >
        {account && !empty ? (
          <PlanFace account={account} state={state} now={now} compact={compact} />
        ) : (
          <NoPlanFace />
        )}
      </button>

      {open && button.current && account && (
        <Pop anchor={button.current} onClose={shut} width={400} align="left">
          {pane === "account" ? (
            <AccountPane
              pool={pool}
              chain={chain}
              currentId={account.id}
              now={now}
              onBack={() => setPane(null)}
              onPick={(a) => {
                shut();
                /* The existing switch confirmation, unchanged. It is where
                   the cross-engine permission acknowledgement lives. */
                switcher?.pick(a.id);
              }}
              onChoosePlans={
                onChoosePlans &&
                (() => {
                  shut();
                  onChoosePlans();
                })
              }
            />
          ) : (
            <div data-testid="plan-menu">
              <PlanHeadroom
                account={account}
                engineLabel={label}
                history={switchSaid(last, pool)}
                now={now}
              />

              <OnLimit
                account={account}
                pool={pool}
                chain={chain}
                mode={policy.mode}
                order={policy.order}
                selection={policy.selection}
                stopped={!policy.switchingEnabled}
                open={limitOpen}
                now={now}
                onToggle={() => setLimitOpen((was) => !was)}
                /* Saved on the spot, no Save button, and the menu stays
                   open. The setting is one value and this is the control
                   for it; a staged edit would be a second state to be
                   wrong about.

                   `consistent` because the order has to stay inside the
                   selection whatever else moved — see its own note. Here the
                   merge base *is* what is on screen, unlike the
                   new-workspace bar, so this is belt and braces rather than
                   the fix for a witnessed bug. */
                onMode={(mode) => save.mutate(consistent(policy, { mode }))}
                onOrder={(order) => save.mutate(consistent(policy, { order }))}
              />

              {save.error && <p className="px-2.5 pb-1 text-meta text-brick">{why(save.error)}</p>}

              <div className="mline" />
              <button
                type="button"
                className="mi"
                data-testid="plan-switch-now"
                onClick={() => setPane("account")}
              >
                <span className="tx">
                  <b>{COPY.menu.switchNow}</b>
                </span>
                <span className="ic">
                  <ChevronRight className="h-3.5 w-3.5" strokeWidth={2} />
                </span>
              </button>
              <button
                type="button"
                className="mi"
                data-testid="limit-choose-plans"
                onClick={() => {
                  shut();
                  onChoosePlans?.();
                }}
              >
                <span className="tx">
                  <b>{COPY.menu.choosePlans}</b>
                </span>
                <span className="ic">
                  <ChevronRight className="h-3.5 w-3.5" strokeWidth={2} />
                </span>
              </button>
            </div>
          )}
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
function switchSaid(last: Switch | undefined, pool: Plan[]): string | undefined {
  if (!last || (last.state !== "continued" && last.state !== "switched")) return undefined;
  /* **`fromAccountId`, not `toAccountId`.** It was looked up by where the
     switch went, guarded against the account in hand — and for a landed
     switch those are the same plan, so the lookup never found anything and
     the sentence never drew. Null is a real answer: a session on host-local
     authentication has no named plan to leave. */
  const from = last.fromAccountId ? pool.find((a) => a.id === last.fromAccountId) : undefined;
  const at = clockSaid(last.createdAt);
  /* `reason` is on the wire now, so the Copy table's sentence is reachable
     at last. It was read through a cast that compiled and always missed, so
     this fell through to the raw `detail` every time — which is still the
     answer when the server did not say which window filled. */
  if (!from || !at || !last.reason) return last.detail ?? undefined;
  return COPY.menu.history(from.name, at, windowShort(last.reason).toLowerCase());
}

/**
 * The selection sheet, mounted once for the composer.
 *
 * Opened from three places — the plan menu, the account pane and the notice
 * that says there is nothing left — and all three reach the same surface,
 * because there is one boundary and one place it is set.
 */
export function PlanSelectionSheet({ session, onClose }: { session: Session; onClose: () => void }) {
  const accounts = useAccounts();
  const policy = useLimitPolicy(session).data;
  const save = useSaveLimitPolicy(session);
  /* Everything connected and runnable, not only what is already ticked: this
     is the surface where the boundary is widened as well as narrowed. */
  const all = ((accounts.data ?? []) as Plan[]).filter(usable);

  /* **Nothing until the answer is in, and here that is not cosmetic.** An
     empty fallback drew every plan unticked, and a tick from that state
     wrote a selection of exactly the one just pressed — destroying a real
     boundary on one click, which is the whole thing this sheet exists to
     protect. */
  if (!policy) return null;

  return (
    <SelectionSheet
      accounts={all}
      selection={policy.selection}
      selections={policy.selections}
      onClose={onClose}
      /* In force the moment it is ticked. No Save step for the ticks — and
         the order narrows with the selection, because unticking a plan that
         is in the order would otherwise be refused outright. */
      onTick={(selection) => save.mutate(consistent(policy, { selection }))}
      onUseSaved={(accountIds) => save.mutate(consistent(policy, { selection: accountIds }))}
      /* The whole saved set, replacing what is there — an entry with no
         `id` is a new one, which is how the server reads it. Saving the same
         name twice replaces that one rather than leaving two sets a person
         cannot tell apart. */
      onSave={(name) =>
        save.mutate(
          consistent(policy, {
            selections: [
              ...policy.selections.filter((s) => !name || s.name !== name),
              { name: name || null, accountIds: policy.selection },
            ],
          }),
        )
      }
    />
  );
}
