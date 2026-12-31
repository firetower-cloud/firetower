/**
 * Trying the on-device model: speak, and see what it hears.
 *
 * This is the whole engine path end to end — the downloaded files, the
 * WebAssembly worker, the microphone at 16 kHz — with the composer left out of
 * it, so somebody can find out in Settings whether the model works on their
 * machine and in their accent *before* it is anything their dictation depends
 * on. It does not touch the message box and sends nothing anywhere.
 *
 * One worker per trial, closed afterwards: the model is a hundred megabytes
 * resident, and a settings page nobody is looking at should not hold it.
 */
import { useCallback, useEffect, useRef, useState } from "react";
import type { AsrEvent, FromWorker, ToWorker, Word } from "./asr.worker";
import { readFiles, type LocalModel } from "./local";

export type Trial = {
  state: "idle" | "loading" | "listening";
  /** Everything heard so far, as text. */
  text: string;
  /** 0..1, the loudest sample of the last 40 ms. */
  level: number;
  error: string | null;
  start: () => void;
  stop: () => void;
};

/** Words as text: a space before each unless it is joined to the last (Khmer syllables). */
function spell(words: Word[]): string {
  return words
    .map((w, i) => (w.text === "\n" || w.text === "\n\n" ? w.text : (i && !w.join ? " " : "") + w.text))
    .join("");
}

/** The transcript the library's events add up to. Pure, so it can be tested without a microphone. */
export function foldEvents(
  into: { frozen: Word[]; open: Word[]; tail: Word[] },
  events: AsrEvent[],
): { frozen: Word[]; open: Word[]; tail: Word[] } {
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

export function transcript(s: { frozen: Word[]; open: Word[]; tail: Word[] }): string {
  const lead = (ws: Word[], before: boolean) => (before && ws.length && !ws[0]!.join ? " " : "");
  return (
    spell(s.frozen) +
    lead(s.open, s.frozen.length > 0) +
    spell(s.open) +
    lead(s.tail, s.frozen.length + s.open.length > 0) +
    spell(s.tail)
  );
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

export function useTrial(local: LocalModel): Trial {
  const [state, setState] = useState<Trial["state"]>("idle");
  const [text, setText] = useState("");
  const [level, setLevel] = useState(0);
  const [error, setError] = useState<string | null>(null);
  const held = useRef<{ worker: Worker; stream: MediaStream; ctx: AudioContext } | null>(null);
  const heard = useRef({ frozen: [] as Word[], open: [] as Word[], tail: [] as Word[] });
  /** Which press this is, so a stop that lands mid-load cancels the load. */
  const turn = useRef(0);

  const release = useCallback(() => {
    const h = held.current;
    held.current = null;
    if (!h) return;
    h.stream.getTracks().forEach((t) => t.stop());
    void h.ctx.close();
    h.worker.terminate();
  }, []);

  const stop = useCallback(() => {
    turn.current++;
    const h = held.current;
    if (h) {
      // The last words land after stop is pressed; ask for them before letting go.
      const done = next(h.worker, "stopped").catch(() => null);
      h.stream.getTracks().forEach((t) => t.stop());
      h.worker.postMessage({ type: "stop" } satisfies ToWorker);
      void done.then(release);
    }
    setLevel(0);
    setState("idle");
  }, [release]);

  const start = useCallback(() => {
    if (held.current || state !== "idle") return;
    const mine = ++turn.current;
    heard.current = { frozen: [], open: [], tail: [] };
    setText("");
    setError(null);
    setState("loading");
    void (async () => {
      let worker: Worker | null = null;
      let stream: MediaStream | null = null;
      let ctx: AudioContext | null = null;
      try {
        const files = await readFiles(local.language);
        if (!files) throw new Error("Download the model first.");
        const engine = await wasm();
        if (turn.current !== mine) return;

        worker = new Worker(new URL("./asr.worker.ts", import.meta.url), { type: "module" });
        const ready = next(worker, "ready");
        worker.postMessage({ type: "init", wasm: engine, vad: files.vad } satisfies ToWorker, [engine, files.vad]);
        await ready;
        const loaded = next(worker, "loaded");
        worker.postMessage({ type: "model", buf: files.model } satisfies ToWorker, [files.model]);
        await loaded;
        if (turn.current !== mine) throw new Error("cancelled");
        worker.postMessage({ type: "start", lang: local.code } satisfies ToWorker);

        // Raw audio: the model was trained without the browser's echo and noise processing.
        stream = await navigator.mediaDevices.getUserMedia({
          audio: { echoCancellation: false, noiseSuppression: false, autoGainControl: false },
        });
        // The device's own rate: a 16 kHz context over a 48 kHz input is silent on some setups. The worklet resamples.
        ctx = new AudioContext();
        await ctx.audioWorklet.addModule("/tinyasr/worklet.js");
        const node = new AudioWorkletNode(ctx, "pcm16k");
        const w = worker;
        node.port.onmessage = (m: MessageEvent<Float32Array>) => {
          let peak = 0;
          for (const v of m.data) peak = Math.max(peak, Math.abs(v));
          setLevel(Math.min(1, peak * 2));
          w.postMessage({ type: "audio", x: m.data } satisfies ToWorker, [m.data.buffer]);
        };
        ctx.createMediaStreamSource(stream).connect(node);
        if (ctx.state === "suspended") await ctx.resume();

        worker.addEventListener("message", (e: MessageEvent<FromWorker>) => {
          if (e.data.type === "events") {
            heard.current = foldEvents(heard.current, e.data.ev);
            setText(transcript(heard.current));
          } else if (e.data.type === "error") {
            setError(e.data.text);
          }
        });
        held.current = { worker, stream, ctx };
        setState("listening");
      } catch (e) {
        worker?.terminate();
        stream?.getTracks().forEach((t) => t.stop());
        void ctx?.close();
        if (turn.current === mine || !(e instanceof Error && e.message === "cancelled")) {
          setError(
            e instanceof DOMException && e.name === "NotAllowedError"
              ? "The microphone is blocked. Allow it for Firetower in your system's privacy settings, then try again."
              : e instanceof Error
                ? e.message
                : "Could not start.",
          );
        }
        setState("idle");
      }
    })();
  }, [local.code, local.language, state]);

  useEffect(() => release, [release]);

  return { state, text, level, error, start, stop };
}
