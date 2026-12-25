import { defineConfig } from "vite";
import { fileURLToPath } from "node:url";

export default defineConfig({
  // relative: GitHub Pages serves it under /excalidraw-crossbuild/
  base: "./",
  server: { fs: { allow: [fileURLToPath(new URL("../..", import.meta.url))] } },
  // pre-bundling would move the package away from its .wasm, which init()
  // finds next to itself (new URL(..., import.meta.url))
  optimizeDeps: { exclude: ["excalidraw-crossbuild-web"] },
  build: { target: "es2022" },
});
