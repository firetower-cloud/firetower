/**
 * New project, and Edit project. One form, two titles.
 *
 * Name and an optional description. Nothing else in v1 — no location control,
 * no context, no defaults — which is why the fields are a stack rather than
 * two columns: a later Context lands as a third field under Description.
 *
 * **The duplicate-name state is live and scoped.** Names are unique within a
 * permission root, so the sentence says *whose* rather than saying "taken":
 * *You already have a project called Acme*, or *Backend already has a project
 * called Acme* for one filed in a directory. It is worked out from the lists
 * this screen already has in hand, so somebody reads it while typing instead
 * of after pressing the button, and the server enforces the same rule and
 * says the same sentence — so a race is answered with what they were reading.
 */
import { useState } from "react";
import { X } from "lucide-react";
import { IconButton } from "~/components/ui";
import type { Project } from "~/api/generated/model";
import { why } from "~/data";
import { overlay } from "~/ui/overlay";
import { COPY } from "~/ui/projects/copy";
import { duplicateIn, permissionRoot } from "~/ui/projects/scope";

/** What the form sends. The same shape for both verbs. */
export type Draft = { name: string; description?: string };

export function ProjectForm({
  project,
  siblings,
  directories = [],
  me,
  onSave,
  onClose,
}: {
  /** The one being edited, or `null` for a new one. */
  project: Project | null;
  /** Every project this person can see, for the duplicate check. */
  siblings: Project[];
  /**
   * The directories this person can see, to name the one a project is in.
   *
   * **A name, not the slug.** `d/backend` is `Backend` to everybody reading
   * the screen, and the refusal says whose the name already is. Handed in
   * like `siblings` beside it rather than fetched here: this form is given
   * everything it draws, which is what lets it be rendered on its own.
   */
  directories?: { slug: string; name: string }[];
  me: { slug: string } | null | undefined;
  onSave: (draft: Draft) => Promise<void>;
  onClose: () => void;
}) {
  const [name, setName] = useState(project?.name ?? "");
  const [description, setDescription] = useState(project?.description ?? "");
  const [busy, setBusy] = useState(false);
  const [trouble, setTrouble] = useState<string | null>(null);

  /* A new project is born in your own space; an edit stays where it is. Both
     are the first two labels of a path and nothing deeper. */
  const root = project ? permissionRoot(project.path) : `u/${me?.slug ?? ""}`;
  const duplicate = duplicateIn(siblings, root, name, project?.id);

  /* Whose root this is, in the word the refusal puts in front of "already".
     `null` is your own space, which the sentence says as "You" — the same
     split `taken` makes on the server, so the two cannot disagree about
     which of the two sentences this is.

     The slug is the fallback, and it is worse than the name and better than
     nothing: it is what the path says, so somebody can at least go and look
     when the directory list has not arrived. */
  const [kind, label] = root.split("/");
  const whose =
    kind === "d" ? (directories.find((d) => d.slug === label)?.name ?? label) : null;
  const ready = !!name.trim() && !duplicate && !busy;

  const go = async () => {
    if (!ready) return;
    setBusy(true);
    setTrouble(null);
    try {
      await onSave({ name: name.trim(), description: description.trim() || undefined });
      onClose();
    } catch (e) {
      setTrouble(why(e));
    } finally {
      setBusy(false);
    }
  };

  /* Portalled to the body so the veil covers the window rather than whichever
     column opened it. From the composer this sheet is mounted inside the
     page's right-hand pane, and a backdrop that stops at the rail reads as a
     panel that failed to open rather than a sheet over the app. */
  const sheet = (
    <div
      className="veil scroll-slim"
      onMouseDown={(e) => e.target === e.currentTarget && onClose()}
    >
      <div
        className="sheet2"
        data-testid="project-form"
        onMouseDown={(e) => e.stopPropagation()}
        onKeyDown={(e) => e.key === "Escape" && onClose()}
      >
        <div className="sh-head">
          <h2>{project ? COPY.form.editTitle : COPY.form.newTitle}</h2>
          <IconButton of={X} label={COPY.form.close} testId="project-form-close" onClick={onClose} />
        </div>

        <div className="sh-body flex flex-col gap-4 px-4 pb-2 pt-1">
          <div className="fld">
            <label htmlFor="project-name">{COPY.form.name}</label>
            <div className="box">
              <input
                id="project-name"
                autoFocus
                value={name}
                aria-invalid={duplicate || undefined}
                placeholder={COPY.form.namePlaceholder}
                onChange={(e) => setName(e.target.value)}
                onKeyDown={(e) => e.key === "Enter" && void go()}
                data-testid="project-form-name"
              />
            </div>
            {duplicate && (
              <p className="bad" data-testid="project-form-duplicate">
                {whose
                  ? COPY.form.duplicateIn(whose, name.trim())
                  : COPY.form.duplicate(name.trim())}
              </p>
            )}
          </div>

          <div className="fld">
            <label htmlFor="project-description">
              {COPY.form.description}{" "}
              <span className="font-normal text-mute">{COPY.form.descriptionHint}</span>
            </label>
            <div className="box brief">
              <textarea
                id="project-description"
                rows={2}
                value={description}
                onChange={(e) => setDescription(e.target.value)}
                data-testid="project-form-description"
              />
            </div>
          </div>

          {trouble && <p className="text-meta text-brick">{trouble}</p>}
        </div>

        <div className="sh-foot">
          <span className="where" />
          <button onClick={onClose} className="btn quiet" data-testid="project-form-cancel">
            {COPY.form.cancel}
          </button>
          <button
            onClick={() => void go()}
            disabled={!ready}
            className="btn primary disabled:opacity-50"
            data-testid="project-form-submit"
          >
            {project ? COPY.form.save : COPY.form.create}
          </button>
        </div>
      </div>
    </div>
  );

  /* On the body, for the reason `~/ui/overlay` gives — and written once
     there rather than twice, because the sharing sheet learned it the hard
     way afterwards. */
  return overlay(sheet);
}
