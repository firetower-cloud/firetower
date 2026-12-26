/**
 * The projects, and the workspaces in them, in the rail.
 *
 * **Half of what the second panel's Workspaces list was.** It lived in a
 * 252px panel beside a 50px icon rail; the rail is that width now and always
 * open, so the list is in it and there is one surface rather than two.
 *
 * ## Projects group the workspaces, and only projects do
 *
 * The panel carried a three-way switch — Project, Status, Repository — and it
 * is **given up deliberately**. What goes with it is *what is waiting on me
 * across everything*, which the Status banding answered by sorting every
 * workspace by `doing()` regardless of where it was filed. The Dashboard is
 * that answer now, which is why the Dashboard stays reachable and why the
 * organisation row at the top of the rail is its door.
 *
 * `firetower.workspaces-by` and `firetower.projectsBandingApplied` are left in
 * whatever storage they are in. Nothing reads them, and a migration that
 * deletes a key to tidy up is a migration that can only fail.
 *
 * **A row is a name, a mark and one timestamp.** No branch, no repository, no
 * machine. All of those used to be here and made every row a paragraph; what
 * matters enough to be in a row has to earn the space against the name, and
 * otherwise belongs in the thing the row opens.
 */
import { Fragment, useEffect, useRef, useState } from "react";
import { ChevronDown, ChevronRight, Layers } from "lucide-react";
import { useQueryClient } from "@tanstack/react-query";
import { Icon } from "~/components/ui";
import { BeatMark } from "~/components/BeatMark";
import { useListProjects } from "~/api/generated/projects/projects";
import { getListSessionsQueryKey, renameSession } from "~/api/generated/sessions/sessions";
import { useMe } from "~/api/generated/auth/auth";
import type { Project } from "~/api/generated/model";
import { elapsed, minutesSince, needsYou } from "~/api/view";
import { childrenElsewhere, doing, flat, group, isChild, placeBeat, rowLabel, type Workspace } from "~/api/workspaces";
import { useDirectories, useSessions } from "~/data";
import { isPersonal, rootOf } from "~/filing";
import { navigate, usePathname } from "~/shims/next-navigation";
import { useNow } from "~/ui/clock";
import { ContextMenu, useMenu } from "~/ui/ContextMenu";
import { usePrompt } from "~/ui/Confirm";
import { useEndWorkspace } from "~/ui/end";
import { Pop } from "~/ui/Pop";
import { ProjectPanel } from "~/ui/projects/ProjectChip";
import { COPY } from "~/ui/projects/copy";
import { assign } from "~/ui/projects/assign";
import { byActivity, joinableBy, latestIn } from "~/ui/projects/scope";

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
 * Worst first, inside whichever group a row is in.
 *
 * **The band is still `doing()`'s**, even though the bands themselves are not
 * drawn any more: a project's rows read waiting, then working, then idle, and
 * inside one band the beat decides — which is what makes the dots run ember,
 * brick, sage rather than interleaving. The headings went with the switch; the
 * ordering they made visible is the reason the list is readable and stays.
 *
 * `placeBeat` walks one hop into the workspaces a place's runs started,
 * because a child with a workspace of its own is hidden from this tree and
 * belongs under its lead. Its precedence is blocked › working › broken › done
 * rather than broken first — ember is spent on being stuck and on nothing
 * else.
 */
const BAND_ORDER = { waiting: 0, working: 1, idle: 2 } as const;
const BEAT_ORDER = { blocked: 0, working: 1, broken: 2, done: 3, over: 4 } as const;
const worstFirst = (every: Workspace[]) => (a: Workspace, b: Workspace) =>
  BAND_ORDER[doing(a)] - BAND_ORDER[doing(b)] ||
  BEAT_ORDER[placeBeat(a, every)] - BEAT_ORDER[placeBeat(b, every)];


/* **Every row carries a dot.** The design had none under a band heading that
   already said *Needs you*, and a capped one in Repository mode. The user has
   seen it rendered both ways and overruled both: a list where one row of
   three has a mark reads as *missing*, not as restraint.

   Each dot takes its own row's tone from `BEAT_TONE`, so the mark says which
   kind of waiting a row is: ember blocked, slate working, sage done, brick
   broken.

   This breaches the three-ember budget on a busy screen — four waiting rows
   are four ember dots — and that is accepted, by the person the budget was
   for. `design-rules.mjs` exempts this surface and keeps counting everywhere
   else. */

/**
 * The tree: a group per project, then whatever is in no project.
 *
 * **The heading over it is a rail destination and not part of this.**
 * `Projects` is a row in `Rail.tsx`, drawn immediately above these, and it
 * carries the `+` that makes the first one. What is left here is the list.
 *
 * **With nothing in it, it draws nothing.** No band, no sentence about
 * emptiness, no placeholder — the destination row above is the whole of what
 * somebody with no projects and no loose workspaces sees, and it is the way
 * to make one. Every heading in here is conditional on having rows under it,
 * which is one rule rather than three special cases.
 */
export function RailProjects({ stale }: { stale: boolean }) {
  const path = usePathname();
  const { data: sessions, loading, error } = useSessions();
  const me = useMe();
  const projects = useListProjects().data ?? [];
  const [shut, setShut] = useState<Record<string, true>>(heldShut);
  /* The ages are read off the clock, so this has to be told the clock moved —
     nothing else re-renders a workspace that is quietly working. */
  useNow();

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

  const running = sessions.filter((s) => s.status !== "Ended");
  const ownBy = group(running.filter((s) => isPersonal(s.path, me.data?.user)));
  const sharedBy = group(running.filter((s) => !isPersonal(s.path, me.data?.user)));
  /* A child spawned in its own workspace lives under its lead in the Overview
     tab, not as a row of its own here. */
  const every = [...flat(ownBy), ...flat(sharedBy)];
  const topOnly = (p: Workspace) => !isChild(p, every);
  const mine = flat(ownBy).filter(topOnly);
  const theirs = flat(sharedBy).filter(topOnly);

  /* **A project holds what it holds, wherever that is filed.** A project in a
     directory holds workspaces that are the directory's, so they arrive in
     `theirs` — reading only `mine` drew a project that is not empty as empty,
     with no chevron, which is the one thing an empty group is supposed to
     mean. `projectId` is already absent on a workspace whose project this
     person cannot see, so this cannot group under a name they were not told
     exists. */
  const ungrouped = (p: Workspace) => p.runs.every((r) => !r.projectId);
  const inAProject = (p: Workspace, id: string) => p.runs.some((r) => r.projectId === id);
  const everyone = [...mine, ...theirs];
  const loose = mine.filter(ungrouped);
  /* What is left of the shared band once its grouped rows are drawn above —
     the same subtraction `loose` makes for your own, and the reason there is
     no row in two places. */
  const sharedLoose = theirs.filter(ungrouped);

  return (
    <div data-testid="rail-projects" className={stale ? "stale" : ""}>
      {/* **The seam is gone, and both of its controls are the rail's own
          row.** It was a `pband seam` — the word *Projects* with a rule
          through it and an always-lit `+` — and it read as a label over the
          list rather than as a place, which is the thing the owner rejected:
          *"I want a PAGE, a link in the rail like we have a page for
          schedules"*. `Projects` is a destination in `destinations.ts` now and
          `Rail.tsx` draws it, with the `+` on the row. Nothing is lost and
          there is one fewer heading. */}
      {loading && <p className="px-2.5 py-1 text-ui text-mute">Loading…</p>}
      {/* **Never brick.** Brick means something failed, and a Firetower behind
          a VPN that is off has not failed — it is not there, which the memo
          expects to be the common case. The rows above and below stay with
          what was last known on them. */}
      {stale ? (
        <p className="px-2.5 py-1 text-meta text-mute">Can’t reach it — showing what was last known.</p>
      ) : (
        error && <p className="px-2.5 py-1 text-meta text-brick">{error}</p>
      )}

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

      {/* **A heading only when there is something under it, and no sentence
          when there is not.** This drew the band unconditionally and then
          `Nothing here.` beneath it, so somebody with nothing got three
          pieces of chrome stacked over zero rows, two of them labelling the
          emptiness. The owner's words: *"when it's an empty state I don't
          want to show 'Projects' 'Not in a project' 'nothing here'"*.

          The sentence is deleted rather than reworded. A line whose only job
          is to say a list is empty has no job — the empty space already says
          it — and the way to make a first project is the `+` on the Projects
          row above, which is drawn whatever is down here. */}
      {loose.length > 0 && (
        <>
          <div className="pband seam" data-testid="rail-ungrouped-seam">
            <span>{COPY.rail.ungrouped}</span>
            <i />
          </div>
          <Places places={loose} every={every} path={path} />
        </>
      )}

      {sharedLoose.length > 0 && (
        <>
          {/* **What is left, not everything.** A shared workspace in a project
              is drawn in that project's group above, so this band is the
              shared ones that are in none — the same thing the ungrouped seam
              is for your own. Listing all of them here as well would draw a
              row twice. */}
          <div className="pband seam">
            <span>Shared with you</span>
            <i />
          </div>
          <Places places={sharedLoose} every={every} path={path} />
        </>
      )}
    </div>
  );
}

/**
 * A run of rows with no heading at all.
 *
 * It was `Listing`, which could band by `doing()` or by repository as well.
 * Both of those went with the switch; what is left is the shape the two
 * places that already have a heading were always drawn in — under a project's
 * own head, and under *Not in a project*.
 */
function Places({ places, every, path }: { places: Workspace[]; every: Workspace[]; path: string }) {
  return (
    <>
      {[...places]
        .sort(worstFirst(every))
        .map((place) => (
          <Place key={place.id} place={place} places={places} every={every} on={path === `/sessions/${place.id}`} />
        ))}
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
      data-testid={`rail-place-${place.id}`}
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

