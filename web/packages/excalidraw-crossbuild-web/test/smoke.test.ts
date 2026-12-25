// The built package (dist/) in Node.js: load the module, open a scene, edit,
// render and save through the same API the Kotlin and Swift apps use.
import { readFileSync } from "node:fs";
import { describe, expect, it, beforeAll } from "vitest";
import { init, ExcalidrawDocument, DrawPrimitive_Tags } from "../dist/index.js";

const repo = new URL("../../../../", import.meta.url);

function scene(name: string): ArrayBuffer {
  const input = JSON.parse(readFileSync(new URL(`golden/cases/${name}.json`, repo), "utf8")).input;
  return new TextEncoder().encode(JSON.stringify(input)).buffer as ArrayBuffer;
}

describe("excalidraw-crossbuild-web in Node.js", () => {
  beforeAll(() => init());

  it("opens a scene and builds its display list", () => {
    const doc = ExcalidrawDocument.open(scene("render-basic"));
    const list = doc.displayList(false, undefined);
    expect(list.items.length).toBeGreaterThan(0);
    expect(list.items[0].primitives[0].tag).toBe(DrawPrimitive_Tags.Path);
    expect(doc.exportSvg(undefined)).toMatch(/^<svg/);
  });

  it("creates, edits, undoes and saves", () => {
    const doc = ExcalidrawDocument.newEmpty(undefined);
    const id = doc.createElement("rectangle", JSON.stringify({ x: 10, y: 20, width: 100, height: 50 }));
    const saved = JSON.parse(doc.toJson(false));
    expect(saved.elements).toHaveLength(1);
    expect(saved.elements[0].id).toBe(id);
    // the clock and ids come from the browser APIs on wasm
    expect(saved.elements[0].updated).toBeGreaterThan(1_700_000_000_000);
    expect(id).toMatch(/^[A-Za-z0-9_-]{21}$/);
    expect(doc.canUndo()).toBe(true);
    doc.undo();
    expect(JSON.parse(doc.toJson(false)).elements).toHaveLength(0);
  });
});
