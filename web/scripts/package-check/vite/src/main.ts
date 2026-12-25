// A fresh app using the packed packages as a user would.
import { ExcalidrawDocument, init } from "excalidraw-crossbuild-web";
import "excalidraw-crossbuild-lit";
import type { ExcalidrawEditor } from "excalidraw-crossbuild-lit";

declare global {
  interface Window {
    checkResult?: { ready: boolean; elements: number; error?: string };
  }
}

const editor = document.querySelector("#editor") as ExcalidrawEditor;
editor.addEventListener("error", (e) => {
  window.checkResult = { ready: false, elements: 0, error: String((e as unknown as CustomEvent).detail) };
});
editor.addEventListener("ready", () => {
  const elements = JSON.parse(editor.toJson()).elements.length;
  window.checkResult = { ready: true, elements };
});
await init();
const doc = ExcalidrawDocument.newEmpty(undefined);
doc.createElement("ellipse", JSON.stringify({ x: 100, y: 100, width: 200, height: 120 }), undefined);
editor.doc = doc;
