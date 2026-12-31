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
 * **The engine is not here yet.** A downloaded model is stored and reported
 * ready, but nothing dictates with it until the tinyasr runtime is wired into
 * `useVoice`. `ready` therefore means *the file is here*, not *it will be used*.
 */
import { useSyncExternalStore } from "react";
import { alsoCovers, bundleFor, guessLanguage, LANGUAGES } from "./languages";

export type LocalModel = {
  /** This build can store a model at all. */
  available: boolean;
  /** Not downloaded, on its way, or ready (the file is here). */
  status: "absent" | "downloading" | "ready";
  /** 0..1 while downloading, else null. */
  progress: number | null;
  /** The language to dictate in, and every one that can be chosen. */
  language: string;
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

const urlOf = (id: string) => `${BASE}${id}.tzf.gz`;

type Store = {
  language: string;
  /** Bundles whose file is in the cache. */
  ready: Set<string>;
  /** Bundle → 0..1, while it is coming down. */
  progress: Map<string, number>;
  error: string | null;
};

let store: Store = {
  language: typeof localStorage === "undefined" ? "English" : (localStorage.getItem(LANGUAGE_KEY) ?? guessLanguage()),
  ready: new Set(),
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

/** Which bundles are already here. Asked once, at first use. */
let scanned = false;
function scan() {
  if (scanned || !supported) return;
  scanned = true;
  void caches
    .open(CACHE)
    .then((c) => c.keys())
    .then((keys) => {
      const here = new Set<string>();
      for (const k of keys) {
        const id = k.url.slice(BASE.length).replace(/\.tzf\.gz$/, "");
        if (k.url.startsWith(BASE)) here.add(id);
      }
      set({ ready: here });
    })
    .catch(() => {});
}

async function download(id: string, expectedMib: number) {
  if (store.progress.has(id)) return;
  const going = (n: number) => set({ progress: new Map(store.progress).set(id, n), error: null });
  going(0);
  try {
    const res = await fetch(urlOf(id));
    if (!res.ok || !res.body) throw new Error(`Hugging Face answered ${res.status}.`);
    const total = Number(res.headers.get("content-length")) || expectedMib * 1048576;
    const reader = res.body.getReader();
    const chunks: Uint8Array<ArrayBuffer>[] = [];
    let got = 0;
    for (;;) {
      const { done, value } = await reader.read();
      if (done) break;
      chunks.push(value as Uint8Array<ArrayBuffer>);
      got += value.length;
      going(Math.min(0.99, got / total));
    }
    // Kept only when it is all there: a model cut short is worse than none.
    if (res.headers.get("content-length") && got !== Number(res.headers.get("content-length"))) {
      throw new Error("The download was cut short. Try again.");
    }
    const cache = await caches.open(CACHE);
    await cache.put(urlOf(id), new Response(new Blob(chunks), { headers: { "content-type": "application/gzip" } }));
    set({ ready: new Set(store.ready).add(id) });
  } catch (e) {
    set({ error: e instanceof Error ? e.message : "The download failed." });
  } finally {
    const next = new Map(store.progress);
    next.delete(id);
    set({ progress: next });
  }
}

async function remove(id: string) {
  await (await caches.open(CACHE)).delete(urlOf(id));
  const next = new Set(store.ready);
  next.delete(id);
  set({ ready: next });
}

const subscribe = (l: () => void) => {
  listeners.add(l);
  return () => void listeners.delete(l);
};
const snapshot = () => store;

export function useLocalModel(): LocalModel {
  scan();
  const s = useSyncExternalStore(subscribe, snapshot, snapshot);
  const bundle = bundleFor(s.language);
  const id = bundle?.id ?? "";
  const progress = s.progress.get(id) ?? null;
  return {
    available: supported && !!bundle,
    status: progress !== null ? "downloading" : s.ready.has(id) ? "ready" : "absent",
    progress,
    language: s.language,
    languages: LANGUAGES,
    setLanguage: (language) => {
      localStorage.setItem(LANGUAGE_KEY, language);
      set({ language, error: null });
    },
    sizeMib: bundle?.sizeMib ?? 35,
    alsoCovers: alsoCovers(s.language),
    error: s.error,
    download: () => void download(id, bundle?.sizeMib ?? 35),
    remove: () => void remove(id),
  };
}
