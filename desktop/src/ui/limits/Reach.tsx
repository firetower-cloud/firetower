/**
 * What this surface is editing, and how far a change to it reaches.
 *
 * **Not limit-specific.** A profile opened from a team's drawer is still the
 * profile, and editing it there changes it everywhere that profile is used —
 * `AgentTeams.tsx` renders the whole `ProfileForm` inside the drawer, so a
 * change made in one team's panel silently lands in every other team holding
 * that profile. This is one row saying so.
 *
 * It belongs anywhere shared content can be opened from a borrowed place: a
 * skill edited from a workspace, a profile edited from a team. It is cheap,
 * and it is most of what *a coherent and unified way to see this* turns out
 * to be asking for — the product is not confusing because the settings are
 * scattered, it is confusing because a surface does not say what it is
 * editing.
 */
import { useState } from "react";
import { Info } from "lucide-react";
import { COPY } from "./copy";

export function ReachLine({
  profile,
  /** Every team holding this profile, by name. */
  teams,
}: {
  profile: string;
  teams: string[];
}) {
  const [showing, setShowing] = useState(false);
  return (
    <>
      <div className="reach" data-testid="reach-line">
        <Info className="h-3.5 w-3.5 shrink-0" strokeWidth={1.5} />
        {/* **The sentence comes from `copy.ts`, not from here.** It was
            inlined, so the module had a `reach.many` nothing called and the
            screen had a count the Copy table spells out as a word — two
            sources for one line, which is how the next mismatch happens. The
            bold on the name went with the inlining; one verbatim source is
            worth more than one emphasis. */}
        <span>
          {teams.length <= 1 ? COPY.reach.one(profile) : COPY.reach.many(profile, teams.length)}
        </span>
        {teams.length > 1 && (
          <button
            type="button"
            className="go"
            data-testid="reach-where"
            aria-expanded={showing}
            onClick={() => setShowing((was) => !was)}
          >
            {COPY.reach.where}
          </button>
        )}
      </div>
      {/* The names, which are the answer to "where" and are data rather than
          a second sentence about it. */}
      {showing && (
        <p className="mt-1.5 px-3 text-meta text-mute" data-testid="reach-teams">
          {teams.join(", ")}
        </p>
      )}
    </>
  );
}
