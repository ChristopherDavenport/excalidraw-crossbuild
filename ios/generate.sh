#!/usr/bin/env bash
# Build the host library (target/release) and generate the Swift bindings
# into the package: Sources/ExcalidrawCrossbuild/excalidraw_crossbuild_ffi.swift, and the
# C header and module map of the excalidraw_crossbuild_ffiFFI system library.
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build --release -p excalidraw-crossbuild-ffi
lib=target/release/libexcalidraw_crossbuild_ffi.so
[[ -f $lib ]] || lib=target/release/libexcalidraw_crossbuild_ffi.dylib
gen=$(mktemp -d)
trap 'rm -rf "$gen"' EXIT
cargo run -q --release -p excalidraw-crossbuild-ffi --bin uniffi-bindgen -- \
  generate --library "$lib" --language swift --out-dir "$gen" --no-format
ffi=ios/Sources/excalidraw_crossbuild_ffiFFI
mkdir -p ios/Sources/ExcalidrawCrossbuild "$ffi"
cp "$gen/excalidraw_crossbuild_ffi.swift" ios/Sources/ExcalidrawCrossbuild/
cp "$gen/excalidraw_crossbuild_ffiFFI.h" "$ffi/"
# a system library: the generated module map plus the library to link
cat > "$ffi/module.modulemap" <<'MAP'
module excalidraw_crossbuild_ffiFFI {
    header "excalidraw_crossbuild_ffiFFI.h"
    link "excalidraw_crossbuild_ffi"
    export *
}
MAP
echo "Swift bindings generated in ios/Sources"
