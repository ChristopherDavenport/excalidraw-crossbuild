# excalidraw-mobile

A Rust library that reads, edits and writes [Excalidraw](https://excalidraw.com) drawings the same way the official JS library does, exposed to Kotlin (Android) and Swift (iOS) through [UniFFI](https://mozilla.github.io/uniffi-rs/).

"The same way" is checked, not assumed: every operation is verified against the real upstream code (see [Verification](#verification)).

## Status

Milestone 1 is done: the model and the editing core. Rendering is not part of it.

| Area | Ported from upstream | Verified by |
|---|---|---|
| File format, lossless model | `types.ts`, `data/json.ts` | golden round trips |
| Normalization when loading a file | `data/restore.ts` | 39/39 golden restore steps, 53 ported tests |
| `.excalidraw.png` / `.svg` embedded scenes | `data/encode.ts`, `data/image.ts` | upstream fixtures |
| Edit primitive (version, nonce) | `mutateElement`, `bumpVersion` | golden |
| Z-order keys, merging copies | `fractionalIndex.ts`, `data/reconcile.ts` | ported tests, fuzzing against upstream |
| Text measuring, wrapping, labels | `textMeasurements.ts`, `textWrapping.ts`, `textElement.ts` | 109 ported tests, golden |
| Rough generator (needed for line and arrow bounds) | `packages/sloppy` (roughjs 4.6.4) | bit-identical on 1,047 of 1,049 golden calls (2 known misses, in an edge case Excalidraw never hits) |
| Geometry, arrow binding, dragging | `bounds.ts`, `binding.ts`, `linearElementEditor.ts`, `dragElements.ts` | golden |
| Create, insert, paste, delete, duplicate, z-order, group | `newElement.ts`, actions, `zindex.ts`, `duplicate.ts` | golden, ported tests |
| Resize, rotate, style properties, text editing, bind text and arrows | `resizeElements.ts`, `actionProperties.tsx`, `textWysiwyg.tsx`, `actionBoundText.tsx` | golden, ported tests |

### Not yet supported

- **Elbow arrows:** routing (`elbowArrow.ts`) is not ported. Elbow arrows load, save and keep their data, but operations that would re-route them leave them as they are. Look for `TODO(elbow)` in the code.
- **Rendering:** the shape generator is ported, but there is no canvas or SVG renderer yet.
- **Obsidian `.excalidraw.md`** files.
- **Smaller gaps:**
  - hit-testing freedraw;
  - working out frame membership from geometry (when pasting into a frame, or ungrouping inside one);
  - the binding strategies used while dragging an arrow end in the UI.
- **Packaging:** no Android or iOS cross-builds yet (cargo-ndk / xcframework). Bindings generate, but haven't been compiled in a Kotlin or Swift project.

## Using it from Kotlin or Swift

`ExcalidrawDocument` is the whole API. Elements cross the boundary as Excalidraw JSON, exactly what the web app would produce. The app supplies text measurement through `TextMeasurer`, using the platform's text APIs and the Excalidraw font files.

```kotlin
val doc = ExcalidrawDocument.open(bytes, measurer)      // .excalidraw, .excalidraw.png, .excalidraw.svg
val box = doc.createElement("rectangle", """{"x":0,"y":0,"width":200,"height":80}""")
val label = doc.createElement("text", """{"x":0,"y":0,"text":""}""")
doc.bindText(box, label)
doc.setText(label, "Hello")                             // wraps, grows the box like the web editor
doc.setProperty(listOf(box), "changeStrokeColor", """{"color":"#e03131"}""")
doc.moveElements(listOf(box), 10.0, 0.0)                // bound text and arrows follow
doc.beginTransform(listOf(box)); doc.updateTransform("se", 300.0, 120.0, TransformModifiers(false, false, false)); doc.endTransform()
val json = doc.toJson(includeDeleted = false)           // a .excalidraw file excalidraw.com opens
```

Other operations:
- `deleteElements`, `duplicateElements`, `reorder`, `group`, `ungroup`;
- `copy` / `paste` (in the web clipboard format);
- `bindArrow` / `unbindArrow`, `unbindText`;
- `reconcile` (merge another copy of the scene);
- `updateElement` (a raw `mutateElement`).

Generate the bindings with `scripts/gen-bindings.sh`; they are written to `bindings/kotlin` and `bindings/swift`.

## Verification

`golden/` runs the official Excalidraw code, pinned to the commit in `golden/UPSTREAM_COMMIT`, on 71 scripted cases and records every resulting element. `cargo test` replays the same cases in Rust and requires every field to match, including `version`, `versionNonce` and fractional `index`.

That works because randomness and time are injected (`env::DeterministicEnv` mirrors upstream's test mode exactly), and because trigonometry uses a port of V8's math (`rough::jsmath`). The standard library's `sin`/`cos` differ from V8's in the last bit on a few percent of inputs.

```sh
cargo test --workspace                                   # everything
cargo test -p excalidraw-core --test golden -- --nocapture   # golden report
golden/setup.sh && golden/generate.sh [case]             # regenerate expected outputs (needs node + pnpm)
```

## Layout

- `crates/excalidraw-core`: the library. Module overview in `src/lib.rs`.
- `crates/excalidraw-ffi`: UniFFI bindings.
- `golden/`: harness that runs upstream code, with its cases and expected outputs.
- `docs/`: [format and semantics spec](docs/format-spec.md) and [prior-art evaluation](docs/prior-art.md).
