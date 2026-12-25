// The Lit components on one document: an editor and a view that follows it.
import { init, ExcalidrawDocument } from "excalidraw-crossbuild-web";
import "excalidraw-crossbuild-lit";
import type { ExcalidrawEditor, ExcalidrawView } from "excalidraw-crossbuild-lit";

declare global {
  interface Window {
    editorReady?: boolean;
  }
}

const scenes = import.meta.glob<{ input: unknown }>("../../../../golden/cases/render-*.json", {
  eager: true,
  import: "default",
});

const editor = document.querySelector<ExcalidrawEditor>("#editor")!;
const view = document.querySelector<ExcalidrawView>("#view")!;
const TOOLS = ["selection", "lasso", "rectangle", "diamond", "ellipse", "arrow", "line", "freedraw", "frame", "text"] as const;

await init();

function open(doc: ReturnType<typeof ExcalidrawDocument.newEmpty>): void {
  editor.doc = doc;
  view.doc = doc;
}

const select = document.querySelector<HTMLSelectElement>("#scene")!;
select.append(new Option("empty scene", ""));
for (const path of Object.keys(scenes).sort()) {
  const name = path.split("/").pop()!.replace(/\.json$/, "");
  select.append(new Option(name, path));
}
select.value = Object.keys(scenes).find((p) => p.endsWith("render-basic.json")) ?? "";
select.onchange = () => {
  const s = scenes[select.value];
  open(
    s
      ? ExcalidrawDocument.open(new TextEncoder().encode(JSON.stringify(s.input)).buffer as ArrayBuffer, undefined)
      : ExcalidrawDocument.newEmpty(undefined),
  );
};
select.onchange(new Event("change"));

const tools = document.querySelector("#tools")!;
const buttons = TOOLS.map((t) => {
  const b = document.createElement("button");
  b.textContent = t;
  b.dataset.tool = t;
  b.onclick = () => {
    editor.tool = t;
    sync();
  };
  tools.append(b);
  return b;
});
function sync(): void {
  for (const b of buttons) b.setAttribute("aria-pressed", String(b.dataset.tool === editor.tool));
  lock.setAttribute("aria-pressed", String(editor.toolLocked));
}
const lock = document.querySelector<HTMLButtonElement>("#lock")!;
lock.onclick = () => {
  editor.toolLocked = !editor.toolLocked;
  sync();
};
document.querySelector<HTMLButtonElement>("#undo")!.onclick = () => {
  editor.doc?.undo();
  editor.refresh();
  view.refresh();
};
document.querySelector<HTMLButtonElement>("#redo")!.onclick = () => {
  editor.doc?.redo();
  editor.refresh();
  view.refresh();
};
const theme = document.querySelector<HTMLButtonElement>("#theme")!;
theme.onclick = () => {
  const dark = editor.theme !== "dark";
  editor.theme = view.theme = dark ? "dark" : "light";
  theme.textContent = dark ? "light" : "dark";
};
document.querySelector<HTMLButtonElement>("#save")!.onclick = () => {
  const a = document.createElement("a");
  a.href = URL.createObjectURL(new Blob([editor.toJson()], { type: "application/json" }));
  a.download = "drawing.excalidraw";
  a.click();
};

// the grid and object snapping (upstream's "Toggle grid" and "Snap to
// objects"), kept across scene changes by applying them to each document
const grid = document.querySelector<HTMLInputElement>("#grid")!;
const snap = document.querySelector<HTMLInputElement>("#snap")!;
function applyModes(): void {
  editor.doc?.setGridModeEnabled(grid.checked);
  editor.doc?.setObjectsSnapModeEnabled(snap.checked);
  editor.refresh();
  view.refresh();
}
grid.onchange = applyModes;
snap.onchange = applyModes;
select.addEventListener("change", applyModes);

// the tool returns to selection after a drawing unless locked
editor.addEventListener("change", () => {
  view.refresh();
  sync();
});
editor.addEventListener("pointerup", () => queueMicrotask(sync));
sync();
editor.addEventListener("ready", () => (window.editorReady = true), { once: true });
