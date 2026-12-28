/**
 * New project, and Edit project. One form, two titles — and now a third field.
 *
 * Name, an optional description, and which environment every session in it
 * starts with. The fields are a stack rather than two columns precisely so
 * that the third one could land under the second, which is what it has done.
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
import { Check, ChevronDown, Layers, Plus, X } from "lucide-react";
import { Icon, IconButton } from "~/components/ui";
import type { Environment, Project } from "~/api/generated/model";
import { why } from "~/data";
import { pathSlug, where, type Whoever } from "~/filing";
import { overlay } from "~/ui/overlay";
import { Pop } from "~/ui/Pop";
import { Sift, looselyMatches } from "~/ui/menus";
import { COPY as ENV } from "~/ui/config/environments/copy";
import { permissionRoot as envRoot, reachableFrom } from "~/ui/config/environments/rules";
import { COPY } from "~/ui/projects/copy";
import { duplicateIn, permissionRoot } from "~/ui/projects/scope";

/**
 * What the form sends. The same shape for both verbs.
 *
 * **`environmentId` tells "untouched" from "set to None" apart**, and the
 * caller needs them apart: the second is a `deselect` and the first is
 * nothing at all. `undefined` is the field never having been answered;
 * `null` is somebody choosing *None*.
 */
export type Draft = { name: string; description?: string; environmentId?: string | null };

export function ProjectForm({
  project,
  siblings,
  directories = [],
  environments = [],
  environmentsLoading = false,
  onCreateEnvironment,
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
  directories?: { slug: string; name: string; id?: string }[];
  /**
   * Every environment this person can read.
   *
   * **Handed in, like `siblings` and `directories`.** This form is given
   * everything it draws, which is what lets it be rendered on its own — and
   * what lets its states be reached in a test without a server.
   */
  environments?: Environment[];
  /** The list is still in flight. The control names the field rather than guessing. */
  environmentsLoading?: boolean;
  /**
   * Makes one and answers it. `useCreateEnvironment`, wired by the caller.
   *
   * **It takes the directory, and that is not decoration.** An environment
   * made from a project filed in `d/backend` has to be born in `d/backend`
   * too, or D3 refuses the project the moment Create is pressed — the
   * environment would exist, in the wrong place, and the sheet would be
   * holding a refusal about a thing the reader just made. The form knows the
   * root and resolves the directory from `directories`; the caller only
   * passes the id along.
   *
   * Absent on a form that cannot file anywhere but its own space, which is
   * why the *New environment* row is absent with it.
   */
  onCreateEnvironment?: (name: string, directoryId?: string) => Promise<Environment>;
  me: Whoever;
  onSave: (draft: Draft) => Promise<void>;
  onClose: () => void;
}) {
  const [name, setName] = useState(project?.name ?? "");
  const [description, setDescription] = useState(project?.description ?? "");
  /**
   * `undefined` until the field is answered — see [`Draft`].
   *
   * Seeded from the project when there is one, which makes an edit that only
   * touches the name send `environmentId` unchanged rather than clearing it.
   */
  const [environmentId, setEnvironmentId] = useState<string | null | undefined>(
    project ? (project.environmentId ?? null) : undefined,
  );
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
      await onSave({
        name: name.trim(),
        description: description.trim() || undefined,
        environmentId,
      });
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

          {/* **The third field the header always said would land here.** */}
          <EnvironmentField
            root={root}
            environments={environments}
            loading={environmentsLoading}
            chosenId={environmentId ?? null}
            me={me}
            directories={directories}
            onPick={setEnvironmentId}
            onCreate={onCreateEnvironment}
          />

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

/* ── Which environment every session in this project starts with ───────── */

/**
 * The project page's control, in a form.
 *
 * **Not a second picker.** The rule, the copy and the near/far split are
 * `EnvironmentSection`'s — `reachableFrom`, `permissionRoot` and every string
 * from `config/environments/copy.ts`, used verbatim. What differs is only what
 * a 470px sheet forces, and both differences are the designer's:
 *
 * - **`button.box`, not `.btn plain`.** On the project page the picker sits in
 *   a row of buttons and looks like one. Here it sits under `Name` and
 *   `Description` and has to look like them, which is what `box` is for.
 * - **No facts sheet.** The section lists the variables because the page is
 *   where you inspect a bundle. The sub-line here is `COPY.page.holds` — the
 *   Environments list's own line, which exists to tell one bundle from another
 *   at a glance, which is the whole of what this field is deciding.
 *
 * **Three states on the trigger, not two.** `chosenId` set and not in the list
 * is *unreadable*, which is not *None* and must not read as it: `None` tells
 * somebody their sessions start bare, and an unreadable pointer means they do
 * not start at all. The control names the field in that case — the convention
 * `COPY.chip.unset` states — and the same branch covers the moment before the
 * list has landed.
 *
 * It still opens while unreadable. `deselect` asks `Admin` on the project and
 * nothing of the environment, so clearing it is the one way out of the state
 * and the server keeps that door open deliberately.
 */
function EnvironmentField({
  root,
  environments,
  loading,
  chosenId,
  me,
  directories,
  onPick,
  onCreate,
}: {
  /** The permission root the project is in, or will be in. D3's left-hand side. */
  root: string;
  environments: Environment[];
  loading: boolean;
  chosenId: string | null;
  me: Whoever;
  directories: { slug: string; name: string; id?: string }[];
  onPick: (id: string | null) => void;
  onCreate?: (name: string, directoryId?: string) => Promise<Environment>;
}) {
  const [open, setOpen] = useState<HTMLElement | null>(null);
  /** The popover is making one rather than offering one. */
  const [making, setMaking] = useState(false);

  const chosen = environments.find((e) => e.id === chosenId) ?? null;
  const unreadable = !!chosenId && !chosen && !loading;
  const { near, far } = reachableFrom(root, environments);

  const close = () => {
    setOpen(null);
    setMaking(false);
  };

  return (
    <div className="fld" data-testid="project-form-environment">
      <label id="project-form-environment-label">{ENV.picker.title}</label>

      <button
        type="button"
        className="box"
        aria-haspopup="listbox"
        aria-expanded={!!open}
        aria-labelledby="project-form-environment-label"
        onClick={(e) => setOpen(open ? null : e.currentTarget)}
        data-testid="project-form-environment-pick"
      >
        <span className="grid place-items-center text-mute">
          <Icon of={Layers} size={16} />
        </span>
        <span className="min-w-0 flex-1 text-left">
          <span className="block truncate text-bone">
            {chosen ? chosen.name : chosenId ? ENV.picker.title : ENV.picker.none}
          </span>
          {/* **What is in it, so one bundle can be told from another.** The
              Environments list's own sub-line, at the one moment the reader is
              choosing between them. Absent on *None*: there is nothing in it. */}
          {chosen && (
            <span
              className="block truncate text-meta text-mute"
              data-testid="project-form-environment-holds"
            >
              {ENV.page.holds(chosen.variables.length, chosen.repos.length)}
            </span>
          )}
        </span>
        <span className="grid shrink-0 place-items-center text-mute">
          <Icon of={ChevronDown} size={14} />
        </span>
      </button>

      {unreadable && (
        <p className="bad" data-testid="project-form-environment-unreadable">
          {ENV.picker.unreadable}
        </p>
      )}

      {open && !making && (
        <Pop anchor={open} align="left" onClose={close} width={328}>
          {/* The box, the filtering and the no-match line are `Sift`'s. Off
              under six, which is the rule `Sift` states about itself: a search
              field over five items is furniture pretending to be a control.

              **`match` is given, and it has to be.** `Sift`'s default is
              `looselyMatches(String(item), q)`, and `String(environment)` is
              `"[object Object]"` — so an omitted `match` is a box that filters
              everything away the moment anybody types. Every other call site
              that passes objects passes one too. */}
          <Sift
            items={near}
            match={(e, q) => looselyMatches(e.name, q)}
            when={near.length > 5}
            placeholder="Search environments"
            noun="environment"
            testId="project-form-environment-find"
            onlyOne={(e) => {
              onPick(e.id);
              close();
            }}
          >
            {(shown, query) => (
              <>
                {/* Only with nothing typed: *None* is not an environment and
                    cannot match a search for one. */}
                {!query.trim() && (
                  <Row
                    name={ENV.picker.none}
                    ticked={!chosenId}
                    testId="project-form-environment-none"
                    onPick={() => {
                      onPick(null);
                      close();
                    }}
                  />
                )}
                {shown.map((e) => (
                  <Row
                    key={e.id}
                    name={e.name}
                    says={ENV.picker.says(where(e.path, me), e.projects)}
                    ticked={chosenId === e.id}
                    onPick={() => {
                      onPick(e.id);
                      close();
                    }}
                  />
                ))}
              </>
            )}
          </Sift>

          {/* **What it cannot offer it still lists.** A row that simply
              vanishes is how somebody concludes the thing they made a minute
              ago was not saved. Dimmed, never red: it has not failed, it is not
              reachable from here. Outside the scroller, because it is a rule
              about the list rather than more of it. */}
          {far.length > 0 && (
            <div className="shrink-0 border-t border-line-soft pt-1.5">
              <div className="legend px-2.5 pb-1" data-testid="project-form-environment-notin">
                {ENV.picker.notIn(root)}
              </div>
              {far.map((e) => (
                <Far key={e.id} environment={e} me={me} />
              ))}
            </div>
          )}

          {onCreate && (
            <>
              <div className="mx-1 my-1.5 h-px bg-line" />
              <button
                type="button"
                className="mi"
                onClick={() => setMaking(true)}
                data-testid="project-form-environment-new"
              >
                <span className="ic">
                  <Icon of={Plus} size={14} />
                </span>
                <span className="min-w-0 flex-1 truncate">{ENV.picker.new}</span>
              </button>
            </>
          )}
        </Pop>
      )}

      {open && making && onCreate && (
        <Pop anchor={open} align="left" onClose={close} width={328}>
          <MakeOne
            root={root}
            siblings={environments}
            directories={directories}
            onCancel={() => setMaking(false)}
            onDone={(made) => {
              onPick(made.id);
              close();
            }}
            onCreate={onCreate}
          />
        </Pop>
      )}
    </div>
  );
}

function Row({
  name,
  says,
  ticked,
  testId,
  onPick,
}: {
  name: string;
  says?: string;
  ticked: boolean;
  testId?: string;
  onPick: () => void;
}) {
  return (
    <button
      type="button"
      onClick={onPick}
      className="mi"
      role="option"
      aria-selected={ticked}
      data-testid={testId}
    >
      <span className="min-w-0 flex-1">
        <span className="block truncate text-ui text-bone">{name}</span>
        {says && <span className="block truncate text-micro text-mute">{says}</span>}
      </span>
      {ticked && <Icon of={Check} size={14} />}
    </button>
  );
}

/**
 * An environment this project cannot point at.
 *
 * `Move…` is absent here, and that is the one thing this drops from
 * `EnvironmentSection`. The section opens `Sharing` — a sheet — from the row,
 * and it holds that sheet itself rather than letting the row do it, because the
 * popover closes on the first mousedown outside itself. From inside a modal
 * sheet the same move would be a third sheet over a second one, filing an
 * environment in the middle of naming a project. The row says why it is dimmed;
 * moving it is the Environments pane's job and the project page's.
 */
function Far({ environment, me }: { environment: Environment; me: Whoever }) {
  return (
    <div
      className="flex min-h-9 items-center gap-2.5 px-2.5 py-1.5"
      data-testid="project-form-environment-far"
    >
      <span className="min-w-0 flex-1">
        <span className="block truncate text-ui text-dim">{environment.name}</span>
        <span className="block truncate text-micro text-mute">
          {ENV.picker.says(where(environment.path, me), environment.projects)}
        </span>
      </span>
    </div>
  );
}

/**
 * Making one without leaving.
 *
 * The popover's own face rather than a second sheet: one field, one verb, and
 * the way back is the same control that opened it. A nested `NewEnvironment`
 * would put a second Create and a second Cancel inside a sheet that already has
 * a pair in its foot, and the reader would have to work out which pair they
 * were pressing.
 *
 * **The environment is made immediately; the project is not.** Cancelling the
 * project afterwards leaves the environment behind, in Configuration →
 * Environments, which is also what the project page already does. Nothing on
 * screen says so: it is the ordinary behaviour of a thing that exists in its
 * own right, and a sentence warning about it would be the first thing on this
 * sheet that explains the product to the person using it.
 */
function MakeOne({
  root,
  siblings,
  directories,
  onCreate,
  onDone,
  onCancel,
}: {
  root: string;
  siblings: Environment[];
  directories: { slug: string; name: string; id?: string }[];
  onCreate: (name: string, directoryId?: string) => Promise<Environment>;
  onDone: (made: Environment) => void;
  onCancel: () => void;
}) {
  const [name, setName] = useState("");
  const [busy, setBusy] = useState(false);
  const [trouble, setTrouble] = useState<string | null>(null);
  const typed = name.trim();

  /* Where it has to be born, which is wherever the project is. `undefined`
     is the asker's own space — the shape `NewEnvironment` already takes. */
  const [kind, label] = root.split("/");
  const directory = kind === "d" ? directories.find((d) => d.slug === label) : undefined;

  /* Case-insensitively, within the root, the way the index enforces it — and
     the server says the same sentence, so a race is answered with what somebody
     was already reading. */
  const clash =
    !!typed &&
    siblings.some(
      (it) => it.name.toLowerCase() === typed.toLowerCase() && envRoot(it.path) === envRoot(root),
    );
  /* Whose, in the word the refusal puts in front of "already" — the same
     split the name field above makes, and `NewEnvironment`'s own. */
  const taken = clash
    ? directory
      ? ENV.form.duplicateIn(directory.name, typed)
      : ENV.form.duplicate(typed)
    : null;

  const create = async () => {
    if (!typed || clash || busy) return;
    setBusy(true);
    setTrouble(null);
    try {
      onDone(await onCreate(typed, directory?.id));
    } catch (e) {
      setTrouble(why(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="p-1.5" data-testid="project-form-environment-make">
      <div className="fld">
        <label htmlFor="project-form-environment-name">{ENV.form.name}</label>
        <div className="box tight">
          <input
            id="project-form-environment-name"
            autoFocus
            autoComplete="off"
            value={name}
            aria-invalid={clash || undefined}
            placeholder={ENV.form.namePlaceholder}
            onChange={(e) => setName(e.target.value)}
            onKeyDown={(e) => e.key === "Enter" && void create()}
            data-testid="project-form-environment-name"
          />
        </div>
        {/* **The path, not a question about it.** `pathSlug` agrees with
            `ft_core::slug`: the server derives the same label a moment later,
            and a field previewing a different answer is worse than one
            previewing nothing. */}
        <p
          className="truncate font-mono text-micro text-mute"
          data-testid="project-form-environment-path"
        >
          {root}/<b className="font-normal text-dim">{typed ? pathSlug(typed) : ""}</b>
        </p>
        {taken && (
          <p className="bad" data-testid="project-form-environment-taken">
            {taken}
          </p>
        )}
        {trouble && <p className="bad">{trouble}</p>}
      </div>
      <div className="mt-2.5 flex items-center justify-end gap-1">
        <button
          type="button"
          onClick={onCancel}
          className="btn quiet"
          data-testid="project-form-environment-back"
        >
          {ENV.form.cancel}
        </button>
        {/* Dead until there is a name. The disabled state is the requirement:
            no asterisk, no "required" label. */}
        <button
          type="button"
          onClick={() => void create()}
          disabled={!typed || clash || busy}
          className="btn primary disabled:opacity-50"
          data-testid="project-form-environment-create"
        >
          {ENV.form.create}
        </button>
      </div>
    </div>
  );
}
