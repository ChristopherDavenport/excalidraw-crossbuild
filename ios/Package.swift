// swift-tools-version:5.9
// The Swift package of excalidraw-mobile: the generated UniFFI bindings
// (`ExcalidrawMobile`) over the Rust library, and their tests.
//
// - Linux: links the host build of the library,
//   `target/release/libexcalidraw_ffi.so`. `ios/generate.sh` builds it and
//   generates the bindings; `ios/test.sh` runs the tests.
// - Apple platforms: uses `ExcalidrawFFI.xcframework` (iOS, iOS Simulator
//   and macOS slices), which `scripts/build-ios.sh` builds here together
//   with the bindings. Then `swift test` runs the tests on macOS, and
//   `xcodebuild test -scheme ExcalidrawMobile -destination 'platform=iOS
//   Simulator,...'` on the simulator.
import Foundation
import PackageDescription

#if os(Linux)
let hostLibDir = URL(fileURLWithPath: #filePath)
    .deletingLastPathComponent()
    .appendingPathComponent("../target/release")
    .standardizedFileURL.path
// the header and module map from `generate.sh`; links libexcalidraw_ffi
let ffiTarget: Target = .systemLibrary(name: "excalidraw_ffiFFI", path: "Sources/excalidraw_ffiFFI")
let linker: [LinkerSetting] = [
    .unsafeFlags(["-L", hostLibDir, "-Xlinker", "-rpath", "-Xlinker", hostLibDir]),
]
#else
let ffiTarget: Target = .binaryTarget(name: "excalidraw_ffiFFI", path: "ExcalidrawFFI.xcframework")
let linker: [LinkerSetting] = []
#endif

let package = Package(
    name: "ExcalidrawMobile",
    platforms: [.iOS(.v15), .macOS(.v13)],
    products: [
        .library(name: "ExcalidrawMobile", targets: ["ExcalidrawMobile"]),
        .library(name: "ExcalidrawMobileRendering", targets: ["ExcalidrawMobileRendering"]),
    ],
    targets: [
        ffiTarget,
        .target(
            name: "ExcalidrawMobile",
            dependencies: ["excalidraw_ffiFFI"],
            linkerSettings: linker
        ),
        // hand-written, over the generated bindings (kept in their own
        // target so `generate.sh` owns `ExcalidrawMobile` alone): display
        // list to platform-neutral drawing operations, CSS colors, and the
        // CoreGraphics backend (Apple platforms only)
        .target(
            name: "ExcalidrawMobileRendering",
            dependencies: ["ExcalidrawMobile"]
        ),
        .testTarget(
            name: "ExcalidrawMobileRenderingTests",
            dependencies: ["ExcalidrawMobileRendering", "ExcalidrawMobile"],
            linkerSettings: linker
        ),
        .testTarget(
            name: "ExcalidrawMobileTests",
            dependencies: ["ExcalidrawMobile"],
            linkerSettings: linker
        ),
    ]
)
