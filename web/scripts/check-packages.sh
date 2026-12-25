#!/usr/bin/env bash
# Packs the two npm packages as they would be published and uses them the
# way a user would, outside the workspace (in build/npm-check/, gitignored):
#   1. plain Node.js: npm install the excalidraw-crossbuild-web tarball, run
#      package-check/node/check.mjs (open, edit, export, save, reopen);
#   2. a fresh Vite + TypeScript app: npm install both tarballs, type-check
#      against their .d.ts (skipLibCheck off), vite build, serve it, and in
#      Chromium, Firefox and WebKit load <excalidraw-editor> and draw a
#      rectangle (package-check/vite/check.mjs).
# Needs the packages built (scripts/build-web.sh) and the npm registry for
# their dependencies (@ubjs/*, lit, vite, typescript).
set -euo pipefail
web="$(cd "$(dirname "$0")/.." && pwd)"
repo="$(cd "$web/.." && pwd)"
out="$repo/build/npm-check"
rm -rf "$out"
mkdir -p "$out"

(cd "$web/packages/excalidraw-crossbuild-web" && pnpm pack --pack-destination "$out" >/dev/null)
(cd "$web/packages/excalidraw-crossbuild-lit" && pnpm pack --pack-destination "$out" >/dev/null)
core="$(ls "$out"/excalidraw-crossbuild-web-[0-9]*.tgz)"
lit="$(ls "$out"/excalidraw-crossbuild-lit-[0-9]*.tgz)"
for t in "$core" "$lit"; do
  echo "== $(basename "$t")"
  tar tzf "$t" | sed 's/^package\//  /'
done

echo "== plain Node.js"
mkdir -p "$out/node"
cp "$web/scripts/package-check/node/check.mjs" "$out/node/"
cd "$out/node"
printf '{ "name": "node-check", "private": true, "type": "module" }\n' > package.json
npm install --no-audit --no-fund --silent "$core"
node check.mjs

echo "== a fresh Vite app"
mkdir -p "$out/vite"
cp -r "$web/scripts/package-check/vite/." "$out/vite/"
cd "$out/vite"
cat > package.json <<'EOF'
{
  "name": "vite-check",
  "private": true,
  "type": "module",
  "scripts": { "build": "tsc --noEmit && vite build", "preview": "vite preview --port 4174 --strictPort" }
}
EOF
npm install --no-audit --no-fund --silent vite@^7 typescript@^5.9 lit@^3.3.3 "$core" "$lit"
npm run --silent build
npm run --silent preview >/dev/null 2>&1 &
server=$!
trap 'kill $server 2>/dev/null || true' EXIT
for _ in $(seq 1 50); do curl -sf http://localhost:4174/ >/dev/null && break; sleep 0.2; done
PLAYWRIGHT_TEST="$web/apps/demo/node_modules/@playwright/test/index.mjs" node check.mjs
echo "== packages ok"
