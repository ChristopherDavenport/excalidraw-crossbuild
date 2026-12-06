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
| `tool` | `ToolName` | `"selection"` | `selection`, `rectangle`, `diamond`, `ellipse`, `arrow`, `line`, `freedraw`, `sticky`, `frame`. Follows the document: after a drawing the tool goes back to `selection` unless `toolLocked`. |
| `toolLocked` | `boolean` | `false` | Keep `tool` after each drawing (attribute `tool-locked`). |

Input:

- Pointer: primary button only. Touch, pen and mouse are told apart by
  `pointerType`; the pointer is captured while it is down.
- Wheel: pan. Ctrl/Cmd+wheel: zoom about the pointer.
- Keys (the editor must have focus; it takes focus on pointer down):
  Ctrl/Cmd+Z undo, Ctrl/Cmd+Shift+Z or Ctrl+Y redo, Delete/Backspace delete.

Methods: `toJson()` returns `doc.toJson(false)`.

Events:

- `change`: the elements changed (a gesture, undo, redo or delete).
- `edit-text` (`detail`: `{ elementId }`): a sticky note was drawn. The app
  should open its own text editor for that element.
- `error`: as for the view.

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

## Not included

- Text editing: `edit-text` hands it to the app.
- Two-finger gestures (pinch, pan with two pointers).
- Images added to the scene after loading (`loadSceneImages` runs when `doc`
  changes).

## Build

```sh
pnpm --filter excalidraw-mobile-lit build   # tsc, strict, to dist/
```
