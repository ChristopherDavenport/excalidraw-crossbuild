// swift-tools-version:5.9
// The Swift package of excalidraw-crossbuild: the generated UniFFI bindings
// (`ExcalidrawCrossbuild`) over the Rust library, and their tests.
//
// - Linux: links the host build of the library,
//   `target/release/libexcalidraw_crossbuild_ffi.so`. `ios/generate.sh` builds it and
//   generates the bindings; `ios/test.sh` runs the tests.
// - Apple platforms: uses `ExcalidrawCrossbuildFFI.xcframework` (iOS, iOS Simulator
//   and macOS slices), which `scripts/build-ios.sh` builds here together
//   with the bindings. Then `swift test` runs the tests on macOS, and
//   `xcodebuild test -scheme ExcalidrawCrossbuild -destination 'platform=iOS
//   Simulator,...'` on the simulator.
import Foundation
import PackageDescription

#if os(Linux)
let hostLibDir = URL(fileURLWithPath: #filePath)
    .deletingLastPathComponent()
    .appendingPathComponent("../target/release")
    .standardizedFileURL.path
// the header and module map from `generate.sh`; links libexcalidraw_crossbuild_ffi
let ffiTarget: Target = .systemLibrary(name: "excalidraw_crossbuild_ffiFFI", path: "Sources/excalidraw_crossbuild_ffiFFI")
let linker: [LinkerSetting] = [
    .unsafeFlags(["-L", hostLibDir, "-Xlinker", "-rpath", "-Xlinker", hostLibDir]),
]
#else
let ffiTarget: Target = .binaryTarget(name: "excalidraw_crossbuild_ffiFFI", path: "ExcalidrawCrossbuildFFI.xcframework")
let linker: [LinkerSetting] = []
#endif

let package = Package(
    name: "ExcalidrawCrossbuild",
    platforms: [.iOS(.v15), .macOS(.v13)],
    products: [
        .library(name: "ExcalidrawCrossbuild", targets: ["ExcalidrawCrossbuild"]),
        .library(name: "ExcalidrawCrossbuildUI", targets: ["ExcalidrawCrossbuildUI"]),
    ],
    targets: [
        ffiTarget,
        .target(
            name: "ExcalidrawCrossbuild",
            dependencies: ["excalidraw_crossbuild_ffiFFI"],
            linkerSettings: linker
        ),
        // hand-written, over the generated bindings (kept in their own
        // target so `generate.sh` owns `ExcalidrawCrossbuild` alone): display
        // list to platform-neutral drawing operations, CSS colors, and the
        // CoreGraphics backend (Apple platforms only)
        .target(
            name: "ExcalidrawCrossbuildUI",
            dependencies: ["ExcalidrawCrossbuild"]
        ),
        .testTarget(
            name: "ExcalidrawCrossbuildUITests",
            dependencies: ["ExcalidrawCrossbuildUI", "ExcalidrawCrossbuild"],
            linkerSettings: linker
        ),
        .testTarget(
            name: "ExcalidrawCrossbuildTests",
            dependencies: ["ExcalidrawCrossbuild"],
            linkerSettings: linker
        ),
    ]
)
