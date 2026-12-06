# Handoff

The state of the project and what comes next, for picking the work up in a new session. Read `CLAUDE.md` (porting rules) and `README.md` (status, API, verification) first. This file holds what those don't: decisions taken, the roadmap, known gaps, and practical lessons.

Last updated: 2026-12-05, with the drawing sessions on top of `26971f4` (commit pending).

## Where things stand

The library reads, normalizes, edits, renders and writes Excalidraw scenes exactly as upstream does, and is usable from Kotlin. Everything is committed on `main`.

| Commit | Content |
|---|---|
| `cc76602` | Milestone 1: model, restore, mutate, fractional indices, reconcile, text, rough, geometry and binding, actions, transforms, UniFFI |
| `d5871ff` | Sticky-note layout `bindings` option |
| `8f30aee` | Elbow arrows, frame geometry, freedraw hit tests, rendering and SVG export, `excalidraw-fonts`, Obsidian `.md`, copy fix, `android/`, `acceptance/`, `THIRD_PARTY_NOTICES.md` |
| `34d2b04` | MIT `LICENSE` |
| `02610b9` | Undo/redo (`history/`), sync increments |
| `c79fe8b` | Selection model, selection tool gestures, hit tests, transform handles, selection overlay |
| (pending) | Drawing sessions: the shape, frame, sticky-note, freedraw, line and arrow tools |

Checks with the drawing sessions:
- **Tests:** `cargo test --workspace` passes 604 tests and clippy is clean.
- **Golden:** 141 cases and 1150 steps exact, with the known gaps listed in `KNOWN_GAPS` (`tests/golden.rs`): `app-draw-arrow-binding` (item 4) and the sticky note's label.
- **Kotlin on the JVM:** 28/28 pass.
- **Acceptance (`SKIP_APP=1 acceptance/run.sh`):** exit 0.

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
  4. **Point editing and binding** (next): point editing for lines and arrows, with binding while an arrow end is dragged (upstream `LinearElementEditor`, binding strategies), including arrows binding as they are drawn.
  5. Files and appState access (`fileData(id)`, background, grid, name), then PNG export with the scene embedded (`embed::embed_scene_in_png` exists but is not exposed).
  6. Libraries (`.excalidrawlib`) and the skeleton API (`convertToExcalidrawElements`).
  7. Display-list caching per element version. The display list takes about 85 ms on 2,000 elements, which caps dragging at about 10 fps.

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
  - Alt-drag duplication, grid and object snapping, the line editor, cropping and links are not in the gesture.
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
  - Arrows don't bind while drawn, and there is no object snapping. Both are item 4 or later; `app-draw-arrow-binding` is ready for item 4.
  - A sticky note returns `editTextInContainer`: the app edits the label with its own editor (`startTextEditing` is not ported).
  - The text, image, embeddable, eraser, laser, lasso and autoshape tools are not drawing tools.
  - FFI: `setActiveTool(Selection)` also drops a drawing session, where upstream leaves a stale `newElement`. The selection tool never changes the line editor's element.
- **Upstream behaviour that surprised me:**
  - `Scene.triggerUpdate` draws a random `sceneNonce` on each scene update (`scene::trigger_update` makes the same draw). Loading the scene draws one too, so the first element's seed is the second number drawn.
  - The store draws an id and a nonce per durable increment, so drawn elements get ids `id0`, `id3`, `id6`…
  - `selection.clear()` is a batched `setState`. An `actionFinalize` in the same pointer down computes its result from the selection before the clear, and that result wins.
  - `pointsEqual` defaults to a tolerance of `PRECISION`, and its comparison is strict, so a tolerance of 0 never matches.

## Known gaps and open questions

The README's "Not yet supported" section is the user-facing list. Beyond it:

- **API gaps found by the Android and acceptance tests:**
  - image data is only reachable through `toJson()`;
  - no `.excalidraw.png` writer;
  - images can only be added through `paste`;
  - `createElement("frame")` doesn't adopt the elements under it, which upstream's new-frame flow does through `add_elements_in_new_frame` in `actions/frame.rs`;
  - frame names aren't in the display list;
  - `toObsidianMarkdown` has no Kotlin default argument;
  - creating a text element and then typing it is two undo steps (the web app gives one); `update_element` has a capture parameter, `create_element` doesn't yet;
  - `doubleTap` only enters groups; deciding to edit a text or container is left to the app (upstream's `handleCanvasDoubleClick` has that logic, unported).
- **History performance:** every commit copies the whole scene into a new snapshot. Upstream shares unchanged objects. Measure on 2,000+ elements before shipping.
- **iOS is untested.** `scripts/build-ios.sh` and a Swift test target need a Mac, or a macOS CI runner once the repo has a remote (it has none yet).
- **Fonts:**
  - Safari was not measured, only Playwright's WebKit on Linux.
  - Check the OFL reserved font names (Lilita One, Cascadia Code, Source) before release: converting or subsetting a font may count as a modification, and then those names can't be used.
  - CJK is the optional `cjk` feature (13 MB).
- **Upstream bug we copy on purpose:** the SVG export rotates a clipped frame with radians in `rotate()` (`export.ts` 1139-1141; ours is `render/export.rs`). The display list is correct.

## How to verify

```sh
cargo fmt --all --check && cargo clippy --workspace --all-targets && cargo test --workspace
cargo test -p excalidraw-core --test golden -- --nocapture     # prints "golden: N cases, M steps ok, ..."
golden/generate.sh <case>        # regenerate one case only; never a full run unless every case changed
SKIP_APP=1 acceptance/run.sh     # 1 min: our corpus through upstream's loader and export
acceptance/run.sh                # ~10 min: also the real excalidraw-app with Playwright
(cd android && ./gradlew :jvm-tests:test)   # Kotlin through the generated bindings; see android/README.md
```

## This machine

- **Paths:**
  - JDK: `/home/chris/android-studio/jbr`.
  - Android SDK: `/home/chris/Android/Sdk`, with NDK `30.0.16248370`.
  - AVD: `Pixel_10_API37` (x86_64, KVM). Run it headless; see `android/README.md`.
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
- **UniFFI:**
  - Error fields can't be named `message`, because it clashes with Kotlin's `Throwable.message`. Ours use `reason`.
  - Foreign callbacks that throw panic in Rust, so the document's mutex recovers from poisoning.
- **Gradle:** the bindings-generation task must declare its inputs, or the JVM tests run against stale bindings.
