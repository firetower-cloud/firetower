/**
 * The `@` under the caret, in the two places a message is written.
 *
 * `~/mentions` is the text format — what goes under a message and what the
 * transcript reads back out of it. This is the other half: the trigger, the
 * list it opens, and what picking a row does to the draft. All of it was
 * `Composer.tsx`'s until the home screen had to offer the same `@` *before*
 * there is a session, and two copies of one picker is two pickers that
 * disagree within a release — the argument `~/ui/attach` was split out on, for
 * the same two screens.
 *
 * **The two screens differ in one thing, and it is why the home could not
 * simply be wired up.** A mention is an attachment: `mention_artifact` puts
 * the page in the workspace and answers with the path the block names. In a
 * conversation there is a workspace, so a pick places the page there and then.
 * On the home there is none — the workspace is built after `create_session`
 * has already answered — so a pick only holds the artifact, and
 * `~/workspace/outbox` places it alongside the files once there is somewhere
 * to put it.
 *
 * The files half of the list is the conversation's alone, for the same reason:
 * `list_files` reads a worktree, and on the home there is not one yet.
 */
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import type { ReactNode, RefObject } from "react";
import type { Artifact } from "~/api/generated/model";
import { elapsed, minutesSince } from "~/api/view";
import { ArtifactShot } from "~/components/ArtifactShot";
import { MOST_ARTIFACTS, MOST_ROWS, originOf } from "~/mentions";

/**
 * What is being typed after a trigger character, if anything. The web's rule,
 * read at the caret rather than at the end of the draft: an `@` in the middle
 * of a sentence somebody went back to is a trigger too.
 */
export type Token = { kind: "@" | "/"; at: number; query: string; end: number };
export function triggerAt(draft: string, caret: number = draft.length): Token | undefined {
  const head = draft.slice(0, caret);
  const match = /(^|\s)([@/])([^\s]*)$/.exec(head);
  if (!match) return undefined;
  return { kind: match[2] as "@" | "/", at: match.index + match[1].length, query: match[3], end: caret };
}

/** One row of the list above the box. */
export type Suggestion =
  | { kind: "command"; value: string; hint?: string }
  | { kind: "file"; value: string; hint?: string }
  | { kind: "artifact"; artifact: Artifact };

export const directoryOf = (q: string) => (q.includes("/") ? q.slice(0, q.lastIndexOf("/")) : "");

/**
 * The draft with the token under the caret replaced, and where the caret then
 * belongs — just after what was inserted, rather than at the end of whatever
 * sentence followed.
 *
 * Pure, and exported for its own test: a pick in the middle of a sentence is
 * the case nobody tries by hand, and an off-by-one here puts the caret inside
 * the handle it just wrote.
 */
export function replacing(text: string, token: Token, inserted: string): { text: string; caret: number } {
  const before = text.slice(0, token.at);
  const after = text.slice(token.end);
  return { text: `${before}${inserted}${after}`, caret: before.length + inserted.length };
}

/**
 * Eight rows in all, as the `/` list has always had: up to five artifacts, and
 * the files fill what is left.
 *
 * One function rather than one per composer, because the order of the flat
 * list is what the arrow keys count along — and a list that is drawn in one
 * order and counted in another highlights the wrong row.
 */
export function rows(
  artifacts: Artifact[],
  files: Suggestion[],
): { shownArtifacts: Artifact[]; shownFiles: Suggestion[]; suggestions: Suggestion[] } {
  const shownArtifacts = artifacts.slice(0, MOST_ARTIFACTS);
  const shownFiles = files.slice(0, MOST_ROWS - shownArtifacts.length);
  return {
    shownArtifacts,
    shownFiles,
    suggestions: [...shownArtifacts.map((artifact): Suggestion => ({ kind: "artifact", artifact })), ...shownFiles],
  };
}

/**
 * The token under the caret, and everything that follows from it.
 *
 * The list is read at the caret, and Escape closes it until the next trigger —
 * `dismissed` remembers which one was waved away. The caret is put back by
 * hand after a pick, because the box cannot be told where it goes until the
 * rewritten draft has been drawn.
 */
export function useTrigger(
  text: string,
  setText: (next: string) => void,
  box: RefObject<HTMLTextAreaElement | null>,
) {
  const [caret, setCaret] = useState(0);
  const token = triggerAt(text, caret);
  const [dismissed, setDismissed] = useState<number | null>(null);
  const at = token?.at;
  useEffect(() => {
    if (at === undefined) setDismissed(null);
  }, [at]);
  const open = token !== undefined && dismissed !== token.at;

  /* Where the caret belongs once the draft has been rewritten under it: a
     pick replaces the token with a handle, and the caret goes just after that
     rather than to the end of whatever sentence followed. Applied once the
     new text is drawn, because the box cannot be told before. */
  const wantCaret = useRef<number | null>(null);
  useLayoutEffect(() => {
    const el = box.current;
    if (wantCaret.current === null || !el) return;
    const pos = wantCaret.current;
    wantCaret.current = null;
    el.setSelectionRange(pos, pos);
    setCaret(pos);
  }, [text, box]);

  const [pick, setPick] = useState(0);
  useEffect(() => setPick(0), [token?.query, token?.kind]);

  return {
    token,
    open,
    pick,
    setPick,
    /** Where the caret is now, as the box itself reports it. */
    moved: (pos: number) => setCaret(pos),
    /** Leaves the sentence exactly as typed and stays away until the next trigger. */
    dismiss: () => setDismissed(token?.at ?? null),
    /** A pick rewrites the token in place. */
    replace: (inserted: string) => {
      if (!token) return;
      const next = replacing(text, token, inserted);
      setText(next.text);
      wantCaret.current = next.caret;
      box.current?.focus();
    },
  };
}

/**
 * The `@` list, drawn.
 *
 * Two sections, each gone when empty, so a workspace with no artifacts sees
 * the list it always had. The home passes no files and says so: there is no
 * worktree to read, and a line offering one would be promising something this
 * screen cannot do.
 */
export function MentionRows({
  artifacts,
  files,
  sessionId,
  query,
  libraryEmpty,
  offersFiles,
  pick,
  onHover,
  onPick,
}: {
  artifacts: Artifact[];
  files: Suggestion[];
  /** Which session is reading, so a row can say *this workspace*. Empty on the home, where there is none. */
  sessionId: string;
  query: string;
  libraryEmpty: boolean;
  offersFiles: boolean;
  pick: number;
  onHover: (n: number) => void;
  onPick: (sug: Suggestion) => void;
}) {
  const { shownArtifacts, shownFiles } = rows(artifacts, files);
  return (
    <>
      {(shownArtifacts.length > 0 || (query === "" && libraryEmpty)) && <Heading title="Artifacts" count={artifacts.length} />}
      {query === "" && libraryEmpty && (
        <p className="px-2.5 pb-2 text-meta text-mute">No artifacts yet. Ask an agent to make one and it will be listed here.</p>
      )}
      {shownArtifacts.map((a, n) => {
        const here = a.fromSessionId === sessionId;
        return (
          <Option key={a.id} n={n} on={n === pick} onHover={() => onHover(n)} onPick={() => onPick({ kind: "artifact", artifact: a })}>
            <span className="block w-9 shrink-0">
              <ArtifactShot artifact={a} />
            </span>
            <span className={`truncate text-ui ${n === pick ? "text-bone" : "text-text"}`}>{a.title}</span>
            <span className="shrink-0 font-mono text-micro text-mute">v{a.version}</span>
            <span className={`truncate text-meta ${here ? "text-dim" : "text-mute"}`}>{originOf(a, sessionId).label}</span>
            <span className="ml-auto shrink-0 text-micro text-mute">{elapsed(minutesSince(a.updatedAt))}</span>
          </Option>
        );
      })}
      {artifacts.length > shownArtifacts.length && <More n={artifacts.length - shownArtifacts.length} />}
      {shownFiles.length > 0 && <Heading title="Files" count={files.length} />}
      {shownFiles.map((sug, i) => {
        const n = shownArtifacts.length + i;
        return (
          sug.kind === "file" && (
            <Option key={sug.value} n={n} on={n === pick} onHover={() => onHover(n)} onPick={() => onPick(sug)}>
              <span className={`font-mono text-ui ${n === pick ? "text-bone" : "text-text"}`}>{sug.value}</span>
              {sug.hint && <span className="truncate text-meta text-mute">{sug.hint}</span>}
            </Option>
          )
        );
      })}
      {files.length > shownFiles.length && <More n={files.length - shownFiles.length} />}
      {shownArtifacts.length + shownFiles.length === 0 && query !== "" && (
        <p className="px-2.5 py-2 text-meta text-mute">
          {offersFiles ? `Nothing called “${query}” — not an artifact, not a file.` : `No artifact called “${query}”.`}
        </p>
      )}
      {/* The keys where they are used, which is the desk's rule. */}
      <div className="flex items-center gap-3 border-t border-line-soft px-2.5 py-1.5 text-micro text-mute">
        <span className="flex items-center gap-1">
          <span className="keycap">↑</span>
          <span className="keycap">↓</span> move
        </span>
        <span className="flex items-center gap-1">
          <span className="keycap">⏎</span> mention
        </span>
        <span className="flex items-center gap-1">
          <span className="keycap">esc</span> leave it
        </span>
      </div>
    </>
  );
}

/**
 * One row of the list. Picking is on mouse down, with the default prevented,
 * so the box keeps the focus and the caret; hovering moves the highlight the
 * way the arrow keys do.
 */
export function Option({ n, on, onHover, onPick, children }: { n: number; on: boolean; onHover: () => void; onPick: () => void; children: ReactNode }) {
  return (
    <button
      id={`composer-option-${n}`}
      role="option"
      aria-selected={on}
      onMouseEnter={onHover}
      onMouseDown={(e) => {
        e.preventDefault();
        onPick();
      }}
      data-on={on}
      className="row w-full rounded-none"
    >
      {children}
    </button>
  );
}

function Heading({ title, count }: { title: string; count: number }) {
  return (
    <div className="flex items-baseline gap-1.5 px-2.5 pt-2 pb-0.5 text-micro">
      <span className="text-dim">{title}</span>
      <span className="tabular-nums text-mute">{count}</span>
    </div>
  );
}

function More({ n }: { n: number }) {
  return <p className="px-2.5 pb-1.5 text-meta text-mute">{n} more — keep typing</p>;
}
