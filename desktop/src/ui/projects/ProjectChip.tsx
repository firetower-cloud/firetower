/**
 * Which project a workspace is going into, on the composer's shelf.
 *
 * **It never says a bare value.** `Project` names the control until one is
 * chosen; `In Acme` once there is one. Neither can be read as a location
 * chip, which says a bare value in mono — `yours`, `d/backend`: `In Acme`
 * carries a preposition and a location never does, and `Project` is the
 * control's own name rather than any value it could hold. So the two cannot
 * be read as the same control even though both are pill-shaped. The glyph is the one that means a group of things and
 * not the one that means people, and the face is the text face and not mono.
 *
 * `.locchip` never appears on this shelf: `StartComposer` has no directory
 * control at all, so the two are never in one row. Where they *are* in one row
 * — the workbench header — the project is above the name in the text face and
 * the location chip is among the controls on the right, in mono.
 *
 * The unset state is the other half of the same argument. A control reading
 * `Project` is legible; one reading nothing is furniture.
 */
import { useState } from "react";
import { ChevronDown, CircleDashed, Layers, Plus } from "lucide-react";
import { Icon } from "~/components/ui";
import type { Project } from "~/api/generated/model";
import { Pop } from "~/ui/Pop";
import { Head, Opt, Sift } from "~/ui/menus";
import { group } from "~/api/workspaces";
import { useSessions } from "~/data";
import { COPY } from "~/ui/projects/copy";
import { byActivity, latestIn } from "~/ui/projects/scope";

export function ProjectChip({
  projects,
  chosen,
  onPick,
  onNew,
}: {
  projects: Project[];
  chosen: Project | null;
  onPick: (project: Project | null) => void;
  /** Making one in the middle of filing something into it. */
  onNew: () => void;
}) {
  const [open, setOpen] = useState<HTMLElement | null>(null);

  return (
    <>
      <button
        type="button"
        onClick={(e) => setOpen(open ? null : e.currentTarget)}
        data-set={!!chosen}
        data-which="project"
        className="chip"
        title={COPY.chip.title}
        data-testid="home-project-chip"
      >
        <span className="grid place-items-center text-mute">
          <Icon of={Layers} size={14} />
        </span>
        <span className="lbl">{chosen ? COPY.chip.set(chosen.name) : COPY.chip.unset}</span>
        <Icon of={ChevronDown} size={12} className="text-mute" />
      </button>
      {open && (
        <Pop anchor={open} onClose={() => setOpen(null)} width={288}>
          <ProjectPanel
            projects={projects}
            chosen={chosen}
            onPick={(p) => {
              setOpen(null);
              onPick(p);
            }}
            onNew={() => {
              setOpen(null);
              onNew();
            }}
          />
        </Pop>
      )}
    </>
  );
}

/**
 * The panel behind the chip.
 *
 * **The scope is named in the heading rather than refused afterwards.** A
 * workspace may only join a project filed under its own root, and the heading
 * is what says which that is — the client asks rather than guessing, which is
 * §8's "deciding in the client what the server decides" read the right way
 * round. Every project is personal in v1, so the heading always reads *Your
 * projects*; it stays a heading so that the day a project can be filed in a
 * directory it has somewhere true to say so.
 *
 * **No pinning.** Order is most recently active workspace first, which puts
 * the one you are working in at the top with nothing to maintain.
 *
 * `New project…` is pinned beside the scroller rather than inside it. With
 * eight projects it was below the fold, and it is the one row that must never
 * be.
 */
export function ProjectPanel({
  projects,
  chosen,
  onPick,
  onNew,
  as = "home-project",
  owned,
  scope,
}: {
  /** The ones this may actually be filed into — already scoped by the caller. */
  projects: Project[];
  chosen: Project | null;
  onPick: (project: Project | null) => void;
  onNew: () => void;
  /**
   * Which contract this instance answers to.
   *
   * **One control, two names.** The composer's shelf and a workspace's own
   * menu ask the same question — which project — and the design contract
   * names them separately because they are reached differently. Building two
   * of this would be the second copy `RowMenu`'s own note warns about, where
   * the pair drift a half-pixel apart within a release; naming one of them
   * twice costs a prop.
   *
   * The one real difference is `Not in a project`: the shelf offers it as a
   * value, because a workspace being started has to be able to go nowhere.
   * The menu does not, because taking a workspace out is its own entry there
   * and a second way to do it on the same card is a card that disagrees with
   * itself.
   */
  as?: "home-project" | "project-picker";
  /**
   * How many projects this person has in total, when `projects` above is a
   * scoped subset of them.
   *
   * **It is the difference that decides which empty line is true.** Nothing
   * offered *and* nothing owned is `None yet.`; nothing offered while owning
   * some is D3 having scoped the list, which is a different sentence. Without
   * this the panel cannot tell the two apart and tells somebody with three
   * projects that they have none.
   *
   * The composer's shelf passes nothing: it starts a workspace in your own
   * space, so the list it is handed is never scoped.
   */
  owned?: number;
  /**
   * Which directory's projects these are, by name — or nothing for your own
   * space, which is the default and what the composer's shelf always is.
   *
   * **The scope named rather than refused afterwards.** A workspace may only
   * join a project filed under its own root, so one filed in Backend is
   * offered Backend's projects and not yours. The heading is what says so,
   * instead of an error after the fact: the client asks rather than guessing,
   * which is §8's "deciding in the client what the server decides".
   */
  scope?: string | null;
}) {
  /* Ordered by what has happened *inside* each project, which is A4. The
     query is the one the rail and the dashboard already hold, so this costs a
     subscription and no request. The ended runs are dropped by `latestIn`
     rather than here, so this list and the rail's cannot disagree. */
  const sessions = useSessions();
  const places = group(sessions.data ?? []).groups.flatMap(([, p]) => p);
  const ordered = byActivity(projects, latestIn(places));
  const shelf = as === "home-project";

  return (
    <div data-testid={shelf ? "home-project-panel" : "project-picker"}>
      <Sift
        items={ordered}
        /* Past five, which is `Sift`'s own rule: a search field over a list
           you can read is furniture pretending to be a control. */
        when={ordered.length > 5}
        match={(p, q) => p.name.toLowerCase().includes(q.trim().toLowerCase())}
        placeholder={COPY.picker.find}
        noun="project"
        onlyOne={onPick}
        testId={`${as}-find`}
      >
        {(shown) => (
          <>
            {shelf && (
              <>
                <Opt
                  on={!chosen}
                  onPick={() => onPick(null)}
                  icon={<Icon of={CircleDashed} size={16} />}
                  /* **The option's own words, not the chip's.** The chip
                     above names the field; this is one choice among the
                     projects below it and has to say what picking it does. */
                  title={COPY.chip.none}
                  /* Named outright rather than off `as`: the shelf is the one
                     place this row is drawn, and `project-picker-none` is
                     already the picker's empty line. */
                  testId="home-project-none"
                />
                <div className="mline" aria-hidden />
              </>
            )}
            <Head>
              <span data-testid={`${as}-scope`}>{COPY.picker.scope(scope)}</span>
            </Head>
            {ordered.length === 0 &&
              (!shelf && owned !== undefined && owned > 0 ? (
                <p className="px-3 py-2 text-ui text-mute" data-testid="project-picker-yours-only">
                  {COPY.picker.samePlaceOnly}
                </p>
              ) : (
                <p
                  className="px-3 py-2 text-ui text-mute"
                  data-testid={shelf ? "home-project-empty" : "project-picker-none"}
                >
                  {COPY.picker.none}
                </p>
              ))}
            {shown.map((p) => (
              <span key={p.id} data-testid={`${as}-${p.id}`}>
                {/* The name and nothing else. A count and a description are
                    what the list page is for; here you are picking where this
                    conversation goes, and `empty` on every row of a young
                    Firetower is noise standing where the answer should be. */}
                <Opt
                  on={chosen?.id === p.id}
                  onPick={() => onPick(p)}
                  icon={<Icon of={Layers} size={16} />}
                  title={p.name}
                />
              </span>
            ))}
          </>
        )}
      </Sift>
      <div className="shrink-0 border-t border-line-soft p-1">
        <button type="button" onClick={onNew} className="prow tight" data-testid={`${as}-new`}>
          <span className="shrink-0 text-dim">
            <Icon of={Plus} size={16} />
          </span>
          <span className="min-w-0 flex-1 text-left text-ui text-bone">{COPY.picker.new}</span>
        </button>
      </div>
    </div>
  );
}
