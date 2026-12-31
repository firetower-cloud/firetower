/**
 * The recognition worker: TinyASR's WebAssembly, off the interface's thread.
 *
 * Recognition is seconds of arithmetic per second of speech on a slow machine,
 * and the composer must keep typing while it runs, so none of it happens on
 * the page. This file only moves bytes and JSON: the streaming pass, the
 * re-decodes, voice-activity detection and end-of-turn all live in the library.
 *
 * Ported from tinyasr's reference page (`web/index.html`, `worker-src`,
 * Apache-2.0) with two deliberate cuts: **one thread**, because more would need
 * cross-origin isolation and a shared-memory build, which the app's page policy
 * does not give and which is not worth a header change for a settings test; and
 * **no language identification or paragraph splitting**, because a person picks
 * the language and this is not a document.
 *
 * The exports are untyped on purpose: they are a C ABI read off a binary, there
 * is no declaration file, and inventing one here would be a claim the compiler
 * cannot check.
 */
/* eslint-disable @typescript-eslint/no-explicit-any */

export type Word = { text: string; join?: boolean; start?: number };
export type AsrEvent =
  | { type: "commit"; words: Word[] }
  | { type: "replace"; words: Word[] }
  | { type: "partial"; open: Word[]; tail: Word[] }
  /** End of turn at a pause. Carries no words, so it changes nothing in the text. */
  | { type: "eou"; at: number; p: number };

export type ToWorker =
  | { type: "init"; wasm: ArrayBuffer; vad: ArrayBuffer }
  | { type: "model"; buf: ArrayBuffer }
  | { type: "start"; lang: string }
  | { type: "audio"; x: Float32Array }
  | { type: "stop" };

export type FromWorker =
  | { type: "ready" }
  | { type: "loaded"; ms: number }
  | { type: "events"; ev: AsrEvent[] }
  | { type: "stopped" }
  | { type: "error"; text: string };

let x: any = null;
let memory: WebAssembly.Memory;
let vad: Uint8Array | null = null;
let model = 0;
let session = 0;

/** Greedy decoding: beam 4 is about 20% slower in WebAssembly for little gain on dictation. */
const BEAM = 1;

const mem = () => new Uint8Array(memory.buffer);
function str(p: number): string | null {
  if (!p) return null;
  const m = mem();
  let e = p;
  while (m[e]) e++;
  return new TextDecoder().decode(m.slice(p, e));
}
function put(b: Uint8Array): [number, number] {
  const p = x.tinyasr_alloc(b.length);
  mem().set(b, p);
  return [p, b.length];
}
const free = ([p, n]: [number, number]) => x.tinyasr_dealloc(p, n);
function cstr(s: string) {
  return put(new TextEncoder().encode(s + "\0"));
}
function withPcm<T>(a: Float32Array, f: (p: number) => T): T {
  const p = x.tinyasr_alloc(a.length * 4);
  new Float32Array(memory.buffer, p, a.length).set(a);
  try {
    return f(p);
  } finally {
    x.tinyasr_dealloc(p, a.length * 4);
  }
}

function load(buf: ArrayBuffer) {
  if (model) x.tinyasr_free?.(model);
  const a = put(new Uint8Array(buf));
  const v = put(vad!);
  const err = x.tinyasr_alloc(256);
  const m = x.tinyasr_load(a[0], a[1], v[0], v[1], err, 256);
  free(a);
  free(v);
  const e = str(err);
  x.tinyasr_dealloc(err, 256);
  if (!m) throw new Error(e || "could not load the model");
  model = m;
}

function open(lang: string): number {
  const l = cstr(lang);
  const err = x.tinyasr_alloc(512);
  mem()[err] = 0;
  const p = x.tinyasr_session_new(model, l[0], x.tinyasr_clock(), BEAM, 0, err, 512);
  const e = str(err);
  free(l);
  x.tinyasr_dealloc(err, 512);
  if (!p) throw new Error(e || "could not start recognition");
  return p;
}

function stop() {
  if (!session) return;
  const ev = JSON.parse(str(x.tinyasr_session_finish(session)) ?? "[]") as AsrEvent[];
  x.tinyasr_session_free(session);
  session = 0;
  post({ type: "events", ev });
}

const post = (m: FromWorker) => (self as unknown as Worker).postMessage(m);

self.onmessage = async (e: MessageEvent<ToWorker>) => {
  const m = e.data;
  try {
    if (m.type === "init") {
      vad = new Uint8Array(m.vad);
      const ex = (await WebAssembly.instantiate(m.wasm, { env: { now: () => performance.now() / 1000 } })).instance
        .exports as any;
      x = ex;
      memory = ex.memory;
      post({ type: "ready" });
    } else if (m.type === "model") {
      const t = performance.now();
      load(m.buf);
      post({ type: "loaded", ms: performance.now() - t });
    } else if (m.type === "start") {
      stop();
      session = open(m.lang);
    } else if (m.type === "audio") {
      if (session) {
        const out = withPcm(m.x, (p) => x.tinyasr_session_push(session, p, m.x.length));
        post({ type: "events", ev: JSON.parse(str(out) ?? "[]") as AsrEvent[] });
      }
    } else if (m.type === "stop") {
      stop();
      post({ type: "stopped" });
    }
  } catch (err) {
    post({ type: "error", text: err instanceof Error ? err.message : String(err) });
  }
};
