# Android

Gradle project that uses `excalidraw-ffi` from Kotlin.

- `excalidraw/`: Android library: the generated Kotlin bindings, the `.so` files, and `ExcalidrawCanvasRenderer`, which draws a `DisplayList` on an `android.graphics.Canvas` with the bundled fonts.
- `jvm-tests/`: the API scenarios on the desktop JVM against the host build of the library (JNA). Fast, no emulator.
- `shared-tests/`: the scenarios themselves (`ApiScenarios.kt`), shared by the JVM and device tests.
- `excalidraw/src/androidTest/`: the same scenarios on a device, plus:
  - font checks;
  - a render comparison against Chromium's rendering of `exportSvg`;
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
./gradlew :jvm-tests:renderReferences     # scene JSON + exportSvg + Chromium PNGs into build/render-ref
emulator -avd <avd> -no-window -no-audio -no-boot-anim -gpu swiftshader_indirect &
./gradlew :excalidraw:connectedDebugAndroidTest -Pexcalidraw.abis=x86_64   # runs scripts/build-android.sh first
./gradlew :sample:installDebug && adb shell am start -n excalidraw.mobile.sample/.MainActivity --ez fresh true
```

- Add `-Pexcalidraw.skipRust=true` to reuse what is already in `dist/android`.
- Render comparison results go to `build/render-compare/`: actual, expected and diff PNGs, `summary.txt` and `perf.txt`.

## Known render differences

These scenes differ from the reference images, for reasons outside the renderer:

- **Frame names:** upstream draws them as DOM elements, not on the canvas, and the display list doesn't include them.
- **SVG image files:** Android has no SVG decoder.
- **The rotated frame in `render-frames`:** upstream's SVG export passes radians to SVG `rotate()`, and our export copies that faithfully. The canvas output is the correct one.
