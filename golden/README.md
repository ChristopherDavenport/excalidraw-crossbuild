# Golden harness

Runs the real upstream excalidraw code (the commit in `UPSTREAM_COMMIT`) on the
cases in `cases/` and writes what it produced to `expected/`. Rust tests load
both and check that `excalidraw-crossbuild-core` gets the same result.

## Running

```sh
golden/setup.sh              # clone/check out golden/upstream at the pinned commit, pnpm install
golden/generate.sh           # regenerate every expected/*.json (runs setup.sh first)
golden/generate.sh frames    # regenerate only cases/frames.json
golden/generate.sh "history-*"  # regenerate the cases whose names start with history-
```

- `setup.sh` is idempotent. It clones into `golden/upstream/` if needed (a
  depth-1 fetch of the pinned commit), checks that commit out, and runs
  `pnpm install --frozen-lockfile` once per commit. A stamp file in
  `node_modules` records the install. Upstream requires pnpm 11, which it pins
  through `packageManager`. An installed pnpm 9.7 or newer switches to it
  automatically; with anything older the script falls back to `npx -y pnpm@11`.
  Set `EXCALIDRAW_REPO_URL` to clone from a mirror.
- `generate.sh` copies `generate.test.ts` to
  `upstream/packages/excalidraw/tests/golden-harness/` and runs it with
  upstream's own vitest config. That config provides jsdom, `setupTests.ts` and
  vitest-canvas-mock, and makes `isTestEnv()` true. Always edit
  `golden/generate.test.ts`, never the copy. A full run deletes
  `expected/*.json` first, so outputs of removed cases don't linger.
- `golden/upstream/` is disposable and gitignored. Commit `cases/` and
  `expected/`.

Each case runs twice in the same process, and the test fails if the two
outputs differ. Running `generate.sh` twice also produces byte-identical
files.

## Test-mode environment (what the Rust side must mirror)

| Upstream | Behaviour under vitest | Rust counterpart |
|---|---|---|
| `reseed(case.seed)` (`packages/common/src/random.ts`) | called before each case; resets the PRNG and the id counter | `env::DeterministicEnv::new(seed)` |
| `randomInteger()` | `Math.floor(random.next() * 2**31)`, `Random` from `packages/math/src/random.ts` (`seed = imul(48271, seed)`, `(seed & 0x7fffffff) / 2**31`). With seed 1 the first draw is `48271`. | same LCG |
| `randomId()` | `id0`, `id1`, ... (separate counter, does not touch the PRNG) | same |
| `getUpdatedTimestamp()` | `1` | `updated = 1` |
| `getLineWidth()` (`element/src/textMeasurements.ts`) | `measureText(line).width * 10`; the canvas mock's width is the string's UTF-16 length, so each code unit is 10px | `text::TestMeasurer` |

The draws that reach element data are `mutateElement` when something changed
(`versionNonce`), `bumpVersion`, and the version bumps inside `restoreElements`
and `syncInvalidIndices`/`syncMovedIndices`. They happen in call order.
`versionNonce` values match exactly only if the port draws in the same order.

### Harness deviations from running upstream verbatim

Both are in `generate.test.ts`, and both only remove PRNG draws that never
reach persisted data.

1. **`Scene.triggerUpdate` does not draw a `sceneNonce`.** Upstream calls
   `randomInteger()` for the render-cache nonce when a `Scene` is constructed
   and on every `scene.mutateElement` that changes something. The harness keeps
   the callbacks and drops that draw, so a port doesn't have to simulate render
   caches to get matching `versionNonce`s.
2. **The dev/test-only fractional-index validators are disabled.**
   `reconcileElements` and `Scene.replaceAllElements` run a validation that is
   throttled to once per 60 s on the leading edge. It calls `syncInvalidIndices`
   on copies, which draws from the PRNG, so a case's nonces depended on the
   wall clock and on which case ran first. Production never runs this
   validation. The harness mocks `lodash.throttle` to a no-op; these
   validators are its only users among the imported modules.

## Case file: `cases/<name>.json`

```jsonc
{
  "description": "what this case pins down",
  "seed": 1,                 // passed to reseed()
  "input": { "type": "excalidraw", "version": 2, "source": "...",
             "elements": [...], "appState": {...}, "files": {...} },
             // or a bare array of elements
  "ops": [ { "op": "restore" }, { "op": "moveElements", "ids": ["A"], "dx": 0, "dy": 120 } ]
}
```

The harness state is `{elements, appState, files}`, taken from `input` (a bare
array gives `appState = {}` and `files = {}`). Elements are **not** restored
implicitly: most cases start with a `restore` op. Ops run in order against the
same element objects. Upstream mutates elements in place, and so does the
harness.

## Expected file: `expected/<name>.json`

```jsonc
{
  "description": "...", "seed": 1, "upstreamCommit": "597a2c8...",
  "steps": [
    { "op": "restore", "elements": [...], "appState": {...}, "files": {...} },
    { "op": "moveElements", "elements": [...] },
    { "op": "mutate", "error": "message" }   // only if the op threw; later ops are skipped
  ]
}
```

- Each step has `elements`: the full element array (z-order, deleted elements
  included) after the op, serialized with `JSON.stringify`. `appState` and
  `files` appear only on `restore` steps.
- `appState` is `cleanAppStateForExport(restoreAppState(...))`, the keys a
  saved file contains (`gridSize`, `gridStep`, `gridModeEnabled`,
  `viewBackgroundColor`, `lockedMultiSelections`). The full restored AppState
  is not emitted. Its default `name` contains the current date, and most of its
  keys are editor UI state.

## Op vocabulary

Element ids in ops refer to the current state. Every op maps to one upstream
call, apart from `reorder`.

| op | arguments | upstream call |
|---|---|---|
| `restore` | `refreshDimensions` (default `false`), `repairBindings` (default `true`), `deleteInvisibleElements` (default `true`), `localElements` (default `null`) | Mirrors `loadSceneOrLibraryFromBlob` (`packages/excalidraw/data/blob.ts`): `elements = restoreElements(elements, localElements, {refreshDimensions, repairBindings, deleteInvisibleElements})`, then `appState = restoreAppState({theme: undefined, fileHandle: null, ...cleanAppStateForExport(appState)}, null)`. The defaults are what file loading passes. `restoreElements` and `restoreAppState` are in `packages/excalidraw/data/restore.ts`. `files` pass through unchanged. |
| `syncInvalidIndices` | none | `syncInvalidIndices(elements)` (`packages/element/src/fractionalIndex.ts`) |
| `reorder` | `ids`: every element id, in the new array order | Harness only: reorders the array without touching indices. Use it before `syncMovedIndices` or `syncInvalidIndices`. |
| `syncMovedIndices` | `ids` | `syncMovedIndices(elements, arrayToMap(ids.map(getElement)))` |
| `mutate` | `id`, `updates`, `options?` | `mutateElement(element, getNonDeletedElements(elements).elementsMap, updates, options)` (`element/src/mutateElement.ts`). The elements map is what `scene.getNonDeletedElementsMap()` returns. |
| `bumpVersion` | `id`, `version?` | `bumpVersion(element, version)` |
| `updateBoundElements` | `id`, `simultaneouslyUpdated?` (ids) | `updateBoundElements(element, new Scene(elements), {simultaneouslyUpdated})` (`element/src/binding.ts`). Use it after a `mutate` of a bindable shape's geometry. |
| `redrawTextBoundingBox` | `textId`, `containerId?` | `redrawTextBoundingBox(text, container, new Scene(elements))` (`element/src/textElement.ts`). If `containerId` is a string or `null`, that container (or none) is used; if it is omitted, the container is `getContainerElement(text, nonDeletedElementsMap)`. |
| `moveElements` | `ids`, `dx`, `dy`, `gridSize?` (default `null`) | Mirrors the selection-tool drag (`App.selectionTool.ts`): `dragSelectedElements({originalElements}, scene.getSelectedElements({selectedElementIds: ids}), {x: dx, y: dy}, scene, {x: 0, y: 0}, gridSize)` (`element/src/dragElements.ts`). `originalElements` holds deep copies of all non-deleted elements before the drag, and there is no snapping. For each moved non-arrow element it moves the element and its bound text, then calls `updateBoundElements` for its bound arrows. Arrows dragged without their bound shapes get `unbindBindingElement`. Frames move their children. |
| `reconcile` | `remote`, `local?` (defaults to the current elements), `localAppState?: {resizingElementId?, newElementId?}` | `reconcileElements(local, remote, {resizingElement, newElement})` (`packages/excalidraw/data/reconcile.ts`). The result replaces the state. Remote elements are passed as given; collab restores them first, so add a `restore` op if you want that. |
| `bumpElementVersions` | `localElements` | `bumpElementVersions(elements, localElements)` (`data/restore.ts`) |

Every op that builds a `Scene` uses `new Scene(elements, {skipValidation: true})`.
The `Scene` constructor runs `syncInvalidIndices`, so give those ops a state
whose indices are already valid (run `restore` first).

### Actions ops

Structural editing actions, ported in `crates/excalidraw-crossbuild-core/src/actions/`.
The action ops (`deleteSelected`, `duplicateSelection`, `zindex`, `group`,
`ungroup`) mirror `actionManager.executeAction`. The harness builds the
appState the editor would have after selecting `selectedElementIds` while
editing `editingGroupId`: `getDefaultAppState()` plus those two fields, merged
with `selectGroupsForSelectedElements(appState, nonDeletedElements, appState,
null)` (`components/App.selection.ts`, cache cleared first). Selecting one
member of a group therefore selects the whole group. The op then calls
`action.perform(elements, appState, formData, app)` and commits the result
with `scene.replaceAllElements(result.elements)`, which runs
`syncInvalidIndices`. `app` is a stub with `scene`, `state` and no-op font
hooks.

| Op | Fields | Upstream call |
|---|---|---|
| `newElement` | `type`, `opts` | The `newElement.ts` constructor the editor uses for `type`. Text uses `newTextElement`, line uses `newLinearElement`, and arrow uses `newArrowElement`. Freedraw uses `newFreeDrawElement` (`simulatePressure` defaults to `false`). Image, frame, magicframe, embeddable, iframe and stickynote use their own constructors, and every other type uses `newElement`. The element is then inserted as `App.insertNewElements` does: `scene.insertElementsAtIndex([element], frameId ? getFrameChildrenInsertionIndex(elements, frameId) : null)`. |
| `insertElements` | `elements`, `index?` (default `null`, meaning on top) | `scene.insertElementsAtIndex(elements, index)` (`element/src/Scene.ts`) |
| `paste` | `elements`, `x`, `y`, `gridSize?`, `retainSeed?`, `preserveFrameChildrenOrder?` | `App.addElementsFromPasteOrLibrary` at scene coords (`x`, `y`): `restoreElements(elements, null, {deleteInvisibleElements: true})`, then `AppDuplicate.duplicateAtSceneCoords` (`components/App.duplicate.ts`), then, as `duplicateAtSceneCoords` does after positioning, the pasted elements that `filterElementsEligibleAsFrameChildren` accepts join the frame under (`x`, `y`) (`addElementsToFrame`; the frame is found with the transcribed `getTopLayerFrameAtSceneCoords` of "Frames ops", at zoom 1 with nothing selected), then `scene.replaceAllElements`. |
| `deleteSelected` | `selectedElementIds`, `editingGroupId?`, `withFrameChildren?` | `actionDeleteSelected` (`actions/actionDeleteSelected.tsx`) with `formData = {withFrameChildren}` |
| `duplicateSelection` | `selectedElementIds`, `editingGroupId?` | `actionDuplicateSelection` (`actions/actionDuplicateSelection.tsx`). HARNESS DEVIATION: `app.duplicate.advanceListMarkers` is a no-op. In the app it is a separate, later step. |
| `zindex` | `action` (`sendBackward`, `bringForward`, `sendToBack` or `bringToFront`), `selectedElementIds`, `editingGroupId?` | The matching action in `actions/actionZindex.tsx` (`moveOneLeft`, `moveOneRight`, `moveAllLeft` or `moveAllRight` in `element/src/zindex.ts`) |
| `group` / `ungroup` | `selectedElementIds`, `editingGroupId?` | `actionGroup` / `actionUngroup` (`actions/actionGroup.tsx`) |

### Transform ops

Resizing, rotating, property changes, text editing and binding, ported in
`crates/excalidraw-crossbuild-core/src/transform/`. Each op builds
`new Scene(elements, {skipValidation: true})` and works on the scene's
objects. `runCase` empties `originalContainerCache` (module state in
`element/src/textElement.ts`) before each run.

| Op | Fields | Upstream call |
|---|---|---|
| `transform` | `ids`, `handle` (`n`, `s`, `e`, `w`, `ne`, `nw`, `se`, `sw` or `rotation`), `pointer: [x, y]` or `pointers: [[x, y], ...]`, `discrete?`, `fromCenter?`, `keepAspectRatio?` | Mirrors a resize/rotate drag (`App.selectionTool.ts`): `originalElements` holds deep copies of all non-deleted elements at pointer down, and the center is the center of `getCommonBounds(selected)`. Then `transformElements(originalElements, handle, selected, scene, discrete, fromCenter, keepAspectRatio, x, y, centerX, centerY)` (`element/src/resizeElements.ts`) runs once per pointer position, every time against the same `originalElements`. The flags are the values `transformElements` receives. The app inverts Shift for images and sticky note corners before passing it. |
| `changeProperty` | `action`, `value?`, `ids`, `editingTextId?` | `action.perform(elements, appState, value, app)` for `action` in `changeStrokeColor`, `changeBackgroundColor`, `changeFillStyle`, `changeStrokeWidth`, `changeSloppiness`, `changeStrokeStyle`, `changeOpacity`, `changeFontSize`, `increaseFontSize`, `decreaseFontSize`, `changeFontFamily`, `changeTextAlign`, `changeVerticalAlign`, `changeRoundness`, `changeArrowhead`, `changeArrowType` (`actions/actionProperties.tsx`). `value` is the action's form data (for example `{"color": "#e03131"}`, `"bold"`, `{"currentItemFontFamily": 3}`, `{"position": "start", "type": "triangle"}`). The appState is `getDefaultAppState()` with `selectedElementIds` from `ids` and `editingTextElement` from `editingTextId`. `app` is a stub with `scene`, every font loaded, and a desktop form factor. `result.elements` replaces the state without `syncInvalidIndices`. |
| `bindText` / `unbindText` | `ids` | `actionBindText` / `actionUnbindText` `perform` (`actions/actionBoundText.tsx`), with the same appState and `app` as `changeProperty` |
| `updateText` | `id`, `text`, `maxWidth?` | Commits an edit of an existing text element: `onChange(text)`, the editor's `handleSubmit`, then `onSubmit({nextOriginalText: text})`. These are closures in `App.text.ts` (`handleTextWysiwyg`) and `wysiwyg/textWysiwyg.tsx`, so the harness TRANSCRIBES them: it does not call them. `maxWidth` stands in for the view-dependent wrap width of free text (`refreshTextDimensions`'s `maxWidth`). Empty or whitespace-only text deletes the element, and `fixBindingsAfterDeletion` runs. |
| `bindArrow` | `arrowId`, `targetId`, `startOrEnd`, `mode` (`orbit`, `inside`), `focusPoint?` | `bindBindingElement(arrow, target, mode, startOrEnd, scene, {value: 1}, focusPoint)` (`element/src/binding.ts`) |
| `bindArrowEnd` | as `bindArrow`, `focusPoint` required | `bindArrow`, then the point move of `bindOrUnbindBindingElement`'s focus-point branch: `LinearElementEditor.movePoints(arrow, scene, {index: {point: updateBoundPoint(...) ?? current point}})` |
| `unbindArrow` | `arrowId`, `startOrEnd` | `unbindBindingElement(arrow, startOrEnd, scene)` |

### Frames ops

Frame membership by geometry, ported in
`crates/excalidraw-crossbuild-core/src/geometry/frame.rs` and
`crates/excalidraw-crossbuild-core/src/actions/frame.rs`. The editor runs these after
the user releases the pointer. `App.getTopLayerFrameAtSceneCoords` and the
App methods it calls (`getElementsAtPosition`, `hitElement`,
`isClippedByFrameAt`) are TRANSCRIBED as `topLayerFrameAt`, with the appState
at zoom 1 on a desktop. HARNESS DEVIATION: frame name labels are not hit
tested, because `frameNameBoundsCache` depends on the rendered view. The
appState is built as for the actions ops (`actionsAppState`).

| Op | Fields | Upstream call |
|---|---|---|
| `dropSelection` | `selectedElementIds`, `editingGroupId?`, `pointer: [x, y]` | The end of a selection drag. Run it after a `moveElements` of the same selection. It calls `AppSelectionTool.handleSelectionDragOnPointerUp` (`components/App.selectionTool.ts`) on the real class, with an App stub that has `scene`, `state` and `getTopLayerFrameAtSceneCoords`. The viewport sits at the origin, so `pointer` is in scene coords. The state is what the drag leaves behind: `selectedElementsAreBeingDragged: true`, and `frameToHighlight` set to the frame under `pointer` (as the last pointermove's `getTopLayerFrameAtSceneCoords` sets it), or `null` if a frame is selected. |
| `resizeFrameMembership` | `selectedElementIds`, `editingGroupId?` | The end of a resize. Run it after a `transform`. It mirrors the `isResizing` branch of `App.handleCanvasPointerUp` (transcribed): `updateFrameMembershipOfSelectedElements`, then `replaceAllElementsInFrame(…, getElementsInResizingFrame(scene.getElementsIncludingDeleted(), frame, appState, nonDeletedElementsMap), frame)` for each selected frame, then `scene.replaceAllElements`. |
| `newFrameMembership` | `frameId` | The end of drawing a frame (transcribed from `App.handleCanvasPointerUp`): `addElementsToFrame(elementsMap, getElementsInNewFrame(elements, frame, nonDeletedElementsMap), frame)`, then `scene.replaceAllElements`. |
| `updateFrameMembership` | `selectedElementIds`, `dragging?`, `frameToHighlightId?`, `editingGroupId?` | `updateFrameMembershipOfSelectedElements(elements, appState, app)` (`element/src/frame.ts`) on its own, with exactly that appState and no commit |

### History ops

The store and history (`packages/history`), wired as `App` wires them: a
`Store` whose host is the case state (its elements, and a `HistoryAppState`
kept apart from the persisted `appState`), a `History` that records the
store's durable increments, and a subscriber that collects every store
increment (as an `onIncrement` host would; it matters because `EVENTUALLY`
commits do nothing without one). The first history op creates them; the
history app state starts as `getDefaultAppState()`'s observed keys with
`name: null`. Cases usually start with `restore` and a `NEVER` commit, which
makes the loaded scene the baseline, as loading a scene does in the editor.

From the first history op on, every step also records
`history: {appState, undoStack, redoStack, increments}`: the observed app
state (`getObservedAppState`), both stacks as `JSON.stringify` writes them
(`{id, elements: {added, removed, updated}, appState: {delta}}`), and the
increments emitted since the previous step (`{type, change, delta?}`).
Rust compares it like `elements`. Delta ids come from `randomId()` (`id0`,
...), so they also pin down how many deltas were created.

| Op | Fields | Upstream call |
|---|---|---|
| `commit` | `captureUpdate?` (`IMMEDIATELY`, `NEVER`, `EVENTUALLY`) | `store.scheduleAction(captureUpdate)` if given, then `store.commit(arrayToMap(elements), appState)`: the commit `App.componentDidUpdate` makes after every update. Without `captureUpdate` the commit is `EVENTUALLY`. |
| `setAppState` | `appState` | `setState(appState)` on the history app state (no commit) |
| `undo` / `redo` | none | `actionUndo` / `actionRedo` (`actions/actionHistory.tsx`: `history.undo(arrayToMap(elements), appState)`, ordered by fractional index), then `syncActionResult` (`store.scheduleAction(NEVER)`, `scene.replaceAllElements`, which runs `syncInvalidIndices`) and the commit. When there is nothing to undo, `EVENTUALLY` and the commit. |
| `updateScene` | `elements`, `captureUpdate?` | `API.updateScene({elements, captureUpdate})` (`App.updateScene`): `store.scheduleMicroAction({action, elements, appState: undefined})`, `scene.replaceAllElements(elements)`, then the commit. Each entry of `elements` is an element, or `{id, with}` for `newElementWith(<current element id>, with)`; the list replaces the scene. |
| `reconcile` | as above, plus `captureUpdate?` | With `captureUpdate`, the result goes through `App.updateScene` like a collaborator's update: a micro action, then `syncInvalidIndices`. Add a `commit` op for the commit that follows. |

### Transform-handle ops

Pure functions of `transformHandles.ts` and `resizeTest.ts`, run on the
current elements. The op leaves the elements alone and records its answers
in the step's `result`, which Rust compares like `elements` (numbers exactly).

| Op | Fields | Upstream call |
|---|---|---|
| `transformHandles` | `ids?`, `selections?` (lists of ids), `zooms`, `pointerTypes`, `editorInterfaces` (`{formFactor, isMobileDevice}`), `croppingElementId?` | For each zoom, pointer type and editor interface: for each id, `getTransformHandles(element, {value: zoom}, nonDeletedElementsMap, pointerType, getOmitSidesForEditorInterface(editorInterface))`, `hasBoundingBox([element], {selectedLinearElement: null}, editorInterface)`, and at each probe point `getElementWithTransformHandleType(nonDeletedElements, {selectedElementIds: {[id]: true}, croppingElementId}, x, y, ...)`; for each selection, `getCommonBounds(selected)`, `getTransformHandlesFromCoords` of those bounds (as the renderer draws them, with the op's pointer type) and `getTransformHandleTypeFromCoords(bounds, x, y, ...)` at each probe. The probes (`transformHandlesProbes` in the harness, mirrored in Rust) are each handle's centre, top-left corner and a point just left of it, the box centre and points on and around its sides. |

### Render ops

Cases named `render-*.json` run in their own suite (`golden-render`) because
exports are async. Other ops can precede the export and record elements as
usual.

| Op | Fields | Upstream call |
|---|---|---|
| `exportToSvg` | `config?`, `exportingFrameId?` | `exportScene({ type: "svg", data: { elements, appState, files }, config: { ...config, exportingFrame, skipInliningFonts: true } })` (`scene/export.ts`), recorded as `{ op, svg: serializeSvg(svg) }`. `config` takes the JSON-able options (`theme`, `canvasBackgroundColor`, `padding`, `scale` as a number, `x`, `y`, `width`, `height`, `maxWidthOrHeight`, `widthOrHeight`, `fit`, `origin`, `position`, `frames`, `embedScene`, `reuseImages`, `renderEmbeddables`). |

HARNESS DEVIATION: fonts are never inlined (`skipInliningFonts: true`), so
`<style class="style-fonts">` holds only its leading whitespace. The SVG is
jsdom's `outerHTML`, with `data-id` attributes (`isTestEnv()`). Sticky-note
date labels depend on `Date.now()` (the year) and run with `TZ=UTC`: cases use
`created` dates in 2020. The embedded scene's `source` is jsdom's
`window.location.origin` (`http://localhost:3000`).

Rust (`tests/golden.rs`, `render_golden`) compares the SVG text exactly, except
inside `<metadata>`. The embedded scene is compressed with zlib rather than
pako, so its base64 differs. Both payloads are decoded and compared as JSON
instead.

### Library ops

`.excalidrawlib` libraries (`crates/excalidraw-crossbuild-core/src/library.rs`). The
harness keeps a library in `state.library`, empty at the start of a case.
Each op records the library, or what it returned, in the step's `result`.
Only `insertLibraryItems` changes the elements. `Date.now()` is mocked to `1`
(the `DeterministicEnv`'s `now`) for `created`, and `getExportSource()` is
`https://excalidraw.com`.

| Op | Fields | Upstream call |
|---|---|---|
| `parseLibrary` | `json` (a string, or a value that is stringified first), `defaultStatus?` | `parseLibraryJSON(json, defaultStatus)` (`data/blob.ts`) replaces the library; `result` is `{library}`, or `{error: message}` if it threw (the library is then unchanged) |
| `restoreLibraryItems` | `items`, `defaultStatus?` (default `"unpublished"`) | `restoreLibraryItems(items, defaultStatus)` (`data/restore.ts`) replaces the library; `result` is `{library}` |
| `serializeLibrary` | `itemIds?` | `serializeLibraryAsJSON(items)` (`data/json.ts`); `result` is the file as a string |
| `addToLibrary` | `selectedElementIds`, `editingGroupId?` | `actionAddToLibrary.perform` (`actions/actionAddToLibrary.ts`) on the actions appState, with the library at hand instead of the async `app.library`: a new item `{id, status: "unpublished", elements, created}` put first. `result` is `{library}`, or `{error: "libraryElementTypeError.<type>"}` for a `LIBRARY_DISABLED_TYPES` element |
| `mergeLibraryItems` | `items` | `mergeLibraryItems(library, restoreLibraryItems(items, "unpublished"))` (`data/library.ts`) replaces the library; `result` is `{library}` |
| `libraryItemsHash` | none | `getLibraryItemsHash(library)`; `result` is the number |
| `distributeLibraryItems` | `itemIds?` | `distributeLibraryItemsOnSquareGrid(items)`; `result` is the elements |
| `insertLibraryItems` | `itemIds?`, `x`, `y`, `gridSize?` | A click on items in the library menu: `LibraryMenuItems.getInsertedElements` (each item through `duplicateElements({type: "everything", randomizeSeed: true, preserveFrameChildrenOrder: true})`), `distributeLibraryItemsOnSquareGrid`, then `App.onInsertElements`, which is `addElementsFromPasteOrLibrary` at the viewport centre: the `paste` op at (`x`, `y`) |

`itemIds` picks items in that order (the menu takes them in library order);
without it, the op uses the whole library.

Rust compares `serializeLibrary`'s string byte for byte, except for the key
order inside elements. Upstream's follows the order restore built, ours is
`Element::to_json`'s. The runner puts the expected elements' keys in our
order once their values match.

### Skeleton ops

The skeleton API (`crates/excalidraw-crossbuild-core/src/skeleton.rs`).

| Op | Fields | Upstream call |
|---|---|---|
| `convertToExcalidrawElements` | `skeleton` (an array of element skeletons), `regenerateIds?` | `convertToExcalidrawElements(cloneJSON(skeleton), {regenerateIds})` (`packages/element/src/transform.ts`); without `regenerateIds` no options are passed (ids are regenerated). The result replaces the elements. Rust passes `TestMeasurer` for the `renderEnvironment` |

### App ops

Cases named `app-*.json` drive the real editor. `generate.sh` copies
`generate-app.test.tsx` next to `generate.test.ts` and runs both;
`generate.test.ts` skips these cases. Each case renders
`<Excalidraw handleKeyboardGlobally={true} />` as upstream's own tests do
(`tests/test-utils`; keys reach the editor without focus, as in
excalidraw-app), reseeds, and loads its elements at the first app op. Pointer
ops go through `Pointer` and `Keyboard.withModifierKeys`
(`tests/helpers/ui.ts`). At zoom 1 and no scroll, client coordinates are
scene coordinates.

`restore` and `syncInvalidIndices` may come first, before the elements are
loaded. Every other op records the elements and an `appState` with the
selection: `selectedElementIds`, `selectedGroupIds`, `editingGroupId`, plus
`previousSelectedElementIds` after a pointer down and `capture` (whether the
editor called `store.scheduleCapture()` during the op) after a pointer up,
click or double click. Rust (`app_selection_ops` in `tests/golden.rs`) reads
the selection from the previous step's `appState`, runs
`actions::selection_tool` / `actions::app_selection`, and writes the same keys
back.

A case with `"recordDrawing": true` also records, after every op, the drawing
state:

- `activeTool` (`activeTool.type`) and `activeToolLocked`;
- `newElement`, `multiElement`, `selectedLinearElement` and
  `editingTextElement`: the element's id, or `null`;
- `penMode`, and `isTouchScreen` (the editor interface's: false at first in
  jsdom, set for good by the first touch or pen pointer down);
- `storeAction`: the strongest macro action scheduled on the store during
  the op (`Store.scheduleAction`, which `scheduleCapture` and action results
  go through), with the store's precedence: `"IMMEDIATELY"`, then `"NEVER"`,
  then `"EVENTUALLY"`, or `null` if none;
- `storeMicroActions`: the micro actions scheduled, in order
  (`scheduleMicroAction`, which `updateScene` with `captureUpdate` uses, for
  example when an invisibly small new element is removed).

A case with `"recordLinearEditor": true` records the drawing state too, but
`selectedLinearElement` in full: `{elementId, isEditing,
selectedPointsIndices, lastClickedPoint (initialState's), isDragging,
hoverPointIndex, segmentMidPointHoveredCoords}` or `null`, and
`suggestedBinding`: the id of the element an arrow end being dragged would
bind to, or `null`.

| Op | Fields | Upstream call |
|---|---|---|
| `appPointerDown`, `appPointerMove`, `appPointerUp` | `x`, `y`, `shift?`, `ctrl?`, `alt?`, `pointerType?`, `pointerId?`, `pressure?` | `downAt` / `moveTo` / `upAt` on the `Pointer` of that type and id (`"mouse"` and 1 by default), with those modifiers. A move with that pointer not down is a hover (`handleCanvasPointerMove`). A move that drags the selection drags it, as the FFI does (with Alt, `duplicateDraggedSelection`); its random draws (`scene.mutateElement`'s `triggerUpdate`) match only in `recordDrawing` cases, which have the store. |
| `appClick` | as above | Down then up at (x, y). |
| `appDoubleClick` | as above | `doubleClickAt(x, y)` (only the `dblclick` event). Use it where it enters a group: elsewhere upstream starts text editing. |
| `appSelect`, `appAdd`, `appRemove`, `appClear` | `ids`, `deep?`, `includeLocked?` | `h.app.selection.select(ids, {deep, includeLocked})`, `add(ids, {includeLocked})`, `remove(ids)`, `clear()`. |
| `appSelectAll` | | `actionManager.executeAction(actionSelectAll)`. |
| `appSetState` | any of `boxSelectionMode`, `gridModeEnabled`, `gridSize`, `gridStep`, `width`, `height`, `currentItem*` | `h.setState` with exactly the keys given; other keys are an error. `width`/`height` are the viewport, 0 × 0 in jsdom (a touch tap with the line or arrow tool reads `width`). |
| `appSetTool` | `tool`, `locked?` | `h.app.setActiveTool({type: tool, locked: !!locked})`, as the toolbar does. A drawing tool clears the selection; `freedraw` schedules a capture. |
| `appKey` | `key`, `shift?`, `ctrl?`, `alt?` | `Keyboard.keyPress(key)` with those modifiers: `"Enter"`, `"Escape"`, `"Delete"`, or a character (`"d"` with `ctrl` duplicates). |
| `appFinalize` | `key?` (`"Enter"`, the default, or `"Escape"`) | `Keyboard.keyPress`: finalizes a multi-point line or arrow (`actionFinalize`). |
| `appExitTextEditor` | | `Keyboard.exitTextEditor` on the open text editor (Escape in it), for example the one a new sticky note opens. An error if none is open. |

Pointer events are pepjs's `PointerEvent` polyfill, which keeps a `pressure`
only while a button is down. The harness sets `buttons` as a browser does (1
from pointer down to pointer up, 0 on pointer up and hover) and sends the op's
`pressure` while pressed: 0.5 by default, which is what a pressed mouse
reports and what freedraw takes as "simulate pressure". Pointer up always
reports 0.

Avoid gestures that reach what Rust doesn't model: a click on a lone selected
text (it starts text editing), Ctrl+Alt (the lasso), Alt while box-selecting
(the lasso), and a double click that doesn't enter a group. Mind the
editor state that sticks for the rest of a case: the first touch or pen
pointer down sets `isTouchScreen` (a mouse click with the line tool then
draws a fixed-size line instead of starting a multi-point line), and the first
pen pointer down turns on `penMode` (touch then no longer draws).

## Comparing in Rust

- **Nondeterministic fields: none.** Nothing needs masking when the port
  mirrors the PRNG draw order. If a test can't mirror the draw order yet, mask
  `versionNonce` and nothing else.
- Compare parsed JSON values, not text. Object key order is not meaningful.
  Numbers come from JS's shortest round-trip formatting: `-0` is written as
  `0`, and `NaN`/`Infinity` would be written as `null` (none occur today).
  Integers have no `.0`.
- Properties whose value is `undefined` are absent (for example
  `strokeSharpness` after restore). Upstream deletes some keys and sets others
  to `undefined`, and both serialize the same way.
- Floats should match exactly where the port keeps upstream's arithmetic order
  (see the porting rules in `AGENTS.md`). Geometry such as
  `x: 106.00000000000001` after a move is the real result. If you knowingly
  deviate, compare with a tolerance and mark the test with `// DEVIATION:`.

## Cases

`ls cases/` gives the list. Each case's `description` field says what it pins
down. Coverage:

- **Upstream fixtures:** `diagramFixture`, which has duplicate ids, and the
  `elementFixture` rectangle-with-link, embeddable and text elements.
- **Legacy shapes:** `strokeSharpness`, `boundElementIds`, v1 focus/gap
  bindings (inside and orbit, a rotated target, a missing target, sparse
  elements), `font: "20px Virgil"`, `rawText`, `draw`, legacy arrowheads,
  invalid points, `moveMidPointsWithElement`.
- **Restore edge cases:** missing fields, negative width/height, duplicate
  ids, deleted and invisible elements, oversized linears, unknown types and
  props, appState normalisation, local elements.
- **Structure:** frames (including a magic frame and an orphan child), nested
  groups, images with `files`, freedraw, sticky notes.
- **Text in containers:** rectangle, ellipse, diamond and arrow-label
  containers, plus container repair.
- **Bindings:** bound arrows when moving shapes or the arrow itself,
  inside/orbit on rotated targets, `fixedPoint` normalisation, elbow arrow
  bindings.
- **Indices, mutation and merging:** fractional indices (`syncInvalidIndices`
  and `syncMovedIndices`), `mutateElement` and `bumpVersion` basics,
  `reconcileElements` and `bumpElementVersions`.
- **Actions (`actions-*`):** element constructors for every type, insertion
  with fractional indices, paste, delete (bindings, frames, groups, elbow
  arrows), duplicate (bindings, groups, frames), z-order (deleted elements,
  containers, groups, edited groups, frames), group and ungroup (across
  frames).
- **Transform (`transform-*`):** single and multiple resize (every handle,
  flips, aspect ratio, from center, labels, bound arrows, text, lines,
  freedraw, images, groups), rotation (single, multiple, discrete, frames),
  style and text property actions, text edit commits (wrapping, container
  growth, deletion), bind/unbind text, arrow binding, sticky notes.
- **Frames geometry (`frames-geometry-*`):** pasting into the frame under
  the paste position, resizing a frame over elements, dragging into, between
  and out of frames, nested groups crossing a frame's edge (new frames,
  resizes, edited groups), rotated shapes, lines and arrows at the edges,
  and freedraw hit tests (fill polygon, stroke outline) deciding a paste's
  frame.
- **History (`history-*`):** commits in the three capture modes (a drag
  captured with the next `IMMEDIATELY` commit), undo and redo of property
  changes, creation, deletion, z-order, groups, text edits, duplication and
  resizes; binding repair on undo (labels, arrows); app state entries
  (background, name, selection filtered against deleted elements, redo kept
  on app-state-only entries); and collaboration: remote updates through
  `NEVER` micro actions, entries skipped because a peer deleted their
  elements, and `history-multiplayer-*`, ported from the multiplayer tests of
  `tests/history.test.tsx`.
- **Rendering (`render-*`):** SVG export of every element type: fill
  styles, stroke styles and widths, roughness 0 to 2, rounded and sharp
  corners, rotation, opacity, lines (curved, closed, filled), every
  arrowhead (straight, curved and short segments), elbow arrows, text
  (alignment, fonts, line height, RTL, escaping), container and arrow labels
  (masks), frames (clipping, outlines, names, truncation, magic frames,
  `exportingFrame`), images (crop, mirroring, roundness, missing files,
  `reuseImages`, dark mode), freedraw (simulated and real pressure, constant
  width, closed fills), sticky notes, embeddable and iframe placeholders,
  links, the export size options, backgrounds, dark theme and `embedScene`.
- **Libraries (`library-*`):** loading upstream's v1 fixture, v2 files with
  legacy, partial (missing or falsy `id`, `status`, `created`), deleted-only,
  element-less and junk items, invalid files, `libraryItems || library`;
  saving (key order); `actionAddToLibrary` (bound text, groups, frame
  children, a disabled type); merging; the items hash; the square grid
  (upstream's test, 1 to 5 items); and inserting (new ids with bindings,
  groups and frames kept, duplicate ids across items, a frame under the
  insert position, grid snapping).
- **Transform handles (`selection-transform-handles`):** handle positions
  and the handle under a point for every element kind (rotated, small,
  two-point lines both ways, labelled arrows, elbow arrows, frames, images
  and the crop editor, freedraw, locked) and multi-element selections, for
  mouse, pen and touch, at two zooms, on desktop, phone and mobile tablet.
- **Selection on the real editor (`app-selection-*`):** clicks, shift- and
  ctrl-clicks, empty-canvas and bounding-box-only clicks, box selection
  (contain and overlap, shift, ctrl from inside an element, the empty first
  move), groups and double clicks into nested groups, frames and their
  children, locked elements, alt-click cycling, select all, and the
  `AppSelection` calls, each with the undo-step decision.
- **Drawing on the real editor (`app-draw-*`):** shapes (drags in every
  direction, Shift, Alt, a click that is too small, currentItem styles, the
  tool lock), the grid with and without Ctrl, frames and drawing inside them,
  sticky notes and the text editor they open, freedraw (mouse, touch, pen
  pressures, dots, loops, pen mode, a second finger), lines and arrows (Shift,
  arrow types and arrowheads, touch taps at two viewport widths) and
  multi-point lines and arrows with the mouse (hover, commit zone, Enter and
  Escape, closing a polygon). `app-draw-arrow-binding` is for the
  arrow-binding item: arrows drawn onto shapes, which bind.

## Adding a case

1. Write `cases/<name>.json`. Prefer complete elements unless the case is
   about missing fields. Legacy migrations such as focus/gap bindings run on
   the raw input elements, so a missing `angle` or `roughness` changes the
   result.
2. Run `golden/generate.sh <name>` and read the steps in
   `expected/<name>.json`. If an op you expected to work produced an `error`
   step, the case or the harness is wrong.
3. If you need a new op, add it to `applyOp` in `generate.test.ts` as a thin
   wrapper around one upstream function, and add a row to the table above.
