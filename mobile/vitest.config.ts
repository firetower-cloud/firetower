import { defineConfig } from "vitest/config";
import path from "node:path";

/**
 * The logic, without a renderer.
 *
 * Everything under test here is a pure function over the contract — the
 * conversation fold, the scaffolding fold, the ship stages, the frame router.
 * They came from `desktop/` with their tests, which is most of the point of
 * having taken them rather than written them again: the same inputs have to
 * mean the same thing on all three clients.
 */
export default defineConfig({
  resolve: {
    alias: {
      "~": path.resolve(__dirname, "src"),
      // See the note in the stub: Flow-typed source, and nothing under test
      // touches it.
      "react-native": path.resolve(__dirname, "src/test/react-native.stub.ts"),
      // Which screen is in front, which `ui/end.ts` has to know and no pure
      // function can be asked. See the stub.
      "expo-router": path.resolve(__dirname, "src/test/router.stub.ts"),
      "react-native-mmkv": path.resolve(__dirname, "src/test/native.stub.ts"),
      "expo-haptics": path.resolve(__dirname, "src/test/native.stub.ts"),
      "expo-secure-store": path.resolve(__dirname, "src/test/native.stub.ts"),
      // The system browser. `api/google.ts` keeps every decision out of the
      // one function that touches it; this is what lets that file be
      // imported at all. See the stub.
      "expo-web-browser": path.resolve(__dirname, "src/test/native.stub.ts"),
      "react-native-safe-area-context": path.resolve(__dirname, "src/test/native.stub.ts"),
    },
  },
  test: { environment: "node", include: ["src/**/*.test.ts"] },
});
