/**
 * One of the agent's own settings, and — for the model — what choosing it
 * will cost.
 *
 * **One component, because there are two pickers over one question.** The
 * conversation's `AgentPicker` and the start bar's `RunPicker` draw the same
 * list of the same choices, and for a while they drew it differently: the
 * reach line was built into one of them, so *what choosing this model will
 * cost* existed on the screen somebody uses once and not on the screen they
 * use all day. Two implementations of one pane is how that happens, so there
 * is one.
 *
 * The reach line is computed **once for the pane**, not once per row: every
 * model here is this session's engine's, and allowance is metered per plan
 * and per window rather than per model. Two models on one provider showing
 * different numbers would be a number nobody measured.
 */
import { Check, ChevronLeft } from "lucide-react";
import { AGENT_LABEL } from "~/components/AgentMark";
import { modelReach, type Plan } from "~/ui/limits/rules";
import type { Agent, Caution, Choice, Control } from "~/api/generated/model";

/**
 * What a caution looks like — and only one of the two gets a colour.
 *
 * `grants` is the fence coming down, which is brick: the signal this palette
 * already spends on destruction. `neverAsks` deliberately gets **nothing** —
 * it does not widen anything, ember is the one colour that must not be
 * borrowed, and the note under the label already says what happens.
 */
const CAUTION = { grants: "text-brick", neverAsks: undefined } as const;
export const toneOf = (c?: Caution | null) => (c ? CAUTION[c] : undefined);

export function ControlOptions({
  control,
  agent,
  accounts,
  now,
  value,
  disabled = false,
  onBack,
  onPick,
}: {
  control: Control;
  agent: Agent;
  /** The plans this may run on — ticked only. Empty means say nothing. */
  accounts: Plan[];
  now: number;
  value?: string;
  disabled?: boolean;
  onBack: () => void;
  onPick: (value: string) => void;
}) {
  /* Headroom, never runway. Nothing in this product measures a burn rate,
     and an estimate drawn from a rate we do not have is a confident lie
     about the exact number somebody is deciding on. */
  const reach =
    control.kind === "model" && accounts.length
      ? modelReach(agent, AGENT_LABEL[agent] ?? agent, accounts, now)
      : null;

  return (
    <div data-testid={control.kind === "model" ? "model-menu" : undefined}>
      <button
        onClick={onBack}
        className="flex w-full items-center gap-1.5 rounded-md px-2 py-2 text-left transition-colors hover:bg-raise"
      >
        <ChevronLeft className="h-3.5 w-3.5 shrink-0 text-mute" strokeWidth={2} />
        <span className="text-ui text-dim">{control.fallback}</span>
      </button>
      {control.choices.map((c) => (
        <Option
          key={c.value}
          label={c.label}
          /* The agent's own note stays where there is no plan to report on —
             an ACP session, or a list that has not arrived. Something true
             beats nothing, and nothing beats a figure drawn from no plan. */
          note={reach?.note ?? c.note ?? undefined}
          /* Colour only where it means something. A row of sage notes is a
             signal spent on "this is fine", which is not news. */
          tone={
            reach?.tone === "amber" || reach?.tone === "brick"
              ? `text-${reach.tone}`
              : toneOf(c.caution)
          }
          testId={control.kind === "model" ? `model-row-${c.value}` : undefined}
          chosen={c.value === value}
          disabled={disabled}
          onPick={() => onPick(c.value)}
        />
      ))}
    </div>
  );
}

/** One choice on a second pane. The shape the single pickers always had. */
export function Option({
  label,
  note,
  tone,
  testId,
  chosen,
  disabled = false,
  onPick,
}: {
  label: string;
  note?: string;
  tone?: string;
  testId?: string;
  chosen: boolean;
  disabled?: boolean;
  onPick: () => void;
}) {
  return (
    <button
      disabled={disabled}
      data-testid={testId}
      onClick={onPick}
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
            what will happen, which is more use than a row that refuses. */}
        <span className={`block truncate text-ui ${tone ?? "text-bone"}`}>{label}</span>
        {note && <span className={`block text-meta ${tone ?? "text-mute"}`}>{note}</span>}
      </span>
    </button>
  );
}
