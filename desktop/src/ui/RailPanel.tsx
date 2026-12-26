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
 */
import { Fragment, useEffect, useMemo, useRef, useState } from "react";
import {
  ArrowUpRight,
  Blocks,
  ChartNoAxesColumn,
  CreditCard,
  ChevronDown,
  ChevronRight,
  CircleSlash2,
  Clock,
  FileClock,
  FolderGit2,
  FolderOpen,
  Layers,
  Plus,
  GitBranch,
  Inbox,
  KeyRound,
  Monitor,
  Network,
  PanelLeft,
  PanelLeftClose,
  Pencil,
  Puzzle,
  Server,
  Search,
  Settings2,
  Shapes,
  Ticket,
  CircleAlert,
  UserRound,
  UsersRound,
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
import { deploymentMode, panesFor } from "~/ui/config/organisation";
import { groupOf } from "~/ui/config/panes";
import { elapsed, minutesSince, needsYou } from "~/api/view";
import { childrenElsewhere, doing, flat, group, isChild, placeBeat, rowLabel, type Repositories, type Workspace } from "~/api/workspaces";
import { useDirectories, useHosts, useRepos, useSessions, useSkills } from "~/data";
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

/**
 * Whether the panel is pinned open, and the one control that changes it.
 *
 * **Both directions, carried together, because the head draws whichever one
 * is not already true.** It used to be a bare `onCollapse`, which is the only
 * half a pinned panel needs — and a browser has no title bar to hold the
 * other half, so an unpinned panel could be reopened by `⌘\` and by nothing a
 * pointer could reach. See `~/ui/Titlebar`.
 */
export type Pin = { pinned: boolean; set: (pinned: boolean) => void };

export function RailPanel({
  at,
  floating,
  stale,
  pin,
  onEnter,
  onLeave,
}: {
  at: Surface;
  /** Over the sheet rather than beside it: the panel is collapsed and this is
   *  a preview, so it floats rather than pushing the page sideways. */
  floating: boolean;
  /** This Firetower is not answering. The rows stay with what was last known
   *  on them, dimmed — a list that empties itself reads as work being lost. */
  stale: boolean;
  pin: Pin;
  onEnter: () => void;
  onLeave: () => void;
}) {
  return (
    <aside
      /* Named, because "the aside" is ambiguous — Configuration panes have
         their own, and a check looking for *this* one was finding those.
         Both names: `data-rail-panel` is what the app's own queries use, and
         `rail-panel` is what §01 calls it. */
      data-rail-panel=""
      data-testid="rail-panel"
      onMouseEnter={onEnter}
      onMouseLeave={onLeave}
      onFocusCapture={onEnter}
      /* Pinned, the 8px between the panel and the sheet is the panel's: the
         sheet has no margin of its own, so that with the panel collapsed it
         sits the rail's 8px from the icons and no more. See `--rail`. */
      className={
        floating
          ? "panel-float absolute top-0 bottom-3 left-(--rail) z-20 flex w-(--panel) flex-col overflow-hidden"
          : "mr-2 flex w-(--panel) shrink-0 flex-col overflow-hidden"
      }
    >
      <div className={`flex min-h-0 flex-1 flex-col ${stale ? "stale" : ""}`}>
        <Contents at={at} stale={stale} pin={pin} />
      </div>
    </aside>
  );
}

/**
 * What the head of each panel is called.
 *
 * **Written here rather than read off `DESTINATIONS`, because four of these
 * stopped being destinations.** Customize, Repositories, Machines and
 * Organisation are Settings panes now and the rail points at none of them; the
 * panel still draws their indexes until the Settings menu takes them, so it has
 * to be able to name them. The four labels are the ones they have always had,
 * copied once, and they go with this file.
 */
const PANEL_NAME: Record<Surface, string> = {
  home: "Workspaces",
  new: "Workspaces",
  tasks: "Tasks",
  artifacts: "Artifacts",
  schedules: "Schedules",
  customize: "Customize",
  repos: "Repositories",
  machines: "Machines",
  organisation: "Organisation",
};

function Contents({ at, stale, pin }: { at: Surface; stale: boolean; pin: Pin }) {
  const path = usePathname();
  /* **The composer shares the Dashboard's panel**, which is what it has always
     shown: `/new` answered `home` while Dashboard was a destination, and it is
     a destination of its own now. The surface either address opens is the list
     of what is running, so both arrive here. */
  if (at === "home" || at === "new") return <Workspaces stale={stale} pin={pin} />;
  return (
    <>
      <Head name={PANEL_NAME[at]} pin={pin} />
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
        {at === "customize" && <Customize />}
        {at === "repos" && <Repositories />}
        {at === "machines" && <Machines />}
        {at === "organisation" && <Organisation path={path} />}
        {/* **Settings' panes and Updates' two rows used to be here.** They
            were the panels of the two doors below the rail's rule, and both
            doors have gone. Settings' index went into the page it indexed for
            a while and then stopped existing with it: its panes left one at a
            time, and the last of them — the Vault — is `Organisation`'s above,
            which is the only panel that lists it. Updates' two rows were a
            *What is running* that was always current and a *Past runs* that
            went to the same address, so there was never an index there to
            relocate, and it is a row in the profile menu now. */}
      </Scroll>
    </>
  );
}

/** Which configuration pane a path is on, for the rows that mark themselves. */
const pane = (path: string) => path.split("/").filter(Boolean)[1] ?? "";

/* ── The Dashboard's panel: what is running ──────────────────────────────── */

/**
 * The list the old rail was mostly made of, at one level instead of three.
 *
 * It used to be grouped by repository inside two sections, with a tally per
 * group and a branch, a machine and three agent marks on every row. The split
 * that survives is the one that answers a question somebody actually asks —
 * is this mine or did somebody share it — and even that is only drawn when
 * there is something in it.
 */
/**
 * How a workspace is grouped in the panel. One answer, kept, because it is a
 * preference and asking again every launch is the same complaint that got the
 * rail's collapsed state persisted.
 *
 * State here rather than a module with watchers, because the segment below is
 * the only thing that sets it. It was briefly a module, for a *View all* on
 * the home that would have put the panel in Status — and that control was
 * withdrawn, because opening a panel that is usually already open is a button
 * that does nothing. The abstraction went with it.
 */
const BY_KEY = "firetower.workspaces-by";
type By = "project" | "status" | "repo";
const BANDINGS: By[] = ["project", "status", "repo"];
const heldBy = (): By => {
  try {
    const held = window.localStorage.getItem(BY_KEY);
    return BANDINGS.find((b) => b === held) ?? "status";
  } catch {
    return "status";
  }
};

/**
 * Whether the one-time move to Project banding has happened.
 *
 * **The key is not bumped, and the difference matters.** `BY_KEY` has been
 * persisted for as long as the switch has existed, so anybody who has ever
 * touched it has `status` or `repo` stored — a value chosen in a world where
 * Project did not exist, and therefore not a choice *against* it. Left alone,
 * the Project default would reach only people who never used the switch,
 * which is the opposite of who it should reach.
 *
 * A key bump looks like the fix and is not: it fires on **app load**, when the
 * person may still have no projects. They would be reset to `status`, then
 * make their first project and still see nothing change — which is precisely
 * the failure this exists to prevent — and somebody who never uses projects
 * would lose a deliberate preference for nothing.
 *
 * So the trigger is the event that actually matters: the first render with at
 * least one project. Once. Any choice made after that is respected forever,
 * because the flag is already set.
 */
const APPLIED_KEY = "firetower.projectsBandingApplied";

/**
 * Whether to move this person to Project banding now, and the mark that it has
 * happened.
 *
 * **Exported because the rule is the thing worth testing**, and it is worth
 * testing in all three of its states: somebody with no projects, somebody
 * meeting their first one, and somebody who has already been moved and whose
 * later choice has to stick. `null` means leave everything alone.
 *
 * Marking and returning are one step on purpose. Two steps is a window where
 * the move happens and the mark does not, which is the same as never marking:
 * it would fire again on the next render and overwrite a choice.
 */
export function moveToProjectBanding(projects: number): By | null {
  let applied = false;
  try {
    applied = window.localStorage.getItem(APPLIED_KEY) === "1";
  } catch {
    /* No storage is a browser that cannot remember anything, which means it
       cannot remember having been migrated either. Treating that as "already
       applied" leaves the person on `status` forever; treating it as "not yet"
       moves them to Project on every load, which is the same as having no
       preference — which is what they have. */
  }
  if (projects === 0 || applied) return null;
  try {
    window.localStorage.setItem(APPLIED_KEY, "1");
  } catch {
    /* Nothing to mark and nothing to remember. The banding still moves, which
       is the half that matters now. */
  }
  return "project";
}

/**
 * Which groups are shut, by project id.
 *
 * **A4's companion.** Collapsing is the whole point of the rail model, so
 * re-expanding on every load defeats it. It is a view preference and not a
 * fact about the organisation, so it stays on the client and never goes to
 * the server — one person's folded rail is nobody else's business.
 */
const SHUT_KEY = "firetower.projects-collapsed";
const heldShut = (): Record<string, true> => {
  try {
    const held = window.localStorage.getItem(SHUT_KEY);
    return held ? (JSON.parse(held) as Record<string, true>) : {};
  } catch {
    return {};
  }
};

/**
 * What a workspace is doing, as a band.
 *
 * **Three, not the drawing's four.** The drawing bands on a `BEAT` rollup —
 * *Needs you*, *Working*, *Done*, *Broken* — and says in its own Spec that
 * the rollup does not exist yet. It does not: `doing()` is what there is, and
 * its `waiting` spans `NeedsYou`, `HandedBack` *and* `Failed`, because
 * `NEEDS_YOU` is all three. So a finished workspace and a failed one both
 * report *waiting*, not *idle*.
 *
 * That is why these are named for what `doing()` can honestly say. All three
 * of those statuses really are waiting on you — one stopped to ask, one gave
 * it back, one died and will not go on — so **"Waiting on you"** is true of
 * the band. Splitting it into the drawing's three needs `beatOfPlace()`, and
 * that is a product decision rather than a wiring one.
 */
const BANDS: { of: ReturnType<typeof doing>; says: string }[] = [
  { of: "waiting", says: "Waiting on you" },
  { of: "working", says: "Working" },
  { of: "idle", says: "Idle" },
];
const BAND_ORDER = { waiting: 0, working: 1, idle: 2 } as const;
/* Worst first, within whatever grouping is on. The band is still `doing()`'s,
   so the bands stay contiguous; inside one, the beat decides — which is what
   makes the dots run ember, brick, sage rather than interleaving.

   **`placeBeat` is main's, and it is better than the `beatOfPlace` written
   here.** Both roll a place's runs up to one `Beat`; main's also walks one
   hop into the workspaces those runs started, because a child with a
   workspace of its own is hidden from this panel and belongs under its lead.
   Its precedence is blocked › working › broken › done rather than broken
   first — ember is spent on being stuck and on nothing else. Taken whole on
   the merge; the duplicate is gone. */
const BEAT_ORDER = { blocked: 0, working: 1, broken: 2, done: 3, over: 4 } as const;
const worstFirst = (every: Workspace[]) => (a: Workspace, b: Workspace) =>
  BAND_ORDER[doing(a)] - BAND_ORDER[doing(b)] ||
  BEAT_ORDER[placeBeat(a, every)] - BEAT_ORDER[placeBeat(b, every)];

/* **Every row carries a dot, in both modes.** The design had none in Status
   mode — on the argument that the band heading already says *Needs you* —
   and a capped one in Repository mode. The user has seen it rendered both
   ways and overruled both: a panel where one row of three has a mark reads
   as *missing*, not as restraint.

   Each dot takes its own row's tone from `BEAT_TONE`, so the mark says which
   of the three kinds of waiting a row is: ember blocked, slate working, sage
   done, brick broken. Under a band reading *Waiting on you* that is more
   than the heading says, not a repeat of it.

   This breaches the three-ember budget on a busy screen — four waiting rows
   are four ember dots — and that is accepted, by the person the budget was
   for. `design-rules.mjs` exempts this panel and keeps counting everywhere
   else. */

function Workspaces({ stale, pin }: { stale: boolean; pin: Pin }) {
  const path = usePathname();
  const start = useStart();
  /* The row is the way in either way; the keycap is only drawn where the key
     is actually listened for. See `~/installed-app`. */
  const newKey = advertisedKey("N");
  const { data: sessions, loading, error } = useSessions();
  const me = useMe();
  const [by, setBy] = useState<By>(heldBy);
  const projects = useListProjects().data ?? [];
  const [shut, setShut] = useState<Record<string, true>>(heldShut);
  /* The ages are read off the clock, so this has to be told the clock moved —
     nothing else re-renders a workspace that is quietly working. */
  useNow();

  const pick = (next: By) => {
    setBy(next);
    try {
      window.localStorage.setItem(BY_KEY, next);
    } catch {
      /* it applies now; it just does not survive a restart */
    }
  };

  const fold = (project: string) => {
    setShut((held) => {
      const next = { ...held };
      if (next[project]) delete next[project];
      else next[project] = true;
      try {
        window.localStorage.setItem(SHUT_KEY, JSON.stringify(next));
      } catch {
        /* it applies now; it just does not survive a restart */
      }
      return next;
    });
  };

  /* **R13 — the migration fires on the first render with a project**, not on
     app load. See `APPLIED_KEY`. Once, and then never again whatever the
     person chooses afterwards. */
  useEffect(() => {
    const next = moveToProjectBanding(projects.length);
    if (next) pick(next);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [projects.length]);

  const { mine, theirs, every } = useMemo(() => {
    const running = sessions.filter((s) => s.status !== "Ended");
    const ownBy = group(running.filter((s) => isPersonal(s.path, me.data?.user)));
    const sharedBy = group(running.filter((s) => !isPersonal(s.path, me.data?.user)));
    /* A child spawned in its own workspace lives under its lead in the
       Overview tab, not as a row of its own here. */
    const everyPlace = [...flat(ownBy), ...flat(sharedBy)];
    const topOnly = (p: Workspace) => !isChild(p, everyPlace);
    /* **Both shapes, from one grouping.** Status mode wants them flat;
       Repository mode wants the repository `group()` already knows, which
       `Workspace` itself does not carry. */
    const both = (by: Repositories) => ({
      flat: flat(by).filter(topOnly),
      byRepo: by.groups
        .map(([repo, places]) => [repo, places.filter(topOnly)] as [string, Workspace[]])
        .filter(([, places]) => places.length > 0),
    });
    return { mine: both(ownBy), theirs: both(sharedBy), every: everyPlace };
  }, [sessions, me.data?.user]);

  const nothing = mine.flat.length === 0 && theirs.flat.length === 0;

  /* **What is actually drawn, which is not always what is stored.** Somebody
     who was in Project banding and then deleted their last project has a
     stored value with nothing behind it; falling back to `status` is what
     keeps the promise that a panel with no projects is the panel that ships
     today. The stored choice is left alone, so making a project again
     restores it. */
  const banding: By = by === "project" && projects.length === 0 ? "status" : by;

  /* **A project holds what it holds, wherever that is filed.** A project in
     a directory holds workspaces that are the directory's, so they arrive in
     `theirs` — reading only `mine` drew a project that is not empty as empty,
     with no chevron, which is the one thing an empty group is supposed to
     mean. `projectId` is already absent on a workspace whose project this
     person cannot see, so this cannot group under a name they were not told
     exists. */
  const ungrouped = (p: Workspace) => p.runs.every((r) => !r.projectId);
  const inAProject = (p: Workspace, id: string) => p.runs.some((r) => r.projectId === id);
  const everyone = [...mine.flat, ...theirs.flat];
  const loose = mine.flat.filter(ungrouped);
  /* What is left of the shared band once its grouped rows are drawn above —
     the same subtraction `loose` makes for your own, and the reason there is
     no row in two places. */
  const sharedLoose = theirs.flat.filter(ungrouped);

  return (
    <>
      <Head name="Workspaces" pin={pin} />
      {/* **Its own row.** The header already carries a name, a search and a
          collapse at 252px, and `Repository` is the longest realistic label —
          a fourth thing on that line is what overlapped the title. This
          switch is on the Workspaces panel and nowhere else: it is the one
          panel whose set is big and heterogeneous enough for a second
          grouping to pay for itself. */}
      {!nothing && (
        <div className="pswitch">
          <span className="seg2" role="group" aria-label="Group workspaces by" data-testid="rail-switch">
            {/* **Three mutually exclusive bandings, not two plus a
                structure.** Grouping by status *instead of* by project is a
                coherent thing to want — it is what "what is waiting on me,
                across everything" looks like — so Project joins the switch
                rather than replacing it. Taking the switch away once somebody
                makes their first project would remove a control they already
                had as a side effect of an unrelated act, which is the rail
                becoming a mode.

                At zero projects the switch is exactly what ships today: two
                options, and Project **absent** rather than inert. An option
                that cannot do anything is the same defect in a smaller
                shape. */}
            {(projects.length > 0
              ? ([["project", "Project"], ["status", "Status"], ["repo", "Repository"]] as const)
              : ([["status", "Status"], ["repo", "Repository"]] as const)
            ).map(([id, says]) => (
              <button
                key={id}
                onClick={() => pick(id)}
                aria-pressed={banding === id}
                data-testid={`rail-by-${id}`}
              >
                {says}
              </button>
            ))}
          </span>
        </div>
      )}
      <Scroll>
        <button onClick={() => start()} className="prow" data-testid="panel-new-workspace">
          <span className="grid w-[17px] shrink-0 place-items-center text-mute">
            <Icon of={Pencil} size={14} />
          </span>
          <span className="min-w-0 flex-1 truncate text-bone">New workspace</span>
          {newKey && <span className="shrink-0 text-micro text-mute">{newKey}</span>}
        </button>

        {loading && <p className="px-2.5 py-1 text-ui text-mute">Loading…</p>}
        {/* **Never brick.** Brick means something failed, and a Firetower
            behind a VPN that is off has not failed — it is not there, which
            the memo expects to be the common case. The rows above and below
            stay with what was last known on them. */}
        {stale ? (
          <p className="px-2.5 py-1 text-meta text-mute">Can’t reach it — showing what was last known.</p>
        ) : (
          error && <p className="px-2.5 py-1 text-meta text-brick">{error}</p>
        )}

        {banding === "project" ? (
          <>
            {/* The way to the list page, and the second way to make one.
                One quiet line that is also a door — the composer's selector
                is where a first project is discovered, and this is where the
                ones you have are navigated. */}
            <div className="pband seam" data-testid="rail-projects-seam">
              <button
                onClick={() => navigate("/projects")}
                className="lk"
                data-testid="panel-projects-link"
              >
                {COPY.page.title}
              </button>
              <i />
              <button
                onClick={() => navigate("/projects/new")}
                aria-label={COPY.page.new}
                title={COPY.page.new}
                className="gly"
                data-testid="panel-new-project"
              >
                <Icon of={Plus} size={14} />
              </button>
            </div>
            {byActivity(projects, latestIn(every)).map((project) => (
              <Group
                key={project.id}
                project={project}
                held={everyone.filter((p) => inAProject(p, project.id))}
                every={every}
                shut={!!shut[project.id]}
                onFold={() => fold(project.id)}
                path={path}
              />
            ))}
            <div className="pband seam" data-testid="rail-ungrouped-seam">
              <span>{COPY.rail.ungrouped}</span>
              <i />
            </div>
            {loose.length > 0 ? (
              <Listing
                places={{ flat: loose, byRepo: [] }}
                every={every}
                by="flat"
                path={path}
              />
            ) : (
              <p className="pquiet">Nothing here.</p>
            )}
            {sharedLoose.length > 0 && (
              <>
                <Label>Shared with you</Label>
                {/* **What is left, not everything.** A shared workspace in a
                    project is drawn in that project's group above, so this
                    band is the shared ones that are in none — the same thing
                    the ungrouped seam is for your own. Listing all of them
                    here as well would draw a row twice.

                    Flat, and never nested inside a project: the grouping is
                    the project's, and a second level of banding inside this
                    one is a different feature with its own argument. */}
                <Listing
                  places={{ flat: sharedLoose, byRepo: [] }}
                  every={every}
                  by="flat"
                  path={path}
                />
              </>
            )}
          </>
        ) : (
          <>
            {mine.flat.length > 0 && (
              <Listing places={mine} every={every} by={banding} path={path} />
            )}

            {theirs.flat.length > 0 && (
              <>
                <Label>Shared with you</Label>
                <Listing places={theirs} every={every} by={banding} path={path} />
              </>
            )}
          </>
        )}
      </Scroll>
    </>
  );
}

/**
 * The rows, banded.
 *
 * **Flat and ordered, not grouped into sections.** One hairline and a word
 * where the band turns. A grouped list reorders under the pointer — the row
 * you reached for jumps to another section the moment its state changes.
 */
function Listing({
  places,
  every,
  by,
  path,
}: {
  places: { flat: Workspace[]; byRepo: [string, Workspace[]][] };
  /** Every place there is — `placeBeat` reads one hop past what is drawn. */
  every: Workspace[];
  /**
   * `flat` is the fourth shape and is not a banding anybody can choose: it is
   * a run of rows with no heading at all, for the two places that already have
   * one — under a project's own head, and under *Not in a project*. Banding a
   * dozen rows inside a group would be two levels of grouping, which is a
   * different feature with its own argument to make.
   */
  by: By | "flat";
  path: string;
}) {
  if (by === "repo") {
    return (
      <>
        {places.byRepo.map(([repo, held]) => (
          <Fragment key={repo}>
            <div className="prepo">
              <Icon of={FolderGit2} size={14} />
              <span>{repo}</span>
              <span className="n">{held.length}</span>
            </div>
            {[...held]
              .sort(worstFirst(every))
              .map((place) => (
                <Place key={place.id} place={place} places={held} every={every} on={path === `/sessions/${place.id}`} />
              ))}
          </Fragment>
        ))}
      </>
    );
  }

  const sorted = [...places.flat].sort(worstFirst(every));
  let last: string | null = null;
  return (
    <>
      {sorted.map((place) => {
        const band = doing(place);
        const turn = by !== "flat" && band !== last;
        last = band;
        const n = sorted.filter((p) => doing(p) === band).length;
        return (
          <Fragment key={place.id}>
            {turn && (
              <div className="pband">
                <span>{BANDS.find((b) => b.of === band)?.says}</span>
                <i />
                <span className="n">{n}</span>
              </div>
            )}
            <Place place={place} places={sorted} every={every} on={path === `/sessions/${place.id}`} />
          </Fragment>
        );
      })}
    </>
  );
}

/**
 * One project, as a collapsible group.
 *
 * Chevron, glyph, name, then the count — and, collapsed, the worst mark
 * inside it. **Collapsing a project must never hide an agent waiting on
 * you.** Because the rows underneath are gone the mark *replaces* them rather
 * than adding to them, so the ember budget comes out even or better, which is
 * what `STYLE.md` requires of anything that spends it.
 *
 * An empty project still appears, with one row that opens it. You make a
 * project first and fill it after; one that vanished until it had something
 * in it would be baffling at exactly the moment somebody had just made it.
 */
function Group({
  project,
  held,
  every,
  shut,
  onFold,
  path,
}: {
  project: Project;
  held: Workspace[];
  every: Workspace[];
  shut: boolean;
  onFold: () => void;
  path: string;
}) {
  const sorted = [...held].sort(worstFirst(every));
  const empty = sorted.length === 0;
  /* The worst thing inside, for the mark a shut group wears. `placeBeat` is
     the same rollup the rows use, so the mark on the head and the mark on the
     row it stands for are the same alphabet. */
  const worst = sorted.length > 0 ? placeBeat(sorted[0], every) : null;

  return (
    <>
      {/* **Two targets, because the head answers two questions.** The name
          is the project and opens it; the chevron is the rows underneath and
          folds them. One button doing both meant reaching for the project and
          getting a fold.

          A project holding nothing has nothing to unfold, so it has no
          chevron at all — the promise of something underneath is one it
          cannot keep. Nested buttons are not allowed, so the row is a div
          with two of them rather than a button containing one. */}
      <div className="pgroup" data-testid={`rail-group-${project.id}`}>
        {empty ? (
          <span className="chev" aria-hidden />
        ) : (
          <button
            type="button"
            onClick={onFold}
            aria-expanded={!shut}
            aria-label={shut ? COPY.rail.unfold(project.name) : COPY.rail.fold(project.name)}
            title={shut ? COPY.rail.unfold(project.name) : COPY.rail.fold(project.name)}
            className="chev"
            data-testid={`rail-group-${project.id}-fold`}
          >
            <Icon of={shut ? ChevronRight : ChevronDown} size={14} />
          </button>
        )}
        <button
          type="button"
          onClick={() => navigate(`/projects/${project.id}`)}
          title={project.name}
          className="pgopen"
          data-testid={`rail-group-${project.id}-open`}
        >
          <span className="gly">
            <Icon of={Layers} size={14} />
          </span>
          <span className="nm">{project.name}</span>
          {shut && worst && worst !== "done" && (
            <span className="rollup" data-testid={`rail-group-${project.id}-mark`}>
              <BeatMark beat={worst} />
            </span>
          )}
          <span className="n">{sorted.length}</span>
        </button>
      </div>
      {!shut && !empty && (
        <div className="pkids" data-testid={`rail-group-${project.id}-rows`}>
          {(
            sorted.map((place) => (
              <Place
                key={place.id}
                place={place}
                places={sorted}
                every={every}
                on={path === `/sessions/${place.id}`}
              />
            ))
          )}
        </div>
      )}
    </>
  );
}

/**
 * One workspace: its name, and how long it has been going.
 *
 * A place that is waiting on you is said with **weight and the brightest text
 * tier**, never with a second ember dot. The Dashboard beside this already has
 * the dot, and the rule the whole design turns on is that ember is rare — six
 * of a thing that means "the one loud thing" is none of them.
 */
function Place({ place, places, every, on }: { place: Workspace; places: Workspace[]; every: Workspace[]; on: boolean }) {
  const hot = place.runs.some(needsYou);
  const beat = placeBeat(place, every);
  const menu = useMenu<null>();
  const prompt = usePrompt();
  const endWorkspace = useEndWorkspace();
  const cache = useQueryClient();
  /* **Which project this belongs with, and the panel that changes it.** The
     panel opens from the row rather than at the pointer: a card that appears
     under the cursor leaves nothing on screen saying which workspace it is
     about. `RowMenu` makes the same argument about `ContextMenu`. */
  const row = useRef<HTMLButtonElement>(null);
  const [picking, setPicking] = useState(false);
  const [trouble, setTrouble] = useState<string | null>(null);
  const projects = useListProjects().data ?? [];
  const inProject = projects.find((p) => place.runs.some((r) => r.projectId === p.id)) ?? null;
  /* **Only what the server will take.** A workspace may only join a project
     under its own permission root, so one filed in a directory is offered
     none of your personal projects rather than all of them and a 400. The
     rule is `joinableBy`'s, which the project page's `AddWorkspaces` reads
     from the other end — one rule, not a second opinion. */
  const joinable = joinableBy(projects, String(place.runs[0].path));
  /* Whose projects those are, for the heading. A workspace filed in Backend
     is offered Backend's and not yours, and the panel says which rather than
     refusing afterwards. `null` is your own space, which is most of them. */
  const directories = useDirectories().data ?? [];
  const inDirectory =
    directories.find((d) => d.slug === rootOf(String(place.runs[0].path))[1])?.name ?? null;

  const file = (project: string | null) =>
    assign(place.runs[0].id, project, setTrouble, () =>
      cache.invalidateQueries({ queryKey: getListSessionsQueryKey() }),
    );

  /* **`mayWrite`, not `maySpeak`.** `Chat.tsx` separates them: `mayWrite` is
     *the place* — may I work in this workspace at all — and `maySpeak` is
     *this conversation*, true only for whoever started it, because the agent
     runs on their subscription and pushes with their token. Renaming and
     ending are facts about the place.

     `!== false` rather than `=== true`: a control plane older than this app
     sends neither, and reading absence as "you may only watch" takes every
     control from the person whose work it is.

     Asked of the runs rather than of `runs[0]`, which is whichever one
     `group()` sorted first and not the place — the mistake main spent two
     commits undoing. */
  const mayAct = place.runs.some((r) => r.mayWrite !== false);

  const rename = async () => {
    const name = await prompt({ title: "Rename this workspace", initial: place.name, placeholder: "A name", action: "Rename" });
    if (!name || name === place.name) return;
    await renameSession(place.id, { name });
    await cache.invalidateQueries({ queryKey: getListSessionsQueryKey() });
  };

  return (
    <>
    {/* **A row you may not act on gets no menu**, rather than a menu with
        dead entries in it. The only item that would survive the gate is
        *Open*, which left-clicking already does. */}
    {menu.open && (
      <ContextMenu
        at={menu.open.at}
        onClose={menu.close}
        testId="ws-menu"
        items={[
          { label: "Open", onPick: () => navigate(`/sessions/${place.id}`) },
          { label: "Rename…", onPick: () => void rename() },
          "-",
          /* **What it belongs with, in its own band.** There is no directory
             entry here and there never was: who can reach a workspace is the
             location chip's question, and it is asked on the toolbar, in
             mono, on the right. These two are a different question. */
          inProject
            ? {
                label: COPY.workspace.move,
                testId: "ws-menu-move-project",
                onPick: () => setPicking(true),
              }
            : {
                label: COPY.workspace.add,
                testId: "ws-menu-add-project",
                onPick: () => setPicking(true),
              },
          ...(inProject
            ? [
                {
                  label: COPY.workspace.takeOut(inProject.name),
                  testId: "ws-menu-take-out",
                  onPick: () => void file(null),
                } as const,
              ]
            : []),
          "-",
          /* No second question. `ui/end.ts` already confirms, and builds its
             body out of `sessionWork` — the uncommitted files, the unpushed
             commits, how many agents stop. Asking again here would be the
             same question in worse words. */
          {
            label: "End workspace",
            tone: "danger" as const,
            onPick: () =>
              void endWorkspace(place, childrenElsewhere(place, every)).then(
                ({ ended }) => ended && on && navigate("/"),
              ),
          },
        ]}
      />
    )}
    {picking && row.current && (
      <Pop anchor={row.current} onClose={() => setPicking(false)} width={288}>
        <ProjectPanel
          as="project-picker"
          projects={joinable}
          scope={rootOf(String(place.runs[0].path))[0] === "d" ? inDirectory : null}
          /* What was scoped away, so an empty list can say which of the two
             empty it is: none made yet, or none that may hold this one. */
          owned={projects.length}
          chosen={inProject}
          onPick={(p) => {
            setPicking(false);
            void file(p?.id ?? null);
          }}
          onNew={() => {
            setPicking(false);
            navigate("/projects/new");
          }}
        />
      </Pop>
    )}
    <button
      ref={row}
      onClick={() => navigate(`/sessions/${place.id}`)}
      onContextMenu={mayAct ? (e) => menu.show(e, null) : undefined}
      aria-current={on}
      title={hot ? `${place.name} — waiting on you` : place.name}
      className="prow"
      data-testid={`ws-row-${place.id}`}
    >
      {/* **One alphabet, and not for tidiness.** This drew its own `.wdot`:
          one circle in four tones, which is hue alone. Simulated, three of
          the four states collapse — a protanope in light reads *needs you*
          against *done* at 1.07:1 and against *broken* at 1.14:1; a
          deuteranope in dark reads *working* against *done* at 1.00:1, which
          is the same mark. The pair that collapses hardest is an agent
          waiting on you against one that has finished.

          The shaped set survives 1.00:1 because the shapes differ. It costs
          7px of label width — see `.prow .mk` — and that is the whole bill. */}
      <span className="mk">
        <BeatMark beat={beat} />
      </span>
      <span className={`min-w-0 flex-1 truncate ${hot ? "font-medium text-bone" : ""}`}>
        {rowLabel(place, places)}
      </span>
      <span className={`shrink-0 tabular-nums ${hot ? "text-text" : "text-dim"} text-meta`}>
        {elapsed(minutesSince(place.runs[0].createdAt))}
      </span>
    </button>
    {/* **What the server said, under the row it was said about.** The project
        page draws its refusal the same way and in the same words; the rail
        used to draw nothing at all, which is a menu that closes and a
        workspace that did not move. */}
    {trouble && <p className="px-2.5 py-1 text-meta text-brick">{trouble}</p>}
    </>
  );
}

/* ── The other destinations ──────────────────────────────────────────────── */

function Customize() {
  const path = usePathname();
  const skills = useSkills();
  /* The quick list under Skills is skills. A plugin lands under Plugins, and
     a name appearing in both columns is the thing that makes somebody think
     there are two of it. */
  const lone = skills.data.filter((s) => s.kind !== "plugin");
  return (
    <>
      {/* **One entry, both words.** Somebody scanning for "Skills" and
          somebody scanning for "MCP" are looking for the same page, and two
          rows into one list meant a highlight that was wrong as soon as you
          changed the filter. The skill editor still answers at
          the library; there is no second pane and no editor to reach. */}
      <Row
        label="Skills & MCP"
        icon={Puzzle}
        on={pane(path) === "plugins"}
        to="/configuration/plugins"
      />
      <Row label="Agent profiles" icon={UsersRound} on={pane(path) === "roles"} to="/configuration/roles" />
      {/* Directly after Agent profiles: a profile is what an agent is, and a
          team is where it sits and who is under it. */}
      <Row label="Agent teams" icon={Network} on={pane(path) === "agent-teams"} to="/configuration/agent-teams" />
      <Row label="Agents" icon={Blocks} on={pane(path) === "agents"} to="/configuration/agents" />
      {/* **No shortcut list here any more.** It navigated to
          `/configuration/skills/<id>`, a pane that no longer exists, and it
          listed only lone skills — half the library, chosen by a storage
          detail nobody outside this file knows about. The library itself is
          one press away and lists everything. */}
    </>
  );
}

/**
 * Organisation's panes.
 *
 * **An index and nothing under it**, which is the one place this panel differs
 * from Customize's: there is no *your people* run of rows beneath, because the
 * list of people is the pane and repeating its first eight here would be the
 * same list twice on one screen.
 *
 * **And no counts, which the drawing had.** The sketch puts `14`, `5` and `6`
 * beside the three rows, and the number beside People cannot be got without
 * the administrators-only user list — so drawing it would make a member's rail
 * panel fire the one request a member is forbidden, on every destination hover,
 * to render a number. That is the ⌘8 trap in miniature, and it is the reason
 * the counts are not here. `Configuration.tsx` already refuses counts in an
 * index for the cheaper version of the same reason: a number beside every row
 * fetches every list to render it.
 *
 * **The last row is listed by a rule, not by a condition written here.**
 * `panesFor` answers which panes this person has on this deployment, and the
 * property that matters is the one it protects rather than the row it adds:
 * the list is never empty, for any role on any deployment, so hiding the
 * deployment pane never makes the destination itself conditional. A member
 * hovering ⌘8 sees the same panes they have always had.
 *
 * **And the Vault is among the ungated ones, which is new.** It was Settings'
 * last pane, reached from a profile-menu row that said *Settings* and opened
 * one screen about secrets; the row has gone and this panel is the Vault's
 * only index, so it is listed here for every role on every deployment.
 * Gating it the way the deployment pane is gated would not make it unlisted,
 * it would make it unreachable.
 */
function Organisation({ path }: { path: string }) {
  /* Already answered for every screen in this window — the gate reads it — so
     asking here costs nothing, and asking it here rather than threading a role
     down from `Rail` keeps the rule next to the rows it decides. */
  const me = useMe({ query: { staleTime: 60_000 } });
  const glyph: Record<string, LucideIcon> = {
    people: UserRound,
    teams: UsersRound,
    directories: FolderOpen,
    usage: ChartNoAxesColumn,
    /* A card, which is what the pane is about and what `Change card` already
       draws beside a declined payment. */
    billing: CreditCard,
    /* The same key the Vault draws on every row of its own page, so the way
       in and the thing it opens are marked alike. */
    vault: KeyRound,
    server: Settings2,
  };
  const panes = panesFor(deploymentMode(), me.data?.user, me.data);

  /* **The headings come from `PANES` and are not written here.** There were
     four of them hand-placed by pane name — *What you pay* over billing,
     *Credentials* over the vault — which made the grouping two facts in two
     files: reordering the index moved the rows and left the headings behind
     them. `groupOf` is the one answer, and a heading is drawn where the
     group turns rather than where a name was anticipated. */
  let last: string | null = null;

  return (
    <>
      {panes.map((p) => {
        const group = groupOf(p.at);
        const turn = group !== last;
        last = group;
        return (
          <Fragment key={p.at}>
            {turn && group && <Label>{group}</Label>}
            <Row
              label={p.label}
              icon={glyph[p.at] ?? UserRound}
              on={pane(path) === p.at}
              to={`/configuration/${p.at}`}
            />
          </Fragment>
        );
      })}
    </>
  );
}

function Repositories() {
  const path = usePathname();
  const repos = useRepos();
  return (
    <>
      <Row label="All repositories" icon={FolderGit2} on={pane(path) === "repositories"} to="/configuration/repositories" />
      {/* **A pane is reachable when a panel draws a row for it**, not when it
          appears in `PANES` — see `config/panes.ts`. This is that row. */}
      <Row label="Environments" icon={Layers} on={pane(path) === "environments"} to="/configuration/environments" />
      <Row label="Git hosts" icon={GitBranch} on={pane(path) === "git-hosts"} to="/configuration/git-hosts" />
      {repos.data.length > 0 && (
        <>
          <Label>Checked out</Label>
          {repos.data.slice(0, 10).map((r) => (
            <button key={r.id} onClick={() => navigate(`/configuration/repositories/${r.id}`)} className="prow">
              <span className="min-w-0 flex-1 truncate">{r.slug}</span>
            </button>
          ))}
        </>
      )}
    </>
  );
}

function Machines() {
  const path = usePathname();
  const hosts = useHosts();
  return (
    <>
      <Row label="All machines" icon={Server} on={pane(path) === "machines"} to="/configuration/machines" />
      {hosts.data.length > 0 && (
        <>
          <Label>Yours</Label>
          {hosts.data.map((h) => (
            <button key={h.id} onClick={() => navigate(`/configuration/machines/${h.id}`)} className="prow">
              <span className="grid w-[17px] shrink-0 place-items-center text-mute">
                <Icon of={h.machine === "local" ? Monitor : Server} size={14} />
              </span>
              <span className="min-w-0 flex-1 truncate">{h.name}</span>
              {!h.workerVersion && (
                <span className="shrink-0 text-mute" title="Needs setup">
                  <Icon of={CircleAlert} size={12} />
                </span>
              )}
            </button>
          ))}
        </>
      )}
    </>
  );
}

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

function Head({ name, pin }: { name: string; pin: Pin }) {
  return (
    <div className="rhead flex h-[38px] shrink-0 items-center gap-0.5 pr-2 pl-3.5">
      <span className="min-w-0 flex-1 truncate text-ui font-mid text-bone">{name}</span>
      {/* **Find anything, from the panel.** The drawing puts it here beside
          the collapse, in every destination's panel — the palette was
          reachable only by the key, which is the one way an affordance can be
          present and invisible at the same time. */}
      <Glyph
        of={Search}
        label="Find anything"
        hint={advertisedKey("K")}
        onPick={() => window.dispatchEvent(new CustomEvent("firetower:palette"))}
      />
      {/* **One slot, and it draws the direction you are not already in.**
          Pinned, it closes, which is what it has always done. Collapsed, this
          panel is the preview hovering the rail opened and the only thing
          worth offering is keeping it — so the glyph turns round rather than
          repeating *Hide this panel* at a panel that is already hidden.

          It is the whole of the pointer's way back on a served page, where
          there is no title bar to hold the other half (`~/ui/Titlebar`), and
          it is in the one place somebody with the panel shut is already
          looking. Nothing moves and nothing is covered: the slot is the same
          slot, at the end of the head the collapse was always at. */}
      {pin.pinned ? (
        <Glyph of={PanelLeftClose} label="Hide this panel" hint={advertisedKey("\\")} onPick={() => pin.set(false)} />
      ) : (
        <Glyph of={PanelLeft} label="Keep this panel open" hint={advertisedKey("\\")} onPick={() => pin.set(true)} />
      )}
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
