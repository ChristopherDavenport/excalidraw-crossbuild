#!/usr/bin/env bash
# Puts the Xiaolai (CJK) font files the `cjk` feature compiles in under
# fonts/Xiaolai/ (gitignored; ~13 MB). Copies them from the golden/upstream
# checkout when there is one, else downloads them from GitHub at the commit
# pinned in golden/UPSTREAM_COMMIT.
set -euo pipefail
crate="$(cd "$(dirname "$0")/.." && pwd)"
root="$(cd "$crate/../.." && pwd)"
commit="$(cat "$root/golden/UPSTREAM_COMMIT")"
src="$root/golden/upstream/packages/excalidraw/fonts"
dest="$crate/fonts"
mkdir -p "$dest/Xiaolai"
grep '^cjk:' "$crate/fonts/faces.tsv" | cut -f2 | while read -r file; do
  [ -s "$dest/$file" ] && continue
  if [ -s "$src/$file" ]; then
    cp "$src/$file" "$dest/$file"
  else
    curl -fsSL -o "$dest/$file" \
      "https://raw.githubusercontent.com/excalidraw/excalidraw/$commit/packages/excalidraw/fonts/$file"
  fi
done
echo "Xiaolai: $(ls "$dest/Xiaolai" | wc -l) files in $dest/Xiaolai"
