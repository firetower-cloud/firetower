/**
 * Where the limit policy lives, said on every surface under the workspace.
 *
 * **One value, one owner.** `docs/delegation.md` rules out the alternative in
 * one sentence — *a field is a commitment or a question, never a default that
 * something else may quietly outrank* — so a sub-workspace, a team, a profile
 * and a spawned child have no setting of their own. They show the
 * workspace's, name where it comes from, and carry no control.
 *
 * That is also the answer to wanting one unified view of this. With
 * inheritance there would have to be a tree, because a lead cannot visit nine
 * rows to find the one that diverged. With one value there is nothing to
 * diverge: a tree would draw the same answer at every node, so a sentence on
 * each row is the whole of it.
 */
import { Badge } from "~/components/ui";
import { COPY } from "./copy";
import { modeSaid, type LimitMode } from "./rules";

/**
 * Which surface this row is on. The workspace's is the only editable one.
 *
 * **There is no `subworkspace`.** The prototype's table drew a row for one
 * and the product has no such object — what `styles.css` calls
 * sub-workspaces is the team rail, agents under a manager *inside* one
 * workspace, which `child` already covers. A row for a concept that does not
 * exist sends a reader looking for the object it implies.
 */
export type Level = "workspace" | "team" | "profile" | "child";

export function LimitSettingRow({
  level,
  mode,
  /** The saved selection's name, when the set in force has one. */
  selectionName,
  plans,
  /** The workspace the value comes from. Absent where there is not one. */
  workspace,
  glyph,
  onChange,
}: {
  level: Level;
  mode: LimitMode;
  selectionName?: string | null;
  plans: number;
  workspace?: string;
  glyph?: React.ReactNode;
  /** Only ever passed on the workspace row. */
  onChange?: () => void;
}) {
  const where = selectionName ?? COPY.settings.plans(plans);
  const value = COPY.settings.value(modeSaid(mode), where);

  if (level === "workspace") {
    return (
      <div className="r" data-testid="setting-row-workspace">
        {glyph && <span className="g">{glyph}</span>}
        <span className="tx">
          <b>{COPY.settings.row}</b>
          <s>{COPY.settings.sub(modeSaid(mode), where, !!selectionName, plans)}</s>
        </span>
        {onChange && (
          <button type="button" className="btn plain sm" data-testid="setting-change-workspace" onClick={onChange}>
            {COPY.settings.change}
          </button>
        )}
      </div>
    );
  }

  /* Everything under it. No control, and a sentence saying where to go —
     naming the workspace where there is one, and saying which workspace
     where there is not. A team and a profile are not under any one
     workspace; they run in whichever one spawns them. */
  return (
    <div className="r sub" data-testid={`setting-row-${level}`}>
      <span className="tx">
        <b>{COPY.settings.row}</b>
        <s>{workspace ? COPY.settings.from(workspace) : COPY.settings.onProfile}</s>
      </span>
      {/* Drawn only where the value is actually known. A profile opened from
          Configuration has no workspace in hand, and a badge guessing at one
          would be the quiet outranking this design exists to prevent. */}
      {workspace && <Badge>{value}</Badge>}
    </div>
  );
}
