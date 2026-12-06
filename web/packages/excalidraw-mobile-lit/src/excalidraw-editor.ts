/**
 * `<excalidraw-editor>`: `<excalidraw-view>` plus gestures. Pointer events
 * go to the document's `pointerDown` / `pointerMove` / `pointerUp` /
 * `pointerCancel` (the same gestures as the Android and iOS apps), and the
 * selection overlay and line-editor handles are drawn on top.
 *
 * Events: `change` after the document's elements change; `error` for a
 * thrown error; `edit-text` when a sticky note was drawn and the app should
 * open its text editor (`detail: { elementId }`).
 */
import { css, type CSSResultGroup, type PropertyValues } from "lit";
import {
  PointerAction_Tags,
  PointerKind,
  Tool,
  type PointerModifiers,
} from "excalidraw-mobile";
import { ExcalidrawView, MAX_ZOOM, MIN_ZOOM } from "./excalidraw-view.js";

export const TOOL_NAMES = [
  "selection",
  "rectangle",
  "diamond",
  "ellipse",
  "arrow",
  "line",
  "freedraw",
  "sticky",
  "frame",
] as const;
export type ToolName = (typeof TOOL_NAMES)[number];

const TOOL_BY_NAME: Record<ToolName, Tool> = {
  selection: Tool.Selection,
  rectangle: Tool.Rectangle,
  diamond: Tool.Diamond,
  ellipse: Tool.Ellipse,
  arrow: Tool.Arrow,
  line: Tool.Line,
  freedraw: Tool.Freedraw,
  sticky: Tool.StickyNote,
  frame: Tool.Frame,
};

function nameOf(tool: Tool): ToolName {
  return TOOL_NAMES.find((name) => TOOL_BY_NAME[name] === tool) ?? "selection";
}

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

  /** Pointer and key events are on the canvas and host; attached once. */
  private _listening = false;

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
      this.addEventListener("keydown", this.onKeyDown);
    }
  }

  protected override updated(changed: PropertyValues): void {
    if (changed.has("tool") || changed.has("toolLocked") || changed.has("doc")) {
      this.applyTool();
    }
    super.updated(changed);
  }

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

    const overlay = doc.selectionOverlay(this._pointerKind);
    for (const b of overlay.borders) {
      ctx.save();
      ctx.translate(b.cx, b.cy);
      ctx.rotate(b.angle);
      ctx.translate(-b.cx, -b.cy);
      ctx.setLineDash(b.dashed ? [8 / z, 4 / z] : []);
      const p = b.padding;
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
    for (const h of overlay.handles) {
      ctx.fillStyle = "#ffffff";
      ctx.fillRect(h.x, h.y, h.width, h.height);
      ctx.strokeRect(h.x, h.y, h.width, h.height);
    }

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
    this.focus();
    this.canvasEl?.setPointerCapture(e.pointerId);
    this._pointerId = e.pointerId;
    this._pointerKind = pointerKindOf(e.pointerType);
    const { x, y } = this.scenePoint(e);
    this._before = doc.elementsJson(true);
    this.guard(() => doc.pointerDown(x, y, this._pointerKind, modifiersOf(e), e.pressure));
    this.refresh();
  };

  private onPointerMove = (e: PointerEvent): void => {
    const doc = this.doc;
    if (!doc || e.pointerId !== this._pointerId) return;
    const { x, y } = this.scenePoint(e);
    this.guard(() => doc.pointerMove(x, y, modifiersOf(e), e.pressure));
    this.refresh();
  };

  private onPointerUp = (e: PointerEvent): void => {
    const doc = this.doc;
    if (!doc || e.pointerId !== this._pointerId) return;
    this._pointerId = undefined;
    const { x, y } = this.scenePoint(e);
    const result = this.guard(() => doc.pointerUp(x, y, modifiersOf(e)));
    if (result) {
      const next = nameOf(result.activeTool.tool);
      if (next !== this.tool) this.tool = next;
      if (result.editTextInContainer !== undefined) {
        this.dispatchEvent(
          new CustomEvent("edit-text", { detail: { elementId: result.editTextInContainer } }),
        );
      }
    }
    this.finishGesture();
  };

  private onPointerCancel = (e: PointerEvent): void => {
    const doc = this.doc;
    if (!doc || e.pointerId !== this._pointerId) return;
    this._pointerId = undefined;
    const { x, y } = this.scenePoint(e);
    this.guard(() => doc.pointerCancel(x, y));
    this.finishGesture();
  };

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
      this.setView(clamped, anchor.x - vx / clamped, anchor.y - vy / clamped);
    } else {
      // Pan.
      this.setView(this._zoom, this._scrollX + dx / this._zoom, this._scrollY + dy / this._zoom);
    }
    this.fit = false;
  };

  private onKeyDown = (e: KeyboardEvent): void => {
    if (!this.doc) return;
    const mod = e.ctrlKey || e.metaKey;
    const key = e.key.toLowerCase();
    let handled = true;
    if (mod && key === "z" && !e.shiftKey) {
      this.edit(() => this.doc?.undo());
    } else if (mod && ((key === "z" && e.shiftKey) || (key === "y" && e.ctrlKey))) {
      this.edit(() => this.doc?.redo());
    } else if (e.key === "Delete" || e.key === "Backspace") {
      this.edit(() => this.doc?.deleteElements(undefined));
    } else {
      handled = false;
    }
    if (handled) e.preventDefault();
  };

  /** The document as JSON (`doc.toJson(false)`): deleted elements omitted. */
  toJson(): string {
    if (!this.doc) throw new Error("excalidraw-editor has no document");
    return this.doc.toJson(false);
  }
}
