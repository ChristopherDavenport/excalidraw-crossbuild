#!/usr/bin/env bash
# Build the WebAssembly package (web/packages/excalidraw-crossbuild-web): compiles
# crates/excalidraw-crossbuild-ffi for wasm32-unknown-unknown, generates the TypeScript
# bindings with uniffi-bindgen-react-native (ubrn, wasm2 flavor; built from
# source by `npx ubrn` the first time), and bundles them into dist/.
#
# Requires: node and pnpm, `rustup target add wasm32-unknown-unknown`, and
# `cargo install wasm-bindgen-cli --version <the wasm-bindgen version in
# Cargo.lock>` (ubrn rewrites the module's wasm-bindgen imports with it).
# Output: web/packages/excalidraw-crossbuild-web/dist/ (index.js, *.d.ts,
# excalidraw_crossbuild_ffi.wasm); the Lit components in web/packages/excalidraw-crossbuild-lit/dist/.
set -euo pipefail
cd "$(dirname "$0")/../web"

want=$(grep -A1 '^name = "wasm-bindgen"$' ../Cargo.lock | sed -n 's/^version = "\(.*\)"/\1/p')
have=$(wasm-bindgen --version 2>/dev/null | awk '{print $2}' || true)
if [[ $have != "$want" ]]; then
  echo "wasm-bindgen $want is needed (found: ${have:-none}):" >&2
  echo "  cargo install wasm-bindgen-cli --version $want --locked" >&2
  exit 1
fi

pnpm install --frozen-lockfile
pnpm --filter excalidraw-crossbuild-web build
pnpm --filter excalidraw-crossbuild-lit --if-present build
