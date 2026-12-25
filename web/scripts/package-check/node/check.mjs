// The packed excalidraw-crossbuild-web in plain Node.js, as a user would install it.
import { init, ExcalidrawDocument, ItemBitmapCache, bundledFonts } from "excalidraw-crossbuild-web";

await init();
const doc = ExcalidrawDocument.newEmpty(undefined);
const id = doc.createElement("rectangle", JSON.stringify({ x: 10, y: 20, width: 100, height: 50 }));
doc.setText(doc.createElement("text", JSON.stringify({ x: 0, y: 0, text: "hi" })), "hello");
const list = doc.displayList(false, undefined);
const svg = doc.exportSvg(undefined);
const saved = JSON.parse(doc.toJson(false));
const reopened = ExcalidrawDocument.open(new TextEncoder().encode(doc.toJson(false)).buffer);
console.log(
  JSON.stringify({
    rectangle: id,
    elements: saved.elements.map((e) => e.type),
    text: saved.elements.find((e) => e.type === "text")?.text,
    displayItems: list.items.length,
    svg: svg.slice(0, 4),
    reopened: reopened.elementIds().length,
    fonts: bundledFonts().length,
    bitmapCacheExported: typeof ItemBitmapCache,
  }),
);
