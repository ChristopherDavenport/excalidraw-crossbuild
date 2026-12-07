# excalidraw-mobile-lit

Lit web components over [`excalidraw-mobile`](../excalidraw-mobile): the Rust
core of excalidraw-mobile as WebAssembly, drawn on a `<canvas>`.

- `<excalidraw-view>`: read-only view of a scene.
- `<excalidraw-editor>`: the view plus pointer, keyboard and wheel editing.

## Usage

```html
<script type="module">
  import "excalidraw-mobile-lit";
</script>

<!-- The host needs a size: the canvas fills it. -->
<div style="width: 800px; height: 600px">
  <excalidraw-editor src="/scene.excalidraw" tool="rectangle"></excalidraw-editor>
</div>
```

```ts
import { ExcalidrawDocument, init } from "excalidraw-mobile";
import { ExcalidrawEditor } from "excalidraw-mobile-lit";

await init(); // optional: the components call it themselves
const editor = document.querySelector("excalidraw-editor") as ExcalidrawEditor;
editor.doc = ExcalidrawDocument.newEmpty(undefined);
editor.addEventListener("change", () => save(editor.toJson()));
```

The components load the WebAssembly module and the bundled fonts on first
use. Set `doc` or `src`; both can be set before the element is connected.

## `<excalidraw-view>`

| Property | Type | Default | Notes |
| --- | --- | --- | --- |
| `doc` | `ExcalidrawDocumentLike` | `undefined` | The document to draw. |
| `src` | `string` | `undefined` | URL of a `.excalidraw` file: fetched, then opened. |
| `theme` | `"light" \| "dark"` | `"light"` | Dark-theme colors. |
| `fit` | `boolean` | `true` | Zoom to fit the scene with padding. Off once the user pans or zooms, or you set `zoom`, `scrollX` or `scrollY`. |
| `zoom` | `number` | `1` | Get/set. 1 = 100%. |
| `scrollX`, `scrollY` | `number` | `0` | Get/set. The scene point at the canvas's top-left. |

Methods:

- `refresh()`: redraws now.
- `zoomToFit()`: turns `fit` on and frames the scene.
- `sceneToView(x, y)` / `viewToScene(x, y)`: convert between scene and CSS
  pixels inside the canvas.

Events:

- `ready`: fired after the first draw of a document.
- `error` (`detail`: the thrown value): loading or a document call failed.

## `<excalidraw-editor>`

Everything in the view, plus:

| Property | Type | Default | Notes |
| --- | --- | --- | --- |
| `tool` | `ToolName` | `"selection"` | `selection`, `rectangle`, `diamond`, `ellipse`, `arrow`, `line`, `freedraw`, `sticky`, `frame`, `text`. Follows the document: after a drawing the tool goes back to `selection` unless `toolLocked`. `text` is the component's own (the core has no text tool): a click starts a new text there. |
| `toolLocked` | `boolean` | `false` | Keep `tool` after each drawing (attribute `tool-locked`). |

Input:

- Pointer: primary button only. Touch, pen and mouse are told apart by
  `pointerType`; the pointer is captured while it is down.
- Two fingers: pan and zoom about their center (upstream's
  `updateMultiTouchGesture`), with the scene staying under the fingers. The
  second finger ends what the first was doing: a drawing as the core ends it
  (a short freedraw stroke is discarded), a selection gesture as a cancel.
  Nothing reaches the document until every finger is up.
- Hover (mouse or pen, no button): a line placed point by point follows the
  pointer, the line editor highlights the point under it, and the cursor
  shows what a press would do (resize cursors turned with the element,
  `grab` on the rotation handle, `move` over an element, a crosshair with a
  drawing tool).
- Double click (or a touch double tap) with the selection tool, in
  upstream's `handleCanvasDoubleClick` order: the core's `doubleTap` first
  (line editor, entering a group); then a text under the point is edited, a
  rectangle, diamond or ellipse gets its label edited (or a new one), and
  anywhere else a new text starts.
- Wheel: pan. Ctrl/Cmd+wheel: zoom about the pointer.
- Keys (the editor must have focus; it takes focus on pointer down):
  Ctrl/Cmd+Z undo, Ctrl/Cmd+Shift+Z or Ctrl+Y redo, Delete/Backspace delete.

Methods: `toJson()` returns `doc.toJson(false)`.

Events:

- `change`: the elements changed (a gesture, undo, redo or delete).
- `edit-text` (`detail`: `{ elementId }`, cancelable): a sticky note was
  drawn. Unless the app calls `preventDefault()` (to use its own editor),
  the built-in editor opens on its label.
- `error`: as for the view.

## Text editing

`TextEditorController` (`src/text-editor.ts`, the editor's `textEditor`) puts
a `<textarea>` over the text, as upstream's `textWysiwyg` does: font, size
times zoom, line height, alignment, color and angle; a label takes its
container's text box (`getBoundTextMaxWidth`). It follows pan and zoom, and
the element under it is not drawn while it is open. Escape, Ctrl/Cmd+Enter,
a click elsewhere or losing focus end it:
- an edited text gets `setText` (one undo step; emptied, it is deleted);
- a new text is created only if something was typed, with the current item
  style; a new label is created, then bound (`bindText`);
- the text (a label's container) is selected and `change` fires.

Differences from upstream (`DEVIATION:` in the source):
- the text is applied when editing ends, not on every keystroke, so a
  container doesn't grow while typing (each `setText` is an undo step);
- a new label is two undo steps (create, bind) where upstream has one;
- a label's vertical position in an ellipse or diamond is approximate.

## Drawing

Each redraw asks the document for the visible part of the scene through a
`DisplayListSession` and applies it to a `DisplayListMirror` (see
"Incremental drawing" in [web/README.md](../../README.md)). Only items that changed
since the last draw cross from WebAssembly and rebuild their `Path2D`s.

- The view makes one session per document and theme, and frees it
  (`uniffiDestroy()`) when `doc` or `theme` changes or the element is
  disconnected. The session keeps its document alive until then.
- Framing (`fit`, `zoomToFit()`) still uses `doc.displayList(dark, undefined)`
  for the whole scene's bounds.
- Unchanged items are drawn from bitmaps at the current zoom
  (`ItemBitmapCache`, see "Bitmap cache" in [web/README.md](../../README.md)).
  During a wheel or pinch zoom they are scaled, and made again 300 ms after
  the last step.
- The selection overlay follows upstream's `renderTransformHandles`: a round
  rotation handle and rounded square resize handles.
- The editor sets the document's form factor: desktop when the primary
  pointer is fine (a mouse), else upstream's `getFormFactor` breakpoints.

## Not included

- Images added to the scene after loading (`loadSceneImages` runs when `doc`
  changes).

## Build

```sh
pnpm --filter excalidraw-mobile-lit build   # tsc, strict, to dist/
```
