/**
 * The right rail: what's in there, and shipping it.
 *
 * Tabs rather than panes, because they are answers to the same question —
 * what has this agent actually done to my repository — and you want one of
 * them at a time while you read the conversation beside it.
 *
 * **There was a Diff tab here and the user asked for it to go.** It drew the
 * branch's whole patch in 344px beside a conversation that was already saying
 * what changed, file by file, in the rows the agent writes as it works — so it
 * was a second, narrower place to read the same thing. A changed file in the
 * transcript opens *the file* in a tab now, where there is room for it, and
 * the gutter there marks the session's own edits. The keeping-a-note control
 * that lived on a diff row went with it; noting a line of a file is
 * `Annotate.tsx`, which is the other half of the same gesture and was always
 * the one with the room.
 *
 * `session_diff` is untouched and so is `useDiff`: the tree below reads it for
 * the added/modified marks and `FileTab` reads it for the gutter. Only the
 * panel that drew patches is gone.
 *
 * On a connected server every tab reads the worker: the tree one directory at
 * a time off `list_files`, its change marks off `session_diff`, the commit off
 * `session_work`.
 */
import { useEffect, useMemo, useState } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { ChevronRight, FolderDown, FolderTree, Loader2, PanelRightClose, Ship as ShipIcon } from "lucide-react";
import { useListFiles } from "~/api/generated/sessions/sessions";
import type { Artifact, FileEntry, Session } from "~/api/generated/model";
import type { Member } from "~/ui/team-tree";
import { OverviewTab, OverviewIcon } from "~/ui/OverviewTab";
import type { Unpublished } from "~/ui/artifacts/publishing";
import { useDiff } from "~/data";
import { why } from "~/data";
import { Ship } from "~/ui/Ship";
import { FileGlyph } from "~/ui/FileGlyph";
import { ContextMenu, useMenu } from "~/ui/ContextMenu";
import { downloadArchive, downloadFile, type SavePhase } from "~/api/download";
import { IconButton } from "~/components/ui";
import { Note } from "~/ui/config/bits";

const TABS = [
  { id: "overview", label: "Overview", icon: OverviewIcon },
  { id: "files", label: "Files", icon: FolderTree },
  /* **Ship**, which is what the drawing calls it and what the panel does:
     commit, push, open a pull request. "Commit" names the first of three. */
  { id: "ship", label: "Ship", icon: ShipIcon },
] as const;

export type TabId = (typeof TABS)[number]["id"];

/**
 * Which tabs this workspace has.
 *
 * **Commit is about a repository, not about the workspace.** With nothing
 * checked out the server refuses a commit outright, so it is a panel that can
 * only ever say nothing — drawn beside the one tab that has the work in it. A
 * bare agent is left with Files, which is the whole of what it has.
 *
 * It comes back the moment a repository is checked in, because this reads the
 * checkouts and those arrive with the session the list is already polling.
 *
 * Diff was gated the same way and for the same reason, until the tab itself
 * went; the header says where its job moved.
 *
 * `ship` additionally wants `mayAct`: committing goes out under the session
 * owner's git identity, so it is the owner's and not the workspace's.
 *
 * **Overview is on every workspace**, and comes first. There is always
 * something for it to hold — the plan the agent is following, the branch, the
 * links — and once a workspace delegates, its team and their spend as well. So
 * it is the one tab that is never gated, and the one a workspace opens on.
 */
export function tabsFor(hasRepo: boolean, mayAct: boolean): typeof TABS[number][] {
  return TABS.filter((t) => {
    if (t.id === "ship") return hasRepo && mayAct;
    return true;
  });
}

/**
 * The tab to draw, given the one that was remembered.
 *
 * A tab is remembered across sessions, so somebody last on Commit in their own
 * workspace must not open somebody else's to an empty panel — nor a bare
 * workspace to a tab that is not drawn. Falling back to the first one still
 * standing keeps `TABS` the only place the order is written down.
 */
export function shownTab(tabs: readonly { id: TabId }[], remembered: TabId): TabId {
  return tabs.some((t) => t.id === remembered) ? remembered : (tabs[0]?.id ?? "files");
}

export function Inspector({
  session,
  workspace,
  branch,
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
  branch?: string;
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
  /* Committing, pushing a branch and opening a pull request all go out under
     the *session owner's* git identity, so they are the owner's and not the
     workspace's — `maySpeak`, not `mayWrite`. Somebody with writer here has
     their own agent to push from. The file tree is what watching the work
     means; this tab is not part of it. */
  const mayAct = session.maySpeak !== false;
  /* **Nothing checked out, so there is nothing to commit.** The tab is about a
     repository rather than about the workspace: the server refuses a commit on
     a bare agent outright. Drawn anyway it is a panel that can only ever say
     nothing, next to the one tab that has the work in it.

     Read off `checkouts` rather than `repo`, because that is what the rest of
     this panel acts on — and it is what comes back when a repository is
     checked in later, which is why the tab reappears on its own. */
  const hasRepo = (session.checkouts ?? []).length > 0;
  const tabs = useMemo(() => tabsFor(hasRepo, mayAct), [hasRepo, mayAct]);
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
  /**
   * **What the Commit sheet acts on, which is not what the Diff tab shows.**
   *
   * Two different questions, and they had one answer between them. The Diff
   * tab asks what this branch changed — `since=Base` — and is right to. The
   * sheet asks what is not committed yet, and was handed the branch diff
   * instead.
   *
   * On a rename that is half staged the two disagree completely: the branch
   * diff lists the *added* file, already committed, while the working tree's
   * only change is the *deletion* of the old one. So the sheet listed a file
   * with nothing to commit, hid the one thing there was, and committing it
   * did nothing — leaving the count at one however many times it was pressed.
   */
  const uncommitted: Changed[] = useMemo(
    () => pending.data.map((d) => ({ path: d.path, at: d.at, added: d.added, removed: d.removed, patch: d.patch, fresh: d.fresh, truncated: d.truncated })),
    [pending.data],
  );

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
        {shown === "ship" && <Ship session={session} branch={branch} files={uncommitted} />}
        {shown === "overview" && <OverviewTab session={session} lead={lead} team={team} artifacts={artifacts} publishing={publishing} onOpenArtifact={onOpenArtifact ?? (() => {})} />}
      </div>
    </aside>
  );
}

/* ── What changed ──────────────────────────────────────────────────────── */

/** `path` as the server names it (what the ship flow sends back); `at` where the file sits in the workspace tree. */
export type Changed = { path: string; at: string; added: number; removed: number; patch: string; fresh?: boolean; truncated?: boolean };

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

