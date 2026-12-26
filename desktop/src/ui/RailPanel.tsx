/**
 * The 252px panel beside the rail: one destination's working surface.
 *
 * Half of what `Rail.tsx` used to be. The old rail was one column doing three
 * jobs — navigation, the workspace list, and the configuration index — and
 * swapped wholesale between them. This is the second job, per destination: a
 * few sub-destinations, then the live things you actually have.
 *
 * **It previews, when collapsed.** Pointing at a rail icon, or giving it focus,
 * floats this in with that destination's contents without navigating;
 * pressing it commits. An open panel is left alone. So the panel is often
 * showing somewhere you are *not*, which is the point — looking into a
 * destination without leaving the one you are in.
 *
 * **A row is a name and one timestamp.** No branch, no repository, no machine,
 * no state. All of those used to be here and made every row a paragraph; what
 * matters enough to be in a row has to earn the space against the name, and
 * otherwise belongs in the thing the row opens.
 *
 * **What is left of it is three indexes of pages that index themselves.** The
 * configuration panes went to the Settings menu and the workspace tree went
 * into the rail; Tasks, Artifacts and Schedules are what remain, and each of
 * them is a shorter copy of the page it points at.
 */
import { Fragment, useEffect, useMemo, useRef, useState } from "react";
import {
  ChevronDown,
  ChevronRight,
  CircleSlash2,
  Clock,
  FileClock,
  FolderGit2,
  Layers,
  Plus,
  Inbox,
  Pencil,
  Search,
  Shapes,
  Ticket,
  UserRound,
  type LucideIcon,
} from "lucide-react";
import { Icon } from "~/components/ui";
import { BeatMark } from "~/components/BeatMark";
import { useListProjects } from "~/api/generated/projects/projects";
import type { Project } from "~/api/generated/model";
import { Pop } from "~/ui/Pop";
import { ProjectPanel } from "~/ui/projects/ProjectChip";
import { COPY } from "~/ui/projects/copy";
import { assign } from "~/ui/projects/assign";
import { byActivity, joinableBy, latestIn } from "~/ui/projects/scope";
import { useListArtifacts } from "~/api/generated/artifacts/artifacts";
import { useAllRuns, useListSchedules } from "~/api/generated/schedules/schedules";
import type { Schedule } from "~/api/generated/model";
import { useMe } from "~/api/generated/auth/auth";
import { elapsed, minutesSince, needsYou } from "~/api/view";
import { childrenElsewhere, doing, flat, group, isChild, placeBeat, rowLabel, type Repositories, type Workspace } from "~/api/workspaces";
import { useDirectories, useSessions } from "~/data";
import { isPersonal, rootOf } from "~/filing";
import { advertisedKey } from "~/installed-app";
import { navigate, usePathname } from "~/shims/next-navigation";
import { useStart } from "~/start";
import { useNow } from "~/ui/clock";
import { type Surface } from "~/ui/destinations";
import { ContextMenu, useMenu } from "~/ui/ContextMenu";
import { usePrompt } from "~/ui/Confirm";
import { useEndWorkspace } from "~/ui/end";
import { useQueryClient } from "@tanstack/react-query";
import { getListSessionsQueryKey, renameSession } from "~/api/generated/sessions/sessions";

export function RailPanel({ at, stale }: {
  at: Exclude<Surface, "home" | "new">;
  /** This Firetower is not answering. The rows stay with what was last known
   *  on them, dimmed — a list that empties itself reads as work being lost. */
  stale: boolean;
}) {
  return (
    <aside
      /* Named, because "the aside" is ambiguous — Configuration panes have
         their own, and a check looking for *this* one was finding those.
         Both names: `data-rail-panel` is what the app's own queries use, and
         `rail-panel` is what §01 calls it. */
      data-rail-panel=""
      data-testid="rail-panel"
      /* The 8px between the panel and the sheet is the panel's: the sheet has
         no margin of its own. */
      className="mr-2 flex w-(--panel) shrink-0 flex-col overflow-hidden"
    >
      <div className={`flex min-h-0 flex-1 flex-col ${stale ? "stale" : ""}`}>
        <Contents at={at} stale={stale} />
      </div>
    </aside>
  );
}

/**
 * What the head of each panel is called.
 *
 * **It held four more.** Customize, Repositories, Machines and Organisation
 * were destinations with indexes in this panel, and the Settings page's own
 * sixteen-row menu has taken all four — so what is left here is the
 * destinations that are still in the rail, plus the Dashboard. This file goes
 * with them.
 */
const PANEL_NAME: Record<Exclude<Surface, "home" | "new">, string> = {
  tasks: "Tasks",
  artifacts: "Artifacts",
  schedules: "Schedules",
};

function Contents({ at, stale }: { at: Exclude<Surface, "home" | "new">; stale: boolean }) {
  const path = usePathname();
  return (
    <>
      <Head name={PANEL_NAME[at]} />
      <Scroll>
        {at === "tasks" && (
          <>
            <Row label="Everything" icon={Inbox} on={path === "/tasks"} to="/tasks" />
            {/* The one narrowing worth a place in the rail. It is the same
                filter the page carries, reachable from the index rather than
                only from the row of pills on the screen you are already on. */}
            <Row label="Assigned to you" icon={UserRound} on={path.startsWith("/tasks/mine")} to="/tasks/mine" />
            <Label>Where work comes from</Label>
            <Row label="Trackers" icon={Ticket} on={path.startsWith("/configuration/trackers")} to="/configuration/trackers" />
          </>
        )}
        {at === "artifacts" && <Artifacts />}
        {at === "schedules" && <Schedules path={path} />}
        {/* **Four indexes used to be here and are the Settings page's now.**
            Customize's four panes, Repositories' three, Machines' one and
            Organisation's seven were hand-written lists, per destination, in
            this file — the second table `config/panes.ts` names as the reason
            the index and the menu could disagree without anything failing.
            The Settings menu is the rendering of `PANES`, so there is one
            table and a pane listed in it has a row by construction. */}
      </Scroll>
    </>
  );
}

/* ── The other destinations ──────────────────────────────────────────────── */

/**
 * Recent artifacts, by name.
 *
 * No poster here, deliberately. A poster is 84 × 52 and earns its place in a
 * list row that is 64px tall; this row is 34px of chrome, and a thumbnail at
 * that size says less than the name does. The grid is where you browse.
 */
function Artifacts() {
  const { data } = useListArtifacts();
  useNow();
  const recent = (data ?? []).slice(0, 8);
  return (
    <>
      <Row label="All artifacts" icon={Shapes} on to="/artifacts" />
      {recent.length > 0 && (
        <>
          <Label>Recent</Label>
          {recent.map((a) => (
            <button key={a.id} onClick={() => navigate(`/artifacts/${a.id}`)} className="prow">
              <span className="min-w-0 flex-1 truncate">{a.title}</span>
              <span className="shrink-0 text-meta tabular-nums text-dim">
                {elapsed(minutesSince(a.updatedAt))}
              </span>
            </button>
          ))}
        </>
      )}
    </>
  );
}

/**
 * Schedules.
 *
 * Three rows, then three sections. **No segmented control**: the two scopes
 * are rows here rather than a switch, because a switch would say the page
 * stays put and it does not — *All runs* is its own page.
 *
 * *Waiting for you* is where a proposal is announced, and it is the only
 * place one is. There is no dot on the rail glyph and there will not be: the
 * rail says where you can go, and what wants you is said in the panel beside
 * it, which previews from any destination.
 */
function Schedules({ path }: { path: string }) {
  const { data } = useListSchedules();
  useNow();
  const everything = data ?? [];
  const waiting = everything.filter(
    (s) => (s.made.byAgent && !s.approvedAt) || (!s.active && !!s.pausedReason),
  );
  const mine = everything.filter((s) => !waiting.includes(s));
  const runs = useAllRuns({ limit: 5 });
  const onRuns = path.startsWith("/schedules/runs");

  return (
    <>
      <Row label="All schedules" icon={Clock} on={path === "/schedules"} to="/schedules" />
      <Row label="All runs" icon={FileClock} on={onRuns} to="/schedules/runs" />
      {/* **No New schedule here.** It was the same action twice: *All
          schedules* is one row above it and carries the button. Two rows in
          this panel, then the sections. */}
      {waiting.length > 0 && (
        <>
          <Label>Waiting for you</Label>
          {waiting.map((s) => (
            <ScheduleRow key={s.id} schedule={s} on={path.endsWith(s.id)} />
          ))}
        </>
      )}
      {mine.length > 0 && (
        <>
          <Label>Your schedules</Label>
          {mine.map((s) => (
            <ScheduleRow key={s.id} schedule={s} on={path.endsWith(s.id)} />
          ))}
        </>
      )}
      {(runs.data ?? []).length > 0 && (
        <>
          <Label>Recent runs</Label>
          {(runs.data ?? []).map((r) => (
            <button key={r.id} onClick={() => navigate("/schedules/runs")} className="prow">
              <span className="min-w-0 flex-1 truncate">{r.scheduleName}</span>
              <span className="shrink-0 text-meta tabular-nums text-dim">
                {elapsed(minutesSince(r.fireAt))}
              </span>
            </button>
          ))}
        </>
      )}
    </>
  );
}

/**
 * One schedule, in the panel.
 *
 * **The mark here is the schedule's own state**, not its last run's: there is
 * no column beside it to say what the mark refers to. On the list there is a
 * *Last run* column, so the mark there is the outcome.
 */
function ScheduleRow({ schedule, on }: { schedule: Schedule; on: boolean }) {
  return (
    <button
      onClick={() => navigate(`/schedules/${schedule.id}`)}
      aria-current={on}
      className="prow"
      title={schedule.name}
    >
      <span className="grid w-[17px] shrink-0 place-items-center">
        {schedule.made.byAgent && !schedule.approvedAt ? (
          <span className="dot" title="waiting for you to turn it on" />
        ) : !schedule.active ? (
          <Icon of={CircleSlash2} size={14} className="text-dim" aria-label="off" />
        ) : (
          <Icon of={Clock} size={14} className="text-dim" aria-label="on" />
        )}
      </span>
      <span className="min-w-0 flex-1 truncate">{schedule.name}</span>
      <span className="shrink-0 text-meta tabular-nums text-dim">
        {schedule.active ? whenNext(schedule) : "off"}
      </span>
    </button>
  );
}

/** The next run, short enough for a 252px panel. */
function whenNext(schedule: Schedule): string {
  const at = schedule.triggers[0]?.nextFireAt;
  if (!at) return "—";
  const mins = Math.round((Date.parse(at) - Date.now()) / 60_000);
  if (!Number.isFinite(mins)) return "—";
  if (mins <= 0) return "due";
  return `in ${elapsed(mins)}`;
}

/* ── The pieces every panel is made of ───────────────────────────────────── */

/**
 * The head of a panel: its name, and the one glyph left on it.
 *
 * **The collapse has gone, in both its directions.** It was the pair of
 * glyphs that pinned and unpinned the panel, and the panel has no collapsed
 * state now — `Rail.tsx` carries that argument. What is left is the palette,
 * which is a door rather than a width control.
 */
function Head({ name }: { name: string }) {
  return (
    <div className="rhead flex h-[38px] shrink-0 items-center gap-0.5 pr-2 pl-3.5">
      <span className="min-w-0 flex-1 truncate text-ui font-mid text-bone">{name}</span>
      {/* **Find anything, from the panel.** The drawing puts it here in every
          destination's panel — the palette was reachable only by the key,
          which is the one way an affordance can be present and invisible at
          the same time. */}
      <Glyph
        of={Search}
        label="Find anything"
        hint={advertisedKey("K")}
        onPick={() => window.dispatchEvent(new CustomEvent("firetower:palette"))}
      />
    </div>
  );
}

function Glyph({ of, label, hint, onPick }: { of: LucideIcon; label: string; hint?: string; onPick: () => void }) {
  return (
    <button
      onClick={onPick}
      title={hint ? `${label}  ${hint}` : label}
      aria-label={label}
      className="grid h-7 w-7 shrink-0 place-items-center rounded-md text-mute transition-colors hover:bg-raise hover:text-text"
    >
      <Icon of={of} size={14} />
    </button>
  );
}

function Scroll({ children }: { children: React.ReactNode }) {
  return <div className="scroll-slim min-h-0 flex-1 overflow-y-auto px-2 pb-4">{children}</div>;
}

/** A section label is a sentence, not an instrument-panel legend. */
function Label({ children }: { children: React.ReactNode }) {
  return <p className="px-2 pt-4 pb-1 text-meta text-dim first:pt-1">{children}</p>;
}

function Row({ label, icon, on, to }: { label: string; icon: LucideIcon; on: boolean; to: string }) {
  return (
    <button onClick={() => navigate(to)} aria-current={on} className="prow">
      <span className={`grid w-[17px] shrink-0 place-items-center ${on ? "text-bone" : "text-dim"}`}>
        <Icon of={icon} size={14} />
      </span>
      <span className="min-w-0 flex-1 truncate">{label}</span>
    </button>
  );
}
