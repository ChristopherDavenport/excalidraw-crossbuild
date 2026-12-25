# excalidraw-crossbuild

> An unofficial, independent project. It is not affiliated with or endorsed by Excalidraw.

A Rust library that reads, edits and writes [Excalidraw](https://excalidraw.com) drawings the same way the official JS library does, exposed to Kotlin (Android) and Swift (iOS) through [UniFFI](https://mozilla.github.io/uniffi-rs/), and to TypeScript (browsers, Node.js) as WebAssembly with bindings generated from the same UniFFI annotations.

**Try it in the browser:** [christopherdavenport.github.io/excalidraw-crossbuild](https://christopherdavenport.github.io/excalidraw-crossbuild/), the WebAssembly build drawing on a canvas.

"The same way" is checked, not assumed: every operation is verified against the real upstream code (see [Verification](#verification)).

## Status

Milestone 1 (the model and the editing core) is done, along with elbow arrows, frames, rendering with SVG and PNG export, bundled fonts for text measurement, Obsidian `.excalidraw.md` files, undo/redo, the selection with the selection tool's gestures, drawing tools, point editing and binding, access to the app state and image files, libraries and the skeleton API.

| Area | Ported from upstream | Verified by |
|---|---|---|
| File format, lossless model | `types.ts`, `data/json.ts` | golden round trips |
| Normalization when loading a file | `data/restore.ts` | 39/39 golden restore steps, 53 ported tests |
| `.excalidraw.png` / `.svg` embedded scenes | `data/encode.ts`, `data/image.ts` | upstream fixtures |
| Edit primitive (version, nonce) | `mutateElement`, `bumpVersion` | golden |
| Z-order keys, merging copies | `fractionalIndex.ts`, `data/reconcile.ts` | ported tests, fuzzing against upstream |
| Text measuring, wrapping, labels | `textMeasurements.ts`, `textWrapping.ts`, `textElement.ts` | 109 ported tests, golden |
| Rough generator (needed for line and arrow bounds) | `packages/sloppy` (roughjs 4.6.4) | bit-identical on 1,047 of 1,049 golden calls (2 known misses, in an edge case Excalidraw never hits) |
| Geometry, arrow binding, dragging | `bounds.ts`, `binding.ts`, `linearElementEditor.ts`, `dragElements.ts` | golden |
| Create, insert, paste, delete, duplicate, z-order, group | `newElement.ts`, actions, `zindex.ts`, `duplicate.ts` | golden, ported tests |
| Resize, rotate, style properties, text editing, bind text and arrows | `resizeElements.ts`, `actionProperties.tsx`, `textWysiwyg.tsx`, `actionBoundText.tsx` | golden, ported tests |
| Elbow arrows (routing, fixed segments) | `elbowArrow.ts` | 8 golden cases (70 steps), ported tests |
| Frame membership, freedraw hit-testing | `frame.ts`, `collision.ts`, `App.tsx` pointer-up logic | 6 golden cases (83 steps), 34 ported tests |
| Shapes, display list, SVG export | `shape.ts`, `renderElement.ts`, `staticSvgScene.ts`, `scene/export.ts`, perfect-freehand | 17 golden cases: SVG identical byte for byte |
| PNG export (layout; the app paints and encodes), scene embedded in the PNG | `exportToCanvas`, `exportToBlob` (`scene/export.ts`) | canvas size against the golden SVG exports, PNG round trips on the JVM and an emulator |
| App state (background, name, grid) and files | `actionCanvas.tsx`, `actionExport.tsx`, `actionToggleGridMode.tsx`, `App.addFiles`, `data/blob.ts` | 1 golden history case (14 steps), FFI tests |
| Text measurement with the Excalidraw fonts (`excalidraw-crossbuild-fonts`) | the bundled font files; browsers' `measureText` | about 31,000 widths measured in real browsers, fractional sizes included: all exact in Chromium, WebKit and Firefox |
| Undo/redo, change capture for sync | `packages/history` (`store.ts`, `delta.ts`, `history.ts`), `actionHistory.tsx` | 21 golden cases (193 steps: elements, both stacks, emitted increments), 19 ported tests |
| Selection, hit testing, tap/drag/box-select/double-tap gestures, transform handles, selection overlay | `App.selection.ts`, `App.selectionTool.ts`, `selection.ts`, `transformHandles.ts`, `resizeTest.ts`, `interactiveScene.ts` | 7 golden cases driving the real editor (184 steps), 1 golden case of handle geometry, 51 ported tests |
| Libraries (`.excalidrawlib` v1 and v2): load, save, merge, add the selection, insert items, item thumbnails (`itemSvg`, `itemCanvasExport`) | `data/library.ts`, `hooks/useLibraryItemSvg.ts`, `data/blob.ts`, `data/json.ts`, `restoreLibraryItems`, `actionAddToLibrary.ts`, `App.addElementsFromPasteOrLibrary` | 4 golden cases (38 steps), 11 ported tests, FFI tests |
| Skeleton API (`convertToExcalidrawElements`): labels, arrows bound to existing or new shapes, frames' children | `packages/element/src/transform.ts` | 47 golden cases (62 steps) from upstream's `transform.test.ts` |
| Obsidian `.excalidraw.md` | the plugin's file format (no plugin code; it is AGPL) | 29 real vault files round-trip byte for byte; lz-string against the JS package |

### Not yet supported

- **Arrows:** the binding strategy behind upstream's `COMPLEX_BINDINGS` flag (off by default), and binding new text to an arrow's end with the text tool. Dragging arrow ends, binding while dragging, elbow routing, the focus-point handles and dragging a label along its arrow are supported.
- **Rendering details:**
  - SVG export inlines each font face the texts use whole, as TrueType (upstream subsets it to the glyphs used, as WOFF2), so a short Excalifont text adds about 80 KB; `skipInliningFonts` leaves them out;
  - embeddables are exported as links, not iframes;
  - sticky-note dates use UTC.
- **Fonts:**
  - CJK (Xiaolai) is an optional feature (`cjk`, 13 MB);
  - emoji and scripts the fonts don't cover use an estimate unless the app supplies a measurer;
  - Safari on macOS/iOS was not measured directly, only Playwright's WebKit on Linux.
- **Obsidian:** adding new embedded images to the vault.
- **Selection tool:** links; snapping to other elements while resizing, drawing or editing line points (drags snap to the grid and to elements); the grab cursor over an arrow's label (the API reports no cursors). Remote collaborators' selections aren't drawn.
- **Undo/redo:**
  - each commit still walks the whole scene (as upstream does) and builds an id map of it, but unchanged elements are shared with the previous snapshot, not copied: ~1 ms for a one-element edit on 2,000 elements, ~0.45 ms of it the commit (`cargo bench -p excalidraw-crossbuild-ffi --bench history_commit`).
- **Libraries:** installing from a `#addLibrary=` URL, and upstream's persistence adapter and change events (the app stores the `toJson` output).
- **Packaging:** Android is built and tested (`android/`: Kotlin tests on the JVM and an emulator, a Canvas renderer, an overlay renderer, a ready-made `ExcalidrawEditorView` with text editing, a sample app). The web package is built and tested in Node.js, Chromium, Firefox and WebKit (`web/`). Swift (`ios/`): the API scenarios and the renderer's and editor's platform-neutral parts pass on Linux, macOS and an iOS Simulator in CI (`.github/workflows/swift.yml`); there the CoreGraphics renderer is tested on bitmaps, and the UIKit `ExcalidrawEditorView` on the simulator. A sample app (`ios/sample`) is used there with real touches by its UI test. Nothing is published (npm, Maven, Swift packages).
- **Web:**
  - not published to npm yet;
  - the Lit editor edits text with its own overlay: the text is applied when editing ends, not on each keystroke.
- **Fonts versus the web app:** we bundle Liberation Sans 2.1.5 (OFL) where upstream ships 1.05 (GPL), so "·" (middle dot) and a few characters 1.05 lacks measure differently. See `crates/excalidraw-crossbuild-fonts/README.md`.

## Using it from Kotlin or Swift

`ExcalidrawDocument` is the whole API. Elements cross the boundary as Excalidraw JSON, exactly what the web app would produce. Text is measured with the bundled Excalidraw fonts, the same way desktop Chrome measures it, so layout matches on every platform. An app can pass its own `TextMeasurer` instead, and can add fonts with `registerFont`. If the app's measurer throws, the call that was measuring changes nothing and fails with `Failed`, and the document stays usable, on every platform including WebAssembly. Five calls can't fail (`moveElements`, `bindText`, `unbindText`, `undo`, `redo`), so they report "no change" instead. A display list built while the measurer throws uses the bundled fonts' widths.

```kotlin
val doc = ExcalidrawDocument.open(bytes)                // .excalidraw, .excalidraw.png, .excalidraw.svg, .excalidraw.md
val box = doc.createElement("rectangle", """{"x":0,"y":0,"width":200,"height":80}""")
val label = doc.createElement("text", """{"x":0,"y":0,"text":""}""")
doc.bindText(box, label)
doc.setText(label, "Hello")                             // wraps, grows the box like the web editor
doc.setProperty(listOf(box), "changeStrokeColor", """{"color":"#e03131"}""")
doc.moveElements(listOf(box), 10.0, 0.0)                // bound text and arrows follow
doc.dropElements(listOf(box), px, py)                   // on pointer up: join or leave frames
doc.beginTransform(listOf(box)); doc.updateTransform("se", 300.0, 120.0, TransformModifiers(false, false, false)); doc.endTransform()
doc.undo(); doc.redo()                                  // a drag or a resize is one step, as on the web

// the selection tool: feed it touch events in scene coordinates
doc.setZoom(zoom)                                       // hit tolerances and handles are in screen px
val action = doc.pointerDown(x, y, PointerKind.TOUCH, mods)   // a handle starts a resize, else tap selects
doc.pointerMove(x, y, mods)                             // drags, box-selects, resizes or moves line points (PointerAction.EditPoints)
doc.pointerUp(x, y, mods)                               // settles the selection; one undo step
doc.doubleTap(x, y, mods)                               // enters a selected group, or a line's editor
val handles = doc.lineEditorHandles()                   // a selected line's point and midpoint handles to draw

// drawing: the same pointer events with a drawing tool active
doc.setCurrentItem("""{"currentItemStrokeColor":"#e03131","currentItemStrokeWidthKey":"bold"}""")
doc.setActiveTool(Tool.RECTANGLE, locked = false)       // clears the selection
doc.pointerDown(x, y, PointerKind.PEN, mods, pressure)  // starts the element: PointerAction.Draw(id)
doc.pointerMove(x, y, mods, pressure)                   // drags it out (with no pointer down: the next point of a line placed by clicks)
val up = doc.pointerUp(x, y, mods)                      // selects it, up.activeTool is back to SELECTION; one undo step
up.editTextInContainer?.let { note -> /* a sticky note: open the text editor for its label */ }
val overlay = doc.selectionOverlay(PointerKind.TOUCH)   // borders and handles to draw over displayList()
doc.duplicateElements()                                 // actions default to the selection
doc.setHistoryListener(object : HistoryListener {       // enable the undo/redo buttons
    override fun onHistoryChanged(canUndo: Boolean, canRedo: Boolean) { /* ... */ }
})
val json = doc.toJson(includeDeleted = false)           // a .excalidraw file excalidraw.com opens
```

Other operations:
- `deleteElements`, `duplicateElements`, `reorder`, `group`, `ungroup`, `copy`, `setProperty`, `beginTransform`: `ids` default to the selection, and the selection afterwards is what the web app's action leaves (copies, the new group...);
- `selection`, `select` (optionally `deep`, as Ctrl+click), `addToSelection`, `removeFromSelection`, `clearSelection`, `selectAll`, `selectionBox`; undo/redo restores the selection;
- drawing: `setActiveTool` / `activeTool` (rectangle, diamond, ellipse, sticky note, frame, freedraw, line, arrow; `locked` keeps the tool), `setCurrentItem` / `currentItem` (the style of new elements, as the web editor's `currentItem*` keys), `finalizeDrawing` (Enter: finishes a line placed point by point with a mouse), `drawingElement`, `isPlacingPoints`, `pointerCancel`, `setPenMode` / `penMode` (fingers don't draw; turned on by the first pen stroke), `setViewportSize` (a tap with the line tool draws a line 70% of the width, at most 100px), `setBindingPreference` / `bindingPreference` (arrows bind to the shapes their ends are on as they are drawn; on by default, and Ctrl/Cmd flips it for one pointer event), `setMidpointSnapping` (an arrow end snaps to the middle of a shape's side), `suggestedBinding` (the shape the arrow being drawn or dragged would bind to, to highlight);
- the line editor: `lineEditor` (the selected line or arrow: `isEditing`, `selectedPointsIndices`, `hoverPointIndex`; a mouse `pointerMove` with no button down updates the hover), `lineEditorHandles` (point handles, midpoints and the hover highlight, as the web editor draws them), `enterLineEditor` (Enter), `exitLineEditor` (Escape); in the editor, taps select points (Shift adds), dragging a midpoint adds a point, and `deleteElements()` / `duplicateElements()` delete or duplicate the selected points;
- `elementAt` / `elementsAt` (hit tests), `elementBounds`, `selectionBounds`, `transformHandleAt`, `setFormFactor` (phone, tablet, desktop handles);
- `copy` / `paste` (in the web clipboard format, including skeleton clipboard data; one undo step, the selection tool becomes active);
- libraries: `ExcalidrawLibrary.fromJson` (v1 or v2 `.excalidrawlib`) / `newEmpty`, `toJson` (v2), `items`, `itemElementsJson` (for previews), `setItemName`, `removeItems`, `merge` (another library's new items first), `hash`; on the document, `addToLibrary(library, ids)` (the selection by default; images and embeds are refused, as on the web) and `insertLibraryItems(library, itemIds, x, y)` (new ids, laid out on a grid as the web's library menu does, one undo step);
- the skeleton API: `convertToExcalidrawElements(skeletonJson)` (upstream's `convertToExcalidrawElements`, returning element JSON) and `insertSkeleton(skeletonJson, x, y)` (converts and inserts as the web's text-to-diagram dialog does, one undo step);
- `bindArrow` / `unbindArrow`, `unbindText`;
- `reconcile` (merge another copy of the scene; never undoable);
- `canUndo` / `canRedo`, `clearHistory`;
- app state, with the web app's undo behaviour: `viewBackgroundColor` / `setViewBackgroundColor` (an undo step), `name` / `setName` (joins the next undo step; not saved in the file), `grid` / `setGridModeEnabled` / `setGridStep` / `setGridSize` (not undoable; normalized to 1-100);
- files (images): `fileIds`, `fileData` (`BinaryFileData`: mime type, data URL, timestamps), `fileBytes` (decoded), `addFile` (id = SHA-1 of the bytes, as the web app's), `addFiles`; reference a file from `createElement("image", {"fileId": ...})`. Files aren't undoable, and saving keeps only the files that elements use;
- `enableIncrements` / `takeIncrements` (each change as upstream's store increments, for sync);
- `updateElement` (a raw `scene.mutateElement`; elbow arrows are re-routed; joins the next undo step unless given an `UndoCapture`);
- `toObsidianMarkdown` (saves an opened `.excalidraw.md` with its notes and frontmatter intact);
- `displayList` (what to draw, for Canvas / CoreGraphics) and `exportSvg`. Each element's drawing is cached by its content and the theme, so a redraw after an edit regenerates only the changed elements. Pass the `viewport` (the scene rectangle on screen) while editing: only the elements in view are listed, as the web editor's renderer culls them, so a large scene costs what is visible;
- PNG export: `exportCanvas` (the bitmap size, scale, offset, background and display list of excalidraw.com's PNG export) and `embedSceneInPng` (turns the app's PNG into an `.excalidraw.png`). On Android, `ExcalidrawPngExport.export(doc, fonts, configJson, embedScene = true)` does both.

Generate the bindings with `scripts/gen-bindings.sh`; they are written to `bindings/kotlin` and `bindings/swift`. To build for devices:
- `scripts/build-android.sh`: `.so` files for each ABI plus Kotlin, using cargo-ndk;
- `scripts/build-ios.sh`: the XCFramework and bindings of the Swift package in `ios/`, on macOS; see [ios/README.md](ios/README.md);
- `scripts/build-web.sh`: the WebAssembly npm package (`web/packages/excalidraw-crossbuild-web`) and the Lit components (`web/packages/excalidraw-crossbuild-lit`); see [web/README.md](web/README.md).

## Using it from TypeScript

The npm package `excalidraw-crossbuild-web` is the same `ExcalidrawDocument` API, generated by [uniffi-bindgen-react-native](https://github.com/jhugman/uniffi-bindgen-react-native)'s `wasm2` flavor from the same Rust crate, plus a Canvas 2D renderer for the display list. It runs in browsers and in Node.js.

```ts
import { init, ExcalidrawDocument, drawDisplayList, loadBundledFonts } from "excalidraw-crossbuild-web";

await init();                                   // loads excalidraw_crossbuild_ffi.wasm
await loadBundledFonts();                       // the fonts text was measured with
const doc = ExcalidrawDocument.open(bytes);     // an ArrayBuffer
doc.createElement("rectangle", JSON.stringify({ x: 10, y: 10, width: 100, height: 50 }));
drawDisplayList(canvas.getContext("2d")!, doc.displayList(false));
```

`excalidraw-crossbuild-lit` wraps it as `<excalidraw-view>` and `<excalidraw-editor>`.

## Verification

`golden/` runs the official Excalidraw code, pinned to the commit in `golden/UPSTREAM_COMMIT`, on 198 scripted cases (1,387 steps) and records every resulting element. `cargo test` replays the same cases in Rust and requires every field to match, including `version`, `versionNonce` and fractional `index`.

That works because randomness and time are injected (`env::DeterministicEnv` mirrors upstream's test mode exactly), and because trigonometry uses a port of V8's math (`rough::jsmath`). The standard library's `sin`/`cos` differ from V8's in the last bit on a few percent of inputs.

```sh
cargo test --workspace                                   # everything
cargo test -p excalidraw-crossbuild-core --test golden -- --nocapture   # golden report
golden/setup.sh && golden/generate.sh [case]             # regenerate expected outputs (needs node + pnpm)
cargo bench -p excalidraw-crossbuild-ffi --bench display_list       # display-list timings on a generated 2,000-element scene
```

The golden runner also builds each step's display list with a cache kept across the case and without one, and requires both to be identical.

The web package is checked the same way through WebAssembly (see [web/README.md](web/README.md)):
- in Node.js, the API scenarios the Kotlin tests run (ported to TypeScript), and `exportSvg` against upstream's SVG for every golden render step;
- in Chromium, Firefox and WebKit (Playwright), the same scenarios, the Lit editor, and a conformance page. That page requires our `exportSvg`, run in the browser, to be byte-identical to upstream's for every golden render step (35 steps), and our canvas renderer to match that browser's rendering of upstream's SVG. Android's render comparison checks the same steps against the same SVGs with the same rule, and `scripts/conformance-report.mjs` combines all four platforms into one table. Every step passes in every browser (the worst differs by 0.025 % of its pixels) and on Android, apart from one understood difference.

```sh
(cd web/packages/excalidraw-crossbuild-web && pnpm test)   # Node.js
(cd web/apps/demo && pnpm test)                    # Chromium, Firefox, WebKit
ios/test.sh                                        # Swift: the API scenarios against the host library (Linux or macOS)
```

## Layout

- `crates/excalidraw-crossbuild-core`: the library. Module overview in `src/lib.rs`.
- `crates/excalidraw-crossbuild-fonts`: the Excalidraw fonts and a browser-compatible text measurer.
- `crates/excalidraw-crossbuild-ffi`: UniFFI bindings (Kotlin, Swift, and TypeScript over WebAssembly).
- `ios/`: the Swift package (bindings, renderer, editor view and tests) and a sample app; `.github/workflows/swift.yml` runs it on Linux, macOS and an iOS Simulator.
- `web/`: the npm packages (`excalidraw-crossbuild-web`, `excalidraw-crossbuild-lit`), the public example page, and the demo, conformance and test pages.
- `golden/`: harness that runs upstream code, with its cases and expected outputs.
- `docs/`: [format and semantics spec](docs/format-spec.md) and [prior-art evaluation](docs/prior-art.md).

## Licence

MIT. The code ports Excalidraw and several smaller libraries, whose notices are in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md). The bundled fonts are OFL-1.1 or MIT (see `crates/excalidraw-crossbuild-fonts`).
