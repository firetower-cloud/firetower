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
import { Layers, Pencil, Trash2, UserPlus, X } from "lucide-react";
import { useQueryClient } from "@tanstack/react-query";
import { Icon, IconButton } from "~/components/ui";
import {
  getListProjectsQueryKey,
  useDeleteProject,
  useChangeProject,
  useListProjects,
  useOneProject,
} from "~/api/generated/projects/projects";
import { getListSessionsQueryKey } from "~/api/generated/sessions/sessions";
import { useMe } from "~/api/generated/auth/auth";
import type { Project } from "~/api/generated/model";
import { childrenElsewhere, group, placeBeat, type Workspace } from "~/api/workspaces";
import { elapsed, minutesSince } from "~/api/view";
import { useSessions, trouble, why } from "~/data";
import { assign } from "~/ui/projects/assign";
import { where } from "~/filing";
import { useEndWorkspace } from "~/ui/end";
import { navigate } from "~/shims/next-navigation";
import { BeatMark } from "~/components/BeatMark";
import { RowMenu } from "~/ui/RowMenu";
import { useConfirm } from "~/ui/Confirm";
import { StartComposer } from "~/ui/StartComposer";
import { Blank, Settling, Trouble } from "~/ui/config/bits";
import { COPY } from "~/ui/projects/copy";
import { ProjectForm } from "~/ui/projects/ProjectForm";

export function ProjectPage({ id }: { id: string }) {
  const cache = useQueryClient();
  const confirm = useConfirm();
  const endWorkspace = useEndWorkspace();
  const me = useMe().data?.user;
  const project = useOneProject(id);
  /* Every project this person can see, so the edit form can say a name is
     taken while they are typing it. One project is not enough to check
     against: the collision is with the *others*. */
  const siblings = useListProjects().data ?? [];
  const sessions = useSessions();
  const change = useChangeProject();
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
    <div className="scroll-slim h-full overflow-y-auto" data-testid="project-page" data-project={id}>
      <div className="pg">
        <div className="pg-head">
          <div>
            <h1>{it.name}</h1>
            {it.description && <p className="sub">{it.description}</p>}
          </div>
          <div className="acts">
            {/* Where it is, in mono, as a fact. A project is not something
                the sharing sheet moves — see `ProjectsPage`. */}
            <span
              title="Who can access it"
              data-testid="project-where"
              className="flex shrink-0 items-center gap-1 px-1.5 py-0.5 font-mono text-micro text-mute"
            >
              <Icon of={UserPlus} size={12} />
              {where(it.path, me)}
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

        {held.length > 0 && (
          <section className="lsec">
            <h2>
              {COPY.one.workspaces}
              <span className="n">{held.length}</span>
            </h2>
            <div className="lrows" data-testid="project-rows">
              {held.map((place) => (
                <div key={place.id} className="r" data-testid={`project-row-${place.id}`}>
                  {/* **The row opens the workspace.** A list of the work in a
                      project whose rows do nothing is a list you have to go
                      somewhere else to use. The button carries the row's own
                      content so the row's menu stays a sibling — one
                      interactive element inside another is not a thing. */}
                  <button
                    type="button"
                    onClick={() => navigate(`/sessions/${place.id}`)}
                    className="ropen"
                    data-testid={`project-row-${place.id}-open`}
                  >
                    <span className="g">
                      <BeatMark beat={placeBeat(place, places)} />
                    </span>
                    <span className="tx">
                      <b>{place.name}</b>
                    </span>
                    <span className="said">{elapsed(minutesSince(place.startedAt))}</span>
                  </button>
                  {it.mayWrite && (
                    /* **The same menu the rail gives a workspace**, so the two
                       screens do not disagree about what you may do to one.
                       A bare × here took the workspace out of the project
                       with no question asked: it looked like a delete and
                       silently did something else. Taking one out lives in the
                       workspace's own menu in the rail, which is where you are
                       when you decide it.

                       Ending goes through `ui/end.ts`, which is the teardown
                       everywhere else: it reads `sessionWork` and asks with
                       the uncommitted files, the unpushed commits, how many
                       agents stop and how many it started elsewhere. No second
                       question here — that would be the same one in worse
                       words. */
                    <RowMenu
                      testId={`project-row-${place.id}-menu`}
                      className=""
                      label={COPY.one.menu(place.name)}
                      items={[
                        {
                          label: COPY.one.open,
                          testId: `project-row-${place.id}-menu-open`,
                          onPick: () => navigate(`/sessions/${place.id}`),
                        },
                        "-",
                        /* No second question. `ui/end.ts` already asks, and
                           builds its body out of `sessionWork` — the
                           uncommitted files, the unpushed commits, how many
                           agents stop. Asking again here would be the same
                           question in worse words. */
                        {
                          label: COPY.one.end,
                          icon: Trash2,
                          tone: "danger" as const,
                          testId: `project-row-${place.id}-end`,
                          onPick: () =>
                            void endWorkspace(place, childrenElsewhere(place, places)),
                        },
                      ]}
                    />
                  )}
                </div>
              ))}
            </div>
          </section>
        )}
      </div>


      {editing && (
        <ProjectForm
          project={it}
          siblings={siblings}
          me={me}
          onSave={async (draft) => {
            await change.mutateAsync({ id, data: draft });
            await refresh();
            await project.refetch();
          }}
          onClose={() => setEditing(false)}
        />
      )}
    </div>
  );
}

