/**
 * Listening with the on-device model: the microphone, the worker, and what the
 * library's events add up to.
 *
 * Shared by the two things that run the model — the settings page's "Try it"
 * and the composer's microphone — so that what the page proves works is the
 * thing dictation uses, and not a second copy of it that could drift.
 *
 * **The microphone opens first and the model loads behind it.** Loading is a
 * second or two of work, and audio that arrives meanwhile is held and played
 * into the engine once it is ready. The other order loses the first words
 * said, which is the part of a sentence people notice missing — the same
 * reasoning as `early` in `useVoice`.
 */
import type { AsrEvent, FromWorker, ToWorker, Word } from "./asr.worker";
import { Refused } from "./capture";
import { readFiles } from "./local";

/** What the library has said so far: words it is sure of, words it may revise, and lookahead. */
export type Heard = { frozen: Word[]; open: Word[]; tail: Word[] };
export const nothingHeard: Heard = { frozen: [], open: [], tail: [] };

/** Words as text: a space before each unless it is joined to the last (Khmer syllables). */
export function spell(words: Word[]): string {
  return words
    .map((w, i) => (w.text === "\n" || w.text === "\n\n" ? w.text : (i && !w.join ? " " : "") + w.text))
    .join("");
}

/** The state the library's events add up to. Pure, so it can be tested without a microphone. */
export function foldEvents(into: Heard, events: AsrEvent[]): Heard {
  let { frozen, open, tail } = into;
  for (const e of events) {
    if (e.type === "commit") {
      frozen = [...frozen, ...(e.words ?? [])];
      open = [];
      tail = [];
    } else if (e.type === "replace") {
      frozen = e.words ?? [];
      open = [];
      tail = [];
    } else if (e.type === "partial") {
      open = e.open ?? [];
      tail = e.tail ?? [];
    }
    // Anything else — `eou` today, whatever the library adds — carries no words and is not text.
  }
  return { frozen, open, tail };
}

/** Everything heard, as one string. */
export function transcript(h: Heard): string {
  const lead = (ws: Word[], before: boolean) => (before && ws.length && !ws[0]!.join ? " " : "");
  return (
    spell(h.frozen) +
    lead(h.open, h.frozen.length > 0) +
    spell(h.open) +
    lead(h.tail, h.frozen.length + h.open.length > 0) +
    spell(h.tail)
  );
}

/**
 * The same words as the two pieces `splice` knows: settled, and still moving.
 *
 * `skip` is how many words the person has already taken over by editing inside
 * them. The library reports *cumulative* text, so after a reset the words it
 * already wrote would arrive again; they are left out here, counted off the
 * front, and everything after them is the new run's.
 */
export function pieces(h: Heard, skip = 0): { settled: string; live: string } {
  const openFrom = Math.max(0, skip - h.frozen.length);
  const tailFrom = Math.max(0, openFrom - h.open.length);
  return {
    settled: spell(h.frozen.slice(skip)),
    live: [spell(h.open.slice(openFrom)), spell(h.tail.slice(tailFrom))].filter(Boolean).join(" "),
  };
}

/**
 * Without the mark the library puts on a word it cut off.
 *
 * Stopping mid-sentence makes the library end the last word with `...`, to say
 * the speaker was cut off. That is a fact about the recording and not something
 * they said, and in a message to an agent it reads as a trailing thought they
 * never typed. Applied once, to the very last word, when dictation stops — a
 * pause in the middle of speaking is not touched.
 */
export function withoutCutoff(h: Heard): Heard {
  const trim = (ws: Word[]): Word[] => {
    const last = ws[ws.length - 1];
    if (!last || !last.text.endsWith("...")) return ws;
    const text = last.text.slice(0, -3);
    return text ? [...ws.slice(0, -1), { ...last, text }] : ws.slice(0, -1);
  };
  if (h.tail.length) return { ...h, tail: trim(h.tail) };
  if (h.open.length) return { ...h, open: trim(h.open) };
  return { ...h, frozen: trim(h.frozen) };
}

/** The faster build where the engine can run it, else the plain one. Same results. */
async function wasm(): Promise<ArrayBuffer> {
  const relaxed = await fetch("/tinyasr/tinyasr-relaxed.wasm")
    .then((r) => (r.ok ? r.arrayBuffer() : null))
    .catch(() => null);
  if (relaxed && WebAssembly.validate(relaxed)) return relaxed;
  const res = await fetch("/tinyasr/tinyasr.wasm");
  if (!res.ok) throw new Error("The speech engine could not be loaded.");
  return res.arrayBuffer();
}

/** Wait for one kind of message from the worker; an error from it ends the wait. */
function next<T extends FromWorker["type"]>(worker: Worker, type: T): Promise<Extract<FromWorker, { type: T }>> {
  return new Promise((resolve, reject) => {
    const on = (e: MessageEvent<FromWorker>) => {
      if (e.data.type === "error") {
        worker.removeEventListener("message", on);
        reject(new Error(e.data.text));
      } else if (e.data.type === type) {
        worker.removeEventListener("message", on);
        resolve(e.data as Extract<FromWorker, { type: T }>);
      }
    };
    worker.addEventListener("message", on);
  });
}

/** The model is not on this computer (never downloaded, or removed since). */
export class NotDownloaded extends Error {
  constructor() {
    super("Download the model first.");
    this.name = "NotDownloaded";
  }
}

export type Recognition = {
  /** Stop listening and resolve once the last words have been delivered. */
  finish: () => Promise<void>;
  /** Drop everything now, words included. */
  cancel: () => void;
};

/** Held audio is bounded: 40 ms a piece, so this is a minute. Past it the model is not loading. */
const HELD = 1500;

export async function recognise(o: {
  language: string;
  /** What the library opens a session with for `language`. */
  code: string;
  onEvents: (events: AsrEvent[]) => void;
  /** The loudest sample of each 40 ms, 0..1. */
  onPeak: (peak: number) => void;
  /** The engine failed after it was running. Before that, `recognise` rejects. */
  onError: (text: string) => void;
  /** The microphone is open (the system's prompt, if there was one, is answered). */
  onOpen?: () => void;
  signal: AbortSignal;
}): Promise<Recognition> {
  const files = await readFiles(o.language);
  if (!files) throw new NotDownloaded();
  const engine = await wasm();
  o.signal.throwIfAborted();

  let stream: MediaStream;
  try {
    // Raw audio: the model was trained without the browser's echo and noise processing.
    stream = await navigator.mediaDevices.getUserMedia({
      audio: { echoCancellation: false, noiseSuppression: false, autoGainControl: false },
    });
  } catch {
    throw new Refused();
  }
  o.onOpen?.();
  // The device's own rate: a 16 kHz context over a 48 kHz input is silent on some setups. The worklet resamples.
  const ctx = new AudioContext();
  let worker: Worker | null = null;
  let closed = false;
  const held: Float32Array[] = [];
  let live = false;

  const stopMic = () => stream.getTracks().forEach((t) => t.stop());
  const close = () => {
    if (closed) return;
    closed = true;
    stopMic();
    void ctx.close();
    worker?.terminate();
  };
  o.signal.addEventListener("abort", close, { once: true });

  try {
    await ctx.audioWorklet.addModule("/tinyasr/worklet.js");
    const node = new AudioWorkletNode(ctx, "pcm16k");
    node.port.onmessage = (m: MessageEvent<Float32Array>) => {
      if (closed) return;
      let peak = 0;
      for (const v of m.data) peak = Math.max(peak, Math.abs(v));
      o.onPeak(peak);
      if (live && worker) worker.postMessage({ type: "audio", x: m.data } satisfies ToWorker, [m.data.buffer]);
      else if (held.length < HELD) held.push(m.data);
    };
    ctx.createMediaStreamSource(stream).connect(node);
    if (ctx.state === "suspended") await ctx.resume();

    worker = new Worker(new URL("./asr.worker.ts", import.meta.url), { type: "module" });
    const ready = next(worker, "ready");
    worker.postMessage({ type: "init", wasm: engine, vad: files.vad } satisfies ToWorker, [engine, files.vad]);
    await ready;
    o.signal.throwIfAborted();
    const loaded = next(worker, "loaded");
    worker.postMessage({ type: "model", buf: files.model } satisfies ToWorker, [files.model]);
    await loaded;
    o.signal.throwIfAborted();
    worker.postMessage({ type: "start", lang: o.code } satisfies ToWorker);

    worker.addEventListener("message", (e: MessageEvent<FromWorker>) => {
      if (e.data.type === "events") o.onEvents(e.data.ev);
      else if (e.data.type === "error") o.onError(e.data.text);
    });
    // Everything said while it loaded, in order, before anything said now.
    for (const x of held.splice(0)) worker.postMessage({ type: "audio", x } satisfies ToWorker, [x.buffer]);
    live = true;
  } catch (e) {
    close();
    throw e;
  }

  const w = worker;
  return {
    finish: async () => {
      if (closed) return;
      // The microphone first, so nothing more arrives; then ask for the words still owed.
      stopMic();
      live = false;
      const stopped = next(w, "stopped");
      w.postMessage({ type: "stop" } satisfies ToWorker);
      await Promise.race([stopped, new Promise((r) => setTimeout(r, 5000))]).catch(() => {});
      close();
    },
    cancel: close,
  };
}
