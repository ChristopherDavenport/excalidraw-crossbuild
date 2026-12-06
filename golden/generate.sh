#!/usr/bin/env bash
# Regenerate golden/expected/*.json by running the real upstream code.
# Usage: golden/generate.sh [case-name]   (no argument: all cases)
set -euo pipefail

GOLDEN_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
UPSTREAM_DIR="$GOLDEN_DIR/upstream"

"$GOLDEN_DIR/setup.sh"

HARNESS_DIR="$UPSTREAM_DIR/packages/excalidraw/tests/golden-harness"
mkdir -p "$HARNESS_DIR"
cp "$GOLDEN_DIR/generate.test.ts" "$HARNESS_DIR/generate.test.ts"
cp "$GOLDEN_DIR/generate-app.test.tsx" "$HARNESS_DIR/generate-app.test.tsx"

if [ "${1:-}" = "" ]; then
  # stale outputs of removed cases would otherwise linger
  rm -f "$GOLDEN_DIR"/expected/*.json
fi

cd "$UPSTREAM_DIR"
GOLDEN_DIR="$GOLDEN_DIR" GOLDEN_CASE="${1:-}" TZ=UTC \
  ./node_modules/.bin/vitest run --watch=false \
  packages/excalidraw/tests/golden-harness/generate.test.ts \
  packages/excalidraw/tests/golden-harness/generate-app.test.tsx
