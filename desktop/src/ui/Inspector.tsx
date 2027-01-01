/**
 * The right rail: the plan and the links, and what is in the workspace.
 *
 * Two tabs rather than two panes, because they are two answers to the same
 * question — what has this agent actually done — and you want one of them at
 * a time while you read the conversation beside it.
 *
 * **There were four. Diff and Ship have both gone, on the owner's
 * instruction**: *"The Diff and Ship sections from the right bar should be
 * removed. They are useless."* They came out on two branches and landed
 * together, so the two notes below are one decision read twice.
 *
 * **Diff** drew the branch's whole patch in 344px beside a conversation that
 * was already saying what changed, file by file, in the rows the agent writes
 * as it works — a second, narrower place to read the same thing. A changed
 * file in the transcript opens *the file* in a tab now, where there is room
 * for it, and the gutter there marks what is not committed yet (see the note
 * on `since` below, which is the one thing this costs). The keeping-a-note
 * control that lived on a diff row went with it; noting a line of a file is
 * `Annotate.tsx`, the other half of the same gesture and always the one with
 * the room.
 *
 * **Ship** committed the working tree, pushed the branch and opened the pull
 * request, off `session_work` — so with it gone there is no way to do any of
 * those three from this application at all. That is a capability dropped
 * deliberately, not an oversight, and `scripts/check-hook-delta.mjs`'s
 * `REMOVED` is where the record lives.
 *
 * **Both APIs are kept.** `api/ship.ts` reduces a session's checkouts to one
 * stage and one honest label, which is the part of that screen that was hard
 * to get right and is not recoverable from the endpoints. `session_diff` and
 * `useDiff` still answer, the tree below reads them for the added/modified
 * marks and `FileTab` reads them for an open file's gutter, and every server
 * route is untouched.
 *
 * **But `since=Base` is no longer asked for anywhere, and that is a real
 * loss.** `DiffSince` has two answers (`ft-core/src/lib.rs`): `Base` is
 * everything since the branch left its base, committed or not — what a pull
 * request would carry — and `Head` is the working tree alone, what an editor
 * marks. The Diff tab was the only caller that ever asked for `Base`. Both
 * surviving callers pass `"Head"`, so **a file the agent changed and then
 * committed mid-session stops being marked**: it is not in the tree's marks
 * and not in that file's gutter, because as far as the working tree is
 * concerned it is no longer changed. On a long session that commits as it
 * goes, the marks say what has happened since the last commit and not what
 * the session has done.
 *
 * That follows from removing the panel rather than being a defect in what is
 * left, and it is written down here so somebody meeting it finds it said
 * rather than thinking they have found a bug. Putting the branch's view back
 * is `useDiff(session)` — the default is still `Base` — and a surface to draw
 * it in.
 *
 * On a connected server the tree reads the worker one directory at a time off
 * `list_files`, and its change marks off `session_diff`.
 */
import { useEffect, useMemo, useState } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { ChevronRight, FolderDown, FolderTree, Loader2, PanelRightClose } from "lucide-react";
import { useListFiles } from "~/api/generated/sessions/sessions";
import type { Artifact, FileEntry, Session } from "~/api/generated/model";
import type { Member } from "~/ui/team-tree";
import { OverviewTab, OverviewIcon } from "~/ui/OverviewTab";
import type { Unpublished } from "~/ui/artifacts/publishing";
import { useDiff } from "~/data";
import { why } from "~/data";
import { FileGlyph } from "~/ui/FileGlyph";
import { ContextMenu, useMenu } from "~/ui/ContextMenu";
import { downloadArchive, downloadFile, type SavePhase } from "~/api/download";
import { IconButton } from "~/components/ui";
import { Note } from "~/ui/config/bits";

const TABS = [
  { id: "overview", label: "Overview", icon: OverviewIcon },
  { id: "files", label: "Files", icon: FolderTree },
] as const;

export type TabId = (typeof TABS)[number]["id"];

/**
 * Which tabs this workspace has — which, for the moment, is all of them.
 *
 * **Both gates went with the tabs they gated, and they went on separate
 * branches.** Diff took `hasRepo`: of no checkouts it is empty by
 * construction, so on a bare agent it was a panel that could only ever say
 * nothing. Ship took `mayAct` as well: a commit goes out under the session
 * owner's git identity, so the tab was the owner's and not the workspace's.
 * Neither tab exists now, and neither Overview nor Files has ever been gated
 * on anything — Overview always has the plan, the branch and the links, and
 * Files is the whole of what a bare agent has.
 *
 * So this filters nothing, and it takes no arguments because an argument
 * nothing reads is worse than none: it reads as a rule still being applied.
 *
 * **It is kept rather than folded into `TABS`**, which is the call worth
 * saying out loud, because a function that returns its input looks like
 * something to delete. Three things point at it — `App.tsx`, `Rail.tsx` and
 * `installed-only.test.tsx` all name this pair as the precedent for a
 * component exporting the rule it is drawn from — and a gated tab is the
 * likelier next change than no tabs at all. Putting a gate back is an
 * argument here and a type error at both callers, which is the seam doing its
 * job; deleting it would make that a rewrite.
 */
export function tabsFor(): typeof TABS[number][] {
  return [...TABS];
}

/**
 * The tab to draw, given the one that was remembered.
 *
 * **Its fallback cannot fire in the product as it stands, and it is kept
 * anyway.** Saying so rather than leaving somebody to work it out: `TabId` is
 * read off `TABS`, `tabsFor` returns all of `TABS`, and `Workbench` holds the
 * remembered tab in a `useState<Side>` that only ever takes a drawn tab's id
 * — from the tab strip or from `⌃2`. So every value this can be handed is in
 * the list, and it returns its argument.
 *
 * Two things would make it fire again, and both are ordinary: **a tab gated
 * on something** — which is what Diff and Ship were until this release, and
 * is how the fallback earned its place — or **the remembered tab being
 * persisted**, which it is not today but is the obvious next request, because
 * `side` resets to Overview on every reload. Either one reintroduces a tab
 * that is remembered and not drawn, which is an empty panel under a strip
 * that does not list it.
 *
 * It is a guard rather than a check: a guard that never fires costs a line,
 * and the cost of not having it is a blank pane nobody can explain.
 * `inspector-tabs.test.ts` exercises it with casts, which is the only way in
 * now, and says so.
 *
 * Falling back to the first one still standing keeps `TABS` the only place
 * the order is written down.
 */
export function shownTab(tabs: readonly { id: TabId }[], remembered: TabId): TabId {
  return tabs.some((t) => t.id === remembered) ? remembered : (tabs[0]?.id ?? "files");
}

export function Inspector({
  session,
  workspace,
  tab,
  onTab,
  onOpenFile,
  onClose,
  width,
  lead = null,
  team = [],
  artifacts = [],
  publishing,
  onOpenArtifact,
}: {
  session: Session;
  workspace: string;
  tab: TabId;
  onTab: (t: TabId) => void;
  onOpenFile: (path: string, keep?: boolean) => void;
  onClose: () => void;
  width?: number;
  /** The manager that started this one, when it is a child — the level up. */
  lead?: Session | null;
  /** The children this workspace spawned, for the Overview tab. */
  team?: Member[];
  /** Artifacts this workspace produced, for the Overview tab. */
  artifacts?: Artifact[];
  /**
   * What the workspace's publishing watcher has to report, when it has
   * something. `undefined` is the ordinary case and draws nothing.
   */
  publishing?: Unpublished[];
  onOpenArtifact?: (id: string, title: string) => void;
}) {
  /* **Nothing is read off the session to decide the strip any more.** This
     was two lines — `session.maySpeak` for Ship and `session.checkouts` for
     Diff — and both went with the tab they gated. `tabsFor` says what is left
     of that argument.

     `useMemo` over a constant is not worth keeping either: the array is built
     once per render from a frozen table, and the memo only existed to hold
     the filter's answer still. `shownTab` reads it and nothing else does. */
  const tabs = tabsFor();
  const shown: TabId = shownTab(tabs, tab);

  /* **Names only, and the only diff this panel reads now.** The tree marks
     each file added or modified and reads nothing else — a few hundred bytes
     on an eight-second poll where whole patches were megabytes, and the worker
     never runs `git diff` at all.

     The second call that used to sit above this one was the Diff tab's, the
     full `since=Base` patch set. It went with the tab. Deleting *this* one
     instead is the quiet way to break the Files tab — the tree still draws
     and every row still opens, it just stops saying where the work is — so
     `files-tab-marks.test.tsx` holds the marks to it. */
  const pending = useDiff(session, "Head", true);
  /* The tree marks what is not committed yet — the editor's sense of "changed". */
  const changed = useMemo(() => new Map(pending.data.map((d) => [d.at, d.fresh === true])), [pending.data]);

  return (
    /* A full-height column of its own, on the desk's colour — `min-h-0`
       because `.insp → .iscroll` is one of the chains that needs it. */
    <aside style={{ width: width ?? 344 }} className="flex min-h-0 shrink-0 flex-col bg-ground">
      {/* **Plain text with an underline**, not boxed chips with an icon each.
          The index of a panel should not compete with the panel. */}
      <div className="itabs" role="tablist">
        {tabs.map((t) => (
          <button key={t.id} role="tab" aria-selected={shown === t.id} onClick={() => onTab(t.id)} className="itab">
            {t.label}
            {shown === t.id && <span className="ul" />}
          </button>
        ))}
        <span className="right">
          <IconButton of={PanelRightClose} onClick={onClose} label="Hide the inspector" />
        </span>
      </div>

      <div className="scroll-slim min-h-0 flex-1 overflow-y-auto">
        {shown === "files" && <LiveTree sessionId={session.id} changed={changed} onOpenFile={onOpenFile} />}
        {shown === "overview" && <OverviewTab session={session} lead={lead} team={team} artifacts={artifacts} publishing={publishing} onOpenArtifact={onOpenArtifact ?? (() => {})} />}
      </div>
    </aside>
  );
}

/* ── Files, off the worker ─────────────────────────────────────────────── */

function LiveTree({ sessionId, changed, onOpenFile }: { sessionId: string; changed: Map<string, boolean>; onOpenFile: (p: string, keep?: boolean) => void }) {
  const cache = useQueryClient();
  /* A directory carries the mark of anything changed inside it, so a folded
     tree still says where the work is. */
  const marked = useMemo(() => {
    const dirs = new Set<string>();
    for (const path of changed.keys()) {
      const parts = path.split("/");
      for (let i = 1; i < parts.length; i++) dirs.add(parts.slice(0, i).join("/"));
    }
    return dirs;
  }, [changed]);
  /* A file the agent just created is not in any listing already read, so the
     set of changed paths moving is the cue to read the tree again. */
  const key = useMemo(() => [...changed.keys()].sort().join("\n"), [changed]);
  useEffect(() => {
    if (key) cache.invalidateQueries({ queryKey: [`/api/v1/sessions/${sessionId}/files`] });
  }, [key, sessionId, cache]);
  /* **The whole workspace, which no row can offer.**
   *
   * Every other download hangs off a right-click on the thing being
   * downloaded, and the root has no row to right-click. It is also the one
   * somebody wants most often: a workspace with no repository in it is
   * deleted when the work ends, and "everything the agent made" is the
   * question being asked when that is about to happen. */
  const [phase, setPhase] = useState<SavePhase | null>(null);
  const [trouble, setTrouble] = useState<string | null>(null);
  const saveAll = () => {
    setTrouble(null);
    void downloadArchive(sessionId, "", setPhase)
      .catch((e: unknown) => setTrouble(why(e)))
      .finally(() => setPhase(null));
  };

  return (
    <div className="py-1.5">
      <Directory sessionId={sessionId} path="" depth={0} changed={changed} marked={marked} onOpenFile={onOpenFile} />
      <button
        onClick={saveAll}
        disabled={!!phase}
        className="mt-1.5 flex w-full items-center gap-2 border-t border-line px-3 py-2 text-left text-meta text-mute transition-colors hover:bg-raise hover:text-bone disabled:hover:bg-transparent"
      >
        {phase ? (
          <Saving phase={phase} size={3.5} />
        ) : (
          <>
            <FolderDown className="h-3.5 w-3.5 shrink-0" strokeWidth={1.75} />
            Download the whole workspace
          </>
        )}
      </button>
      {trouble && <p className="px-3 pb-2 text-micro text-brick">{trouble}</p>}
    </div>
  );
}

function Directory({ sessionId, path, depth, changed, marked, onOpenFile }: { sessionId: string; path: string; depth: number; changed: Map<string, boolean>; marked: Set<string>; onOpenFile: (p: string, keep?: boolean) => void }) {
  const { data, isPending, error } = useListFiles(sessionId, { path }, { query: { staleTime: 30_000 } });
  const entries = useMemo(
    () => [...((data ?? []) as FileEntry[])].sort((a, b) => Number(b.directory) - Number(a.directory) || a.name.localeCompare(b.name)),
    [data],
  );
  if (isPending) return <p className="px-3 py-1 text-meta text-mute" style={{ paddingLeft: `${0.75 + depth * 0.85}rem` }}>…</p>;
  if (error) return <p className="px-3 py-1 text-meta text-brick">{why(error)}</p>;
  if (entries.length === 0 && depth === 0)
    return <Note icon={FolderTree}>Nothing is checked out here yet.</Note>;
  return (
    <>
      {entries.map((e) => (
        <Entry key={e.name} sessionId={sessionId} entry={e} path={path ? `${path}/${e.name}` : e.name} depth={depth} changed={changed} marked={marked} onOpenFile={onOpenFile} />
      ))}
    </>
  );
}

function Entry({ sessionId, entry, path, depth, changed, marked, onOpenFile }: { sessionId: string; entry: FileEntry; path: string; depth: number; changed: Map<string, boolean>; marked: Set<string>; onOpenFile: (p: string, keep?: boolean) => void }) {
  const [open, setOpen] = useState(false);
  const touched = entry.directory ? marked.has(path) : changed.has(path);
  const fresh = !entry.directory && changed.get(path) === true;
  const menu = useMenu<null>();
  const [phase, setPhase] = useState<SavePhase | null>(null);
  const [trouble, setTrouble] = useState<string | null>(null);

  /* **Where work leaves the machine.**
   *
   * A directory has only the zip: there is no single stream of bytes to send,
   * which is why the one option is the one option rather than a nicety. A file
   * has both — itself, and itself zipped, which is how a 90 MB log becomes a
   * small download.
   *
   * A link is neither. The worker will not follow one, so both would refuse;
   * offering a control the server declines reads as a broken button. */
  const save = (as: "file" | "zip") => {
    setTrouble(null);
    const done =
      as === "file"
        ? downloadFile(sessionId, path, setPhase)
        : downloadArchive(sessionId, path, setPhase);
    void done.catch((e: unknown) => setTrouble(why(e))).finally(() => setPhase(null));
  };

  return (
    <>
      {menu.open && (
        <ContextMenu
          at={menu.open.at}
          onClose={menu.close}
          items={[
            ...(entry.directory || entry.link
              ? []
              : [{ label: "Download file", disabled: !!phase, onPick: () => save("file") }]),
            { label: "Download as zip", disabled: !!phase || entry.link, onPick: () => save("zip") },
          ]}
        />
      )}
      <button
        onClick={() => (entry.directory ? setOpen(!open) : onOpenFile(path))}
        onDoubleClick={() => !entry.directory && onOpenFile(path, true)}
        onContextMenu={(e) => menu.show(e, null)}
        style={{ paddingLeft: `${0.75 + depth * 0.85}rem` }}
        className="flex h-7 w-full items-center gap-1.5 pr-3 text-left transition-colors hover:bg-raise/60"
      >
        {entry.directory ? <ChevronRight className={`h-3 w-3 shrink-0 text-mute transition-transform duration-150 ${open ? "rotate-90" : ""}`} strokeWidth={2} /> : <span className="w-3 shrink-0" />}
        <FileGlyph name={entry.name} directory={entry.directory} open={open} tone={touched && !entry.directory ? "text-sage" : undefined} />
        <span className={`min-w-0 flex-1 truncate font-mono text-ui ${entry.directory ? "text-dim" : touched ? "text-sage" : "text-text"}`}>{entry.name}{entry.link ? " →" : ""}</span>
        {phase && <Saving phase={phase} />}
        {touched && !phase && <span className={`shrink-0 font-mono text-micro ${entry.directory ? "text-mute" : "text-sage"}`}>{entry.directory ? "•" : fresh ? "A" : "M"}</span>}
      </button>
      {/* Beside the row rather than in a toast: a refusal here names a size or
          a path, and it belongs next to the thing it is about. */}
      {trouble && (
        <p
          style={{ paddingLeft: `${1.6 + depth * 0.85}rem` }}
          className="py-1 pr-3 text-micro text-brick"
        >
          {trouble}
        </p>
      )}
      {entry.directory && open && <Directory sessionId={sessionId} path={path} depth={depth + 1} changed={changed} marked={marked} onOpenFile={onOpenFile} />}
    </>
  );
}

/**
 * What a download is doing, as a word and a turning thing.
 *
 * Compressing first and downloading second, because on anything big the first
 * is the long one: the worker deflates the whole archive before the control
 * plane can answer at all. One spinner labelled "Downloading…" for that whole
 * time is a progress indicator that is wrong for most of its life, and
 * indistinguishable from a stall for the rest.
 */
function Saving({ phase, size = 3 }: { phase: SavePhase; size?: 3 | 3.5 }) {
  return (
    <span className="flex shrink-0 items-center gap-1 font-mono text-micro text-mute">
      <Loader2
        className={`${size === 3 ? "h-3 w-3" : "h-3.5 w-3.5"} shrink-0 animate-spin`}
        strokeWidth={2}
      />
      {phase === "compressing" ? "Compressing…" : "Downloading…"}
    </span>
  );
}

