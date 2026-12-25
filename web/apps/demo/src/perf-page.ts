// Timing of the operations an app does per frame or per gesture on a large
// scene, the web counterpart of Android's PerfTest
// (android/excalidraw/src/androidTest/kotlin/excalidraw/crossbuild/PerfTest.kt):
// the same scene, the same labels, medians of RUNS runs after a warm-up.
// Publishes `window.perfResults` and `window.perfDone` for
// tests/perf.spec.ts (PERF=1 pnpm exec playwright test perf).
//
// Every render is followed by `getImageData(0, 0, 1, 1)` inside the timed
// block: browsers record canvas commands and rasterize later (often on the
// GPU), and reading a pixel forces the drawing to complete.
//
// The renderer caches each item's Path2Ds by item object, so a list from
// `displayList` (new objects every call) builds every path when drawn, while
// a `DisplayListMirror` keeps unchanged items' objects and only changed items
// build theirs ("zoomed-out drag").
import {
  init,
  drawDisplayList,
  loadBundledFonts,
  ItemBitmapCache,
  DisplayListMirror,
  DisplayListSession,
  DrawPrimitive_Tags,
  ExcalidrawDocument,
  PointerKind,
  PointerModifiers,
  type Bounds,
  type DisplayList,
  type ExcalidrawDocumentLike,
} from "excalidraw-crossbuild-web";
// The generated bindings' converters, which the package does not re-export:
// pure JavaScript (no WebAssembly), the same code the package's bundle lifts
// a display list with. Used to time the lift alone ("displayList lift only").
import generated from "../../../packages/excalidraw-crossbuild-web/src/generated/excalidraw_crossbuild_ffi";

export interface PerfStat {
  medianMs: number;
  minMs: number;
  maxMs: number;
  samples: number;
}

export interface PerfReport {
  elements: number;
  bytes: number;
  displayItems: number;
  primitives: number;
  pathCommands: number;
  /** Size of the display list as UniFFI serializes it across the boundary. */
  displayListBytes: number;
  dragSteps: number;
  /**
   * Items each zoomed-out drag step's `session.update` sent (`changed`), over
   * the measured steps.
   */
  zoomedOutChangedItems: { min: number; median: number; max: number };
  /** The bitmaps the zoomed-out view made, and their pixels. */
  bitmaps: { count: number; pixels: number };
  /** The bitmap-cached zoomed-out frame against a direct draw of it. */
  bitmapDiff: PixelDiff;
  userAgent: string;
  results: Record<string, PerfStat>;
  text: string;
  error?: string;
}

declare global {
  interface Window {
    perfResults?: PerfReport;
    perfDone?: boolean;
  }
}

const RUNS = 5;
const COUNT = 2000;
const DRAG_STEPS = 30;
const DRAG_STEP_PX = 3;

/**
 * `java.util.Random`: the 48-bit linear congruential generator, so the scene
 * matches PerfTest's `java.util.Random(42)` bit for bit.
 */
class JavaRandom {
  private static readonly MULT = 0x5deece66dn;
  private static readonly MASK = (1n << 48n) - 1n;
  private seed: bigint;

  constructor(seed: number) {
    this.seed = (BigInt(seed) ^ JavaRandom.MULT) & JavaRandom.MASK;
  }

  private next(bits: number): number {
    this.seed = (this.seed * JavaRandom.MULT + 0xbn) & JavaRandom.MASK;
    // (int)(seed >>> (48 - bits)): for bits <= 31 the value fits a signed int
    return Number(BigInt.asIntN(32, this.seed >> BigInt(48 - bits)));
  }

  nextDouble(): number {
    return (this.next(26) * 2 ** 27 + this.next(27)) * 2 ** -53;
  }
}

/**
 * PerfTest's `bigScene(n)`: a deterministic scene of `n` elements laid out
 * in a grid. Kotlin's `sin`/`cos` are `Math.sin`/`Math.cos`, as here; the
 * engines' libm may differ from the JVM's in the last bit.
 */
export function bigScene(n: number): string {
  const rnd = new JavaRandom(42);
  const types = ["rectangle", "ellipse", "diamond", "text", "freedraw", "arrow", "line", "rectangle", "text", "ellipse"];
  const fills = ["hachure", "cross-hatch", "solid", "zigzag"];
  const els: Array<Record<string, unknown>> = [];
  for (let i = 0; i < n; i++) {
    const type = types[i % types.length];
    const x = (i % 50) * 160.0;
    const y = Math.trunc(i / 50) * 120.0;
    const e: Record<string, unknown> = {
      id: `e${i}`,
      type,
      x,
      y,
      width: 120,
      height: 80,
      angle: i % 13 === 0 ? 0.3 : 0,
      strokeColor: "#1e1e1e",
      backgroundColor: i % 3 === 0 ? "#a5d8ff" : "transparent",
      fillStyle: fills[i % fills.length],
      strokeWidth: 1 + (i % 3),
      strokeStyle: i % 7 === 0 ? "dashed" : "solid",
      roughness: i % 3,
      opacity: 100,
      seed: 1000 + i,
      version: 1,
      versionNonce: i,
      isDeleted: false,
      groupIds: [],
      boundElements: [],
      roundness: i % 4 === 0 ? { type: 3 } : null,
    };
    switch (type) {
      case "text":
        Object.assign(e, {
          text: `Label ${i}\nsecond line`,
          fontSize: 20,
          fontFamily: 5,
          textAlign: "left",
          verticalAlign: "top",
          originalText: `Label ${i}\nsecond line`,
          lineHeight: 1.25,
          autoResize: true,
          containerId: null,
        });
        break;
      case "freedraw": {
        const pts: number[][] = [];
        let px = 0.0;
        let py = 0.0;
        for (let k = 0; k < 60; k++) {
          pts.push([px, py]);
          px += 2 + rnd.nextDouble() * 2;
          py += Math.sin(k / 5.0) * 4;
        }
        Object.assign(e, { points: pts, pressures: [], simulatePressure: true });
        break;
      }
      case "arrow":
      case "line":
        Object.assign(e, {
          points: [
            [0, 0],
            [60, Math.cos(i) * 40],
            [120, 80],
          ],
          endArrowhead: type === "arrow" ? "arrow" : null,
          startArrowhead: null,
          startBinding: null,
          endBinding: null,
        });
        break;
    }
    els.push(e);
  }
  return JSON.stringify({
    type: "excalidraw",
    version: 2,
    source: "perf",
    elements: els,
    appState: { viewBackgroundColor: "#ffffff" },
    files: {},
  });
}

function time(block: () => void): number {
  const t = performance.now();
  block();
  return performance.now() - t;
}

const median = (v: number[]): number => [...v].sort((a, b) => a - b)[Math.floor(v.length / 2)];

/**
 * How two RGBA images differ: the fraction of pixels whose largest channel
 * difference exceeds 32 and 128, and the mean absolute channel difference.
 */
export interface PixelDiff {
  over32: number;
  over128: number;
  meanAbs: number;
}

function pixelDiff(a: Uint8ClampedArray, b: Uint8ClampedArray): PixelDiff {
  let over32 = 0;
  let over128 = 0;
  let sum = 0;
  for (let i = 0; i < a.length; i += 4) {
    let d = 0;
    for (let k = 0; k < 4; k++) {
      const v = Math.abs(a[i + k] - b[i + k]);
      sum += v;
      if (v > d) d = v;
    }
    if (d > 32) over32++;
    if (d > 128) over128++;
  }
  const n = a.length / 4;
  return { over32: over32 / n, over128: over128 / n, meanAbs: sum / a.length };
}

function counts(list: DisplayList): { items: number; primitives: number; commands: number } {
  let primitives = 0;
  let commands = 0;
  for (const item of list.items) {
    primitives += item.primitives.length;
    for (const p of item.primitives) if (p.tag === DrawPrimitive_Tags.Path) commands += p.inner.commands.length;
  }
  return { items: list.items.length, primitives, commands };
}

function canvas2d(width: number, height: number): CanvasRenderingContext2D {
  const c = document.createElement("canvas");
  c.width = width;
  c.height = height;
  return c.getContext("2d")!;
}

/** Forces the canvas commands recorded so far to be rasterized. */
function flush(ctx: CanvasRenderingContext2D): void {
  ctx.getImageData(0, 0, 1, 1);
}

/** The top-left 2048px window that "render 1:1" shows, as a viewport. */
const WINDOW: Bounds = { x1: 0, y1: 0, x2: 2048, y2: 2048 };
/** What the 1400x900 drag canvas shows: scrolled 1000px right, at zoom 1. */
const SCREEN: Bounds = { x1: 1000, y1: 0, x2: 2400, y2: 900 };

const NO_MODIFIERS = PointerModifiers.create({ shift: false, ctrlOrCmd: false, alt: false });

/** The whole scene (8000 scene px wide) on the 2048px canvas. */
const WHOLE_SCALE = 2048 / 8000;

async function run(): Promise<PerfReport> {
  await init();
  // the fonts the text was measured with, as the Android renderer's ExcalidrawFonts
  await loadBundledFonts();
  const bytes = new TextEncoder().encode(bigScene(COUNT));
  const big = canvas2d(2048, 2048);
  const screen = canvas2d(1400, 900);
  const displayListConverter = generated.converters.FfiConverterTypeDisplayList;
  const results = new Map<string, number[]>();
  const rec = (k: string, ms: number): void => {
    let v = results.get(k);
    if (!v) results.set(k, (v = []));
    v.push(ms);
  };
  let items = 0;
  let primitives = 0;
  let commands = 0;
  let listBytes = 0;
  let windowItems = 0;
  let bitmapCount = 0;
  let bitmapPixels = 0;
  let bitmapPages = 0;
  let bitmapDiff: PixelDiff = { over32: 0, over128: 0, meanAbs: 0 };
  const changedCounts: number[] = [];

  for (let r = 0; r <= RUNS; r++) {
    const measured = r > 0;
    const t = new Map<string, number>();
    let doc!: ExcalidrawDocumentLike;
    // open takes an ArrayBuffer: a fresh copy each run, outside the timing
    const buffer = bytes.slice().buffer as ArrayBuffer;
    t.set("open", time(() => (doc = ExcalidrawDocument.open(buffer, undefined))));
    let list!: DisplayList;
    t.set("displayList (first)", time(() => (list = doc.displayList(false, undefined))));
    t.set("displayList (again)", time(() => (list = doc.displayList(false, undefined))));
    t.set(
      "render whole scene 2048px",
      time(() => {
        big.setTransform(2048 / 8000, 0, 0, 2048 / 8000, 0, 0);
        drawDisplayList(big, list);
        big.setTransform(1, 0, 0, 1, 0, 0);
        flush(big);
      }),
    );
    t.set(
      "render 1:1 (2048px window)",
      time(() => {
        // 1:1 zoom on the top-left part of the scene (what a phone shows)
        big.setTransform(1, 0, 0, 1, 0, 0);
        drawDisplayList(big, list);
        flush(big);
      }),
    );
    // the same 2048px window, with the list culled to it
    let windowList!: DisplayList;
    t.set("displayList 1:1 viewport", time(() => (windowList = doc.displayList(false, WINDOW))));
    t.set(
      "render 1:1 viewport list",
      time(() => {
        big.setTransform(1, 0, 0, 1, 0, 0);
        drawDisplayList(big, windowList);
        flush(big);
      }),
    );
    windowItems = windowList.items.length;
    // the lift alone: the same list as bytes, read back by the generated converter
    const encoded = displayListConverter.lower(list, (n: number) => new Uint8Array(n));
    listBytes = encoded.byteLength;
    t.set("displayList lift only", time(() => displayListConverter.lift(encoded)));
    t.set("moveElements(1)", time(() => doc.moveElements(["e10"], 5, 5)));
    t.set("displayList after move", time(() => (list = doc.displayList(false, undefined))));
    t.set("toJson", time(() => doc.toJson(false)));
    // the same shapes generated in Rust but returned as one string:
    // compare with displayList to see the cost of lifting the list
    t.set("exportSvg (for comparison)", time(() => doc.exportSvg(undefined)));
    ({ items, primitives, commands } = counts(list));

    // A selection-tool drag of e10 as the Lit editor runs it: per pointer
    // event, pointerMove, then displayList and a draw on a 1400x900 canvas at
    // zoom 1, scrolled so that e10 (now at 1605, 5) is in view. Each step
    // draws the whole list, then the list culled to the screen (what the Lit
    // view does).
    const e10 = JSON.parse(doc.elementJson("e10")!);
    let px = e10.x + e10.width / 2;
    const py = e10.y + e10.height / 2;
    // e10 has a transparent background: select it so that a press inside drags it
    doc.select(["e10"], false);
    doc.pointerDown(px, py, PointerKind.Mouse, NO_MODIFIERS, 0.5);
    for (let s = 0; s < DRAG_STEPS; s++) {
      px += DRAG_STEP_PX;
      const tMove = time(() => doc.pointerMove(px, py, NO_MODIFIERS, 0.5));
      const tList = time(() => (list = doc.displayList(false, undefined)));
      const draw = (l: DisplayList): number =>
        time(() => {
          screen.setTransform(1, 0, 0, 1, -SCREEN.x1, -SCREEN.y1);
          drawDisplayList(screen, l);
          screen.setTransform(1, 0, 0, 1, 0, 0);
          flush(screen);
        });
      const tDraw = draw(list);
      let culled!: DisplayList;
      const tCulled = time(() => (culled = doc.displayList(false, SCREEN)));
      const tCulledDraw = draw(culled);
      if (measured) {
        rec("drag step: pointerMove", tMove);
        rec("drag step: displayList", tList);
        rec("drag step: draw 1:1", tDraw);
        rec("drag step: total", tMove + tList + tDraw);
        rec("drag step (viewport): displayList", tCulled);
        rec("drag step (viewport): draw 1:1", tCulledDraw);
        rec("drag step (viewport): total", tMove + tCulled + tCulledDraw);
      }
    }
    doc.pointerUp(px, py, NO_MODIFIERS);
    const moved = JSON.parse(doc.elementJson("e10")!).x - e10.x;
    if (Math.abs(moved - DRAG_STEPS * DRAG_STEP_PX) > 1e-9) {
      throw new Error(`the drag moved e10 by ${moved}, expected ${DRAG_STEPS * DRAG_STEP_PX}`);
    }

    // The same drag zoomed out: the whole scene (no viewport) drawn at
    // 2048/8000 on the 2048px canvas, through a display-list session and a
    // mirror, so each step sends and draws (builds paths for) only what
    // changed. "session.update" includes `mirror.apply`. For comparison, each
    // step also takes the whole list from `displayList` and draws it: its
    // items are new objects, so every path is built, as before the cache.
    const drawWhole = (l: DisplayList): number =>
      time(() => {
        big.setTransform(WHOLE_SCALE, 0, 0, WHOLE_SCALE, 0, 0);
        drawDisplayList(big, l);
        big.setTransform(1, 0, 0, 1, 0, 0);
        flush(big);
      });
    const session = doc.displayListSession(false);
    const mirror = new DisplayListMirror();
    // the view before the drag: the session's first update and draw
    drawWhole(mirror.apply(session.update(undefined)));
    const start = JSON.parse(doc.elementJson("e10")!);
    px = start.x + start.width / 2;
    doc.pointerDown(px, py, PointerKind.Mouse, NO_MODIFIERS, 0.5);
    for (let s = 0; s < DRAG_STEPS; s++) {
      px += DRAG_STEP_PX;
      const tMove = time(() => doc.pointerMove(px, py, NO_MODIFIERS, 0.5));
      let changed = 0;
      const tUpdate = time(() => {
        const delta = session.update(undefined);
        changed = delta.changed.length;
        mirror.apply(delta);
      });
      const tDraw = drawWhole(mirror.list);
      let whole!: DisplayList;
      const tWhole = time(() => (whole = doc.displayList(false, undefined)));
      const tWholeDraw = drawWhole(whole);
      if (whole.items.length !== mirror.list.items.length) {
        throw new Error(`the mirror has ${mirror.list.items.length} items, displayList ${whole.items.length}`);
      }
      if (measured) {
        changedCounts.push(changed);
        rec("zoomed-out drag: pointerMove", tMove);
        rec("zoomed-out drag: session.update", tUpdate);
        rec("zoomed-out drag: draw (cached)", tDraw);
        rec("zoomed-out drag: total", tMove + tUpdate + tDraw);
        rec("zoomed-out drag: displayList (whole)", tWhole);
        rec("zoomed-out drag: draw (whole list, fresh items)", tWholeDraw);
      }
    }
    doc.pointerUp(px, py, NO_MODIFIERS);
    const movedAgain = JSON.parse(doc.elementJson("e10")!).x - start.x;
    if (Math.abs(movedAgain - DRAG_STEPS * DRAG_STEP_PX) > 1e-9) {
      throw new Error(`the zoomed-out drag moved e10 by ${movedAgain}, expected ${DRAG_STEPS * DRAG_STEP_PX}`);
    }
    // the cache changes no pixel: the mirror's items (paths cached through
    // the drag) and a fresh list (paths built now) draw the same
    const pixels = (l: DisplayList): Uint8ClampedArray => {
      big.setTransform(WHOLE_SCALE, 0, 0, WHOLE_SCALE, 0, 0);
      drawDisplayList(big, l);
      big.setTransform(1, 0, 0, 1, 0, 0);
      return big.getImageData(0, 0, big.canvas.width, big.canvas.height).data;
    };
    const cachedPixels = pixels(mirror.apply(session.update(undefined)));
    const freshPixels = pixels(doc.displayList(false, undefined));
    const differing = cachedPixels.findIndex((v, i) => v !== freshPixels[i]);
    if (differing >= 0) {
      throw new Error(`the cached draw differs from a fresh one at byte ${differing}`);
    }

    // The same zoomed-out drag with a bitmap per item (ItemBitmapCache), as
    // the Lit view draws. The view is drawn twice before the drag (the
    // second draw makes the bitmaps, timed on its own); each step then
    // draws 1,999 bitmaps and the dragged item directly.
    const bitmaps = new ItemBitmapCache();
    const drawBitmaps = (l: DisplayList): number =>
      time(() => {
        big.setTransform(WHOLE_SCALE, 0, 0, WHOLE_SCALE, 0, 0);
        drawDisplayList(big, l, { bitmaps });
        big.setTransform(1, 0, 0, 1, 0, 0);
        flush(big);
      });
    drawBitmaps(mirror.apply(session.update(undefined)));
    const tFirstBitmaps = drawBitmaps(mirror.apply(session.update(undefined)));
    bitmapCount = bitmaps.bitmaps;
    bitmapPixels = bitmaps.pixels;
    bitmapPages = bitmaps.pageCount;
    const startB = JSON.parse(doc.elementJson("e10")!);
    px = startB.x + startB.width / 2;
    doc.pointerDown(px, py, PointerKind.Mouse, NO_MODIFIERS, 0.5);
    for (let s = 0; s < DRAG_STEPS; s++) {
      px += DRAG_STEP_PX;
      const tMove = time(() => doc.pointerMove(px, py, NO_MODIFIERS, 0.5));
      const tUpdate = time(() => mirror.apply(session.update(undefined)));
      const tDraw = drawBitmaps(mirror.list);
      if (measured) {
        rec("zoomed-out drag (bitmaps): draw", tDraw);
        rec("zoomed-out drag (bitmaps): total", tMove + tUpdate + tDraw);
      }
    }
    doc.pointerUp(px, py, NO_MODIFIERS);
    if (measured) rec("zoomed-out bitmaps: making them (one frame)", tFirstBitmaps);
    // A zoom step (zooming: the bitmaps scaled), then the frame after the
    // zoom gesture, which makes every bitmap again.
    const zoomed = (z: number, zooming: boolean): number =>
      time(() => {
        big.setTransform(WHOLE_SCALE * z, 0, 0, WHOLE_SCALE * z, 0, 0);
        drawDisplayList(big, mirror.list, { bitmaps, zooming });
        big.setTransform(1, 0, 0, 1, 0, 0);
        flush(big);
      });
    const tZoomStep = zoomed(1.1, true);
    const tZoomEnd = zoomed(1.1, false);
    if (measured) {
      rec("zoomed-out bitmaps: zoom step (scaled)", tZoomStep);
      rec("zoomed-out bitmaps: after the zoom (made again)", tZoomEnd);
    }
    // the bitmaps against a direct draw of the same list: not exact
    // (resampling, whole-pixel placement), but close
    drawBitmaps(mirror.list);
    big.setTransform(1, 0, 0, 1, 0, 0);
    const bitmapPx = big.getImageData(0, 0, big.canvas.width, big.canvas.height).data;
    const directPx = pixels(mirror.list);
    bitmapDiff = pixelDiff(bitmapPx, directPx);
    (session as DisplayListSession).uniffiDestroy();

    if (measured) for (const [k, v] of t) rec(k, v);
    (doc as ExcalidrawDocument).uniffiDestroy();
  }

  const order = [
    "open",
    "displayList (first)",
    "displayList (again)",
    "displayList lift only",
    "render whole scene 2048px",
    "render 1:1 (2048px window)",
    "moveElements(1)",
    "displayList after move",
    "toJson",
    "exportSvg (for comparison)",
    "drag step: pointerMove",
    "drag step: displayList",
    "drag step: draw 1:1",
    "drag step: total",
    "displayList 1:1 viewport",
    "render 1:1 viewport list",
    "drag step (viewport): displayList",
    "drag step (viewport): draw 1:1",
    "drag step (viewport): total",
    "zoomed-out drag: pointerMove",
    "zoomed-out drag: session.update",
    "zoomed-out drag: draw (cached)",
    "zoomed-out drag: total",
    "zoomed-out drag: displayList (whole)",
    "zoomed-out drag: draw (whole list, fresh items)",
    "zoomed-out bitmaps: making them (one frame)",
    "zoomed-out drag (bitmaps): draw",
    "zoomed-out drag (bitmaps): total",
    "zoomed-out bitmaps: zoom step (scaled)",
    "zoomed-out bitmaps: after the zoom (made again)",
  ];
  const changedItems = {
    min: Math.min(...changedCounts),
    median: median(changedCounts),
    max: Math.max(...changedCounts),
  };
  const width = Math.max(...order.map((k) => k.length));
  const out: Record<string, PerfStat> = {};
  let text =
    `large scene: ${COUNT} elements, ${Math.floor(bytes.length / 1024)} KiB JSON, ${items} items, ` +
    `${primitives} primitives, ${commands} path commands (display list ${Math.round(listBytes / 1024)} KiB); ` +
    `${windowItems} items in the 2048px window; zoomed-out drag: ${changedItems.median} changed ` +
    `items per step (min ${changedItems.min}, max ${changedItems.max}); ` +
    `${bitmapCount} bitmaps on ${bitmapPages} pages (${(bitmapPixels / 1e6).toFixed(2)} Mpx); bitmaps against a direct draw: ` +
    `${(bitmapDiff.over32 * 100).toFixed(3)} % of pixels off by > 32, ` +
    `${(bitmapDiff.over128 * 100).toFixed(3)} % by > 128, mean ${bitmapDiff.meanAbs.toFixed(3)}\n`;
  for (const k of order) {
    const v = results.get(k)!;
    out[k] = { medianMs: median(v), minMs: Math.min(...v), maxMs: Math.max(...v), samples: v.length };
    text +=
      `${k.padEnd(width)} median ${median(v).toFixed(1).padStart(8)} ms  ` +
      `(min ${Math.min(...v).toFixed(1)}, max ${Math.max(...v).toFixed(1)})\n`;
  }
  // the last frame, for a look
  big.canvas.style.width = "512px";
  document.body.append(big.canvas);
  return {
    elements: COUNT,
    bytes: bytes.length,
    displayItems: items,
    primitives,
    pathCommands: commands,
    displayListBytes: listBytes,
    dragSteps: DRAG_STEPS * RUNS,
    zoomedOutChangedItems: changedItems,
    bitmaps: { count: bitmapCount, pixels: bitmapPixels },
    bitmapDiff,
    userAgent: navigator.userAgent,
    results: out,
    text,
  };
}

const status = document.querySelector("#status")!;
const output = document.querySelector("#output")!;
// let the page paint "Running…" first
setTimeout(async () => {
  try {
    window.perfResults = await run();
    output.textContent = window.perfResults.text;
    status.textContent = "Done.";
  } catch (e) {
    const message = e instanceof Error ? `${e.message}\n${e.stack ?? ""}` : String(e);
    window.perfResults = {
      elements: COUNT,
      bytes: 0,
      displayItems: 0,
      primitives: 0,
      pathCommands: 0,
      displayListBytes: 0,
      dragSteps: 0,
      zoomedOutChangedItems: { min: 0, median: 0, max: 0 },
      bitmaps: { count: 0, pixels: 0 },
      bitmapDiff: { over32: 0, over128: 0, meanAbs: 0 },
      userAgent: navigator.userAgent,
      results: {},
      text: "",
      error: message,
    };
    status.textContent = `Failed: ${message}`;
  }
  window.perfDone = true;
}, 50);
