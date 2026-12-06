# Handoff

The state of the project and what comes next, for picking the work up in a new session. Read `CLAUDE.md` (porting rules) and `README.md` (status, API, verification) first. This file holds what those don't: decisions taken, the roadmap, known gaps, and practical lessons.

Last updated: 2026-12-05, at commit `02610b9`.

## Where things stand

The library reads, normalizes, edits, renders and writes Excalidraw scenes exactly as upstream does, and is usable from Kotlin. Everything is committed on `main`.

| Commit | Content |
|---|---|
| `cc76602` | Milestone 1: model, restore, mutate, fractional indices, reconcile, text, rough, geometry and binding, actions, transforms, UniFFI |
| `d5871ff` | Sticky-note layout `bindings` option |
| `8f30aee` | Elbow arrows, frame geometry, freedraw hit tests, rendering and SVG export, `excalidraw-fonts`, Obsidian `.md`, copy fix, `android/`, `acceptance/`, `THIRD_PARTY_NOTICES.md` |
| `34d2b04` | MIT `LICENSE` |
| `02610b9` | Undo/redo (`history/`), sync increments |

Checks at that commit:
- **Tests:** `cargo test --workspace` passes 517 tests and clippy is clean.
- **Golden:** 124 cases and 699 steps, all exact.
- **Kotlin on the JVM:** 26/26 pass.
- **Acceptance (`acceptance/run.sh`):** exit 0.

## Decisions the user made

- **Architecture:** a Rust core with UniFFI, rather than separate native Kotlin and Swift ports. The first milestone was the model and edit core.
- **Commits:** go directly on `main`, one commit per verified batch of work. Only commit when the user has asked or the batch was agreed. Run the full checks first.
- **Fonts must be OFL**, with no GPL. Liberation Sans 2.1.5 (OFL) replaces upstream's 1.05 (GPL), and the small width difference is documented as a `DEVIATION:`. Comic Shanns (MIT) is allowed.
- **Licence:** the project is MIT, © Christopher Davenport. Ported code is credited in `THIRD_PARTY_NOTICES.md`; keep it up to date whenever code is ported from a new source (MIT and BSD require the notices).
- **Obsidian:** the plugin is AGPL, so its code is never copied, only its file format implemented. The committed test drawings are CC0 or MIT, with their provenance in `crates/excalidraw-core/tests/data/obsidian/SOURCES.md`.
- **The current milestone is the editor engine:** what an app needs to match the web editor, with the UI itself staying native. Order agreed:
  1. ~~Undo/redo~~ (done).
  2. **Hit testing and a selection model** (next).
  3. Drawing sessions: begin/update/end for new shapes, freedraw strokes and line points, mirroring `begin/update/end_transform`.
  4. Point editing for lines and arrows, with binding while an arrow end is dragged (upstream `LinearElementEditor`, binding strategies).
  5. Files and appState access (`fileData(id)`, background, grid, name), then PNG export with the scene embedded (`embed::embed_scene_in_png` exists but is not exposed).
  6. Libraries (`.excalidrawlib`) and the skeleton API (`convertToExcalidrawElements`).
  7. Display-list caching per element version. The display list takes about 85 ms on 2,000 elements, which caps dragging at about 10 fps.

## Next item: hit testing and selection

- **Already ported, not exposed:**
  - `geometry/frame.rs` has `hit_element`, `get_elements_at_position` and `HitTestContext` (App's hit tests).
  - `actions/selection.rs` has `select_groups_for_selected_elements` and `get_selected_elements`.
- **Selection in undo:** history currently leaves the selection keys of `ObservedAppState` empty (`DEVIATION:` in `crates/excalidraw-ffi/src/lib.rs`). With a selection model, feed `selectedElementIds`, `selectedGroupIds` and `editingGroupId` into the store and apply them back on undo.
  - That needs upstream's iteration past invisible selection entries: golden case 17 of the undo design, and `history.test.tsx` lines 556 and 2866-3201.
- **Selection state:** the document needs to hold it, and every operation that takes `ids` should accept "the selection".
  - Upstream changes the selection inside actions, for example duplicate selects the copies; mirror what each action returns in `appState`.
- **Hit testing for the app:** expose element bounds (`getElementAbsoluteCoords`, common bounds) so the app can draw selection boxes and handles.
  - Optionally include a hit-test target for transform handles (`getTransformHandles`), so the app knows which handle a touch grabbed.
- **Verification:** add golden ops recording selection results (App's `getElementAtPosition`, selection after actions). Port the selection parts of `packages/excalidraw/tests/selection.test.tsx` and `move.test.tsx` that assert on data.

## Known gaps and open questions

The README's "Not yet supported" section is the user-facing list. Beyond it:

- **API gaps found by the Android and acceptance tests:**
  - image data is only reachable through `toJson()`;
  - no `.excalidraw.png` writer;
  - images can only be added through `paste`;
  - `createElement("frame")` doesn't adopt the elements under it, which upstream's new-frame flow does through `add_elements_in_new_frame` in `actions/frame.rs`;
  - frame names aren't in the display list;
  - `toObsidianMarkdown` has no Kotlin default argument;
  - creating a text element and then typing it is two undo steps (the web app gives one); `update_element` has a capture parameter, `create_element` doesn't yet.
- **History performance:** every commit copies the whole scene into a new snapshot. Upstream shares unchanged objects. Measure on 2,000+ elements before shipping.
- **iOS is untested.** `scripts/build-ios.sh` and a Swift test target need a Mac, or a macOS CI runner once the repo has a remote (it has none yet).
- **Fonts:**
  - Safari was not measured, only Playwright's WebKit on Linux.
  - Check the OFL reserved font names (Lilita One, Cascadia Code, Source) before release: converting or subsetting a font may count as a modification, and then those names can't be used.
  - CJK is the optional `cjk` feature (13 MB).
- **Upstream bug we copy on purpose:** the SVG export rotates a clipped frame with radians in `rotate()` (`export.ts` 1139-1141; ours is `render/export.rs`). The display list is correct.

## How to verify

```sh
cargo fmt --all --check && cargo clippy --workspace --all-targets && cargo test --workspace
cargo test -p excalidraw-core --test golden -- --nocapture     # prints "golden: N cases, M steps ok, ..."
golden/generate.sh <case>        # regenerate one case only; never a full run unless every case changed
SKIP_APP=1 acceptance/run.sh     # 1 min: our corpus through upstream's loader and export
acceptance/run.sh                # ~10 min: also the real excalidraw-app with Playwright
(cd android && ./gradlew :jvm-tests:test)   # Kotlin through the generated bindings; see android/README.md
```

## This machine

- **Paths:**
  - JDK: `/home/chris/android-studio/jbr`.
  - Android SDK: `/home/chris/Android/Sdk`, with NDK `30.0.16248370`.
  - AVD: `Pixel_10_API37` (x86_64, KVM). Run it headless; see `android/README.md`.
- **Browsers:** Playwright's are in `~/.cache/ms-playwright`, and `playwright-core` is in `crates/excalidraw-fonts/tests/browser/node_modules`.
- **Upstream checkout:** `golden/upstream/` is gitignored and set up by `golden/setup.sh`.

## Lessons learned

- **Agents and shared files:** parallel agents work well when each owns separate files.
  - Shared files (`golden/generate.test.ts`, `tests/golden.rs`, `src/lib.rs`, `crates/excalidraw-ffi/src/lib.rs`) need "re-read before editing, keep additions in one block".
  - `cargo fmt --all` reformats everyone's files.
- **Agent reports:** verify claims before building on them. Run the checks yourself and look at screenshots. One report said a binary was fixed when the binary was a stale build.
  - `acceptance/corpus-gen` is its own Cargo workspace: rebuild it (`cargo build --release` inside it) after library changes.
- **Golden runs:** a full `golden/generate.sh` rewrites every expected file. Regenerate only the cases you changed.
  - The TypeScript diagnostics the IDE reports in `generate.test.ts` and `upstream.test.ts` are noise: those files are type-checked inside the upstream tree.
- **UniFFI:**
  - Error fields can't be named `message`, because it clashes with Kotlin's `Throwable.message`. Ours use `reason`.
  - Foreign callbacks that throw panic in Rust, so the document's mutex recovers from poisoning.
- **Gradle:** the bindings-generation task must declare its inputs, or the JVM tests run against stale bindings.
