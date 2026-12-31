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
import "~/styles.css";

const nothing = () => {};
const local = (o: Partial<LocalModel>): LocalModel => ({
  available: true,
  status: "absent",
  progress: null,
  language: "English",
  languages: LANGUAGES,
  setLanguage: nothing,
  sizeMib: 30.7,
  alsoCovers: ["Spanish", "Italian", "Portuguese"],
  error: null,
  download: nothing,
  remove: nothing,
  ...o,
});

const states: Record<string, React.ComponentProps<typeof SpeechToTextView>> = {
  "admin-absent": { local: local({}), server: { configured: false, mayConfigure: true }, onSaveKey: async () => {} },
  "admin-ready": { local: local({ status: "ready" }), server: { configured: true, mayConfigure: true }, onSaveKey: async () => {} },
  "member-downloading": {
    local: local({ status: "downloading", progress: 0.42 }),
    server: { configured: false, mayConfigure: false },
    onSaveKey: async () => {},
  },
};
const only = new URLSearchParams(location.search).get("only") ?? "admin-absent";

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <div className="pg" style={{ maxWidth: "48rem", margin: "0 auto", padding: "2rem" }}>
      {only === "live" ? <SpeechToText /> : <SpeechToTextView {...states[only]!} />}
    </div>
  </StrictMode>,
);
