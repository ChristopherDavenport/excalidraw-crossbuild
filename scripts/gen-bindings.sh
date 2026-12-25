#!/usr/bin/env bash
# Build the FFI library and generate Kotlin + Swift bindings into bindings/.
# Cross-compiling for Android (cargo-ndk) and iOS (xcframework) is not wired up yet.
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build -p excalidraw-crossbuild-ffi --release
lib=target/release/libexcalidraw_crossbuild_ffi.so
[[ -f $lib ]] || lib=target/release/libexcalidraw_crossbuild_ffi.dylib
for lang in kotlin swift; do
  cargo run -q -p excalidraw-crossbuild-ffi --bin uniffi-bindgen -- \
    generate --library "$lib" --language "$lang" --out-dir "bindings/$lang" --no-format
done
echo "bindings written to bindings/kotlin and bindings/swift"
