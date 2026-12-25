/**
 * `<excalidraw-editor>`: `<excalidraw-view>` plus gestures. Pointer events
 * go to the document's `pointerDown` / `pointerMove` / `pointerUp` /
 * `pointerCancel` (the same gestures as the Android and iOS apps), and the
 * selection overlay and line-editor handles are drawn on top.
 *
 * Events: `change` after the document's elements change; `error` for a
 * thrown error; `edit-text` (cancelable) when a sticky note was drawn: the
 * editor opens its text editor on the note's label unless the event's
 * default is prevented (`detail: { elementId }`).
 *
 * Text is typed in a textarea over the canvas (`TextEditorController`):
 * double click (or double tap) text, a shape, or empty canvas, or click
 * with the "text" tool.
 */
import { css, type CSSResultGroup, type PropertyValues } from "lit";
import {
  FormFactor,
  PointerAction_Tags,
  PointerKind,
  SnapDirection,
  SnapLineKind,
  Tool,
  type FocusPointHandle,
  type PointerModifiers,
  type SnapLineRecord,
} from "excalidraw-crossbuild-web";
import { ExcalidrawView, MAX_ZOOM, MIN_ZOOM } from "./excalidraw-view.js";
import { TextEditorController } from "./text-editor.js";

export const TOOL_NAMES = [
  "selection",
  "lasso",
  "rectangle",
  "diamond",
  "ellipse",
  "arrow",
  "line",
  "freedraw",
  "sticky",
  "frame",
  "text",
] as const;
export type ToolName = (typeof TOOL_NAMES)[number];

const TOOL_BY_NAME: Record<ToolName, Tool> = {
  selection: Tool.Selection,
  lasso: Tool.Lasso,
  rectangle: Tool.Rectangle,
  diamond: Tool.Diamond,
  ellipse: Tool.Ellipse,
  arrow: Tool.Arrow,
  line: Tool.Line,
  freedraw: Tool.Freedraw,
  sticky: Tool.StickyNote,
  frame: Tool.Frame,
  // Not a core tool: the document keeps the selection tool while the
  // editor places text itself.
  text: Tool.Selection,
};

function nameOf(tool: Tool): ToolName {
  return TOOL_NAMES.find((name) => TOOL_BY_NAME[name] === tool) ?? "selection";
}

/** The fields of an image element the crop editor's overlay reads. */
type ImageElementJson = {
  type: string;
  x: number;
  y: number;
  width: number;
  height: number;
  angle?: number;
  fileId?: string | null;
  scale?: [number, number];
  crop?: { x: number; y: number; width: number; height: number; naturalWidth: number; naturalHeight: number } | null;
};

/** The web editor's selection color (`#6965db`). */
const ACCENT = "#6965db";

function pointerKindOf(pointerType: string): PointerKind {
  switch (pointerType) {
    case "touch":
      return PointerKind.Touch;
    case "pen":
      return PointerKind.Pen;
    default:
      return PointerKind.Mouse;
  }
}

function modifiersOf(e: MouseEvent): PointerModifiers {
  return { shift: e.shiftKey, ctrlOrCmd: e.ctrlKey || e.metaKey, alt: e.altKey };
}

/** upstream's `RESIZE_CURSORS` (resizeTest.ts), clockwise from "ns". */
const RESIZE_CURSORS = ["ns", "nesw", "ew", "nwse"];

/**
 * upstream's `getCursorForResizingElement` (resizeTest.ts): the CSS cursor
 * for a transform handle, turned with the element (when one is selected)
 * and swapped for a flipped one.
 */
export function resizeCursor(
  handle: string,
  element: { width?: number; height?: number; angle?: number } | null,
): string {
  const swap =
    element != null && Math.sign(element.height ?? 0) * Math.sign(element.width ?? 0) === -1;
  let cursor: string | undefined;
  switch (handle) {
    case "n":
    case "s":
      cursor = "ns";
      break;
    case "w":
    case "e":
      cursor = "ew";
      break;
    case "nw":
    case "se":
      cursor = swap ? "nesw" : "nwse";
      break;
    case "ne":
    case "sw":
      cursor = swap ? "nwse" : "nesw";
      break;
    case "rotation":
      return "grab";
  }
  if (cursor && element) {
    // rotateResizeCursor
    const index = RESIZE_CURSORS.indexOf(cursor);
    if (index >= 0) {
      const a = Math.round((element.angle ?? 0) / (Math.PI / 4));
      cursor = RESIZE_CURSORS[(index + a) % RESIZE_CURSORS.length];
    }
  }
  return cursor ? `${cursor}-resize` : "";
}

export class ExcalidrawEditor extends ExcalidrawView {
  static properties = {
    ...ExcalidrawView.properties,
    tool: { type: String, reflect: true },
    toolLocked: { type: Boolean, attribute: "tool-locked" },
  };

  static styles: CSSResultGroup = [
    ExcalidrawView.styles,
    css`
      canvas {
        touch-action: none;
      }
    `,
  ];

  /** The active tool. Drawing ends back at "selection" unless locked. */
  tool: ToolName = "selection";
  /** Keeps `tool` after each drawing. */
  toolLocked = false;

  private _pointerId: number | undefined = undefined;
  private _pointerKind: PointerKind = PointerKind.Mouse;
  /** The elements' JSON before the gesture in progress, to detect edits. */
  private _before: string | undefined = undefined;
  /** The scene point of the gesture's last pointer event. */
  private _lastPoint: { x: number; y: number } | undefined = undefined;
  /** Touch pointers down, by id: client coordinates. */
  private _touches = new Map<number, { x: number; y: number }>();
  /** A two-finger pan and zoom, from the second finger down to the last up. */
  private _pinch:
    | { lastCenter: { x: number; y: number }; initialDistance: number; initialZoom: number }
    | undefined = undefined;

  /** Pointer and key events are on the canvas and host; attached once. */
  private _listening = false;

  /** The textarea over the canvas where text is typed. */
  private _text: TextEditorController = ((editor: ExcalidrawEditor) =>
    new TextEditorController({
    get doc() {
      return editor.doc;
    },
    get root() {
      return editor.renderRoot;
    },
    get zoom() {
      return editor.zoom;
    },
    sceneToView: (x, y) => this.sceneToView(x, y),
    canvasOffset: () => {
      const canvas = this.canvasEl;
      return { left: canvas?.offsetLeft ?? 0, top: canvas?.offsetTop ?? 0 };
    },
    setHidden: (ids) => {
      this.hiddenElementIds = ids;
    },
    guard: (fn) => this.guard(fn),
    changed: () => this.dispatchEvent(new Event("change")),
    refresh: () => this.refresh(),
    focus: () => this.focus(),
  }))(this);
  /** The pointer of a click with the text tool. */
  private _textPointer: number | undefined = undefined;
  /** The last touch tap (time, client point), for a double tap. */
  private _lastTap: { time: number; x: number; y: number } | undefined = undefined;

  /** The text editor's controller (for tests and apps). */
  get textEditor(): TextEditorController {
    return this._text;
  }

  override refresh(): void {
    super.refresh();
    this._text?.layout();
  }

  protected override firstUpdated(): void {
    if (!this.hasAttribute("tabindex")) this.tabIndex = 0;
    const canvas = this.canvasEl;
    if (canvas && !this._listening) {
      this._listening = true;
      canvas.addEventListener("pointerdown", this.onPointerDown);
      canvas.addEventListener("pointermove", this.onPointerMove);
      canvas.addEventListener("pointerup", this.onPointerUp);
      canvas.addEventListener("pointercancel", this.onPointerCancel);
      canvas.addEventListener("wheel", this.onWheel, { passive: false });
      canvas.addEventListener("dblclick", this.onDoubleClick);
      this.addEventListener("keydown", this.onKeyDown);
    }
  }

  protected override updated(changed: PropertyValues): void {
    if (changed.has("doc")) {
      this._formFactor = undefined;
      // The text editor closes, committing to the document it edits.
      this._text.commit();
    }
    if (changed.has("tool") || changed.has("toolLocked") || changed.has("doc")) {
      this.applyTool();
    }
    super.updated(changed);
  }

  /**
   * Also tells the document the form factor: upstream's `getFormFactor`
   * from the editor's size (phone below 600 px, or a landscape phone; a
   * tablet up to 1180 px), but desktop where the primary pointer is fine
   * (a mouse): the core's form factor also sets whether this is a touch
   * screen (a tap with the line tool draws a fixed-length line), which
   * upstream's web editor assumes only after a touch or pen pointer.
   * The core still switches to touch at the first touch or pen pointer.
   */
  protected override syncDocView(): void {
    super.syncDocView();
    const doc = this.doc;
    const w = this.clientWidth;
    const h = this.clientHeight;
    if (!doc || w <= 0 || h <= 0) return;
    const coarse = typeof matchMedia === "function" && matchMedia("(pointer: coarse)").matches;
    let form = FormFactor.Desktop;
    if (coarse) {
      if (w <= 599 || (h < 500 && w < 1000)) form = FormFactor.Phone;
      else if (Math.min(w, h) >= 600 && Math.max(w, h) <= 1180) form = FormFactor.Tablet;
    }
    if (form !== this._formFactor) {
      this._formFactor = form;
      this.guard(() => doc.setFormFactor(form));
    }
  }

  /** The form factor last given to the document. */
  private _formFactor: FormFactor | undefined = undefined;

  /** Makes the tool the document's active tool. */
  private applyTool(): void {
    const doc = this.doc;
    if (!doc) return;
    this.guard(() => doc.setActiveTool(TOOL_BY_NAME[this.tool], this.toolLocked));
  }

  /** Paints the selection borders, transform handles and line handles. */
  protected override paintOverlay(ctx: CanvasRenderingContext2D): void {
    const doc = this.doc;
    if (!doc) return;
    const z = this._zoom;
    ctx.save();
    ctx.strokeStyle = ACCENT;
    ctx.fillStyle = "#ffffff";
    ctx.lineWidth = 1 / z;

    const cropping = doc.croppingElementId();
    if (cropping !== undefined && !doc.isCropping()) this.paintUncropped(ctx, cropping);

    const overlay = doc.selectionOverlay(this._pointerKind);
    for (const b of overlay.borders) {
      ctx.save();
      ctx.translate(b.cx, b.cy);
      ctx.rotate(b.angle);
      ctx.translate(-b.cx, -b.cy);
      ctx.setLineDash(b.dashed ? [8 / z, 4 / z] : []);
      // in the crop editor, the border hugs the image (interactiveScene.ts)
      const p = cropping !== undefined ? 0 : b.padding;
      ctx.strokeRect(b.x1 - p, b.y1 - p, b.x2 - b.x1 + 2 * p, b.y2 - b.y1 + 2 * p);
      ctx.restore();
    }
    ctx.setLineDash([]);
    const multi = overlay.multiSelectionBox;
    if (multi) {
      const p = multi.padding;
      ctx.setLineDash([2 / z]);
      ctx.strokeRect(multi.x1 - p, multi.y1 - p, multi.x2 - multi.x1 + 2 * p, multi.y2 - multi.y1 + 2 * p);
      ctx.setLineDash([]);
    }
    // upstream's renderTransformHandles (interactiveScene.ts): the rotation
    // handle is a circle, the others rounded squares (`roundRect`, so not
    // rotated with the selection), filled white and stroked
    // in the crop editor, crop marks replace the transform handles
    for (const h of cropping !== undefined ? [] : overlay.handles) {
      ctx.fillStyle = "#ffffff";
      ctx.beginPath();
      if (h.handle === "rotation") {
        ctx.arc(h.x + h.width / 2, h.y + h.height / 2, h.width / 2, 0, Math.PI * 2);
      } else {
        ctx.roundRect(h.x, h.y, h.width, h.height, 2 / z);
      }
      ctx.fill();
      ctx.stroke();
    }

    if (cropping !== undefined && !doc.isCropping()) this.paintCropHandles(ctx, cropping);
    this.paintFocusPoints(ctx, overlay.focusPoints);
    this.paintSnapLines(ctx, doc.snapLines());
    this.paintLasso(ctx, doc.lassoPath());

    const lines = doc.lineEditorHandles();
    if (lines) {
      for (const p of lines.handles) {
        ctx.beginPath();
        ctx.arc(p.x, p.y, p.radius, 0, 2 * Math.PI);
        if (p.midpoint) {
          ctx.fillStyle = "rgba(177, 151, 252, 0.7)";
          ctx.fill();
        } else {
          ctx.fillStyle = p.selected ? ACCENT : "#ffffff";
          ctx.fill();
          ctx.stroke();
        }
      }
      if (lines.highlightX !== undefined && lines.highlightY !== undefined) {
        ctx.beginPath();
        ctx.arc(lines.highlightX, lines.highlightY, 10 / z, 0, 2 * Math.PI);
        ctx.fillStyle = "rgba(105, 101, 219, 0.4)";
        ctx.fill();
      }
    }
    ctx.restore();
  }

  /**
   * The lasso trail while a lasso is drawn: upstream's `LassoTrail`
   * (lasso/index.ts) on an `AnimatedTrail` (animatedTrail.ts), stroked in
   * the selection color with dashes "7 7" and filled with the selection
   * color at alpha 0.05, 1 px wide on screen.
   *
   * DEVIATION: upstream draws a perfect-freehand outline (streamline 0.4,
   * tapered by `sizeMapping`) as an SVG path whose dashes march (the
   * `stroke-dashoffset` animation); here the path is the core's points as a
   * static dashed polyline, and the fill is the loop it encloses.
   */
  private paintLasso(ctx: CanvasRenderingContext2D, path: readonly { x: number; y: number }[] | undefined): void {
    if (!path || path.length < 2) return;
    const z = this._zoom;
    ctx.save();
    ctx.beginPath();
    ctx.moveTo(path[0].x, path[0].y);
    for (let i = 1; i < path.length; i++) ctx.lineTo(path[i].x, path[i].y);
    ctx.fillStyle = "rgba(105, 101, 219, 0.05)";
    ctx.fill();
    ctx.strokeStyle = ACCENT;
    ctx.lineWidth = 1 / z;
    ctx.setLineDash([7 / z, 7 / z]);
    ctx.lineDashOffset = 10 / z;
    ctx.stroke();
    ctx.restore();
  }

  /**
   * The snap lines of the drag in progress: upstream's `renderSnaps`
   * (renderer/renderSnaps.ts), `#ff6b6b` (`#ff9090` dark), `1 / zoom` wide.
   * Points: a line through them and a cross at each; gap: an "equal gap"
   * mark (end ticks, the line, two middle ticks); pointer: a cross and a line.
   */
  private paintSnapLines(ctx: CanvasRenderingContext2D, lines: readonly SnapLineRecord[]): void {
    if (lines.length === 0) return;
    const z = this._zoom;
    ctx.save();
    ctx.setLineDash([]);
    ctx.lineWidth = 1 / z;
    ctx.strokeStyle = this.theme === "dark" ? "#ff9090" : "#ff6b6b";
    const line = (ax: number, ay: number, bx: number, by: number): void => {
      ctx.beginPath();
      ctx.moveTo(ax, ay);
      ctx.lineTo(bx, by);
      ctx.stroke();
    };
    const cross = (x: number, y: number): void => {
      const s = 2 / z;
      line(x - s, y - s, x + s, y + s);
      line(x + s, y - s, x - s, y + s);
    };
    for (const l of lines) {
      const pts = l.points;
      if (pts.length === 0) continue;
      if (l.kind === SnapLineKind.Points) {
        if (pts.length > 1) line(pts[0].x, pts[0].y, pts[pts.length - 1].x, pts[pts.length - 1].y);
        for (const p of pts) cross(p.x, p.y);
      } else if (l.kind === SnapLineKind.Pointer) {
        cross(pts[0].x, pts[0].y);
        if (pts.length > 1) line(pts[0].x, pts[0].y, pts[1].x, pts[1].y);
      } else if (pts.length > 1) {
        // renderGapSnapLine
        const [from, to] = [pts[0], pts[1]];
        const full = 8 / z;
        const half = full / 2;
        const quarter = full / 4;
        if (l.direction === SnapDirection.Horizontal) {
          const midX = (from.x + to.x) / 2;
          line(from.x, from.y - full, from.x, from.y + full);
          line(midX - quarter, from.y - half, midX - quarter, from.y + half);
          line(midX + quarter, from.y - half, midX + quarter, from.y + half);
          line(to.x, to.y - full, to.x, to.y + full);
          line(from.x, from.y, to.x, to.y);
        } else {
          const midY = (from.y + to.y) / 2;
          line(from.x - full, from.y, from.x + full, from.y);
          line(from.x - half, midY - quarter, from.x + half, midY - quarter);
          line(from.x - half, midY + quarter, from.x + half, midY + quarter);
          line(to.x - full, to.y, to.x + full, to.y);
          line(from.x, from.y, to.x, to.y);
        }
      }
    }
    ctx.restore();
  }

  /**
   * The focus point handles of a selected bound arrow: upstream's
   * `renderFocusPointIndicator` (renderer/interactiveScene.ts), as the
   * core's `FocusPointHandle` describes it.
   */
  private paintFocusPoints(ctx: CanvasRenderingContext2D, points: readonly FocusPointHandle[]): void {
    if (points.length === 0) return;
    const z = this._zoom;
    ctx.save();
    for (const f of points) {
      if (f.highlighted) {
        ctx.beginPath();
        ctx.arc(f.x, f.y, 10 / z, 0, 2 * Math.PI); // POINT_HANDLE_SIZE
        ctx.fillStyle = "rgba(105, 101, 219, 0.4)";
        ctx.fill();
      }
      ctx.strokeStyle = "rgba(134, 131, 226, 0.6)";
      ctx.lineWidth = 1 / z;
      ctx.setLineDash([4 / z, 4 / z]);
      ctx.beginPath();
      ctx.moveTo(f.arrowX, f.arrowY);
      ctx.lineTo(f.x, f.y);
      ctx.stroke();
      ctx.setLineDash([]);
      ctx.beginPath();
      ctx.arc(f.x, f.y, f.radius, 0, 2 * Math.PI);
      ctx.fillStyle = f.hovered ? "rgba(134, 131, 226, 0.9)" : "rgba(255, 255, 255, 0.9)";
      ctx.fill();
      ctx.stroke();
    }
    ctx.restore();
  }

  /** The image element `id` as JSON, if it is one. */
  private imageElement(id: string): ImageElementJson | undefined {
    const json = this.doc?.elementJson(id);
    const el = json ? (JSON.parse(json) as ImageElementJson) : undefined;
    return el?.type === "image" ? el : undefined;
  }

  /**
   * In the crop editor, a cropped image's whole picture at 10% opacity
   * under the crop: upstream's `getUncroppedImageElement` drawn at
   * `globalAlpha = 0.1` (renderElement.ts). Drawn in the element's frame
   * (rotated about its center, flipped by `scale`), where the uncropped
   * image's top left is the crop's offset, scaled, up and left of the
   * element's. Nothing until the file's bitmap is loaded.
   */
  private paintUncropped(ctx: CanvasRenderingContext2D, id: string): void {
    const el = this.imageElement(id);
    const crop = el?.crop;
    if (!el || !crop || !el.fileId || crop.width <= 0 || crop.height <= 0) return;
    const bitmap = this._images?.get(el.fileId);
    if (!bitmap) return;
    const w = (el.width * crop.naturalWidth) / crop.width;
    const h = (el.height * crop.naturalHeight) / crop.height;
    const cx = el.x + el.width / 2;
    const cy = el.y + el.height / 2;
    ctx.save();
    ctx.globalAlpha = 0.1;
    ctx.translate(cx, cy);
    ctx.rotate(el.angle ?? 0);
    ctx.scale(el.scale?.[0] ?? 1, el.scale?.[1] ?? 1);
    ctx.drawImage(
      bitmap,
      -el.width / 2 - (crop.x * w) / crop.naturalWidth,
      -el.height / 2 - (crop.y * h) / crop.naturalHeight,
      w,
      h,
    );
    ctx.restore();
  }

  /**
   * The crop editor's marks: upstream's `renderCropHandles`
   * (interactiveScene.ts), an "L" at each corner of the image, 20 px long
   * and 3 px wide on screen, outside the corner by half the width, in the
   * selection color, rotated with the element.
   */
  private paintCropHandles(ctx: CanvasRenderingContext2D, id: string): void {
    const el = this.imageElement(id);
    if (!el) return;
    const z = this._zoom;
    const lw = 3 / z;
    const len = 20 / z;
    const hw = el.width / 2;
    const hh = el.height / 2;
    ctx.save();
    ctx.translate(el.x + hw, el.y + hh);
    ctx.rotate(el.angle ?? 0);
    ctx.strokeStyle = ACCENT;
    ctx.lineWidth = lw;
    ctx.setLineDash([]);
    for (const [sx, sy] of [
      [-1, -1],
      [1, -1],
      [1, 1],
      [-1, 1],
    ]) {
      const x = sx * (hw + lw / 2);
      const y = sy * (hh + lw / 2);
      ctx.beginPath();
      ctx.moveTo(x, y - sy * len);
      ctx.lineTo(x, y);
      ctx.lineTo(x - sx * len, y);
      ctx.stroke();
    }
    ctx.restore();
  }

  /** The scene point under a pointer or wheel event. */
  private scenePoint(e: MouseEvent): { x: number; y: number } {
    const rect = this.canvasEl?.getBoundingClientRect();
    const vx = e.clientX - (rect?.left ?? 0);
    const vy = e.clientY - (rect?.top ?? 0);
    return this.viewToScene(vx, vy);
  }

  /** Runs an edit, and fires `change` if the elements' JSON changed. */
  private edit(run: () => unknown): void {
    const doc = this.doc;
    if (!doc) return;
    const before = doc.elementsJson(true);
    this.guard(run);
    if (doc.elementsJson(true) !== before) {
      this.dispatchEvent(new Event("change"));
    }
    this.refresh();
  }

  private onPointerDown = (e: PointerEvent): void => {
    const doc = this.doc;
    if (!doc || e.button !== 0) return;
    // A press outside the textarea ends the text editing first.
    this._text.commit();
    this.focus();
    try {
      this.canvasEl?.setPointerCapture(e.pointerId);
    } catch {
      // not an active pointer (a synthetic event): no capture
    }
    if (e.pointerType === "touch") {
      this._touches.set(e.pointerId, { x: e.clientX, y: e.clientY });
      if (this._touches.size >= 2) {
        this.startPinch(e);
        return;
      }
    }
    if (this.tool === "text" && this._touches.size <= 1) {
      // The text tool's click is not forwarded to the document.
      this._textPointer = e.pointerId;
      return;
    }
    this._pointerId = e.pointerId;
    this._lastPoint = this.scenePoint(e);
    this._pointerKind = pointerKindOf(e.pointerType);
    const { x, y } = this.scenePoint(e);
    this._before = doc.elementsJson(true);
    this.guard(() => doc.pointerDown(x, y, this._pointerKind, modifiersOf(e), e.pressure));
    this.refresh();
  };

  private onPointerMove = (e: PointerEvent): void => {
    const doc = this.doc;
    if (!doc) return;
    if (this._touches.has(e.pointerId)) {
      this._touches.set(e.pointerId, { x: e.clientX, y: e.clientY });
      if (this._pinch) {
        this.movePinch();
        return;
      }
    }
    if (e.pointerId !== this._pointerId) {
      if (this._pointerId === undefined && e.pointerType !== "touch") this.hover(e);
      return;
    }
    const { x, y } = (this._lastPoint = this.scenePoint(e));
    this.guard(() => doc.pointerMove(x, y, modifiersOf(e), e.pressure));
    this.refresh();
  };

  private onPointerUp = (e: PointerEvent): void => {
    const wasPinch = this._pinch !== undefined;
    this.releaseTouch(e);
    const doc = this.doc;
    if (doc && e.pointerId === this._textPointer) {
      this._textPointer = undefined;
      if (wasPinch) return;
      // upstream's text tool: a click starts a text there; the tool then
      // returns to selection unless locked.
      const { x, y } = this.scenePoint(e);
      if (!this.toolLocked) this.tool = "selection";
      this._text.startNewText(x, y);
      return;
    }
    if (!doc || e.pointerId !== this._pointerId) return;
    this._pointerId = undefined;
    const { x, y } = this.scenePoint(e);
    const result = this.guard(() => doc.pointerUp(x, y, modifiersOf(e)));
    let editLabel: string | undefined;
    if (result) {
      const next = nameOf(result.activeTool.tool);
      if (next !== this.tool) this.tool = next;
      if (result.editTextInContainer !== undefined) {
        const event = new CustomEvent("edit-text", {
          detail: { elementId: result.editTextInContainer },
          cancelable: true,
        });
        this.dispatchEvent(event);
        if (!event.defaultPrevented) editLabel = result.editTextInContainer;
      }
    }
    this.finishGesture();
    if (editLabel !== undefined) {
      this._text.editLabel(editLabel);
    } else if (e.pointerType === "touch" && this.tool === "selection") {
      // A double tap: two taps within 300 ms and 30 px.
      const last = this._lastTap;
      const now = e.timeStamp;
      if (last && now - last.time < 300 && Math.hypot(e.clientX - last.x, e.clientY - last.y) < 30) {
        this._lastTap = undefined;
        this.doubleClickAt(e);
      } else {
        this._lastTap = { time: now, x: e.clientX, y: e.clientY };
      }
    }
  };

  private onDoubleClick = (e: MouseEvent): void => {
    if (this.tool !== "selection") return;
    this.doubleClickAt(e);
  };

  /**
   * upstream's `handleCanvasDoubleClick`, in the core (`doubleTap`): it
   * opens a line editor or enters a group itself, and says which text to
   * edit: an existing one, a new label for a shape, or a new text.
   */
  private doubleClickAt(e: MouseEvent): void {
    const doc = this.doc;
    if (!doc) return;
    const { x, y } = this.scenePoint(e);
    const before = doc.elementsJson(true);
    const outcome = this.guard(() => doc.doubleTap(x, y, modifiersOf(e)));
    if (doc.elementsJson(true) !== before) this.dispatchEvent(new Event("change"));
    const target = outcome?.editText;
    if (target === undefined) {
      this.refresh();
      return;
    }
    if (target.textId !== undefined) this._text.editText(target.textId);
    else if (target.containerId !== undefined) this._text.editLabel(target.containerId);
    else this._text.startNewText(target.x, target.y);
  }

  private onPointerCancel = (e: PointerEvent): void => {
    this.releaseTouch(e);
    const doc = this.doc;
    if (!doc || e.pointerId !== this._pointerId) return;
    this._pointerId = undefined;
    const { x, y } = this.scenePoint(e);
    this.guard(() => doc.pointerCancel(x, y));
    this.finishGesture();
  };

  /**
   * A second finger went down: upstream's `updateGestureOnPointerDown`. The
   * first finger's gesture ends where it is: a drawing as the core ends it
   * for a second pointer down (nothing is drawn), a selection gesture as a
   * cancel. From then on the two fingers pan and zoom the view, and nothing
   * reaches the document until every finger is up.
   */
  private startPinch(e: PointerEvent): void {
    const doc = this.doc;
    const first = this._pointerId;
    if (doc && first !== undefined && this._touches.size === 2) {
      this._pointerId = undefined;
      const { x, y } = this.scenePoint(e);
      if (this.tool !== "selection" && this.tool !== "lasso") {
        this.guard(() => doc.pointerDown(x, y, PointerKind.Touch, modifiersOf(e), e.pressure));
      }
      const last = this._lastPoint ?? { x, y };
      this.guard(() => doc.pointerCancel(last.x, last.y));
      const next = this.guard(() => nameOf(doc.activeTool().tool));
      if (next !== undefined && next !== this.tool) this.tool = next;
      this.finishGesture();
    }
    if (this._touches.size !== 2) return;
    const [a, b] = [...this._touches.values()];
    this._pinch = {
      lastCenter: { x: (a.x + b.x) / 2, y: (a.y + b.y) / 2 },
      initialDistance: Math.hypot(a.x - b.x, a.y - b.y),
      initialZoom: this._zoom,
    };
  }

  /**
   * Two fingers moved: upstream's `updateMultiTouchGesture`. The zoom is the
   * starting zoom times the change in the fingers' distance, about their
   * center, and the scene point under the center follows it.
   * Upstream pans by twice the center's movement ("a magic number"); here
   * the scene stays under the fingers.
   */
  private movePinch(): void {
    const pinch = this._pinch;
    if (!pinch || this._touches.size !== 2) return;
    const [a, b] = [...this._touches.values()];
    const center = { x: (a.x + b.x) / 2, y: (a.y + b.y) / 2 };
    const distance = Math.hypot(a.x - b.x, a.y - b.y);
    const rect = this.canvasEl?.getBoundingClientRect();
    const left = rect?.left ?? 0;
    const top = rect?.top ?? 0;
    const anchor = this.viewToScene(pinch.lastCenter.x - left, pinch.lastCenter.y - top);
    pinch.lastCenter = center;
    const zoom =
      pinch.initialDistance > 0
        ? Math.min(MAX_ZOOM, Math.max(MIN_ZOOM, (pinch.initialZoom * distance) / pinch.initialDistance))
        : this._zoom;
    this.zoomGestureStep();
    this.setView(zoom, anchor.x - (center.x - left) / zoom, anchor.y - (center.y - top) / zoom);
    this.fit = false;
  }

  /** A touch ended; the pinch ends with the last finger. */
  private releaseTouch(e: PointerEvent): void {
    if (!this._touches.delete(e.pointerId)) return;
    if (this._touches.size === 0) this._pinch = undefined;
  }

  /**
   * A mouse or pen moved with no button down: the line being placed point
   * by point follows it, the line editor highlights the point under it
   * (both in the core's `pointerMove`), and the cursor shows what a press
   * would do.
   */
  private hover(e: PointerEvent): void {
    const doc = this.doc;
    if (!doc) return;
    const { x, y } = this.scenePoint(e);
    if (doc.isPlacingPoints() || doc.lineEditor() !== undefined) {
      this.guard(() => doc.pointerMove(x, y, modifiersOf(e), 0.5));
      this.refresh();
    }
    const canvas = this.canvasEl;
    if (canvas) canvas.style.cursor = this.guard(() => this.cursorAt(x, y, pointerKindOf(e.pointerType))) ?? "";
  }

  /**
   * The cursor for a press at scene point (x, y), as upstream's
   * `handleCanvasPointerMove` sets it: a crosshair for drawing tools; with
   * the selection tool, a resize cursor on a transform handle
   * (`getCursorForResizingElement`), "grab" on the rotation handle, a
   * pointer on a line editor's point, "move" over an element.
   */
  private cursorAt(x: number, y: number, kind: PointerKind): string {
    const doc = this.doc;
    if (!doc) return "";
    if (this.tool !== "selection") return "crosshair";
    const handle = doc.transformHandleAt(x, y, kind);
    if (handle !== undefined) {
      const ids = doc.selection().elementIds;
      const el = ids.length === 1 ? JSON.parse(doc.elementJson(ids[0]) ?? "null") : null;
      return resizeCursor(handle, el);
    }
    const lines = doc.lineEditorHandles();
    if (lines?.highlightX !== undefined) return "pointer";
    return doc.elementAt(x, y) !== undefined ? "move" : "";
  }

  /** Fires `change` if the gesture edited elements. */
  private finishGesture(): void {
    const doc = this.doc;
    const before = this._before;
    this._before = undefined;
    if (doc && before !== undefined && doc.elementsJson(true) !== before) {
      this.dispatchEvent(new Event("change"));
    }
    this.refresh();
  }

  private onWheel = (e: WheelEvent): void => {
    if (!this.doc) return;
    e.preventDefault();
    const rect = this.canvasEl?.getBoundingClientRect();
    const vx = e.clientX - (rect?.left ?? 0);
    const vy = e.clientY - (rect?.top ?? 0);
    const unit = e.deltaMode === 1 ? 16 : 1;
    const dx = e.deltaX * unit;
    const dy = e.deltaY * unit;
    if (e.ctrlKey) {
      // Zoom about the pointer: the scene point under it stays put.
      const anchor = this.viewToScene(vx, vy);
      const zoom = this._zoom * Math.exp(-dy * 0.002);
      const clamped = Math.min(MAX_ZOOM, Math.max(MIN_ZOOM, zoom));
      this.zoomGestureStep();
      this.setView(clamped, anchor.x - vx / clamped, anchor.y - vy / clamped);
    } else {
      // Pan.
      this.setView(this._zoom, this._scrollX + dx / this._zoom, this._scrollY + dy / this._zoom);
    }
    this.fit = false;
  };

  private onKeyDown = (e: KeyboardEvent): void => {
    if (!this.doc) return;
    // Typing in the text editor's textarea is not a shortcut.
    if (e.composedPath()[0] instanceof HTMLTextAreaElement) return;
    const mod = e.ctrlKey || e.metaKey;
    const key = e.key.toLowerCase();
    let handled = true;
    if (mod && key === "z" && !e.shiftKey) {
      this.edit(() => this.doc?.undo());
    } else if (mod && ((key === "z" && e.shiftKey) || (key === "y" && e.ctrlKey))) {
      this.edit(() => this.doc?.redo());
    } else if ((e.key === "Enter" || e.key === "Escape") && this.doc.croppingElementId() !== undefined) {
      // upstream's App.onKeyDown: Enter or Escape closes the crop editor
      this.edit(() => this.doc?.finishImageCropping());
    } else if (e.key === "Enter" && !mod && !e.shiftKey && !e.altKey && this.isLoneImageSelected()) {
      // Enter on a lone selected image opens the crop editor
      this.edit(() => this.doc?.startImageCropping(undefined));
    } else if (e.key === "Delete" || e.key === "Backspace") {
      this.edit(() => this.doc?.deleteElements(undefined));
    } else {
      handled = false;
    }
    if (handled) e.preventDefault();
  };

  /** Whether the selection is one image. */
  private isLoneImageSelected(): boolean {
    const ids = this.doc?.selection().elementIds ?? [];
    return ids.length === 1 && this.imageElement(ids[0]) !== undefined;
  }

  /** The document as JSON (`doc.toJson(false)`): deleted elements omitted. */
  toJson(): string {
    if (!this.doc) throw new Error("excalidraw-editor has no document");
    return this.doc.toJson(false);
  }
}
