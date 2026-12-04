import { defineConfig } from "vitest/config";
import { fileURLToPath } from "node:url";

export default defineConfig({
  test: {
    exclude: ["**/node_modules/**", "**/src-tauri/**"],
    /**
     * Fifteen seconds, not the default five.
     *
     * **One pattern in `ui/` costs an order of magnitude more than every
     * other test here, and nobody chose five seconds for it.** The shell
     * tests — `installed-only.test.tsx`, `browser-chrome.test.tsx`,
     * `org-switcher.test.tsx` — answer questions about what the *window*
     * draws against what a *browser tab* draws, and the seam they flip is
     * resolved at module load. So each render is `vi.resetModules()` and a
     * cold import of the whole chrome graph, and a test that asks both
     * questions pays for two. Roughly seventy of those in one file.
     *
     * That budget is spent on transforming the chrome, so it grows with the
     * chrome: the organisation switcher added three modules to the rail's
     * graph and took the first test in `installed-only.test.tsx` from about
     * four seconds to over five under the parallel load of the full run —
     * while passing on its own, which is the shape of a flake rather than of
     * a regression.
     *
     * Raised rather than worked around, because the alternative is a suite
     * that goes red for whoever next adds a file to the rail. A test that
     * genuinely hangs still fails here; it fails ten seconds later.
     */
    testTimeout: 15_000,
  },
  resolve: { alias: { "~": fileURLToPath(new URL("./src", import.meta.url)) } },
});
