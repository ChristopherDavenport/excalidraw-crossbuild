# iOS / Swift

The Swift package `ExcalidrawMobile`: the bindings UniFFI generates from
`crates/excalidraw-ffi`, the same API as Kotlin and TypeScript, and its
tests.

- `Package.swift`:
  - on Linux, links the host build of the library (`target/release`);
  - on Apple platforms, uses `ExcalidrawFFI.xcframework`, with iOS, iOS Simulator and macOS slices.
- `generate.sh`: builds the host library and generates the bindings into
  `Sources/` (gitignored).
- `test.sh`: `generate.sh`, then `swift test`.
- `Sources/ExcalidrawMobileRendering/` (hand-written; its own target so
  that `ExcalidrawMobile` holds only the generated bindings): the display
  list renderer, stage 1. `DisplayListTranslator` turns a `DisplayList`
  into platform-neutral `RenderOp`s, following the Android
  `ExcalidrawCanvasRenderer` step by step (frame clip, transform, clip-out,
  opacity layer, paths, aligned text, images and crops, frame-name labels
  cut by `fitFrameName`); `CssColor` ports `CssColor.kt`.
  `CoreGraphicsRenderer.swift` maps the operations onto a `CGContext`; it
  only compiles on Apple platforms and is untested until the macOS CI runs.
  Stage 2: `OverlayOperations` turns the editor overlays (selection
  borders and box, transform handles, rubber band, lasso, snap lines, focus
  points, crop marks and the faded uncropped image, line-editor points)
  into `RenderOp`s, a port of the Android `ExcalidrawOverlayRenderer` and
  `OverlayGeometry`; `AppleResources.swift` (Apple only, untested)
  registers the bundled fonts with CoreText (`BundledFonts`) and decodes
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
  untested) forwards `UITouch`es, draws with `CoreGraphicsRenderer` and
  hosts a `UITextView` for the text being edited.
  Tests: `Tests/ExcalidrawMobileRenderingTests/`, on Linux too.
- `Tests/ExcalidrawMobileTests/`:
  - `ApiScenarios.swift`, every scenario of the Kotlin `android/shared-tests/.../ApiScenarios.kt`;
  - a smoke test.

  Keep the scenarios in step with the Kotlin and TypeScript ports (`web/packages/excalidraw-mobile/test/api-scenarios.ts`).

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
scripts/build-ios.sh                 # ios/ExcalidrawFFI.xcframework and the bindings
cd ios && swift test                 # on macOS
xcodebuild test -scheme <scheme> -destination 'platform=iOS Simulator,name=<iPhone>'
```

`.github/workflows/swift.yml` runs both: the Linux tests, and on macOS the
XCFramework, `swift test` and the iOS Simulator.

## Not yet

- the CoreGraphics renderer run on Apple platforms (written, not yet
  compiled), the bundled fonts (it uses system fonts by name), image
  decoding from the scene's files, the drawing caches of the Android
  renderer, PNG export, a render comparison and a sample app;
- `ExcalidrawEditorView` (UIKit) compiled and run: written on Linux; its
  logic (`EditorController`, `TextEditSession`) is tested there;
- distribution: an app can't depend on this package from git yet, since the
  XCFramework is built, not committed. Releases would publish it as a
  `binaryTarget(url:checksum:)`.
