/**
 * `<excalidraw-view>`: a read-only canvas view of an excalidraw-crossbuild
 * document, drawn with the Rust core's display list (`excalidraw-crossbuild-web`).
 *
 * The view keeps its own zoom and scroll, and pushes the viewport size and
 * zoom to the document (`setViewportSize`, `setZoom`), which the core needs
 * for hit tolerances and handle sizes. Scene point (sx, sy) is at view
 * (CSS pixel) position `((sx - scrollX) * zoom, (sy - scrollY) * zoom)`.
 *
 * Drawing goes through a `DisplayListSession` and a `DisplayListMirror`: each
 * draw asks the session for what changed in the visible part of the scene,
 * so only changed items cross from WebAssembly and only they rebuild their
 * `Path2D`s. The session is made per document and theme, and freed when
 * either changes or the view is disconnected.
 *
 * Unchanged items are drawn from bitmaps at the current zoom
 * (`ItemBitmapCache`, upstream's `elementWithCanvasCache`), so a zoomed-out
 * scene of thousands of elements redraws quickly. During a zoom gesture
 * (`zoomGestureStep`) the bitmaps are scaled; 300 ms after its last step
 * they are made again at the new zoom.
 */
import { LitElement, css, html, type CSSResultGroup, type PropertyValues } from "lit";
import {
  DisplayListMirror,
  DisplayListSession,
  DrawPrimitive_Tags,
  ExcalidrawDocument,
  ItemBitmapCache,
  PathCommand_Tags,
  drawDisplayList,
  init,
  loadBundledFonts,
  loadSceneImages,
  type Bounds,
  type DisplayList,
  type DisplayListSessionLike,
  type ExcalidrawDocumentLike,
  type ItemTransform,
} from "excalidraw-crossbuild-web";

export type Theme = "light" | "dark";

/** Scene-space bounds of what a display list paints. */
export interface SceneBounds {
  minX: number;
  minY: number;
  maxX: number;
  maxY: number;
}

/** CSS pixels of margin around a fitted scene. */
export const FIT_PADDING = 24;
/** Upstream's zoom limits (`MIN_ZOOM`, `MAX_ZOOM`). */
export const MIN_ZOOM = 0.1;
export const MAX_ZOOM = 30;

/**
 * Scene-space bounds [minX, minY, maxX, maxY] of what a display list paints,
 * as `android/jvm-tests/.../RenderReferences.kt` `bounds()` computes them.
 * Text counts as its element's box, which `cx` and `cy` are the center of.
 * For framing, not for hit testing: curves count with their control points.
 */
export function displayListBounds(list: DisplayList): SceneBounds | undefined {
  let minX = Infinity;
  let minY = Infinity;
  let maxX = -Infinity;
  let maxY = -Infinity;
  const add = (t: ItemTransform, px: number, py: number): void => {
    const c = Math.cos(t.angle);
    const s = Math.sin(t.angle);
    const dx = px - t.cx;
    const dy = py - t.cy;
    const sx = t.x + t.cx + dx * c - dy * s;
    const sy = t.y + t.cy + dx * s + dy * c;
    if (sx < minX) minX = sx;
    if (sx > maxX) maxX = sx;
    if (sy < minY) minY = sy;
    if (sy > maxY) maxY = sy;
  };
  for (const item of list.items) {
    const t = item.transform;
    for (const p of item.primitives) {
      switch (p.tag) {
        case DrawPrimitive_Tags.Path:
          for (const cmd of p.inner.commands) {
            switch (cmd.tag) {
              case PathCommand_Tags.MoveTo:
              case PathCommand_Tags.LineTo:
                add(t, cmd.inner.x, cmd.inner.y);
                break;
              case PathCommand_Tags.CubicTo:
                add(t, cmd.inner.x1, cmd.inner.y1);
                add(t, cmd.inner.x2, cmd.inner.y2);
                add(t, cmd.inner.x, cmd.inner.y);
                break;
              case PathCommand_Tags.QuadTo:
                add(t, cmd.inner.x1, cmd.inner.y1);
                add(t, cmd.inner.x, cmd.inner.y);
                break;
              default:
                break; // Close
            }
          }
          break;
        case DrawPrimitive_Tags.Text:
          for (const x of [0, 2 * t.cx]) {
            for (const y of [0, 2 * t.cy]) add(t, x, y);
          }
          break;
        case DrawPrimitive_Tags.Image:
          add(t, p.inner.x, p.inner.y);
          add(t, p.inner.x + p.inner.width, p.inner.y + p.inner.height);
          break;
      }
    }
  }
  if (minX === Infinity) return undefined;
  return { minX, minY, maxX, maxY };
}

let loading: Promise<void> | undefined;

/** Initializes the WebAssembly module and the bundled fonts, once. */
export function ensureLoaded(): Promise<void> {
  if (!loading) {
    loading = init()
      .then(() => loadBundledFonts())
      .catch((e: unknown) => {
        loading = undefined;
        throw e;
      });
  }
  return loading;
}

export class ExcalidrawView extends LitElement {
  // Plain `static properties` (no decorators). Class fields below must not
  // be emitted with define semantics: tsconfig sets useDefineForClassFields
  // to false so Lit's accessors see the initial values.
  static properties = {
    doc: { attribute: false },
    src: { type: String },
    theme: { type: String, reflect: true },
    fit: { type: Boolean },
  };

  static styles: CSSResultGroup = css`
    :host {
      display: block;
      position: relative;
      overflow: hidden;
      width: 100%;
      height: 100%;
    }
    canvas {
      display: block;
      width: 100%;
      height: 100%;
    }
  `;

  /** The document to draw. Set it, or set `src`. */
  doc: ExcalidrawDocumentLike | undefined = undefined;
  /** URL of a `.excalidraw` file to fetch, parse and show. */
  src: string | undefined = undefined;
  /** Dark theme colors when "dark". */
  theme: Theme = "light";
  /** Zoom to fit the scene with padding, until the user pans or zooms. */
  fit = true;

  protected _zoom = 1;
  protected _scrollX = 0;
  protected _scrollY = 0;
  protected _loaded = false;
  protected _readyFired = false;
  protected _images: Map<string, ImageBitmap> | undefined = undefined;
  private _resizeObserver: ResizeObserver | undefined = undefined;
  /** The display-list session `draw` uses, for `_sessionDoc` in `_sessionDark`. */
  private _session: DisplayListSessionLike | undefined = undefined;
  private _sessionDoc: ExcalidrawDocumentLike | undefined = undefined;
  private _sessionDark = false;
  /** What `_session` sent, applied. */
  private _mirror = new DisplayListMirror();
  /** Bitmaps of the mirror's items. */
  private _bitmaps = new ItemBitmapCache();
  /** A zoom gesture is under way: draw bitmaps scaled (upstream's `shouldCacheIgnoreZoom`). */
  private _zooming = false;
  private _zoomingTimer: ReturnType<typeof setTimeout> | undefined = undefined;

  /** Zoom: 1 = 100%. Setting it turns `fit` off. */
  get zoom(): number {
    return this._zoom;
  }
  set zoom(z: number) {
    this.setView(z, this._scrollX, this._scrollY);
    this.fit = false;
  }

  /** Scene x at the canvas's left edge. Setting it turns `fit` off. */
  get scrollX(): number {
    return this._scrollX;
  }
  set scrollX(x: number) {
    this.setView(this._zoom, x, this._scrollY);
    this.fit = false;
  }

  /** Scene y at the canvas's top edge. Setting it turns `fit` off. */
  get scrollY(): number {
    return this._scrollY;
  }
  set scrollY(y: number) {
    this.setView(this._zoom, this._scrollX, y);
    this.fit = false;
  }

  /** Scene point to CSS pixels inside the canvas. */
  sceneToView(x: number, y: number): { x: number; y: number } {
    return {
      x: (x - this._scrollX) * this._zoom,
      y: (y - this._scrollY) * this._zoom,
    };
  }

  /** CSS pixels inside the canvas to a scene point. */
  viewToScene(x: number, y: number): { x: number; y: number } {
    return {
      x: x / this._zoom + this._scrollX,
      y: y / this._zoom + this._scrollY,
    };
  }

  /** Redraws now. Call after changing the document outside the view. */
  refresh(): void {
    this.draw();
  }

  /** Frames the scene (turns `fit` on). */
  zoomToFit(): void {
    this.fit = true;
    this.fitNow();
    this.refresh();
  }

  override connectedCallback(): void {
    super.connectedCallback();
    this._resizeObserver ??= new ResizeObserver(() => this.onResize());
    this._resizeObserver.observe(this);
  }

  override disconnectedCallback(): void {
    super.disconnectedCallback();
    this._resizeObserver?.disconnect();
    clearTimeout(this._zoomingTimer);
    this._zooming = false;
    // the session keeps its document alive: free it while not shown
    this.dropSession();
  }

  override render() {
    return html`<canvas></canvas>`;
  }

  protected override updated(changed: PropertyValues): void {
    if (changed.has("src") && this.src) {
      void this.loadSrc(this.src);
    }
    if (changed.has("doc")) {
      void this.adopt(this.doc);
    }
    if (changed.has("fit") && this.fit) {
      this.fitNow();
    }
    this.refresh();
  }

  /** The canvas element, once rendered. */
  protected get canvasEl(): HTMLCanvasElement | null {
    return this.renderRoot.querySelector("canvas");
  }

  /**
   * Paints on top of the display list, in scene coordinates (the context
   * already has the scene transform). The editor draws selection handles
   * here.
   */
  protected paintOverlay(_ctx: CanvasRenderingContext2D): void {}

  /**
   * Elements not to paint, e.g. the text being edited, which upstream's
   * renderer skips (`renderElement` for `appState.editingTextElement`)
   * while its editor shows it. Set a new set and `refresh()`.
   */
  protected hiddenElementIds: ReadonlySet<string> = new Set();

  /** Runs `fn`, reporting a thrown error as an `error` event. */
  protected guard<T>(fn: () => T): T | undefined {
    try {
      return fn();
    } catch (e) {
      this.emitError(e);
      return undefined;
    }
  }

  protected emitError(e: unknown): void {
    this.dispatchEvent(new CustomEvent("error", { detail: e }));
  }

  /** Sets zoom and scroll, pushes the zoom to the document, redraws. */
  protected setView(zoom: number, scrollX: number, scrollY: number): void {
    this._zoom = Math.min(MAX_ZOOM, Math.max(MIN_ZOOM, zoom));
    this._scrollX = scrollX;
    this._scrollY = scrollY;
    this.syncDocView();
    this.refresh();
  }

  /**
   * Marks a step of a zoom gesture (wheel or pinch): until 300 ms after the
   * last one, items are drawn from their bitmaps scaled rather than
   * rasterized again at every zoom, as upstream's
   * `resetShouldCacheIgnoreZoomDebounced`. Then the view redraws sharp.
   */
  protected zoomGestureStep(): void {
    this._zooming = true;
    clearTimeout(this._zoomingTimer);
    this._zoomingTimer = setTimeout(() => {
      this._zooming = false;
      this._zoomingTimer = undefined;
      this.refresh();
    }, 300);
  }

  /** Tells the document the viewport size and zoom. */
  protected syncDocView(): void {
    const doc = this.doc;
    const w = this.clientWidth;
    const h = this.clientHeight;
    if (!doc || w <= 0 || h <= 0) return;
    this.guard(() => doc.setViewportSize(w, h));
    this.guard(() => doc.setZoom(this._zoom));
  }

  /** Sets zoom and scroll so the scene's bounds fill the view with padding. */
  protected fitNow(): void {
    const w = this.clientWidth;
    const h = this.clientHeight;
    const doc = this.doc;
    // the whole scene: no viewport
    const bounds = doc
      ? displayListBounds(doc.displayList(this.theme === "dark", undefined))
      : undefined;
    if (!bounds || w <= 0 || h <= 0) {
      this._zoom = 1;
      this._scrollX = 0;
      this._scrollY = 0;
    } else {
      const bw = Math.max(bounds.maxX - bounds.minX, 1);
      const bh = Math.max(bounds.maxY - bounds.minY, 1);
      // Fit, but never enlarge a small scene beyond 100%.
      const zoom = Math.min(
        1,
        Math.max(MIN_ZOOM, Math.min((w - 2 * FIT_PADDING) / bw, (h - 2 * FIT_PADDING) / bh)),
      );
      this._zoom = zoom;
      this._scrollX = (bounds.minX + bounds.maxX) / 2 - w / (2 * zoom);
      this._scrollY = (bounds.minY + bounds.maxY) / 2 - h / (2 * zoom);
    }
    this.syncDocView();
  }

  private onResize(): void {
    if (this.fit) {
      this.fitNow();
    } else {
      this.syncDocView();
    }
    this.refresh();
  }

  /** Makes `doc` the document to draw, once the module is loaded. */
  private async adopt(doc: ExcalidrawDocumentLike | undefined): Promise<void> {
    try {
      await ensureLoaded();
    } catch (e) {
      this.emitError(e);
      return;
    }
    this._loaded = true;
    this._images = undefined;
    if (doc !== this.doc) return;
    if (this.fit) this.fitNow();
    else this.syncDocView();
    this.refresh();
    await this.loadImages();
  }

  /**
   * Decodes the document's images and redraws. It runs when `doc` is set;
   * call it after adding images to the document (`insertImages`, `paste`).
   */
  async loadImages(): Promise<void> {
    const doc = this.doc;
    if (!doc) return;
    try {
      await ensureLoaded();
      const images = await loadSceneImages(doc);
      if (doc === this.doc) {
        this._images = images;
        this.refresh();
      }
    } catch (e) {
      this.emitError(e);
    }
  }

  private async loadSrc(url: string): Promise<void> {
    try {
      await ensureLoaded();
      const res = await fetch(url);
      if (!res.ok) throw new Error(`fetching ${url}: HTTP ${res.status}`);
      const bytes = await res.arrayBuffer();
      if (url !== this.src) return; // superseded by a newer `src`
      this.doc = ExcalidrawDocument.open(bytes);
    } catch (e) {
      this.emitError(e);
    }
  }

  /** Sizes the backing store to the host element and device pixel ratio. */
  private sizeCanvas(canvas: HTMLCanvasElement): number {
    const dpr = window.devicePixelRatio || 1;
    const bw = Math.round(this.clientWidth * dpr);
    const bh = Math.round(this.clientHeight * dpr);
    if (canvas.width !== bw || canvas.height !== bh) {
      canvas.width = bw;
      canvas.height = bh;
    }
    return dpr;
  }

  /** The part of the scene the canvas shows, in scene coordinates. */
  protected visibleScene(): Bounds {
    const zoom = this._zoom;
    return {
      x1: this._scrollX,
      y1: this._scrollY,
      x2: this._scrollX + this.clientWidth / zoom,
      y2: this._scrollY + this.clientHeight / zoom,
    };
  }

  /**
   * The display list of the visible part of `doc` in `dark`, through the
   * view's session: made for this document and theme on first use (freeing
   * the previous one), then updated.
   */
  private visibleList(doc: ExcalidrawDocumentLike, dark: boolean): DisplayList {
    if (this._session === undefined || this._sessionDoc !== doc || this._sessionDark !== dark) {
      this.dropSession();
      this._session = doc.displayListSession(dark);
      this._sessionDoc = doc;
      this._sessionDark = dark;
    }
    try {
      // only what is on screen, so a large scene costs what is visible
      return this._mirror.apply(this._session.update(this.visibleScene()));
    } catch (e) {
      // the session and mirror may disagree now: start over next time
      this.dropSession();
      throw e;
    }
  }

  /** Frees the display-list session, if any, and forgets what it sent. */
  private dropSession(): void {
    const session = this._session;
    this._session = undefined;
    this._sessionDoc = undefined;
    this._mirror = new DisplayListMirror();
    this._bitmaps.clear();
    if (session && DisplayListSession.instanceOf(session)) session.uniffiDestroy();
  }

  /** Paints the background, the display list and the overlay. */
  protected draw(): void {
    if (!this._loaded) return;
    const canvas = this.canvasEl;
    if (!canvas) return;
    const ctx = canvas.getContext("2d");
    if (!ctx) return;
    const dpr = this.sizeCanvas(canvas);
    const doc = this.doc;
    if (!doc) this.dropSession();
    const visible = doc ? this.visibleList(doc, this.theme === "dark") : undefined;
    const hidden = this.hiddenElementIds;
    const list =
      visible && hidden.size > 0
        ? { ...visible, items: visible.items.filter((item) => !hidden.has(item.elementId)) }
        : visible;

    ctx.setTransform(1, 0, 0, 1, 0, 0);
    ctx.fillStyle = list?.backgroundColor ?? "#ffffff";
    ctx.fillRect(0, 0, canvas.width, canvas.height);

    const applySceneTransform = (): void => {
      const k = this._zoom * dpr;
      ctx.setTransform(k, 0, 0, k, -this._scrollX * k, -this._scrollY * k);
    };
    if (list) {
      applySceneTransform();
      const images = this._images;
      drawDisplayList(ctx, list, {
        background: false,
        images: (id) => images?.get(id),
        bitmaps: this._bitmaps,
        zooming: this._zooming,
        // frame names are sized in CSS px
        pixelRatio: dpr,
      });
    }
    applySceneTransform();
    this.paintOverlay(ctx);
    ctx.setTransform(1, 0, 0, 1, 0, 0);

    if (doc && !this._readyFired) {
      this._readyFired = true;
      this.dispatchEvent(new Event("ready"));
    }
  }
}
