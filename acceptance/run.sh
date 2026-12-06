#!/usr/bin/env bash
# Acceptance tests: files our library writes must open unchanged in the real
# Excalidraw, and files the real Excalidraw writes must work in our library.
# See acceptance/README.md. Everything goes to acceptance/out/ (recreated).
#
#   acceptance/run.sh            # everything
#   SKIP_APP=1 acceptance/run.sh # only the corpus and the upstream vitest checks
set -uo pipefail

ACC="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(dirname "$ACC")"
UPSTREAM="$ROOT/golden/upstream"
OUT="$ACC/out"
PORT="${ACCEPTANCE_PORT:-3101}"
APP_URL="http://127.0.0.1:$PORT/"
GEN="$ACC/corpus-gen/target/release/acceptance-corpus-gen"
status=0

step() { printf '\n=== %s\n' "$*"; }

step "upstream checkout and dependencies (golden/setup.sh)"
"$ROOT/golden/setup.sh" || exit 1

step "build the corpus generator"
cp "$ROOT/Cargo.lock" "$ACC/corpus-gen/Cargo.lock"
(cd "$ACC/corpus-gen" && cargo build --release --quiet) || exit 1

rm -rf "$OUT"
mkdir -p "$OUT"

step "1a. corpus (bundled-font text measurement, as an app ships)"
"$GEN" corpus "$OUT/corpus" || exit 1
step "1b. corpus measured like upstream's test mode (10px per UTF-16 unit)"
ACCEPTANCE_MEASURER=mono "$GEN" corpus "$OUT/corpus-mono" || exit 1

step "1c. upstream loadFromBlob/restore/exportScene on the test-mode corpus (vitest)"
"$ACC/run-upstream.sh" "$OUT/corpus-mono" "$OUT/upstream-mono" || status=1
python3 "$ACC/summarize.py" "$OUT/upstream-mono/upstream-results.json"

step "1d. the same on the bundled-font corpus (export differs where jsdom measures text)"
"$ACC/run-upstream.sh" "$OUT/corpus" "$OUT/upstream" >/dev/null 2>&1
python3 "$ACC/summarize.py" "$OUT/upstream/upstream-results.json"

if [ "${SKIP_APP:-}" = "1" ]; then
  exit $status
fi

step "2. serve the pinned excalidraw-app on $APP_URL (vite dev server)"
(
  cd "$UPSTREAM/excalidraw-app" &&
    VITE_APP_PORT="$PORT" VITE_APP_ENABLE_ESLINT=false VITE_APP_DISABLE_SENTRY=true \
      VITE_APP_ENABLE_TRACKING=false VITE_APP_DISABLE_PREVENT_UNLOAD=true \
      exec ../node_modules/.bin/vite --strictPort --host 127.0.0.1
) >"$OUT/vite.log" 2>&1 &
VITE_PID=$!
trap 'kill $VITE_PID 2>/dev/null' EXIT
for _ in $(seq 1 60); do
  curl -sf -o /dev/null "$APP_URL" && break
  sleep 1
done
curl -sf -o /dev/null "$APP_URL" || { echo "app did not start, see $OUT/vite.log"; exit 1; }

step "2a. open every corpus file in the app"
node "$ACC/app.mjs" corpus "$APP_URL" "$OUT/corpus" "$OUT/app" || status=1
python3 "$ACC/summarize-app.py" "$OUT/app/app-results.json"

step "2b. editing sessions in the app (mouse and keyboard), saved with Ctrl+S"
node "$ACC/app.mjs" draw "$APP_URL" "$OUT/app" || status=1

step "2c. open, edit and save the app's files with our library"
mkdir -p "$OUT/app/edited"
for f in "$OUT"/app/app-made/*.excalidraw; do
  name="$(basename "$f" .excalidraw).edited"
  "$GEN" app-edit "$f" "$OUT/app/edited" "$name" >/dev/null || status=1
  python3 - "$OUT/app/edited/$name.report.json" <<'EOF'
import json, sys
r = json.load(open(sys.argv[1]))
print(f"{r['name']}: opened with {len(r['openDiffs'])} field changes, API problems {r['apiErrors']}")
for d in r["openDiffs"][:20]:
    print("   ", d)
for k, v in r["selfCheck"].items():
    if v:
        print(f"    self-check {k}: {len(v)} diffs, e.g. {v[:3]}")
EOF
done

step "2d. re-open the edited files in the app"
node "$ACC/app.mjs" reopen "$APP_URL" "$OUT/app" "$OUT"/app/edited/*.excalidraw \
  "$OUT"/app/edited/*.excalidraw.svg "$OUT"/app/edited/*.excalidraw.png \
  "$OUT"/app/edited/*.excalidraw.md || status=1
python3 "$ACC/summarize-app.py" "$OUT/app/app-reopen-results.json"

step "done: screenshots in $OUT/app/screens"
exit $status
