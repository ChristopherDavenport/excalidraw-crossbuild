// The public example: `<excalidraw-editor>` with a toolbar, a style panel,
// example drawings, and opening and saving files.
import {
  ExcalidrawDocument,
  init,
  loadSceneImages,
  renderCanvasExport,
  type ExcalidrawDocumentLike,
} from "excalidraw-crossbuild-web";
import "excalidraw-crossbuild-lit";
import type { ExcalidrawEditor } from "excalidraw-crossbuild-lit";
import { EXAMPLES } from "./examples";

const $ = <T extends HTMLElement>(id: string): T => document.getElementById(id) as T;
const editor = $<ExcalidrawEditor>("editor");

// ---- messages ----

let messageTimer: ReturnType<typeof setTimeout> | undefined;
function fail(what: string, e: unknown): void {
  console.error(what, e);
  $("message").textContent = what;
  $("message").hidden = false;
  clearTimeout(messageTimer);
  messageTimer = setTimeout(() => ($("message").hidden = true), 6000);
}
editor.addEventListener("error", (e: Event) => fail("Something went wrong in the editor.", (e as CustomEvent).detail));

// ---- the document ----

/** The style of new elements; kept when another drawing opens. */
let style: Record<string, unknown> = {};

function show(doc: ExcalidrawDocumentLike): void {
  doc.setCurrentItem(JSON.stringify(style));
  doc.setGridModeEnabled($<HTMLInputElement>("grid").checked);
  doc.setObjectsSnapModeEnabled($<HTMLInputElement>("snap").checked);
  editor.fit = true;
  editor.doc = doc;
  // the editor fits the drawing in its own update
  syncSoon();
}

/** Runs an edit made from the page, then redraws. */
function edit(run: (doc: ExcalidrawDocumentLike) => void): void {
  editor.textEditor.commit();
  const doc = editor.doc;
  if (!doc) return;
  try {
    run(doc);
  } catch (e) {
    fail("That didn't work on this selection.", e);
  }
  editor.refresh();
  sync();
}

// ---- tools ----

const TOOLS = [
  ["selection", "Select", "v", '<path d="M6 4l12 8-5.5 1.5L10 19z"/>'],
  ["lasso", "Lasso", "", '<path d="M12 5c5 0 8 2 8 5s-3 5-8 5-8-2-8-5 3-5 8-5zM8 14.500c-2 2 0 3 0 5" stroke-dasharray="3 3"/>'],
  ["rectangle", "Rectangle", "r", '<rect x="4" y="6" width="16" height="12" rx="2"/>'],
  ["diamond", "Diamond", "d", '<path d="M12 3l9 9-9 9-9-9z"/>'],
  ["ellipse", "Ellipse", "o", '<ellipse cx="12" cy="12" rx="9" ry="7"/>'],
  ["arrow", "Arrow", "a", '<path d="M4 12h16M14 6l6 6-6 6"/>'],
  ["line", "Line", "l", '<path d="M5 19L19 5"/>'],
  ["freedraw", "Draw", "p", '<path d="M4 20l1-5L16 4l4 4L9 19z"/>'],
  ["text", "Text", "t", '<path d="M5 6h14M12 6v13"/>'],
  ["sticky", "Sticky note", "", '<path d="M5 5h14v9l-5 5H5zM19 14h-5v5"/>'],
  ["frame", "Frame", "f", '<path d="M7 3v18M17 3v18M3 7h18M3 17h18"/>'],
] as const;

const toolButtons = TOOLS.map(([tool, label, key, icon]) => {
  const b = document.createElement("button");
  b.innerHTML = `<svg viewBox="0 0 24 24" aria-hidden="true">${icon}</svg>`;
  b.ariaLabel = label;
  b.title = key ? `${label} (${key.toUpperCase()})` : label;
  b.onclick = () => (editor.tool = tool);
  $("tools").append(b);
  return { tool, b };
});

$("lock").onclick = () => {
  editor.toolLocked = !editor.toolLocked;
  $("lock").ariaPressed = String(editor.toolLocked);
};
$("undo").onclick = () => edit((doc) => doc.undo());
$("redo").onclick = () => edit((doc) => doc.redo());
$("delete").onclick = () => edit((doc) => doc.deleteElements(undefined));
$("fit").onclick = () => {
  editor.zoomToFit();
  sync();
};

document.addEventListener("keydown", (e) => {
  if (e.ctrlKey || e.metaKey || e.altKey || typing(e)) return;
  const tool = TOOLS.find(([, , key]) => key === e.key.toLowerCase());
  if (!tool || !e.key) return;
  editor.tool = tool[0];
  e.preventDefault();
});

/** Whether the event goes to a field (the canvas's own text box included). */
function typing(e: Event): boolean {
  const target = e.composedPath()[0];
  return target instanceof HTMLElement && target.matches("input, select, textarea, dialog *");
}

// ---- styles: for the selection, and for what is drawn next ----

type Choice = { value: string | number; label: string; color?: string };
const colors = (...list: [string, string][]): Choice[] => list.map(([value, label]) => ({ value, label, color: value }));
const words = (...list: [string | number, string][]): Choice[] => list.map(([value, label]) => ({ value, label }));

const STYLES: { legend: string; item: string; action: string; choices: Choice[] }[] = [
  {
    legend: "Stroke", item: "currentItemStrokeColor", action: "changeStrokeColor",
    choices: colors(["#1e1e1e", "Black"], ["#e03131", "Red"], ["#2f9e44", "Green"], ["#1971c2", "Blue"], ["#f08c00", "Orange"]),
  },
  {
    legend: "Background", item: "currentItemBackgroundColor", action: "changeBackgroundColor",
    choices: colors(["transparent", "None"], ["#ffc9c9", "Pink"], ["#b2f2bb", "Light green"], ["#a5d8ff", "Light blue"], ["#ffec99", "Yellow"]),
  },
  {
    legend: "Fill", item: "currentItemFillStyle", action: "changeFillStyle",
    choices: words(["hachure", "Lines"], ["cross-hatch", "Cross"], ["solid", "Solid"]),
  },
  {
    legend: "Stroke width", item: "currentItemStrokeWidthKey", action: "changeStrokeWidth",
    choices: words(["thin", "Thin"], ["medium", "Medium"], ["bold", "Bold"]),
  },
  {
    legend: "Stroke style", item: "currentItemStrokeStyle", action: "changeStrokeStyle",
    choices: words(["solid", "Solid"], ["dashed", "Dashed"], ["dotted", "Dotted"]),
  },
  {
    legend: "Sloppiness", item: "currentItemRoughness", action: "changeSloppiness",
    choices: words([0, "Neat"], [1, "Sketchy"], [2, "Wild"]),
  },
];

const styleButtons = STYLES.flatMap(({ legend, item, action, choices }) => {
  const set = document.createElement("fieldset");
  set.innerHTML = `<legend>${legend}</legend>`;
  $("style-groups").append(set);
  return choices.map(({ value, label, color }) => {
    const b = document.createElement("button");
    if (color === undefined) b.textContent = label;
    else {
      b.className = "swatch";
      b.ariaLabel = b.title = label;
      if (color === "transparent") b.textContent = "∅";
      else b.style.background = color;
    }
    b.onclick = () =>
      edit((doc) => {
        style = { ...style, [item]: value };
        doc.setCurrentItem(JSON.stringify(style));
        if (doc.selection().elementIds.length > 0) {
          doc.setProperty(undefined, action, JSON.stringify(color === undefined ? value : { color: value }));
        }
      });
    set.append(b);
    return { item, value, b };
  });
});
$<HTMLDetailsElement>("style").open = matchMedia("(min-width: 900px)").matches;

// ---- the page follows the editor ----

function sync(): void {
  for (const { tool, b } of toolButtons) b.ariaPressed = String(tool === editor.tool);
  const doc = editor.doc;
  if (!doc) return;
  const current = JSON.parse(doc.currentItem()) as Record<string, unknown>;
  for (const { item, value, b } of styleButtons) b.ariaPressed = String(current[item] === value);
  $<HTMLButtonElement>("undo").disabled = !doc.canUndo();
  $<HTMLButtonElement>("redo").disabled = !doc.canRedo();
  $<HTMLButtonElement>("delete").disabled = doc.selection().elementIds.length === 0;
  const count = (JSON.parse(doc.elementsJson(false)) as unknown[]).length;
  $("info").textContent = `${count.toLocaleString("en")} elements, ${Math.round(editor.zoom * 100)} %`;
}

let queued = false;
function syncSoon(): void {
  if (queued) return;
  queued = true;
  requestAnimationFrame(() => {
    queued = false;
    sync();
  });
}
for (const event of ["change", "pointerup", "keyup", "wheel"]) editor.addEventListener(event, syncSoon, { passive: true });
// `tool` is reflected: a drawing tool goes back to "selection" when done
new MutationObserver(syncSoon).observe(editor, { attributeFilter: ["tool"] });
new ResizeObserver(syncSoon).observe(editor);

$("grid").onchange = () => edit((doc) => doc.setGridModeEnabled($<HTMLInputElement>("grid").checked));
$("snap").onchange = () => edit((doc) => doc.setObjectsSnapModeEnabled($<HTMLInputElement>("snap").checked));
$("dark").onchange = () => {
  editor.theme = $<HTMLInputElement>("dark").checked ? "dark" : "light";
  document.documentElement.dataset.theme = editor.theme;
};

// ---- opening ----

/** Opens a drawing, or inserts an image at a scene point (default: the middle). */
async function openFile(file: File, at?: { x: number; y: number }): Promise<void> {
  const bytes = await file.arrayBuffer();
  let notADrawing: unknown;
  try {
    show(ExcalidrawDocument.open(bytes));
    return;
  } catch (e) {
    notADrawing = e;
  }
  const doc = editor.doc;
  if (!doc || !file.type.startsWith("image/")) {
    fail(`${file.name || "That"} isn't a drawing or an image this page can open.`, notADrawing);
    return;
  }
  const p = at ?? middle();
  edit(() => doc.insertImages([{ mimeType: file.type, bytes, id: undefined }], p.x, p.y));
  await editor.loadImages();
}

function middle(): { x: number; y: number } {
  return editor.viewToScene(editor.clientWidth / 2, editor.clientHeight / 2);
}

const fileInput = $<HTMLInputElement>("file");
$("open").onclick = () => fileInput.click();
fileInput.onchange = () => {
  const file = fileInput.files?.[0];
  fileInput.value = "";
  if (file) void openFile(file);
};
document.addEventListener("dragover", (e) => e.preventDefault());
document.addEventListener("drop", (e) => {
  e.preventDefault();
  const file = e.dataTransfer?.files[0];
  const rect = editor.getBoundingClientRect();
  if (file) void openFile(file, editor.viewToScene(e.clientX - rect.left, e.clientY - rect.top));
});

// ---- the clipboard, in excalidraw.com's format ----

function copy(e: ClipboardEvent, cut: boolean): void {
  const doc = editor.doc;
  if (!doc || typing(e) || doc.selection().elementIds.length === 0) return;
  e.clipboardData?.setData("text/plain", doc.copy(undefined));
  e.preventDefault();
  if (cut) edit(() => doc.deleteElements(undefined));
}
document.addEventListener("copy", (e) => copy(e, false));
document.addEventListener("cut", (e) => copy(e, true));
document.addEventListener("paste", (e) => {
  if (typing(e) || !e.clipboardData) return;
  e.preventDefault();
  const file = e.clipboardData.files[0];
  if (file) return void openFile(file);
  const text = e.clipboardData.getData("text/plain");
  if (!text.trim()) return;
  const { x, y } = middle();
  edit((doc) => {
    if (text.includes('"excalidraw/clipboard"')) doc.paste(text, x, y);
    else doc.insertSkeleton(JSON.stringify([{ type: "text", x: 0, y: 0, text }]), x, y);
  });
  void editor.loadImages();
});

// ---- saving ----

function download(data: BlobPart, type: string, name: string): void {
  const a = document.createElement("a");
  a.href = URL.createObjectURL(new Blob([data], { type }));
  a.download = name;
  a.click();
  setTimeout(() => URL.revokeObjectURL(a.href), 10_000);
}

async function png(doc: ExcalidrawDocumentLike): Promise<ArrayBuffer> {
  const layout = doc.exportCanvas(JSON.stringify({ scale: 2, theme: editor.theme }));
  const images = await loadSceneImages(doc);
  const canvas = renderCanvasExport(layout, (id) => images.get(id), document.createElement("canvas")) as HTMLCanvasElement;
  const blob = await new Promise<Blob | null>((done) => canvas.toBlob(done, "image/png"));
  if (!blob) throw new Error("the browser couldn't encode the PNG");
  return doc.embedSceneInPng(await blob.arrayBuffer());
}

const save = $<HTMLSelectElement>("save");
save.onchange = async () => {
  const format = save.value;
  save.value = "";
  editor.textEditor.commit();
  const doc = editor.doc;
  if (!doc) return;
  try {
    if (format === "json") download(doc.toJson(false), "application/json", "drawing.excalidraw");
    if (format === "png") download(await png(doc), "image/png", "drawing.excalidraw.png");
    if (format === "svg") {
      const svg = doc.exportSvg(JSON.stringify({ embedScene: true, theme: editor.theme }));
      download(svg, "image/svg+xml", "drawing.excalidraw.svg");
    }
    if (format === "obsidian") download(doc.toObsidianMarkdown(undefined), "text/markdown", "drawing.excalidraw.md");
  } catch (e) {
    fail("The drawing couldn't be saved.", e);
  }
};

// ---- start ----

$("about-open").onclick = () => $<HTMLDialogElement>("about").showModal();
const example = $<HTMLSelectElement>("example");
for (const name of Object.keys(EXAMPLES)) example.append(new Option(name));
example.onchange = () => show(EXAMPLES[example.value]());

editor.addEventListener("ready", () => {
  $("loading").hidden = true;
  sync();
}, { once: true });
try {
  await init();
  show(EXAMPLES[example.value]());
} catch (e) {
  console.error(e);
  $("loading").textContent = "The editor couldn't be loaded. It needs a browser with WebAssembly.";
}
