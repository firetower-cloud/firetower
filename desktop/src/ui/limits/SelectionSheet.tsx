/**
 * Which plans this can use — where the boundary is set.
 *
 * The scenario it exists for: a freelancer with three subscriptions per
 * client, where work for one must never land on the other's plan. The
 * selection is the only thing that guarantees that.
 *
 * **Ticking is the consent, and the sheet says so once.** That is what lets
 * Smart move without asking — the decision was made here, deliberately, in
 * advance — and it is why nothing outside the ticks is reached for, even when
 * everything inside them is spent. So a tick takes effect the moment it is
 * made: there is no Save step for the ticks themselves, and `Save these
 * plans` does one other thing entirely, which is remember this set under a
 * name you can come back to.
 *
 * ## There is no noun for this, deliberately
 *
 * Pool, group, set and scope were all tried and rejected: *group* already
 * means repositories and workspaces here, *scope* already means a limit
 * window on `Limit.scope`, and the other two are engineering words a
 * freelancer would not use. Every surface phrases it as a relationship
 * instead — *which plans this can use*, *only the plans you ticked are
 * offered*. The saved thing is just its name.
 */
import { useState } from "react";
import { X } from "lucide-react";
import { AGENT_LABEL } from "~/components/AgentMark";
import { IconButton } from "~/components/ui";
import type { Agent } from "~/api/generated/model";
import { overlay } from "~/ui/overlay";
import { useNow } from "~/ui/clock";
import { PlanRow } from "./PlanRow";
import { COPY } from "./copy";
import { toggled, type Plan } from "./rules";
import { selectionName, type SavedSelection } from "~/api/limit-policy";

export function SelectionSheet({
  accounts,
  selection,
  selections,
  onClose,
  onTick,
  onSave,
  onUseSaved,
  nameable = true,
}: {
  /** Every plan this person could tick — not only the ones already in force. */
  accounts: Plan[];
  /** The account ids in force, right now. */
  selection: string[];
  /** The sets that have been given a name, for this workspace. */
  selections: SavedSelection[];
  onClose: () => void;
  /** Called on every tick. What is in force changes immediately. */
  onTick: (selection: string[]) => void;
  /** Remember the ticked set. The name is optional. */
  onSave: (name: string) => void;
  onUseSaved: (accountIds: string[]) => void;
  /**
   * Whether this set can be given a name.
   *
   * False on the new-workspace bar: the set being edited *is* the remembered
   * default, and a saved selection belongs to the workspace it was saved in
   * rather than to a person's habit. Naming one here would be a second kind
   * of saved thing with nowhere to live.
   */
  nameable?: boolean;
}) {
  const now = useNow();
  const [name, setName] = useState("");
  const ticked = new Set(selection);

  /* Grouped by provider, because that is how somebody holds them: "my Claude
     plans" and "my Codex plan", not one flat list of six names. */
  const providers = [...new Set(accounts.map((a) => a.kind))];

  /* Which saved set is in force, if any. `All plans` is not saved anywhere —
     it is the state of having ticked everything, named so it can be reached
     in one press rather than six. */
  const matches = (ids: string[]) =>
    ids.length === selection.length && ids.every((id) => ticked.has(id));
  const active = accounts.length > 0 && matches(accounts.map((a) => a.id))
    ? "all"
    : (selections.find((s) => matches(s.accountIds))?.id ?? null);

  /* A tick is in force the moment it is made. There is no draft here to
     diverge from what the server holds. */
  const toggle = (id: string) => onTick(toggled(selection, id));

  const sheet = (
    <div className="veil scroll-slim" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <div
        className="sheet2"
        data-testid="selection-sheet"
        onMouseDown={(e) => e.stopPropagation()}
        onKeyDown={(e) => e.key === "Escape" && onClose()}
      >
        <div className="sh-head">
          <h2>{COPY.selection.title}</h2>
          <IconButton of={X} label={COPY.selection.close} onClick={onClose} />
        </div>

        <div className="sh-body">
          <div className="px-2.5 pt-0.5 pb-2.5">
            {/* Saved sets as a row of names. Could be `Segmented`; it is not,
                because the count varies and a track with seven knobs is not a
                segmented control. */}
            {(selections.length > 0 || accounts.length > 0) && (
              <div className="where2">
                {/* A set saved without a name is still a set, and the count
                    is what it has instead. `id` is absent only on the way
                    *in*, so a saved one always has one. */}
                {selections.map((s) => (
                  <button
                    key={s.id}
                    type="button"
                    aria-pressed={s.id === active}
                    data-testid={`selection-name-${s.id}`}
                    onClick={() => onUseSaved(s.accountIds)}
                  >
                    {selectionName(s, s.accountIds.length)}
                  </button>
                ))}
                <button
                  type="button"
                  aria-pressed={active === "all"}
                  data-testid="selection-name-all"
                  onClick={() => onUseSaved(accounts.map((a) => a.id))}
                >
                  {COPY.selection.all}
                </button>
              </div>
            )}
            {/* Said once. It is the whole reason the ticks are the consent. */}
            <p className="mt-2.5 text-meta text-dim">{COPY.selection.helper}</p>
          </div>

          {providers.map((kind) => (
            <div key={kind}>
              <div className="gsub">{AGENT_LABEL[kind as Agent] ?? kind}</div>
              {accounts
                .filter((a) => a.kind === kind)
                .map((a) => (
                  <PlanRow
                    key={a.id}
                    account={a}
                    now={now}
                    testPrefix="selection-plan"
                    tick={ticked.has(a.id)}
                    onPick={() => toggle(a.id)}
                  />
                ))}
            </div>
          ))}
        </div>

        <div className="sh-foot">
          {/* With nothing ticked, work cannot start — and the sheet is where
              that has to be said, because it is the only place it can be
              undone. */}
          <span className="where" data-testid="selection-empty-note">
            {selection.length === 0
              ? COPY.selection.empty
              : COPY.selection.ticked(selection.length, accounts.length)}
          </span>
          {nameable && (
            <>
              <input
                value={name}
                onChange={(e) => setName(e.target.value)}
                aria-label={COPY.selection.nameLabel}
                placeholder={COPY.selection.namePlaceholder}
                className="h-8 w-[11rem] rounded-lg bg-overlay px-2.5 text-ui text-bone placeholder:text-mute focus:outline-none"
                data-testid="selection-name-field"
              />
              {/* Not a Save for the ticks — those are already in force. This
                  remembers the set, and naming it is optional. */}
              <button
                type="button"
                className="btn plain sm disabled:opacity-50"
                disabled={selection.length === 0}
                onClick={() => {
                  onSave(name.trim());
                  setName("");
                }}
                data-testid="selection-save"
              >
                {COPY.selection.save}
              </button>
            </>
          )}
        </div>
      </div>
    </div>
  );

  /* On the body, for the reason `~/ui/overlay` gives: a backdrop that stops
     at the rail reads as a panel that failed to open rather than a sheet. */
  return overlay(sheet);
}
