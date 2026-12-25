import { defineConfig } from "vite";
import { fileURLToPath } from "node:url";

const repo = fileURLToPath(new URL("../../..", import.meta.url));

export default defineConfig({
  // the conformance page reads golden/ from the repository
  server: { fs: { allow: [repo] } },
  // pre-bundling would move the package away from its .wasm, which init()
  // finds next to itself (new URL(..., import.meta.url))
  optimizeDeps: { exclude: ["excalidraw-crossbuild-web"] },
  build: {
    target: "es2022",
    rollupOptions: {
      input: {
        index: "index.html",
        conformance: "conformance.html",
        editor: "editor.html",
        scenarios: "scenarios.html",
        perf: "perf.html",
      },
    },
  },
});
