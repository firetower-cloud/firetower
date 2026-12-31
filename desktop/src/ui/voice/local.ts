/**
 * The on-device speech model, as the screens see it — and its download.
 *
 * Per computer rather than per server: the model lives in this machine's own
 * storage, so two people on one Firetower can disagree about it and so can one
 * person on two computers. That is the difference from the OpenAI key, which
 * the server holds for everybody.
 *
 * **One language at a time, because the download depends on it.** TinyASR
 * ships bundles — see `languages.ts` — so the size, and which file, follow the
 * language picked. The choice is remembered on this computer.
 *
 * **Downloaded from Hugging Face** (`TelegramMessenger/TinyASR`, `models/`),
 * which is public and ungated, so nothing here needs a key or an account. The
 * file is kept whole in the Cache API under its own URL: that is the browser's
 * own place for "a response I fetched once", it survives restarts, and removing
 * it is one call.
 *
 * **Two files, not one.** A model needs the voice-activity detector beside it
 * (`silero_vad.onnx.gz`, 1.8 MiB, the same for every language), which is
 * fetched once and shared. The size quoted is both, minus whatever is already
 * here.
 *
 * **The engine runs in the settings test, not in dictation yet.** `ready` means
 * the files are here and `~/ui/voice/useTrial` can run them; `useVoice` does
 * not use them, so the composer's microphone still needs the OpenAI key.
 */
import { useSyncExternalStore } from "react";
import { alsoCovers, bundleFor, codeFor, guessLanguage, LANGUAGES } from "./languages";

export type LocalModel = {
  /** This build can store a model at all. */
  available: boolean;
  /** Not downloaded, on its way, or ready (the file is here). */
  status: "absent" | "downloading" | "ready";
  /** 0..1 while downloading, else null. */
  progress: number | null;
  /** The language to dictate in, and every one that can be chosen. */
  language: string;
  /** What the library opens a session with for it: `en`, `zh-Hans`… */
  code: string;
  languages: string[];
  setLanguage: (language: string) => void;
  /** Download size of the bundle for `language`, MiB, and what else it understands. */
  sizeMib: number;
  alsoCovers: string[];
  error: string | null;
  download: () => void;
  remove: () => void;
};

const BASE = "https://huggingface.co/TelegramMessenger/TinyASR/resolve/main/models/";
const CACHE = "firetower-tinyasr";
const LANGUAGE_KEY = "ft.voice.local.language";
/** The detector every model shares. */
const VAD = "silero_vad.onnx.gz";
const VAD_MIB = 1.8;

const modelUrl = (id: string) => `${BASE}${id}.tzf.gz`;
const vadUrl = () => `${BASE}${VAD}`;

type Store = {
  language: string;
  /** Cache keys held: model URLs and the detector's. */
  held: Set<string>;
  /** Bundle → 0..1, while it is coming down. */
  progress: Map<string, number>;
  error: string | null;
};

let store: Store = {
  language: typeof localStorage === "undefined" ? "English" : (localStorage.getItem(LANGUAGE_KEY) ?? guessLanguage()),
  held: new Set(),
  progress: new Map(),
  error: null,
};
const listeners = new Set<() => void>();
/** Replaced, never mutated, so `useSyncExternalStore` sees a new snapshot. */
function set(next: Partial<Store>) {
  store = { ...store, ...next };
  listeners.forEach((l) => l());
}

const supported = typeof caches !== "undefined" && typeof fetch !== "undefined";

/** Which files are already here. Asked once, at first use. */
let scanned = false;
function scan() {
  if (scanned || !supported) return;
  scanned = true;
  void caches
    .open(CACHE)
    .then((c) => c.keys())
    .then((keys) => set({ held: new Set(keys.map((k) => k.url)) }))
    .catch(() => {});
}

/** Fetch one file, reporting bytes as they arrive, and keep it only if it is whole. */
async function fetchInto(url: string, onBytes: (n: number) => void, expectedBytes: number) {
  const res = await fetch(url);
  if (!res.ok || !res.body) throw new Error(`Hugging Face answered ${res.status}.`);
  const declared = Number(res.headers.get("content-length")) || 0;
  const reader = res.body.getReader();
  const chunks: Uint8Array<ArrayBuffer>[] = [];
  let got = 0;
  for (;;) {
    const { done, value } = await reader.read();
    if (done) break;
    chunks.push(value as Uint8Array<ArrayBuffer>);
    got += value.length;
    onBytes(value.length);
  }
  // Kept only when it is all there: a model cut short is worse than none.
  if (declared && got !== declared) throw new Error("The download was cut short. Try again.");
  if (!declared && got < expectedBytes * 0.5) throw new Error("The download was cut short. Try again.");
  const cache = await caches.open(CACHE);
  await cache.put(url, new Response(new Blob(chunks), { headers: { "content-type": "application/gzip" } }));
  set({ held: new Set(store.held).add(url) });
}

async function download(id: string, modelMib: number) {
  if (store.progress.has(id)) return;
  const going = (n: number) => set({ progress: new Map(store.progress).set(id, n), error: null });
  going(0);
  try {
    // Only what is missing: the detector is shared, so a second language does not fetch it again.
    const wanted = [
      ...(store.held.has(modelUrl(id)) ? [] : [{ url: modelUrl(id), mib: modelMib }]),
      ...(store.held.has(vadUrl()) ? [] : [{ url: vadUrl(), mib: VAD_MIB }]),
    ];
    const total = wanted.reduce((n, w) => n + w.mib * 1048576, 0) || 1;
    let got = 0;
    for (const w of wanted) {
      await fetchInto(
        w.url,
        (n) => {
          got += n;
          going(Math.min(0.99, got / total));
        },
        w.mib * 1048576,
      );
    }
  } catch (e) {
    set({ error: e instanceof Error ? e.message : "The download failed." });
  } finally {
    const next = new Map(store.progress);
    next.delete(id);
    set({ progress: next });
  }
}

/** Remove the language's model. The detector stays: other languages use it. */
async function remove(id: string) {
  await (await caches.open(CACHE)).delete(modelUrl(id));
  const next = new Set(store.held);
  next.delete(modelUrl(id));
  set({ held: next });
}

const subscribe = (l: () => void) => {
  listeners.add(l);
  return () => void listeners.delete(l);
};
const snapshot = () => store;

async function gunzip(res: Response): Promise<ArrayBuffer> {
  return new Response(res.body!.pipeThrough(new DecompressionStream("gzip"))).arrayBuffer();
}

/**
 * The two files the engine loads, decompressed, or null when either is missing.
 * Read at the moment of use rather than held, so a removed model cannot be run.
 */
export async function readFiles(language: string): Promise<{ model: ArrayBuffer; vad: ArrayBuffer } | null> {
  const bundle = bundleFor(language);
  if (!supported || !bundle) return null;
  const cache = await caches.open(CACHE);
  const [m, v] = await Promise.all([cache.match(modelUrl(bundle.id)), cache.match(vadUrl())]);
  if (!m || !v) return null;
  return { model: await gunzip(m), vad: await gunzip(v) };
}

export function useLocalModel(): LocalModel {
  scan();
  const s = useSyncExternalStore(subscribe, snapshot, snapshot);
  const bundle = bundleFor(s.language);
  const id = bundle?.id ?? "";
  const progress = s.progress.get(id) ?? null;
  const haveModel = s.held.has(modelUrl(id));
  const haveVad = s.held.has(vadUrl());
  return {
    available: supported && !!bundle,
    status: progress !== null ? "downloading" : haveModel && haveVad ? "ready" : "absent",
    progress,
    language: s.language,
    code: codeFor(s.language) ?? "en",
    languages: LANGUAGES,
    setLanguage: (language) => {
      localStorage.setItem(LANGUAGE_KEY, language);
      set({ language, error: null });
    },
    // What is still to download, so the figure is what the person will actually wait for.
    sizeMib: (bundle?.sizeMib ?? 35) + (haveVad ? 0 : VAD_MIB),
    alsoCovers: alsoCovers(s.language),
    error: s.error,
    download: () => void download(id, bundle?.sizeMib ?? 35),
    remove: () => void remove(id),
  };
}
