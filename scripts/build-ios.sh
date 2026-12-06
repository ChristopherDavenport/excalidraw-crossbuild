#!/usr/bin/env bash
# Build ios/ExcalidrawFFI.xcframework (iOS device, iOS Simulator and macOS
# slices) and generate the Swift bindings into the ios/ Swift package.
#
# Requires macOS with Xcode, and
# `rustup target add aarch64-apple-ios aarch64-apple-ios-sim x86_64-apple-ios aarch64-apple-darwin x86_64-apple-darwin`.
# Then, in ios/: `swift test` (macOS) or
# `xcodebuild test -scheme ExcalidrawMobile -destination 'platform=iOS Simulator,name=<device>'`.
#
# NOTE: written on Linux; not yet run on a Mac (the CI workflow is its first run).
set -euo pipefail
cd "$(dirname "$0")/.."
pkg=ios
work=target/xcframework
rm -rf "$work" "$pkg/ExcalidrawFFI.xcframework"
mkdir -p "$work/headers" "$work/ios-sim" "$work/macos" "$pkg/Sources/ExcalidrawMobile"

for t in aarch64-apple-ios aarch64-apple-ios-sim x86_64-apple-ios aarch64-apple-darwin x86_64-apple-darwin; do
  cargo build --release -p excalidraw-ffi --target "$t"
done
lipo -create \
  target/aarch64-apple-ios-sim/release/libexcalidraw_ffi.a \
  target/x86_64-apple-ios/release/libexcalidraw_ffi.a \
  -output "$work/ios-sim/libexcalidraw_ffi.a"
lipo -create \
  target/aarch64-apple-darwin/release/libexcalidraw_ffi.a \
  target/x86_64-apple-darwin/release/libexcalidraw_ffi.a \
  -output "$work/macos/libexcalidraw_ffi.a"

cargo run -q --release -p excalidraw-ffi --bin uniffi-bindgen -- \
  generate --library target/aarch64-apple-ios/release/libexcalidraw_ffi.a \
  --language swift --out-dir "$work/gen" --no-format
cp "$work/gen/excalidraw_ffi.swift" "$pkg/Sources/ExcalidrawMobile/"
cp "$work/gen/excalidraw_ffiFFI.h" "$work/headers/"
# The framework module must be named after the FFI module the Swift file imports.
cp "$work/gen/excalidraw_ffiFFI.modulemap" "$work/headers/module.modulemap"

xcodebuild -create-xcframework \
  -library target/aarch64-apple-ios/release/libexcalidraw_ffi.a -headers "$work/headers" \
  -library "$work/ios-sim/libexcalidraw_ffi.a" -headers "$work/headers" \
  -library "$work/macos/libexcalidraw_ffi.a" -headers "$work/headers" \
  -output "$pkg/ExcalidrawFFI.xcframework"
echo "Built $pkg/ExcalidrawFFI.xcframework and the Swift bindings"
