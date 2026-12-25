// DisplayListMirror over a DisplayListSession (built package, Node.js): after
// every edit, undo, redo, drag and viewport change, the mirrored list equals
// doc.displayList(dark, viewport), unchanged items keep their objects, and
// drawing them again builds no Path2D.
//
// Not in api-scenarios.ts: the mirror is TypeScript only (Kotlin and Swift
// have their own consumers of the session), and the session itself is
// covered by crates/excalidraw-crossbuild-ffi's tests.
import { afterAll, beforeAll, describe, expect, it } from "vitest";
import {
  init,
  drawDisplayList,
  DisplayListMirror,
  DisplayListSession,
  DrawPrimitive_Tags,
  ExcalidrawDocument,
  PointerKind,
  ZOrder,
} from "../dist/index.js";
import type {
  Bounds,
  DisplayItem,
  DisplayList,
  DisplayListSessionLike,
  ExcalidrawDocumentLike,
  PointerModifiers,
} from "../dist/index.js";

const NO_MODIFIERS: PointerModifiers = { shift: false, ctrlOrCmd: false, alt: false };

function rect(id: string, x: number, y = 0): Record<string, unknown> {
  return { id, type: "rectangle", x, y, width: 50, height: 40, backgroundColor: "#a5d8ff", fillStyle: "hachure" };
}

function open(): ExcalidrawDocumentLike {
  const elements = [
    rect("a", 0),
    rect("b", 100),
    { id: "t", type: "text", x: 200, y: 0, width: 100, height: 25, text: "hello", originalText: "hello", fontSize: 20 },
    {
      id: "arrow", type: "arrow", x: 0, y: 100, width: 120, height: 40,
      points: [[0, 0], [60, 20], [120, 40]], endArrowhead: "arrow",
    },
    { id: "frame", type: "frame", x: 400, y: 0, width: 200, height: 200, name: "F" },
    { ...rect("inFrame", 450, 50), frameId: "frame" },
    // its placeholder label's element id is new on every build
    { id: "emb", type: "embeddable", x: 0, y: 300, width: 200, height: 100, link: "https://example.com" },
  ];
  const scene = { type: "excalidraw", version: 2, elements, appState: { viewBackgroundColor: "#ffffff" } };
  return ExcalidrawDocument.open(new TextEncoder().encode(JSON.stringify(scene)).buffer as ArrayBuffer, undefined);
}

/** `list` with the element ids of placeholder labels blanked (by key). */
function withoutLabelIds(list: DisplayList, order: readonly string[]): DisplayList {
  return {
    backgroundColor: list.backgroundColor,
    items: list.items.map((item, i) => (order[i].endsWith("#label") ? { ...item, elementId: "" } : item)),
  };
}

describe("DisplayListMirror", () => {
  beforeAll(() => init());

  const sessions: DisplayListSessionLike[] = [];
  afterAll(() => {
    for (const s of sessions) if (DisplayListSession.instanceOf(s)) s.uniffiDestroy();
  });

  /** A session on `doc`, a mirror, and `step`: update, apply, compare. */
  function mirrorOf(doc: ExcalidrawDocumentLike, dark = false) {
    const session = doc.displayListSession(dark);
    sessions.push(session);
    const mirror = new DisplayListMirror();
    const step = (viewport: Bounds | undefined = undefined): DisplayList => {
      const before = new Map(mirror.order.map((k, i) => [k, mirror.list.items[i]]));
      const list = mirror.apply(session.update(viewport));
      expect(list).toBe(mirror.list);
      const want = doc.displayList(dark, viewport);
      expect(mirror.order.length).toBe(want.items.length);
      expect(withoutLabelIds(list, mirror.order)).toEqual(withoutLabelIds(want, mirror.order));
      // what was not sent is the object held before
      mirror.order.forEach((k, i) => {
        if (!mirror.changedKeys.has(k)) expect(list.items[i]).toBe(before.get(k));
      });
      for (const k of mirror.removedKeys) expect(mirror.order).not.toContain(k);
      return list;
    };
    return { session, mirror, step };
  }

  /** The changed keys, without the placeholder labels (always re-sent). */
  const changed = (m: DisplayListMirror): string[] =>
    [...m.changedKeys].filter((k) => !k.endsWith("#label")).sort();

  it("follows edits, undo, redo, drags, z-order and viewports", () => {
    const doc = open();
    const { mirror, step } = mirrorOf(doc);

    step();
    expect(mirror.wasReset).toBe(true);
    expect([...mirror.order].sort()).toEqual([
      "a", "arrow", "b", "emb", "emb#label", "frame", "frame#name", "inFrame", "t",
    ]);
    expect(mirror.changedKeys.size).toBe(mirror.order.length);

    step();
    expect(mirror.wasReset).toBe(false);
    expect(changed(mirror)).toEqual([]);

    doc.moveElements(["b"], 10, 5);
    step();
    expect(changed(mirror)).toEqual(["b"]);

    doc.updateElement("a", JSON.stringify({ strokeColor: "#e03131" }), undefined);
    step();
    expect(changed(mirror)).toEqual(["a"]);

    const c = doc.createElement("ellipse", JSON.stringify({ x: 0, y: 200, width: 80, height: 60 }));
    step();
    expect(changed(mirror)).toEqual([c]);

    doc.deleteElements(["a", "t"]);
    step();
    expect(changed(mirror)).toEqual([]);
    expect([...mirror.removedKeys].sort()).toEqual(["a", "t"]);

    expect(doc.undo()).toBe(true);
    step();
    expect(changed(mirror)).toEqual(["a", "t"]);
    expect(doc.redo()).toBe(true);
    step();
    expect([...mirror.removedKeys].sort()).toEqual(["a", "t"]);
    expect(doc.undo()).toBe(true);
    step();

    // z-order: the order changes, the items do not
    doc.reorder(["b"], ZOrder.BringToFront);
    step();
    expect(changed(mirror)).toEqual([]);
    // (frame names come after every element, as upstream's DOM labels)
    expect(mirror.order.filter((k) => !k.startsWith("emb") && !k.endsWith("#name")).at(-1)).toBe("b");
    expect(mirror.order.at(-1)).toBe("frame#name");

    // moving the frame's child moves it inside its clip
    doc.moveElements(["inFrame"], 5, 0);
    step();
    expect(changed(mirror)).toEqual(["inFrame"]);

    // a selection-tool drag of b, a step at a time
    const b = JSON.parse(doc.elementJson("b")!);
    let px = b.x + b.width / 2;
    const py = b.y + b.height / 2;
    doc.select(["b"], false);
    step();
    expect(changed(mirror)).toEqual([]);
    doc.pointerDown(px, py, PointerKind.Mouse, NO_MODIFIERS, 0.5);
    for (let s = 0; s < 5; s++) {
      px += 3;
      doc.pointerMove(px, py, NO_MODIFIERS, 0.5);
      step();
      expect(changed(mirror)).toEqual(["b"]);
    }
    doc.pointerUp(px, py, NO_MODIFIERS);
    step();
    expect(JSON.parse(doc.elementJson("b")!).x).toBe(b.x + 15);

    // the viewport: items leave and come back
    const left: Bounds = { x1: -10, y1: -10, x2: 60, y2: 60 };
    step(left);
    expect(mirror.order).toEqual(["a"]);
    expect(mirror.removedKeys.has("b")).toBe(true);
    expect(changed(mirror)).toEqual([]);
    doc.moveElements(["b"], 5, 0); // off screen: not sent
    step(left);
    expect(changed(mirror)).toEqual([]);
    step({ x1: 90, y1: -10, x2: 700, y2: 250 });
    expect(changed(mirror)).toContain("b");
    expect(mirror.order).not.toContain("a");
    step();
    expect(changed(mirror)).toContain("a");

    doc.setViewBackgroundColor("#fff3bf");
    step();
    expect(mirror.list.backgroundColor).toBe("#fff3bf");
  });

  it("starts over after a reset, and keeps themes and sessions apart", () => {
    const doc = open();
    const { session, mirror, step } = mirrorOf(doc);
    step();
    doc.moveElements(["a"], 1, 1);
    session.reset();
    mirror.clear();
    expect(mirror.list.items).toEqual([]);
    step();
    expect(mirror.wasReset).toBe(true);
    expect(mirror.changedKeys.size).toBe(mirror.order.length);

    // a reset delta into a mirror that still holds items replaces them all
    session.reset();
    const held = mirror.list.items;
    step();
    expect(mirror.wasReset).toBe(true);
    mirror.list.items.forEach((item, i) => expect(item).not.toBe(held[i]));

    // the dark theme, in its own session
    const dark = mirrorOf(doc, true);
    dark.step();
    expect(dark.mirror.list.backgroundColor).not.toBe(mirror.list.backgroundColor);
    doc.moveElements(["b"], 1, 1);
    dark.step();
    expect(changed(dark.mirror)).toEqual(["b"]);
    step();
    expect(changed(mirror)).toEqual(["b"]);
  });

  it("rejects a delta that does not belong to it, unchanged", () => {
    const doc = open();
    const { session, mirror, step } = mirrorOf(doc);
    step();
    const other = new DisplayListMirror();
    expect(() => other.apply(session.update(undefined))).toThrow(/clear\(\) the mirror and reset\(\) the session/);
    expect(other.list.items).toEqual([]);
    expect(other.order).toEqual([]);
  });

  it("draws unchanged items without building paths", () => {
    // Node has no canvas: count Path2D constructions, and take every context
    // call as a no-op
    let built = 0;
    class FakePath2D {
      constructor() {
        built++;
      }
      moveTo(): void {}
      lineTo(): void {}
      bezierCurveTo(): void {}
      quadraticCurveTo(): void {}
      closePath(): void {}
    }
    const g = globalThis as { Path2D?: unknown };
    const saved = g.Path2D;
    g.Path2D = FakePath2D;
    try {
      const ctx = new Proxy(
        {
          canvas: { width: 100, height: 100 },
          // for the frame name's label
          getTransform: () => ({ a: 1, b: 0, c: 0, d: 1, e: 0, f: 0 }),
          measureText: (text: string) => ({ width: text.length * 10 }),
        } as Record<string | symbol, unknown>,
        {
          get: (t, k) => (k in t ? t[k] : () => undefined),
          set: () => true,
        },
      ) as unknown as CanvasRenderingContext2D;
      const paths = (items: DisplayItem[]): number =>
        items.reduce(
          (n, item) =>
            n +
            item.primitives.reduce(
              (m, p) => m + (p.tag === DrawPrimitive_Tags.Path ? (p.inner.clip ? 2 : 1) : 0),
              0,
            ),
          0,
        );

      const doc = open();
      const { mirror, step } = mirrorOf(doc);
      const all = step();
      expect(paths(all.items)).toBeGreaterThan(0);
      drawDisplayList(ctx, all);
      expect(built).toBe(paths(all.items));

      built = 0;
      drawDisplayList(ctx, step());
      // only the placeholder label, whose element id is new each build, is re-sent
      const labels = mirror.list.items.filter((_, i) => mirror.changedKeys.has(mirror.order[i]));
      expect(built).toBe(paths(labels));

      doc.moveElements(["b"], 3, 0);
      built = 0;
      const moved = step();
      drawDisplayList(ctx, moved);
      const sent = moved.items.filter((_, i) => mirror.changedKeys.has(mirror.order[i]));
      expect(sent.map((i) => i.elementId)).toContain("b");
      expect(built).toBe(paths(sent));

      // a list from displayList has new item objects: everything is built
      built = 0;
      const fresh = doc.displayList(false, undefined);
      drawDisplayList(ctx, fresh);
      expect(built).toBe(paths(fresh.items));
    } finally {
      g.Path2D = saved;
    }
  });
});
