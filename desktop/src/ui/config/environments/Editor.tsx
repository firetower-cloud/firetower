/**
 * One environment: what a session started from a project pointing at it begins
 * with.
 *
 * **The sections are in the order the session starts in** — clone, inject, run.
 * The file's resolved paths and the strike-through both name repositories, so
 * the repositories are on screen before either of them.
 *
 * **A sibling of `Repos.tsx`'s repository settings, at page scale**, and that
 * is deliberate rather than incidental: an environment is a repository's
 * settings one level up, so the setup script is that field's own textarea with
 * its shipped helper line and the variables divide the same way — the script
 * and the file behind `Save`, each variable written by its own button, because
 * the editor is never handed the values to begin with: a read returns names.
 * One can be asked for — see `Variables` — and what comes back is for looking
 * at, not a field `Save` re-sends.
 *
 * **The filing chip is on this header and not on the list's rows.** A list row
 * opens the environment, so it is a button, and a button cannot contain a
 * button. See the prototype's findings.
 */
import { useMemo, useState } from "react";
import { useQueries } from "@tanstack/react-query";
import { FolderGit2, Plus, Trash2, X } from "lucide-react";
import { Icon } from "~/components/ui";
import { getListRepoEnvQueryOptions } from "~/api/generated/repos/repos";
import type { Environment, Repo } from "~/api/generated/model";
import { useConfirm } from "~/ui/Confirm";
import { Pop } from "~/ui/Pop";
import { WhoCanAccess } from "~/ui/Sharing";
import { Group, Section } from "~/ui/config/bits";
import { COPY } from "~/ui/config/environments/copy";
import { fileFaultFor } from "~/ui/config/environments/rules";
import { Variables } from "~/ui/config/environments/Variables";

export function Editor({
  environment,
  repos,
  busy,
  trouble,
  onSave,
  onSetRepos,
  onAddVariable,
  onPasteVariables,
  onRevealVariable,
  onRemoveVariable,
  onRemove,
}: {
  environment: Environment;
  /** Every repository connected here, so one can be added and ids can be named. */
  repos: Repo[];
  busy?: boolean;
  trouble?: string | null;
  /** The script and the file, which are the two things `Save` owns. */
  onSave: (draft: { setup: string | null; envFile: string | null }) => void;
  onSetRepos: (ids: string[]) => void;
  onAddVariable: (name: string, value: string) => void;
  /** A whole `.env`, as text. Answers the refusal, or nothing when it worked. */
  onPasteVariables: (text: string) => Promise<string | null>;
  /**
   * One value, read back through the one route that hands one back.
   *
   * The value, or nothing when the read was refused — the refusal is already
   * on the page's own `trouble` line by then, which is where this screen says
   * every other one.
   */
  onRevealVariable: (name: string) => Promise<string | null>;
  onRemoveVariable: (name: string) => void;
  onRemove: () => void;
}) {
  const confirm = useConfirm();
  const may = environment.mayAdminister;

  const [setup, setSetup] = useState(environment.setup ?? "");
  const [file, setFile] = useState<string | null>(environment.envFile ?? null);
  const [adding, setAdding] = useState<HTMLElement | null>(null);
  const [saved, setSaved] = useState(false);
  /**
   * The values somebody has asked to see on this environment.
   *
   * **Here rather than in the row, because this component is the one keyed by
   * the environment.** The setup script and the file path are held here for
   * that reason already — React keeps an instance across a move from one
   * environment to the next, and a value left over from the last one, under a
   * variable of the same name, is worse than a stale script.
   */
  const [revealed, setRevealed] = useState<Record<string, string>>({});

  /** Off the screen, and out of the state that keeps it there. */
  const hide = (name: string) =>
    setRevealed(({ [name]: _gone, ...rest }) => rest);

  /** `r_01…` → `acme/web`. A row says the name, never the id. */
  const slugOf = useMemo(() => {
    const by = new Map(repos.map((r) => [r.id, r.slug]));
    return (id: string) => by.get(id) ?? id;
  }, [repos]);

  const mine = environment.repos;
  const slugs = mine.map(slugOf);

  /**
   * What each of this environment's repositories sets for itself.
   *
   * One request per repository, run together and cached per repository, which
   * is the shape `Repos.tsx` already uses for the host listings. It is what the
   * strike reads from, and there is no bulk route for it — a repository's own
   * variables are on a deprecation path and will not be getting one.
   */
  const theirs = useQueries({
    queries: mine.map((id) => ({
      ...getListRepoEnvQueryOptions(id),
      staleTime: 60_000,
    })),
  });
  /* Not memoised. It is read during render and by nothing else — no effect
     depends on it — so a `useMemo` would buy one object identity at the price
     of a dependency array over two arrays, which is the kind that is quietly
     wrong the first time somebody adds a field to it. */
  const repoVariables: Record<string, string[]> = {};
  mine.forEach((id, at) => {
    repoVariables[slugOf(id)] = (theirs[at]?.data as string[] | undefined) ?? [];
  });

  /** Nothing is saved while the path somebody typed cannot be used. */
  const fault = fileFaultFor(file, mine.length);

  const bin = async () => {
    const ok = await confirm({
      testId: "environment-remove",
      title: COPY.remove.title(environment.name),
      body: environment.projects === 0 ? COPY.remove.bodyNone : COPY.remove.body(environment.projects),
      action: COPY.remove.action,
      tone: "danger",
    });
    if (ok) onRemove();
  };

  const notHere = repos.filter((r) => !mine.includes(r.id));

  return (
    <Section
      testId="environment-editor"
      title={environment.name}
      /* Nothing at zero. A page that opens by saying *Used by 0 projects* is
         narrating an absence. */
      note={environment.projects > 0 ? COPY.one.usedBy(environment.projects) : undefined}
      action={
        <>
          {/* **The same chip the rest of the app wears, opening the same
              sheet.** An environment is Placed, so it files the way everything
              else files — and moving it out of a directory breaks the projects
              in it, which is the sentence `Sharing` carries. */}
          <span data-testid="environment-where">
            <WhoCanAccess
              look="chip"
              kind="environment"
              id={environment.id}
              path={environment.path}
              breaks={environment.projects}
            />
          </span>
          {may && (
            <button onClick={() => void bin()} className="btn danger" data-testid="environment-remove-open">
              <Icon of={Trash2} size={14} />
              {COPY.one.remove}
            </button>
          )}
        </>
      }
    >
      <Group
        title={COPY.one.repositories}
        count={mine.length}
        testId="environment-repositories"
      >
        {slugs.map((slug, at) => (
          <div key={mine[at]} className="r">
            <span className="g">
              <Icon of={FolderGit2} size={16} />
            </span>
            <span className="tx">
              <b>{slug}</b>
            </span>
            {may && (
              <span className="hov flex shrink-0 items-center gap-0.5">
                <button
                  onClick={() => onSetRepos(mine.filter((id) => id !== mine[at]))}
                  aria-label={COPY.variables.removeLabel(slug)}
                  className="grid h-6.5 w-6.5 place-items-center rounded-md text-mute hover:bg-overlay hover:text-brick"
                >
                  <Icon of={X} size={14} />
                </button>
              </span>
            )}
          </div>
        ))}
      </Group>

      {/* **`Act` at page scale** — the one thing a section offers, on a row of
          its own at the end of it, on the row grid rather than as a pill in the
          header. The sharing sheet ends both of its sections this way. */}
      {may && (
        <button
          onClick={(e) => setAdding(adding ? null : e.currentTarget)}
          aria-expanded={!!adding}
          data-testid="environment-add-repository"
          className="-mx-3.5 flex w-[calc(100%+28px)] items-center gap-2.5 rounded-xl px-3.5 py-2 text-left text-ui text-mute transition-colors hover:bg-raise hover:text-dim"
        >
          <span className="grid h-[21px] w-[21px] shrink-0 place-items-center rounded-full border border-line bg-overlay">
            <Icon of={Plus} size={12} />
          </span>
          {COPY.one.addRepository}
        </button>
      )}
      {adding && (
        <Pop anchor={adding} align="left" onClose={() => setAdding(null)} width={288}>
          {notHere.length === 0 ? (
            <p className="px-2.5 py-2 text-ui text-mute">
              {repos.length === 0
                ? COPY.repoPicker.nothingImported
                : COPY.repoPicker.allAlreadyHere}
            </p>
          ) : (
            notHere.map((r) => (
              <button
                key={r.id}
                onClick={() => {
                  onSetRepos([...mine, r.id]);
                  setAdding(null);
                }}
                className="mi"
              >
                <span className="ic">
                  <Icon of={FolderGit2} size={14} />
                </span>
                <span className="min-w-0 flex-1 truncate">{r.slug}</span>
              </button>
            ))
          )}
        </Pop>
      )}

      <Variables
        names={environment.variables}
        repos={slugs}
        repoVariables={repoVariables}
        mayAdminister={may}
        file={file}
        onFile={setFile}
        revealed={revealed}
        onAdd={onAddVariable}
        onPaste={onPasteVariables}
        onReveal={(name) => {
          void onRevealVariable(name).then((value) => {
            if (value !== null) setRevealed((held) => ({ ...held, [name]: value }));
          });
        }}
        onHide={hide}
        onReplace={(name, value) => {
          /* The row has already taken it off the screen; this is the state
             behind it. A value read before the write is not the value after
             it. */
          hide(name);
          onAddVariable(name, value);
        }}
        onRemove={(name) => {
          hide(name);
          onRemoveVariable(name);
        }}
      />

      {/* **A textarea and nothing else.** No highlighting, no gutter, no run
          button — `Repos.tsx`'s own field at this page's scale, with the line
          it has carried since it was written. */}
      <Group title={COPY.one.setup} note={COPY.one.setupNote}>
        <textarea
          rows={3}
          value={setup}
          onChange={(e) => setSetup(e.target.value)}
          disabled={!may}
          spellCheck={false}
          aria-label={COPY.one.setup}
          placeholder={COPY.one.setupPlaceholder}
          data-testid="environment-setup"
          className="scroll-slim mt-2.5 min-h-[76px] w-full resize-y rounded-xl border border-line bg-ground px-3.5 py-3 font-mono text-code text-text focus:border-dim focus:outline-none disabled:opacity-60"
        />
      </Group>

      {trouble && <p className="mt-4 text-ui text-brick">{trouble}</p>}

      {may && (
        <div className="mt-6 flex gap-2">
          <button
            disabled={!!fault || busy}
            onClick={() => {
              onSave({ setup: setup.trim() || null, envFile: file?.trim() || null });
              setSaved(true);
              setTimeout(() => setSaved(false), 1400);
            }}
            data-testid="environment-save"
            className="btn primary"
          >
            {busy ? COPY.one.saving : saved ? COPY.one.saved : COPY.one.save}
          </button>
        </div>
      )}
    </Section>
  );
}
