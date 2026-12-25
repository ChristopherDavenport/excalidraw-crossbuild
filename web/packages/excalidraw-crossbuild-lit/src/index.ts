/**
 * excalidraw-crossbuild-lit: `<excalidraw-view>` and `<excalidraw-editor>` Lit
 * web components over the excalidraw-crossbuild-web WebAssembly package.
 *
 *     import "excalidraw-crossbuild-lit";
 *     // <excalidraw-editor src="scene.excalidraw"></excalidraw-editor>
 *
 * Importing this module registers both tags (once per page).
 */
import { ExcalidrawView } from "./excalidraw-view.js";
import { ExcalidrawEditor } from "./excalidraw-editor.js";

export { ExcalidrawView, ensureLoaded, displayListBounds, FIT_PADDING, MIN_ZOOM, MAX_ZOOM } from "./excalidraw-view.js";
export type { SceneBounds, Theme } from "./excalidraw-view.js";
export { ExcalidrawEditor, TOOL_NAMES } from "./excalidraw-editor.js";
export type { ToolName } from "./excalidraw-editor.js";
export { TextEditorController, BOUND_TEXT_PADDING, fontFamilyCss } from "./text-editor.js";
export type { TextEditorHost } from "./text-editor.js";

declare global {
  interface HTMLElementTagNameMap {
    "excalidraw-view": ExcalidrawView;
    "excalidraw-editor": ExcalidrawEditor;
  }
}

if (typeof customElements !== "undefined") {
  if (!customElements.get("excalidraw-view")) {
    customElements.define("excalidraw-view", ExcalidrawView);
  }
  if (!customElements.get("excalidraw-editor")) {
    customElements.define("excalidraw-editor", ExcalidrawEditor);
  }
}
