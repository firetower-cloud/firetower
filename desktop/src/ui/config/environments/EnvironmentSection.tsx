/**
 * Which environment every session in this project starts with.
 *
 * **The entry point**, and the only place a project's pointer is set. Nothing
 * in the section is editable: it says what the bundle is, and `Edit` is the one
 * way through to changing it.
 *
 * **Names, not counts.** The reader is deciding whether this is the right
 * bundle, so the sheet lists the variables rather than saying `4 variables`.
 * Values never appear, here or anywhere.
 *
 * **Off states draw nothing.** Pick *None* and the sheet, the chip and *Edit*
 * all go. No empty plate, no sentence.
 *
 * ## One root, shown as a position
 *
 * D3: a project may only point at an environment under its own permission root.
 * The picker does not offer what the server would refuse — **but what it cannot
 * offer it still lists**, under `Not in d/backend`, dimmed, with the way out on
 * the row. A row that simply vanishes is how somebody concludes the thing they
 * made a minute ago was not saved; `Repos.tsx` shipped that bug and the comment
 * is still in it.
 *
 * *Move…* opens `Sharing` at *Where it lives* for that environment. Nothing new
 * is drawn, and `docs/which-surface.md` is explicit that reaching the filing
 * flow from where you are standing is in keeping.
 */
import { useState } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { Check, ChevronDown, Plus } from "lucide-react";
import { Icon } from "~/components/ui";
import {
  useDeselectEnvironment,
  useSelectEnvironment,
} from "~/api/generated/environments/environments";
import type { Environment, Project } from "~/api/generated/model";
import { useMe } from "~/api/generated/auth/auth";
import { useDirectories, useRepos, why } from "~/data";
import { where } from "~/filing";
import { Pop } from "~/ui/Pop";
import { Sharing, WhoCanAccess } from "~/ui/Sharing";
import { Facts } from "~/ui/config/bits";
import { COPY } from "~/ui/config/environments/copy";
import { permissionRoot, reachableFrom } from "~/ui/config/environments/rules";
import { NewEnvironment } from "~/ui/config/environments/Environments";
import { useEnvironments } from "~/ui/config/environments/feed";
import { navigate } from "~/shims/next-navigation";

export function EnvironmentSection({
  project,
  /**
   * Which environment it points at.
   *
   * **A field `Project` does not have yet.** The column exists —
   * `projects.environment_id`, merged with the data layer — and the read model
   * has not been widened to return it. Passed in rather than read here so the
   * one place that has to change when it is, is `ProjectPage`.
   */
  environmentId,
}: {
  project: Project;
  environmentId: string | null;
}) {
  const feed = useEnvironments();
  const me = useMe().data?.user;
  const [open, setOpen] = useState<HTMLElement | null>(null);
  const [making, setMaking] = useState(false);
  /**
   * The one being filed somewhere else.
   *
   * **Held by the section, not by the row that asked for it.** The sheet is a
   * scrim over the window and the row is inside a popover that closes on the
   * first mousedown outside itself — so a sheet mounted by the row would be
   * unmounted by its own first click.
   */
  const [moving, setMoving] = useState<Environment | null>(null);
  const [trouble, setTrouble] = useState<string | null>(null);
  /* Two routes, because they are two acts: pointing at one is `Admin` on the
     project *and* D3 on the environment, and stopping is neither — see
     `deselectEnvironment`. */
  const select = useSelectEnvironment();
  const deselect = useDeselectEnvironment();
  const cache = useQueryClient();
  /* Everything, for `Sharing`'s reason: which environment a project starts
     with is on the project page, the rail and the project list, and naming
     them is how one of them keeps showing the old answer. */
  const after = {
    onSuccess: () => void cache.invalidateQueries(),
    onError: (e: unknown) => setTrouble(why(e)),
  };

  const { data: directories } = useDirectories();
  const root = permissionRoot(project.path);
  const directory = directories.find((d) => `d/${d.slug}` === root);

  const chosen = feed.data.find((e) => e.id === environmentId) ?? null;
  /**
   * It points at one, and this reader cannot see it.
   *
   * **Three states, not two.** `chosen` is `null` for both "points at nothing"
   * and "points at something I may not read", and drawing `None` for the
   * second told somebody their sessions start bare. They do not start at all:
   * `starting_point` answers `Unreadable` and `api::sessions` refuses the
   * launch. The pointer is what tells them apart, and it is on the project
   * whether or not the environment is on the list.
   *
   * Only once the list has arrived. While it is loading everything is absent
   * from it, and a refusal drawn over a request still in flight is a screen
   * that cries wolf on every open.
   */
  const unreadable = !!environmentId && !chosen && !feed.loading && !feed.error;
  /**
   * Whether `None` is a thing this screen knows.
   *
   * **Only the pointer says it.** A list that has not arrived holds nothing,
   * and an unreadable environment is not in the one that has — so `chosen`
   * being null is not an answer, and reading it as one is the defect. The
   * button names the field instead whenever there is a pointer it cannot
   * resolve, which covers the moment before the list lands as well as the
   * reader who may never see it.
   */
  const pointsAtNothing = !environmentId;
  /* D3, asked before a choice is offered rather than after it is made. Both
     halves, because the picker draws both. See `reachableFrom`. */
  const { near, far } = reachableFrom(project.path, feed.data);

  if (making) {
    return (
      <NewEnvironment
        root={root}
        directoryId={directory?.id}
        onCancel={() => setMaking(false)}
        onDone={(made) => {
          setMaking(false);
          select.mutate({ id: project.id, data: { environmentId: made.id } }, after);
        }}
      />
    );
  }

  const pick = (id: string | null) => {
    setOpen(null);
    setTrouble(null);
    if (id === null) deselect.mutate({ id: project.id }, after);
    else select.mutate({ id: project.id, data: { environmentId: id } }, after);
  };

  return (
    <section className="sect" data-testid="project-environment">
      <div className="hd">
        <h2>{COPY.picker.title}</h2>
      </div>

      <div className="mt-3 flex flex-wrap items-center gap-2">
        <button
          onClick={(e) => setOpen(open ? null : e.currentTarget)}
          aria-expanded={!!open}
          className="btn plain"
          data-testid="project-environment-pick"
        >
          {/* **Never `None` for a pointer that is set.** The control still
              opens, because clearing it is the one way out of this state and
              the server keeps it open deliberately: `deselect` asks `Admin` on
              the project and *nothing* of the environment, "so somebody who
              administers a project can always get it out of a configuration
              they cannot read". Taking the control away here would shut the
              door the server left open. It names the field rather than a value
              it cannot read — the convention `COPY.chip.unset` states. */}
          {chosen ? chosen.name : pointsAtNothing ? COPY.picker.none : COPY.picker.title}
          <span className="text-mute">
            <Icon of={ChevronDown} size={14} />
          </span>
        </button>

        {chosen && (
          <span data-testid="project-environment-where">
            <WhoCanAccess
              look="chip"
              kind="environment"
              id={chosen.id}
              path={chosen.path}
              breaks={chosen.projects}
            />
          </span>
        )}

        {chosen && (
          <button
            onClick={() => navigate(`/configuration/environments/${chosen.id}`)}
            className="btn quiet ml-auto"
            data-testid="project-environment-edit"
          >
            {COPY.picker.edit}
          </button>
        )}
      </div>

      {/* What the launch will say, said before somebody presses it. In the
          facts sheet's place, because it is what there is to know about what
          this project starts with. */}
      {unreadable && (
        <p className="mt-3 max-w-[72ch] text-ui text-dim" data-testid="project-environment-unreadable">
          {COPY.picker.unreadable}
        </p>
      )}

      {trouble && <p className="mt-2 text-ui text-brick" data-testid="project-environment-trouble">{trouble}</p>}

      {open && (
        <Pop anchor={open} align="left" onClose={() => setOpen(null)} width={328}>
          <Row
            name={COPY.picker.none}
            ticked={chosen === null}
            onPick={() => pick(null)}
          />
          {near.map((e) => (
            <Row
              key={e.id}
              name={e.name}
              says={COPY.picker.says(where(e.path, me), e.projects)}
              ticked={chosen?.id === e.id}
              onPick={() => pick(e.id)}
            />
          ))}

          {far.length > 0 && (
            <>
              <div className="mx-1 my-1.5 h-px bg-line" />
              <div className="legend px-2.5 pt-1.5 pb-1" data-testid="project-environment-notin">
                {COPY.picker.notIn(root)}
              </div>
              {far.map((e) => (
                <Far
                  key={e.id}
                  environment={e}
                  me={me}
                  onMove={() => {
                    setOpen(null);
                    setMoving(e);
                  }}
                />
              ))}
            </>
          )}

          <div className="mx-1 my-1.5 h-px bg-line" />
          <button
            onClick={() => {
              setOpen(null);
              setMaking(true);
            }}
            className="mi"
            data-testid="project-environment-new"
          >
            <span className="ic">
              <Icon of={Plus} size={14} />
            </span>
            <span className="min-w-0 flex-1 truncate">{COPY.picker.new}</span>
          </button>
        </Pop>
      )}

      {chosen && <Sheet environment={chosen} />}

      {/* `Sharing` unchanged, opened at *Where it lives*: the directory list, a
          new directory, and the confirmation that says who gains, who loses and
          which projects stop starting with it. */}
      {moving && (
        <Sharing
          kind="environment"
          id={moving.id}
          breaks={moving.projects}
          at="places"
          onClose={() => setMoving(null)}
        />
      )}
    </section>
  );
}

function Row({
  name,
  says,
  ticked,
  onPick,
}: {
  name: string;
  says?: string;
  ticked: boolean;
  onPick: () => void;
}) {
  return (
    <button onClick={onPick} className="mi">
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
 * **Dimmed, never red**: it has not failed, it is not reachable from here —
 * `STYLE.md`'s own rule for the same shape of fact about a server behind a VPN.
 *
 * The row does not navigate, so the control on it may be a button — which is
 * the inverse of the list's problem, and the reason the way out can live here
 * at all.
 */
function Far({
  environment,
  me,
  onMove,
}: {
  environment: Environment;
  me: { slug: string; role: string } | undefined;
  onMove: () => void;
}) {
  return (
    <div className="flex min-h-9 items-center gap-2.5 px-2.5 py-1.5">
      <span className="min-w-0 flex-1">
        <span className="block truncate text-ui text-dim">{environment.name}</span>
        <span className="block truncate text-micro text-mute">
          {COPY.picker.says(where(environment.path, me), environment.projects)}
        </span>
      </span>
      <button
        onClick={onMove}
        className="h-6 shrink-0 rounded-md px-2 text-meta text-dim hover:bg-overlay hover:text-text"
        data-testid="project-environment-move"
      >
        {COPY.picker.move}
      </button>
    </div>
  );
}

/**
 * What is in it, read rather than changed.
 *
 * The `File` row is absent when it writes none: absence is the state, and a row
 * reading *File — none* is a sentence about nothing.
 */
function Sheet({ environment }: { environment: Environment }) {
  const repos = useRepos();
  const slugOf = (id: string) => repos.data.find((r) => r.id === id)?.slug ?? id;
  const slugs = environment.repos.map(slugOf);
  const file = environment.envFile;

  return (
    <div data-testid="project-environment-facts">
      <Facts
        of={[
          [COPY.picker.factVariables, environment.variables.join(", "), true],
          ...(file
            ? ([
                [
                  COPY.picker.factFile,
                  <span key="file" className="text-dim">
                    {slugs.map((slug) => (
                      <span key={slug} className="block">
                        <span className="text-mute">{slug}/</span>
                        {file}
                      </span>
                    ))}
                  </span>,
                  true,
                ],
              ] as [string, React.ReactNode, boolean][])
            : []),
          [COPY.picker.factRepositories, slugs.join(", "), true],
          [COPY.picker.factSetup, environment.setup ?? "", true],
        ]}
      />
    </div>
  );
}
