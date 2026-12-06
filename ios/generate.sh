#!/usr/bin/env bash
# Build the host library (target/release) and generate the Swift bindings
# into the package: Sources/ExcalidrawMobile/excalidraw_ffi.swift, and the
# C header and module map of the excalidraw_ffiFFI system library.
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build --release -p excalidraw-ffi
lib=target/release/libexcalidraw_ffi.so
[[ -f $lib ]] || lib=target/release/libexcalidraw_ffi.dylib
gen=$(mktemp -d)
trap 'rm -rf "$gen"' EXIT
cargo run -q --release -p excalidraw-ffi --bin uniffi-bindgen -- \
  generate --library "$lib" --language swift --out-dir "$gen" --no-format
ffi=ios/Sources/excalidraw_ffiFFI
mkdir -p ios/Sources/ExcalidrawMobile "$ffi"
cp "$gen/excalidraw_ffi.swift" ios/Sources/ExcalidrawMobile/
cp "$gen/excalidraw_ffiFFI.h" "$ffi/"
# a system library: the generated module map plus the library to link
cat > "$ffi/module.modulemap" <<'MAP'
module excalidraw_ffiFFI {
    header "excalidraw_ffiFFI.h"
    link "excalidraw_ffi"
    export *
}
MAP
echo "Swift bindings generated in ios/Sources"
