/**
 * A workspace: the conversation, with the repository beside it.
 *
 * The chat is the screen — it gets the middle and the reading width — and what
 * the agent has done to the repository sits in a rail you keep open or push
 * away. The earlier arrangement made both of them tabs, which meant reviewing a
 * diff hid the conversation that explained it. They are two halves of one job.
 */
import { useEffect, useRef, useState } from "react";
import { Globe, MoreHorizontal, PanelRight, Share2, SquareTerminal, Trash2, UserPlus, X } from "lucide-react";
import { WhoCanAccess } from "~/ui/Sharing";
import { useQueryClient } from "@tanstack/react-query";
import { useListProjects } from "~/api/generated/projects/projects";
import { getListSessionsQueryKey, useRenameSession } from "~/api/generated/sessions/sessions";
import { AgentMark, AGENT_LABEL } from "~/components/AgentMark";
import { childrenElsewhere, group, placeOf } from "~/api/workspaces";
import type { Backend } from "~/fleet";
import { useHostOf, useSession, useSessions } from "~/data";
import { familyOf, teamUnder } from "~/ui/team-tree";
import { navigate } from "~/shims/next-navigation";
import { HostMark, IconButton } from "~/components/ui";
import { Chat } from "~/ui/Chat";
import { FileTab } from "~/ui/FileTab";
import { ImageTab } from "~/ui/ImageTab";
import { isImage } from "~/api/text";
import { PreviewTab } from "~/ui/PreviewTab";
import { ArtifactTab } from "~/ui/ArtifactTab";
import type { ErrorCode } from "~/api/generated/model";
import { codeOf, troubleFrom } from "~/ui/artifacts/publishing";
import {
  useListArtifacts,
  useSessionArtifactFolders,
  publishArtifact,
} from "~/api/generated/artifacts/artifacts";
import { PortPicker } from "~/ui/PortPicker";
import { AddAgent } from "~/ui/AddAgent";
import { Repositories } from "~/ui/Repositories";
import { TabStrip, type Tab } from "~/ui/Tabs";
import { Inspector } from "~/ui/Inspector";
import { Shell } from "~/ui/Shell";
import { Unreachable } from "~/ui/Unreachable";
import { ContextMenu, useMenu, type MenuItem } from "~/ui/ContextMenu";
import { mayMove } from "~/filing";
import { useMe } from "~/api/generated/auth/auth";
import { useDirectories } from "~/data";
import { useEndAgent, useEndWorkspace } from "~/ui/end";
import { useConfirm } from "~/ui/Confirm";
import { drag } from "~/drag";
import { advertisedKey, installedApp } from "~/installed-app";
import { isGlobalMod, isLocalMod } from "~/platform";

/** The rail can be dragged between these. */
const RAIL_MIN = 288;
const RAIL_DEFAULT = 368;
/** And the shell panel, top to bottom. */
const TERM_MIN = 120;
const TERM_DEFAULT = 256;

type Side = "files" | "overview";

/**
 * What a keystroke means inside a workspace, or nothing.
 *
 * **Pure and exported for the same reason as `Rail.tsx`'s `railKey`**: the
 * gate it carries is otherwise inside a `useEffect`, which
 * `renderToStaticMarkup` cannot reach, so the workbench's keyboard had no
 * test in either client. A transcription of the handler it came from and
 * nothing more — the caller does the `preventDefault`, once, for exactly the
 * branches that used to do it themselves.
 *
 * **The two modifiers are the whole shape of this, and only one of them
 * goes.** `⌃2` — the inspector's Files tab, and now the only one of the three
 * local chords still bound — is on the *local* modifier, which `platform.ts`
 * keeps deliberately apart from the window's, and it is untouched on a served
 * page: no browser claims Ctrl with a digit on a Mac or Alt with one anywhere
 * else, and the local modifier was never part of what was being argued about.
 * `⌘\`, `⌘J` and `⌘W` are the window's and go with every other ⌘ chord but
 * `⌘F`. Each keeps a control: the rail has a glyph to show it and its own tab
 * row to hide it, the terminal has its button in the header and its own
 * close, and a tab has an × and a *Close* in its menu. See `~/installed-app`.
 *
 * `inTerminal` is a boolean rather than a function, unlike `railKey`'s: this
 * handler already read it unconditionally on every keystroke, and the local
 * modifier's branch above the gate needs it, so making it lazy here would
 * change nothing and hide that.
 *
 * **`where` held a third answer, `mayAct`, and it was `⌃3`'s alone.** That
 * chord opened the inspector's Ship tab — commit, push, open a pull request —
 * which went out under the session owner's git identity and so was refused to
 * a viewer here as well as being absent from the tab strip. The tab is gone,
 * the chord with it, and nothing this function decides turns on who is
 * looking any more. `Workbench` still reads `mayAct`, for the controls in its
 * header; what it no longer does is hand it to a listener.
 */
export type WorkbenchKey =
  | { at: "side"; side: Side }
  | { at: "panel" }
  | { at: "terminal" }
  | { at: "close" }
  | null;

export function workbenchKey(
  e: { key: string; ctrlKey: boolean; altKey: boolean; metaKey: boolean },
  where: { installed: boolean; inTerminal: boolean },
): WorkbenchKey {
  /* The inspector's tabs, on the *local* modifier. They were ⌘1–⌘3 until the
     rail took the global number row for its six destinations: a destination
     is global, a panel tab is local to one workspace, and the modifier is
     what says which.

     **⌃1 and ⌃3 are both gaps, and deliberately so.** ⌃1 was Diff and ⌃3
     was Ship; the user asked for both tabs and both are gone. Files is left
     where it was on ⌃2 rather than sliding down to ⌃1 — ⌃2 is in somebody's
     fingers, and a shortcut that silently starts meaning something else is
     worse than one that has stopped meaning anything. Same argument as ⌘P
     below, and the same one the two removals made separately. Renumbering is
     the user's call, not this file's.

     One chord in a table built for three looks like something to simplify
     into an `if`. It is a table because the answer is a `Side` and the
     lookup is what refuses every other digit; the shape is also what a tab
     coming back edits. */
  const to: Record<string, Side> = { "2": "files" };
  if (isLocalMod(e) && to[e.key] && !where.inTerminal) {
    return { at: "side", side: to[e.key] };
  }

  if (!where.installed) return null;
  if (!isGlobalMod(e)) return null;
  /* A focused terminal owns the keyboard. `⌘J` is the one gesture that is
     about the panel rather than what is in it. */
  if (where.inTerminal && e.key.toLowerCase() !== "j") return null;
  if (e.key === "\\") return { at: "panel" };
  const k = e.key.toLowerCase();
  if (k === "j") return { at: "terminal" };
  /* **⌘P is deliberately unbound.** It opened `QuickOpen` — a finder scoped
     to this workspace's files — which was deprecated and is gone. Nothing is
     put in its place, because reassigning a key somebody has muscle memory
     for is worse than leaving it quiet. Changing that is the user's call, not
     this file's.

     **What went with it: there is no way to reach a file by typing its
     name.** The palette searched workspaces and the rail's destinations, not
     files — the drawing's own palette specimen draws a file row, which the
     build never did — and the palette itself has since gone. The file tree is
     the only route. Recorded in `check-hook-delta.mjs` as REPORTED. */
  if (k === "w") return { at: "close" };
  return null;
}

/**
 * Which of a workspace's runs the header's strip of marks is for.
 *
 * **The ones a person started, and the one you are reading.** The strip used
 * to be every run in the workspace, and a manager that spawns a child per
 * file turns it into a dozen marks that run out of room and lie over the
 * controls to their right. A spawned child is not a thing somebody chose to
 * open and is not what this control is for: `parentId` is set by whatever
 * spawned it and absent on a session a person began, so the question has an
 * answer rather than needing a guess.
 *
 * **The run being read is kept whatever its parentage**, which is the one
 * case the bare filter gets wrong. Opening a child by its own address — from
 * the Overview's team, from a link, from the dashboard — makes it the run on
 * screen, and dropping it from the strip would leave the only row saying
 * *which of these am I in* with the current one missing from it. Here it is
 * the lit mark, beside the session that started it, which is also the way
 * back.
 *
 * So a workspace whose only extra runs are spawned children draws **no strip
 * at all** while you read the session you opened, which is the whole point:
 * `> 1` is asked of this list and not of `place.runs`, so a row of one is
 * never drawn either.
 *
 * Pure and exported, like `workbenchKey` above and `Inspector.tsx`'s
 * `tabsFor`, so the rule can be asked every shape of question without
 * standing a workspace up to do it.
 */
export function strippedRuns<T extends { id: string; parentId?: string | null }>(
  runs: T[],
  readingId: string,
): T[] {
  return runs.filter((r) => !r.parentId || r.id === readingId);
}

/**
 * **Which agent in a workspace is the one being read.**
 *
 * Opened by a session id, that session is what you came to read — before any
 * guess about which agent "matters". The guess is only for a workspace id:
 * the one that wants you, then the first that is not a shell, because a
 * `cargo watch` running beside the work is not what you opened this to read.
 *
 * **Pure and exported for `workbenchKey`'s reason**, so the order can be
 * asked every shape of question without standing a workspace up.
 *
 * It was lifted out for a second reason as well, which has since gone: it was
 * two `const`s in the middle of the component, *after* the early return, and
 * `mayAct` was read off the answer by a `useEffect` that is necessarily
 * before it. A hook may not live after a conditional return, so the choice
 * was either to compute the selection twice or to lift it out — and twice is
 * how the two copies drift. The listener stopped reading `mayAct` when `⌃3`
 * went with the Ship tab, so there is one call again; `publishFrom` below
 * still makes this move for the reason this one no longer needs, and says so.
 */
export function runBeingRead<
  T extends { id: string; agent?: string; status?: string },
>(runs: T[], reading: string | null, workspace: string): T | undefined {
  return (
    runs.find((r) => r.id === reading) ??
    runs.find((r) => r.id === workspace) ??
    runs.find((r) => r.status === "NeedsYou" || r.status === "HandedBack") ??
    runs.find((r) => r.agent !== "Shell") ??
    runs[0]
  );
}

export function Workbench({ backend, workspace }: { backend: Backend; workspace: string }) {
  const hostOf = useHostOf();
  const { data: sessions } = useSessions();
  const opened = useSession(workspace);
  const [side, setSide] = useState<Side>("overview");
  const [open, setOpen] = useState(true);
  const [width, setWidth] = useState(() => {
    try {
      const held = Number(localStorage.getItem("firetower.inspector.width"));
      return held >= RAIL_MIN ? held : RAIL_DEFAULT;
    } catch {
      return RAIL_DEFAULT;
    }
  });
  /* Dragging the rail's edge. Pointer capture on the handle keeps the drag
     alive when the pointer outruns it, and the width is clamped so the rail
     can neither vanish nor push the conversation off the screen. */
  const startResize = (e: React.PointerEvent<HTMLDivElement>) => {
    e.preventDefault();
    const handle = e.currentTarget;
    const from = { x: e.clientX, width };
    handle.setPointerCapture(e.pointerId);
    document.body.style.cursor = "col-resize";
    document.body.style.userSelect = "none";
    const move = (ev: PointerEvent) => {
      const next = Math.round(Math.min(window.innerWidth * 0.6, Math.max(RAIL_MIN, from.width + (from.x - ev.clientX))));
      setWidth(next);
    };
    const up = () => {
      handle.removeEventListener("pointermove", move);
      handle.removeEventListener("pointerup", up);
      document.body.style.cursor = "";
      document.body.style.userSelect = "";
      setWidth((w) => {
        try {
          localStorage.setItem("firetower.inspector.width", String(w));
        } catch {
          // A browser told to keep nothing; the width lasts the session.
        }
        return w;
      });
    };
    handle.addEventListener("pointermove", move);
    handle.addEventListener("pointerup", up);
  };
  /* The shell panel: `shown` is what you see, `opened` is whether a shell is
     attached at all. The worker ends a shell when its viewer detaches, so
     hiding the panel must keep the terminal mounted — only closing lets go. */
  const [term, setTerm] = useState(false);
  const [shell, setShell] = useState(false);
  const [termHeight, setTermHeight] = useState(() => {
    try {
      const held = Number(localStorage.getItem("firetower.terminal.height"));
      return held >= TERM_MIN ? held : TERM_DEFAULT;
    } catch {
      return TERM_DEFAULT;
    }
  });
  const startTermResize = (e: React.PointerEvent<HTMLDivElement>) => {
    e.preventDefault();
    const handle = e.currentTarget;
    const from = { y: e.clientY, height: termHeight };
    handle.setPointerCapture(e.pointerId);
    document.body.style.cursor = "row-resize";
    document.body.style.userSelect = "none";
    const move = (ev: PointerEvent) => setTermHeight(Math.round(Math.min(window.innerHeight * 0.7, Math.max(TERM_MIN, from.height + (from.y - ev.clientY)))));
    const up = () => {
      handle.removeEventListener("pointermove", move);
      handle.removeEventListener("pointerup", up);
      document.body.style.cursor = "";
      document.body.style.userSelect = "";
      setTermHeight((h) => {
        try {
          localStorage.setItem("firetower.terminal.height", String(h));
        } catch {
          // Kept for the session only.
        }
        return h;
      });
    };
    handle.addEventListener("pointermove", move);
    handle.addEventListener("pointerup", up);
  };
  const [reading, setReading] = useState<string | null>(null);
  /* `reading` is which agent you switched to with a chip, within one
     workspace. Navigating is a fresh choice of what to read — so clear it when
     the address changes, or opening a same-workspace sibling from the Overview
     would land on the agent the last chip pointed at (its lead) instead of the
     one you clicked. Chip-switching doesn't navigate, so it is untouched. */
  useEffect(() => setReading(null), [workspace]);
  const [tabs, setTabs] = useState<Tab[]>([{ id: "chat" }]);
  const [active, setActive] = useState("chat");
  const activeRef = useRef(active);
  activeRef.current = active;

  /**
   * Open a file, the way an editor does.
   *
   * A single click *previews*: the tab opens in italic and the next preview
   * replaces it, so skimming six files while reading a diff leaves one tab
   * rather than six. Double-clicking the tab keeps it.
   */
  const openFile = (path: string, keep = false, line?: number) => {
    setTabs((held) => {
      const already = held.find((t) => "path" in t && !("port" in t) && t.path === path);
      if (already) {
        return held.map((t) => (t.id === already.id ? { ...t, preview: keep ? false : (t as { preview?: boolean }).preview, line } : t));
      }
      const tab: Tab = { id: `f:${path}`, path, preview: !keep, line };
      const slot = held.findIndex((t) => "preview" in t && t.preview);
      if (!keep && slot !== -1) {
        const next = [...held];
        next[slot] = tab;
        return next;
      }
      return [...held, tab];
    });
    setActive(`f:${path}`);
  };

  /* Another agent in this same workspace. */
  const [adding, setAdding] = useState(false);
  /* What is checked out here, and checking another one in. */
  const [repos, setRepos] = useState(false);

  /* Artifacts this person has published. Asked for by owner rather than by
     session, because one outlives the workspace that produced it — the list
     is filtered to this session's for the rail, not fetched per session. */
  /* No interval: `Posters`, mounted beside the rail, owns the poll on every
     screen. This reads what it keeps warm. */
  const artifacts = useListArtifacts();


  const [expanded, setExpanded] = useState<string | null>(null);
  const openArtifact = (id: string, title: string) => {
    const tabId = `a:${id}`;
    setTabs((held) => (held.some((t) => t.id === tabId) ? held : [...held, { id: tabId, artifactId: id, title }]));
    setActive(tabId);
  };

  /* A preview is a kept tab from the start: nobody skims ports. */
  const [picking, setPicking] = useState(false);
  const openPreview = (port: number) => {
    const id = `p:${port}`;
    setTabs((held) => (held.some((t) => t.id === id) ? held : [...held, { id, port }]));
    setActive(id);
    setPicking(false);
  };

  /* Everything but the conversation, in one gesture. */
  const closeTabs = (ids: string[]) => {
    if (ids.length === 0) return;
    setTabs((held) => {
      const next = held.filter((t) => t.id === "chat" || !ids.includes(t.id));
      if (ids.includes(activeRef.current)) setActive(next.find((t) => t.id === activeRef.current)?.id ?? "chat");
      return next;
    });
  };
  const tabItems = (id: string): MenuItem[] => {
    const at = tabs.findIndex((t) => t.id === id);
    const others = tabs.filter((t) => t.id !== "chat" && t.id !== id).map((t) => t.id);
    const right = tabs.slice(at + 1).filter((t) => t.id !== "chat").map((t) => t.id);
    const left = tabs.slice(1, at).filter((t) => t.id !== "chat").map((t) => t.id);
    const all = tabs.filter((t) => t.id !== "chat").map((t) => t.id);
    return [
      { label: "Close", shortcut: advertisedKey("W"), disabled: id === "chat", onPick: () => closeTab(id) },
      { label: "Close others", disabled: others.length === 0, onPick: () => closeTabs(others) },
      { label: "Close to the right", disabled: right.length === 0, onPick: () => closeTabs(right) },
      { label: "Close to the left", disabled: left.length === 0, onPick: () => closeTabs(left) },
      "-",
      { label: "Close all", disabled: all.length === 0, onPick: () => closeTabs(all) },
    ];
  };

  const closeTab = (id: string) => {
    setTabs((held) => {
      const at = held.findIndex((t) => t.id === id);
      const next = held.filter((t) => t.id !== id);
      /* `activeRef`, not `active`, for `closeTabs` above's reason and one
         more: the keyboard calls this from a listener that outlives the
         render it was registered in, so the captured `active` would be
         whichever tab was in front when the listener was last attached —
         and ⌘W would then remove the tab without moving the selection off
         it. The ref is current at every call, from the keyboard and from
         the × alike. */
      if (activeRef.current === id) setActive((next[at] ?? next[at - 1] ?? next[0]).id);
      return next;
    });
  };

  /* The workspace is the group of sessions sharing this id; the one opened by
     id is the header's truth even before the list has caught up — the moment
     after "Start it" the list may not hold it yet, but `get_session` does. */
  const running = sessions.filter((s) => s.status !== "Ended");
  /* By the workspace's id, by any run in it, or by the workspace the run in
     the address belongs to — which is the one that still answers after that
     run has ended. See `placeOf`. */
  const found = placeOf(
    group(running).groups.flatMap(([, ps]) => ps),
    workspace,
    opened.data?.workspaceId,
  );
  const place =
    found ??
    (opened.data
      ? { id: workspace, name: opened.data.name, branch: opened.data.branch ?? undefined, startedAt: opened.data.createdAt, runs: [opened.data] }
      : undefined);

  /* What this workspace belongs with, read here because the sharing control
     has to say it: filing a workspace into a directory takes it out of its
     project, and the dialog says so before it happens rather than after. The
     name is resolved from the list this client already holds — the session
     carries the id and never the name, so a project somebody cannot read
     simply does not resolve. */
  const projects = useListProjects().data ?? [];
  const inProject =
    projects.find((p) => place?.runs.some((r) => r.projectId === p.id)) ?? null;

  /* The Overview tab's team and artifacts are derived below, from `run`, since
     they depend on which agent is being read — the manager and everyone under
     it, which is not the same as the runs in this one workspace. */

  /* The session to publish from, derived here rather than from `run` below.
     `run` is computed after an early return, and a hook may not live there —
     putting these below it meant the hook count changed between the render
     where `place` was still loading and the one after it. The selection is
     the same; only the optional chaining differs. */
  const publishFrom =
    place?.runs.find((r) => r.id === reading)?.id ??
    place?.runs.find((r) => r.id === workspace)?.id ??
    place?.runs.find((r) => r.agent !== "Shell")?.id ??
    place?.runs[0]?.id ??
    null;
  /* **Whether that run has finished, which stops all of this.**
   *
   * A session that has ended cannot be read: `session_context` refuses it
   * with `SessionEnded` before it goes anywhere near a worker. So polling
   * one is a refusal every three seconds for as long as somebody has a
   * finished workspace open, which is most of the ones anybody opens —
   * and the first version of the failure panel drew every one of those as
   * "Firetower can't read this workspace". It can. There is nothing left
   * to read, which is not the same thing and is not worth a word.
   *
   * `place.runs` is built from the sessions list for a workspace that is
   * running and from `get_session` for one that is not, so the status is
   * here either way. `troubleFrom` takes it too, for the beat where the
   * two reads disagree. */
  const publishEnded =
    place?.runs.find((r) => r.id === publishFrom)?.status === "Ended";

  /* Publishing, without the agent having to know how.
   *
   * The worker-side tool is the real answer and is not built yet. Until then
   * the client watches `.firetower/artifacts/` for folders the agent has
   * written and publishes each one it has not seen. A guess that misses costs
   * a card appearing a few seconds late; it never costs the artifact, because
   * the folder is still sitting there to be picked up on the next pass.
   *
   * It republishes when the folder is new to *this list*, so an agent that
   * rewrites the page produces a new version rather than a second artifact —
   * that is `publish_artifact`'s doing, keyed on the slug. */
  const folders = useSessionArtifactFolders(publishFrom ?? "", {
    query: { refetchInterval: 3000, enabled: publishFrom !== null && !publishEnded },
  });
  /* What was last sent for each folder, so an *edit* becomes a new version.
     Keyed on the fingerprint rather than on "have I seen this slug": the first
     version of this skipped anything already published, which meant asking the
     agent to change a colour produced no v2 at all — the card sat on v1 and
     looked like the same artifact coming back. */
  const published = useRef(new Map<string, string>());
  const publishing = useRef(new Set<string>());
  /* **Folders that are in the workspace and did not publish.**
   *
   * This was `.catch(() => {})`, and that one line is most of why the
   * defect underneath it survived a release. A publish that failed was
   * retried on the next poll, for ever, and said nothing to anybody in
   * between — so an agent writing a page it could not publish produced
   * exactly the same screen as an agent that wrote nothing. The person
   * could see the agent say it had published; they could not see anything
   * else.
   *
   * State rather than a ref, because something has to draw it. Keyed by
   * folder, so a folder that succeeds on a later attempt clears its own
   * entry and nothing accumulates. */
  const [unpublished, setUnpublished] = useState<Record<string, ErrorCode | undefined>>({});
  useEffect(() => {
    if (!publishFrom || publishEnded) return;
    for (const folder of folders.data ?? []) {
      if (publishing.current.has(folder.name)) continue;
      if (published.current.get(folder.name) === folder.fingerprint) continue;
      publishing.current.add(folder.name);
      publishArtifact(publishFrom, {
        slug: folder.name,
        title: folder.name.replace(/-/g, " "),
      })
        // Recorded only on success, so a failed publish is retried on the next
        // poll rather than remembered as done.
        .then(() => {
          published.current.set(folder.name, folder.fingerprint);
          /* Cleared on success, including a success that follows failures:
             the machine came back, the page published, and a line saying it
             did not would then be the second wrong answer in a row. */
          setUnpublished(({ [folder.name]: _gone, ...rest }) => rest);
          artifacts.refetch();
        })
        /* The server's own sentence where there is one — it is the half
           that knows what went wrong. `ApiError.from` puts it on
           `Error.message`, which is what every other screen here draws. */
        /* The code and nothing else. `troubleFrom` is what decides
           whether it is worth a word, and the panel writes its own
           sentence — `ApiError`'s message is for humans and logs. */
        .catch((e: unknown) =>
          setUnpublished((was) => ({ ...was, [folder.name]: codeOf(e) })),
        )
        .finally(() => publishing.current.delete(folder.name));
    }
  }, [folders.data, publishFrom, publishEnded]); // eslint-disable-line react-hooks/exhaustive-deps

  /* What the overview has to say about publishing, which is one thing:
     a folder that is a page and would not publish.
   *
   * **`folders.error` is deliberately not read.** A listing that failed is
   * a session that has ended, a machine that is off, or a workspace the
   * worker could not read — none of which is a page that failed to
   * publish, and the first two are most of the workspaces anybody has
   * open. The control plane still answers them apart, because `reached`
   * reads the status and an operator needs the difference; the panel does
   * not, because there is nothing for a person to do about any of them. */
  const publishTrouble = troubleFrom(publishEnded, unpublished);

  /* A document wants the width.
   *
   * An artifact and a preview are both things you *look at*, and the rail
   * beside them is 368px of changes list nobody is reading while they do. So
   * it steps aside — and comes back when you leave, remembering what it was,
   * so somebody who had it shut does not return to it opened for them. */
  const inFront = tabs.find((t) => t.id === active);
  const immersive = !!inFront && ("artifactId" in inFront || "port" in inFront);
  const railWas = useRef<boolean | null>(null);
  useEffect(() => {
    if (immersive) {
      if (railWas.current === null) {
        railWas.current = open;
        setOpen(false);
      }
    } else if (railWas.current !== null) {
      setOpen(railWas.current);
      railWas.current = null;
    }
  }, [immersive]); // eslint-disable-line react-hooks/exhaustive-deps

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const act = workbenchKey(e, {
        installed: installedApp(),
        inTerminal: !!(document.activeElement as HTMLElement | null)?.closest(".xterm"),
      });
      if (!act) return;
      e.preventDefault();
      if (act.at === "side") {
        setSide(act.side);
        setOpen(true);
      } else if (act.at === "panel") {
        setOpen((o) => !o);
      } else if (act.at === "terminal") {
        setShell(true);
        setTerm((t) => !t);
      } else if (activeRef.current !== "chat") {
        /* The conversation is pinned and cannot be closed — `Tabs.tsx` says
           why — so ⌘W over it is claimed and does nothing, exactly as before. */
        closeTab(activeRef.current);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
    /**
     * **`[]` again, and the reason it was wrong before is gone.**
     *
     * It was `[mayAct]`, because the listener read `mayAct` and an empty list
     * keeps the listener from the first render for the life of the component
     * — and the first render is the one that knows least. `place` is still
     * loading there, so a workspace somebody may only watch was read as one
     * they may act in until it remounted. Worse: `mayAct` was a `const` below
     * the early return that this hook has to sit above, so on the loading
     * render the listener captured a binding in the temporal dead zone and
     * **every** keystroke in a workspace threw — not only the chords. That is
     * what `workbench-keys.test.tsx` exists for and it still presses them all.
     *
     * Nothing in here moves now: the setters are stable, `activeRef` is a
     * ref, and `closeTab` only touches those two. Put a value that changes
     * back into this listener and this list has to grow again.
     */
  }, []); // eslint-disable-line react-hooks/exhaustive-deps

  const cache = useQueryClient();
  const rename = useRenameSession();
  const endWorkspace = useEndWorkspace();
  const confirm = useConfirm();
  const endAgent = useEndAgent();
  const me = useMe();
  const directories = useDirectories();
  /* The two shortcuts this screen advertises in prose rather than through a
     `hint` prop. Null where there is no key to name, which is what takes the
     suffix off the title and the line out of the terminal's header. */
  const termKey = advertisedKey("J");
  const railKey = advertisedKey("\\");
  const tabMenu = useMenu<string>();
  const chipMenu = useMenu<string>();
  const [renaming, setRenaming] = useState<string | null>(null);

  if (!place) {
    return (
      <div className="grid flex-1 place-items-center text-ui text-mute">
        {opened.loading ? "Opening…" : (opened.error ?? "That workspace isn’t here.")}
      </div>
    );
  }

  /* A workspace is a checkout with several agents in it, so the conversation
     is one agent's. `runBeingRead` holds the order and says why it is a
     function: two copies of it is how the parts of this screen come to
     disagree about which agent they are talking about. `place` is non-null
     here, and so is the answer — `place.runs` is never empty, since a place
     is built from the runs in it. */
  const run = runBeingRead(place.runs, reading, workspace) ?? place.runs[0];
  /**
   * **Whether this is somebody's to act in** — the *place*, not the
   * conversation. Adding an agent, opening a terminal and renaming the
   * workspace are all things a writer may do in a workspace somebody shared
   * with them; what they may not do is type into somebody else's agent, which
   * is `maySpeak` and lives in `Chat`.
   *
   * **It was a hundred lines up, above `if (!place) return`**, because the
   * keyboard listener is a hook and read it — and that is the whole of why
   * `workbench-keys.test.tsx` has a DOM in it. `⌃3` was the only chord that
   * asked, it has gone with the Ship tab, and so this is off `run` beside
   * every other control that wants it rather than a second `runBeingRead`
   * call that has to agree with this one.
   *
   * `!== false` because a control plane older than this app sends nothing,
   * and the old behaviour is the safe default for the owner.
   */
  const mayAct = run.mayWrite !== false;
  /* The strip of marks in the header, which is the sessions somebody started
     plus whichever one is on screen. `strippedRuns` above has the argument. */
  const switchable = strippedRuns(place.runs, run.id);

  /* The Overview's team, from the point of view of the agent being read: the
     manager is this run when it leads, or the one that started it when this is
     a child — one level up. The team is every agent under that manager, so a
     child sees the whole team it belongs to (its siblings), not just itself.

     **Every generation, not just the first.** This was a filter on
     `parentId === managerRunId`, which is the manager's own children and
     nobody else — so a team three deep showed four of its six agents and
     gave no sign the other two existed. `teamUnder` walks it. */
  const lead = run.parentId ? (sessions?.find((s) => s.id === run.parentId) ?? null) : null;
  const managerRunId = run.parentId ?? run.id;
  const team = teamUnder(sessions ?? [], managerRunId);
  /* Artifacts from the whole team — the manager and every agent under it,
     wherever they ran — not just the runs in this one workspace. A sibling off
     in its own workspace produced its artifact there, so scoping to this
     workspace's runs hid all but the one made here.

     **`familyOf` and not `team`, because these are two questions.** The roster
     is who the panel draws, and it leaves out the children that have been
     removed; this is whose work belongs to this piece of work, and a removed
     child's does. A manager removes a child *because* it finished, so reading
     the family off the roster lost the artifact at the moment of tidying up —
     the deliverable going with the dead row it was filed under. */
  const familyIds = familyOf(sessions ?? [], managerRunId);
  const myArtifacts = (artifacts.data ?? []).filter((a) => a.fromSessionId && familyIds.has(a.fromSessionId));

  /* Checkouts belong to the workspace rather than to whichever agent is being
     read, so take them from the one the list is freshest on. */
  const checkouts = run.checkouts ?? [];
  /* Ending the workspace destroys everybody's work in it, so it is asked of
     the path rather than of the grant: the person whose own space it sits in,
     or an administrator of the directory it has been handed to. `mayMove` is
     the client's copy of the server's `may_share`, and this is the same
     question — who may decide what becomes of this. */
  const mayEndPlace = mayMove(run.path, me.data?.user, directories.data);


  if (backend.reach === "unreachable") return <Unreachable org={backend.org} />;

  return (
    /* **The conversation is the sheet; the right rail is the desk.** They were
       both on the ground, which made the thing being read and the index
       beside it the same surface — and the composer floating over neither. */
    <div className="flex min-h-0 min-w-0 flex-1 bg-panel">
      {/* **The conversation column.** Full height, and the title row belongs
          to it rather than to the window — so it stops at the rail's left
          edge instead of spanning both. It spanned, and the band above the
          rail came out the sheet's white: a 52px gap at the top of a column
          that is meant to start at the top.

          `min-h-0` the whole way down, on every flex column between the
          window and a scroll container — here `.wsheet → .conv → .cscroll`,
          and the rail carries it for the same reason. A flex child defaults
          to `min-height: auto` and refuses to shrink below its content, so
          without it this grows past the window and the pane below never
          scrolls. */}
      <div className="flex min-h-0 min-w-0 flex-1 flex-col">
        {/* **The title row.** What this workspace is, who is in it, and the
            things you toggle — at 52px with the name at reading weight, so the
            thing the screen is about is not the same size as the controls
            around it. The editor strip is its own row underneath. */}
        <div {...drag} className="whead">
          {renaming !== null ? (
            <input
              autoFocus
              value={renaming}
              onChange={(e) => setRenaming(e.target.value)}
              onBlur={() => setRenaming(null)}
              onKeyDown={(e) => {
                if (e.key === "Escape") setRenaming(null);
                if (e.key === "Enter" && renaming.trim()) {
                  rename.mutate({ id: run.id, data: { name: renaming.trim() } }, { onSuccess: () => cache.invalidateQueries({ queryKey: getListSessionsQueryKey() }) });
                  setRenaming(null);
                }
              }}
              className="w-56 rounded-md border border-line bg-ground px-2 py-1 text-ui text-bone focus:outline-none"
            />
          ) : !mayAct ? (
            /* **The read-only state is the absence.** Not a disabled button
                and nothing greyed — a `span`, no pencil, and the screen has
                said what it is by not offering it. */
            <span className="nm" title={place.name}>
              {place.name}
            </span>
          ) : (
            <button
            /* **One click renames.** It answered a double click and nothing
               else, which made the one way to rename a workspace from this
               screen a thing you had to already know. Nothing competes for
               the single click — the connectedness check classified this as
               deliberately inert, which is the same evidence read the other
               way — so there is no gesture to give up.

               Double click still works: somebody who learnt the old way
               should not find it gone. */
            onClick={() => setRenaming(place.name)}
            onDoubleClick={() => setRenaming(place.name)}
            title="Rename"
            className="nm rn"
          >
              {/* **No pencil.** It was the designer's answer to "how does a
                  title say it is a control without a hover doing all the
                  work", drawn always rather than on hover. The user does not
                  want it, which is sufficient. The hover treatment is the
                  whole affordance again — which is what it was before, and
                  what people are used to. */}
              {place.name}
            </button>
          )}

          {/* Who you are reading, named. A row of marks says how many agents are
              here; it does not say which one is talking. */}
          <span className="who">
            <AgentMark agent={run.agent} size={14} />
            {AGENT_LABEL[run.agent as keyof typeof AGENT_LABEL] ?? run.agent}
          </span>

          {/* What is checked out. The workspace is one directory with a worktree
              per repository, and the second and third of them had nowhere to be
              said — so this names the first, counts the rest, and goes brick
              when one of them is not there. */}
          {/* **This is what gives when the row is narrow, not the name.**
              It was `shrink-0`, which left the workspace's own name as the
              only flexible thing in the row — so a narrow window ate the
              name down to one letter while a repository slug kept its full
              width. A slug already truncates well and is the cheaper thing
              to lose. */}
          <div className="repo relative">
            <button
              onClick={() => setRepos((r) => !r)}
              title="Repositories in this workspace"
              /* Quiet, beside the agent's name: it is a fact about the
                 workspace, not one of the controls on the right. The drawing
                 does not say where this sheet opens from — it reaches it from
                 its own control strip — so this is the build's answer and is
                 recorded as such in the reconciliation. */
              className={`who rounded-md px-1.5 py-1 transition-colors ${repos ? "bg-raise text-bone" : "hover:text-bone"}`}
            >
              <HostMark kind={hostOf(checkouts[0]?.slug)?.kind} size={13} className={checkouts.some((c) => c.trouble) ? "text-brick" : ""} />
              <span className="min-w-0 truncate">{checkouts[0]?.slug ?? "No repository"}</span>
              {checkouts.length > 1 && <span className="shrink-0 opacity-70">+{checkouts.length - 1}</span>}
            </button>
            {repos && <Repositories session={run} branch={place.branch} onClose={() => setRepos(false)} />}
          </div>

          {/* Which agent you are reading, when there is a choice. A count would
              not do: two of one and one of another is a different place from
              three of one — but with one agent the row of marks is a control
              that never changes anything.

              **And the choice is between the sessions a person started**, not
              between every run in the workspace: a manager spawning a child
              per file put a dozen marks here and they ran out of room and lay
              over the controls at the right. `strippedRuns` says which, and
              the "more than one" test is asked of its answer — so a workspace
              whose only other runs are spawned children draws nothing here at
              all rather than a row of one. */}
          {switchable.length > 1 && (
          <span className="flex shrink-0 items-center gap-1">
            {switchable.map((r) => (
              <button
                key={r.id}
                onClick={() => setReading(r.id)}
                onContextMenu={(e) => chipMenu.show(e, r.id)}
                title={`${r.agent === "ClaudeCode" ? "Claude Code" : r.agent} — ${r.title}`}
                className={`flex items-center gap-1.5 rounded-md px-2 py-1 transition-colors ${
                  r.id === run.id
                    ? "lift text-bone shadow-(--shadow-raise)"
                    : "text-mute hover:bg-raise"
                }`}
              >
                {/* **The mark, and not the signal.** The rail's Team panel already
                    says what each agent is doing, and an ember dot here beside
                    an ember dot there is the same agent shouting twice — which
                    is exactly what the budget on the Dashboard exists to stop.
                    This is a switch between runs; the state is read next door. */}
                <AgentMark agent={r.agent} size={13} />
              </button>
            ))}
          </span>
          )}

          <div className="right">
            {/* Starting an agent here is working in somebody's workspace, and the
                server refuses it below writer. Drawn for a viewer it was a button
                that opened a form and failed at the end of it. */}
            {mayAct && (
              <IconButton of={UserPlus} onClick={() => setAdding(true)} label="Another agent here" />
            )}
            {/* Who can reach this. First in the group, because it is the only
                one carrying a word rather than a glyph: the icons keep their
                places when a path appears beside this one, and a control that
                shifts its neighbours when a workspace is shared is a control that
                moves under the pointer. */}
            <WhoCanAccess
              look="toolbar"
              kind="workspace"
              id={place.id}
              path={place.runs[0]?.path}
              leaving={inProject?.name}
            />
            {/* A shell on the machine this runs on — which is somebody's own
                machine. `session_pty` has always required writer; this is the
                control finally agreeing with it. */}
            {mayAct && (
              <button
                onClick={() => {
                  setShell(true);
                  setTerm(!term);
                }}
                title={termKey ? `Terminal  ${termKey}` : "Terminal"}
                aria-label="Terminal"
                className={`gbtn ${term ? "bg-overlay text-bone" : ""}`}
              >
                <SquareTerminal className="h-4 w-4" strokeWidth={1.75} />
              </button>
            )}
            {/* Ending the workspace stops every agent in it, including other
                people's, so it is asked of the path rather than of the grant —
                and drawn only to somebody the server will take it from. */}
            {mayEndPlace && (
              <IconButton
                of={Trash2}
                onClick={() => void endWorkspace(place, childrenElsewhere(place, group(sessions ?? []).groups.flatMap(([, ps]) => ps))).then(({ ended, trouble }) => (ended ? navigate("/") : trouble && void confirm({ title: "It did not end.", body: trouble, action: "OK" })))}
                label="End workspace"
                hint="End workspace — every agent in it stops, and every agent it started"
                className="hover:text-brick"
              />
            )}
            <div className="relative">
              <button
                onClick={() => setPicking((p) => !p)}
                title="Preview a port"
                aria-label="Preview a port"
                className={`gbtn ${picking ? "bg-overlay text-bone" : ""}`}
              >
                <Globe className="h-4 w-4" strokeWidth={1.75} />
              </button>
              {picking && <PortPicker sessionId={run.id} open={tabs.flatMap((t) => ("port" in t ? [t.port] : []))} onPick={openPreview} onClose={() => setPicking(false)} />}
            </div>
            {/* Showing the rail is a thing you do to the window, so it lives
                here; *hiding* it is a thing you do to the rail, so it lives in
                the rail's own tab row. One control each, where the drawing has
                them — rather than one toggle that is in the wrong place half
                the time. */}
            {!open && (
              <IconButton of={PanelRight} onClick={() => setOpen(true)} label="Show the rail" hint={railKey ? `Show the rail  ${railKey}` : undefined} />
            )}
          </div>
        </div>

        {tabs.length > 1 && (
          <TabStrip
            tabs={tabs}
            active={active}
            onPick={setActive}
            onClose={closeTab}
            onMenu={tabMenu.show}
            onKeep={(id) =>
              setTabs((held) => held.map((t) => (t.id === id ? { ...t, preview: false } : t)))
            }
          />
        )}

        <div className="min-h-0 flex-1">
          {active === "chat" ? (
            <Chat
              session={run}
              lead={run.parentId ? (sessions?.find((s) => s.id === run.parentId) ?? null) : null}
              branch={place.branch}
              onOpenFile={openFile}
              artifacts={artifacts.data ?? []}
              onOpenArtifact={openArtifact}
            />
          ) : "port" in (tabs.find((t) => t.id === active) ?? {}) ||
            "artifactId" in (tabs.find((t) => t.id === active) ?? {}) ? null : isImage((tabs.find((t) => t.id === active) as { path: string }).path) ? (
            <ImageTab session={run} path={(tabs.find((t) => t.id === active) as { path: string }).path} />
          ) : (
            <FileTab session={run} path={(tabs.find((t) => t.id === active) as { path: string }).path} line={(tabs.find((t) => t.id === active) as { line?: number }).line} />
          )}
          {/* Previews stay mounted while another tab is up: a frame that is
              unmounted is a page reloaded, and the scroll and state you left
              it with are gone. Hidden, it keeps everything. */}
          {tabs.map((t) =>
            "artifactId" in t ? (
              <div key={t.id} hidden={active !== t.id} className="h-full">
                {(() => {
                  const found = (artifacts.data ?? []).find((a) => a.id === t.artifactId);
                  return found ? (
                    <ArtifactTab
                      artifact={found}
                      sendTo={run.id}
                      expanded={expanded === t.id}
                      onExpanded={(v) => setExpanded(v ? t.id : null)}
                    />
                  ) : null;
                })()}
              </div>
            ) : "port" in t ? (
              <div key={t.id} hidden={active !== t.id} className="h-full">
                <PreviewTab
                  session={run}
                  port={t.port}
                  path={t.path}
                  onPath={(path) => setTabs((held) => held.map((x) => (x.id === t.id ? { ...x, path } : x)))}
                />
              </div>
            ) : null,
          )}
        </div>

        {shell && (
          <div hidden={!term} style={{ height: termHeight }} className="relative flex shrink-0 flex-col border-t border-line">
            <div onPointerDown={startTermResize} title="Drag to resize" className="group/vhandle absolute inset-x-0 -top-1 z-10 h-2 cursor-row-resize">
              <div className="absolute inset-x-0 top-1 h-px bg-transparent transition-colors duration-150 group-hover/vhandle:bg-slate group-active/vhandle:bg-slate" />
            </div>
            <div className="flex h-8 shrink-0 items-center gap-2 border-b border-line bg-panel px-3">
              <span className="text-meta text-dim">Shell</span>
              <span className="font-mono text-micro text-mute">{place.branch}</span>
              {/* The `ml-auto` is the row's layout and not the line's, so it
                  stays on a spacer when there is no key to name — without it
                  the close button walks left to meet the branch. */}
              {termKey ? (
                <span className="ml-auto text-micro text-mute">{termKey} hides</span>
              ) : (
                <span className="ml-auto" />
              )}
              <button
                onClick={() => {
                  setShell(false);
                  setTerm(false);
                }}
                title="Close — this ends the shell and whatever it is running"
                className="grid h-6 w-6 place-items-center rounded text-mute hover:bg-raise hover:text-bone"
              >
                <X className="h-3.5 w-3.5" strokeWidth={2} />
              </button>
            </div>
            <div className="min-h-0 flex-1">
              <Shell sessionId={run.id} ended={run.status === "Ended"} showing={term} onOpenPath={(p, line) => openFile(p, true, line)} />
            </div>
          </div>
        )}

      </div>

      {open && (
        <div onPointerDown={startResize} title="Drag to resize" className="group/handle relative z-10 -mr-px w-1 shrink-0 cursor-col-resize">
          <div className="absolute inset-y-0 left-0 w-px bg-transparent transition-colors duration-150 group-hover/handle:bg-slate group-active/handle:bg-slate" />
        </div>
      )}
      {open && (
        <Inspector
          width={width}
          session={run}
          workspace={place.id}
          tab={side}
          onTab={setSide}
          onOpenFile={openFile}
          onClose={() => setOpen(false)}
          lead={lead}
          team={team}
          artifacts={myArtifacts}
          publishing={publishTrouble}
          onOpenArtifact={openArtifact}
        />
      )}

      {tabMenu.open && <ContextMenu at={tabMenu.open.at} items={tabItems(tabMenu.open.on)} onClose={tabMenu.close} />}
      {chipMenu.open && (
        <ContextMenu
          at={chipMenu.open.at}
          onClose={chipMenu.close}
          items={[
            { label: "Read this conversation", onPick: () => setReading(chipMenu.open!.on) },
            "-",
            /* Every chip is an agent, including the one that happens to share
               its id with the workspace. Ending it ends it — the control plane
               no longer reads that coincidence as "end everything", and the
               worker reclaims the worktree when the last agent leaves.

               Ending the *place* is the toolbar's button, which is a
               different act with a different right. */
            (() => {
              const id = chipMenu.open!.on;
              const r = place.runs.find((x) => x.id === id);
              const mine = r?.maySpeak !== false;
              return {
                label: "End this agent",
                tone: "danger" as const,
                disabled: !r || !mine,
                onPick: () => {
                  if (!r || !mine) return;
                  void endAgent(id, `${r.agent === "ClaudeCode" ? "Claude Code" : r.agent} — ${r.title}`, place.runs.length - 1).then(
                    (ended) => ended && id === run.id && setReading(place.runs.find((x) => x.id !== id)?.id ?? null),
                  );
                },
              };
            })(),
          ]}
        />
      )}
      {adding && <AddAgent session={run} workspaceId={place.id} onClose={() => setAdding(false)} />}
    </div>
  );
}
