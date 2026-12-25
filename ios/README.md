# iOS / Swift

The Swift package `ExcalidrawCrossbuild`: the bindings UniFFI generates from
`crates/excalidraw-crossbuild-ffi`, the same API as Kotlin and TypeScript, and its
tests.

- `Package.swift`:
  - on Linux, links the host build of the library (`target/release`);
  - on Apple platforms, uses `ExcalidrawCrossbuildFFI.xcframework`, with iOS, iOS Simulator and macOS slices.
- `generate.sh`: builds the host library and generates the bindings into
  `Sources/` (gitignored).
- `test.sh`: `generate.sh`, then `swift test`.
- `Sources/ExcalidrawCrossbuildUI/` (hand-written; its own target so
  that `ExcalidrawCrossbuild` holds only the generated bindings): the display
  list renderer, stage 1. `DisplayListTranslator` turns a `DisplayList`
  into platform-neutral `RenderOp`s, following the Android
  `ExcalidrawCanvasRenderer` step by step (frame clip, transform, clip-out,
  opacity layer, paths, aligned text, images and crops, frame-name labels
  cut by `fitFrameName`); `CssColor` ports `CssColor.kt`.
  `CoreGraphicsRenderer.swift` maps the operations onto a `CGContext`; it
  only compiles on Apple platforms, where its tests look at bitmaps.
  Stage 2: `OverlayOperations` turns the editor overlays (selection
  borders and box, transform handles, rubber band, lasso, snap lines, focus
  points, crop marks and the faded uncropped image, line-editor points)
  into `RenderOp`s, a port of the Android `ExcalidrawOverlayRenderer` and
  `OverlayGeometry`; `AppleResources.swift` (Apple only)
  makes CTFonts of the bundled fonts and picks each character's face by
  its unicode-range, as a browser does (`BundledFonts`), and decodes
  scene images with ImageIO (`SceneImages`). Stage 3, the editor:
  `EditorController` (platform-neutral) owns the document, the view
  transform and the tool, takes abstract touches (`EditorTouch`: id, view
  point, `PointerKind`, pressure; modifiers; timestamps), ends the first
  finger's gesture when a second goes down and then pans and zooms about
  the fingers' centre, detects double taps (300 ms, 30 pt) for
  `doubleTap`, syncs the tool from `pointerUp`, reports changes, and gives
  `renderOperations(viewSize:)` (the culled scene and the overlays under
  the view transform). A port of the Android `ExcalidrawEditorView` and
  `EditorInput` (`EditorInput.swift`). `TextEditSession` ports the web
  text editor (`text-editor.ts`): the edit box, style and commit rules (a
  new label is one undo step). `ExcalidrawEditorView.swift` (UIKit only,
  tested on the simulator) forwards `UITouch`es, draws with `CoreGraphicsRenderer` and
  hosts a `UITextView` for the text being edited.
  Tests: `Tests/ExcalidrawCrossbuildUITests/`, on Linux too.
- `Tests/ExcalidrawCrossbuildTests/`:
  - `ApiScenarios.swift`, every scenario of the Kotlin `android/shared-tests/.../ApiScenarios.kt`;
  - a smoke test.

  Keep the scenarios in step with the Kotlin and TypeScript ports (`web/packages/excalidraw-crossbuild-web/test/api-scenarios.ts`).

- `sample/`: the sample app, the counterpart of `android/sample` (it opens the
  same drawing): `ExcalidrawEditorView` with a toolbar. Its UI test uses it
  with real touches and the on-screen keyboard.

## Linux

Install the Swift toolchain for your distribution from
[swift.org](https://www.swift.org/install/linux/). The tarball works from a
user directory, without root. Then:

```sh
ios/test.sh
```

## macOS and iOS

```sh
rustup target add aarch64-apple-ios aarch64-apple-ios-sim x86_64-apple-ios aarch64-apple-darwin x86_64-apple-darwin
scripts/build-ios.sh                 # ios/ExcalidrawCrossbuildFFI.xcframework and the bindings
cd ios && swift test                 # on macOS
xcodebuild test -scheme <scheme> -destination 'platform=iOS Simulator,name=<iPhone>'
```

The sample app needs Xcode 16 or later, and `scripts/build-ios.sh` run first.
Open `sample/ExcalidrawSample.xcodeproj`, or run its test:

```sh
cd ios/sample && xcodebuild test -project ExcalidrawSample.xcodeproj -scheme ExcalidrawSample \
  -destination 'platform=iOS Simulator,name=<iPhone>'
```

`.github/workflows/swift.yml` runs all of these: the Linux tests, and on macOS
the XCFramework, `swift test`, the iOS Simulator and the sample app, whose
screenshots are the run's artifact `ios-sample`.

## Not yet

- a real device: the tests run on the simulator; and right-to-left text;
- the drawing caches of the Android renderer, PNG export and a render
  comparison;
- distribution: an app can't depend on this package from git yet, since the
  XCFramework is built, not committed. Releases would publish it as a
  `binaryTarget(url:checksum:)`.
