/**
 * Configuration → Environments. Under **Code**, beside Repositories.
 *
 * An environment is default repositories, a setup script and variables — a
 * repository's settings one level up — so it belongs beside them rather than
 * under Credentials with the vault.
 *
 * Three faces and one address each: the list, one environment, and the form
 * that makes one. `new` cannot be an id — they are minted `env_<ulid>` — so the
 * one word is safe to spend, which is the argument `/projects/new` already
 * makes.
 *
 * ## No filing chip on a row
 *
 * The rows are buttons, like Repositories' own, so the whole of a row opens the
 * environment — **which rules out `WhoCanAccess` here, because a button cannot
 * contain a button.** The path is drawn as a fact and the chip lives on the
 * editor's header, where there is room for it. This is the one place the reuse
 * instruction did not fit; the prototype's findings say so and say what the fix
 * would be if a filing chip on a navigating row is ever wanted: a row primitive
 * that is a div with a full-bleed target behind its own content, which is a
 * change to `bits.tsx`'s `Row` rather than to this feature.
 */
import { useState } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { ChevronRight, Layers, Plus } from "lucide-react";
import { Icon } from "~/components/ui";
import { useMe } from "~/api/generated/auth/auth";
import { useDirectories, useRepos, why } from "~/data";
import { navigate } from "~/shims/next-navigation";
import { pathSlug, where } from "~/filing";
import { Blank, Rows, Section } from "~/ui/config/bits";
import {
  getOneEnvironmentQueryKey,
  useChangeEnvironment,
  useCreateEnvironment,
  useDeleteEnvironment,
  useRemoveEnvironmentVariable,
  useSetEnvironmentRepos,
  useSetEnvironmentVariable,
  useSetEnvironmentVariables,
} from "~/api/generated/environments/environments";
import { useRevealSecret } from "~/api/generated/secrets/secrets";
import type { Environment } from "~/api/generated/model";
import { COPY } from "~/ui/config/environments/copy";
import { permissionRoot, vaultScope } from "~/ui/config/environments/rules";
import { Editor } from "~/ui/config/environments/Editor";
import { useEnvironment, useEnvironments, useRefreshEnvironments } from "~/ui/config/environments/feed";
import { getListEnvironmentsQueryKey } from "~/api/generated/environments/environments";

const HOME = "/configuration/environments";

export function Environments({ open }: { open?: string | null }) {
  if (open === "new") return <NewEnvironment root={null} />;
  if (open) return <OneEnvironment id={open} />;
  return <TheList />;
}

/* ── The list ──────────────────────────────────────────────────────────── */

function TheList() {
  const feed = useEnvironments();
  const me = useMe().data?.user;

  return (
    <Section
      testId="environments"
      title={COPY.page.title}
      /* **Not drawn when the body is a `Blank` carrying the same action.** A
         page that offers one thing twice is a page that has said it twice. */
      action={
        feed.data.length > 0 ? (
          <button onClick={() => navigate(`${HOME}/new`)} className="btn plain" data-testid="environments-new">
            <Icon of={Plus} size={14} />
            {COPY.page.new}
          </button>
        ) : undefined
      }
    >
      <Rows
        feed={feed}
        empty={
          <Blank
            icon={Layers}
            title={COPY.page.emptyTitle}
            testId="environments-empty"
            action={
              <button onClick={() => navigate(`${HOME}/new`)} className="btn primary">
                <Icon of={Plus} size={14} />
                {COPY.page.new}
              </button>
            }
          />
        }
        onRetry={feed.refetch}
      >
        <div className="lrows" data-testid="environments-rows">
          {feed.data.map((it) => (
            <button key={it.id} onClick={() => navigate(`${HOME}/${it.id}`)} className="r">
              <span className="g">
                <Icon of={Layers} size={16} />
              </span>
              <span className="tx">
                <b>{it.name}</b>
                <s>{COPY.page.holds(it.variables.length, it.repos.length)}</s>
              </span>
              {/* A fact, not a control. See this module's own header. */}
              <span className="path">{where(it.path, me)}</span>
              <span className="said">{COPY.page.projects(it.projects)}</span>
              <span className="g text-mute">
                <Icon of={ChevronRight} size={14} />
              </span>
            </button>
          ))}
        </div>
      </Rows>
    </Section>
  );
}

/* ── One ───────────────────────────────────────────────────────────────── */

function OneEnvironment({ id }: { id: string }) {
  const one = useEnvironment(id);
  const repos = useRepos();
  const refresh = useRefreshEnvironments(id);
  const cache = useQueryClient();
  const change = useChangeEnvironment();
  const setRepos = useSetEnvironmentRepos();
  const setVariable = useSetEnvironmentVariable();
  const setVariables = useSetEnvironmentVariables();
  const dropVariable = useRemoveEnvironmentVariable();
  /**
   * **The Vault screen's route, not a second one.**
   *
   * `POST /api/v1/secrets/{scope}/{name}/reveal` is the one route in the
   * product that hands a stored value back, and it writes a `Reveal` into the
   * access log before it answers. An environment's variables are rows in it at
   * `environment:<id>`, so there was never anything to add here — only a
   * screen that asked. The level is the server's: `api::secrets::reaching`
   * wants admin on the environment, which is what `mayAdminister` draws the
   * control for.
   */
  const reveal = useRevealSecret();
  const remove = useDeleteEnvironment();
  const [trouble, setTrouble] = useState<string | null>(null);

  /* **No title until there is a name to put in it**, which is the argument
     `ProjectPage` makes: a heading that says nothing is worse than a page that
     has not arrived, and the rows are the shape of the rows. An environment
     that cannot be read is the pane's own bad answer and replaces the body,
     under the pane's name rather than under a blank one. */
  if (one.loading) {
    return (
      <Section testId="environment-editor" title="" settling settlingTestId="environment-loading">
        {null}
      </Section>
    );
  }
  if (!one.data) {
    return (
      <Section
        testId="environment-editor"
        title={COPY.page.title}
        trouble={one.trouble ?? "error"}
        error={one.error}
        onRetry={one.refetch}
      >
        {null}
      </Section>
    );
  }

  const said = (e: unknown) => setTrouble(why(e));
  /* Every write refreshes both reads and reports its own refusal. One wrapper
     rather than six copies of the same two lines. */
  const after = { onSuccess: () => void refresh(), onError: said };

  /**
   * A pasted file, **in one write**.
   *
   * `PUT .../variables` takes the text and `ft_core::dotenv::parse` reads it,
   * which is the one implementation of the quoting. It is one `put_all`
   * transaction, so a refused set stores nothing — there is no partial state to
   * describe and nothing to reconcile.
   *
   * It answers the **updated environment**, so the names come straight back and
   * the page does not have to ask again; only the list's row, which carries the
   * count, is invalidated. The refusal is handed to the panel rather than the
   * page, because it names a line in the file the panel is holding.
   */
  const paste = async (text: string): Promise<string | null> => {
    try {
      const after = await setVariables.mutateAsync({ id, data: { dotenv: text } });
      cache.setQueryData(getOneEnvironmentQueryKey(id), after);
      await cache.invalidateQueries({ queryKey: getListEnvironmentsQueryKey() });
      return null;
    } catch (e) {
      return why(e);
    }
  };

  return (
    /* **Keyed by the environment**, because the editor holds the script and the
       file path in its own state and React would otherwise keep one instance
       across a move from this environment to the next — handing somebody the
       previous one's setup script under the new one's name. */
    <Editor
      key={one.data.id}
      environment={one.data}
      repos={repos.data}
      busy={change.isPending}
      trouble={trouble}
      onSave={(draft) => {
        setTrouble(null);
        /* **The name goes back up unchanged.** `EnvironmentEdit` is the whole
           record and an absent name is not "leave it alone"; this screen does
           not rename, so it sends what is there. */
        change.mutate(
          { id, data: { name: one.data!.name, description: one.data!.description ?? null, ...draft } },
          after,
        );
      }}
      onSetRepos={(ids) => {
        setTrouble(null);
        setRepos.mutate({ id, data: { repos: ids } }, after);
      }}
      onAddVariable={(name, value) => {
        setTrouble(null);
        setVariable.mutate({ id, name, data: { value } }, after);
      }}
      onPasteVariables={(text) => {
        setTrouble(null);
        return paste(text);
      }}
      onRevealVariable={async (name) => {
        setTrouble(null);
        try {
          return (await reveal.mutateAsync({ scope: vaultScope(id), name })).value;
        } catch (e) {
          /* **Said out loud.** A control that answers a refusal with nothing
             is how "pressing it does nothing" gets reported; the refusal goes
             on the page's own line, with every other one. */
          said(e);
          return null;
        }
      }}
      onRemoveVariable={(name) => {
        setTrouble(null);
        dropVariable.mutate({ id, name }, after);
      }}
      onRemove={() =>
        remove.mutate({ id }, { onSuccess: () => navigate(HOME), onError: said })
      }
    />
  );
}

/* ── Making one ────────────────────────────────────────────────────────── */

/**
 * A name, and the path it will have. **Nothing else.**
 *
 * *Where it lives* was a row of directory pills here and it has gone. Nothing
 * else in Firetower picks a directory at creation — a machine, a subscription,
 * a secret and a project are all made yours and filed afterwards, from the chip
 * — and an environment is Placed identically, so it is created identically.
 *
 * **The path is the answer to "where".** It inherits the root of wherever it
 * started: from a project in `d/backend` it reads `d/backend/…` and the thing
 * is pickable the moment it exists; from Configuration it reads `u/you/…`. The
 * line is the whole of what the removed step was asking, answered rather than
 * asked.
 *
 * Which leaves one residual cost the prototype's findings name and do not hide:
 * made from Configuration, an environment lands in your own space and a team
 * project cannot point at it. The person finds out at the picker, where the row
 * is listed, dimmed, and carries *Move…* — a recoverable wrong turn rather than
 * a dead end.
 */
export function NewEnvironment({
  root,
  directoryId,
  onDone,
  onCancel,
}: {
  /**
   * The root it is inherited into, as it appears in a path — `d/backend`, or
   * `null` for the signed-in person's own space.
   */
  root: string | null;
  /** The directory that root belongs to, when it is one. The server takes the id. */
  directoryId?: string;
  /** Where to go once it exists. The pane navigates to the editor. */
  onDone?: (environment: Environment) => void;
  onCancel?: () => void;
}) {
  const me = useMe().data?.user;
  const { data: directories } = useDirectories();
  const siblings = useEnvironments();
  const creating = useCreateEnvironment();
  const [name, setName] = useState("");
  const [trouble, setTrouble] = useState<string | null>(null);

  const mine = root ?? `u/${me?.slug ?? ""}`;
  const typed = name.trim();

  /**
   * That name is taken where this would go, said while it is being typed.
   *
   * The server refuses it too and says the same sentence; this is the half that
   * arrives before the button rather than after it. Case-insensitively, because
   * the rule is: names are unique per permission root, case-insensitively, so
   * two people may each have an `Acme` in their own space.
   */
  const clash =
    !!typed &&
    siblings.data.some(
      (it) =>
        it.name.toLowerCase() === typed.toLowerCase() &&
        permissionRoot(it.path) === permissionRoot(mine),
    );
  const directory = directories.find((d) => `d/${d.slug}` === mine);
  const taken = clash
    ? directory
      ? COPY.form.duplicateIn(directory.name, typed)
      : COPY.form.duplicate(typed)
    : null;

  const create = () => {
    if (!typed || clash) return;
    setTrouble(null);
    creating.mutate(
      { data: { name: typed, ...(directoryId ? { directoryId } : {}) } },
      {
        onSuccess: (made) => {
          if (onDone) onDone(made);
          else navigate(`${HOME}/${made.id}`);
        },
        onError: (e) => setTrouble(why(e)),
      },
    );
  };

  return (
    <Section testId="environment-new" title={COPY.form.title}>
      <div className="form">
        <div className="fld">
          <label htmlFor="environment-name">{COPY.form.name}</label>
          <div className="box">
            <input
              id="environment-name"
              autoFocus
              value={name}
              onChange={(e) => setName(e.target.value)}
              onKeyDown={(e) => e.key === "Enter" && create()}
              placeholder={COPY.form.namePlaceholder}
              autoComplete="off"
            />
          </div>
          {/* **The path, not a question about it.** `pathSlug` has to agree
              with `ft_core::slug` — the server derives the same label a moment
              later, and a field previewing a different answer is worse than one
              previewing nothing. */}
          <p className="mt-0.5 font-mono text-code text-mute" data-testid="environment-path">
            {mine}/<b className="font-normal text-dim">{typed ? pathSlug(typed) : ""}</b>
          </p>
          {taken && <p className="err" data-testid="environment-name-taken">{taken}</p>}
          {trouble && <p className="err">{trouble}</p>}
        </div>
        <div className="flex items-center gap-2">
          {/* **Dead until there is a name.** The disabled state is the
              requirement: no asterisk, no "required" label. */}
          <button
            disabled={!typed || clash || creating.isPending}
            onClick={create}
            className="btn primary"
            data-testid="environment-create"
          >
            {COPY.form.create}
          </button>
          <button onClick={() => (onCancel ? onCancel() : navigate(HOME))} className="btn quiet">
            {COPY.form.cancel}
          </button>
        </div>
      </div>
    </Section>
  );
}
