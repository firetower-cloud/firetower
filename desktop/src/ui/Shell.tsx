/**
 * A shell in the session's workspace.
 *
 * Yours, not the agent's: keystrokes go through untouched, so `Ctrl-C`, `Tab`
 * and arrows do what a terminal does with them. The protocol is the web's —
 * a WebSocket to `sessions/{id}/pty`, bytes both ways, a text frame to
 * resize — and so is the reconnect while a session is still starting.
 *
 * What is added is what an editor's terminal has: paths in the output open
 * the file (checked against the workspace first), `⌘F` searches the
 * scrollback, `⌘K` clears, and `⌘C`/`⌘V` are copy and paste rather than
 * anything the pty would see.
 *
 * **Copy is this file's, paste is the browser's**, and the asymmetry is
 * measured rather than tidy. xterm keeps its own selection and never makes a
 * DOM one, so the platform's copy — which is what `⌘C` is in a WebKit view,
 * and what the Edit menu's Copy sends — finds nothing selected and copies
 * nothing. Chrome fires a `copy` event regardless and xterm fills it in,
 * which is why this read as working for as long as the desktop app went
 * unchecked. Paste needs none of that: xterm's textarea really is editable,
 * so the platform pastes into it and xterm turns the event into input.
 *
 * It stays mounted behind a hidden panel. The worker ends the shell when its
 * viewer detaches, so hiding must never detach — only closing does.
 */
import { useEffect, useRef, useState } from "react";
import type { Terminal as Xterm } from "@xterm/xterm";
import type { SearchAddon as Search } from "@xterm/addon-search";
import "@xterm/xterm/css/xterm.css";
import { Search as SearchIcon, X } from "lucide-react";
import { token, wsBase } from "~/client/http";
import { findPaths, resolvePath } from "~/paths";
import { installedApp } from "~/installed-app";
import { isMac } from "~/platform";

/**
 * Which ⌘ chord the terminal takes from xterm, and what it means.
 *
 * **`⌘F` is the only one a served page keeps**, which is the whole of the
 * shortcut decision at this surface: it was measured arriving in Chrome and in
 * Safari with the browser's own find bar suppressed, and clearing the buffer
 * goes with every other ⌘ chord there. It is the one removal with no button
 * behind it, and the door is the one every terminal has — typing `clear`. See
 * `~/installed-app` and `evidence/ticket-06/`.
 *
 * Pure and exported because the gate otherwise lives inside xterm's
 * `attachCustomKeyEventHandler`, set up in an effect, which
 * `renderToStaticMarkup` cannot reach. `Inspector.tsx`'s `tabsFor` is the
 * precedent; `installed-only.test.tsx` asserts both answers.
 *
 * **Copy is claimed in both**, because no platform can do it here: xterm's
 * selection is its own and a native copy finds an empty document selection.
 * Paste is still the browser's — it works without help, and asking for the
 * clipboard to read it would put a permission prompt in front of `⌘V`.
 */
export function terminalKey(k: string, installed: boolean): "find" | "clear" | "copy" | null {
  if (k === "f") return "find";
  if (k === "c") return "copy";
  if (k === "k" && installed) return "clear";
  return null;
}

/**
 * The selection, on the clipboard.
 *
 * **A textarea first, and the clipboard API only if that fails**, which is the
 * opposite of the usual order and is measured rather than preferred. In the
 * desktop app's WebKit view `navigator.clipboard.writeText` is present and
 * rejects — *"not allowed by the user agent … in the current context"* —
 * because WebKit will only write the clipboard while a keypress is still being
 * handled. A rejection is a promise, and by the time it arrives the keypress
 * is over, so a fallback hanging off `.catch` is a fallback that cannot run.
 * The textarea does the whole thing inside the keydown, where every engine
 * allows it.
 *
 * Focus goes back where it was. The textarea has to take it to be copied from,
 * and the terminal not getting it back is the next keystroke going nowhere.
 */
export function copyOut(text: string) {
  const had = document.activeElement as HTMLElement | null;
  const held = document.createElement("textarea");
  held.value = text;
  held.setAttribute("aria-hidden", "true");
  held.style.cssText = "position:fixed;top:-9999px;opacity:0";
  document.body.append(held);
  held.select();
  let copied = false;
  try {
    copied = document.execCommand("copy");
  } catch {
    copied = false;
  }
  held.remove();
  had?.focus();
  // A browser that has retired the old command. The API is what is left.
  if (!copied) void navigator.clipboard?.writeText(text);
}

type State = "connecting" | "live" | "closed";

export function Shell({
  sessionId,
  ended,
  showing,
  onOpenPath,
}: {
  sessionId: string;
  ended: boolean;
  showing: boolean;
  onOpenPath: (path: string, line?: number) => void;
}) {
  const host = useRef<HTMLDivElement>(null);
  const instance = useRef<Xterm | null>(null);
  const searcher = useRef<Search | null>(null);
  const open = useRef(onOpenPath);
  open.current = onOpenPath;
  const [state, setState] = useState<State>("connecting");
  const [attempt, setAttempt] = useState(0);
  const [finding, setFinding] = useState<string | null>(null);

  // A session still starting refuses the first attach; trying again is this
  // component's job, not the person's.
  useEffect(() => {
    if (state !== "closed" || ended) return;
    const again = setTimeout(() => setAttempt((n) => n + 1), 1_500);
    return () => clearTimeout(again);
  }, [state, ended]);

  useEffect(() => {
    if (!host.current || ended) return;
    setState("connecting");
    let disposed = false;
    let socket: WebSocket | null = null;
    let cleanup = () => {};

    (async () => {
      const [{ Terminal: Xterm }, { FitAddon }, { SearchAddon }, { WebglAddon }] = await Promise.all([import("@xterm/xterm"), import("@xterm/addon-fit"), import("@xterm/addon-search"), import("@xterm/addon-webgl")]);
      if (disposed || !host.current) return;

      const mono = paint("--font-jetbrains");
      const term = new Xterm({
        fontFamily: `${mono || "ui-monospace"}, ui-monospace, SFMono-Regular, Menlo, monospace`,
        fontSize: size("--text-code"),
        lineHeight: 1.35,
        cursorBlink: true,
        macOptionIsMeta: true,
        theme: {
          background: paint("--color-ground"),
          foreground: paint("--color-text"),
          cursor: paint("--color-ember"),
          selectionBackground: paint("--color-overlay"),
        },
        scrollback: 10000,
      });
      const fit = new FitAddon();
      const search = new SearchAddon();
      term.loadAddon(fit);
      term.loadAddon(search);
      term.open(host.current);
      /* On the GPU, because xterm 6 draws into the DOM when nothing says
         otherwise: a span per run of cells, laid out again every repaint.
         Measured in this panel at ~200×30 over 400 full-screen repaints,
         that laying out is a second of main thread — 1000ms of layout and
         style against 0ms here, and a third off the whole frame's work.

         A machine with no WebGL to give (a remote desktop, a driver on the
         blocklist) throws on construction, and a context lost later takes
         the addon down with it. Both leave the DOM renderer underneath,
         which is what xterm goes back to on its own. */
      try {
        const gpu = new WebglAddon();
        gpu.onContextLoss(() => gpu.dispose());
        term.loadAddon(gpu);
      } catch {
        // The DOM renderer stays. Slower, and it draws the same thing.
      }
      fit.fit();
      instance.current = term;
      searcher.current = search;

      /* ⌘ is the app's, not the pty's. Paste is left to the browser (xterm
         turns a paste event into input); the rest are handled here and
         swallowed so the workbench never sees them either. */
      term.attachCustomKeyEventHandler((e) => {
        /* On macOS ⌘ is the app's and Ctrl is the pty's. Elsewhere Ctrl is
           the pty's too (Ctrl-C has to interrupt), so the app's keys there
           are Ctrl+Shift, as terminals on those platforms have them. */
        const ours = isMac ? e.metaKey : e.ctrlKey && e.shiftKey;
        if (!ours || e.type !== "keydown") return true;
        const k = e.key.toLowerCase();
        // Paste: the browser's, and nobody else's business.
        if (k === "v") return false;
        /* Ours — and stopped here, so the rest of the app's shortcuts never
           hear them. ⌘J goes on up: it is the panel's. Which of the three is
           ours is `terminalKey` above.

           **⌘K is the terminal's outright now.** It used to be shared: here
           it cleared the buffer and everywhere else it opened the palette,
           which is why the claim had to be stopped at this boundary. The
           palette has gone and nothing above listens for it, so the sharing
           is over and the clearing is unchanged. */
        const claimed = terminalKey(k, installedApp());
        /* Copy with nothing selected is not a copy. Handing it back means the
           app's own ⌘C still reaches whatever else on the page has a
           selection, which is where it went before this file claimed it. */
        if (claimed === "copy" && !term.getSelection()) return false;
        if (claimed) {
          e.preventDefault();
          e.stopPropagation();
          if (claimed === "clear") term.clear();
          else if (claimed === "copy") copyOut(term.getSelection());
          else setFinding("");
          return false;
        }
        if (k !== "j") e.stopPropagation();
        return false;
      });

      /* Paths in the output open the file — after the workspace has said the
         path is real, so nothing is underlined that would open nothing. */
      const links = {
        provideLinks(y: number, callback: (links: { range: { start: { x: number; y: number }; end: { x: number; y: number } }; text: string; activate: () => void }[] | undefined) => void) {
          const text = term.buffer.active.getLine(y - 1)?.translateToString(true) ?? "";
          const found = findPaths(text);
          if (found.length === 0) return callback(undefined);
          Promise.all(found.map((f) => resolvePath(sessionId, f.path))).then((real) => {
            callback(
              found.flatMap((f, i) =>
                real[i]
                  ? [{ range: { start: { x: f.start + 1, y }, end: { x: f.end, y } }, text: f.text, activate: () => open.current(real[i]!, f.line) }]
                  : [],
              ),
            );
          });
        },
      };
      term.registerLinkProvider(links);
      if (import.meta.env.DEV) Object.assign(window, { __ftTerm: term, __ftLinks: links });

      const url = new URL(`${wsBase()}/api/v1/sessions/${sessionId}/pty`);
      url.searchParams.set("shell", "true");
      url.searchParams.set("cols", String(term.cols));
      url.searchParams.set("rows", String(term.rows));
      const auth = token();
      if (auth) url.searchParams.set("t", auth);

      socket = new WebSocket(url);
      socket.binaryType = "arraybuffer";
      socket.onopen = () => setState("live");
      socket.onclose = () => setState("closed");
      socket.onerror = () => setState("closed");
      socket.onmessage = (event) => {
        if (typeof event.data === "string") {
          term.writeln(`\r\n\x1b[31m${event.data}\x1b[0m`);
          return;
        }
        term.write(new Uint8Array(event.data));
      };
      const typed = term.onData((data) => {
        if (socket?.readyState === WebSocket.OPEN) socket.send(new TextEncoder().encode(data));
      });
      const resize = () => {
        if (!host.current || host.current.clientHeight === 0) return;
        fit.fit();
        if (socket?.readyState === WebSocket.OPEN) socket.send(JSON.stringify({ t: "Resize", cols: term.cols, rows: term.rows }));
      };
      const observer = new ResizeObserver(resize);
      observer.observe(host.current);

      cleanup = () => {
        observer.disconnect();
        typed.dispose();
        socket?.close();
        term.dispose();
        instance.current = null;
        searcher.current = null;
      };
    })();

    return () => {
      disposed = true;
      cleanup();
    };
  }, [sessionId, attempt, ended]);

  // Focus follows the panel: a focused terminal you cannot see would take
  // your keystrokes.
  useEffect(() => {
    if (showing && state === "live" && finding === null) instance.current?.focus();
    else if (!showing) instance.current?.blur();
  }, [showing, state, finding]);

  return (
    <div className="relative h-full overflow-hidden bg-ground">
      {/* Padding on the host itself: the fit addon measures this element's content box. */}
      <div ref={host} className="h-full w-full p-[6px]" />

      {ended && (
        <div className="absolute inset-0 grid place-items-center bg-ground">
          <p className="text-meta text-mute">This session has ended. There is no shell to open.</p>
        </div>
      )}

      {!ended && state === "closed" && (
        <div className="absolute top-2 right-3 flex items-center gap-2 rounded-md border border-line bg-panel px-2.5 py-1.5">
          <span className="h-1.5 w-1.5 rounded-full border border-mute" />
          <span className="text-meta text-mute">Detached</span>
          <button onClick={() => setAttempt((n) => n + 1)} className="text-meta text-dim transition-colors hover:text-bone">Reconnect</button>
        </div>
      )}

      {finding !== null && (
        <div className="absolute top-2 right-3 flex items-center gap-1.5 rounded-md border border-line bg-panel py-1 pr-1 pl-2.5 shadow-(--shadow-float)">
          <SearchIcon className="h-3.5 w-3.5 text-mute" strokeWidth={1.75} />
          <input
            autoFocus
            value={finding}
            onChange={(e) => {
              setFinding(e.target.value);
              searcher.current?.findNext(e.target.value, { incremental: true });
            }}
            onKeyDown={(e) => {
              if (e.key === "Escape") setFinding(null);
              if (e.key === "Enter") (e.shiftKey ? searcher.current?.findPrevious(finding) : searcher.current?.findNext(finding));
            }}
            placeholder="Find in scrollback"
            className="w-48 bg-transparent font-mono text-meta text-bone placeholder:text-mute focus:outline-none"
          />
          <button onClick={() => setFinding(null)} className="grid h-6 w-6 place-items-center rounded text-mute hover:bg-raise hover:text-bone"><X className="h-3.5 w-3.5" strokeWidth={2} /></button>
        </div>
      )}
    </div>
  );
}

/** A colour or a font from the design tokens, for the one consumer that paints into a canvas. */
function paint(name: string): string {
  return getComputedStyle(document.documentElement).getPropertyValue(name).trim();
}

/**
 * A type size from the scale, in the pixels a canvas needs.
 *
 * The terminal is drawn by xterm onto a canvas, so it is the one surface in
 * the app that cannot be given a class — it has to be told a number. Read
 * from the token rather than written down here, because a size written at the
 * point of use is exactly what `just check-style` exists to stop: the file
 * tree and the diff carried their own for months and a whole type scale went
 * up around them.
 */
function size(name: string): number {
  const held = paint(name);
  const n = parseFloat(held);
  if (!Number.isFinite(n)) return 13;
  return held.endsWith("rem") ? n * parseFloat(getComputedStyle(document.documentElement).fontSize || "16") : n;
}
