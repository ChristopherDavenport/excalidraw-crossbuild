/**
 * Conformance of the WebAssembly build against upstream Excalidraw, in the
 * browser running this page.
 *
 * For every step of golden/cases/render-*.json, golden/expected/ holds the
 * SVG upstream's own `exportToSvg` produced. For each one this compares:
 *
 * 1. our `exportSvg` (the Rust core, compiled to wasm, running here) with
 *    upstream's SVG, as text: they should be identical, apart from the
 *    embedded scene's zlib bytes and the `data-id`s upstream's test mode adds;
 * 2. our display list painted on a canvas (`exportCanvas` + the Canvas
 *    renderer) with this browser's rasterization of upstream's SVG, pixel by
 *    pixel, with the rule the Android render comparison uses.
 *
 * It also paints the same list through an `ItemBitmapCache`, as the Lit view
 * does, and compares that with our direct canvas by the same rule: the
 * bitmaps are resampled and placed on whole pixels, so they are close to,
 * not equal to, the direct drawing.
 */
import {
  init,
  ExcalidrawDocument,
  bundledFonts,
  loadBundledFonts,
  loadSceneImages,
  renderCanvasExport,
  drawDisplayList,
  ItemBitmapCache,
  type CanvasExport,
  type ImageSource,
  type TextMeasurer,
} from "excalidraw-crossbuild-web";

/** A pixel differs when a channel differs by more than this from every pixel within RADIUS. */
export const THRESHOLD = 64;
export const RADIUS = 1;
/** A step passes when at most this percentage of pixels differ. */
export const MAX_DIFF_PERCENT = 0.15;
/** The bitmap-cached canvas may differ from the direct one in at most this percentage of pixels. */
export const MAX_BITMAP_DIFF_PERCENT = 0.15;

/**
 * Differences we know of, by `case step`, that are not the renderer's.
 * The canvas follows upstream's canvas, which doesn't draw frame names (the
 * editor renders them as DOM); upstream's SVG export does. Android's
 * RenderComparisonTest keeps the same keys, plus its own.
 */
export const KNOWN: Record<string, string> = {
  "render-frames 0": "frame names: the SVG export draws them, the canvas (as upstream's) does not",
  "render-frames 2": "frame names (see render-frames 0)",
  "render-embed-scene 0": "frame name (see render-frames 0)",
  "render-embed-scene 1": "frame name (see render-frames 0)",
  "render-images 0": "frame name (see render-frames 0)",
  "render-images 1": "frame name (see render-frames 0)",
  "render-images 2": "frame name (see render-frames 0)",
};

export interface StepResult {
  name: string;
  step: number;
  config: unknown;
  /** Our exportSvg equals upstream's. */
  svgIdentical: boolean;
  /** Where the SVGs first differ, if they do. */
  svgDiff?: string;
  width: number;
  height: number;
  diffPixels: number;
  diffPercent: number;
  pass: boolean;
  known?: string;
  /** Images for the page: upstream's SVG raster, our canvas, the diff. */
  upstream: HTMLCanvasElement;
  ours: HTMLCanvasElement;
  diff: HTMLCanvasElement;
  ourSvg: string;
  /** Pixels where the bitmap-cached canvas differs from `ours`, in percent. */
  bitmapDiffPercent: number;
  bitmapDiff: HTMLCanvasElement;
}

/** Upstream's test-mode metrics, which the golden cases were made with: 10px per UTF-16 unit. */
const mono: TextMeasurer = { lineWidth: (text: string) => text.length * 10 };

const cases = import.meta.glob<{ input: unknown; ops: Array<{ config?: unknown; exportingFrameId?: string }> }>(
  "../../../../golden/cases/render-*.json",
  { eager: true, import: "default" },
);
const expected = import.meta.glob<{ steps: Array<{ svg?: string }> }>(
  "../../../../golden/expected/render-*.json",
  { eager: true, import: "default" },
);

export function caseNames(): string[] {
  return Object.keys(cases)
    .map((p) => p.split("/").pop()!.replace(/\.json$/, ""))
    .sort();
}

/** The SVG without the parts we don't compare (see the module comment). */
function body(svg: string): string {
  return svg
    .replace(/<metadata>[\s\S]*?<\/metadata>/, "<metadata></metadata>")
    .replace(/ data-id="[^"]*"/g, "");
}

let fontCss: Promise<string> | undefined;

/**
 * @font-face rules for the bundled fonts, as data URLs: an SVG drawn as an
 * <img> can't see the page's fonts, so the rules go inside it.
 */
function fontFaces(): Promise<string> {
  fontCss ??= (async () => {
    const rules = await Promise.all(
      bundledFonts().map(async (f) => {
        const url = await new Promise<string>((resolve) => {
          const r = new FileReader();
          r.onload = () => resolve(r.result as string);
          r.readAsDataURL(new Blob([f.data], { type: "font/ttf" }));
        });
        const range = f.unicodeRanges
          .map((u) => `U+${u.start.toString(16)}-${u.end.toString(16)}`)
          .join(",");
        return `@font-face{font-family:"${f.family}";src:url(${url});${range ? `unicode-range:${range};` : ""}}`;
      }),
    );
    return rules.join("\n");
  })();
  return fontCss;
}

/**
 * `svg` with whole-pixel `width` and `height` (`width` × `height`) and its
 * `viewBox` widened in proportion, so the scale is unchanged. Browsers
 * rasterize a fractional size differently: Firefox at a slightly rounded
 * scale, WebKit with partly covered columns at both edges.
 */
function wholePixels(svg: string, width: number, height: number): string {
  const open = svg.match(/<svg[^>]*>/)?.[0];
  const num = (n: string) => Number(open?.match(new RegExp(` ${n}="([^"]+)"`))?.[1]);
  const vb = open?.match(/ viewBox="([^"]+)"/)?.[1].split(/\s+/).map(Number);
  const [w, h] = [num("width"), num("height")];
  if (!open || !vb || vb.length !== 4 || !(w > 0) || !(h > 0)) return svg;
  const fixed = open
    .replace(/ width="[^"]+"/, ` width="${width}"`)
    .replace(/ height="[^"]+"/, ` height="${height}"`)
    .replace(/ viewBox="[^"]+"/, ` viewBox="${vb[0]} ${vb[1]} ${(vb[2] * width) / w} ${(vb[3] * height) / h}"`);
  return svg.replace(open, fixed);
}

/** `svg` rasterized by this browser into a `width` × `height` canvas, with the bundled fonts. */
async function rasterize(svg: string, width: number, height: number): Promise<HTMLCanvasElement> {
  const css = await fontFaces();
  const withFonts = wholePixels(svg, width, height).replace(
    /<style class="style-fonts">/,
    `<style class="style-fonts">${css.replace(/[<&]/g, (c) => (c === "<" ? "&lt;" : "&amp;"))}`,
  );
  const url = URL.createObjectURL(new Blob([withFonts], { type: "image/svg+xml" }));
  try {
    const img = new Image();
    img.src = url;
    await img.decode();
    // let web fonts inside the image finish loading
    await new Promise((r) => setTimeout(r, 50));
    const canvas = document.createElement("canvas");
    canvas.width = width;
    canvas.height = height;
    // at the SVG's own (now whole-pixel) size: stretching would resample it
    canvas.getContext("2d")!.drawImage(img, 0, 0);
    return canvas;
  } finally {
    URL.revokeObjectURL(url);
  }
}

/**
 * Differing pixels (Android's RenderComparisonTest rule) and a diff image.
 * Only the first `cw` × `ch` pixels are compared: where the SVG's size is
 * fractional its last column or row is partly covered, while a canvas
 * export (ours, as upstream's exportToCanvas) rounds to whole pixels.
 */
function compare(
  a: HTMLCanvasElement,
  b: HTMLCanvasElement,
  cw: number,
  ch: number,
): { count: number; diff: HTMLCanvasElement } {
  const w = a.width;
  const h = a.height;
  const pa = a.getContext("2d")!.getImageData(0, 0, w, h).data;
  const pb = b.getContext("2d")!.getImageData(0, 0, w, h).data;
  const diff = document.createElement("canvas");
  diff.width = w;
  diff.height = h;
  const dctx = diff.getContext("2d")!;
  const out = dctx.createImageData(w, h);
  const dist = (p: Uint8ClampedArray, i: number, q: Uint8ClampedArray, j: number) =>
    Math.max(
      Math.abs(p[i] - q[j]),
      Math.abs(p[i + 1] - q[j + 1]),
      Math.abs(p[i + 2] - q[j + 2]),
      Math.abs(p[i + 3] - q[j + 3]),
    );
  const near = (p: Uint8ClampedArray, i: number, other: Uint8ClampedArray, x: number, y: number) => {
    for (let dy = -RADIUS; dy <= RADIUS; dy++) {
      for (let dx = -RADIUS; dx <= RADIUS; dx++) {
        const nx = x + dx;
        const ny = y + dy;
        if (nx >= 0 && nx < w && ny >= 0 && ny < h && dist(p, i, other, (ny * w + nx) * 4) <= THRESHOLD) {
          return true;
        }
      }
    }
    return false;
  };
  let count = 0;
  for (let y = 0; y < h; y++) {
    for (let x = 0; x < w; x++) {
      const i = (y * w + x) * 4;
      const bad =
        x < cw && y < ch &&
        dist(pa, i, pb, i) > THRESHOLD && (!near(pa, i, pb, x, y) || !near(pb, i, pa, x, y));
      if (bad) {
        count++;
        out.data.set([255, 0, 0, 255], i);
      } else {
        const luma = (pb[i] * 299 + pb[i + 1] * 587 + pb[i + 2] * 114) / 1000;
        const a = pb[i + 3] / 255;
        const g = 255 - ((255 - luma * a - 255 * (1 - a)) / 4);
        out.data.set([g, g, g, 255], i);
      }
    }
  }
  dctx.putImageData(out, 0, 0);
  return { count, diff };
}

/**
 * `renderCanvasExport`, through an `ItemBitmapCache`: painted twice, since
 * an item gets its bitmap the second time it is drawn.
 */
function renderWithBitmaps(layout: CanvasExport, images: ImageSource): HTMLCanvasElement {
  const canvas = document.createElement("canvas");
  canvas.width = layout.width;
  canvas.height = layout.height;
  const ctx = canvas.getContext("2d")!;
  const bitmaps = new ItemBitmapCache();
  for (let pass = 0; pass < 2; pass++) {
    ctx.save();
    ctx.clearRect(0, 0, layout.width, layout.height);
    ctx.scale(layout.scale, layout.scale);
    if (layout.background !== undefined) {
      ctx.fillStyle = layout.background;
      ctx.fillRect(0, 0, layout.width / layout.scale, layout.height / layout.scale);
    }
    ctx.translate(layout.scrollX, layout.scrollY);
    if (layout.clip) {
      const c = layout.clip;
      ctx.beginPath();
      ctx.rect(c.x, c.y, c.width, c.height);
      ctx.clip();
    }
    drawDisplayList(ctx, layout.displayList, { background: false, images, bitmaps });
    ctx.restore();
  }
  if (bitmaps.bitmaps === 0 && layout.displayList.items.length > 0) {
    throw new Error("the bitmap cache made no bitmap");
  }
  return canvas;
}

function firstDifference(a: string, b: string): string | undefined {
  if (a === b) return undefined;
  let i = 0;
  while (i < a.length && i < b.length && a[i] === b[i]) i++;
  return `at ${i}: ours …${a.slice(Math.max(0, i - 40), i + 60)}… upstream …${b.slice(Math.max(0, i - 40), i + 60)}…`;
}

/** Runs one case's steps. */
export async function runCase(name: string): Promise<StepResult[]> {
  await init();
  await loadBundledFonts();
  const c = cases[`../../../../golden/cases/${name}.json`];
  const e = expected[`../../../../golden/expected/${name}.json`];
  const results: StepResult[] = [];
  for (const [step, op] of c.ops.entries()) {
    const upstreamSvg = e.steps[step]?.svg;
    // exporting a single frame isn't in the FFI's exportSvg
    if (!upstreamSvg || op.exportingFrameId) continue;
    const bytes = new TextEncoder().encode(JSON.stringify(c.input));
    const doc = ExcalidrawDocument.open(bytes.buffer as ArrayBuffer, mono);
    try {
      const config = op.config ? JSON.stringify(op.config) : undefined;
      // upstream's expected SVGs are generated without inlined fonts
      // (golden/generate.test.ts `skipInliningFonts: true`)
      const ourSvg = doc.exportSvg(JSON.stringify({ ...(op.config ?? {}), skipInliningFonts: true }));
      const svgDiff = firstDifference(body(ourSvg), body(upstreamSvg));
      const layout = doc.exportCanvas(config);
      const images = await loadSceneImages(doc);
      const ours = document.createElement("canvas");
      renderCanvasExport(layout, (id) => images.get(id), ours);
      const upstream = await rasterize(upstreamSvg, layout.width, layout.height);
      // the SVG's size in pixels, which may be fractional
      const attr = (n: string) => Number(upstreamSvg.match(new RegExp(`<svg[^>]* ${n}="([\\d.]+)"`))?.[1]);
      const { count, diff } = compare(
        ours,
        upstream,
        Math.floor(attr("width")) || layout.width,
        Math.floor(attr("height")) || layout.height,
      );
      const diffPercent = (100 * count) / (layout.width * layout.height);
      const bitmaps = renderWithBitmaps(layout, (id) => images.get(id));
      const bitmapCompare = compare(bitmaps, ours, layout.width, layout.height);
      const bitmapDiffPercent = (100 * bitmapCompare.count) / (layout.width * layout.height);
      const known = KNOWN[`${name} ${step}`];
      results.push({
        name,
        step,
        config: op.config ?? null,
        svgIdentical: svgDiff === undefined,
        svgDiff,
        width: layout.width,
        height: layout.height,
        diffPixels: count,
        diffPercent,
        pass: diffPercent <= MAX_DIFF_PERCENT,
        known,
        upstream,
        ours,
        diff,
        ourSvg,
        bitmapDiffPercent,
        bitmapDiff: bitmapCompare.diff,
      });
    } finally {
      (doc as ExcalidrawDocument).uniffiDestroy();
    }
  }
  return results;
}

/** Every case. */
export async function runAll(onCase?: (results: StepResult[]) => void): Promise<StepResult[]> {
  const all: StepResult[] = [];
  for (const name of caseNames()) {
    const r = await runCase(name);
    onCase?.(r);
    all.push(...r);
  }
  return all;
}
