# Android

Gradle project that uses `excalidraw-ffi` from Kotlin.

- `excalidraw/`: Android library: the generated Kotlin bindings, the `.so` files, and `ExcalidrawCanvasRenderer`, which draws a `DisplayList` on an `android.graphics.Canvas` with the bundled fonts. `DisplayListMirror` applies a `DisplayListSession`'s deltas (only changed items cross the FFI), `drawCached` replays its unchanged items from recorded `Picture`s, and `drawBitmaps` draws them from bitmaps at the current zoom (upstream's `elementWithCanvasCache`; much faster zoomed out, above all on the GPU). The sample app draws with `drawBitmaps`, and zooms with two fingers. Frame names (`DrawPrimitive.FrameName`) keep a constant size on screen: set `renderer.screenDensity` to `displayMetrics.density`, and pass the view matrix to `draw`/`drawCached`/`drawItem`; they are never cached.
- `jvm-tests/`: the API scenarios on the desktop JVM against the host build of the library (JNA). Fast, no emulator.
- `shared-tests/`: the scenarios themselves (`ApiScenarios.kt`), shared by the JVM and device tests.
- `excalidraw/src/androidTest/`: the same scenarios on a device, plus:
  - font checks;
  - a render comparison against upstream: every golden render step, as the web conformance page compares it (see below);
  - timings.
- `sample/`: a minimal app that opens a scene, drags the tapped element and saves.
- `render-ref/rasterize.mjs`: renders the reference PNGs with Playwright's Chromium.

## Setup

```sh
export JAVA_HOME=/path/to/android-studio/jbr ANDROID_HOME=/path/to/Android/Sdk
```

- The NDK goes under `$ANDROID_HOME/ndk/`; `scripts/build-android.sh` finds it there.
- Install `cargo install cargo-ndk`.
- Add the Rust targets with `rustup target add aarch64-linux-android armv7-linux-androideabi x86_64-linux-android i686-linux-android`.
- Android Studio writes `local.properties`; it is machine-specific and gitignored.

## Running

Run these from `android/`:

```sh
./gradlew :jvm-tests:test                 # JVM tests (builds the host library and bindings)
./gradlew :jvm-tests:renderReferences     # golden render steps + upstream's SVGs + Chromium PNGs into build/render-ref
emulator -avd <avd> -no-window -no-audio -no-boot-anim -gpu swiftshader_indirect &
./gradlew :excalidraw:connectedDebugAndroidTest -Pexcalidraw.abis=x86_64   # runs scripts/build-android.sh first
./gradlew :sample:installDebug && adb shell am start -n excalidraw.mobile.sample/.MainActivity --ez fresh true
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
