/**
 * What runs this, in one control: the agent, its account, and its model,
 * effort and permissions.
 *
 * The conversation's `AgentPicker` keeps the agent fixed — a running session
 * cannot change what it is. Starting one can, so this is that picker with two
 * panes in front: pick the engine and whose account it runs on, then the same
 * model / effort / permissions beneath. Same shape, same menu, so there is one
 * thing to learn and it reads the same in both places.
 */
import { useEffect, useState } from "react";
import { Check, ChevronDown, ChevronLeft, ChevronRight } from "lucide-react";
import { AgentMark } from "~/components/AgentMark";
import { ControlOptions, Option, PANE } from "~/ui/ControlOptions";
import { Pop } from "~/ui/Pop";
import { useNow } from "~/ui/clock";
import { ExcludedGroup, PlanRow } from "~/ui/limits/PlanRow";
import { COPY } from "~/ui/limits/copy";
import { cannotTarget, canTarget, type Plan } from "~/ui/limits/rules";
import { CONNECTION, HARNESS } from "~/ui/config/connections";
import type { Agent, Choice, Control, ControlKind } from "~/api/generated/model";

type AgentOpt = { kind: Agent; label: string };
type Pane = "agent" | "account" | ControlKind | null;

export function RunPicker({
  agent,
  agentLabel,
  agents,
  accounts,
  accountId,
  agentLocked,
  controls,
  valueOf,
  onPickAgent,
  onPickAccount,
  onPickControl,
}: {
  agent: Agent;
  agentLabel?: string;
  agents: AgentOpt[];
  /**
   * The whole account, not `{id, name, isDefault}`.
   *
   * It used to be narrowed to those three fields here, which is why the
   * picker could not draw headroom even though `limits[]` has been populated
   * on the wire all along. The data was thrown away one line before the only
   * place that wanted it.
   */
  accounts: Plan[];
  accountId: string;
  /** The profile pinned the engine; it is shown, not chosen. */
  agentLocked?: boolean;
  controls: Control[];
  valueOf: (c: Control) => string | undefined;
  onPickAgent: (kind: Agent) => void;
  onPickAccount: (id: string) => void;
  onPickControl: (kind: ControlKind, value: string) => void;
}) {
  const [open, setOpen] = useState(false);
  const [at, setAt] = useState<HTMLButtonElement | null>(null);
  const [pane, setPane] = useState<Pane>(null);
  const now = useNow();

  /* **Captured at the window, which is what keeps Escape backing out one pane
     at a time.** `Pop` listens at the *document* in capture and stops
     propagation, so a bubble-phase listener here would never run and one press
     would throw the whole menu away. Window capture is strictly before
     document capture, so this gets first refusal and only lets the key through
     when there is no pane to go back to. */
  useEffect(() => {
    if (!open) return;
    const key = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      e.stopPropagation();
      if (pane) setPane(null);
      else setOpen(false);
    };
    window.addEventListener("keydown", key, true);
    return () => window.removeEventListener("keydown", key, true);
  }, [open, pane]);

  const shut = () => {
    setOpen(false);
    setPane(null);
  };

  const inForce = (kind: ControlKind): Choice | undefined => {
    const control = controls.find((c) => c.kind === kind);
    if (!control) return undefined;
    const value = valueOf(control);
    return control.choices.find((c) => c.value === value);
  };

  const name = agentLabel ?? agent;
  const model = inForce("model");
  const effort = inForce("effort");
  const account = accounts.find((a) => a.id === accountId);

  return (
    <div>
      <button
        ref={setAt}
        data-testid="run-picker"
        onClick={() => (open ? shut() : setOpen(true))}
        title={`${name}${model ? ` · ${model.label}` : ""}${effort ? ` · ${effort.label}` : ""}`}
        className="control max-w-[22rem] shrink-0 overflow-hidden text-mute hover:bg-raise hover:text-bone"
      >
        <AgentMark agent={agent} size={12} className="shrink-0" />
        <span className="truncate">{model ? model.label : name}</span>
        {effort && <span className="shrink-0 truncate text-dim">· {effort.label}</span>}
        <ChevronDown className="h-3 w-3 shrink-0" strokeWidth={2} />
      </button>

      {open && at && (
        /**
         * **`Pop`, because the pane has to fit the room that is there.**
         *
         * This was `absolute bottom-full` with `max-h-[min(26rem,60vh)]`, and
         * on an 800px window it rendered at `top: -35`: the cap was 416 and the
         * card wanted 387, so the cap never fired, and 387px of menu hung off a
         * trigger ~355px from the top of the window. The rows above the edge
         * could not be reached, and `overflow-y-auto` had nothing to scroll
         * because nothing had been taken away from it.
         *
         * A smaller constant does not fix that; it only changes which window it
         * breaks on. `Pop` measures the gap between the trigger and the window
         * edge at render, opens on whichever side has more of it, and caps the
         * card at exactly that — so the card is on screen at every size and the
         * rows inside give way instead. It is also what every other menu in the
         * product uses. This was the third implementation.
         *
         * **Keyed by the pane, so each one is placed on its own.** `Pop`
         * measures once, which is right for a menu that is one list and wrong
         * for a menu of menus: the side it opened on was being chosen from the
         * height of the three-row front pane, and the anchor it had been
         * measured against was 56px stale, because changing the harness
         * changes the composer's own height. Remounting reads both again.
         */
        <Pop key={pane ?? "front"} anchor={at} onClose={shut} width={288} align="left">
          {pane === null ? (
            <>
              {agentLocked ? (
                <div className="flex shrink-0 items-center gap-2 px-2.5 pt-1.5 pb-2">
                  <AgentMark agent={agent} size={11} className="shrink-0 text-mute" />
                  <span className="truncate text-meta text-mute">{name} · set by the profile</span>
                </div>
              ) : (
                <Row label={HARNESS} value={name} onOpen={() => setPane("agent")} />
              )}
              {accounts.length > 0 && (
                <Row label={CONNECTION} value={account?.name} onOpen={() => setPane("account")} />
              )}
              {controls.map((c) => (
                <Row
                  key={c.kind}
                  label={c.fallback}
                  value={inForce(c.kind)?.label}
                  onOpen={() => setPane(c.kind)}
                />
              ))}
            </>
          ) : pane === "agent" ? (
            /* The way back is pinned and the rows scroll, the same as every
               other pane — see `PANE`. Five harnesses do not need it; the
               sixth and the habit do. */
            <div className="flex min-h-0 flex-col">
              <Back label={HARNESS} onBack={() => setPane(null)} />
              <div className={`scroll-slim min-h-0 overflow-y-auto ${PANE}`}>
                {agents.map((a) => (
                  <AgentOption
                    key={a.kind}
                    agent={a.kind}
                    label={a.label}
                    chosen={a.kind === agent}
                    onPick={() => {
                      onPickAgent(a.kind);
                      setPane(null);
                    }}
                  />
                ))}
              </div>
            </div>
          ) : pane === "account" ? (
            <AccountOptions
              accounts={accounts}
              agent={agent}
              accountId={accountId}
              now={now}
              onBack={() => setPane(null)}
              onPick={(id) => {
                onPickAccount(id);
                setPane(null);
              }}
            />
          ) : (
            controls
              .filter((c) => c.kind === pane)
              .map((control) => (
                <ControlOptions
                  key={control.kind}
                  control={control}
                  agent={agent}
                  accounts={accounts}
                  now={now}
                  value={valueOf(control)}
                  onBack={() => setPane(null)}
                  onPick={(value) => {
                    onPickControl(control.kind, value);
                    setPane(null);
                  }}
                />
              ))
          )}
        </Pop>
      )}
    </div>
  );
}

function Row({ label, value, onOpen }: { label: string; value?: string; onOpen: () => void }) {
  return (
    <button
      onClick={onOpen}
      className="flex w-full shrink-0 items-center gap-2.5 rounded-md px-2.5 py-2 text-left transition-colors hover:bg-raise"
    >
      <span className="min-w-0 flex-1 truncate text-ui text-bone">{label}</span>
      <span className="min-w-0 shrink truncate text-ui text-mute">{value ?? ""}</span>
      <ChevronRight className="h-3.5 w-3.5 shrink-0 text-mute" strokeWidth={2} />
    </button>
  );
}

function AgentOption({
  agent,
  label,
  chosen,
  onPick,
}: {
  agent: Agent;
  label: string;
  chosen: boolean;
  onPick: () => void;
}) {
  return (
    <button
      onClick={onPick}
      className="flex w-full items-center gap-2.5 rounded-md px-2.5 py-2 text-left transition-colors hover:bg-raise"
    >
      <Check
        className={`h-3.5 w-3.5 shrink-0 ${chosen ? "text-bone" : "text-transparent"}`}
        strokeWidth={2}
      />
      <AgentMark agent={agent} size={15} className="shrink-0 text-dim" />
      <span className="min-w-0 flex-1 truncate text-ui text-bone">{label}</span>
    </button>
  );
}

function Back({ label, onBack }: { label: string; onBack: () => void }) {
  return (
    <button
      onClick={onBack}
      className="flex w-full shrink-0 items-center gap-1.5 rounded-md px-2 py-2 text-left transition-colors hover:bg-raise"
    >
      <ChevronLeft className="h-3.5 w-3.5 shrink-0 text-mute" strokeWidth={2} />
      <span className="text-meta text-mute">{label}</span>
    </button>
  );
}

/**
 * Whose account this runs on — one row shape, the same one the on-limit
 * chain and the plan menu use.
 *
 * A plan reads the same wherever it is compared: mark, name, binding window
 * and reset, fixed-width readout. The list used to be a name and whether it
 * was the default, because the data was narrowed away before it got here.
 */
export function AccountOptions({
  accounts,
  agent,
  accountId,
  now,
  onBack,
  onPick,
}: {
  accounts: Plan[];
  agent: Agent;
  accountId: string;
  now: number;
  onBack: () => void;
  onPick: (id: string) => void;
}) {
  return (
    /* Pinned header, scrolling rows, bounded pane — the same shape as every
       other pane in this picker. A connection list grows with the number of
       accounts somebody holds. */
    <div className="flex min-h-0 flex-col" data-testid="account-menu">
      <Back label={CONNECTION} onBack={onBack} />
      <div className={`scroll-slim min-h-0 overflow-y-auto ${PANE}`}>
      {/* **In the order they came, not one worked out here.** This is a
          picker and not a chain: there is no session yet to ask what would
          be tried next, and a list sorted by a local guess at the sweep's
          ranking is the mirror this feature spent three commits deleting.
          The split into targets and exclusions is the server's `switchable`,
          read rather than derived. */}
      {canTarget(accounts).map((a) => (
        <PlanRow
          key={a.id}
          account={a}
          now={now}
          testPrefix="account-row"
          inUse={a.id === accountId}
          tick={a.id === accountId}
          tag={a.isDefault ? COPY.menu.isDefault : undefined}
          onPick={() => onPick(a.id)}
        />
      ))}
      {/* The rows below the rule stay clickable: the pane says what Smart
          would do, and picking one of these is a thing a person may do and
          Smart may not. */}
      <ExcludedGroup
        plans={cannotTarget(accounts)}
        now={now}
        testPrefix="account-row"
        onPick={(a) => onPick(a.id)}
      />
      </div>
    </div>
  );
}
