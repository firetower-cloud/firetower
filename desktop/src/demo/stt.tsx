/**
 * The Speech to text settings pane, in each state it can be in, on one page.
 *
 * The real `SpeechToTextView` with props instead of a server, for the same
 * reason `voice.tsx` forces the dictation states. Dev only: served at
 * `/demo-stt.html`, not a build entry.
 */
import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { SpeechToText, SpeechToTextView } from "~/ui/config/SpeechToText";
import { LANGUAGES } from "~/ui/voice/languages";
import type { LocalModel } from "~/ui/voice/local";
import type { Trial } from "~/ui/voice/useTrial";
import "~/styles.css";

const nothing = () => {};
const local = (o: Partial<LocalModel>): LocalModel => ({
  available: true,
  status: "absent",
  progress: null,
  language: "English",
  code: "en",
  languages: LANGUAGES,
  setLanguage: nothing,
  sizeMib: 30.7,
  alsoCovers: ["Spanish", "Italian", "Portuguese"],
  error: null,
  download: nothing,
  remove: nothing,
  ...o,
});

const idle: Trial = { state: "idle", text: "", level: 0, error: null, start: nothing, stop: nothing };
const states: Record<string, React.ComponentProps<typeof SpeechToTextView>> = {
  "admin-absent": { local: local({}), trial: idle, server: { configured: false, mayConfigure: true }, onSaveKey: async () => {} },
  "admin-ready": { local: local({ status: "ready" }), trial: idle, server: { configured: true, mayConfigure: true }, onSaveKey: async () => {} },
  "member-downloading": {
    local: local({ status: "downloading", progress: 0.42 }),
    trial: idle,
    server: { configured: false, mayConfigure: false },
    onSaveKey: async () => {},
  },
};
states["trying"] = {
  local: local({ status: "ready" }),
  trial: { ...idle, state: "listening", level: 0.55, text: "Okay, let's open the settings page and check the speech to text tab." },
  server: { configured: true, mayConfigure: true },
  onSaveKey: async () => {},
};
const only = new URLSearchParams(location.search).get("only") ?? "admin-absent";

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <div className="pg" style={{ maxWidth: "48rem", margin: "0 auto", padding: "2rem" }}>
      {only === "live" ? <SpeechToText /> : <SpeechToTextView {...states[only]!} />}
    </div>
  </StrictMode>,
);
