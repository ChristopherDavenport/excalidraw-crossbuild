#!/usr/bin/env bash
# Build an XCFramework (device + simulator) and Swift bindings for iOS.
#
# Requires macOS with Xcode, and
# `rustup target add aarch64-apple-ios aarch64-apple-ios-sim x86_64-apple-ios`.
# Output: dist/ios/ExcalidrawFFI.xcframework and dist/ios/Sources/ExcalidrawMobile/excalidraw_ffi.swift,
# laid out as a Swift package (dist/ios/Package.swift).
#
# NOTE: not yet exercised in CI or on a device.
set -euo pipefail
cd "$(dirname "$0")/.."
out=dist/ios
rm -rf "$out"
mkdir -p "$out/headers" "$out/Sources/ExcalidrawMobile"

for t in aarch64-apple-ios aarch64-apple-ios-sim x86_64-apple-ios; do
  cargo build --release -p excalidraw-ffi --target "$t"
done
mkdir -p target/ios-sim-universal
lipo -create \
  target/aarch64-apple-ios-sim/release/libexcalidraw_ffi.a \
  target/x86_64-apple-ios/release/libexcalidraw_ffi.a \
  -output target/ios-sim-universal/libexcalidraw_ffi.a

cargo run -q --release -p excalidraw-ffi --bin uniffi-bindgen -- \
  generate --library target/aarch64-apple-ios/release/libexcalidraw_ffi.a \
  --language swift --out-dir "$out/gen" --no-format
mv "$out/gen/excalidraw_ffi.swift" "$out/Sources/ExcalidrawMobile/"
mv "$out/gen/excalidraw_ffiFFI.h" "$out/headers/"
# The framework module must be named after the FFI module the Swift file imports.
mv "$out/gen/excalidraw_ffiFFI.modulemap" "$out/headers/module.modulemap"
rm -rf "$out/gen"

xcodebuild -create-xcframework \
  -library target/aarch64-apple-ios/release/libexcalidraw_ffi.a -headers "$out/headers" \
  -library target/ios-sim-universal/libexcalidraw_ffi.a -headers "$out/headers" \
  -output "$out/ExcalidrawFFI.xcframework"

cat > "$out/Package.swift" <<'SWIFT'
// swift-tools-version:5.9
import PackageDescription

let package = Package(
    name: "ExcalidrawMobile",
    platforms: [.iOS(.v15)],
    products: [.library(name: "ExcalidrawMobile", targets: ["ExcalidrawMobile"])],
    targets: [
        .binaryTarget(name: "excalidraw_ffiFFI", path: "ExcalidrawFFI.xcframework"),
        .target(name: "ExcalidrawMobile", dependencies: ["excalidraw_ffiFFI"]),
    ]
)
SWIFT
echo "iOS artifacts in $out"
