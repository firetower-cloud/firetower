/**
 * One project: the workspaces it holds, and nothing else in v1.
 *
 * **Its primary action is a composer, not a button.** In Firetower a
 * workspace is what you get by *starting work*, not a record you fill in
 * first — so the way to put something new in a project is to type into it and
 * send. There is no "New workspace" affordance here: not in the head, not in
 * the blank state. The one that existed elsewhere was a prototype of a dead
 * component.
 *
 * **No project chip on that composer.** The `h1` is the project and the
 * composer is four inches below it; a chip repeating the heading is the
 * heading said twice. Containment does its own job rather than being
 * narrated — see `StartComposer`'s `into`.
 *
 * A head and one named section, which is the shape a later phase's Context
 * lands above without this being rearranged for it.
 */
import { useState } from "react";
import { Layers, Pencil, Trash2, X } from "lucide-react";
import { useQueryClient } from "@tanstack/react-query";
import { IconButton } from "~/components/ui";
import {
  getListProjectsQueryKey,
  useDeleteProject,
  useChangeProject,
  useListProjects,
  useOneProject,
} from "~/api/generated/projects/projects";
import { getListSessionsQueryKey } from "~/api/generated/sessions/sessions";
import { useMe } from "~/api/generated/auth/auth";
import type { Artifact, Project } from "~/api/generated/model";
import { group, type Workspace } from "~/api/workspaces";
import { useProjectArtifacts } from "~/api/generated/artifacts/artifacts";
import { useSessions, trouble, useDirectories, why } from "~/data";
import { assign } from "~/ui/projects/assign";
import { Poster, Recent, TILES, ViewAll } from "~/ui/Home";
import { navigate } from "~/shims/next-navigation";
import { RowMenu } from "~/ui/RowMenu";
import { useConfirm } from "~/ui/Confirm";
import { StartComposer } from "~/ui/StartComposer";
import { WhoCanAccess } from "~/ui/Sharing";
import { Blank, Settling, Trouble } from "~/ui/config/bits";
import { COPY } from "~/ui/projects/copy";
import { ProjectForm } from "~/ui/projects/ProjectForm";
import { useProjectEnvironments, withoutEnvironment } from "~/ui/projects/environment";
import { EnvironmentSection } from "~/ui/config/environments/EnvironmentSection";

export function ProjectPage({ id }: { id: string }) {
  const cache = useQueryClient();
  const confirm = useConfirm();
  const [showAll, setShowAll] = useState(false);
  /* The artifacts section's own, and not `showAll`'s. Two sections with one
     flag between them is one press opening both. */
  const [everyArtifact, setEveryArtifact] = useState(false);
  const me = useMe().data?.user;
  const project = useOneProject(id);
  /* Every project this person can see, so the edit form can say a name is
     taken while they are typing it. One project is not enough to check
     against: the collision is with the *others*. */
  const siblings = useListProjects().data ?? [];
  /* To name the directory this project is in, for the duplicate-name
     sentence the edit form draws. */
  const directories = useDirectories().data;
  const sessions = useSessions();
  /* What this project's workspaces published. The server filters it by each
     artifact's own path, so this is what *this* person could open — being let
     into a project grants nothing over the pages made in it. */
  const artifacts = useProjectArtifacts(id).data ?? [];
  const change = useChangeProject();
  const environments = useProjectEnvironments();
  const remove = useDeleteProject();
  const [editing, setEditing] = useState(false);
  const [trouble_, setTrouble] = useState<string | null>(null);

  const places = group(sessions.data ?? []).groups.flatMap(([, p]) => p);
  const held = places.filter((p) => p.runs.some((r) => r.projectId === id));
  const bad = project.error ? trouble(project.error) : null;

  const refresh = () =>
    Promise.all([
      cache.invalidateQueries({ queryKey: getListProjectsQueryKey() }),
      cache.invalidateQueries({ queryKey: getListSessionsQueryKey() }),
    ]);

  /* One call for both directions, and the same one the rail files through —
     including what it does when the server refuses. See `./assign`. */
  const file = (place: Workspace, into: string | null) =>
    assign(place.runs[0].id, into, setTrouble, refresh);

  const bin = async (it: Project) => {
    const ok = await confirm({
      testId: "project-delete",
      title: COPY.remove.title(it.name),
      body: COPY.remove.body(it.workspaces),
      action: COPY.remove.action,
      tone: "danger",
    });
    if (!ok) return;
    await remove.mutateAsync({ id: it.id });
    await refresh();
    navigate("/projects");
  };

  /* **No head until there is a name to put in it.** `Section` would draw an
     empty `h1` while this loads, and a heading that says nothing is worse
     than a page that has not arrived — the rows are the shape of the rows,
     which is what `Settling` is for. A project that cannot be read is the
     page's own bad answer and replaces the body. */
  if (project.isPending || !project.data) {
    return (
      <div className="scroll-slim h-full overflow-y-auto">
        <div className="pg" data-testid="project-page">
          {project.isPending ? (
            <Settling testId="project-loading" />
          ) : (
            <Trouble
              kind={bad ?? "error"}
              error={project.error ? why(project.error) : null}
              onRetry={() => void project.refetch()}
            />
          )}
        </div>
      </div>
    );
  }

  const it = project.data;

  return (
    /* **The same column Home is drawn in.** A project page is the same
       shape of thing — a heading, the composer, and what there is to go back
       to — so it gets `.home`/`.hcol` rather than a layout of its own. */
    <div className="home" data-testid="project-page" data-project={id}>
      {/* **Pinned to the page, not carried by the column.** What the project
          is belongs in the corner you read first, and what you may do to it
          in the corner the controls live in — the middle is for the composer
          and the work. Absolute, so neither one moves when the column grows
          or shrinks around what the project holds. */}
      <div className="ptop">
        <div className="pg-head">
          <div>
            <h1>{it.name}</h1>
            {it.description && <p className="sub">{it.description}</p>}
          </div>
          <div className="acts">
            {/* **Where it is, and the control that changes it.** The same
                chip the rest of the app wears, opening the same sheet: a
                project is Placed, so it files the way everything else files.

                Filing it hands its workspaces over with it — the directory
                grants them by their own paths, because a project grants
                nothing — and the sheet says so with a count before it
                happens. See `Sharing`'s `holds`. */}
            <span data-testid="project-where">
              <WhoCanAccess
                look="chip"
                kind="project"
                id={it.id}
                path={it.path}
                holds={it.workspaces}
              />
            </span>
            {it.mayWrite && (
              <RowMenu
                testId="project-menu"
                className=""
                label={COPY.menu.label}
                items={[
                  {
                    label: COPY.menu.edit,
                    icon: Pencil,
                    testId: "project-menu-edit",
                    onPick: () => setEditing(true),
                  },
                  "-",
                  {
                    label: COPY.menu.delete,
                    icon: Trash2,
                    tone: "danger",
                    testId: "project-menu-delete",
                    onPick: () => void bin(it),
                  },
                ]}
              />
            )}
          </div>
        </div>
      </div>

      <div className="hcol pmid">
        {/* The page's primary action. `inline` draws only the composer and
            leaves this column to us — R11, including the space above it: the
            head is a heading and its description, and a composer butted
            against them reads as part of the title rather than the thing you
            do next. */}
        <div className="mt-6">
          <StartComposer placement="inline" into={id} testId="project-composer">
            <></>
          </StartComposer>
        </div>

        {trouble_ && <p className="mt-2 text-meta text-brick">{trouble_}</p>}

        {/* **Directly under the composer, and above the work.** It is what the
            thing you are about to press will start with — every session begins
            with this bundle — so it reads in the order it happens. Above
            Workspaces rather than below it for the same reason: the setting
            comes before the sessions it governed. */}
        <EnvironmentSection project={it} environmentId={it.environmentId ?? null} />

        {held.length > 0 && (
          /* **Home's own chips, under this project's word.** Same component,
             same marks, same measurement — a second list that looked almost
             like it is the copy that drifts. `Recent` clips to two rows and
             offers *View all* past that, which is exactly as much as a
             project page needs. */
          <Recent
            list={held}
            every={places}
            open={showAll}
            onAll={() => setShowAll((v) => !v)}
            heading={COPY.one.workspaces}
          />
        )}

        {artifacts.length > 0 && (
          <ProjectArtifacts
            list={artifacts}
            open={everyArtifact}
            onAll={() => setEveryArtifact((held) => !held)}
          />
        )}
      </div>

      {editing && (
        <ProjectForm
          project={it}
          siblings={siblings}
          directories={directories}
          environments={environments.environments}
          environmentsLoading={environments.environmentsLoading}
          onCreateEnvironment={environments.onCreateEnvironment}
          me={me}
          onSave={async (draft) => {
            /* Two routes, because they are two acts — see `environment.ts`. */
            await change.mutateAsync({ id, data: withoutEnvironment(draft) });
            await environments.point(id, it.environmentId ?? null, draft.environmentId);
            await refresh();
            await project.refetch();
          }}
          onClose={() => setEditing(false)}
        />
      )}
    </div>
  );
}

/**
 * **What the work produced, in Home's own tile.** Same `Poster`, same
 * `.three` grid, same `ViewAll` — the argument `Recent` makes one section up.
 * Organisational only: the artifact is still filed exactly where it was and
 * still on the Artifacts page, and a project it was published from is a fact
 * about where the work happened rather than a label that follows it. Move a
 * workspace to another project later and its past artifacts stay here.
 *
 * **Capped at `TILES`, the way Home is.** Drawing every artifact made a
 * project with forty of them into a very long page under a heading that
 * promised one shelf.
 *
 * **Past the cap it opens in place, and that is the one decision here.**
 * Home's *View all* navigates to `/artifacts`; there is no project-filtered
 * route to navigate to and none is being invented for this. So it does what
 * `Recent` does one section above — the same `open`/`onAll` pair, held by the
 * page, with the same two words on the same control. A reader has already met
 * the gesture on this screen.
 *
 * `open` is the parent's rather than this component's, for `Recent`'s reason:
 * a section whose state a test cannot set is a section a test can only read
 * in one of its two states.
 *
 * **No empty state**, and no heading either. Home's line explaining why the
 * section was empty was removed for the reason that applies unchanged here: a
 * section with nothing in it is not a thing to narrate. The caller draws
 * nothing rather than this drawing a blank.
 */
export function ProjectArtifacts({
  list,
  open,
  onAll,
}: {
  list: Artifact[];
  /** Expanded: every artifact, and the control reads *View less*. */
  open: boolean;
  onAll: () => void;
}) {
  return (
    <section className="sect" data-testid="project-artifacts">
      <div className="hd">
        <h2>{COPY.one.artifacts}</h2>
        {/* Nothing is behind the cap at three or fewer, so there is nothing
            to offer — the same `hidden` `Recent` uses when its chips fit. */}
        <ViewAll hidden={list.length <= TILES} open={open} onClick={onAll} />
      </div>
      <div className="three">
        {(open ? list : list.slice(0, TILES)).map((a) => (
          <Poster key={a.id} artifact={a} />
        ))}
      </div>
    </section>
  );
}
