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
import { AgentMark, AGENT_LABEL } from "~/components/AgentMark";
import { useNow } from "~/ui/clock";
import { ExcludedGroup, PlanRow } from "~/ui/limits/PlanRow";
import { COPY } from "~/ui/limits/copy";
import { cannotTarget, canTarget, modelReach, rankOrder, type Plan } from "~/ui/limits/rules";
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
  const [pane, setPane] = useState<Pane>(null);
  const now = useNow();

  useEffect(() => {
    if (!open) return;
    const key = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      e.stopPropagation();
      if (pane) setPane(null);
      else setOpen(false);
    };
    window.addEventListener("keydown", key);
    return () => window.removeEventListener("keydown", key);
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
    <div className="relative">
      <button
        onClick={() => (open ? shut() : setOpen(true))}
        title={`${name}${model ? ` · ${model.label}` : ""}${effort ? ` · ${effort.label}` : ""}`}
        className="control max-w-[22rem] shrink-0 overflow-hidden text-mute hover:bg-raise hover:text-bone"
      >
        <AgentMark agent={agent} size={12} className="shrink-0" />
        <span className="truncate">{model ? model.label : name}</span>
        {effort && <span className="shrink-0 truncate text-dim">· {effort.label}</span>}
        <ChevronDown className="h-3 w-3 shrink-0" strokeWidth={2} />
      </button>

      {open && (
        <>
          <button className="catcher z-20" onClick={shut} />
          <div className="scroll-slim absolute bottom-full left-0 z-30 mb-1.5 max-h-[min(26rem,60vh)] w-[18rem] overflow-y-auto overflow-x-hidden rounded-lg border border-line lift p-1 shadow-(--shadow-float)">
            {pane === null ? (
              <>
                {agentLocked ? (
                  <div className="flex items-center gap-2 px-2.5 pt-1.5 pb-2">
                    <AgentMark agent={agent} size={11} className="shrink-0 text-mute" />
                    <span className="truncate text-meta text-mute">{name} · set by the profile</span>
                  </div>
                ) : (
                  <Row label="Agent" value={name} onOpen={() => setPane("agent")} />
                )}
                {accounts.length > 0 && (
                  <Row label="Account" value={account?.name} onOpen={() => setPane("account")} />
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
              <div>
                <Back label="Agent" onBack={() => setPane(null)} />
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
          </div>
        </>
      )}
    </div>
  );
}

function Row({ label, value, onOpen }: { label: string; value?: string; onOpen: () => void }) {
  return (
    <button
      onClick={onOpen}
      className="flex w-full items-center gap-2.5 rounded-md px-2.5 py-2 text-left transition-colors hover:bg-raise"
    >
      <span className="min-w-0 flex-1 truncate text-ui text-bone">{label}</span>
      <span className="min-w-0 shrink truncate text-ui text-mute">{value ?? ""}</span>
      <ChevronRight className="h-3.5 w-3.5 shrink-0 text-mute" strokeWidth={2} />
    </button>
  );
}

function Option({
  label,
  note,
  tone,
  testId,
  chosen,
  onPick,
}: {
  label: string;
  note?: string;
  /** A colour on the note, for the two bands that mean something. */
  tone?: string;
  testId?: string;
  chosen: boolean;
  onPick: () => void;
}) {
  return (
    <button
      onClick={onPick}
      data-testid={testId}
      className="flex w-full items-start gap-2.5 rounded-md px-2.5 py-2 text-left transition-colors hover:bg-raise"
    >
      <Check
        className={`mt-0.5 h-3.5 w-3.5 shrink-0 ${chosen ? "text-bone" : "text-transparent"}`}
        strokeWidth={2}
      />
      <span className="min-w-0">
        {/* **A model no plan can serve is still clickable.** Greying it out
            is how an interface says you are being withheld from, which this
            codebase has already decided against — the sentence under it says
            what will happen, which is more use than a disabled row. */}
        <span className="block truncate text-ui text-bone">{label}</span>
        {note && <span className={`block text-meta ${tone ?? "text-mute"}`}>{note}</span>}
      </span>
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
      className="flex w-full items-center gap-1.5 rounded-md px-2 py-2 text-left transition-colors hover:bg-raise"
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
    <div data-testid="account-menu">
      <Back label={COPY.accounts.back} onBack={onBack} />
      {rankOrder(canTarget(accounts), agent, now).map((a) => (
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
        plans={rankOrder(cannotTarget(accounts), agent, now)}
        now={now}
        testPrefix="account-row"
        onPick={(a) => onPick(a.id)}
      />
    </div>
  );
}

/**
 * One of the agent's own settings, and — for the model — what choosing it
 * will cost.
 *
 * The reach line is computed **once for the pane**, not once per row: every
 * model here is this engine's, and allowance is metered per plan and per
 * window rather than per model. Two models on one provider showing different
 * figures would be a number nobody measured.
 */
export function ControlOptions({
  control,
  agent,
  accounts,
  now,
  value,
  onBack,
  onPick,
}: {
  control: Control;
  agent: Agent;
  accounts: Plan[];
  now: number;
  value?: string;
  onBack: () => void;
  onPick: (value: string) => void;
}) {
  const reach =
    control.kind === "model" ? modelReach(agent, AGENT_LABEL[agent] ?? agent, accounts, now) : null;
  return (
    <div data-testid={control.kind === "model" ? "model-menu" : undefined}>
      <Back label={control.fallback} onBack={onBack} />
      {control.choices.map((c) => (
        <Option
          key={c.value}
          label={c.label}
          note={reach?.note ?? c.note ?? undefined}
          /* Colour only where it means something. A row of three sage notes
             is three signals spent on "this is fine", which is not news. */
          tone={reach?.tone === "amber" || reach?.tone === "brick" ? `text-${reach.tone}` : undefined}
          testId={control.kind === "model" ? `model-row-${c.value}` : undefined}
          chosen={c.value === value}
          onPick={() => onPick(c.value)}
        />
      ))}
    </div>
  );
}
