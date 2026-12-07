/**
 * The text editor of `<excalidraw-editor>`: a `<textarea>` over the canvas
 * where a text element (or a shape's label) is typed, as upstream's
 * `textWysiwyg` (packages/excalidraw/wysiwyg/textWysiwyg.tsx) and App.tsx's
 * `startTextEditing` / `handleCanvasDoubleClick` do it.
 *
 * DEVIATION: upstream updates the element on every input (and grows a
 * container live while typing). Here the text is applied once, at commit,
 * because the document's `setText` commits an undo step per call; while
 * typing, only the textarea grows.
 */
import type { ExcalidrawDocumentLike } from "excalidraw-mobile";

/** upstream's `BOUND_TEXT_PADDING` (constants.ts). */
export const BOUND_TEXT_PADDING = 5;

/** upstream's `FONT_FAMILY` (constants.ts): CSS family name by id. */
const FONT_FAMILY_NAMES: Record<number, string> = {
  1: "Virgil",
  2: "Helvetica",
  3: "Cascadia",
  5: "Excalifont",
  6: "Nunito",
  7: "Lilita One",
  8: "Comic Shanns",
  9: "Liberation Sans",
  10: "Assistant",
};

/** Unitless line heights (`FONT_METADATA` metrics), for new text before it exists. */
const LINE_HEIGHTS: Record<number, number> = {
  1: 1.25,
  2: 1.15,
  3: 1.2,
  5: 1.25,
  6: 1.35,
  7: 1.15,
  8: 1.25,
  9: 1.15,
  10: 1.25,
};

/**
 * upstream's `getFontFamilyString` (utils.ts) with
 * `getFontFamilyFallbacks`: the CSS font-family for a font id, as the
 * core's `text::font::get_font_family_string` builds it.
 */
export function fontFamilyCss(family: number | string | undefined): string {
  const id = typeof family === "number" ? family : 5;
  const generic = id === 3 || id === 8 ? "monospace" : "sans-serif";
  const fallbacks = id === 5 ? ["Xiaolai", generic, "Segoe UI Emoji"] : [generic, "Segoe UI Emoji"];
  const name =
    typeof family === "string" ? family : (FONT_FAMILY_NAMES[id] ?? undefined);
  if (name === undefined) return "Segoe UI Emoji";
  const quoted = /\s/.test(name) ? `"${name}"` : name;
  return [quoted, ...fallbacks].join(", ");
}

/** What the text editor needs from its `<excalidraw-editor>`. */
export interface TextEditorHost {
  readonly doc: ExcalidrawDocumentLike | undefined;
  /** Where the textarea goes (the shadow root). */
  readonly root: Node;
  readonly zoom: number;
  sceneToView(x: number, y: number): { x: number; y: number };
  /** The canvas's offset in its host, in CSS pixels. */
  canvasOffset(): { left: number; top: number };
  /** Elements the view should not paint. */
  setHidden(ids: ReadonlySet<string>): void;
  guard<T>(fn: () => T): T | undefined;
  /** Fires `change` on the editor. */
  changed(): void;
  refresh(): void;
}

/** Element JSON fields the editor reads. */
interface ElementJson {
  id: string;
  type: string;
  x: number;
  y: number;
  width: number;
  height: number;
  angle?: number;
  isDeleted?: boolean;
  fontSize?: number;
  fontFamily?: number | string;
  lineHeight?: number;
  textAlign?: string;
  verticalAlign?: string;
  strokeColor?: string;
  opacity?: number;
  text?: string;
  originalText?: string;
  containerId?: string | null;
  boundElements?: { id: string; type: string }[] | null;
}

/** The text being edited. */
interface Session {
  textarea: HTMLTextAreaElement;
  doc: ExcalidrawDocumentLike;
  /** The existing text element, or undefined for a new one. */
  textId: string | undefined;
  /** The label's container. */
  container: ElementJson | undefined;
  /** For a new free text: the click (its x, y as `newTextElement` gets them). */
  at: { x: number; y: number } | undefined;
  /** The style of the text (existing element, or current item for new text). */
  style: {
    x: number;
    y: number;
    width: number;
    height: number;
    angle: number;
    fontSize: number;
    fontFamily: number | string;
    lineHeight: number;
    textAlign: string;
    verticalAlign: string;
    strokeColor: string;
    opacity: number;
  };
  /** Options for `createElement` (new text). */
  createOpts: Record<string, unknown>;
}

/** Containers a double click can type a label into (`isTextBindableContainer`, minus arrows). */
const LABEL_CONTAINERS = new Set(["rectangle", "diamond", "ellipse"]);

function parse(json: string | undefined): ElementJson | undefined {
  if (!json) return undefined;
  try {
    const el = JSON.parse(json) as ElementJson | null;
    return el && !el.isDeleted ? el : undefined;
  } catch {
    return undefined;
  }
}

/**
 * upstream's `getBoundTextMaxWidth` / `getBoundTextMaxHeight`
 * (textElement.ts / containerCache): the room for a label in a container.
 */
function labelBox(c: ElementJson): { width: number; height: number } {
  const p = BOUND_TEXT_PADDING * 2;
  switch (c.type) {
    case "ellipse":
      return {
        width: Math.round((c.width / 2) * Math.SQRT2) - p,
        height: Math.round((c.height / 2) * Math.SQRT2) - p,
      };
    case "diamond":
      return { width: Math.round(c.width / 2) - p, height: Math.round(c.height / 2) - p };
    default:
      return { width: c.width - p, height: c.height - p };
  }
}

export class TextEditorController {
  private session: Session | undefined = undefined;
  /** When the textarea opened (`performance.now()`). */
  private openedAt = 0;

  constructor(private readonly host: TextEditorHost) {}

  /** Whether a text is being edited. */
  get isOpen(): boolean {
    return this.session !== undefined;
  }

  /** The textarea, while open. */
  get textarea(): HTMLTextAreaElement | undefined {
    return this.session?.textarea;
  }

  /**
   * upstream's `handleCanvasDoubleClick` after its line-editor and group
   * cases: edits the text at scene point (x, y), the label of the shape
   * there (`getTextBindableContainerAtPosition`), or a new text there.
   */
  editAt(x: number, y: number): void {
    const doc = this.host.doc;
    if (!doc) return;
    const hit = this.host.guard(() => doc.elementAt(x, y));
    const el = parse(hit !== undefined ? this.host.guard(() => doc.elementJson(hit)) : undefined);
    if (el?.type === "text") {
      this.editText(el.id);
      return;
    }
    const container =
      el && LABEL_CONTAINERS.has(el.type) ? el : this.containerAt(doc, x, y);
    if (container) {
      this.editLabel(container.id);
      return;
    }
    this.startNewText(x, y);
  }

  /**
   * upstream's `getTextBindableContainerAtPosition`: the topmost shape whose
   * (unrotated) bounds hold the point, so a click inside an unfilled shape
   * finds it.
   */
  private containerAt(doc: ExcalidrawDocumentLike, x: number, y: number): ElementJson | undefined {
    let all: ElementJson[] = [];
    try {
      const parsed = JSON.parse(this.host.guard(() => doc.elementsJson(false)) ?? "[]");
      all = Array.isArray(parsed) ? parsed : (parsed?.elements ?? []);
    } catch {
      return undefined;
    }
    for (let i = all.length - 1; i >= 0; i--) {
      const e = all[i];
      if (e.isDeleted || !LABEL_CONTAINERS.has(e.type)) continue;
      const x1 = Math.min(e.x, e.x + e.width);
      const x2 = Math.max(e.x, e.x + e.width);
      const y1 = Math.min(e.y, e.y + e.height);
      const y2 = Math.max(e.y, e.y + e.height);
      if (x > x1 && x < x2 && y > y1 && y < y2) return e;
    }
    return undefined;
  }

  /** Edits an existing text element (a label edits in its container). */
  editText(textId: string): void {
    const doc = this.host.doc;
    if (!doc) return;
    this.commit();
    const el = parse(this.host.guard(() => doc.elementJson(textId)));
    if (!el || el.type !== "text") return;
    const container = el.containerId
      ? parse(this.host.guard(() => doc.elementJson(el.containerId as string)))
      : undefined;
    this.open({
      doc,
      textId,
      container,
      at: undefined,
      style: {
        x: el.x,
        y: el.y,
        width: el.width,
        height: el.height,
        angle: el.angle ?? 0,
        fontSize: el.fontSize ?? 20,
        fontFamily: el.fontFamily ?? 5,
        lineHeight: el.lineHeight ?? 1.25,
        textAlign: el.textAlign ?? "left",
        verticalAlign: el.verticalAlign ?? "top",
        strokeColor: el.strokeColor ?? "#1e1e1e",
        opacity: el.opacity ?? 100,
      },
      createOpts: {},
      // upstream edits `originalText` (the unwrapped text) of a label.
      value: el.originalText ?? el.text ?? "",
    });
  }

  /** Edits a shape's label: its bound text, or a new one. */
  editLabel(containerId: string): void {
    const doc = this.host.doc;
    if (!doc) return;
    const container = parse(this.host.guard(() => doc.elementJson(containerId)));
    if (!container) return;
    const bound = container.boundElements?.find((b) => b.type === "text");
    if (bound && parse(this.host.guard(() => doc.elementJson(bound.id)))) {
      this.editText(bound.id);
      return;
    }
    this.commit();
    const item = this.currentItem(doc);
    // upstream's `startTextEditing` for a container: centered, middle.
    const style = { ...this.newStyle(item, container.x, container.y), textAlign: "center", verticalAlign: "middle" };
    style.angle = container.angle ?? 0;
    this.open({
      doc,
      textId: undefined,
      container,
      at: undefined,
      style,
      createOpts: this.newOpts(item, style),
      value: "",
    });
  }

  /**
   * Starts a new text at scene point (x, y), as upstream's `startTextEditing`
   * without a container: the point is the `x`, `y` given to
   * `newTextElement`, which offsets them by the text's alignment
   * (`getTextElementPositionOffsets`): with the default left/top alignment
   * the point is the text's top-left; centered text is centered on it.
   */
  startNewText(x: number, y: number): void {
    const doc = this.host.doc;
    if (!doc) return;
    this.commit();
    const item = this.currentItem(doc);
    const style = this.newStyle(item, x, y);
    this.open({
      doc,
      textId: undefined,
      container: undefined,
      at: { x, y },
      style,
      createOpts: this.newOpts(item, style),
      value: "",
    });
  }

  private currentItem(doc: ExcalidrawDocumentLike): Record<string, unknown> {
    try {
      return JSON.parse(this.host.guard(() => doc.currentItem()) ?? "{}") ?? {};
    } catch {
      return {};
    }
  }

  private newStyle(item: Record<string, unknown>, x: number, y: number): Session["style"] {
    const fontFamily = (item.currentItemFontFamily as number | string | undefined) ?? 5;
    const fontSize = (item.currentItemFontSize as number | undefined) ?? 20;
    return {
      x,
      y,
      width: 0,
      height: 0,
      angle: 0,
      fontSize,
      fontFamily,
      lineHeight: typeof fontFamily === "number" ? (LINE_HEIGHTS[fontFamily] ?? 1.25) : 1.25,
      textAlign: (item.currentItemTextAlign as string | undefined) ?? "left",
      verticalAlign: "top",
      strokeColor: (item.currentItemStrokeColor as string | undefined) ?? "#1e1e1e",
      opacity: (item.currentItemOpacity as number | undefined) ?? 100,
    };
  }

  /** upstream's `startTextEditing` options for `newTextElement`. */
  private newOpts(item: Record<string, unknown>, style: Session["style"]): Record<string, unknown> {
    const opts: Record<string, unknown> = {
      x: style.x,
      y: style.y,
      strokeColor: style.strokeColor,
      backgroundColor: item.currentItemBackgroundColor,
      fillStyle: item.currentItemFillStyle,
      strokeWidth: item.currentItemStrokeWidth,
      strokeStyle: item.currentItemStrokeStyle,
      roughness: item.currentItemRoughness,
      opacity: style.opacity,
      fontSize: style.fontSize,
      fontFamily: style.fontFamily,
      textAlign: style.textAlign,
      verticalAlign: style.verticalAlign,
    };
    for (const k of Object.keys(opts)) if (opts[k] === undefined) delete opts[k];
    return opts;
  }

  private open(s: Omit<Session, "textarea"> & { value: string }): void {
    const textarea = document.createElement("textarea");
    textarea.value = s.value;
    textarea.setAttribute("data-excalidraw-text-editor", "");
    textarea.spellcheck = false;
    textarea.wrap = s.container ? "soft" : "off";
    Object.assign(textarea.style, {
      position: "absolute",
      margin: "0",
      padding: "0",
      border: "0",
      outline: "0",
      background: "transparent",
      resize: "none",
      overflow: "hidden",
      boxSizing: "content-box",
      zIndex: "1",
      whiteSpace: s.container ? "pre-wrap" : "pre",
      overflowWrap: s.container ? "break-word" : "normal",
      wordBreak: "normal",
      minHeight: "1em",
    } satisfies Partial<CSSStyleDeclaration>);
    const { value: _value, ...rest } = s;
    const session: Session = { ...rest, textarea };
    this.session = session;
    textarea.addEventListener("input", () => this.layout());
    textarea.addEventListener("keydown", this.onKeyDown);
    textarea.addEventListener("blur", this.onBlur);
    // Pointer events on the textarea stay in it (caret placement).
    textarea.addEventListener("pointerdown", (e) => e.stopPropagation());
    this.host.root.appendChild(textarea);
    if (s.textId !== undefined) this.host.setHidden(new Set([s.textId]));
    this.layout();
    this.host.refresh();
    this.openedAt = performance.now();
    textarea.focus();
    if (s.textId !== undefined) textarea.select();
  }

  /**
   * upstream's `updateWysiwygStyle`: places and sizes the textarea over the
   * text, at the view's zoom. Call after the view moves.
   */
  layout(): void {
    const s = this.session;
    if (!s) return;
    const { textarea: ta, style } = s;
    const zoom = this.host.zoom;
    const off = this.host.canvasOffset();
    const fontPx = style.fontSize * zoom;
    ta.style.fontSize = `${fontPx}px`;
    ta.style.lineHeight = `${style.lineHeight}`;
    ta.style.fontFamily = fontFamilyCss(style.fontFamily);
    ta.style.color = style.strokeColor;
    ta.style.opacity = `${style.opacity / 100}`;
    ta.style.textAlign = style.textAlign;
    const lineHeightPx = fontPx * style.lineHeight;

    let left: number;
    let top: number;
    let width: number;
    let height: number;
    let center: { x: number; y: number };
    const c = s.container;
    if (c) {
      const box = labelBox(c);
      width = Math.max(1, box.width * zoom);
      ta.style.width = `${width}px`;
      ta.style.height = "0px";
      height = Math.max(lineHeightPx, ta.scrollHeight);
      const cx = c.x + c.width / 2;
      const cy = c.y + c.height / 2;
      const v = this.host.sceneToView(cx, cy);
      center = v;
      left = v.x - width / 2;
      const room = box.height * zoom;
      top =
        style.verticalAlign === "top"
          ? v.y - room / 2
          : style.verticalAlign === "bottom"
            ? v.y + room / 2 - height
            : v.y - height / 2;
    } else {
      ta.style.width = "1px";
      ta.style.height = "0px";
      width = Math.max(ta.scrollWidth, 1) + 1;
      height = Math.max(lineHeightPx, ta.scrollHeight);
      // The anchor stays put as the text grows: its left edge, center or
      // right edge, by alignment.
      const k = style.textAlign === "center" ? 0.5 : style.textAlign === "right" ? 1 : 0;
      const anchorX = s.at ? s.at.x : style.x + style.width * k;
      const v = this.host.sceneToView(anchorX, style.y);
      left = v.x - width * k;
      top = v.y;
      center = { x: left + width / 2, y: top + height / 2 };
      if (s.textId !== undefined) {
        // An existing text turns about its own center.
        center = this.host.sceneToView(style.x + style.width / 2, style.y + style.height / 2);
      }
    }
    ta.style.width = `${width}px`;
    ta.style.height = `${height}px`;
    ta.style.left = `${off.left + left}px`;
    ta.style.top = `${off.top + top}px`;
    ta.style.transformOrigin = `${center.x - left}px ${center.y - top}px`;
    ta.style.transform = style.angle ? `rotate(${style.angle}rad)` : "";
  }

  private onKeyDown = (e: KeyboardEvent): void => {
    // The editor's shortcuts (delete, undo) must not act while typing.
    e.stopPropagation();
    if (e.key === "Escape" || (e.key === "Enter" && (e.ctrlKey || e.metaKey))) {
      e.preventDefault();
      this.commit();
    }
  };

  private onBlur = (): void => {
    const s = this.session;
    // A touch tap's compatibility mouse events, after the pointerup that
    // opened the editor, focus the host: keep the focus in the textarea.
    // (A press on the canvas commits through the editor's pointerdown.)
    if (s && performance.now() - this.openedAt < 500) {
      setTimeout(() => {
        if (this.session === s) s.textarea.focus();
      }, 0);
      return;
    }
    this.commit();
  };

  /**
   * upstream's `handleSubmit`: applies the text, then selects it (a label's
   * container). Empty new text creates nothing; an emptied text is deleted.
   */
  commit(): void {
    const s = this.session;
    if (!s) return;
    this.session = undefined;
    const { textarea, doc } = s;
    textarea.removeEventListener("blur", this.onBlur);
    textarea.removeEventListener("keydown", this.onKeyDown);
    const value = textarea.value;
    const before = this.host.guard(() => doc.elementsJson(true));
    let selectId: string | undefined;
    if (s.textId !== undefined) {
      const textId = s.textId;
      const deleted = this.host.guard(() => doc.setText(textId, value));
      if (deleted === false) selectId = s.container?.id ?? textId;
    } else if (value.trim() !== "") {
      // (A new text left blank is never created, as upstream deletes it.)
      if (s.container) {
        const container = s.container;
        const id = this.host.guard(() =>
          doc.createElement("text", JSON.stringify({ ...s.createOpts, text: value })),
        );
        if (id !== undefined) {
          // DEVIATION: upstream creates the label already bound (one undo
          // step); here it is created, then bound like the bind-text action.
          this.host.guard(() => doc.bindText(container.id, id));
          selectId = container.id;
        }
      } else {
        const id = this.host.guard(() =>
          doc.createElement("text", JSON.stringify({ ...s.createOpts, text: value })),
        );
        if (id !== undefined) selectId = id;
      }
    }
    if (selectId !== undefined) {
      const id = selectId;
      this.host.guard(() => doc.select([id], false));
    }
    this.host.setHidden(new Set());
    textarea.remove();
    if (doc === this.host.doc && this.host.guard(() => doc.elementsJson(true)) !== before) {
      this.host.changed();
    }
    this.host.refresh();
  }
}
