/**
 * excalidraw-crossbuild-web for JavaScript: the Rust core (crates/excalidraw-crossbuild-ffi)
 * as WebAssembly, with the same API as the Kotlin and Swift bindings,
 * generated from the same UniFFI annotations by ubrn's wasm2 flavor.
 *
 *     import { init, ExcalidrawDocument } from "excalidraw-crossbuild-web";
 *     await init();
 *     const doc = ExcalidrawDocument.open(bytes.buffer);
 *     const list = doc.displayList(false);
 *
 * Call `init` once, and await it, before anything else.
 */
import "./ubrn-fixes";
import { uniffiInitAsync } from "./generated/index";

export * from "./generated/excalidraw_crossbuild_ffi";
export * from "./canvas-renderer";
export * from "./display-list-mirror";

/** Where to load the module from: a URL, bytes or a compiled module. */
export type WasmSource = Parameters<typeof uniffiInitAsync>[0];

/**
 * Loads the WebAssembly module. With no `source`, `excalidraw_crossbuild_ffi.wasm`
 * next to this file: Node.js, Vite and webpack 5 all resolve that URL.
 * Idempotent.
 */
export function init(source?: WasmSource): Promise<void> {
  return uniffiInitAsync(source ?? new URL("./excalidraw_crossbuild_ffi.wasm", import.meta.url));
}
