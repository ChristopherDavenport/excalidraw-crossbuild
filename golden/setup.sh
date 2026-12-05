#!/usr/bin/env bash
# Ensure golden/upstream is a checkout of the pinned excalidraw commit and has
# its dependencies installed. Safe to run repeatedly.
set -euo pipefail

GOLDEN_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
UPSTREAM_DIR="$GOLDEN_DIR/upstream"
COMMIT="$(tr -d '[:space:]' < "$GOLDEN_DIR/UPSTREAM_COMMIT")"
REPO_URL="${EXCALIDRAW_REPO_URL:-https://github.com/excalidraw/excalidraw}"

if [ ! -d "$UPSTREAM_DIR/.git" ]; then
  echo "cloning $REPO_URL at $COMMIT into $UPSTREAM_DIR"
  mkdir -p "$UPSTREAM_DIR"
  git -C "$UPSTREAM_DIR" init -q
  git -C "$UPSTREAM_DIR" remote add origin "$REPO_URL"
fi

if [ "$(git -C "$UPSTREAM_DIR" rev-parse HEAD 2>/dev/null || true)" != "$COMMIT" ]; then
  echo "fetching $COMMIT"
  git -C "$UPSTREAM_DIR" fetch -q --depth 1 origin "$COMMIT"
  git -C "$UPSTREAM_DIR" checkout -q --detach "$COMMIT"
fi

# Upstream pins pnpm 11 via `packageManager`. Prefer an installed pnpm that
# honours it (pnpm >= 9.7 switches itself); otherwise fall back to npx.
cd "$UPSTREAM_DIR"
if command -v pnpm >/dev/null 2>&1 && [ "$(pnpm -v | cut -d. -f1)" -ge 11 ]; then
  PNPM=(pnpm)
else
  PNPM=(npx -y "pnpm@11")
fi
echo "using pnpm $("${PNPM[@]}" -v)"

STAMP="node_modules/.golden-install-stamp"
if [ ! -f "$STAMP" ] || [ "$(cat "$STAMP")" != "$COMMIT" ]; then
  "${PNPM[@]}" install --frozen-lockfile
  echo "$COMMIT" > "$STAMP"
else
  echo "dependencies already installed for $COMMIT"
fi
