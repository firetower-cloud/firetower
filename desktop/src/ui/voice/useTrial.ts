/**
 * Trying the on-device model: speak, and see what it hears.
 *
 * This is the whole engine path end to end — the downloaded files, the
 * WebAssembly worker, the microphone at 16 kHz — with the composer left out of
 * it, so somebody can find out in Settings whether the model works on their
 * machine and in their accent. It does not touch the message box and sends
 * nothing anywhere. The engine itself is `engine.ts`, the same one the
 * composer's microphone uses.
 *
 * One worker per trial, closed afterwards: the model is a hundred megabytes
 * resident, and a settings page nobody is looking at should not hold it.
 */
import { useCallback, useEffect, useRef, useState } from "react";
import { Refused } from "./capture";
import { foldEvents, nothingHeard, NotDownloaded, recognise, transcript, type Heard, type Recognition } from "./engine";
import type { LocalModel } from "./local";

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

export function useTrial(local: LocalModel): Trial {
  const [state, setState] = useState<Trial["state"]>("idle");
  const [text, setText] = useState("");
  const [level, setLevel] = useState(0);
  const [error, setError] = useState<string | null>(null);
  const engine = useRef<Recognition | null>(null);
  const abort = useRef<AbortController | null>(null);
  const heard = useRef<Heard>(nothingHeard);

  const release = useCallback(() => {
    abort.current?.abort();
    abort.current = null;
    engine.current = null;
  }, []);

  const stop = useCallback(() => {
    const e = engine.current;
    if (!e) {
      // Pressed while it was still loading: nothing is listening yet, so drop it.
      release();
      setState("idle");
      setLevel(0);
      return;
    }
    // Words still owed arrive through the same callback before this resolves.
    void e.finish().then(release);
    setLevel(0);
    setState("idle");
  }, [release]);

  const start = useCallback(() => {
    if (abort.current || state !== "idle") return;
    heard.current = nothingHeard;
    setText("");
    setError(null);
    setState("loading");
    const mine = new AbortController();
    abort.current = mine;
    void recognise({
      language: local.language,
      code: local.code,
      signal: mine.signal,
      onPeak: (p) => setLevel(Math.min(1, p * 2)),
      onEvents: (ev) => {
        heard.current = foldEvents(heard.current, ev);
        setText(transcript(heard.current));
      },
      onError: setError,
    })
      .then((e) => {
        if (mine.signal.aborted) return e.cancel();
        engine.current = e;
        setState("listening");
      })
      .catch((e: unknown) => {
        if (mine.signal.aborted) return;
        release();
        setState("idle");
        setError(
          e instanceof Refused
            ? "The microphone is blocked. Allow it for Firetower in your system's privacy settings, then try again."
            : e instanceof NotDownloaded || e instanceof Error
              ? e.message
              : "Could not start.",
        );
      });
  }, [local.code, local.language, release, state]);

  useEffect(() => () => abort.current?.abort(), []);

  return { state, text, level, error, start, stop };
}
