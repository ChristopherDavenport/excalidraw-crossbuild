// Puts the module beside the bundle, where init() looks for it.
import fs from "node:fs";

fs.mkdirSync("dist", { recursive: true });
fs.copyFileSync("src/generated/excalidraw_crossbuild_ffi.wasm", "dist/excalidraw_crossbuild_ffi.wasm");
