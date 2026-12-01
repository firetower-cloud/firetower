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
import { Layers, Pencil, Plus, Trash2, UserPlus, X } from "lucide-react";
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
import { group, placeBeat, type Workspace } from "~/api/workspaces";
import { elapsed, minutesSince } from "~/api/view";
import { useSessions, trouble, why } from "~/data";
import { assign } from "~/ui/projects/assign";
import { permissionRoot } from "~/ui/projects/scope";
import { where } from "~/filing";
import { navigate } from "~/shims/next-navigation";
import { BeatMark } from "~/components/BeatMark";
import { Pop } from "~/ui/Pop";
import { Head, Opt, Sift } from "~/ui/menus";
import { RowMenu } from "~/ui/RowMenu";
import { useConfirm } from "~/ui/Confirm";
import { StartComposer } from "~/ui/StartComposer";
import { Blank, Settling, Trouble } from "~/ui/config/bits";
import { COPY } from "~/ui/projects/copy";
import { ProjectForm } from "~/ui/projects/ProjectForm";

export function ProjectPage({ id }: { id: string }) {
  const cache = useQueryClient();
  const confirm = useConfirm();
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
  const [adding, setAdding] = useState<HTMLElement | null>(null);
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
            leaves this column to us — R11. */}
        <StartComposer placement="inline" into={id} testId="project-composer">
          <></>
        </StartComposer>

        {trouble_ && <p className="mt-2 text-meta text-brick">{trouble_}</p>}

        {held.length === 0 ? (
          <Blank
            testId="project-empty"
            icon={Layers}
            title={COPY.one.emptyTitle}
            action={
              it.mayWrite ? (
                <button
                  onClick={(e) => setAdding(e.currentTarget)}
                  className="btn plain"
                  data-testid="project-empty-add"
                >
                  {COPY.one.add}
                </button>
              ) : undefined
            }
          >
            {COPY.one.emptyNote}
          </Blank>
        ) : (
          <section className="lsec">
            <h2>
              {COPY.one.workspaces}
              <span className="n">{held.length}</span>
            </h2>
            <div className="lrows" data-testid="project-rows">
              {held.map((place) => (
                <div key={place.id} className="r" data-testid={`project-row-${place.id}`}>
                  <span className="g">
                    <BeatMark beat={placeBeat(place, places)} />
                  </span>
                  <span className="tx">
                    <b>{place.name}</b>
                  </span>
                  <span className="said">{elapsed(minutesSince(place.startedAt))}</span>
                  {it.mayWrite && (
                    <IconButton
                      of={X}
                      onClick={() => void file(place, null)}
                      label={COPY.one.takeOut(place.name, it.name)}
                      testId={`project-row-${place.id}-takeout`}
                      className="hov hover:text-brick"
                    />
                  )}
                </div>
              ))}
            </div>
            {it.mayWrite && (
              <button
                onClick={(e) => setAdding(e.currentTarget)}
                className="flex items-center gap-2.5 py-1.5 text-ui text-dim hover:text-bone"
                data-testid="project-add-workspaces"
              >
                <span className="g">
                  <Icon of={Plus} size={14} />
                </span>
                {COPY.one.add}
              </button>
            )}
          </section>
        )}
      </div>

      {adding && (
        <Pop anchor={adding} onClose={() => setAdding(null)} width={320}>
          <AddWorkspaces
            places={places}
            every={places}
            root={permissionRoot(it.path)}
            onPick={(place) => {
              setAdding(null);
              void file(place, id);
            }}
          />
        </Pop>
      )}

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

/**
 * Which workspaces can be put in this one.
 *
 * **Scoped by the root, which is D3 drawn rather than refused.** A workspace
 * may only join a project filed under its own permission root, so one filed
 * in a directory is not offered here at all — the client asks the rule rather
 * than offering a control the server will turn down. §8 is a list of what
 * happens when a screen guesses instead.
 *
 * Already-filed workspaces are left out for the same reason the heading says
 * *Not in a project*: this is the list of what is loose.
 */
function AddWorkspaces({
  places,
  every,
  root,
  onPick,
}: {
  places: Workspace[];
  /** Every place there is — `placeBeat` reads one hop past what is drawn. */
  every: Workspace[];
  root: string;
  onPick: (place: Workspace) => void;
}) {
  const loose = places.filter(
    (p) =>
      p.runs.every((r) => !r.projectId) &&
      p.runs.some((r) => permissionRoot(String(r.path)) === root) &&
      p.runs.some((r) => r.mayWrite !== false),
  );

  return (
    /* The panel the contract names, rather than a fragment nothing can ask
       for. A column, so `Sift`'s `shrink-0` box and `min-h-0` scroller keep
       the flex context `Pop` was giving them. */
    <div className="flex min-h-0 flex-col" data-testid="add-workspaces">
      <Head>{COPY.add.head}</Head>
      <Sift
        items={loose}
        when={loose.length > 5}
        match={(p, q) => p.name.toLowerCase().includes(q.trim().toLowerCase())}
        placeholder={COPY.add.find}
        noun="workspace"
        onlyOne={onPick}
        testId="add-workspaces-find"
      >
        {(shown) => (
          <>
            {loose.length === 0 && (
              <p className="px-3 py-2 text-ui text-mute" data-testid="add-workspaces-none">
                {COPY.add.none}
              </p>
            )}
            {shown.map((p) => (
              <span key={p.id} data-testid={`add-workspaces-${p.id}`}>
                <Opt
                  on={false}
                  onPick={() => onPick(p)}
                  icon={<BeatMark beat={placeBeat(p, every)} />}
                  title={p.name}
                  chip={elapsed(minutesSince(p.startedAt))}
                />
              </span>
            ))}
          </>
        )}
      </Sift>
    </div>
  );
}
