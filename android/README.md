# Android

Gradle project that uses `excalidraw-crossbuild-ffi` from Kotlin.

- `excalidraw/`: Android library: the generated Kotlin bindings, the `.so` files, and `ExcalidrawCanvasRenderer`, which draws a `DisplayList` on an `android.graphics.Canvas` with the bundled fonts. `DisplayListMirror` applies a `DisplayListSession`'s deltas (only changed items cross the FFI), `drawCached` replays its unchanged items from recorded `Picture`s, and `drawBitmaps` draws them from bitmaps at the current zoom (upstream's `elementWithCanvasCache`; much faster zoomed out, above all on the GPU). `ExcalidrawEditorView` (below) draws with `drawBitmaps`. Frame names (`DrawPrimitive.FrameName`) keep a constant size on screen: set `renderer.screenDensity` to `displayMetrics.density`, and pass the view matrix to `draw`/`drawCached`/`drawItem`; they are never cached.
  - `ExcalidrawOverlayRenderer` draws the editing overlays from the document (selection borders and transform handles, the multi-selection box, line-editor handles, focus points, snap lines, the lasso trail, the crop editor's marks and uncropped image), as the web editor's `paintOverlay`.
  - `ExcalidrawEditorView` is a ready-made editor, the native counterpart of the web `<excalidraw-editor>`: set `doc`, `tool` (and `toolLocked`, `dark`); it sends touch, pen (with pressure) and mouse to the pointer API with the key modifiers, pans and zooms with two fingers (ending the first finger's gesture first, as the web editor does), forwards mouse and pen hover while a line is placed or edited, and sends a double tap to `doubleTap`. It has `zoom`, `scrollTo`, `resetView`, `zoomToFit`, `undo`, `redo`, `deleteSelection`, `textTool`, and the listeners `onChange` (the elements changed), `onToolChange`, `onTextToolChange`, `onEditText` and `onError`. Its pure parts (modifier and pointer mapping, form factor, pinch math) are in `src/main/pure/EditorInput.kt`, tested on the JVM.
  - Text is edited in the view by `TextEditorController` (`view.textEditor`), the port of the web editor's `text-editor.ts`: a double tap on a text or shape (the core's `doubleTap` target), a sticky note drawn (`pointerUp`'s `editTextInContainer`), or a tap with `textTool` (not a core tool: the document keeps `Tool.SELECTION`; it ends after the tap unless `toolLocked`) opens an `EditText` over the canvas, in the text's bundled font, size × zoom, line height, alignment, color, opacity and angle; a label takes its container's text box. The edited element is hidden meanwhile. It commits on a press on the canvas, the back key, Escape or Ctrl+Enter, or focus loss, with the web editor's undo rules (selection set before the capturing call; a new label is `createElement(…, EVENTUALLY)` then `bindText`, one undo step; new free text only if not blank; `setText` for existing text, emptied → deleted), then gives the focus back to the view. To host the `EditText`, `ExcalidrawEditorView` is a `FrameLayout` that draws itself (`setWillNotDraw(false)`); add no children to it. `onEditText` returning true means the app edits the text itself. Its pure parts (font-family CSS by id, line heights, label box, edit-box placement) are in `src/main/pure/TextEditorGeometry.kt`, tested on the JVM.
- `jvm-tests/`: the API scenarios on the desktop JVM against the host build of the library (JNA). Fast, no emulator.
- `shared-tests/`: the scenarios themselves (`ApiScenarios.kt`), shared by the JVM and device tests.
- `excalidraw/src/androidTest/`: the same scenarios on a device, plus:
  - font checks;
  - a render comparison against upstream: every golden render step, as the web conformance page compares it (see below);
  - timings.
- `sample/`: a minimal app that opens a scene in `ExcalidrawEditorView`, with a toolbar of tools (selection, lasso, rectangle, ellipse, arrow, line, freedraw, text), undo, redo, delete and save.
- `render-ref/rasterize.mjs`: renders the reference PNGs with Playwright's Chromium.

## Setup

```sh
export JAVA_HOME=/path/to/android-studio/jbr ANDROID_HOME=/path/to/Android/Sdk
```

- The NDK goes under `$ANDROID_HOME/ndk/`; `scripts/build-android.sh` finds it there.
- Install `cargo install cargo-ndk`.
- Add the Rust targets with `rustup target add aarch64-linux-android armv7-linux-androideabi x86_64-linux-android i686-linux-android`.
- `renderReferences` rasterizes with Playwright: run `npm ci` in `crates/excalidraw-crossbuild-fonts/tests/browser` (it needs a Chromium under `~/.cache/ms-playwright`, or `CHROMIUM_PATH`).
- Android Studio writes `local.properties`; it is machine-specific and gitignored.

## Running

Run these from `android/`:

```sh
./gradlew :jvm-tests:test                 # JVM tests (builds the host library and bindings)
./gradlew :jvm-tests:renderReferences     # golden render steps + upstream's SVGs + Chromium PNGs into build/render-ref
emulator -avd <avd> -no-window -no-audio -no-boot-anim -gpu swiftshader_indirect &
./gradlew :excalidraw:connectedDebugAndroidTest -Pexcalidraw.abis=x86_64   # runs scripts/build-android.sh first
./gradlew :sample:installDebug && adb shell am start -n excalidraw.crossbuild.sample/.MainActivity --ez fresh true
```

- Add `-Pexcalidraw.skipRust=true` to reuse what is already in `dist/android`.
- Render comparison results go to `build/render-compare/`: actual, expected and diff PNGs, `summary.txt`, `conformance.json` and `perf.txt`. `node scripts/conformance-report.mjs` (from the repository root) combines `conformance.json` with the browsers' results into one table.

## The render comparison

`RenderComparisonTest` uses the web conformance page's method, so the report
compares Android and the browsers in the same way:

- **Steps:** every step of `golden/cases/render-*.json`, with that step's export config, named `"<case> <step>"`.
- **Actual:** our `exportCanvas(config)` painted with `ExcalidrawCanvasRenderer`.
- **Expected:** upstream's own SVG for the step (`golden/expected/`), with whole-pixel size and the bundled fonts inlined, rasterized by headless Chromium on the host, since Android can't rasterize SVG.
- **Rule:** a pixel differs when a channel differs by more than 64 from every pixel within 1 px, and a step passes at 0.15 % or less.
- **Known differences:** steps that fail for understood reasons outside the renderer are listed in `KNOWN`, with the evidence:
  - `render-embed-scene 1` (no background): the frame outline's edge alpha differs between Skia and Chromium, and the `✓ 😀` glyphs come from Android's system fallback fonts.
  - The frame-name entries mirror the web page's. Upstream's canvas doesn't draw frame names either, but those steps pass anyway.
