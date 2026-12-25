// Every scenario of android/shared-tests ApiScenarios.kt (itself every scenario
// of crates/excalidraw-crossbuild-ffi/tests/api.rs), driven through the WebAssembly
// package. Environment-neutral: no node: imports, no vitest, so a browser page
// can run the same list. Each entry is one Kotlin @Test with the same name.
//
// Kotlin-to-TypeScript notes: exceptions are ExcalidrawError values (checked
// with ExcalidrawError.instanceOf and their `tag`); sealed classes are tagged
// objects (`tag` and `inner`); Long/ULong are bigint or number as the
// generated types say; Kotlin's JsonNull is `null`, a missing key `undefined`.

import {
  ArrowBindMode,
  ArrowEnd,
  DrawPrimitive_Tags,
  ExcalidrawDocument,
  ExcalidrawError,
  ExcalidrawError_Tags,
  PathCommand,
  PathCommand_Tags,
  PointerAction_Tags,
  PointerKind,
  TextAnchor,
  Tool,
  UndoCapture,
  ZOrder,
  bundledFonts,
  fontLicenses,
  pathToSvg,
} from "../dist/index.js";
import type {
  BinaryFileData,
  DisplayList,
  ExcalidrawDocumentLike,
  HistoryListener,
  PointerModifiers,
  TextMeasurer,
  TransformModifiers,
} from "../dist/index.js";

/** The io a runner provides: test data under crates/excalidraw-crossbuild-core/tests/data. */
export interface ScenarioIo {
  /** A file, e.g. "embed/smiley.png". */
  data(path: string): Promise<ArrayBuffer> | ArrayBuffer;
  /** Names of the files in a directory. */
  dataDir(path: string): Promise<string[]> | string[];
}

/** One scenario. `skip`, when set, is the reason it does not run (see the comment on it). */
export interface ApiScenario {
  name: string;
  run(): void | Promise<void>;
  skip?: string;
}

// ---- tiny assertions: throw Error, so they work anywhere -------------------

function show(v: unknown): string {
  try {
    return JSON.stringify(v, (_, x) => (typeof x === "bigint" ? `${x}n` : x)) ?? String(v);
  } catch {
    return String(v);
  }
}

function sameValue(a: unknown, b: unknown): boolean {
  if (typeof a === "number" && typeof b === "number") return a === b || (Number.isNaN(a) && Number.isNaN(b));
  return Object.is(a, b);
}

function deepEq(a: unknown, b: unknown): boolean {
  if (sameValue(a, b)) return true;
  if (typeof a !== "object" || typeof b !== "object" || a === null || b === null) return false;
  if (Array.isArray(a) !== Array.isArray(b)) return false;
  if (Array.isArray(a) && Array.isArray(b)) {
    return a.length === b.length && a.every((x, i) => deepEq(x, b[i]));
  }
  const ka = Object.keys(a).filter((k) => (a as Record<string, unknown>)[k] !== undefined).sort();
  const kb = Object.keys(b).filter((k) => (b as Record<string, unknown>)[k] !== undefined).sort();
  return (
    ka.length === kb.length &&
    ka.every((k, i) => k === kb[i] && deepEq((a as Record<string, unknown>)[k], (b as Record<string, unknown>)[k]))
  );
}

// Annotated so that a call to it narrows like a throw (see `throws` below).
const fail: (msg: string, detail: string) => never = (msg, detail) => {
  throw new Error(msg ? `${msg}: ${detail}` : detail);
};

export const assert = {
  /** Strict equality (`Object.is`, NaN equals NaN). */
  equal<T>(actual: T, expected: T, msg = ""): void {
    if (!sameValue(actual, expected)) fail(msg, `expected ${show(expected)}, got ${show(actual)}`);
  },
  notEqual<T>(actual: T, expected: T, msg = ""): void {
    if (sameValue(actual, expected)) fail(msg, `expected a value other than ${show(expected)}`);
  },
  /** Structural equality of JSON-like values. */
  deepEqual(actual: unknown, expected: unknown, msg = ""): void {
    if (!deepEq(actual, expected)) fail(msg, `expected ${show(expected)}, got ${show(actual)}`);
  },
  notDeepEqual(actual: unknown, expected: unknown, msg = ""): void {
    if (deepEq(actual, expected)) fail(msg, `expected a value other than ${show(expected)}`);
  },
  true(cond: unknown, msg = ""): void {
    if (cond !== true) fail(msg, `expected true, got ${show(cond)}`);
  },
  false(cond: unknown, msg = ""): void {
    if (cond !== false) fail(msg, `expected false, got ${show(cond)}`);
  },
  /** Calls fn, which must throw; `check`, if given, must accept the thrown value. */
  throws(fn: () => unknown, check?: (e: unknown) => boolean, msg = ""): void {
    let thrown: { value: unknown } | undefined;
    try {
      fn();
    } catch (value) {
      thrown = { value };
    }
    if (!thrown) fail(msg, "expected a throw");
    if (check && !check(thrown.value)) fail(msg, `unexpected error ${String(thrown.value)}`);
  },
};

// ---- helpers ---------------------------------------------------------------

const enc = new TextEncoder();
const dec = new TextDecoder("utf-8", { ignoreBOM: true });

/** A fresh ArrayBuffer holding exactly the bytes of `s` (UTF-8) or `u`. */
function toBuffer(s: string | Uint8Array): ArrayBuffer {
  const u = typeof s === "string" ? enc.encode(s) : s;
  return u.slice().buffer as ArrayBuffer;
}

function toText(buf: ArrayBuffer): string {
  return dec.decode(buf);
}

function bytesEqual(a: ArrayBuffer, b: ArrayBuffer | undefined): boolean {
  if (b === undefined || a.byteLength !== b.byteLength) return false;
  const x = new Uint8Array(a);
  const y = new Uint8Array(b);
  return x.every((v, i) => v === y[i]);
}

/** Upstream test-mode metrics: 10px per UTF-16 code unit. */
class Mono implements TextMeasurer {
  calls = 0;
  lineWidth = (text: string, _font: string): number => {
    this.calls++;
    return text.length * 10;
  };
}

const none: PointerModifiers = { shift: false, ctrlOrCmd: false, alt: false };
const withMods = (o: Partial<PointerModifiers>): PointerModifiers => ({ ...none, ...o });
const noTransform: TransformModifiers = { keepAspectRatio: false, fromCenter: false, snapAngle: false };

const el = (doc: ExcalidrawDocumentLike, id: string): any => {
  const s = doc.elementJson(id);
  if (s === undefined) throw new Error(`no element ${id}`);
  return JSON.parse(s);
};

function single<T>(xs: T[]): T {
  if (xs.length !== 1) throw new Error(`expected one item, got ${xs.length}`);
  return xs[0];
}

const sorted = (xs: string[]): string[] => [...xs].sort();

/** Indices are fractional-index strings: compared as strings, as Kotlin does. */
const strictlyIncreasing = (xs: string[]): boolean => xs.every((x, i) => i === 0 || xs[i - 1] < x);

/** The error is an ExcalidrawError of this variant. */
const isErr = (e: unknown, tag: ExcalidrawError_Tags): boolean =>
  ExcalidrawError.instanceOf(e) && e.tag === tag;

const rect = (x: number, y: number, width: number, height: number) =>
  JSON.stringify({ x, y, width, height });

/** A rectangle labelled "hello", then an ellipse rotated by 0.5 rad. */
function labelledRectAndRotatedEllipse() {
  const doc = ExcalidrawDocument.newEmpty(new Mono());
  const r = doc.createElement("rectangle", rect(0, 0, 100, 60));
  const text = doc.createElement("text", '{"x":0,"y":0,"text":"hello"}');
  assert.true(doc.bindText(r, text));
  const ellipse = doc.createElement("ellipse", rect(200, 0, 80, 40));
  assert.true(doc.updateElement(ellipse, '{"angle":0.5}', undefined));
  return { doc, rect: r, text, ellipse };
}

/** Every scenario, in the order of ApiScenarios.kt. */
export function apiScenarios(io: ScenarioIo): ApiScenario[] {
  const fixture = async (name: string): Promise<ArrayBuffer> => io.data(`embed/${name}`);

  return [
    {
      name: "openPngEditMoveSaveReopen",
      run: async () => {
        const doc = ExcalidrawDocument.open(await fixture("smiley_embedded_v2.png"), new Mono());
        const ids = doc.elementIds();
        assert.equal(ids.length, 1);
        const id = ids[0];

        const before = el(doc, id);
        assert.true(doc.updateElement(id, '{"strokeColor": "#e03131"}', undefined));
        // same value again: no change, no version bump
        assert.false(doc.updateElement(id, '{"strokeColor": "#e03131"}', undefined));
        doc.moveElements([id], 10, 5);

        const after = el(doc, id);
        assert.equal(after.x, before.x + 10);
        assert.equal(after.version, before.version + 2);

        const saved = doc.toJson(false);
        const reopened = ExcalidrawDocument.open(toBuffer(saved), new Mono());
        assert.equal(doc.elementJson(id), reopened.elementJson(id));
      },
    },

    {
      name: "reconcileTakesNewerRemoteVersion",
      run: async () => {
        const doc = ExcalidrawDocument.open(await fixture("smiley_embedded_v2.png"), new Mono());
        const id = doc.elementIds()[0];
        const cur = el(doc, id);
        const remote = { ...cur, version: cur.version + 5, x: 999 };
        doc.reconcile(JSON.stringify([remote]));
        assert.equal(el(doc, id).x, 999);
      },
    },

    {
      name: "rejectsNonExcalidrawInput",
      run: async () => {
        const png = await fixture("smiley.png");
        assert.throws(
          () => ExcalidrawDocument.open(png, new Mono()),
          (e) =>
            ExcalidrawError.instanceOf(e) &&
            e.tag === ExcalidrawError_Tags.InvalidFile &&
            e.inner.reason.length > 0,
          "a plain PNG opened",
        );
        assert.throws(
          () => ExcalidrawDocument.open(toBuffer('{"type":"other"}'), new Mono()),
          // a tagged variant: the tag tells what went wrong
          (e) => isErr(e, ExcalidrawError_Tags.InvalidFile),
          "a non-Excalidraw JSON opened",
        );
      },
    },

    {
      name: "createGroupReorderCopyPasteDelete",
      run: async () => {
        const doc = ExcalidrawDocument.newEmpty(new Mono());
        const a = doc.createElement("rectangle", rect(0, 0, 100, 50));
        const b = doc.createElement("ellipse", rect(200, 0, 80, 80));
        assert.deepEqual(doc.elementIds(), [a, b]);

        const group = doc.group([a, b]);
        assert.true(group !== undefined, "grouped");
        assert.deepEqual(el(doc, a).groupIds, [group]);

        doc.ungroup([a]);
        doc.reorder([a], ZOrder.BringToFront);
        assert.deepEqual(doc.elementIds(), [b, a]);

        const clip = doc.copy([a]);
        const pasted = doc.paste(clip, 500, 500);
        assert.equal(pasted.length, 1);
        assert.notEqual(a, pasted[0]);

        assert.deepEqual(doc.deleteElements([b]), [b]);
        const saved = JSON.parse(doc.toJson(false));
        assert.equal(saved.elements.length, 2);

        // indices stay strictly increasing in z-order
        const idx: string[] = JSON.parse(doc.elementsJson(true)).map((e: any) => e.index);
        assert.true(strictlyIncreasing(idx), show(idx));
      },
    },

    {
      name: "tapDragBoxSelectAndHandles",
      run: async () => {
        const doc = ExcalidrawDocument.newEmpty(new Mono());
        const tap = (x: number, y: number, m: PointerModifiers = none): string[] => {
          doc.pointerDown(x, y, PointerKind.Touch, m, 0.5);
          return doc.pointerUp(x, y, m).selection.elementIds;
        };
        const a = doc.createElement("rectangle", '{"x":0,"y":0,"width":100,"height":100,"fillStyle":"solid","backgroundColor":"#ffc9c9"}');
        const b = doc.createElement("rectangle", '{"x":200,"y":0,"width":100,"height":100,"fillStyle":"solid","backgroundColor":"#ffc9c9"}');
        assert.deepEqual(doc.selection().elementIds, [b]);

        assert.deepEqual(tap(50, 50), [a]);
        assert.deepEqual(tap(250, 50, withMods({ shift: true })), [a, b]);
        assert.deepEqual(tap(500, 500), []);
        assert.equal(doc.elementAt(50, 50), a);

        // drag
        doc.pointerDown(50, 50, PointerKind.Touch, none, 0.5);
        assert.equal(doc.pointerMove(80, 50, none, 0.5).tag, PointerAction_Tags.Drag);
        doc.pointerUp(80, 50, none);
        assert.equal(el(doc, a).x, 30);

        // box select both
        doc.pointerDown(-50, -50, PointerKind.Touch, none, 0.5);
        doc.pointerMove(0, 0, none, 0.5);
        assert.equal(doc.pointerMove(350, 150, none, 0.5).tag, PointerAction_Tags.BoxSelect);
        assert.true(doc.selectionBox() !== undefined);
        assert.deepEqual(doc.pointerUp(350, 150, none).selection.elementIds, [a, b]);

        // actions default to the selection and select their result
        const group = doc.group(undefined);
        assert.true(group !== undefined);
        assert.deepEqual(doc.selection().groupIds, [group]);
        const copies = doc.duplicateElements(undefined);
        assert.deepEqual(sorted(copies), sorted(doc.selection().elementIds));
        doc.deleteElements(undefined);
        assert.true(doc.selection().elementIds.length === 0);
        assert.true(doc.undo());
        assert.deepEqual(sorted(doc.selection().elementIds), sorted(copies));

        // a touch on a handle resizes
        doc.select([a], true); // inside its group
        assert.deepEqual(doc.selection().elementIds, [a]);
        const se = doc.selectionOverlay(PointerKind.Touch).handles.find((h) => h.handle === "se");
        assert.true(se !== undefined, "a south-east handle");
        const hx = se!.x + se!.width / 2;
        const hy = se!.y + se!.height / 2;
        const down = doc.pointerDown(hx, hy, PointerKind.Touch, none, 0.5);
        assert.equal(down.tag, PointerAction_Tags.Transform);
        if (down.tag === PointerAction_Tags.Transform) assert.equal(down.inner.handle, "se");
        doc.pointerMove(hx + 40, hy, none, 0.5);
        doc.pointerUp(hx + 40, hy, none);
        assert.equal(el(doc, a).width, 140);
      },
    },

    {
      name: "drawingWithTools",
      run: async () => {
        const doc = ExcalidrawDocument.newEmpty(new Mono());
        doc.setCurrentItem('{"currentItemStrokeColor":"#e03131","currentItemRoundness":"sharp"}');

        // a rectangle dragged out is selected, and the tool reverts
        doc.setActiveTool(Tool.Rectangle, false);
        const down = doc.pointerDown(100, 100, PointerKind.Touch, none, 0.5);
        assert.equal(down.tag, PointerAction_Tags.Draw);
        const id = down.tag === PointerAction_Tags.Draw ? down.inner.elementId : undefined;
        assert.true(id !== undefined, "a drawn element");
        doc.pointerMove(150, 120, none, 0.5);
        doc.pointerMove(200, 160, none, 0.5);
        const up = doc.pointerUp(200, 160, none);
        assert.deepEqual(up.selection.elementIds, [id]);
        assert.equal(up.activeTool.tool, Tool.Selection);
        const r = el(doc, id!);
        assert.equal(r.width, 100);
        assert.equal(r.height, 60);
        assert.equal(r.strokeColor, "#e03131");
        assert.true(doc.undo());
        assert.deepEqual(JSON.parse(doc.elementsJson(false)), []);

        // a freedraw stroke keeps the tool and selects nothing
        doc.setActiveTool(Tool.Freedraw, false);
        doc.pointerDown(0, 0, PointerKind.Pen, none, 0.3);
        doc.pointerMove(10, 5, none, 0.6);
        doc.pointerMove(20, 15, none, 0.8);
        const stroke = doc.pointerUp(20, 15, none);
        assert.true(stroke.selection.elementIds.length === 0);
        assert.equal(stroke.activeTool.tool, Tool.Freedraw);
        assert.true(doc.penMode());
        const freedraw = single<any>(JSON.parse(doc.elementsJson(false)));
        assert.equal(freedraw.points.length, 4);
        assert.deepEqual(freedraw.pressures, [0.3, 0.6, 0.8, 0.0]);

        // a sticky note asks the app to edit its label
        doc.setActiveTool(Tool.StickyNote, false);
        doc.pointerDown(300, 300, PointerKind.Pen, none, 0.5);
        const note = doc.pointerUp(300, 300, none).editTextInContainer;
        assert.true(note !== undefined, "a note to edit");
        assert.equal(el(doc, note!).width, 250);

        // an arrow drawn out of the note binds to it, unless Ctrl is held
        assert.true(doc.bindingPreference());
        for (const mods of [none, withMods({ ctrlOrCmd: true })]) {
          doc.setActiveTool(Tool.Arrow, false);
          doc.pointerDown(400, 400, PointerKind.Mouse, mods, 0.5);
          doc.pointerMove(700, 400, mods, 0.5);
          const arrow = el(doc, single(doc.pointerUp(700, 400, mods).selection.elementIds));
          const start = arrow.startBinding;
          if (mods.ctrlOrCmd) {
            assert.equal(start, null);
          } else {
            assert.equal(start.elementId, note);
          }
          assert.equal(arrow.endBinding, null);
        }
        assert.equal(doc.suggestedBinding(), undefined);
      },
    },

    {
      name: "lineEditorMovesSelectsAndDeletesPoints",
      run: async () => {
        const doc = ExcalidrawDocument.newEmpty(new Mono());
        const click = (x: number, y: number, m: PointerModifiers = none): string[] => {
          doc.pointerDown(x, y, PointerKind.Mouse, m, 0.5);
          return doc.pointerUp(x, y, m).selection.elementIds;
        };
        const points = (id: string): number => el(doc, id).points.length;
        const line = doc.createElement("line", '{"x":100,"y":100,"points":[[0,0],[100,0],[200,50]]}');
        click(900, 900);
        doc.clearHistory();
        assert.equal(doc.lineEditor(), undefined);

        // a click gives the line point handles; dragging an end moves it
        assert.deepEqual(click(150, 100), [line]);
        assert.equal(doc.lineEditorHandles()!.handles.length, 3);
        doc.pointerDown(300, 150, PointerKind.Mouse, none, 0.5);
        assert.equal(doc.pointerMove(320, 170, none, 0.5).tag, PointerAction_Tags.EditPoints);
        doc.pointerUp(320, 170, none);
        assert.deepEqual(el(doc, line).points[2], [220, 70]);

        // Enter opens the editor, a click selects a point, delete removes it
        assert.true(doc.enterLineEditor());
        assert.true(doc.lineEditor()!.isEditing);
        click(200, 100);
        assert.deepEqual(doc.lineEditor()!.selectedPointsIndices, [1]);
        assert.deepEqual(doc.deleteElements(undefined), []);
        assert.equal(points(line), 2);
        assert.true(doc.undo());
        assert.equal(points(line), 3);

        // Escape closes it; the line stays selected
        assert.true(doc.exitLineEditor());
        assert.false(doc.lineEditor()!.isEditing);
        assert.deepEqual(doc.selection().elementIds, [line]);
      },
    },

    {
      name: "undoRedoEditsAndGestures",
      run: async () => {
        const doc = ExcalidrawDocument.newEmpty(new Mono());
        // the listener is called after the document is unlocked: it can call back in
        const events: Array<[boolean, boolean]> = [];
        const recorder: HistoryListener = {
          onHistoryChanged(canUndo: boolean, canRedo: boolean): void {
            assert.equal(canUndo, doc.canUndo());
            assert.equal(canRedo, doc.canRedo());
            events.push([canUndo, canRedo]);
          },
        };
        doc.setHistoryListener(recorder);
        assert.false(doc.canUndo() || doc.canRedo());

        const a = doc.createElement("rectangle", rect(0, 0, 100, 50));
        assert.deepEqual(events[events.length - 1], [true, false]);

        // a drag is one undo step: the drop captures the moves
        for (let i = 0; i < 3; i++) doc.moveElements([a], 10, 0);
        doc.dropElements([a], 80, 25);
        // so is a resize
        doc.beginTransform([a]);
        for (const x of [150, 160, 170]) {
          doc.updateTransform("e", x, 25, noTransform);
        }
        doc.endTransform();
        const resized = el(doc, a).width;
        doc.setProperty([a], "changeStrokeColor", '{"color":"#e03131"}');

        assert.true(doc.undo());
        assert.equal(el(doc, a).strokeColor, "#1e1e1e");
        assert.equal(el(doc, a).width, resized);
        assert.true(doc.undo());
        assert.equal(el(doc, a).width, 100);
        assert.equal(el(doc, a).x, 30);
        assert.true(doc.undo());
        assert.equal(el(doc, a).x, 0);
        assert.true(doc.undo());
        assert.equal(el(doc, a).isDeleted, true);
        assert.false(doc.canUndo());
        assert.false(doc.undo());
        assert.deepEqual(events[events.length - 1], [false, true]);

        assert.true(doc.redo());
        assert.true(doc.redo());
        assert.equal(el(doc, a).x, 30);

        // a new change clears the redo stack; updateElement defaults to EVENTUALLY
        doc.updateElement(a, '{"y":40}', UndoCapture.Immediately);
        assert.false(doc.canRedo());
        doc.clearHistory();
        assert.deepEqual(events[events.length - 1], [false, false]);
      },
    },

    {
      name: "backgroundColorIsUndoable",
      run: async () => {
        const doc = ExcalidrawDocument.newEmpty(new Mono());
        const background = (): string => JSON.parse(doc.toJson(false)).appState.viewBackgroundColor;
        doc.setViewBackgroundColor("#ffc9c9");
        assert.equal(background(), "#ffc9c9");
        assert.true(doc.undo());
        assert.equal(background(), "#ffffff");
        assert.true(doc.redo());
        assert.equal(background(), "#ffc9c9");
      },
    },

    {
      name: "remoteChangesAreNotUndone",
      run: async () => {
        const doc = ExcalidrawDocument.newEmpty(new Mono());
        const a = doc.createElement("rectangle", rect(0, 0, 100, 50));
        doc.setProperty([a], "changeBackgroundColor", '{"color":"#ffc9c9"}');
        const cur = el(doc, a);
        const remote = { ...cur, version: cur.version + 1, y: 300 };
        doc.reconcile(JSON.stringify([remote]));
        assert.true(doc.undo());
        assert.equal(el(doc, a).backgroundColor, "transparent");
        assert.equal(el(doc, a).y, 300);
      },
    },

    {
      name: "incrementsForSync",
      run: async () => {
        const doc = ExcalidrawDocument.newEmpty(new Mono());
        assert.equal(doc.takeIncrements(), "[]");
        doc.enableIncrements(true);
        const a = doc.createElement("rectangle", rect(0, 0, 100, 50));
        doc.moveElements([a], 5, 0);
        const types = JSON.parse(doc.takeIncrements()).map((i: any) => i.type);
        assert.deepEqual(types, ["durable", "ephemeral"]);
        assert.equal(doc.takeIncrements(), "[]");
      },
    },

    {
      name: "labelStyleResizeAndBoundArrow",
      run: async () => {
        const doc = ExcalidrawDocument.newEmpty(new Mono());
        const r = doc.createElement("rectangle", rect(0, 0, 100, 60));
        const text = doc.createElement("text", '{"x":0,"y":0,"text":"hi"}');
        assert.true(doc.bindText(r, text));
        assert.equal(el(doc, text).containerId, r);

        // A long label wraps inside the 100px box and grows it vertically.
        doc.setText(text, "a fairly long label that must wrap");
        assert.true(el(doc, text).text.includes("\n"));
        assert.true(el(doc, r).height > 60);

        // Style change applies to the container and its label.
        const changed = doc.setProperty([r], "changeStrokeColor", '{"color":"#e03131"}');
        assert.true(changed.includes(r) && changed.includes(text), show(changed));

        // Resize gesture from the south-east handle.
        doc.beginTransform([r]);
        const h = el(doc, r).height;
        doc.updateTransform("se", 300, h, noTransform);
        doc.endTransform();
        assert.equal(el(doc, r).width, 300);

        // Arrow bound to the rectangle follows it when the rectangle moves.
        const arrow = doc.createElement("arrow", '{"x":400,"y":200,"points":[[0,0],[-50,-100]]}');
        assert.true(doc.bindArrow(arrow, ArrowEnd.End, r, ArrowBindMode.Orbit, 150, 30));
        assert.equal(el(doc, arrow).endBinding.elementId, r);
        const before = el(doc, arrow).points;
        doc.moveElements([r], 0, 50);
        assert.notDeepEqual(before, el(doc, arrow).points, "bound arrow end should follow its target");
      },
    },

    {
      name: "droppingIntoAFrameAndOutAgain",
      run: async () => {
        const doc = ExcalidrawDocument.newEmpty(new Mono());
        const frame = doc.createElement("frame", rect(0, 0, 400, 300));
        const r = doc.createElement("rectangle", rect(500, 50, 50, 50));
        assert.equal(el(doc, r).frameId, null);

        doc.moveElements([r], -400, 0);
        assert.equal(doc.dropElements([r], 125, 75), frame);
        assert.equal(el(doc, r).frameId, frame);

        doc.moveElements([r], 600, 0);
        assert.equal(doc.dropElements([r], 725, 75), undefined);
        assert.equal(el(doc, r).frameId, null);
      },
    },

    {
      name: "elbowArrowIsRoutedOnUpdate",
      run: async () => {
        const doc = ExcalidrawDocument.newEmpty(new Mono());
        const arrow = doc.createElement("arrow", '{"x":0,"y":0,"elbowed":true,"points":[[0,0],[100,100]]}');
        doc.updateElement(arrow, '{"points":[[0,0],[200,100]]}', undefined);
        const points: number[][] = el(doc, arrow).points;
        assert.true(points.length > 2, `routed into orthogonal segments: ${show(points)}`);
        for (let i = 1; i < points.length; i++) {
          const [ax, ay] = points[i - 1];
          const [bx, by] = points[i];
          assert.true(ax === bx || ay === by, `segment not orthogonal: ${show(points[i - 1])} -> ${show(points[i])}`);
        }
      },
    },

    {
      name: "obsidianMarkdownRoundTripAndEdit",
      run: async () => {
        const original = toText(await io.data("obsidian/anasberka-mainmap.md"));
        const doc = ExcalidrawDocument.open(toBuffer(original), new Mono());
        assert.true(doc.isObsidian());
        assert.equal(doc.toObsidianMarkdown(undefined), original);

        const id = doc.elementIds()[0];
        doc.moveElements([id], 10, 0);
        const edited = doc.toObsidianMarkdown(undefined);
        assert.notEqual(original, edited);
        const reopened = ExcalidrawDocument.open(toBuffer(edited), new Mono());
        assert.deepEqual(el(doc, id).x, el(reopened, id).x);

        const fresh = ExcalidrawDocument.newEmpty(new Mono());
        assert.false(fresh.isObsidian());
        const md = fresh.toObsidianMarkdown(true);
        assert.true(md.includes("```compressed-json"));
        assert.true(ExcalidrawDocument.open(toBuffer(md), new Mono()).isObsidian());
      },
    },

    {
      name: "bundledFontsMeasureTextByDefault",
      run: async () => {
        // default arguments: no measurer means the bundled fonts
        const doc = ExcalidrawDocument.newEmpty();
        const id = doc.createElement("text", '{"x":0,"y":0,"text":""}');
        doc.setText(id, "Hello");
        const width = el(doc, id).width;
        // real Excalifont advances, not the 10px-per-character test metrics
        assert.true(width > 0 && width !== 50, `width ${width}`);

        // `i` is narrower than `W` in a real font
        doc.setText(id, "iiiii");
        const narrow = el(doc, id).width;
        doc.setText(id, "WWWWW");
        const wide = el(doc, id).width;
        assert.true(narrow < wide, `${narrow} < ${wide}`);
      },
    },

    {
      name: "displayListItemsInPaintOrder",
      run: async () => {
        const { doc, rect: r, text, ellipse } = labelledRectAndRotatedEllipse();
        const list: DisplayList = doc.displayList(false, undefined);
        assert.equal(list.backgroundColor, "#ffffff");
        assert.deepEqual(list.items.map((i) => i.elementId), [r, text, ellipse]);

        // the rectangle: rough paths in local coordinates, unrotated
        const rectItem = list.items[0];
        assert.deepEqual([rectItem.transform.x, rectItem.transform.y, rectItem.transform.angle], [0, 0, 0]);
        assert.true(rectItem.primitives.length > 0);
        for (const p of rectItem.primitives) {
          assert.equal(p.tag, DrawPrimitive_Tags.Path, `expected a path, got ${show(p)}`);
          const commands = (p as { inner: { commands: PathCommand[] } }).inner.commands;
          assert.equal(commands[0].tag, PathCommand_Tags.MoveTo);
          assert.true(commands.length > 1);
        }

        // the label: one centered line of text
        const t = single(list.items[1].primitives);
        assert.equal(t.tag, DrawPrimitive_Tags.Text);
        if (t.tag === DrawPrimitive_Tags.Text) {
          assert.equal(t.inner.text, "hello");
          assert.equal(t.inner.anchor, TextAnchor.Middle);
        }

        // the ellipse: rotated about its center
        const e = list.items[2];
        assert.equal(e.transform.angle, 0.5);
        assert.deepEqual([e.transform.x, e.transform.y], [200, 0]);
        assert.deepEqual([e.transform.cx, e.transform.cy], [40, 20]);
        const e0 = e.primitives[0];
        assert.equal(e0.tag, DrawPrimitive_Tags.Path);
        if (e0.tag === DrawPrimitive_Tags.Path) assert.true(e0.inner.commands.length > 0);

        // dark mode filters the background
        assert.notEqual(doc.displayList(true, undefined).backgroundColor, "#ffffff");
      },
    },

    {
      name: "displayListCulledToTheViewport",
      run: async () => {
        // a viewport lists only what it shows; a label goes with its box
        const { doc, rect: r, text, ellipse } = labelledRectAndRotatedEllipse();
        const ids = (list: DisplayList): string[] => list.items.map((i) => i.elementId);
        const whole = doc.displayList(false, undefined);
        const left = doc.displayList(false, { x1: -10, y1: -10, x2: 150, y2: 100 });
        assert.deepEqual(ids(left), [r, text]);
        for (const [i, item] of left.items.entries()) {
          assert.deepEqual(item.transform, whole.items[i].transform);
          assert.equal(item.primitives.length, whole.items[i].primitives.length);
        }
        assert.deepEqual(ids(doc.displayList(false, { x1: 180, y1: -10, x2: 400, y2: 100 })), [ellipse]);
        assert.equal(doc.displayList(false, { x1: 1000, y1: 1000, x2: 1100, y2: 1100 }).items.length, 0);
        // a moved element follows the viewport
        doc.moveElements([ellipse], -150, 0);
        assert.deepEqual(ids(doc.displayList(false, { x1: -10, y1: -10, x2: 150, y2: 100 })), [r, text, ellipse]);
      },
    },

    {
      name: "pathToSvgFormatsCommands",
      run: async () => {
        const d = pathToSvg([
          new PathCommand.MoveTo({ x: 0, y: 1.5 }),
          new PathCommand.LineTo({ x: 10, y: 0 }),
          new PathCommand.CubicTo({ x1: 1, y1: 2, x2: 3, y2: 4, x: 5, y: 6 }),
          new PathCommand.QuadTo({ x1: 1, y1: 2, x: 3, y: 4 }),
          new PathCommand.Close(),
        ]);
        assert.equal(d, "M0 1.5 L10 0 C1 2, 3 4, 5 6 Q1 2, 3 4 Z");
      },
    },

    {
      name: "exportSvgDrawsTheElements",
      run: async () => {
        const { doc, rect: r } = labelledRectAndRotatedEllipse();
        const svg = doc.exportSvg(undefined);
        assert.true(svg.startsWith("<svg"), svg.slice(0, 80));
        assert.true(svg.includes(">hello</text>"));

        // The display list replays the shapes the export draws: the rectangle's
        // path appears in the SVG, which rounds coordinates to two decimals.
        const item = doc.displayList(false, undefined).items.find((i) => i.elementId === r)!;
        const path = item.primitives[0] as { inner: { commands: PathCommand[] } };
        // Math.round semantics of Rust's f64::round (half away from zero)
        const round2 = (v: number): number => (Math.sign(v) * Math.floor(Math.abs(v) * 100 + 0.5)) / 100;
        const rounded = path.inner.commands.map((c) => {
          switch (c.tag) {
            case PathCommand_Tags.MoveTo:
              return new PathCommand.MoveTo({ x: round2(c.inner.x), y: round2(c.inner.y) });
            case PathCommand_Tags.CubicTo:
              return new PathCommand.CubicTo({
                x1: round2(c.inner.x1),
                y1: round2(c.inner.y1),
                x2: round2(c.inner.x2),
                y2: round2(c.inner.y2),
                x: round2(c.inner.x),
                y: round2(c.inner.y),
              });
            default:
              throw new Error(`unexpected ${show(c)}`);
          }
        });
        const dAttr = pathToSvg(rounded);
        assert.true(svg.includes(`d="${dAttr}"`), `${dAttr} not in ${svg}`);
      },
    },

    {
      name: "exportSvgEmbedsTheScene",
      run: async () => {
        const { doc } = labelledRectAndRotatedEllipse();
        assert.false(doc.exportSvg("{}").includes("payload-start"));

        const svg = doc.exportSvg('{"embedScene":true,"theme":"dark"}');
        assert.true(svg.includes("<metadata>"));
        assert.true(svg.includes("payload-start"));
        const reopened = ExcalidrawDocument.open(toBuffer(svg), new Mono());
        assert.deepEqual(doc.elementIds(), reopened.elementIds());
      },
    },

    {
      name: "exportSvgRejectsInvalidConfig",
      run: async () => {
        const doc = ExcalidrawDocument.newEmpty(new Mono());
        for (const bad of ["{", "[1]", "true"]) {
          assert.throws(
            () => doc.exportSvg(bad),
            (e) => isErr(e, ExcalidrawError_Tags.InvalidJson),
            `accepted ${bad}`,
          );
        }
      },
    },

    {
      name: "bundledFontsAndLicenses",
      run: async () => {
        const fonts = bundledFonts();
        assert.true(fonts.some((f) => f.family === "Excalifont"));
        assert.true(
          fonts.every(
            (f) =>
              f.data.byteLength > 1000 && new TextDecoder().decode(new Uint8Array(f.data, 0, 4)) !== "wOF2",
          ),
        );
        // the first Excalifont face covering 'A' is the Latin subset the browser uses
        const a = fonts.find(
          (f) =>
            f.family === "Excalifont" &&
            (f.unicodeRanges.length === 0 || f.unicodeRanges.some((r) => r.start <= 0x41 && 0x41 <= r.end)),
        )!;
        assert.true(a.name.startsWith("Excalifont-Regular-a88b72a2"), a.name);
        const licenses = fontLicenses();
        assert.true(licenses.every((l) => l.spdx === "OFL-1.1" || l.spdx === "MIT"));
        assert.true(licenses.every((l) => l.text.length > 0));
      },
    },

    // ---- foreign-side specifics ------------------------------------------

    {
      name: "errorsAreTypedExceptions",
      run: async () => {
        const doc = ExcalidrawDocument.newEmpty(new Mono());
        assert.throws(
          () => doc.updateElement("missing", "{}", undefined),
          (e) => isErr(e, ExcalidrawError_Tags.NoSuchElement) && (e as any).inner.id === "missing",
        );
        const id = doc.createElement("rectangle", rect(0, 0, 10, 10));
        assert.throws(
          () => doc.updateElement(id, "not json", undefined),
          (e) => isErr(e, ExcalidrawError_Tags.InvalidJson),
        );
        assert.throws(
          () => doc.updateTransform("se", 1, 1, noTransform),
          (e) => isErr(e, ExcalidrawError_Tags.Failed) && (e as any).inner.reason.includes("begin_transform"),
          "no gesture in progress",
        );
        assert.throws(
          () => doc.createElement("no-such-type", "{}"),
          (e) => ExcalidrawError.instanceOf(e),
        );
        assert.equal(doc.elementJson("missing"), undefined);
      },
    },

    {
      name: "foreignMeasurerIsCalled",
      run: async () => {
        const mono = new Mono();
        const doc = ExcalidrawDocument.newEmpty(mono);
        const id = doc.createElement("text", '{"x":0,"y":0,"text":""}');
        doc.setText(id, "Hello");
        assert.true(mono.calls > 0);
        // 10px per UTF-16 unit, as the measurer says
        assert.equal(el(doc, id).width, 50);
      },
    },

    {
      name: "throwingMeasurerLeavesDocumentUsable",
      run: async () => {
        // a measurer that throws fails that call (ExcalidrawError.Failed),
        // which changes nothing, and the document stays usable
        const doc = ExcalidrawDocument.newEmpty({
          lineWidth(): number {
            throw new Error("boom");
          },
        });
        assert.throws(
          () => doc.createElement("text", '{"x":0,"y":0,"text":"hi"}'),
          (e) =>
            ExcalidrawError.instanceOf(e) &&
            e.tag === ExcalidrawError_Tags.Failed &&
            e.inner.reason.includes("boom"),
          "the text was created",
        );
        assert.equal(doc.elementIds().length, 0);
        doc.createElement("rectangle", rect(0, 0, 1, 1));
        assert.equal(doc.elementIds().length, 1);
      },
    },

    {
      // DEVIATION (port): wasm is single-threaded, so there are no threads to
      // race. The scenario keeps its intent: eight tasks interleave their calls
      // on one document, yielding between each step, and the result must match
      // a sequential run (ids unique, every element present, z-order increasing).
      name: "oneDocumentFromManyThreads",
      run: async () => {
        const doc = ExcalidrawDocument.newEmpty(new Mono());
        const tasks = 8;
        const perTask = 25;
        const created: string[] = [];
        const errors: unknown[] = [];
        await Promise.all(
          Array.from({ length: tasks }, (_, t) =>
            (async () => {
              await Promise.resolve();
              try {
                for (let i = 0; i < perTask; i++) {
                  const id = doc.createElement("rectangle", rect(t * 100, i * 10, 50, 20));
                  created.push(id);
                  doc.moveElements([id], 1, 1);
                  doc.setProperty([id], "changeStrokeColor", '{"color":"#e03131"}');
                  if (i % 5 === 0) doc.displayList(false, undefined);
                  if (i % 7 === 0) doc.toJson(false);
                  await Promise.resolve();
                }
              } catch (e) {
                errors.push(e);
              }
            })(),
          ),
        );
        assert.true(errors.length === 0, show(errors.map(String)));
        assert.equal(new Set(created).size, tasks * perTask);
        assert.deepEqual(sorted(doc.elementIds()), sorted(created));
        assert.equal(doc.displayList(false, undefined).items.length, tasks * perTask);
        const idx: string[] = JSON.parse(doc.elementsJson(true)).map((e: any) => e.index);
        assert.true(strictlyIncreasing(idx));
      },
    },

    {
      name: "embeddedFixturesOpenAndSave",
      run: async () => {
        for (const name of [
          "smiley_embedded_v2.png",
          "smiley_embedded_v2.svg",
          "test_embedded_v1.png",
          "test_embedded_v1.svg",
        ]) {
          const doc = ExcalidrawDocument.open(await fixture(name));
          assert.true(doc.elementIds().length > 0, name);
          const saved = doc.toJson(false);
          const again = ExcalidrawDocument.open(toBuffer(saved));
          assert.equal(doc.elementsJson(false), again.elementsJson(false), name);
          assert.true(doc.exportSvg(undefined).startsWith("<svg"));
          assert.true(doc.displayList(false, undefined).items.length > 0);
        }
      },
    },

    {
      name: "obsidianFixturesOpenAndRoundTrip",
      run: async () => {
        const names = (await io.dataDir("obsidian")).filter(
          (n) => (n.endsWith(".md") && n !== "SOURCES.md") || n.endsWith(".excalidraw"),
        );
        assert.true(names.length >= 10);
        let opened = 0;
        for (const name of names) {
          let doc: ExcalidrawDocumentLike;
          try {
            doc = ExcalidrawDocument.open(await io.data(`obsidian/${name}`));
          } catch (e) {
            // Corrupt/Truncated fixtures are expected to be rejected
            if (!ExcalidrawError.instanceOf(e)) throw e;
            assert.true(
              name.startsWith("Corrupt") || name.startsWith("Truncated"),
              `${name}: ${String((e as any).inner?.reason ?? e)}`,
            );
            continue;
          }
          opened++;
          doc.displayList(false, undefined);
          if (doc.isObsidian()) {
            // Opening normalizes some files (version bumps, as upstream's
            // restore does), so the first save may differ from the input;
            // saving again what was saved must then be byte-identical.
            const md = doc.toObsidianMarkdown(undefined);
            const again = ExcalidrawDocument.open(toBuffer(md));
            assert.deepEqual(doc.elementIds(), again.elementIds(), name);
            assert.equal(md, again.toObsidianMarkdown(undefined), name);
          } else {
            ExcalidrawDocument.open(toBuffer(doc.toJson(false)));
          }
        }
        assert.true(opened >= names.length - 2);
      },
    },

    {
      name: "elementsJsonIsAJsonArrayOfObjects",
      run: async () => {
        const doc = ExcalidrawDocument.newEmpty(undefined);
        doc.createElement("diamond", '{"x":1,"y":2,"width":3,"height":4}');
        const arr = JSON.parse(doc.elementsJson(false));
        assert.equal(arr[0].type, "diamond");
        assert.equal(arr[0].x, 1);
      },
    },

    // ---- app_state_files.rs ----------------------------------------------

    {
      name: "appStateBackgroundNameAndGrid",
      run: async () => {
        const doc = ExcalidrawDocument.newEmpty(new Mono());
        assert.equal(doc.viewBackgroundColor(), "#ffffff");
        assert.equal(doc.name(), undefined);
        assert.deepEqual(doc.grid(), { size: 20, step: 5, enabled: false });

        doc.setGridModeEnabled(true);
        assert.equal(doc.setGridStep(12.6), 13);
        assert.equal(doc.setGridSize(500), 100);
        assert.false(doc.canUndo(), "the grid is not undoable");
        assert.deepEqual(doc.grid(), { size: 100, step: 13, enabled: true });

        doc.setViewBackgroundColor("#ffc9c9");
        assert.true(doc.undo());
        assert.equal(doc.viewBackgroundColor(), "#ffffff");
        assert.true(doc.redo());

        // a rename joins the next undo step
        doc.setName("plan");
        doc.createElement("rectangle", rect(0, 0, 10, 10));
        assert.true(doc.undo());
        assert.equal(doc.name(), undefined);
        assert.equal(doc.viewBackgroundColor(), "#ffc9c9");
        assert.true(doc.redo());
        assert.equal(doc.name(), "plan");

        const appState = JSON.parse(doc.toJson(false)).appState;
        assert.false("name" in appState, "name is not saved");
        assert.equal(appState.gridModeEnabled, true);
        const reopened = ExcalidrawDocument.open(toBuffer(doc.toJson(false)), new Mono());
        assert.deepEqual(reopened.grid(), doc.grid());
      },
    },

    {
      name: "filesAddReadAndSave",
      run: async () => {
        const doc = ExcalidrawDocument.newEmpty(new Mono());
        const png = await fixture("smiley_embedded_v2.png");
        const id = doc.addFile("image/png", png, undefined);
        assert.equal(id.length, 40);
        assert.deepEqual(doc.fileIds(), [id]);
        const data: BinaryFileData = doc.fileData(id)!;
        assert.true(data !== undefined, "no file");
        assert.equal(data.mimeType, "image/png");
        assert.true(data.dataUrl.startsWith("data:image/png;base64,"));
        assert.true(bytesEqual(png, doc.fileBytes(id)));
        assert.equal(doc.fileData("missing"), undefined);
        assert.false(doc.canUndo());
        // an existing id is kept
        assert.equal(doc.addFile("image/jpeg", toBuffer(new Uint8Array([1, 2, 3])), id), id);
        assert.equal(doc.fileData(id)!.mimeType, "image/png");
        assert.deepEqual(doc.addFiles([data, { ...data, id: "other", version: 2n }]), ["other"]);

        doc.createElement("image", `{"x":0,"y":0,"width":10,"height":10,"fileId":"${id}"}`);
        const files = JSON.parse(doc.toJson(false)).files;
        assert.deepEqual(Object.keys(files), [id]);
        const reopened = ExcalidrawDocument.open(toBuffer(doc.toJson(false)), new Mono());
        assert.true(bytesEqual(png, reopened.fileBytes(id)));
      },
    },

    {
      name: "aNewFrameAdoptsTheElementsInsideIt",
      run: () => {
        const doc = ExcalidrawDocument.newEmpty(new Mono());
        const inside = doc.createElement("rectangle", rect(50, 50, 50, 50));
        const across = doc.createElement("rectangle", rect(375, 50, 50, 50));
        const frame = doc.createElement("frame", rect(0, 0, 400, 300));
        assert.equal(el(doc, inside).frameId, frame);
        assert.equal(el(doc, across).frameId, null);
        assert.deepEqual(doc.selection().elementIds, [frame]);
        // one undo step: the frame goes and the rectangle leaves it
        assert.true(doc.undo());
        assert.equal(el(doc, inside).frameId, null);
        assert.equal(el(doc, frame).isDeleted, true);
      },
    },

    {
      name: "creatingThenTypingTextIsOneUndoStep",
      run: () => {
        const doc = ExcalidrawDocument.newEmpty(new Mono());
        const r = doc.createElement("rectangle", rect(0, 0, 200, 100));
        const label = doc.createElement("text", '{"x":0,"y":0,"text":"label"}', UndoCapture.Eventually);
        assert.true(doc.bindText(r, label));
        assert.equal(el(doc, label).containerId, r);
        assert.true(doc.undo());
        assert.equal(el(doc, label).isDeleted, true);
        assert.equal(el(doc, r).isDeleted, false);
      },
    },

    {
      name: "doubleTapSaysWhatToEdit",
      run: () => {
        const doc = ExcalidrawDocument.newEmpty(new Mono());
        const filled = doc.createElement(
          "rectangle",
          '{"x":0,"y":0,"width":200,"height":100,"fillStyle":"solid","backgroundColor":"#ffc9c9"}',
        );
        // empty canvas: a new text at the point, moved up half a line (a
        // lone selected shape would be the target wherever the tap lands)
        doc.select([], false);
        let target = doc.doubleTap(500, 500, none).editText!;
        assert.deepEqual([target.textId, target.containerId, target.x], [undefined, undefined, 500]);
        assert.true(target.y < 500);
        // a filled shape: a new label at its centre
        doc.select([], false);
        target = doc.doubleTap(20, 20, none).editText!;
        assert.deepEqual([target.textId, target.containerId, target.x, target.y], [undefined, filled, 100, 50]);
        // its label, once it has one
        const label = doc.createElement("text", '{"x":0,"y":0,"text":"hi"}', undefined);
        assert.true(doc.bindText(filled, label));
        doc.select([], false);
        assert.equal(doc.doubleTap(20, 20, none).editText!.textId, label);
        // Alt does nothing; nothing was created by any of these taps
        assert.deepEqual(doc.doubleTap(20, 20, withMods({ alt: true })), {
          enteredGroup: undefined,
          editText: undefined,
          embeddable: undefined,
          cropping: undefined,
        });
        assert.equal(JSON.parse(doc.elementsJson(false)).length, 2);
      },
    },
    {
      name: "insertImagesSizesCentersAndSelects",
      run: () => {
        const doc = ExcalidrawDocument.newEmpty(new Mono());
        doc.setZoom(2);
        doc.setViewportSize(1200, 800);
        // a PNG header: 1000 x 500
        const png = new Uint8Array([
          137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82,
          0, 0, 3, 232, 0, 0, 1, 244, 8, 6, 0, 0, 0, 0, 0, 0, 0,
        ]);
        const ids = doc.insertImages([{ mimeType: "image/png", bytes: toBuffer(png), id: undefined }], 100, 50);
        const image = el(doc, single(ids));
        // at most half the viewport (400px) on screen: 200 tall at zoom 2
        assert.deepEqual([image.x, image.y, image.width, image.height], [-100, -50, 400, 200]);
        assert.deepEqual(doc.fileIds(), [image.fileId]);
        assert.deepEqual(doc.selection().elementIds, ids);
        assert.true(doc.undo());
        assert.false(doc.canUndo());
        // a file that can't be read fails the call and changes nothing
        const before = doc.elementsJson(true);
        assert.throws(() =>
          doc.insertImages([{ mimeType: "image/png", bytes: toBuffer(new Uint8Array([1, 2, 3])), id: undefined }], 0, 0),
        );
        assert.equal(doc.elementsJson(true), before);
      },
    },
    {
      name: "objectSnappingAndImageCropping",
      run: () => {
        const doc = ExcalidrawDocument.newEmpty(new Mono());
        const square = (x: number) =>
          doc.createElement(
            "rectangle",
            `{"x":${x},"y":0,"width":100,"height":100,"fillStyle":"solid","backgroundColor":"#ffc9c9"}`,
          );
        const a = square(0);
        square(200);
        doc.select([], false);
        // dragged to within the snap distance of the other square: aligned
        doc.setObjectsSnapModeEnabled(true);
        doc.pointerDown(50, 50, PointerKind.Mouse, none, 0.5);
        doc.pointerMove(100, 51, none, 0.5);
        doc.pointerMove(145, 53, none, 0.5);
        assert.true(doc.snapLines().length > 0, "snap lines while dragging");
        doc.pointerUp(145, 53, none);
        assert.deepEqual([el(doc, a).x, el(doc, a).y], [100, 0]);
        assert.equal(doc.snapLines().length, 0);

        // cropping an image starts and finishes
        const png = new Uint8Array([
          137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82,
          0, 0, 0, 200, 0, 0, 0, 100, 8, 6, 0, 0, 0, 0, 0, 0, 0,
        ]);
        const image = single(doc.insertImages([{ mimeType: "image/png", bytes: toBuffer(png), id: undefined }], 500, 500));
        assert.false(doc.startImageCropping(a), "a rectangle can't be cropped");
        assert.true(doc.startImageCropping(image));
        assert.equal(doc.croppingElementId(), image);
        doc.finishImageCropping();
        assert.equal(doc.croppingElementId(), undefined);
      },
    },
  ];
}
