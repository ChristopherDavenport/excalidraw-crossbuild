#!/usr/bin/env bash
# Regenerate the freehand golden data from upstream's TypeScript.
# Usage: crates/excalidraw-crossbuild-core/tests/data/freehand/gen/run.sh
set -euo pipefail

GEN_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$GEN_DIR/../../../../../.." && pwd)"
UPSTREAM="$ROOT/golden/upstream"
OUT="$(mktemp -d)"
trap 'rm -rf "$OUT"' EXIT

"$UPSTREAM/node_modules/.bin/esbuild" "$GEN_DIR/gen.ts" \
  --bundle --platform=node --format=esm \
  --conditions=excalidraw-source --log-level=warning \
  --outfile="$OUT/gen.mjs"
node "$OUT/gen.mjs" "$GEN_DIR/.."
