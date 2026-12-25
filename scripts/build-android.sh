#!/usr/bin/env bash
# Build the FFI library for Android ABIs and generate the Kotlin bindings.
#
# Requires: the Android NDK, `cargo install cargo-ndk`, and
# `rustup target add aarch64-linux-android armv7-linux-androideabi x86_64-linux-android`.
# The NDK is taken from ANDROID_NDK_HOME, else the newest one under
# $ANDROID_HOME/ndk (or ~/Android/Sdk/ndk).
# ABIS (comma-separated, default arm64-v8a,armeabi-v7a,x86_64) picks the ABIs,
# e.g. ABIS=x86_64 for the emulator only.
# Output: dist/android/jniLibs/<abi>/libexcalidraw_crossbuild_ffi.so and dist/android/kotlin/.
# The Kotlin bindings use JNA: add `net.java.dev.jna:jna:<ver>@aar` to the app
# (android/excalidraw does this).
set -euo pipefail
cd "$(dirname "$0")/.."

if [[ -z ${ANDROID_NDK_HOME:-} ]]; then
  sdk=${ANDROID_HOME:-${ANDROID_SDK_ROOT:-$HOME/Android/Sdk}}
  ndk=$(ls -d "$sdk"/ndk/*/ 2>/dev/null | sort -V | tail -1 || true)
  [[ -n $ndk ]] || { echo "no NDK: set ANDROID_NDK_HOME or install one under $sdk/ndk" >&2; exit 1; }
  export ANDROID_NDK_HOME=${ndk%/}
fi
echo "NDK: $ANDROID_NDK_HOME"

out=dist/android
abis=${ABIS:-arm64-v8a,armeabi-v7a,x86_64}
targets=()
for abi in ${abis//,/ }; do targets+=(-t "$abi"); done

rm -rf "$out"
cargo ndk "${targets[@]}" -o "$out/jniLibs" build --release -p excalidraw-crossbuild-ffi
# Bindings are generated from a host build of the same crate (metadata only).
cargo build --release -p excalidraw-crossbuild-ffi
lib=target/release/libexcalidraw_crossbuild_ffi.so
[[ -f $lib ]] || lib=target/release/libexcalidraw_crossbuild_ffi.dylib
cargo run -q --release -p excalidraw-crossbuild-ffi --bin uniffi-bindgen -- \
  generate --library "$lib" --language kotlin --out-dir "$out/kotlin" --no-format
echo "Android artifacts in $out"
