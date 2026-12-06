#!/usr/bin/env bash
# Check 1: open every corpus file with upstream's loader and export it with
# upstream's SVG export (see upstream.test.ts). Needs golden/setup.sh.
set -euo pipefail
ACC="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(dirname "$ACC")"
UPSTREAM="$ROOT/golden/upstream"
CORPUS="$(realpath -m "${1:-$ACC/out/corpus}")"
OUT="$(realpath -m "${2:-$ACC/out}")"
DEST="$UPSTREAM/packages/excalidraw/tests/acceptance-harness"
mkdir -p "$DEST"
cp "$ACC/upstream.test.ts" "$DEST/upstream.test.ts"
cd "$UPSTREAM"
ACCEPTANCE_CORPUS="$CORPUS" ACCEPTANCE_OUT="$OUT" ACCEPTANCE_UPSTREAM="$UPSTREAM" TZ=UTC \
  ./node_modules/.bin/vitest run --watch=false --reporter=dot \
  packages/excalidraw/tests/acceptance-harness/upstream.test.ts
