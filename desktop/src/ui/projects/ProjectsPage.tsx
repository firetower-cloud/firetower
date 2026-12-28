/**
 * Every project you can reach.
 *
 * **A project is not a directory, and this screen is not Directories.** A
 * directory answers *who can reach this* — filing a workspace into one hands
 * it over, and its detail view is a permissions editor. A project answers
 * *what does this belong with*. It changes nobody's access to anything, which
 * is why it carries a description and no grants: a project is something you
 * describe, a directory is a boundary you grant on.
 *
 * The same shape as `config/Directories.tsx` all the same — a title, one
 * sentence, one primary action, then rows — because that shape is written once
 * in `config/bits.tsx` and this is one more list off the server.
 *
 * **Where it sits is a fact and a control.** The row wears the path's root in
 * mono, the way a location chip does, and it opens the same sharing sheet
 * everything else does — a project is Placed, so it files the way everything
 * else files. What filing one does is take its workspaces to the same root;
 * it never grants anything itself, and the sheet says the first part out loud
 * before it happens.
 */
import { useState } from "react";
import { Layers, Pencil, Plus, Trash2 } from "lucide-react";
import { useQueryClient } from "@tanstack/react-query";
import { Icon } from "~/components/ui";
import {
  getListProjectsQueryKey,
  useChangeProject,
  useCreateProject,
  useDeleteProject,
  useListProjects,
} from "~/api/generated/projects/projects";
import { useMe } from "~/api/generated/auth/auth";
import type { Project } from "~/api/generated/model";
import { trouble, useDirectories, why } from "~/data";
import { navigate } from "~/shims/next-navigation";
import { useConfirm } from "~/ui/Confirm";
import { RowMenu } from "~/ui/RowMenu";
import { WhoCanAccess } from "~/ui/Sharing";
import { Blank, Group, Section } from "~/ui/config/bits";
import { COPY } from "~/ui/projects/copy";
import { ProjectForm, type Draft } from "~/ui/projects/ProjectForm";
import { useProjectEnvironments, withoutEnvironment } from "~/ui/projects/environment";

export function ProjectsPage({ makeOne }: { makeOne?: boolean } = {}) {
  const cache = useQueryClient();
  const confirm = useConfirm();
  const me = useMe();
  const projects = useListProjects();
  /* To name the directory a project is in, which the duplicate-name sentence
     says. The query is one the app already holds. */
  const directories = useDirectories().data;
  const remove = useDeleteProject();
  const create = useCreateProject();
  const change = useChangeProject();
  const environments = useProjectEnvironments();

  /**
   * The one being edited, or `null` for nobody. **Making a new one is not
   * here**: that is the address's, and `sheetOn` reads the two together.
   */
  const [editing, setEditing] = useState<Project | null>(null);
  const sheet = sheetOn(makeOne, editing);

  /* Shutting the sheet gives the address back, so `/projects/new` stops
     describing a screen that is no longer up — and so pressing `+` again is a
     navigation that changes something. */
  const shut = () => {
    setEditing(null);
    if (makeOne) navigate("/projects");
  };

  const data = projects.data ?? [];
  const bad = projects.error ? trouble(projects.error) : null;
  const refresh = () => cache.invalidateQueries({ queryKey: getListProjectsQueryKey() });
  const blank = !projects.isPending && !bad && data.length === 0;

  /* **One way to make one, and it is a place.** The rail's `+` and this
     button both arrive at `/projects/new`, so the form is open because of
     where you are rather than because of which control you pressed — which is
     also what makes reloading the window land back on it. */
  const newProject = (testId: string) => (
    <button onClick={() => navigate("/projects/new")} className="btn primary" data-testid={testId}>
      <Icon of={Plus} size={14} />
      {COPY.page.new}
    </button>
  );

  const save = async (draft: Draft) => {
    if (editing) {
      /* Two routes, because they are two acts — see `environment.ts`. The
         rename goes through `change`, which has never carried a pointer, and
         the pointer goes through `select`/`deselect`. */
      await change.mutateAsync({ id: editing.id, data: withoutEnvironment(draft) });
      await environments.point(editing.id, editing.environmentId ?? null, draft.environmentId);
    } else {
      /* One statement: the project and what it starts with land together. */
      await create.mutateAsync({
        data: { ...withoutEnvironment(draft), ...(draft.environmentId ? { environmentId: draft.environmentId } : {}) },
      });
    }
    await refresh();
  };

  const bin = async (project: Project) => {
    const ok = await confirm({
      testId: "project-delete",
      title: COPY.remove.title(project.name),
      body: COPY.remove.body(project.workspaces),
      action: COPY.remove.action,
      tone: "danger",
    });
    if (!ok) return;
    await remove.mutateAsync({ id: project.id });
    await refresh();
  };

  return (
    <div className="scroll-slim h-full overflow-y-auto">
      <Section
        testId="projects-page"
        settlingTestId="projects-loading"
        title={COPY.page.title}
        note={COPY.page.note}
        settling={projects.isPending}
        trouble={bad}
        error={projects.error ? why(projects.error) : null}
        onRetry={() => void projects.refetch()}
        /* **Not over the blank**, whose own button is the same action with
           the sentence that explains it. */
        action={blank ? undefined : newProject("projects-new")}
      >
        {blank ? (
          <Blank
            testId="projects-empty"
            icon={Layers}
            title={COPY.page.emptyTitle}
            action={newProject("projects-empty-new")}
          >
            {COPY.page.emptyNote}
          </Blank>
        ) : (
          <Group testId="projects-rows">
            {data.map((project) => (
              <One
                key={project.id}
                project={project}
                me={me.data?.user}
                onEdit={() => setEditing(project)}
                onRemove={() => void bin(project)}
              />
            ))}
          </Group>
        )}
      </Section>

      {sheet !== undefined && (
        <ProjectForm
          project={sheet}
          /* Every project in the same permission root, by name. What the form
             checks a typed name against, so somebody is told the name is taken
             while they are typing it rather than after they press the button.
             The server is what enforces it and says the same sentence. */
          siblings={data}
          directories={directories}
          environments={environments.environments}
          environmentsLoading={environments.environmentsLoading}
          onCreateEnvironment={environments.onCreateEnvironment}
          me={me.data?.user}
          onSave={save}
          onClose={shut}
        />
      )}
    </div>
  );
}

/**
 * What the sheet shows: a project to edit, `null` for a new one, `undefined`
 * for shut.
 *
 * **It is read on every render, which is the whole of the fix.** `/projects`
 * and `/projects/new` both draw `ProjectsPage` at the same position, so React
 * reconciles them to the same instance and preserves its state — a `useState`
 * initialiser seeded from the address therefore runs once and never again, and
 * pressing the rail's `+` while already on the list did nothing at all. Same
 * bug on close-then-reopen, because the address still said `new`.
 */
export function sheetOn(
  makeOne: boolean | undefined,
  editing: Project | null,
): Project | null | undefined {
  if (editing) return editing;
  return makeOne ? null : undefined;
}

function One({
  project,
  me,
  onEdit,
  onRemove,
}: {
  project: Project;
  me: { slug: string; role: string } | null | undefined;
  onEdit: () => void;
  onRemove: () => void;
}) {
  return (
    /* **The name is the way in, rather than the whole row.** The row carries
       a `⋯`, and a button inside a button is not a thing the parser keeps —
       Directories' row is a button precisely because it holds none. The part
       that opens the project is the part that names it, which is also what a
       screen reader is given rather than a row of mixed content. */
    <div className="r" data-testid={`projects-row-${project.id}`}>
      <span className="g">
        <Icon of={Layers} size={16} />
      </span>
      {/* Its own name and no id of its own: §02 declares two ids on this row
          and this is not one of them. The title is the project, because that
          is what this row is about — `Open {project}` belongs to the
          workbench's header, which is a different element on a different
          screen. */}
      <button
        type="button"
        onClick={() => navigate(`/projects/${project.id}`)}
        title={project.name}
        className="tx text-left"
      >
        <b>{project.name}</b>
        {project.description && <s>{project.description}</s>}
      </button>
      <span className="said">{COPY.page.holds(project.workspaces)}</span>
      {/* **Where it is, and the control that changes it.** The same chip
          every other list row wears, opening the same sheet. The row's own
          target is the name, so a chip beside it is a second button rather
          than a button inside one — which is why the name was made a button
          of its own rather than the whole row. */}
      <span data-testid={`projects-row-${project.id}-where`}>
        <WhoCanAccess
          look="chip"
          kind="project"
          id={project.id}
          path={project.path}
          holds={project.workspaces}
        />
      </span>
      {project.mayWrite && (
        /* **The row's own name, not the detail page's.** `project-menu` is
           §02's id for the one menu on one project's page; a list of three
           projects wearing it three times is an id that selects three things
           and therefore selects none. The `projects-row-<id>-*` family is
           already how this row names its parts. */
        <RowMenu
          testId={`projects-row-${project.id}-menu`}
          label={COPY.menu.label}
          items={[
            { label: COPY.menu.edit, icon: Pencil, testId: "project-menu-edit", onPick: onEdit },
            "-",
            {
              label: COPY.menu.delete,
              icon: Trash2,
              tone: "danger",
              testId: "project-menu-delete",
              onPick: onRemove,
            },
          ]}
        />
      )}
    </div>
  );
}
