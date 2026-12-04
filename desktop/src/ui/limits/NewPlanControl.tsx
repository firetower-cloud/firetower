/**
 * The plan control on the new-workspace bar: what the workspace you are about
 * to start will run on, and what happens when it runs out.
 *
 * **Shown, not asked.** There is no policy question in the way of starting
 * work: the last choice is applied and written on the bar, where it can be
 * changed before anything starts.
 *
 * ## The one line that changes with where the menu was opened from
 *
 * Changing it here changes it for next time; changing it mid-conversation
 * does not. That difference decides whether somebody has just set a
 * preference or made a one-off, and nothing else on the bar can show it — so
 * this menu says `Kept for new workspaces` and a running conversation's says
 * nothing, because there the surface is the scope.
 *
 * It is the same chip and the same menu as the conversation's: the headroom
 * half is the account this run will start on, and the on-limit half writes
 * the remembered default instead of a workspace's policy.
 */
import { useRef, useState } from "react";
import { ChevronRight } from "lucide-react";
import { usable, useAccounts } from "~/api/accounts";
import {
  consistent,
  useNewWorkspaceLimitPolicy,
  useSaveDefaultLimitPolicy,
} from "~/api/limit-policy";
import type { Agent } from "~/api/generated/model";
import { AGENT_LABEL } from "~/components/AgentMark";
import { Pop } from "~/ui/Pop";
import { why } from "~/data";
import { useNow } from "~/ui/clock";
import { NoPlanFace, PlanFace } from "./PlanChip";
import { OnLimit, PlanHeadroom } from "./PlanMenu";
import { SelectionSheet } from "./SelectionSheet";
import { COPY } from "./copy";
import { planTitle, readout, type ChipState, type LimitMode, type Plan } from "./rules";

export function NewPlanControl({
  agent,
  /** The account this run will start on, as the run picker has it. */
  accountId,
}: {
  agent: Agent;
  accountId: string;
}) {
  const button = useRef<HTMLButtonElement>(null);
  const [open, setOpen] = useState(false);
  const [limitOpen, setLimitOpen] = useState(false);
  const [choosing, setChoosing] = useState(false);
  const now = useNow();

  const all = ((useAccounts().data ?? []) as Plan[]).filter(usable);
  const save = useSaveDefaultLimitPolicy();
  /* **What a workspace created right now would be started with**, which is a
     different question from what has been remembered: the two differ exactly
     when nothing has been, and that is the case this bar exists for. The
     server answers it from the same call workspace creation makes, so what
     is shown here and what the workspace gets cannot drift. */
  const policy = useNewWorkspaceLimitPolicy().data ?? null;

  const account = all.find((a) => a.id === accountId);
  const label = AGENT_LABEL[agent] ?? agent;

  /* Nothing to report on until there is an account to report on, and
     nothing to say until the answer arrives — a bar drawn before it would
     report `No plan ticked` for a person who has ticked plenty. The New page
     already has its own answer for having no account at all. */
  if (!account || !policy) return null;

  const pool = all.filter((a) => policy.selection.includes(a.id));
  const empty = policy.selection.length === 0;
  const state: ChipState = { mode: policy.mode, selectionLabel: null };

  const shut = () => setOpen(false);

  return (
    <>
      <button
        ref={button}
        type="button"
        onClick={() => (open ? shut() : setOpen(true))}
        aria-haspopup="menu"
        aria-expanded={open}
        data-open={open || undefined}
        data-tone={empty ? "none" : readout(account, now).tone}
        data-testid="new-on-limit"
        title={empty ? COPY.plan.cannotStart : planTitle(account, state, label, now)}
        className="control plan min-w-0 shrink overflow-hidden text-mute hover:bg-raise hover:text-bone"
      >
        {empty ? <NoPlanFace /> : <PlanFace account={account} state={state} now={now} />}
      </button>

      {open && button.current && (
        <Pop anchor={button.current} onClose={shut} width={400} align="left">
          <NewPlanMenu
            account={account}
            engineLabel={label}
            pool={pool}
            mode={policy.mode}
            order={policy.order}
            selection={policy.selection}
            limitOpen={limitOpen}
            now={now}
            trouble={save.error ? why(save.error) : null}
            onToggleLimit={() => setLimitOpen((was) => !was)}
            /* **Whole, never a fragment.** This bar reads what a workspace
               would *get* and writes what is *remembered*, and the server
               merges an absent field from the second — which, before anybody
               has remembered anything, is an empty selection. A bare
               `{ mode }` therefore stored the plans on screen as none. */
            onMode={(mode) => save.mutate(consistent(policy, { mode }))}
            onOrder={(order) => save.mutate(consistent(policy, { order }))}
            onChoosePlans={() => {
              shut();
              setChoosing(true);
            }}
          />
        </Pop>
      )}

      {choosing && (
        <SelectionSheet
          accounts={all}
          selection={policy.selection}
          /* Saved selections belong to the workspace they were saved in, so
             a default has none and the sheet offers none to pick from. */
          selections={[]}
          onClose={() => setChoosing(false)}
          onTick={(selection) => save.mutate(consistent(policy, { selection }))}
          onUseSaved={(accountIds) => save.mutate(consistent(policy, { selection: accountIds }))}
          /* Nothing to name. The set being edited *is* the remembered one,
             and a second name for it would be a saved selection, which is a
             workspace's thing and not a person's default. */
          onSave={() => {}}
          nameable={false}
        />
      )}
    </>
  );
}

/**
 * What the new-workspace bar's control opens.
 *
 * Exported so the one line that distinguishes this menu from the
 * conversation's can be asserted without a browser — `renderToStaticMarkup`
 * cannot press a button, and that line is the whole of why this surface
 * exists separately.
 */
export function NewPlanMenu({
  account,
  engineLabel,
  pool,
  mode,
  order,
  selection,
  limitOpen,
  now,
  trouble,
  onToggleLimit,
  onMode,
  onOrder,
  onChoosePlans,
}: {
  account: Plan;
  engineLabel: string;
  pool: Plan[];
  mode: LimitMode;
  order: string[];
  /** Every ticked plan, runnable or not. See `OnLimit`. */
  selection: string[];
  limitOpen: boolean;
  now: number;
  trouble?: string | null;
  onToggleLimit: () => void;
  onMode: (mode: LimitMode) => void;
  onOrder: (order: string[]) => void;
  onChoosePlans: () => void;
}) {
  return (
    <div data-testid="plan-menu">
      <PlanHeadroom account={account} engineLabel={engineLabel} now={now} />

      <OnLimit
        account={account}
        pool={pool}
        /* **No chain here, and none invented.** A chain is what *this
           session* would try, and there is no session yet — the workspace
           does not exist. The order control is the thing being set and it is
           drawn; the list it would run is not knowable until there is
           something to run it, so nothing stands in for it. */
        chain={null}
        mode={mode}
        order={order}
        selection={selection}
        open={limitOpen}
        now={now}
        onToggle={onToggleLimit}
        onMode={onMode}
        onOrder={onOrder}
      />

      {trouble && <p className="px-2.5 pb-1 text-meta text-brick">{trouble}</p>}

      <div className="mline" />
      {/* **The only line in either menu that depends on where it was opened
          from.** A change made here outlives the thing being started, and
          nothing else on the bar can show that. A running conversation's menu
          says nothing in its place, because there the surface is the scope —
          a control sitting in a conversation is that conversation's. */}
      <p className="px-2.5 pb-1.5 text-meta text-mute" data-testid="limit-scope-note">
        {COPY.menu.keptForNew}
      </p>
      <button type="button" className="mi" data-testid="limit-choose-plans" onClick={onChoosePlans}>
        <span className="tx">
          <b>{COPY.menu.choosePlans}</b>
        </span>
        <span className="ic">
          <ChevronRight className="h-3.5 w-3.5" strokeWidth={2} />
        </span>
      </button>
    </div>
  );
}
