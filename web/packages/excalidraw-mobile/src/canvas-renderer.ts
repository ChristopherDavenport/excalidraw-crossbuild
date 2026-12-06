/**
 * Paints a `DisplayList` (scene coordinates) on a Canvas 2D context, the web
 * counterpart of Android's `ExcalidrawCanvasRenderer`. It follows the replay
 * rules in crates/excalidraw-ffi/src/render.rs: fill with the background,
 * then per item: save, clip to `frameClip` (scene coordinates), apply
 * `transform`, cut out `clipOut` (local coordinates), draw the primitives
 * at the item's `opacity`, restore.
 *
 * Set up the view (pan, zoom, device pixel ratio) on the context before
 * calling `drawDisplayList`: scene point (x, y) lands at the context's
 * current transform applied to (x, y).
 *
 * Text is drawn with the CSS font family list each primitive names; call
 * `loadBundledFonts()` first so those families are the fonts the layout was
 * measured with.
 *
 * Path cache: the `Path2D`s built for an item's path primitives (and their
 * clips) are kept in a `WeakMap` keyed by the `DisplayItem` object, so
 * drawing the same item object again builds no paths. A `DisplayListMirror`
 * keeps unchanged items' objects from one list to the next, so only changed
 * items are rebuilt; a list from `doc.displayList` has new objects every
 * time and builds all of them. Items are treated as immutable: change one
 * and its cached paths go stale.
 */
import {
  bundledFonts,
  DrawPrimitive_Tags,
  FillRule,
  PathCommand_Tags,
  TextAnchor,
  type CanvasExport,
  type DisplayItem,
  type DisplayList,
  type DrawPrimitive,
  type ExcalidrawDocumentLike,
  type FrameClip,
  type PathCommand,
} from "./generated/excalidraw_ffi";

type Ctx = CanvasRenderingContext2D | OffscreenCanvasRenderingContext2D;

/** An image file's pixels, by file id; `undefined` skips the image. */
export type ImageSource = (fileId: string) => CanvasImageSource | undefined;

export interface DrawOptions {
  /** Fill the canvas with the list's background color first (default true). */
  background?: boolean;
  images?: ImageSource;
}

/** Paints `list`. */
export function drawDisplayList(ctx: Ctx, list: DisplayList, options: DrawOptions = {}): void {
  if (options.background ?? true) {
    ctx.save();
    ctx.setTransform(1, 0, 0, 1, 0, 0);
    ctx.fillStyle = "#ffffff";
    ctx.fillStyle = list.backgroundColor;
    ctx.fillRect(0, 0, ctx.canvas.width, ctx.canvas.height);
    ctx.restore();
  }
  for (const item of list.items) drawItem(ctx, item, options.images);
}

/** Paints one item. */
export function drawItem(ctx: Ctx, item: DisplayItem, images?: ImageSource): void {
  if (item.opacity <= 0) return;
  ctx.save();
  try {
    if (item.frameClip) clipToFrame(ctx, item.frameClip);
    const t = item.transform;
    ctx.translate(t.x, t.y);
    if (t.angle !== 0) {
      ctx.translate(t.cx, t.cy);
      ctx.rotate(t.angle);
      ctx.translate(-t.cx, -t.cy);
    }
    if (item.clipOut) {
      const c = item.clipOut;
      ctx.beginPath();
      ctx.rect(-1e7, -1e7, 2e7, 2e7);
      ctx.rect(c.x, c.y, c.width, c.height);
      ctx.clip("evenodd");
    }
    // upstream's renderElement sets `context.globalAlpha` to the element's
    // opacity and draws, rather than compositing a layer
    const alpha = Math.min(1, item.opacity);
    let paths = pathCache.get(item);
    if (!paths) pathCache.set(item, (paths = []));
    const primitives = item.primitives;
    for (let i = 0; i < primitives.length; i++) drawPrimitive(ctx, primitives[i], alpha, images, paths, i);
  } finally {
    ctx.restore();
  }
}

/** The `Path2D`s of a path primitive: its commands and its clip. */
interface CachedPaths {
  path: Path2D;
  clip: Path2D | undefined;
}

/**
 * Per item, the paths of its primitives by index (`undefined` until a path
 * primitive is first drawn; never set for text and images).
 */
const pathCache = new WeakMap<DisplayItem, Array<CachedPaths | undefined>>();

function drawPrimitive(
  ctx: Ctx,
  p: DrawPrimitive,
  alpha: number,
  images: ImageSource | undefined,
  paths: Array<CachedPaths | undefined>,
  index: number,
): void {
  switch (p.tag) {
    case DrawPrimitive_Tags.Path: {
      const { commands, stroke, fill, clip } = p.inner;
      let cached = paths[index];
      if (!cached) {
        cached = { path: toPath2D(commands), clip: clip ? toPath2D(clip) : undefined };
        paths[index] = cached;
      }
      const path = cached.path;
      if (cached.clip) {
        ctx.save();
        ctx.clip(cached.clip);
      }
      if (fill) {
        ctx.globalAlpha = alpha * clamp01(fill.alpha);
        ctx.fillStyle = "#000000";
        ctx.fillStyle = fill.color;
        ctx.fill(path, fill.rule === FillRule.EvenOdd ? "evenodd" : "nonzero");
      }
      if (stroke && stroke.width > 0) {
        ctx.globalAlpha = alpha * clamp01(stroke.alpha);
        ctx.strokeStyle = "#000000";
        ctx.strokeStyle = stroke.color;
        ctx.lineWidth = stroke.width;
        // SVG export: stroke-linecap="round"; miter joins with SVG's limit
        ctx.lineCap = "round";
        ctx.lineJoin = "miter";
        ctx.miterLimit = 4;
        ctx.setLineDash(stroke.dash);
        ctx.stroke(path);
        ctx.setLineDash([]);
      }
      if (cached.clip) ctx.restore();
      ctx.globalAlpha = alpha;
      return;
    }
    case DrawPrimitive_Tags.Text: {
      const t = p.inner;
      if (!t.text) return;
      ctx.globalAlpha = alpha;
      ctx.fillStyle = "#000000";
      ctx.fillStyle = t.color;
      ctx.font = `${t.fontSize}px ${t.fontFamily}`;
      // SVG text-anchor and canvas textAlign start/end both follow the
      // writing direction
      ctx.direction = t.rtl ? "rtl" : "ltr";
      ctx.textAlign =
        t.anchor === TextAnchor.Middle ? "center" : t.anchor === TextAnchor.End ? "end" : "start";
      ctx.textBaseline = "alphabetic";
      ctx.fillText(t.text, t.x, t.y);
      return;
    }
    case DrawPrimitive_Tags.Image: {
      const im = p.inner;
      const source = images?.(im.fileId);
      if (!source) return;
      ctx.save();
      ctx.globalAlpha = alpha;
      if (im.cornerRadius > 0) {
        ctx.beginPath();
        ctx.roundRect(im.x, im.y, im.width, im.height, im.cornerRadius);
        ctx.clip();
      }
      if (im.scaleX !== 1 || im.scaleY !== 1) {
        const cx = im.x + im.width / 2;
        const cy = im.y + im.height / 2;
        ctx.translate(cx, cy);
        ctx.scale(im.scaleX, im.scaleY);
        ctx.translate(-cx, -cy);
      }
      if (im.crop) {
        const c = im.crop;
        const [w, h] = sourceSize(source);
        // the crop is in the natural pixels it was made on
        const fx = c.naturalWidth > 0 ? w / c.naturalWidth : 1;
        const fy = c.naturalHeight > 0 ? h / c.naturalHeight : 1;
        ctx.drawImage(
          source,
          c.x * fx, c.y * fy, c.width * fx, c.height * fy,
          im.x, im.y, im.width, im.height,
        );
      } else {
        ctx.drawImage(source, im.x, im.y, im.width, im.height);
      }
      ctx.restore();
      return;
    }
  }
}

/** The frame's rounded rectangle, rotated about its center (scene coordinates). */
function clipToFrame(ctx: Ctx, c: FrameClip): void {
  const m = ctx.getTransform();
  const cx = c.x + c.width / 2;
  const cy = c.y + c.height / 2;
  ctx.translate(cx, cy);
  ctx.rotate(c.angle);
  ctx.translate(-cx, -cy);
  ctx.beginPath();
  if (c.radius > 0) ctx.roundRect(c.x, c.y, c.width, c.height, c.radius);
  else ctx.rect(c.x, c.y, c.width, c.height);
  ctx.clip();
  ctx.setTransform(m);
}

/** `commands` as a `Path2D`. */
export function toPath2D(commands: Array<PathCommand>): Path2D {
  const path = new Path2D();
  for (const c of commands) {
    switch (c.tag) {
      case PathCommand_Tags.MoveTo:
        path.moveTo(c.inner.x, c.inner.y);
        break;
      case PathCommand_Tags.LineTo:
        path.lineTo(c.inner.x, c.inner.y);
        break;
      case PathCommand_Tags.CubicTo: {
        const { x1, y1, x2, y2, x, y } = c.inner;
        path.bezierCurveTo(x1, y1, x2, y2, x, y);
        break;
      }
      case PathCommand_Tags.QuadTo: {
        const { x1, y1, x, y } = c.inner;
        path.quadraticCurveTo(x1, y1, x, y);
        break;
      }
      case PathCommand_Tags.Close:
        path.closePath();
        break;
    }
  }
  return path;
}

/**
 * Paints a PNG-export layout (`doc.exportCanvas(config)`) into a new canvas
 * of `export.width` × `export.height` pixels, following the steps in
 * crates/excalidraw-ffi/src/export.rs. Areas without background stay
 * transparent.
 */
export function renderCanvasExport(
  layout: CanvasExport,
  images?: ImageSource,
  canvas: HTMLCanvasElement | OffscreenCanvas = new OffscreenCanvas(layout.width, layout.height),
): HTMLCanvasElement | OffscreenCanvas {
  canvas.width = layout.width;
  canvas.height = layout.height;
  const ctx = canvas.getContext("2d") as Ctx;
  ctx.scale(layout.scale, layout.scale);
  if (layout.background !== undefined) {
    ctx.fillStyle = "#ffffff";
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
  drawDisplayList(ctx, layout.displayList, { background: false, images });
  return canvas;
}

let fontsLoaded: Promise<void> | undefined;

/**
 * Registers the bundled Excalidraw fonts (`bundledFonts()`) with the page
 * (`document.fonts`, or a worker's `self.fonts`), under the family names
 * and unicode ranges text measurement used. Idempotent.
 */
export function loadBundledFonts(): Promise<void> {
  fontsLoaded ??= (async () => {
    const set = (globalThis as { fonts?: FontFaceSet; document?: Document }).document?.fonts ??
      (globalThis as { fonts?: FontFaceSet }).fonts;
    if (!set) return;
    const faces = bundledFonts().map((f) => {
      const range = f.unicodeRanges
        .map((r) => (r.start === r.end ? `U+${hex(r.start)}` : `U+${hex(r.start)}-${hex(r.end)}`))
        .join(",");
      return new FontFace(f.family, f.data, range ? { unicodeRange: range } : {});
    });
    await Promise.all(faces.map((face) => face.load()));
    for (const face of faces) set.add(face);
  })();
  return fontsLoaded;
}

/**
 * Decodes the document's image files for drawing: a map from file id to
 * bitmap, used as `(id) => map.get(id)`.
 */
export async function loadSceneImages(
  doc: ExcalidrawDocumentLike,
): Promise<Map<string, ImageBitmap>> {
  const out = new Map<string, ImageBitmap>();
  await Promise.all(
    doc.fileIds().map(async (id) => {
      const bytes = doc.fileBytes(id);
      const data = doc.fileData(id);
      if (!bytes || !data) return;
      try {
        out.set(id, await createImageBitmap(new Blob([bytes], { type: data.mimeType })));
      } catch {
        // undecodable (e.g. SVG in some engines): drawn as nothing
      }
    }),
  );
  return out;
}

function sourceSize(s: CanvasImageSource): [number, number] {
  if ("naturalWidth" in s) return [s.naturalWidth, s.naturalHeight];
  if ("videoWidth" in s) return [s.videoWidth, s.videoHeight];
  const d = s as { width: number | SVGAnimatedLength; height: number | SVGAnimatedLength };
  const n = (v: number | SVGAnimatedLength) => (typeof v === "number" ? v : v.baseVal.value);
  return [n(d.width), n(d.height)];
}

function clamp01(v: number): number {
  return Math.max(0, Math.min(1, v));
}

function hex(n: number): string {
  return n.toString(16).toUpperCase();
}
