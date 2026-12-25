/**
 * Paints a `DisplayList` (scene coordinates) on a Canvas 2D context, the web
 * counterpart of Android's `ExcalidrawCanvasRenderer`. It follows the replay
 * rules in crates/excalidraw-crossbuild-ffi/src/render.rs: fill with the background,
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
 *
 * Bitmap cache: an interactive view also passes an `ItemBitmapCache`
 * (`DrawOptions.bitmaps`), which keeps a bitmap per item at the current
 * zoom, as upstream's static canvas does; see the class.
 *
 * Frame names (`DrawPrimitive.FrameName`, upstream's `renderFrameNames`
 * `<div>`s) keep a constant size in CSS px whatever the zoom: pass
 * `DrawOptions.pixelRatio` when the context's transform includes the
 * device pixel ratio. Their items are always drawn directly, never from a
 * bitmap.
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
} from "./generated/excalidraw_crossbuild_ffi";

type Ctx = CanvasRenderingContext2D | OffscreenCanvasRenderingContext2D;

/** An image file's pixels, by file id; `undefined` skips the image. */
export type ImageSource = (fileId: string) => CanvasImageSource | undefined;

export interface DrawOptions {
  /** Fill the canvas with the list's background color first (default true). */
  background?: boolean;
  images?: ImageSource;
  /**
   * Draw items from bitmaps kept in this cache (see `ItemBitmapCache`), for
   * an interactive view. Leave it out for exports and comparisons: a bitmap
   * is resampled, so it is not pixel-exact.
   */
  bitmaps?: ItemBitmapCache;
  /**
   * A zoom gesture is under way: draw the bitmaps made at another zoom
   * scaled, rather than making new ones (upstream's
   * `shouldCacheIgnoreZoom`). Clear it when the gesture ends (upstream
   * waits 300 ms after the last zoom step) and redraw.
   */
  zooming?: boolean;
  /**
   * Canvas pixels per CSS px already in the context's transform (the
   * device pixel ratio a view scaled its canvas by; default 1). Frame-name
   * labels are sized in CSS px, so they need the zoom without it.
   */
  pixelRatio?: number;
}

/** Paints `list`. */
export function drawDisplayList(ctx: Ctx, list: DisplayList, options: DrawOptions = {}): void {
  const ratio = labelPixelRatio;
  labelPixelRatio = validRatio(options.pixelRatio);
  try {
    drawList(ctx, list, options);
  } finally {
    labelPixelRatio = ratio;
  }
}

function drawList(ctx: Ctx, list: DisplayList, options: DrawOptions): void {
  if (options.background ?? true) {
    ctx.save();
    ctx.setTransform(1, 0, 0, 1, 0, 0);
    ctx.fillStyle = "#ffffff";
    ctx.fillStyle = list.backgroundColor;
    ctx.fillRect(0, 0, ctx.canvas.width, ctx.canvas.height);
    ctx.restore();
  }
  const bitmaps = options.bitmaps;
  if (!bitmaps) {
    for (const item of list.items) drawItem(ctx, item, options.images);
    return;
  }
  // device pixels per scene unit; the view's transform has no skew
  const m = ctx.getTransform();
  const scale = Math.hypot(m.a, m.b);
  const zooming = options.zooming ?? false;
  // every new bitmap first, so that no atlas page is written after it was
  // drawn from (WebKit would copy the page)
  for (const item of list.items) bitmaps.prepare(item, m, scale, zooming);
  ctx.save();
  try {
    for (const item of list.items) bitmaps.draw(ctx, m, item, scale, zooming, options.images);
  } finally {
    ctx.restore();
  }
  bitmaps.retain(list.items);
}

/**
 * Paints one item. `pixelRatio` is `DrawOptions.pixelRatio`; when left
 * out, `drawDisplayList`'s (or 1).
 */
export function drawItem(ctx: Ctx, item: DisplayItem, images?: ImageSource, pixelRatio?: number): void {
  if (item.opacity <= 0) return;
  const ratio = labelPixelRatio;
  if (pixelRatio !== undefined) labelPixelRatio = validRatio(pixelRatio);
  ctx.save();
  try {
    enterItem(ctx, item);
    // upstream's renderElement sets `context.globalAlpha` to the element's
    // opacity and draws, rather than compositing a layer
    drawPrimitives(ctx, item, Math.min(1, item.opacity), images);
  } finally {
    ctx.restore();
    labelPixelRatio = ratio;
  }
}

/** Canvas pixels per CSS px for frame-name labels, during a draw call. */
let labelPixelRatio = 1;

function validRatio(r: number | undefined): number {
  return r !== undefined && r > 0 && Number.isFinite(r) ? r : 1;
}

/** Clips to the item's frame, applies its transform and cuts out `clipOut`. */
function enterItem(ctx: Ctx, item: DisplayItem): void {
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
}

/** The item's primitives in its local coordinates, at `alpha`. */
function drawPrimitives(ctx: Ctx, item: DisplayItem, alpha: number, images?: ImageSource): void {
  let paths = pathCache.get(item);
  if (!paths) pathCache.set(item, (paths = []));
  const primitives = item.primitives;
  for (let i = 0; i < primitives.length; i++) drawPrimitive(ctx, primitives[i], alpha, images, paths, i);
}

/** Upstream's canvas limits (`cappedElementCanvasSize`). */
const WIDTH_HEIGHT_LIMIT = 32767;
const AREA_LIMIT = 16777216;

/** The side of an atlas page, in pixels. */
const PAGE_SIZE = 2048;
/** Bitmaps wider or taller than this get a canvas of their own. */
const MAX_ATLAS_SIDE = 512;
/** Transparent pixels between bitmaps on a page, so smoothing doesn't bleed. */
const GUTTER = 2;

type BitmapCanvas = HTMLCanvasElement | OffscreenCanvas;

/**
 * A canvas that holds many bitmaps, packed in shelves (rows): a shelf is
 * opened at the bottom for a bitmap no other shelf fits. Space is reused
 * only once every bitmap on the page is gone.
 */
class AtlasPage {
  readonly canvas: BitmapCanvas;
  readonly ctx: Ctx;
  private shelves: Array<{ y: number; height: number; x: number }> = [];
  private bottom = 0;
  /** Pixels of the bitmaps on the page now. */
  live = 0;
  readonly entries = new Set<BitmapEntry>();

  constructor() {
    this.canvas = newCanvas(PAGE_SIZE, PAGE_SIZE);
    this.ctx = this.canvas.getContext("2d") as Ctx;
  }

  /** A free `width` × `height` rectangle's top-left, if there is one. */
  allocate(width: number, height: number): [number, number] | undefined {
    const w = width + GUTTER;
    const h = height + GUTTER;
    for (const s of this.shelves) {
      // a shelf of about this height, so short bitmaps don't waste tall ones
      if (s.height >= h && s.height <= h * 1.5 + 8 && s.x + w <= PAGE_SIZE) {
        const x = s.x;
        s.x += w;
        return [x, s.y];
      }
    }
    if (this.bottom + h > PAGE_SIZE || w > PAGE_SIZE) return undefined;
    const shelf = { y: this.bottom, height: h, x: w };
    this.shelves.push(shelf);
    this.bottom += h;
    return [0, shelf.y];
  }

  /** Forgets every bitmap (the caller detaches their entries). */
  reset(): void {
    this.shelves = [];
    this.bottom = 0;
    this.live = 0;
    this.entries.clear();
  }
}

/** A bitmap of an item, or a note that the item was drawn once directly. */
interface BitmapEntry {
  /** What to draw: an atlas page or a canvas of its own; undefined until made. */
  source: BitmapCanvas | undefined;
  /** The page `source` is, if it is one. */
  page: AtlasPage | undefined;
  /** The bitmap's pixels in `source`. */
  sx: number;
  sy: number;
  sw: number;
  sh: number;
  /** The view scale (device pixels per scene unit) it was made for. */
  forScale: number;
  /** Bitmap pixels per scene unit: `forScale`, unless capped. */
  scale: number;
  /** The bitmap's rectangle in the item's local coordinates. */
  x: number;
  y: number;
  width: number;
  height: number;
}

/**
 * Bitmaps of display items at the current zoom, so that redrawing an
 * unchanged item is one `drawImage`: upstream's `elementWithCanvasCache`
 * (`packages/element/src/renderElement.ts`, `generateElementWithCanvas`,
 * `generateElementCanvas`, `drawElementFromCanvas`). Zoomed out, a scene of
 * thousands of elements has too many path commands to rasterize every
 * frame; its bitmaps are small.
 *
 * Pass one cache per view to `drawDisplayList` (`bitmaps`), with lists from
 * a `DisplayListMirror`, whose unchanged items keep their objects:
 * - an item is drawn directly the first time, and from a bitmap from the
 *   second time it is drawn at the same scale on. So an item that changes
 *   every frame (the one being dragged) never makes a bitmap, where upstream
 *   makes one per frame;
 * - a bitmap made at another scale is made again, except while `zooming`,
 *   when it is drawn scaled (upstream's `shouldCacheIgnoreZoom`);
 * - unrotated (or right-angle) items are drawn on whole device pixels, and
 *   at their own resolution with smoothing off, as upstream's
 *   `canSnapElement`, except while zooming;
 * - items with images are always drawn directly (their pixels load later),
 *   and so are frame names, which keep their size on screen whatever the
 *   zoom (a bitmap drawn scaled while `zooming` would scale them);
 * - the cache keeps only the items of the last list drawn, and at most
 *   `maxTotalPixels` of bitmaps; beyond it, items are drawn directly.
 *
 * Unlike upstream, small bitmaps share atlas pages (2048 px canvases):
 * WebKit pays about 80 µs per `drawImage` of a distinct small canvas or
 * `ImageBitmap`, and next to nothing for regions of one canvas. A frame
 * makes its new bitmaps before it draws any, so no page is written after
 * it was drawn from in the same frame.
 *
 * DEVIATION: as in upstream's interactive canvas, an item's opacity is
 * applied to its bitmap as a whole, so where its fill and stroke overlap the
 * result differs from the export path, which applies it per primitive.
 * Upstream snaps a bound label to its container's pixel grid; here each item
 * is snapped on its own, so a label may sit one device pixel off.
 */
export class ItemBitmapCache {
  private readonly entries = new Map<DisplayItem, BitmapEntry>();
  private readonly pages: AtlasPage[] = [];
  private readonly maxItemPixels: number;
  private readonly maxTotalPixels: number;
  /** Pixels of the pages and of the canvases of their own. */
  private total = 0;

  /**
   * `maxItemPixels`: the largest bitmap (upstream's 16,777,216); a larger
   * item gets a lower resolution. `maxTotalPixels`: all pages and bitmaps
   * together (default 33,554,432, 128 MB).
   */
  constructor(options: { maxItemPixels?: number; maxTotalPixels?: number } = {}) {
    this.maxItemPixels = options.maxItemPixels ?? AREA_LIMIT;
    this.maxTotalPixels = options.maxTotalPixels ?? 2 * AREA_LIMIT;
  }

  /** The number of bitmaps held. */
  get bitmaps(): number {
    let n = 0;
    for (const e of this.entries.values()) if (e.source) n++;
    return n;
  }

  /** The pixels allocated: atlas pages and canvases of their own. */
  get pixels(): number {
    return this.total;
  }

  /** The number of atlas pages. */
  get pageCount(): number {
    return this.pages.length;
  }

  /** Drops every bitmap. */
  clear(): void {
    this.entries.clear();
    this.pages.length = 0;
    this.total = 0;
  }

  /** Drops the entries of items not in `items`. */
  retain(items: ReadonlyArray<DisplayItem>): void {
    if (this.entries.size === 0) return;
    const keep = new Set(items);
    for (const [item, e] of this.entries) {
      if (!keep.has(item)) {
        this.release(e);
        this.entries.delete(item);
      }
    }
  }

  /**
   * Makes the bitmaps `item` needs before a draw at view scale `scale`, and
   * notes an item seen for the first time.
   */
  prepare(item: DisplayItem, view: DOMMatrix, scale: number, zooming: boolean): void {
    if (item.opacity <= 0 || !cacheable(item) || !(scale > 0) || !Number.isFinite(scale)) return;
    const e = this.entries.get(item);
    if (!e) {
      this.entries.set(item, emptyEntry(scale));
      return;
    }
    if (zooming) return;
    if (e.source ? e.forScale !== scale : e.forScale === scale) {
      // a bitmap at another scale, or the item's second draw at this one
      this.rasterize(item, e, view, scale);
    } else if (!e.source) {
      e.forScale = scale;
    }
  }

  /**
   * Paints `item`: its bitmap when it has one that `prepare` left usable,
   * else directly. `view` is the context's transform for the list; the
   * caller saves the context around a run of calls, which may leave its
   * transform, alpha and smoothing changed.
   */
  draw(
    ctx: Ctx,
    view: DOMMatrix,
    item: DisplayItem,
    scale: number,
    zooming: boolean,
    images?: ImageSource,
  ): void {
    if (item.opacity <= 0) return;
    const e = this.entries.get(item);
    if (e?.source && (e.forScale === scale || zooming)) {
      this.blit(ctx, view, item, e, scale, zooming);
      return;
    }
    ctx.setTransform(view);
    ctx.globalAlpha = 1;
    ctx.imageSmoothingEnabled = true;
    drawItem(ctx, item, images);
  }

  /** Frees the entry's bitmap, keeping the entry. */
  private release(e: BitmapEntry): void {
    const page = e.page;
    if (page) {
      page.live -= e.sw * e.sh;
      page.entries.delete(e);
      if (page.entries.size === 0) this.dropPage(page);
    } else if (e.source) {
      this.total -= e.sw * e.sh;
    }
    e.source = undefined;
    e.page = undefined;
  }

  /** Frees an empty page; keeps one for reuse. */
  private dropPage(page: AtlasPage): void {
    page.reset();
    if (this.pages.length > 1) {
      this.pages.splice(this.pages.indexOf(page), 1);
      this.total -= PAGE_SIZE * PAGE_SIZE;
    }
  }

  /**
   * Space for a `w` × `h` bitmap: on a page with room, on a new page within
   * the budget, or on the emptiest page after evicting its bitmaps (they
   * are made again when next drawn).
   */
  private place(w: number, h: number): [AtlasPage, number, number] | undefined {
    for (const page of this.pages) {
      const at = page.allocate(w, h);
      if (at) return [page, at[0], at[1]];
    }
    let page: AtlasPage | undefined;
    if (this.total + PAGE_SIZE * PAGE_SIZE <= this.maxTotalPixels) {
      page = new AtlasPage();
      this.pages.push(page);
      this.total += PAGE_SIZE * PAGE_SIZE;
    } else {
      page = this.pages.reduce<AtlasPage | undefined>((a, p) => (!a || p.live < a.live ? p : a), undefined);
      if (!page) return undefined;
      for (const e of page.entries) {
        e.source = undefined;
        e.page = undefined;
      }
      page.reset();
    }
    const at = page.allocate(w, h);
    return at && [page, at[0], at[1]];
  }

  /** Makes the bitmap of `item` at `scale`, if it fits the budget. */
  private rasterize(item: DisplayItem, e: BitmapEntry, view: DOMMatrix, scale: number): void {
    this.release(e);
    e.forScale = scale;
    const b = localBounds(item);
    if (!b) return;
    const pad = b.pad + 2 / scale;
    const w = b.maxX - b.minX + 2 * pad;
    const h = b.maxY - b.minY + 2 * pad;
    let s = scale;
    if (w * s > WIDTH_HEIGHT_LIMIT || h * s > WIDTH_HEIGHT_LIMIT) {
      s = Math.min(WIDTH_HEIGHT_LIMIT / w, WIDTH_HEIGHT_LIMIT / h);
    }
    if (w * h * s * s > this.maxItemPixels) s = Math.sqrt(this.maxItemPixels / (w * h));
    const cw = Math.max(1, Math.ceil(w * s));
    const ch = Math.max(1, Math.ceil(h * s));
    let c: Ctx | null;
    let sx = 0;
    let sy = 0;
    if (cw <= MAX_ATLAS_SIDE && ch <= MAX_ATLAS_SIDE) {
      const placed = this.place(cw, ch);
      if (!placed) return;
      const [page] = placed;
      [, sx, sy] = placed;
      c = page.ctx;
      e.source = page.canvas;
      e.page = page;
      page.live += cw * ch;
      page.entries.add(e);
    } else {
      if (this.total + cw * ch > this.maxTotalPixels) return;
      const canvas = newCanvas(cw, ch);
      c = canvas.getContext("2d") as Ctx | null;
      if (!c) return;
      e.source = canvas;
      this.total += cw * ch;
    }
    let x = b.minX - pad;
    let y = b.minY - pad;
    if (s === scale && isRightAngle(item.transform.angle)) {
      // Put the bitmap's origin on a whole device pixel of this view, so
      // that its snapped blit (drawBitmap) is the direct drawing, pixel for
      // pixel. The view's fractional pans move it by up to half a pixel.
      // Upstream rasterizes at whatever phase the element has.
      const m = itemMatrix(view, item.transform);
      const dx = m.a * x + m.c * y + m.e;
      const dy = m.b * x + m.d * y + m.f;
      const ex = dx - Math.round(dx);
      const ey = dy - Math.round(dy);
      const det = m.a * m.d - m.b * m.c;
      if (det !== 0 && Number.isFinite(det)) {
        x -= (m.d * ex - m.c * ey) / det;
        y -= (m.a * ey - m.b * ex) / det;
      }
    }
    c.save();
    c.setTransform(1, 0, 0, 1, 0, 0);
    if (e.page) {
      // the slot may hold an evicted bitmap; nothing drawn may leave it
      c.clearRect(sx, sy, cw, ch);
      c.beginPath();
      c.rect(sx, sy, cw, ch);
      c.clip();
    }
    c.setTransform(s, 0, 0, s, sx - x * s, sy - y * s);
    // the item's opacity is applied when the bitmap is drawn
    drawPrimitives(c, item, 1);
    c.restore();
    e.sx = sx;
    e.sy = sy;
    e.sw = cw;
    e.sh = ch;
    e.scale = s;
    e.x = x;
    e.y = y;
    e.width = cw / s;
    e.height = ch / s;
  }

  private blit(
    ctx: Ctx,
    view: DOMMatrix,
    item: DisplayItem,
    e: BitmapEntry,
    scale: number,
    zooming: boolean,
  ): void {
    const t = item.transform;
    const snap = !zooming && isRightAngle(t.angle);
    // without smoothing only where it is a 1:1 copy (see below)
    ctx.imageSmoothingEnabled = !(snap && e.scale === scale);
    ctx.globalAlpha = Math.min(1, item.opacity);
    if (item.frameClip || item.clipOut) {
      ctx.save();
      ctx.setTransform(view);
      enterItem(ctx, item);
      drawBitmap(ctx, ctx.getTransform(), e, snap);
      ctx.restore();
      return;
    }
    // the item's transform (enterItem's) composed with the view's by hand:
    // much cheaper per item than save, translate, rotate, restore
    drawBitmap(ctx, itemMatrix(view, t), e, snap);
  }
}

/** `itemMatrix`'s result, reused. */
const matrix = { a: 1, b: 0, c: 0, d: 1, e: 0, f: 0 };

/**
 * The item's local-to-device transform: `view` followed by `enterItem`'s
 * translate and rotation about the center. The returned object is reused
 * by the next call.
 */
function itemMatrix(view: DOMMatrix, t: DisplayItem["transform"]): typeof matrix {
  let cos = 1;
  let sin = 0;
  if (t.angle !== 0) {
    cos = Math.cos(t.angle);
    sin = Math.sin(t.angle);
  }
  const ex = t.x + t.cx - cos * t.cx + sin * t.cy;
  const ey = t.y + t.cy - sin * t.cx - cos * t.cy;
  const m = view;
  matrix.a = m.a * cos + m.c * sin;
  matrix.b = m.b * cos + m.d * sin;
  matrix.c = m.c * cos - m.a * sin;
  matrix.d = m.d * cos - m.b * sin;
  matrix.e = m.a * ex + m.c * ey + m.e;
  matrix.f = m.b * ex + m.d * ey + m.f;
  return matrix;
}

/**
 * Draws `e`'s bitmap with the item's local-to-device transform `m`. When
 * `snap`, its origin goes on a whole device pixel, as upstream's
 * `drawElementFromCanvas` does for unrotated and right-angle elements.
 */
function drawBitmap(
  ctx: Ctx,
  m: { a: number; b: number; c: number; d: number; e: number; f: number },
  e: BitmapEntry,
  snap: boolean,
): void {
  let x = e.x;
  let y = e.y;
  if (snap) {
    ctx.setTransform(
      m.a,
      m.b,
      m.c,
      m.d,
      Math.round(m.a * e.x + m.c * e.y + m.e),
      Math.round(m.b * e.x + m.d * e.y + m.f),
    );
    x = 0;
    y = 0;
  } else {
    ctx.setTransform(m.a, m.b, m.c, m.d, m.e, m.f);
  }
  ctx.drawImage(e.source!, e.sx, e.sy, e.sw, e.sh, x, y, e.width, e.height);
}

function emptyEntry(scale: number): BitmapEntry {
  return {
    source: undefined,
    page: undefined,
    sx: 0,
    sy: 0,
    sw: 0,
    sh: 0,
    forScale: scale,
    scale,
    x: 0,
    y: 0,
    width: 0,
    height: 0,
  };
}

/**
 * Whether an item may be drawn from a bitmap: no images, no frame names
 * (constant screen size), finite placement.
 */
function cacheable(item: DisplayItem): boolean {
  const t = item.transform;
  if (!Number.isFinite(t.x + t.y + t.angle + t.cx + t.cy)) return false;
  for (const p of item.primitives) {
    if (p.tag === DrawPrimitive_Tags.Image || p.tag === DrawPrimitive_Tags.FrameName) return false;
  }
  return true;
}

/** upstream's `isRightAngleRads`: |sin 2θ| < PRECISION (1e-4). */
function isRightAngle(angle: number): boolean {
  return Math.abs(Math.sin(2 * angle)) < 1e-4;
}

function newCanvas(width: number, height: number): BitmapCanvas {
  if (typeof OffscreenCanvas !== "undefined") return new OffscreenCanvas(width, height);
  const c = document.createElement("canvas");
  c.width = width;
  c.height = height;
  return c;
}

/** A context to measure text with, made on first use. */
let measureCtx: Ctx | undefined;

/**
 * What an item's primitives can paint, in its local coordinates, and the
 * margin to add for strokes and glyph overhang: path control points (a
 * curve stays inside them) grown by twice the widest stroke (miter joins
 * at limit 4), text by its measured ink box grown by half its size
 * (upstream's `getCanvasPadding`), images by their rectangle. Undefined
 * when it paints nothing.
 */
function localBounds(
  item: DisplayItem,
): { minX: number; minY: number; maxX: number; maxY: number; pad: number } | undefined {
  let minX = Infinity;
  let minY = Infinity;
  let maxX = -Infinity;
  let maxY = -Infinity;
  let pad = 0;
  const add = (x: number, y: number): void => {
    if (x < minX) minX = x;
    if (x > maxX) maxX = x;
    if (y < minY) minY = y;
    if (y > maxY) maxY = y;
  };
  for (const p of item.primitives) {
    switch (p.tag) {
      case DrawPrimitive_Tags.Path: {
        const { commands, stroke } = p.inner;
        if (stroke && stroke.width > 0) pad = Math.max(pad, 2 * stroke.width);
        for (const c of commands) {
          switch (c.tag) {
            case PathCommand_Tags.MoveTo:
            case PathCommand_Tags.LineTo:
              add(c.inner.x, c.inner.y);
              break;
            case PathCommand_Tags.CubicTo:
              add(c.inner.x1, c.inner.y1);
              add(c.inner.x2, c.inner.y2);
              add(c.inner.x, c.inner.y);
              break;
            case PathCommand_Tags.QuadTo:
              add(c.inner.x1, c.inner.y1);
              add(c.inner.x, c.inner.y);
              break;
            default:
              break; // Close
          }
        }
        break;
      }
      case DrawPrimitive_Tags.Text: {
        const t = p.inner;
        if (!t.text) break;
        measureCtx ??= newCanvas(1, 1).getContext("2d") as Ctx;
        const c = measureCtx;
        c.font = `${t.fontSize}px ${t.fontFamily}`;
        c.direction = t.rtl ? "rtl" : "ltr";
        c.textAlign = t.anchor === TextAnchor.Middle ? "center" : t.anchor === TextAnchor.End ? "end" : "start";
        c.textBaseline = "alphabetic";
        const m = c.measureText(t.text);
        add(t.x - m.actualBoundingBoxLeft, t.y - m.actualBoundingBoxAscent);
        add(t.x + m.actualBoundingBoxRight, t.y + m.actualBoundingBoxDescent);
        pad = Math.max(pad, t.fontSize / 2);
        break;
      }
      case DrawPrimitive_Tags.Image:
        add(p.inner.x, p.inner.y);
        add(p.inner.x + p.inner.width, p.inner.y + p.inner.height);
        break;
      case DrawPrimitive_Tags.FrameName:
        break; // never in a bitmap (`cacheable`)
    }
  }
  if (!(minX <= maxX && minY <= maxY)) return undefined;
  if (!Number.isFinite(minX + minY + maxX + maxY)) return undefined;
  return { minX, minY, maxX, maxY, pad };
}

/** The `Path2D`s of a path primitive: its commands and its clip. */
interface CachedPaths {
  path: Path2D;
  clip: Path2D | undefined;
}

/**
 * Per item, the paths of its primitives by index (`undefined` until a path
 * primitive is first drawn; never set for text, images and frame names).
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
    case DrawPrimitive_Tags.FrameName:
      drawFrameName(ctx, p.inner, alpha);
      return;
  }
}

type FrameNameInner = Extract<DrawPrimitive, { tag: DrawPrimitive_Tags.FrameName }>["inner"];

/**
 * A frame's name label: upstream's `<div>` over the canvas
 * (`App.renderFrameNames`), so it isn't scaled by the zoom. See
 * `DrawPrimitive::FrameName` in crates/excalidraw-crossbuild-ffi/src/render.rs: the
 * anchor goes through the item's transform and the view; from there on
 * units are CSS px.
 */
function drawFrameName(ctx: Ctx, f: FrameNameInner, alpha: number): void {
  // canvas pixels per local unit; the item has no scale of its own
  const m = ctx.getTransform();
  const zoom = Math.hypot(m.a, m.b) / labelPixelRatio;
  if (!(zoom > 0) || !Number.isFinite(zoom)) return;
  const boxWidth = f.maxWidth * zoom;
  const top = -f.offsetY - f.lineHeight;
  if (!(boxWidth > 0) || !(f.lineHeight > 0) || !f.text) return;
  ctx.save();
  try {
    // CSS px, unrotated, at the anchor
    const r = labelPixelRatio;
    ctx.setTransform(r, 0, 0, r, m.a * f.x + m.c * f.y + m.e, m.b * f.x + m.d * f.y + m.f);
    ctx.beginPath();
    ctx.rect(0, top, boxWidth, f.lineHeight);
    ctx.clip();
    ctx.globalAlpha = alpha;
    ctx.fillStyle = "#000000";
    ctx.fillStyle = f.color;
    ctx.font = `${f.fontSize}px ${f.fontFamily}`;
    ctx.direction = "ltr";
    ctx.textAlign = "left";
    ctx.textBaseline = "alphabetic";
    ctx.fillText(fitFrameName(ctx, f.text, boxWidth), 0, top + f.baseline);
  } finally {
    ctx.restore();
  }
}

const ELLIPSIS = "\u2026";

let graphemeSegmenter: Intl.Segmenter | null | undefined;

/** `text`'s graphemes (code points where `Intl.Segmenter` is missing). */
function graphemes(text: string): string[] {
  if (graphemeSegmenter === undefined) {
    graphemeSegmenter =
      typeof Intl !== "undefined" && "Segmenter" in Intl ? new Intl.Segmenter(undefined, { granularity: "grapheme" }) : null;
  }
  if (!graphemeSegmenter) return Array.from(text);
  return Array.from(graphemeSegmenter.segment(text), (s) => s.segment);
}

/**
 * `text-overflow: ellipsis` in `width` CSS px with the context's font:
 * `text` when it fits, else the longest prefix of whole graphemes that fits
 * with "…" appended, else "…" alone (the caller clips it).
 */
function fitFrameName(ctx: Ctx, text: string, width: number): string {
  if (ctx.measureText(text).width <= width) return text;
  const parts = graphemes(text);
  // widths grow with the prefix: binary search for the longest that fits
  let lo = 0;
  let hi = parts.length - 1;
  while (lo < hi) {
    const mid = (lo + hi + 1) >> 1;
    if (ctx.measureText(parts.slice(0, mid).join("") + ELLIPSIS).width <= width) lo = mid;
    else hi = mid - 1;
  }
  return parts.slice(0, lo).join("") + ELLIPSIS;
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
 * crates/excalidraw-crossbuild-ffi/src/export.rs. Areas without background stay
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
