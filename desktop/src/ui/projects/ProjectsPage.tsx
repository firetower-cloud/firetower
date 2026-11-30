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
 * **Where it sits is a fact, not a control.** The row wears the path's root in
 * mono, the way a location chip does, and it is a `span` rather than a button:
 * the row is already a button, and a project is not something the sharing
 * sheet can move. See `Sharing.tsx` for the one that is.
 */
import { useState } from "react";
import { Layers, Pencil, Plus, Trash2, UserPlus } from "lucide-react";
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
import { trouble, why } from "~/data";
import { where } from "~/filing";
import { navigate } from "~/shims/next-navigation";
import { useConfirm } from "~/ui/Confirm";
import { RowMenu } from "~/ui/RowMenu";
import { Blank, Group, Section } from "~/ui/config/bits";
import { COPY } from "~/ui/projects/copy";
import { ProjectForm, type Draft } from "~/ui/projects/ProjectForm";

export function ProjectsPage({ makeOne }: { makeOne?: boolean } = {}) {
  const cache = useQueryClient();
  const confirm = useConfirm();
  const me = useMe();
  const projects = useListProjects();
  const remove = useDeleteProject();
  const create = useCreateProject();
  const change = useChangeProject();

  /**
   * Open on a new project, open on one that exists, or shut.
   *
   * Seeded from the address, so the rail's `+` lands here with the form
   * already open rather than on a list with a button to press next. Derived at
   * mount rather than in an effect: an effect would paint the list for one
   * frame first, which is the flash `useOpened` exists to avoid.
   */
  const [editing, setEditing] = useState<Project | null | undefined>(
    makeOne ? null : undefined,
  );

  const data = projects.data ?? [];
  const bad = projects.error ? trouble(projects.error) : null;
  const refresh = () => cache.invalidateQueries({ queryKey: getListProjectsQueryKey() });
  const blank = !projects.isPending && !bad && data.length === 0;

  const newProject = (testId: string) => (
    <button onClick={() => setEditing(null)} className="btn primary" data-testid={testId}>
      <Icon of={Plus} size={14} />
      {COPY.page.new}
    </button>
  );

  const save = async (draft: Draft) => {
    if (editing) {
      await change.mutateAsync({ id: editing.id, data: draft });
    } else {
      await create.mutateAsync({ data: draft });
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

      {editing !== undefined && (
        <ProjectForm
          project={editing}
          /* Every project in the same permission root, by name. What the form
             checks a typed name against, so somebody is told the name is taken
             while they are typing it rather than after they press the button.
             The server is what enforces it and says the same sentence. */
          siblings={data}
          me={me.data?.user}
          onSave={save}
          onClose={() => setEditing(undefined)}
        />
      )}
    </div>
  );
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
      <button
        type="button"
        onClick={() => navigate(`/projects/${project.id}`)}
        title={COPY.one.open(project.name)}
        className="tx text-left"
        data-testid={`projects-row-${project.id}-open`}
      >
        <b>{project.name}</b>
        {project.description && <s>{project.description}</s>}
      </button>
      <span className="said">{COPY.page.holds(project.workspaces)}</span>
      {/* Where it is, in the location chip's own face, as a fact rather than
          a control: this row is already a button's worth of target, and a
          project is not something the sharing sheet moves. */}
      <span
        title="Who can access it"
        data-testid={`projects-row-${project.id}-where`}
        className="flex shrink-0 items-center gap-1 px-1.5 py-0.5 font-mono text-micro text-mute"
      >
        <Icon of={UserPlus} size={12} />
        {where(project.path, me)}
      </span>
      {project.mayWrite && (
        <RowMenu
          testId="project-menu"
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
