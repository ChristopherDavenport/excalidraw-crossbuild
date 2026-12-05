# Prior art: Excalidraw outside the browser

Surveyed 2026-12-05 (GitHub, crates.io, pub.dev, npm, PyPI). Star counts and dates are as of that day.

**Verdict:** no mature mobile library exists that we could adopt as a dependency. Apart from ExcalidrawZ, every native port has 0–11 stars, was started in 2026 and has one maintainer. Treat them as references to borrow from (licenses permitting), not as dependencies. Nothing outside the Obsidian plugin handles `.excalidraw.md`.

## Native ports with a full model and an editor

| Project | Stack | License | Notes |
|---|---|---|---|
| [CyberdyneCorp/excalidraw-native](https://github.com/CyberdyneCorp/excalidraw-native) | Swift/SwiftUI + Kotlin/Compose + Svelte | MIT | 0★, last push 2026-07-13. Models all 12 persisted element types and claims bindings, groups, elbow arrows, restore, round-trip, and PNG/SVG export with the scene embedded. RoughKit is a Swift port of roughjs that claims byte-identical output. The Swift side is substantial (228 files); the Kotlin side has only 30. Best Swift reference; stalled. |
| [Azmi010/mi_draw](https://github.com/Azmi010/mi_draw) | Dart/Flutter | MIT | v0.1 is a viewer only: reads and writes v2, restores v1, renders deterministically. Editing is planned for v0.2. |
| [sjhorn/markdraw](https://github.com/sjhorn/markdraw) | Flutter | MIT | Full editor, but uses its own model; its Excalidraw codec is lossy. Not a base. |

## Headless format and render libraries

| Project | Stack | License | Notes |
|---|---|---|---|
| [sagikazarmark/excalidraw-rs](https://github.com/sagikazarmark/excalidraw-rs) (`excalidraw-document`) | Rust | Apache-2.0 | Lossless document model pinned to Excalidraw 0.18.1: unknown fields, nulls and exact numbers round-trip. Deliberately does **not** bump versions, measure text or repair anything. Strongest base for a lossless model. |
| [sagikazarmark/excalidraw-render](https://github.com/sagikazarmark/excalidraw-render) | Rust | Apache-2.0 | Exports SVG, PNG and PDF with bundled fonts and can embed the scene. Builds for WASM; no mobile bindings. |
| [orhanbalci/rough-rs](https://github.com/orhanbalci/rough-rs) (`roughr`) | Rust | MIT | Rust port of roughjs, 58★, active. Byte-for-byte equivalence with roughjs 4.6.4 is **unverified**. |
| [steveruizok/perfect-freehand-dart](https://github.com/steveruizok/perfect-freehand-dart) | Dart | MIT | Official port of perfect-freehand. A Rust port exists in `sibaiper/perfect_freehand`. |

Others: rickardp/excalidraw-image (embeds V8, about 48 MB, too heavy for mobile), godraw (Go, render only), and the Python generators (write only).

## Hosting the official JS in a WebView

- [chocoford/ExcalidrawZ](https://github.com/chocoford/ExcalidrawZ): MIT, about 2k★, very active. iOS and macOS app built as a native shell around the official web canvas.
- [Obsidian Excalidraw plugin](https://github.com/zsviczian/obsidian-excalidraw-plugin): runs a fork of the JS library in Obsidian mobile's WebView and is the only real `.excalidraw.md` implementation. **AGPL-3.0**, so its code must not be copied into a differently licensed library.
- There is no official native app or SDK; excalidraw.com is a PWA.

## What we have to write on any route

- An Obsidian `.excalidraw.md` codec: markdown frontmatter, the "Text Elements" section, and the compressed-json drawing block.
- Scene embedding and extraction for PNG `tEXt` chunks and SVG `<metadata>`.
- `restore()`-equivalent normalization, verified against the official library.
- Text measurement against the bundled fonts. `restore()` re-measures text through a canvas `measureText`, so a port needs real font metrics.
