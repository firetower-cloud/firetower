/**
 * Speech to text: where your voice becomes words, and what that needs.
 *
 * Two engines, and the page is the one place both are visible together:
 *
 * - **On this computer.** A model downloaded once into this machine's own
 *   storage. Nothing is uploaded and no key is involved, so it is
 *   *yours alone* — setting it up is nobody's permission to give.
 * - **OpenAI.** One key in the server's vault, shared by everyone on it, with
 *   every use logged. Only an administrator can set it.
 *
 * Drawn from props by `SpeechToTextView` so every state can be looked at
 * without a server; `SpeechToText` is that view wired to the real thing.
 */
import { useEffect, useState } from "react";
import { Cpu, KeyRound, Languages, Mic, Square } from "lucide-react";
import { Icon } from "~/components/ui";
import { Group, Row, Section } from "~/ui/config/bits";
import { setVoiceKey, voiceState } from "~/api/voice";
import { useLocalModel, type LocalModel } from "~/ui/voice/local";
import { useTrial, type Trial } from "~/ui/voice/useTrial";
import { why } from "~/data";

type Server = { configured: boolean; mayConfigure: boolean } | null;

export function SpeechToText() {
  const local = useLocalModel();
  const trial = useTrial(local);
  const [server, setServer] = useState<Server>(null);
  useEffect(() => {
    void voiceState()
      .then(setServer)
      .catch(() => setServer(null));
  }, []);
  return (
    <SpeechToTextView
      local={local}
      trial={trial}
      server={server}
      onSaveKey={async (key) => {
        await setVoiceKey(key);
        setServer({ configured: true, mayConfigure: true });
      }}
    />
  );
}

export function SpeechToTextView({
  local,
  trial,
  server,
  onSaveKey,
}: {
  local: LocalModel;
  trial: Trial;
  /** Null while it is being read, or when it could not be. */
  server: Server;
  onSaveKey: (key: string) => Promise<void>;
}) {
  return (
    <>
      <Section
        title="Speech to text"
        note="Dictation turns what you say into text in the message box. Use a model on this computer, a key for the whole server, or both."
      >
        <Group title="On this computer">
          <Row glyph={<Icon of={Languages} size={16} />} name="Language" sub={languageNote(local)}>
            <LanguagePicker local={local} />
          </Row>
          <Row glyph={<Icon of={Cpu} size={16} />} name="TinyASR" sub={subline(local)}>
            <LocalAction local={local} />
          </Row>
          {local.error && <p className="py-2 text-ui text-brick">{local.error}</p>}
          <TryIt local={local} trial={trial} />
          <p className="py-2 text-meta text-mute">
            Your voice is turned into text on this machine. Nothing is uploaded and no key is needed. It is stored on
            this computer only, so each person (and each computer) sets it up for themselves.
          </p>
        </Group>
        <Group title="OpenAI" note="One key, held in this server's vault and shared by everyone on it. Every use is logged.">
          <Row
            glyph={<Icon of={KeyRound} size={16} />}
            name="OpenAI key"
            sub={server === null ? "Checking…" : server.configured ? "Set" : "Not set"}
          />
          {server?.mayConfigure ? (
            <KeyForm replacing={server.configured} onSave={onSaveKey} />
          ) : (
            server && <p className="py-2 text-meta text-mute">Only an administrator can set or replace the key.</p>
          )}
        </Group>
      </Section>
    </>
  );
}

/** What else the same download understands, said before it is pressed. */
function languageNote(local: LocalModel): string {
  return local.alsoCovers.length
    ? `The same download also understands ${local.alsoCovers.join(", ")}.`
    : "This download understands this language only.";
}

/** Exported for the set-up dialog, which asks the same question. */
export function LanguagePicker({ local, disabled }: { local: LocalModel; disabled?: boolean }) {
  return (
    <select
      value={local.language}
      onChange={(e) => local.setLanguage(e.target.value)}
      disabled={disabled || local.status === "downloading"}
      aria-label="Language to dictate in"
      className="rounded-md border border-line bg-ground px-2 py-1 text-ui text-bone focus:border-mute focus:outline-none"
    >
      {local.languages.map((l) => (
        <option key={l} value={l}>
          {l}
        </option>
      ))}
    </select>
  );
}

function subline(local: LocalModel): string {
  if (!local.available) return `${local.sizeMib.toFixed(1)} MiB · not available in this build yet`;
  if (local.status === "ready") return `${local.sizeMib.toFixed(1)} MiB · downloaded, ready to use`;
  if (local.status === "downloading") return `Downloading… ${Math.round((local.progress ?? 0) * 100)}% of ${local.sizeMib.toFixed(1)} MiB`;
  return `${local.sizeMib.toFixed(1)} MiB · one-time download`;
}

function LocalAction({ local }: { local: LocalModel }) {
  if (!local.available || local.status === "downloading") return null;
  return local.status === "ready" ? (
    <button onClick={local.remove} className="btn quiet h-7 px-2 text-meta">
      Remove
    </button>
  ) : (
    <button onClick={local.download} className="btn h-7 px-2 text-meta">
      Download
    </button>
  );
}

function KeyForm({ replacing, onSave }: { replacing: boolean; onSave: (key: string) => Promise<void> }) {
  const [key, setKey] = useState("");
  const [saving, setSaving] = useState(false);
  const [trouble, setTrouble] = useState<string | null>(null);
  const save = async () => {
    if (!key.trim() || saving) return;
    setSaving(true);
    setTrouble(null);
    try {
      await onSave(key.trim());
      setKey("");
    } catch (e) {
      setTrouble(why(e));
    } finally {
      setSaving(false);
    }
  };
  return (
    <div className="flex flex-wrap items-center gap-2 py-2">
      <input
        type="password"
        value={key}
        onChange={(e) => setKey(e.target.value)}
        onKeyDown={(e) => e.key === "Enter" && void save()}
        placeholder="sk-…"
        spellCheck={false}
        aria-label={replacing ? "New OpenAI key" : "OpenAI key"}
        className="w-72 rounded-md border border-line bg-ground px-2.5 py-1.5 font-mono text-ui text-bone placeholder:text-mute focus:border-mute focus:outline-none"
      />
      <button onClick={() => void save()} disabled={!key.trim() || saving} className="btn h-8 px-3 text-meta disabled:opacity-50">
        {saving ? "Saving…" : replacing ? "Replace key" : "Save key"}
      </button>
      {trouble && <span className="text-meta text-brick">{trouble}</span>}
    </div>
  );
}

/**
 * Say something and see what the model writes.
 *
 * Only offered once the model is here: until then there is nothing to try, and
 * a disabled control with no reason beside it is the thing nobody can act on.
 * Nothing said here leaves the computer or reaches a message box.
 */
function TryIt({ local, trial }: { local: LocalModel; trial: Trial }) {
  if (local.status !== "ready") return null;
  const on = trial.state === "listening";
  const loading = trial.state === "loading";
  return (
    <div className="py-3">
      <div className="flex items-center gap-3">
        <button
          onClick={on ? trial.stop : trial.start}
          disabled={loading}
          className="btn flex h-8 items-center gap-1.5 px-3 text-meta disabled:opacity-50"
        >
          <Icon of={on ? Square : Mic} size={14} />
          {loading ? "Loading the model…" : on ? "Stop" : "Try it"}
        </button>
        {on && <Level level={trial.level} />}
        {on && <span className="text-meta text-mute">Listening. Say something in {local.language}.</span>}
      </div>
      {(trial.text || on) && (
        <p
          data-testid="trial-text"
          className="mt-2.5 min-h-[3.5rem] rounded-md border border-line bg-ground px-3 py-2 text-ui leading-relaxed text-bone"
        >
          {trial.text || <span className="text-mute">Waiting for speech…</span>}
        </p>
      )}
      {trial.error && <p className="mt-2 text-meta text-brick">{trial.error}</p>}
      {!on && !trial.text && !trial.error && (
        <p className="mt-2 text-meta text-mute">
          Speak and see what it writes. Nothing leaves this computer, and nothing is sent to a message box.
        </p>
      )}
    </div>
  );
}

/** A level meter: the only thing that tells *hearing you* apart from *hung*. */
function Level({ level }: { level: number }) {
  return (
    <span className="flex h-3.5 w-24 items-center rounded-full bg-line" aria-hidden>
      <span className="h-full rounded-full bg-bone transition-[width] duration-100" style={{ width: `${Math.round(level * 100)}%` }} />
    </span>
  );
}
