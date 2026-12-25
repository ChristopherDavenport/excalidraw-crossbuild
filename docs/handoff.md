# Handoff

The state of the project and what comes next, for picking the work up in a new session. Read `AGENTS.md` (porting rules) and `README.md` (status, API, verification) first. This file holds what those don't: decisions taken, the roadmap, known gaps, and practical lessons.

Last updated: 2026-12-24, with the Swift CI running and the iOS drawing code tested in it.

## Where things stand

The library reads, normalizes, edits, renders and writes Excalidraw scenes exactly as upstream does. It is usable from Kotlin, and from TypeScript as WebAssembly (`web/`). Everything is committed on `main`.

| Commit | Content |
|---|---|
| `cc76602` | Milestone 1: model, restore, mutate, fractional indices, reconcile, text, rough, geometry and binding, actions, transforms, UniFFI |
| `d5871ff` | Sticky-note layout `bindings` option |
| `8f30aee` | Elbow arrows, frame geometry, freedraw hit tests, rendering and SVG export, `excalidraw-fonts`, Obsidian `.md`, copy fix, `android/`, `acceptance/`, `THIRD_PARTY_NOTICES.md` |
| `34d2b04` | MIT `LICENSE` |
| `02610b9` | Undo/redo (`history/`), sync increments |
| `c79fe8b` | Selection model, selection tool gestures, hit tests, transform handles, selection overlay |
| `182e25c` | Drawing sessions: the shape, frame, sticky-note, freedraw, line and arrow tools |
| `2417670` | Point editing and binding: binding while drawing and dragging arrow ends, the line editor |
| `b3a4662` | App state and files from the FFI, PNG export with the scene embedded |
| `41664a5` | Libraries (`.excalidrawlib`) and the skeleton API (`convertToExcalidrawElements`) |
| `57b3101` | Display-list caching per element, the freedraw path fix, the `display_list` benchmark |
| `df53b4a` | UniFFI 0.33 → 0.31.2, for ubrn |
| `14c619f` | The WebAssembly npm package, the Lit components, the demo and conformance pages, Node.js and three-browser tests |
| `350f353` | A throwing `TextMeasurer` fails the call and rolls it back instead of panicking (recoverable on wasm) |
| `5eac575` | Drag performance stage 1: `displayList(dark, viewport)` culls to the viewport, `ElementIndex` makes the build's lookups O(1); the web perf page |
| `e683407` | The Swift package `ios/`: bindings, the 32 API scenarios on Linux, the CI workflow for macOS and the iOS Simulator |
| `b4db19f` | Drag performance stage 2 (`DisplayListSession`, mirrors, per-item caches), one conformance report |
| `9a5ed8f` | Drag performance stage 3 on the web (`ItemBitmapCache`, atlas pages), the Lit editor's gaps (text editing, two fingers, hover, cursors, handles) |
| `40bf0f1` | Drag performance stage 3 on Android (`drawBitmaps`, `ItemBitmapCache.kt`), the sample's pinch zoom, GPU timings in `PerfTest` |

Checks after item 7:
- **Tests:** `cargo test --workspace` passes 681 tests and clippy is clean.
- **Golden:** 197 cases and 1373 steps exact, and every step's cached display list equals the uncached one. The only known gap in `KNOWN_GAPS` (`tests/golden.rs`) is the sticky note's label.
- **Kotlin on the JVM:** 39/39 pass (`JvmLibraryTest` runs on the JVM only, not on the emulator).
- **Emulator:** 38/38 pass (`DeviceApiTest`, `FontsTest`, `PngExportTest`, `RenderComparisonTest`, `PerfTest`). The render comparison shows only its known differences.
- **Acceptance (`SKIP_APP=1 acceptance/run.sh`):** exit 0.

Checks after the web package (UniFFI 0.31; see "Web (done)"): all of the above again, plus:
- **Node.js:** `web/packages/excalidraw-mobile`, `pnpm test`: 67 pass, 3 skipped (30/31 API scenarios, 35/37 golden SVG steps, smoke).
- **Browsers:** `web/apps/demo`, `pnpm test`: 9/9 in Chromium, Firefox and WebKit (conformance, API scenarios, editor).

Checks after the throwing-measurer fix:
- **Rust:** `cargo test --workspace`: 684 pass. Both clippy runs (workspace, wasm) are clean. Golden: 197 cases and 1373 steps exact.
- **Kotlin on the JVM:** 39/39 pass.
- **Emulator:** 38/38 pass, with `throwingMeasurerLeavesDocumentUsable` in `DeviceApiTest`. The render comparison shows only its known differences.
- **Acceptance (`SKIP_APP=1`):** exit 0, after rebuilding `corpus-gen`.
- **Web:**
  - Node.js: 68 pass, 2 skipped (the two frame-export golden steps).
  - Browsers: 9/9, with 31/31 API scenarios in each of Chromium, Firefox and WebKit.
  - Nothing is skipped for the throwing measurer any more.

Checks after stage 2 and the conformance report:
- **Rust:** 691 tests pass, both clippy runs are clean, and golden is 197 cases and 1373 steps exact.
- **Kotlin:** 40/40 on the JVM; 42/42 on the emulator (with `PictureCacheTest` and the new `RenderComparisonTest`). The sample builds.
- **Swift (Linux):** 33/33.
- **Acceptance:** exit 0.
- **Web:** Node.js 73 pass, 2 skipped. Browsers 9/9, with 32/32 scenarios in each. The perf page's cached draw is byte-identical to a fresh draw.
- **Conformance report:** no unexplained failures.

Checks after stage 3 on Android:
- **Emulator:** 45/45 (`BitmapCacheTest` added). The sample builds and runs.
- **Kotlin on the JVM:** 40/40.
- No Rust, web or Swift code changed.

Checks after stage 3 (web) and item 4 (web only; no Rust, Kotlin or Swift changed):
- **Node.js:** 73 pass, 2 skipped.
- **Browsers:** 11/11 in each of Chromium, Firefox and WebKit (conformance, 32/32 scenarios, editor, 4 gesture tests, 4 text-editing tests); `PERF=1` passes in all three.
- **Conformance:** every step within tolerance, and the bitmap-cached canvas within 0.039 % of the direct one.

Checks after item 3, the selection tool (2026-12-09):
- **Rust:** 790 tests pass, both clippy runs are clean, golden is 198 cases and 1387 steps exact.
- **Kotlin (JVM):** 49/49 (37 API scenarios). **Swift (Linux):** 38/38.
- **Web:** Node.js 78 pass, 2 skipped; browsers 48 pass, 3 skipped (perf) across Chromium, Firefox and WebKit, with `editor-lasso` and `editor-overlays`; `check-packages.sh` ok.
- **Acceptance (`SKIP_APP=1`):** exit 0.
- **Emulator:** 50/50; the render comparison shows only its known difference. The sample builds, and its Lasso button, driven with `adb input motionevent`, selected the 3 elements inside a loop.

Checks after the API gaps, frame names and Obsidian CRLF (2026-12-09):
- **Rust:** 729 tests pass, both clippy runs are clean, golden is 197 cases and 1373 steps exact.
- **Kotlin (JVM):** 48/48 (36 API scenarios, `JvmLibraryTest`, `FrameNameTextTest`). **Swift (Linux):** 37/37.
- **Web:** Node.js 77 pass, 2 skipped; browsers 12 specs in each of Chromium, Firefox and WebKit (36/36 scenarios, the new `editor-frame-name` spec); `web/scripts/check-packages.sh` ok.
- **Acceptance (`SKIP_APP=1`):** exit 0.
- **Emulator:** 49/49 (the 4 new scenarios; `BitmapCacheTest` and `PictureCacheTest` leave frame names out of their cacheable counts); the render comparison is all within tolerance. The sample builds.

Checks after drag performance stage 1:
- **Rust:** 689 tests pass, both clippy runs are clean, and golden is 197 cases and 1373 steps exact (with the culled comparison).
- **Kotlin:** 40/40 on the JVM; 39/39 on the emulator (with `PerfTest`). The render comparison shows only its known differences.
- **Acceptance:** exit 0.
- **Web:** Node.js 69 pass, 2 skipped. Browsers 9/9, with 32/32 API scenarios in each.

## Decisions the user made

- **Architecture:** a Rust core with UniFFI, rather than separate native Kotlin and Swift ports. The first milestone was the model and edit core.
- **Commits:** go directly on `main`, one commit per verified batch of work. Only commit when the user has asked or the batch was agreed. Run the full checks first.
- **Fonts must be OFL**, with no GPL. Liberation Sans 2.1.5 (OFL) replaces upstream's 1.05 (GPL), and the small width difference is documented as a `DEVIATION:`. Comic Shanns (MIT) is allowed.
- **Licence:** the project is MIT, © Christopher Davenport. Ported code is credited in `THIRD_PARTY_NOTICES.md`; keep it up to date whenever code is ported from a new source (MIT and BSD require the notices).
- **Obsidian:** the plugin is AGPL, so its code is never copied, only its file format implemented. The committed test drawings are CC0 or MIT, with their provenance in `crates/excalidraw-core/tests/data/obsidian/SOURCES.md`.
- **The current milestone is the editor engine:** what an app needs to match the web editor, with the UI itself staying native. Order agreed:
  1. ~~Undo/redo~~ (done).
  2. ~~Hit testing and a selection model~~ (done).
  3. ~~Drawing sessions~~ (done).
  4. ~~Point editing and binding~~ (done).
  5. ~~Files and appState access, PNG export with the scene embedded~~ (done).
  6. ~~Libraries (`.excalidrawlib`) and the skeleton API (`convertToExcalidrawElements`)~~ (done).
  7. ~~Display-list caching per element version~~ (done; see below).
- **After item 7 and the web package:** the user chose to work through these one at a time, in this order:
  1. ~~A throwing foreign `TextMeasurer` made recoverable on wasm~~ (done; see "A throwing measurer (done)").
  2. Drag performance. Measured first (see "Display-list caching"); the user agreed to two stages:
     - **Stage 1 (done, see "Drag performance stage 1"):** viewport culling and an indexed `ElementsMap`.
     - **Stage 2 (done, see "Drag performance stage 2"):** the incremental display list (`DisplayListSession`), with mirrors and per-item caches on Android (`Picture`) and the web (`Path2D`).
     - **Stage 3 (done, see "Drag performance stage 3"):** a bitmap per item at the current zoom, for zoomed-out drawing. The user asked for it because WebKit was still at 81 ms; the web came first, then Android (the user chose that over npm publishing).
  3. ~~One conformance report for every platform~~ (done; see "One conformance report (done)").
  The user then asked for stage 3 of item 2 and item 4, in that order.
  4. ~~The Lit editor's gaps: text editing (an overlay textarea), two-finger pan and zoom, hover `pointerMove`, a real rotation handle~~ (done; see "The Lit editor's gaps (done)").
  5. npm publishing:
     - set the repository URL, versions and the files list;
     - check the package from a fresh Vite app and in plain Node;
     - consider `@ubjs/worker`.
     It needs the user's answers first: the repository URL (the remote is now `ChristopherDavenport/excalidraw-crossbuild`), the package names (free on npm, or scoped?), and the first version.
     - **Done without those answers:** the files list with the licences, and the fresh Vite app and plain Node checks (`web/scripts/check-packages.sh`, passing in all three browsers). See "Packaging" in `web/README.md`.
     - **`@ubjs/worker`, considered:** not for the first release. It needs `--async` bindings (a second, all-Promise API) and would put callbacks across threads. It could be an opt-in entry point later.
     - **Left:** the repository URL (`package.json` has `https://github.com/christopherdavenport/excalidraw-mobile`, unconfirmed), the names and the version, `publishConfig`/provenance, and the publish itself.
- **2026-12-09: not releasing yet.** The user asked to commit the packaging work (`6a04095`) and then "run down all of" the open items, in this order:
  1. ~~The API gaps~~ (done; see "API gaps (done)").
  2. iOS: the renderer and editor are written and tested in CI (2026-12-24). Left: the sample app.
  3. ~~The selection tool's missing features~~ (done; see "Selection tool, item 3"): Alt-drag duplication, the lasso, the arrows' focus-point handles and label dragging, cropping, grid and object snapping for drags.
  4. ~~Smaller items~~ (done 2026-12-09): history sharing unchanged elements, library thumbnails, Obsidian CRLF, SVG font inlining; see "Smaller items (done)".
  5. Pre-release checks: OFL reserved names (renamed for now; **the final decision is open, before release**, see "Known gaps"), and Safari measurement (needs a Mac).
- **iOS / Swift (the user's choice, after stage 1 of item 2):** first the Swift API tested on Linux (done, see "Swift (done)"), then CI on GitHub for the iOS build and the simulator (done, 2026-12-24). The renderer and editor are written; not yet decided: when to write the sample app.
- **Web:** the core is also a package "that can be used like the others": the same API, from the same UniFFI annotations, as an npm package. There is a Lit web-component stack, and a conformance page showing it matches upstream in every browser. Done; see "Web (done)".
  - **UniFFI 0.31, for ubrn:** the user chose to move the project from UniFFI 0.33 to 0.31, because ubrn (uniffi-bindgen-react-native) supports only 0.31. We used nothing from 0.32 or 0.33. Upgrade when ubrn does: 0.32 is tracked in ubrn's issue #449 and PR #468, 0.33 in issue #549. Keep the web build separate, so a lagging ubrn never blocks Kotlin or Swift. If it falls too far behind, a hand-written `wasm-bindgen` wrapper for the web package is the fallback. "We can always adjust later."

## Selection (done): how it fits together

- **Core:**
  - `actions/app_selection.rs` holds upstream's selection rules (`App.selection.ts`).
  - `actions/selection_tool.rs` holds the selection tool's pointer down, move, box selection, pointer up and double click (`App.selectionTool.ts`), as pure functions over `ElementsState`.
  - `geometry/transform_handles.rs` and `geometry/resize_test.rs` hold the handles and their hit tests.
  - `render/selection_overlay.rs` holds the borders and handles the interactive canvas draws.
- **FFI (`crates/excalidraw-ffi/src/selection.rs`):**
  - The document holds the selection, `zoom` and the form factor (phone by default).
  - `pointerDown`/`pointerMove`/`pointerUp` run the whole selection-tool gesture: a handle starts a transform, otherwise the gesture taps, drags or box-selects.
  - Each gesture commits `Eventually` while it runs, and `pointerUp` commits `Immediately` when upstream's `handleCanvasPointerUp` would `scheduleCapture`.
  - The selection is mirrored into the history app state, so undo/redo restores it.
- **Decision (mine, not the user's):** operations that took `ids` now take `Option<Vec<String>>`, with the selection as the default. The selection changes only where the web app's action changes it: delete, duplicate, group, ungroup, paste and create. Reorder, copy and set-property leave it alone even with explicit ids.
- **Golden for App-level code:** `golden/generate-app.test.tsx` renders the real `<Excalidraw/>` and drives it with upstream's `Pointer`/`Keyboard` test helpers. Cases named `app-*` run there. Prefer this to transcribing App methods.
- **Deviations to remember:**
  - Upstream's selection element draws an id and PRNG values on pointer down and on every box move. So after a selection gesture, test-mode ids and nonces drift from the web app's (harmless in production).
  - Alt-drag duplicates (`duplicate_dragged_selection` in `actions/duplicate.rs`, upstream's `duplicateDraggedSelection`; one undo step; the seeds drawn as upstream's overrides). Grid and object snapping, cropping and links are not in the gesture.
  - `selectionOverlay` draws handles at the given pointer size; upstream always draws mouse-sized ones.
  - `Eventually` selection changes (`select`, `clearSelection`) join the next undo step, as upstream's do.

## Drawing sessions (done): how they fit together

- **Core (`actions/drawing_tool.rs`):** pure functions over the elements, the selection and an `Option<DrawingSession>` (upstream's `newElement`, `multiElement` and the drawing parts of `selectedLinearElement` and `pointerDownState`):
  - `drawing_pointer_down`, `drawing_pointer_move`, `drawing_hover` (pointer up, placing points), `drawing_pointer_up` and `action_finalize`;
  - `ItemStyle` holds the `currentItem*` keys. Its default is production's (round edges); upstream's test mode draws sharp edges.
  - Each call returns a `DrawingOutcome`: the undo capture, whether the tool reverts, the line editor's element, a sticky note to label, and `update_scene_never` (an element removed without a history entry).
  - The module doc lists what the host must do around the calls: commit after each call and each half of a click, ask `drawing_hover_adds_point` first (upstream commits before that point is added), send removals to the store as a micro action, and prune deleted elements from the selection (`app_selection::drop_deleted`, upstream's `componentDidUpdate`).
- **FFI (`crates/excalidraw-ffi/src/drawing.rs`):** `setActiveTool`, `setCurrentItem`/`currentItem`, `setViewportSize`, pen mode, `finalizeDrawing`, `pointerCancel`, a `pressure` on pointer down and move, and `pointerUp` returning `PointerUp { selection, activeTool, editTextInContainer }`. The pointer events dispatch to drawing while a drawing tool is active or a drawing gesture is down.
- **Golden:** `app-draw-*` cases drive the real editor's tools. Cases with `"recordDrawing": true` also record the tool, `newElement`, `multiElement`, `selectedLinearElement`, pen mode, the touch flag and the store's macro and micro actions. The Rust runner keeps a store and history, as the editor commits after each event.
- **Deviations:**
  - There is no object snapping.
  - A sticky note returns `editTextInContainer`: the app edits the label with its own editor (`startTextEditing` is not ported).
  - The text, image, embeddable, eraser, laser, lasso and autoshape tools are not drawing tools.
  - FFI: `setActiveTool(Selection)` also drops a drawing session, where upstream leaves a stale `newElement`.
- **Upstream behaviour that surprised me:**
  - `Scene.triggerUpdate` draws a random `sceneNonce` on each scene update (`scene::trigger_update` makes the same draw). Loading the scene draws one too, so the first element's seed is the second number drawn.
  - The store draws an id and a nonce per durable increment, so drawn elements get ids `id0`, `id3`, `id6`…
  - `selection.clear()` is a batched `setState`. An `actionFinalize` in the same pointer down computes its result from the selection before the clear, and that result wins.
  - `pointsEqual` defaults to a tolerance of `PRECISION`, and its comparison is strict, so a tolerance of 0 never matches.

## Point editing and binding (done): how they fit together

- **Binding (stage A):**
  - `geometry/binding.rs` has upstream's binding strategy for a dragged arrow end (`getBindingStrategyForDraggingBindingElementEndpoints`, `_simple` path only), the elbow-arrow strategy and `snapBoundPointToGrid`.
  - `geometry/collision.rs` has `getHoveredElementForBinding` and its helpers.
  - `transform/arrow_binding.rs` has `bindOrUnbindBindingElement`.
  - `geometry/linear_element_editor.rs` has `pointDraggingUpdates`, which drawing and point editing share.
  - `geometry/arrow_stacking.rs` has `moveArrowAboveBindable`.
- **Line editor (stage B):**
  - `actions/line_editor.rs` holds `LinearElementEditor`'s editing operations and the App code that drives them. The operations are pointer down, point drag, pointer up, hover, box-selecting points, midpoints, adding, deleting and duplicating points, and an elbow arrow's fixed segments. The App code covers double click, `actionToggleLinearEditor` (Enter / Ctrl+Enter), `actionFinalize`'s editing branches, and delete and duplicate in the editor.
  - `ElementsState.selected_linear_element` is the full `LinearElementEditor`. The drawing session uses the same editor.
  - `render/selection_overlay.rs` has `get_line_editor_overlay`, which returns the point handles, midpoints and the hover highlight.
- **FFI:**
  - Binding: `setBindingPreference`, `setMidpointSnapping` and `suggestedBinding()`. `PointerModifiers.ctrlOrCmd` flips binding for that event.
  - Line editor: `lineEditor()`, `lineEditorHandles()`, `enterLineEditor()`, `exitLineEditor()` and `PointerAction.EditPoints`.
  - Pointer gestures route to the editor when a line or arrow is selected. `doubleTap` opens the editor or releases an elbow arrow's fixed segment.
  - While editing, `deleteElements()` / `duplicateElements()` with no ids act on the selected points.
- **Golden:** `app-draw-arrow-binding` and the `app-line-*` cases. Cases with `"recordLinearEditor": true` record the full editor and `suggestedBinding`. The `appKey` op presses a key.
- **Deviations:**
  - Only the `_simple` binding strategy is ported. That is upstream's default, since `COMPLEX_BINDINGS` is false. Not ported: `_complex`, the bind-mode timers and the skip mode.
  - Not modeled: focus-point handles of bound arrows, dragging an arrow's label, and re-wrapping a label while its points move.
  - Upstream's `componentDidUpdate` finalizes the editor when its line is deselected by undo, a remote change or the API. That isn't done: the host calls `action_finalize`.
  - A line selected through the API gets its editor when `enterLineEditor()` is called.
- **Upstream behaviour that surprised me:**
  - In upstream's test setup, jsdom pointer events reach the drag handler twice (window and canvas). The elbow-segment move runs before the target check, so each move bumps the version twice there. A real browser bumps once.
  - The runner reproduces the double bump with a second `line_editor::drag_fixed_segment` call. The FFI does one.
  - Inside the editor, a box drag selects points only when it has Shift and starts on the edited line. A drag from empty canvas leaves the editor.

## App state, files and PNG export (done): how they fit together

- **App state (`crates/excalidraw-ffi/src/app_state.rs`):** each setter commits with the capture of the web action it mirrors:
  - `setViewBackgroundColor` is `Immediately` (`actionChangeViewBackgroundColor`);
  - `setName` is `Eventually` (`actionChangeProjectName`), so a rename joins the next undo step and is never one on its own;
  - the grid setters are `Eventually`; history doesn't observe the grid keys, so they are never undone.
  - `name` lives in `scene.app_state` but isn't saved (`cleanAppStateForExport`). The default `Untitled-<date>` of upstream's `getName()` is left to the app.
  - `newEmpty()` now starts from `restore_app_state({})`, so a new file saves upstream's default app state.
- **Files (`excalidraw-core/src/files.rs`, `excalidraw-ffi/src/files.rs`):** `BinaryFileData`, `generate_id_from_file` (SHA-1, implemented in the module), `get_data_url`, `data_url_to_bytes` and `add_missing_files`. In the FFI: `fileIds`, `fileData`, `fileBytes`, `addFile` and `addFiles` (which makes upstream's `triggerUpdate` random draw). Files are not in history; `toJson` keeps only the files of non-deleted image elements. `SceneImages.fromDocument(doc)` (Kotlin) decodes through `fileBytes`.
- **PNG export (`render/export.rs`, `excalidraw-ffi/src/export.rs`):**
  - `config_export_dimension` is split out of `export_to_svg`, and the SVG output is unchanged.
  - `export_to_canvas` returns the pixel size (`max(1, round(exportWidth))`), the scale, the scroll offset, the painted background, the `clipToFrame` rectangle and the display list. The app paints it in that order (see the `CanvasExport` doc); `ExcalidrawPngExport.kt` does it on Android.
  - `embedSceneInPng` embeds `serializeAsJSON(restoreElements(elements), appState, files, "local")`, as `exportToBlob` does.
- **Golden:** `history-app-state-actions` replays the actions' captures in the store. The recorded app state holds only the observed keys, so it shows that the grid never enters history, not that it survives undo.
- **Deviations:**
  - The pixels come from the app: there is no rasterizer in the core.
  - SVG files are stored as given; upstream rewrites them through `normalizeSVG`.
  - `setGridSize` normalizes to 1-100; upstream's `updateScene` stores any value.
  - Export is always the whole scene. There is no "only selected", as with `exportSvg`.
- **Not done:** inserting an image as the web does (`insertImage`: a placeholder element, then the size from the decoded image). The app calls `addFile` and then `createElement("image", {fileId, width, height})`.

## Libraries and the skeleton API (done): how they fit together

- **Libraries, core (`library.rs`):**
  - `parse_library_json` (`isValidLibrary` + `parseLibraryJSON`: v1 `library` or v2 `libraryItems`) and `restore_library_items` (moved here from `restore/`, re-exported there);
  - `serialize_library_as_json` (v2, `source` as a parameter);
  - `merge_library_items`, `get_library_items_hash`, `distribute_library_items_on_square_grid`, `add_to_library` (`actionAddToLibrary`), and `insert_library_items`. Insertion duplicates each item on its own (`LibraryMenuItems.getInsertedElements`, so ids shared across items don't clash), then runs `distributeLibraryItemsOnSquareGrid` and `onInsertElements`, built on `paste_elements_with_context`.
  - `LibraryItem` keeps its keys in upstream's order (`{...item, elements}`), so saved files match.
- **Skeleton, core (`skeleton.rs`):** `convert_to_excalidraw_elements` ports all of `packages/element/src/transform.ts`. Its new binding helpers are `isEndBoundBeyondBindingArea`, `getBoundEndExtension` (`geometry/binding.rs`) and `bindBindingElementToFixedPoint` (`transform/arrow_binding.rs`).
- **FFI:**
  - `crates/excalidraw-ffi/src/library.rs` holds the `ExcalidrawLibrary` object plus `addToLibrary` and `insertLibraryItems`.
  - `crates/excalidraw-ffi/src/skeleton.rs` holds the free function `convertToExcalidrawElements` and `insertSkeleton`.
  - All inserts end in `Inner::finish_insert`: select the new elements (frames' children excepted), then switch to the selection tool and drop any gesture or drawing session, as `addElementsFromPasteOrLibrary` does.
  - `paste` now goes through it too, and also applies the grid, hit-tests the frame under the paste point, passes `preserveFrameChildrenOrder: true` (as `App.clipboard.ts`) and converts `programmaticAPI` skeleton clipboards.
- **Golden:**
  - library ops `parseLibrary`, `restoreLibraryItems`, `serializeLibrary`, `addToLibrary`, `mergeLibraryItems`, `libraryItemsHash`, `distributeLibraryItems`, `insertLibraryItems`. The harness mocks `Date.now()` to 1;
  - the `convertToExcalidrawElements` op;
  - cases `library-*` and `skeleton-*` (the latter from upstream's `transform.test.ts`).
- **Deviations:**
  - Malformed library input (`libraryItems` not an array, `elements` not an array) is rejected or dropped where upstream throws a TypeError or iterates a string.
  - Saved library elements use `Element::to_json`'s key order.
  - `add_to_library` with an empty selection is an error.
  - An unknown skeleton type is an error; upstream logs it and keeps the raw skeleton.
  - `renderEnvironment` is replaced by the measurer.
  - The FFI's `insertLibraryItems` errors on an unknown item id.
  - The viewport `fit` of `insertToEditor` is left to the app.
- **Not done:**
  - library thumbnails (apps draw `itemElementsJson`);
  - `#addLibrary=` URLs;
  - upstream's `Library` class (persistence adapter, `onLibraryChange` updates).

## Display-list caching (done): how it fits together

- **Measure:** `cargo bench -p excalidraw-ffi --bench display_list` builds the display list of a generated 2,000-element scene (`crates/excalidraw-core/tests/support/scene_gen.rs`, shared with the tests). It breaks the time down by element type, the FFI conversion and the UniFFI lowering, and times a drag (`pointer_move` and `display_list` per step). On Android, `PerfTest` (emulator) times the same calls from Kotlin.
- **The surprise:** about 90% of the old build was `get_svg_path_from_stroke`. It formatted each freedraw outline as an SVG path string (JS number formatting plus `trim_decimals`), which only the SVG export uses. `FreedrawShape::Stroke` now holds only `outline`, and `static_svg` builds the path (`DEVIATION:` in `render/shape.rs`). That cut the uncached build from ~105 ms to ~30 ms. The SVG export still pays the cost: it is the slowest part of `exportSvg` on freedraw-heavy scenes.
- **Core (`render/display_list.rs`):**
  - `DisplayListCache` and `build_display_list_cached`. `build_display_list` is the uncached path, and both share one builder.
  - An entry per element id holds a clone of the element, its primitives and its absolute coords. A hit needs `version`, `versionNonce` and full `Element` equality, so edits, undo/redo, reconcile and replaced scenes can't return a stale fragment. Ids not drawn in a build are dropped.
  - The config key is the theme, the canvas background (outline arrowheads), `is_exporting`, `frame_rendering`, the embed validation status and `custom_font_metadata_generation()` (`text/font.rs`). Any change clears the cache.
  - Not cached: embeddables and iframes, with their placeholder labels (the label draws ids from `env` on every build), and the sticky-note footer (it shows the date).
  - The transform, opacity, frame clip and arrow-label `clip_out` depend on other elements, so they are computed on every build. A text element's coords are too, since they depend on an arrow container.
  - `DisplayItem.primitives` is `Arc<[Primitive]>`, shared with the cache, so a warm build copies nothing. This is the one public-type change. The FFI converts primitives by reference (`From<&core::Primitive>`).
  - `DEVIATION:`s: upstream's `ShapeCache` is a `WeakMap` keyed by the element object; ours is keyed by content. Zoom is not a key, because the list is in scene coordinates.
- **FFI:** `Inner.display_list_cache` holds one cache per theme, so alternating themes doesn't thrash. `display_list(dark)` is cached. The non-exported `display_list_uncached(dark)` is for tests and the bench. No new knobs are exported.
- **Tests:**
  - `display_list.rs` unit tests;
  - `tests/display_list_cache.rs` in core (the 2,000-element scene, cold, warm and after 20 edits);
  - `crates/excalidraw-ffi/tests/display_list_cache.rs`, which drives one document through creates, drags, resize and rotate, styles, text, groups, z-order, duplicate, delete, undo/redo, the drawing tools, the background, theme flips and reconcile (including a same-version remote with different content), and compares cached with uncached after every step;
  - the golden runner (`check_display_list_cache`), which keeps a cache per case across all steps and compares it with the uncached build on every step of all 197 cases, in both themes.
  - Breaking the hit test on purpose (hitting by id only) fails all three.
- **Timings (host, x86_64, release; median ms):**

  | | before (`40eaf67`) | freedraw fix only | cached |
  |---|---|---|---|
  | Full build, core | ~104 | ~30 | 32.6 cold, 3.9 warm |
  | Drag step: `display_list` after one element moved (FFI, end to end) | ~105-112 | ~32 | 7.3 |
  | Drag step: `pointer_move` (includes the store commit, ~1 ms) | 1.4 | 1.4 | 1.5 |

  Of the cached 7.3 ms, ~4 ms is the build and ~4.5 ms is the FFI copy: the conversion to FFI types (2.3 ms) and the UniFFI lowering into a 13 MB buffer (2.1 ms).
- **Timings (emulator, `PerfTest`, 2,000 elements, 110k path commands):** `displayList` 87 ms before; 65 ms cold, 44.5 ms warm and 43 ms after a move now. Canvas drawing takes 37-52 ms per frame. On the host, the Rust side of this smaller list takes a few ms, so most of the remaining ~43 ms is UniFFI lifting the list into Kotlin objects (one per path command).
- **What dominates a drag now:** not the display list or the history snapshot. It is the per-frame copy into Kotlin plus the full Canvas redraw. The candidates below are proposals and are not agreed:
  - an incremental FFI call that returns only the items whose fragment changed since a given list (plus the paint order), so Kotlin keeps unchanged items;
  - a per-item `Picture`/`RenderNode` cache in `ExcalidrawCanvasRenderer`, upstream's `elementWithCanvasCache` on the app side;
  - culling to the viewport, as upstream's `getVisibleElements` does.
- **Measured again for item 2 (2026-12-06):** `PerfTest`'s 2,000-element scene (109,877 path commands), ported to `web/apps/demo/perf.html` (`PERF=1 pnpm exec playwright test perf`). One drag step, median ms:

  | | move | `displayList` | of which the lift into JS/Kotlin | draw at 1:1 | total |
  |---|---|---|---|---|---|
  | Android emulator | 7.0 (`moveElements`) | 54.7 | most (Rust side a few ms) | 38.3 (2048 px) | ~100 |
  | Chromium | 0.9 | 8.5 | 9.2 | 8.5 (1400×900) | 18.2 |
  | WebKit | 1 | 10 | 8 | 23 | 35 |
  | Firefox | 4 | 34 | 18 | 13 | 51 |

  - Host Rust (the bench's own scene, 350k commands): `pointer_move` 1.5, `display_list` 6.9. That is a warm build of 4.3, conversion 1.8 and lowering 1.8.
  - Most of a warm build is `ElementsMap` lookups. `ElementsMap::get` is a linear `rposition` scan (upstream's is a `Map`), and the per-element frame, frame-clip, bound-text and text-coords lookups each cost about 0.6 ms.
  - Firefox runs the wasm 4–7× slower than Chromium (`open` 237 against 32 ms); not investigated.
  - At 1:1 a phone or browser viewport shows about a tenth of the scene, yet everything is lifted and drawn.
- **Memory:** the cache keeps each element and its primitives resident: about 20 MB of path commands on the 2,000-element bench scene, mostly freedraw outlines. Upstream keeps its shapes and canvases resident too. There is no API to clear the cache. Dropping the document frees it.

## Web (done): how it fits together

- **Build:** `scripts/build-web.sh`; details in `web/README.md`.
  - `crates/excalidraw-ffi` builds for `wasm32-unknown-unknown` with `uniffi-runtime-wasm` and UniFFI's `wasm-unstable-single-threaded` feature. The dependencies are target-gated in its `Cargo.toml`, with `extern crate uniffi_runtime_wasm as _;` in `lib.rs`.
  - `ubrn build wasm2` generates the TypeScript from the `.wasm`'s metadata.
  - ubrn is the npm package `uniffi-bindgen-react-native` 0.31.0-8, compiled from source by the first `npx ubrn`. It needs a `repository` field in `package.json`; ours is a placeholder until the repo has a remote.
- **Clock and entropy:** `env.rs`'s `platform` module uses `js_sys::Date::now()` and `crypto.getRandomValues` (`wasm-bindgen`) on `wasm32-unknown-unknown`, and std elsewhere.
  - Because the crate then links wasm-bindgen, ubrn runs `wasm-bindgen` on the module. Its CLI must be exactly the version in `Cargo.lock`; `build-web.sh` checks that.
- **Package `excalidraw-mobile`:**
  - the generated API plus `init()`;
  - a Canvas 2D renderer (`src/canvas-renderer.ts`), ported from `ExcalidrawCanvasRenderer.kt`. One difference: item opacity is `globalAlpha`, as upstream's `renderElement` does, rather than a layer;
  - `src/ubrn-fixes.ts`, explained below;
  - the build is esbuild for the bundle, tsc for the `.d.ts`, and a copy of the `.wasm`.
- **Package `excalidraw-mobile-lit`:** `<excalidraw-view>` and `<excalidraw-editor>`.
  - They drive `pointerDown`/`pointerMove`/`pointerUp`, draw the selection overlay and line-editor handles, and handle undo, redo, delete, wheel pan and zoom.
  - Text editing, two-finger pan and zoom, hover and cursors, and upstream's handles were added with item 4; see "The Lit editor's gaps (done)".
- **Demo and tests (`web/apps/demo`):** Vite pages `conformance.html`, `editor.html` and `scenarios.html`, and Playwright 1.55.1 in Chromium, Firefox and WebKit. See `web/README.md` for the conformance method.
  - The API scenarios are `web/packages/excalidraw-mobile/test/api-scenarios.ts`, ported from `ApiScenarios.kt`. Keep the two in step when adding scenarios.
- **ubrn problems found:**
  - `FfiConverterObjectWithCallbacks` doesn't override `writeIntoCursor`, so a JS object for a `with_foreign` trait fails inside an `Option`, list or record. That covers every `measurer` parameter. `src/ubrn-fixes.ts` patches the prototype at import. Worth reporting upstream; remove the patch once fixed.
  - The generated `ExcalidrawDocumentLike` interface drops the class's default arguments, so typed callers pass them explicitly.
- **Panics on wasm:** a Rust panic can't unwind on `wasm32-unknown-unknown`. A throwing JS `TextMeasurer` used to abort the module; it no longer panics (see "A throwing measurer (done)").
- **Size:** `excalidraw_ffi.wasm` is 4.9 MB (2.0 MB gzipped), mostly fonts.
- **Not done:**
  - npm publishing;
  - running the web package in a Web Worker (ubrn's `@ubjs/worker` exists);

## A throwing measurer (done): how it fits together

- **The callback:** `TextMeasurer.line_width` returns `Result<f64, MeasureError>`. `MeasureError` implements `From<UnexpectedUniFFICallbackError>`, so any exception from Kotlin, Swift or JS becomes `MeasureError::Failed` rather than a panic. ubrn's `uniffiTraitInterfaceCallWithError` reports a JS throw as `CALL_UNEXPECTED_ERROR`. Implementations that don't declare `throws` still compile in Kotlin and Swift, and the TS interface is unchanged.
- **The core stays infallible.** Its `TextMeasurer` is used in 24 files, and making it return `Result` would move us away from upstream's structure. Instead, the FFI's `Measurer` adapter (`crates/excalidraw-ffi/src/lib.rs`) does three things on the first failure:
  - it records the failure in a thread-local (callbacks run on the calling thread);
  - it finishes the call with the bundled fonts' widths, without asking the app again;
  - at the end of the call, `take_failure` clears its character-width cache (`CharWidthCache::clear`, a small addition to the core).
- **Rolling back:**
  - Calls that change the document and measure use `edit_measured`/`edit_measuring` (or `EditGuard::measure`, which `pointer_move` calls only once a gesture is under way).
  - With an app's measurer, the guard copies the state a call can change (`Rollback`: the scene, selection, gestures, drawing session, history app state; for undo/redo also the store and history).
  - `check_measure` restores that copy, skips the commit and returns `Failed("the text measurer failed: …")`. `Drop` does the same for a call that returns early without checking.
  - With the bundled measurer nothing is copied: it can't fail.
- **Calls with no change to undo:**
  - `open`, `exportSvg`, `exportCanvas`, `embedSceneInPng`, `ExcalidrawLibrary.fromJson` and `convertToExcalidrawElements` use `Measurer::run` and just fail.
  - `createElement` and `reconcile` only measure before they change anything, so they do the same.
- **Calls that can't fail:**
  - `moveElements`, `bindText`, `unbindText`, `undo` and `redo` keep their signatures, so Swift callers need no `try`. They roll back and return "no change" (`()`, `false`, an empty list).
  - The display list is drawn with the fallback widths, and the theme's display-list cache is dropped.
- **Not rolled back:** the environment's random draws (ids and seeds drift, as after any call) and the display-list cache (keyed by content).
- **Cost:** with an app's measurer, every measuring call clones the scene first (for undo/redo, also the store and history). That includes each drag or resize step of `pointer_move`; drawing moves skip it. Not measured; the bundled measurer pays nothing.
- **Tests:**
  - `crates/excalidraw-ffi/tests/api.rs` (`failing_measurer_*`): failure, rollback of text edits, a resize and undo with both stacks, and recovery.
  - the `lib.rs` unit test of the adapter's fallback and cache clearing.
  - `throwingMeasurerLeavesDocumentUsable`, now run on the JVM, the emulator, Node.js and the three browsers.

## Drag performance stage 1 (done): how it fits together

- **Culling:**
  - `DisplayListConfig.viewport` holds the scene rectangle on screen; the cache's `ConfigKey` ignores it.
  - `build` skips elements whose bounds miss it. That ports `isElementInViewport` (`geometry/viewport.rs`) and `Renderer.getVisibleCanvasElements`. Bound text goes with its container, and iframe-likes are culled too.
  - The caller passes the rectangle in scene coordinates, rather than upstream's zoom, scroll and offsets.
- **Bounds cache:** `getElementBounds` of a line or arrow generates its rough curve. So a `CacheEntry` also keeps the element's bounds (`ElementBounds.boundsCache` upstream), and an off-screen element gets a bounds-only entry.
  - Entries are now dropped only when their element leaves the scene, not when it isn't drawn, so panning regenerates nothing.
  - `DisplayListCache::len` counts fragments.
- **FFI:** `displayList(dark, viewport: Bounds? = null)`.
  - Kotlin and Swift callers compile unchanged.
  - TypeScript callers typed as `ExcalidrawDocumentLike` must pass `undefined`, since the interface drops defaults.
  - The Lit view passes `visibleScene()`, and its fit uses the whole list. The Android sample passes the view's rectangle through the inverse of its matrix.
- **`ElementIndex`** (`geometry/type_checks.rs`): an id → position `HashMap` borrowed by `ElementsMap` (`index.map()`), so `get` is O(1) as upstream's `Map`.
  - The slice is borrowed for the index's lifetime, so it can't go stale.
  - Only the display-list build uses it so far. Other hot paths (`pointer_move`, binding, hit tests) still scan; they can adopt it where a pass makes many lookups.
- **Tests:**
  - core: culling and panning keep fragments; a moved element enters the view; the index finds what a scan finds;
  - `viewport.rs` unit tests;
  - golden: every step is also compared cached against uncached, culled to the scene's top-left quarter;
  - `crates/excalidraw-ffi/tests/display_list_cache.rs`: two viewports after every change, with each culled list required to be an in-order subset of the whole one, and a check that the viewports really cut;
  - the API scenario `displayListCulledToTheViewport` (Kotlin and TS).
- **Measurements:** the bench and both perf pages also time the culled list now. The web perf page (`web/apps/demo/perf.html`, opt-in `PERF=1`) is new in this batch.
  - **Host bench:**
    - the warm cached build fell from 4.3 to 0.69 ms (the index);
    - `display_list` end to end from 6.2 to 3.5 ms;
    - a 1400×900 viewport (71 of 2,000 items) takes 0.48 ms, and about 1.1 ms per drag step.
  - **Drag step with the list culled to the screen,** median ms (before → after):

    | | before (whole list) | culled | of which list / draw |
    |---|---|---|---|
    | Android emulator (2048 px window, 234 items) | ~100 | 12.5 | 2.9 / 6.7 (move 2.6) |
    | Chromium (1400×900) | 17.9 | 4.8 | 1.3 / 2.8 |
    | WebKit | 39 | 14 | 2 / 11 |
    | Firefox | 51 | 12 | 4 / 4 |
- **Stage 2** covers the zoomed-out case, where nothing is culled: see the next section.

## Drag performance stage 2 (done): how it fits together

- **Rust (`crates/excalidraw-ffi/src/display_list_session.rs`):** `doc.displayListSession(dark)` returns a `DisplayListSession`, one per consumer.
  - `update(viewport)` returns a `DisplayListDelta`: `order`, all keys in paint order; `changed`, the `KeyedDisplayItem`s that are new or differ from what this session last sent; `backgroundColor`; and `reset`, set on the first update and after `reset()`.
  - Applying the deltas in sequence gives exactly `displayList(dark, viewport)`.
  - Keys: the element id. An embeddable's placeholder label, whose id is drawn from `env` on every build, gets `<embeddable id>#label`, so labels are resent each update. A key that is already taken gets `#` appended.
  - Change detection: `Arc::ptr_eq` on the primitives (shared with the display-list cache), then deep `==`; the transform, clips, opacity and link are compared by value. NaN only makes an item resend.
  - The session holds an `Arc<ExcalidrawDocument>` and a `Mutex` around what it last sent. The document is locked only during the build, and the session is never locked from the document, so the two can't deadlock.
  - It changes only what is sent, not what is drawn, so it isn't a DEVIATION.
- **Clients:**
  - `DisplayListMirror` in Kotlin (`android/excalidraw/.../DisplayListMirror.kt`) and in TS (`web/packages/excalidraw-mobile/src/display-list-mirror.ts`) applies the deltas.
  - Unchanged items keep their object identity, which the render caches key on.
  - A delta naming a key the mirror never received throws: `clear()` the mirror and `reset()` the session.
- **Android cache:** `ExcalidrawCanvasRenderer.drawCached(canvas, list)` keeps one `Picture` per item, keyed by the identity of its primitives list. `draw()` stays uncached.
  - An item is recorded the second time it's drawn, so a dragged element is never recorded.
  - Items with images are never cached, because bitmaps load lazily.
  - The cache keeps only the items of the last list drawn.
  - Pictures are recorded with a cull rectangle at (0, 0), yet content often sits at negative local coordinates. That relies on Android playing pictures back op by op: `SkiaCanvas::drawPicture` → `picture.playback`, which hardware rendering's `SkiaRecordingCanvas` inherits. `PictureCacheTest` checks it on a bitmap canvas only. If hardware rendering ever culls, record with a translated origin.
  - `PictureCacheTest` requires cached and direct drawing to give identical bitmaps on all 17 golden scenes, before and after an edit.
- **Web cache:** `canvas-renderer.ts` keeps a `WeakMap` from `DisplayItem` to its `Path2D`s (paths and clips). It's automatic, and it assumes items are never edited in place.
  - The perf page compares a cached draw with a fresh list's, byte for byte, in all three browsers.
- **Callers:** the Lit view and the Android sample draw through a session and mirror, with `update(visibleScene())`, so culling stays. The Lit view frees its session (`uniffiDestroy`) when the doc or theme changes.
- **Tests:**
  - `display_list_session.rs` unit tests;
  - in `tests/display_list_cache.rs`, eight sessions (two documents, two themes, whole and culled) applied after every change, plus a drag that may send only 1–2 items per step;
  - `web/packages/excalidraw-mobile/test/display-list-mirror.test.ts`;
  - `PictureCacheTest` (three device tests).
  - The scenario lives in the vitest file and the Rust test only, not in the shared API scenarios.
- **Measurements:** a zoomed-out drag of one element in the 2,000-element scene, the whole scene in view, median ms per step:

  | | before (`pointerMove` + `displayList` + draw) | session + cache (with `pointerMove`) | of which update / draw |
  |---|---|---|---|
  | Host Rust (bench) | 5.9 (build 3.5 + lowering 2.4) | 2.2 | 2.1 + 0.07 lowering (56 KB against 13 MB) |
  | Android emulator (`PerfTest` alone) | 86 | 26 | 3.0 / 19.7 |
  | Chromium | 36 | 24 | 1.9 / 21 |
  | Firefox | 67 | 30 | 5 / 20 |
  | WebKit | 102 | 81 | 2 / 77 |

  Each step sends one item. Zoomed out, the draw is now the cost: rasterizing ~110k path commands. The `Path2D` cache saves only 10–25 % there, and a `Picture` about half. Upstream's answer is a bitmap per element at the current zoom (`renderElement.ts`'s `elementWithCanvasCache`); that would be stage 3, if needed.

## Drag performance stage 3 (done): how it fits together

- **What:** a bitmap per display item at the current zoom, upstream's `elementWithCanvasCache` (`renderElement.ts`: `generateElementWithCanvas`, `generateElementCanvas`, `drawElementFromCanvas`, `canSnapElement`). It is `ItemBitmapCache` in `web/packages/excalidraw-mobile/src/canvas-renderer.ts`, opt-in through `drawDisplayList(ctx, list, { bitmaps, zooming })`. Exports and the conformance canvas don't use it.
- **Rules:**
  - An item is drawn directly the first time, and gets its bitmap the second time it is drawn at the same scale (by object identity, so through a mirror). The dragged element is a new item each frame and never makes one; upstream makes one per frame.
  - A bitmap made at another scale is made again, except while `zooming` (upstream's `shouldCacheIgnoreZoom`), when it is drawn scaled. The Lit view sets it on wheel and pinch zoom steps (`zoomGestureStep`) and clears it 300 ms after the last one, as `resetShouldCacheIgnoreZoomDebounced`.
  - Unrotated and right-angle items are blitted on whole device pixels without smoothing, as `canSnapElement`. Better than upstream: each bitmap is made with its origin on a device pixel of the view at that moment, so a still view is the direct drawing pixel for pixel. Upstream rasterizes at whatever sub-pixel phase the element has, which gave 0.3-2.9 % differing pixels on the golden scenes before this was added.
  - Items with images are never cached. Limits are upstream's (16,777,216 px and 32,767 px per bitmap, scaled down beyond), plus a total budget (`maxTotalPixels`, 128 MB). The cache keeps only the items of the last list drawn.
  - `DEVIATION:`s (in the class doc): opacity applies to the bitmap as a whole (as upstream's interactive canvas, unlike its export), and each item is snapped on its own, where upstream snaps a bound label to its container's grid.
- **Atlas pages, the surprise:** WebKit pays about 80 µs per `drawImage` of a distinct small canvas or `ImageBitmap`. 2,000 separate bitmaps took 160 ms to draw (30 ms in the perf page), the same from one atlas 4 ms; Chromium and Firefox don't care. So bitmaps up to 512 px share 2048 px pages (shelf packing, 2 px gutters; a page's space is reused when it empties; the emptiest page is evicted at the budget), and larger ones get their own canvas. A frame makes all its new bitmaps before drawing any, so no page is written after being drawn from in that frame (WebKit would copy it). `ImageBitmap` (`transferToImageBitmap`) was tried first and didn't help WebKit. The micro-benchmark is `web/apps/demo/scratch/blitbench.mjs` (gitignored).
- **Per-item blit without save/restore:** the item's matrix is composed with the view's by hand (`itemMatrix`); only items with a frame clip or `clipOut` go through `save`/`enterItem`/`restore`.
- **Measurements:** the zoomed-out drag of `perf.html` (2,000 elements, the whole scene at 2048/8000), median ms per step:

  | | stage 2 draw (`Path2D` cache) | bitmaps draw | step total, stage 2 → bitmaps | making all bitmaps (one frame) | zoom step (scaled) | frame after a zoom |
  |---|---|---|---|---|---|---|
  | Chromium | 21.2 | 9.5 | 24.7 → 12.3 | 42 | 12.8 | 44 |
  | Firefox | 22 | 10 | 29 → 20 | 61 | 15 | 67 |
  | WebKit | 78 | 7 | 81 → 11 | 93 | 8 | 105 |

  Firefox's remaining step time is its slower wasm (`pointerMove` and `session.update`, 5 ms each). The frame after a zoom remakes every bitmap at once, as upstream does; spreading that over frames would need the view to schedule follow-up draws (not done).
- **Checks:**
  - the conformance page paints every golden render step through the cache too and requires ≤ 0.15 % differing pixels by the usual rule: worst 0.005 % (Chromium, Firefox) and 0.039 % (WebKit);
  - `perf.spec.ts` requires the zoomed-out bitmap frame to be within 1 % of pixels off by > 32 and 0.05 % off by > 128 of a direct draw (measured 0.19 % and 0.000 %).
- **Android (done after the web, at the user's request):** `ExcalidrawCanvasRenderer.drawBitmaps(canvas, list, view, zooming)`, with the cache in `android/excalidraw/src/main/kotlin/excalidraw/mobile/ItemBitmapCache.kt`. The same rules, atlas and pixel alignment as the web, with these differences:
  - The caller passes `view` (scene to canvas pixels) and has already applied it to the canvas: a hardware canvas doesn't report its matrix reliably (`Canvas.getMatrix` is deprecated for that reason).
  - Keyed by the identity of the item's `primitives` list, as `drawCached`.
  - Opacity matches the direct path exactly, since `draw` already uses a layer (`saveLayerAlpha`).
  - The atlas matters more here: HWUI uploads each distinct `Bitmap` as a texture.
  - The default budget is 64 MB (`maxBitmapPixels`, 16,777,216). Bitmaps are left to the GC, never `recycle()`d: a recorded display list may still draw them.
  - `drawCached` (pictures) stays.
- **Android sample:** draws with `drawBitmaps`, and has a pinch zoom (`ScaleGestureDetector`) that sets `zooming` until 300 ms after the last step.
- **Android tests:** `BitmapCacheTest` (3 device tests):
  - every golden scene plus a coded one (rotations, a right angle, opacity, text, dashes, negative coordinates), at the export scale and ×0.37, before and after an edit, by the conformance rule: worst 0.0497 %;
  - the first draw is identical to `draw`;
  - zooming keeps and scales the bitmaps, which are made again afterwards;
  - over budget, everything is drawn directly and identically.
- **Android timings** (`PerfTest`, emulator, zoomed-out drag, median ms):

  | | picture cache | bitmaps |
  |---|---|---|
  | software canvas (the existing measurements) | draw 19.7-21.4, step 25.9-30.4 | draw 11.8, step 17.9 |
  | GPU: HWUI into an `ImageReader` (SwiftShader), one frame | 230 (no cache: 265) | 26 |

  - Making all 1,999 bitmaps (2 atlas pages) takes one frame of 88-123 ms (software), and so does the frame after a zoom.
  - The GPU rows are new (`HardwareTarget` in `PerfTest`, API 29+). They are the realistic case for a `View`: pictures replay ~110k path commands per frame there.
  - Emulator timings are noisy; the maxima reach hundreds of ms.
  - Not checked: pixel equality on the GPU path (only the software canvas is compared).

## The Lit editor's gaps (done): how they fit together

All in `web/packages/excalidraw-mobile-lit/src/`; the user-facing description is that package's README.
- **Text editing** (`text-editor.ts`, `TextEditorController`): a `<textarea>` over the element, as upstream's `textWysiwyg`/`updateWysiwygStyle`.
  - It opens on a double click or touch double tap where `doc.doubleTap` says (`DoubleTapOutcome.editText`), with the component's own `text` tool, and on a drawn sticky note (`edit-text` is now cancelable).
  - The view's `hiddenElementIds` skips the edited element.
  - Commit is `setText`, or `createElement("text")` (+ `bindText` for a label).
  - `DEVIATION:`: the text is applied at commit, not per keystroke, since each `setText` is an undo step. A new label is one step (`createElement(..., UndoCapture.Eventually)`, then `bindText`).
  - Font names and line heights for new text are a TS copy of upstream's constants (`fontFamilyCss`), not read from the core.
  - A blur within 500 ms of opening refocuses the textarea, because a touch tap's compatibility mouse events would otherwise close it at once.
  - Undo after clicking away: the first Ctrl+Z restores the selection the click cleared, the second the text (the test checks both; selection changes are in history, as upstream).
  - Not covered by tests: touch double tap, the touch text tool, rotated text.
- **Two fingers** (`excalidraw-editor.ts`, `startPinch`/`movePinch`): upstream's `updateGestureOnPointerDown`/`updateMultiTouchGesture`. The second finger ends the first one's gesture (a drawing through the core's second `pointerDown`, a selection gesture with `pointerCancel`). The zoom is the starting zoom × the distance ratio about the center; the scene stays under the fingers, where upstream pans by twice the center's movement. Zoom steps mark `zoomGestureStep` for the bitmap cache.
- **Hover:** with no button down, a mouse or pen sends `pointerMove` while a line is placed point by point or the line editor is open. The cursor follows upstream's `getCursorForResizingElement` (`resizeCursor`, turned with the single selected element), `grab`, `move`, a pointer on a line point, and a crosshair for drawing tools.
- **Handles:** upstream's `renderTransformHandles`: a circle for the rotation handle, `roundRect` squares (radius 2/zoom, not rotated) for the rest.
- **Form factor (a bug found by the hover test):** the FFI's default form factor is phone, which also makes it a touch screen, so a mouse click with the line tool drew a fixed-length line. The editor now calls `setFormFactor`: desktop when the primary pointer is fine, else upstream's `getFormFactor` breakpoints. The core still switches to touch at the first touch or pen pointer, as upstream does. Kotlin and Swift apps choose their own.
- **Tests:** `web/apps/demo/tests/editor-gestures.spec.ts` (pinch, second finger, hover, cursors and handle pixels; touch as synthetic `PointerEvent`s) and `editor-text.spec.ts`. `setPointerCapture` is now guarded, as it throws for synthetic pointers.

## Swift (done): how it fits together

- **Package (`ios/`):** `ExcalidrawMobile`, the UniFFI-generated Swift over `crates/excalidraw-ffi`. `Package.swift` picks the library by host:
  - **Linux:** a `systemLibrary` target `excalidraw_ffiFFI` (the generated header plus a module map that links `excalidraw_ffi`), with `-L`/rpath to `target/release`.
  - **Apple:** a `binaryTarget` on `ios/ExcalidrawFFI.xcframework`, which `scripts/build-ios.sh` now builds into `ios/` with iOS, Simulator and macOS slices (it used to write `dist/ios`).
  - `ios/generate.sh` builds the host library and generates the bindings; `ios/test.sh` runs it, then `swift test`. The generated files and the XCFramework are gitignored.
- **Tests:** `Tests/ExcalidrawMobileTests/ApiScenarios.swift` ports all 32 Kotlin scenarios, with the same names, order and assertions, and no deviations. There is also a smoke test.
  - Threads are real threads.
  - The throwing-measurer scenario throws both a plain Swift error and `MeasureError`.
  - Keep it in step with `ApiScenarios.kt` and `api-scenarios.ts`.
- **CI (`.github/workflows/swift.yml`):**
  - Linux: the `swift:6.4-noble` container plus rustup, then `ios/test.sh`.
  - macOS 15: `build-ios.sh`, `swift test`, then `xcodebuild test` on the first available iPhone simulator. The scheme is picked from `xcodebuild -list`, as its name (`ExcalidrawMobile` or `ExcalidrawMobile-Package`) couldn't be checked here.
  - Both jobs pass since `1dc7588` (2026-12-24); the scheme is `ExcalidrawMobile-Package`. The first runs needed `gcc` in the swift image, a test helper not named `value` (it clashes with an `XCTestCase` method on Apple), and no `CGColor.black` (macOS only).
- **What the generated Swift API does** (found by the port):
  - A callback that throws any Swift error becomes `MeasureError::Failed` with `String(describing: error)` as the reason; it doesn't crash.
  - `ExcalidrawError` cases are capitalized (`.Failed(reason:)`). Read `reason`, not `localizedDescription`.
  - A Rust panic surfaces as `UniffiInternalError.rustPanic`.
  - `TextMeasurer`, `HistoryListener` and the document protocol require `Sendable`, so a stateful measurer needs `@unchecked Sendable` and a lock.
  - No method has `@discardableResult`, so ignored results need `_ =`.
  - `toObsidianMarkdown(compress:)` and `setHistoryListener(listener:)` have no default argument.
- **Not done:** a CoreGraphics renderer, font loading, scene images, PNG export, the render comparison and a sample app (all exist for Android and the web). Also distribution: apps can't depend on the package from git while the XCFramework is a build artifact; releases would publish it as `binaryTarget(url:checksum:)`.

## One conformance report (done): how it fits together

- **Android uses the web page's method** (`RenderComparisonTest`; references from `:jvm-tests:renderReferences` and `android/render-ref/rasterize.mjs`):
  - every golden render step, with its export config;
  - our `exportCanvas` painted by `ExcalidrawCanvasRenderer`;
  - against upstream's SVG from `golden/expected`, given whole-pixel size and the bundled fonts inlined, rasterized by Playwright's Chromium on the host;
  - the same pixel rule.

  The old comparison against our own `exportSvg`, with its own viewports, is gone.
- **Results:** each platform writes the same JSON shape:
  - Android: `android/build/render-compare/conformance.json`;
  - each browser: `web/apps/demo/conformance-results/<browser>.json`.

  `scripts/conformance-report.mjs` (plain Node) writes one Markdown table, `build/conformance/report.md`, and exits 1 on an unexplained failure.
- **Results (2026-12-06):** all 35 steps pass in Chromium, Firefox and WebKit (worst 0.025 %), and our `exportSvg` is identical everywhere. On Android, 34 steps pass (worst 0.104 %) and one is KNOWN:
  - `render-embed-scene 1` (dark, no background), 0.411 %. The diff shows the frame outline's edge alpha (Skia against Chromium on transparent pixels) and the `✓ 😀` glyphs from Android's system fallback fonts.
- **Found on the way: an Android renderer bug.** `drawImage` rounded an image's crop to a whole-pixel `Rect`. A crop between source pixels came out shifted, or empty: `render-images` crops a 1×1 PNG, so it drew nothing.
  - It now maps the exact fractional source rectangle with a matrix, as the canvas `drawImage` does.
  - `render-images` went from 2.5 % to 0.000 %. The old KNOWN entry ("Android has no SVG decoder") had blamed the wrong element.

## API gaps (done): how they fit together

The gaps the Android and acceptance tests found, closed on 2026-12-09:
- **One undo step for new text:** `create_element` takes `capture: Option<UndoCapture>` (default `Immediately`). With `Eventually` the creation joins the next edit (`setText`, `bindText`), as upstream's text editing does. The Lit editor creates a label this way.
- **A new frame adopts its contents:** `create_element("frame"|"magicframe")` calls `add_elements_in_new_frame` (`actions/frame.rs`) after inserting, as drawing one does (`handleCanvasPointerUp`): elements wholly inside join it, in the same undo step.
- **One-call images:** `insert_images(images: Vec<ImageInsert>, x, y)` (`ffi/src/files.rs`), upstream's `insertImages`: it adds the files, sizes each image from its decoded natural size (`core/src/image_size.rs`: PNG, JPEG, GIF, WebP, BMP, SVG) by `getImageNaturalDimensions` (at most half the viewport height on screen; `set_viewport_size` now keeps the height), lays several out with `positionElementsOnGrid` (`geometry/position_elements_on_grid.rs`), and joins the frame under the point. Core: `actions/insert_images.rs`. `DEVIATION:`s: no re-encoding of large images (`resizeImageFile`), no placeholder phase (one bad file fails the call), files read in order.
- **Frame names in the display list:** `Primitive::FrameName` / `DrawPrimitive::FrameName` (`render/display_list.rs` `frame_name_item`), upstream's `renderFrameNames` DOM label: one item per frame after all elements, when `frameRendering.enabled && name`, not in exports (`DisplayListConfig::frame_names`). It is sized in screen units, so renderers draw it directly each frame (never from a zoomed bitmap) and cut it with an ellipsis by their own text measurement. `DisplayListSession` keys it `<frame id>#name`.
- **Double tap decides what to edit:** `double_tap` returns `DoubleTapOutcome { entered_group, edit_text: Option<TextEditTarget { text_id, container_id, x, y }>, embeddable }`, from `handle_canvas_double_click` (`actions/selection_tool.rs`) and `start_text_editing`'s target resolution (`actions/app_text.rs`). It creates nothing; the app opens its editor. `DEVIATION:`s: a selected image gives nothing (no cropping); upstream creates the empty text at once and widens a new label's container first.
- **`toObsidianMarkdown`** has a default argument (`compress = null`).
- Scenarios on every platform: `aNewFrameAdoptsTheElementsInsideIt`, `creatingThenTypingTextIsOneUndoStep`, `doubleTapSaysWhatToEdit`, `insertImagesSizesCentersAndSelects`.

## Obsidian CRLF (done)

`obsidian.rs` reads CRLF files by normalizing to LF and mapping positions back, so unchanged bytes are copied from the original. Regenerated sections use the file's majority line ending (ties: the first line's); new files are LF. Fixtures `tests/data/obsidian/crlf-*` (derived from LF fixtures; `.gitattributes` keeps their bytes).

## Selection tool, item 3 (done): how it fits together

- **Alt-drag duplication:** `duplicate_dragged_selection` (`actions/duplicate.rs`), upstream's `duplicateDraggedSelection`, called by the FFI's `pointer_move` on the first move with Alt (`SelectionPointerDown::has_been_duplicated`). The originals go back, the copies are dragged and selected; releasing Alt keeps them, as upstream. Its seeds are drawn after `duplicate_elements`, where upstream's overrides run. `DEVIATION:`s: list markers of copied text aren't advanced; the host's `onDuplicate` isn't modelled.
- **The lasso:** core `actions/lasso.rs` (`get_lasso_selected_element_ids`, `LassoSession`, `select_elements_from_ids`; upstream's `lasso/utils.ts` and `LassoTrail`, with its unit tests from `lasso.test.tsx`). FFI `ffi/src/lasso.rs`: `Tool::Lasso`, `PointerAction::Lasso`, `lasso_path() -> Option<Vec<ScenePoint>>` for the app to draw; Ctrl/Cmd+Alt from the selection tool, and Alt during a box selection, switch to it (`shouldStartLassoSelection`). The Lit editor draws the trail (still, dashed; upstream's is animated) and has a lasso tool (`editor-lasso.spec.ts`). `DEVIATION:`s: on touch, a press on an element goes to the selection tool; releasing Alt keeps a lasso. Android's sample has no lasso button yet.
- **Arrow labels:** `actions/arrow_text.rs` (upstream `App.arrowText.ts` `maybeDragLabel`, `LinearElementEditor.handleBoundTextDragging`), wired into `line_editor.rs`: pointer down on a selected arrow's label grabs it (`EditorPointerDown::hit_bound_text`, `SelectionPointerDown::hit_arrow_label`), the move slides it (`labelPosition`), pointer up skips rebinding the arrow. The grab cursor on hover is not reported (the API has no cursors).
- **Focus points:** `geometry/focus.rs` (upstream `arrows/focus.ts`), state in `LinearElementEditor::focus`, wired into the line editor's hover, pointer down, drag and up; drawn from `SelectionOverlay::focus_points` (`FocusPointHandle`). `bind_binding_element_with` is `pub(crate)` so the drag binds at the view's zoom.
- **Cropping:** math in `geometry/crop_element.rs` (upstream `cropElement.ts`, plus `move_crop_region` from `handleSelectionDragOnPointerMove`); FFI `ffi/src/crop.rs`: `start_image_cropping(id?)`, `finish_image_cropping()`, `cropping_element_id()`, `is_cropping()`; handle drags crop, drags inside pan the crop, a click elsewhere ends it; `double_tap` on an image starts cropping (`DoubleTapOutcome::cropping`) or uncrops the side under a handle. Natural sizes come from `image_size.rs`. Not ported: Shift-click keeping the image selected and no selection cycling while cropping; crop handles don't snap to objects.
- **Snapping:** drags snap to the grid (Ctrl/Cmd skips it) and Shift locks an axis; resizes snap their point to the grid. Object snapping for drags: `geometry/snapping.rs` (upstream `snapping.ts`: reference points, visible gaps, `snapDraggedElements`), FFI `set_objects_snap_mode_enabled` (turns the grid off and vice versa, as upstream) and `snap_lines()` for drawing. Not ported: snapping while resizing, drawing or editing line points (`snapResizingElements`, `snapNewElement`, `getSnapLinesAtPointer`); the snap viewport is the whole scene (the FFI doesn't know the scroll).
- **Drawing the overlays:** the Lit editor draws snap lines, focus points, crop marks and the faded uncropped image (only for images loaded with the document: inserted images aren't in the view's image cache), and handles Enter/Escape for cropping; the demo has grid and snap checkboxes (`editor-overlays.spec.ts`). The Android sample has a Lasso button (touch → `Tool.LASSO` through the pointer API) but draws none of the other overlays: it doesn't use the pointer API for selection.
- **Golden drives selection drags now** (`drag_selection`/`drop_selection` in `tests/golden.rs`). Upstream's `scene.mutateElement` and `replaceAllElements` draw a scene nonce (`triggerUpdate`) on each change: `drag_selected_elements_in_scene(.., inform_mutation: true, ..)` and the drag pointer-up (`trigger_update` after `update_frame_membership_after_drag`, in the FFI and golden) reproduce it. Draw-exact comparison needs `"recordDrawing": true` (the runner with the store, whose deltas draw too). Case: `app-selection-alt-duplicate`.
- Lesson, again: when nonces drift, log upstream's draws with stack traces (instrument `random.ts`, a step marker in the copied harness, a scratch `GOLDEN_DIR`), log ours the same way (a temporary `eprintln!` in `DeterministicEnv::random_integer`), and line the two up. Both are reverted after.

## Native editors (done): how they fit together

The user asked for native parity with the web Lit editor (2026-12-09).
- **Android library** (`android/excalidraw`):
  - `ExcalidrawOverlayRenderer` draws the editor overlays from the document: selection, handles, rubber band, lasso, snap lines, focus points, crop marks and the faded image, line-editor points. It is a port of the Lit editor's `paintOverlay`; pure geometry is in `src/main/pure/OverlayGeometry.kt`.
  - `ExcalidrawEditorView` (a `FrameLayout`) is a ready-made editor driving the pointer API: kinds, modifiers, pressure, two-finger pan and zoom, hover, double tap, tool sync, undo/redo/delete, `onChange`. It draws with `drawBitmaps` and the overlay renderer. Pure logic is in `EditorInput.kt`.
  - `TextEditorController` edits text in an `EditText` over the canvas, with the Lit editor's commit and undo rules; geometry is in `TextEditorGeometry.kt`. `onEditText` returns true to take text editing over.
  - The sample is rebuilt on the editor view, with a tool bar.
  - Tried on the emulator: drawing a rectangle, selection handles, double tap → keyboard → typing in Excalifont → Escape commits and selects.
  - Gaps:
    - The text box isn't scrolled above the keyboard.
    - The focus-loss commit has no 500 ms guard.
    - No wheel zoom, keyboard shortcuts or crop keys.
    - The sample's Undo and status line sit off screen in its scrolling tool bar.
    - No instrumented tests for the view.
- **iOS** (`ios/Sources/ExcalidrawMobileRendering`, a second library product):
  - Platform-neutral code, tested on Linux: `CssColor`, `RenderOperations` (display list → `RenderOp`s, following `ExcalidrawCanvasRenderer.kt`), `OverlayOperations`, `EditorInput`, `EditorController` (input → document, view transform, `renderOperations`), `TextEditSession`.
  - Apple-only code, tested in CI (`CoreGraphicsRendererTests` on bitmaps, macOS and simulator; `ExcalidrawEditorViewTests` on the simulator): `CoreGraphicsRenderer`, `AppleResources` (bundled fonts with CoreText, images with ImageIO) and `ExcalidrawEditorView` (UIKit). Fonts are made from their data, never found by name: a family's subsets share one PostScript name, and the renamed fonts don't carry their CSS name (the first tests found most text drawn in Helvetica). `BundledFonts.attributed` picks each character's face by unicode-range. Not tested: real touches, the keyboard and focus, right-to-left text.
  - No bitmap caching yet: it redraws the culled display list each frame.

## Smaller items (done): how they fit together

- **History:** `Store::commit` no longer deep-copies the scene: `elements_map_shared` (`history/store.rs`) reuses the previous snapshot's `Arc<Element>` when id, version and versionNonce match. 2,000 elements, one edit: commit 1.27 → 0.45 ms, `update_element` end to end 1.72 → ~1.0 ms (`cargo bench -p excalidraw-ffi --bench history_commit`). Still O(n) cheap work per commit, as upstream.
- **Library thumbnails:** `ExcalidrawLibrary::item_svg(id, dark)` (upstream `exportLibraryItemToSvg`, `useLibraryItemSvg.ts`) and `item_canvas_export(id, dark)` for native renderers. `DEVIATION:` `dark` exports in the dark theme; upstream darkens the preview with a CSS filter. No platform scenario yet (Rust tests only).
- **SVG fonts:** `exportSvg` inlines the faces its texts use (`@font-face` with data URLs, upstream's default); `skipInliningFonts: true` leaves them out. Core takes the declarations from the caller (`export_to_svg_with_font_faces`); the FFI builds them from `excalidraw-fonts` (`font_face_declarations` in `ffi/src/export.rs`). `DEVIATION:` whole faces as TrueType, not glyph subsets as WOFF2: a short Excalifont text exports at ~83 KB (upstream: a few KB). Follow-up: carry the original WOFF2 into the binary (~+0.8 MB) and/or subset. The golden, conformance and acceptance comparisons export with `skipInliningFonts`, as upstream's expected files are generated.
- **Obsidian CRLF:** see "Obsidian CRLF (done)".

## Known gaps and open questions

The README's "Not yet supported" section is the user-facing list. Beyond it:

- **API gaps found by the Android and acceptance tests:** all closed on 2026-12-09 (see "API gaps (done)").
- **TypeScript defaults (fixed):** ubrn's generated `*Like` interfaces dropped UniFFI default arguments; `web/packages/excalidraw-mobile/scripts/fix-interface-defaults.mjs`, run by `pnpm generate`, makes them optional as in the classes. Remove it once ubrn does this itself.
- **History performance:** a commit shares unchanged elements (same id, version and versionNonce) with the previous snapshot, as upstream does, and deep-copies only the changed ones (`elements_map_shared` in `history/store.rs`). Bench `history_commit` (2,000 elements, one strokeColor edit, medians): `update_element` 1.72 → ~1.0 ms; `Store::commit` of an unchanged scene 1.27 → 0.44 ms. What's left is O(n) key/Arc map building and id lookups.
- **iOS:** the Swift API and the renderer's and editor's platform-neutral parts are tested on Linux, macOS and an iOS Simulator in CI. The CoreGraphics/UIKit code is tested there too (see "Native editors"). There is no iOS sample app.
- **Fonts:**
  - Safari was not measured, only Playwright's WebKit on Linux.
  - **OFL reserved font names (follow up before release):** Lilita One and Cascadia Code are subsets that kept their reserved names. As a stopgap (user, 2026-12-09: "rename subset for now"), build.rs renames the built files to "Excalidraw Mobile Heading" / "Excalidraw Mobile Code"; the CSS identifiers stay upstream's. Before release, decide: keep the renames, ship the unmodified originals, or get permission; see `crates/excalidraw-fonts/README.md`, "Reserved Font Names".
  - CJK is the optional `cjk` feature (13 MB).
- **Upstream bug we copy on purpose:** the SVG export rotates a clipped frame with radians in `rotate()` (`export.ts` 1139-1141; ours is `render/export.rs`). The display list is correct.

## How to verify

```sh
cargo fmt --all --check && cargo clippy --workspace --all-targets && cargo test --workspace
cargo test -p excalidraw-core --test golden -- --nocapture     # prints "golden: N cases, M steps ok, ..."
cargo bench -p excalidraw-ffi --bench display_list              # display-list and drag timings (not a check; compare by eye)
(cd web/apps/demo && PERF=1 pnpm exec playwright test perf)    # the same scene as PerfTest, in three browsers (not a check)
golden/generate.sh <case>        # regenerate one case only; never a full run unless every case changed
SKIP_APP=1 acceptance/run.sh     # 1 min: our corpus through upstream's loader and export
acceptance/run.sh                # ~10 min: also the real excalidraw-app with Playwright
(cd android && ./gradlew :jvm-tests:test --rerun)   # Kotlin; without --rerun Gradle may skip it as up to date. through the generated bindings; see android/README.md
cargo clippy --target wasm32-unknown-unknown -p excalidraw-core -p excalidraw-ffi --lib   # the wasm-only code
scripts/build-web.sh                                   # wasm + TypeScript + Lit components
(cd web/packages/excalidraw-mobile && pnpm test)       # Node.js: API scenarios, golden SVG
(cd web/apps/demo && pnpm test)                        # Chromium, Firefox, WebKit: conformance, scenarios, editor
node scripts/conformance-report.mjs                     # one table from Android's and the browsers' results (build/conformance/report.md)
PATH=~/.local/share/swift-6.4.3/usr/bin:$PATH ios/test.sh   # Swift: the API scenarios on Linux
```

## This machine

- **Paths:**
  - JDK: `/home/chris/android-studio/jbr`.
  - Android SDK: `/home/chris/Android/Sdk`, with NDK `30.0.16248370`.
  - AVD: `Pixel_10_API37` (x86_64, KVM). Run it headless; see `android/README.md`.
- **Swift:** 6.4.3 for Ubuntu 24.04, from swift.org (signature checked), unpacked in `~/.local/share/swift-6.4.3`. Put `~/.local/share/swift-6.4.3/usr/bin` on `PATH` before `ios/test.sh`.
- **Browsers:** Playwright's are in `~/.cache/ms-playwright`, and `playwright-core` is in `crates/excalidraw-fonts/tests/browser/node_modules`.
- **Upstream checkout:** `golden/upstream/` is gitignored and set up by `golden/setup.sh`.

## Lessons learned

- **Agents and shared files:** parallel agents work well when each owns separate files.
  - Shared files (`golden/generate.test.ts`, `tests/golden.rs`, `src/lib.rs`, `crates/excalidraw-ffi/src/lib.rs`) need "re-read before editing, keep additions in one block".
  - `cargo fmt --all` reformats everyone's files.
- **Agent reports:** verify claims before building on them. Run the checks yourself and look at screenshots. One report said a binary was fixed when the binary was a stale build.
  - `acceptance/corpus-gen` is its own Cargo workspace: rebuild it (`cargo build --release` inside it) after library changes.
- **Golden runs:** a full `golden/generate.sh` rewrites every expected file. Regenerate only the cases you changed.
  - When seeds or nonces drift, find upstream's draws rather than guess. Temporarily wrap `randomInteger` in `packages/common/src/random.ts` to log a stack trace per draw, run a copy of the app harness into a scratch `GOLDEN_DIR`, and compare the sequence step by step. Restore `random.ts` afterwards. The harness re-runs each case, so draws logged after a case's last op belong to the re-run.
  - The TypeScript diagnostics the IDE reports in `generate.test.ts` and `upstream.test.ts` are noise: those files are type-checked inside the upstream tree.
- **Long ports:** a fork with a large brief hit its 200-turn limit mid-refactor and left the tests uncompiled. Resuming it with SendMessage kept its context. Split work this size into stages, and ask for a compiling state before the limit.
  - Item 5's three-stage fork also hit its limit, but every stage compiled, so only the review and the device test were left.
  - Item 6: forks now stop after about 5-7 minutes of turns. A fork told to "port X and add golden cases" spent every turn on the cases and wrote no Rust. Give each fork one deliverable (the harness and cases, or the Rust port, or the FFI), and say which comes first. A fork whose transport drops may have died: check the tree's modification times before assuming it is still running.
  - Item 7: a foreground `task` call is cut off after ~5.5 minutes without output, and the agent dies with it. Start long agents with `background: true`.
  - Broad Explore questions ("describe X, Y and Z") ran out of turns with no answer. Ask one narrow question per agent, or grep upstream yourself when the files are known.
- **Measure before you cache:** the first profile of item 7 found that 90% of the time went into an unused SVG string, not the rough generation the roadmap blamed.
- **Comparing display lists:** `PartialEq` on `f64` fails on NaN. An elbow arrow without a shape has NaN centers, so `a == a` is false. Compare `format!("{:?}")` (exact float formatting) for "byte-identical". For the same reason, an element holding NaN never hits the cache. That is correct, just uncached.
- **Benchmarks on this machine** are noisy when the emulator or other jobs run: stop the emulator first, and check `uptime`.
- **UniFFI:**
  - Error fields can't be named `message`, because it clashes with Kotlin's `Throwable.message`. Ours use `reason`.
  - A foreign callback whose Rust signature has no `Result` panics when it throws, and on wasm that panic aborts the module. Give a callback that can fail a `Result` with an error that implements `From<uniffi::UnexpectedUniFFICallbackError>`: any exception then arrives as that error, and implementations in Kotlin, Swift and TypeScript needn't declare that they throw. `TextMeasurer` does; `HistoryListener` doesn't yet (it runs after the document is unlocked, so a throw there still panics). The document's mutex still recovers from poisoning, for other panics.
  - Our UniFFI version follows ubrn's (0.31 now). Check ubrn's supported version before upgrading.
- **Web:**
  - Browsers rasterize an SVG with a fractional `width` and `height` differently (Firefox at a rounded scale, WebKit with partly covered edges). Comparisons must use whole-pixel sizes; the conformance page widens the `viewBox` to keep the scale.
  - Playwright clears `test-results/` on every run: keep probe scripts elsewhere (`web/apps/demo/scratch/` is gitignored).
  - The tool shell here rejects heredocs with nested quotes ("unterminated quote"). Write such files with the write tool.
  - An installed Playwright must match the browser builds in `~/.cache/ms-playwright`. 1.55.1 matches the Firefox (1490) and WebKit (2203) builds here; its Chromium (1193) isn't installed, so the config falls back to the newest installed Chromium.
- **Gradle:** the bindings-generation task must declare its inputs, or the JVM tests run against stale bindings.
