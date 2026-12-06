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

- a CoreGraphics renderer for the display list (Android has
  `ExcalidrawCanvasRenderer`, the web `canvas-renderer.ts`), font loading,
  scene images, PNG export, a render comparison and a sample app;
- distribution: an app can't depend on this package from git yet, since the
  XCFramework is built, not committed. Releases would publish it as a
  `binaryTarget(url:checksum:)`.
