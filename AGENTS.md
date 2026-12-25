# excalidraw-crossbuild

A Rust library for reading, normalizing, editing and writing Excalidraw scenes the way the official JS library does. It is exposed to Kotlin and Swift through UniFFI.

`README.md` has the status, what isn't supported yet, and how the results are verified. See `docs/format-spec.md` for the format and edit semantics, and `docs/prior-art.md` for why we built our own.

## Layout

- `crates/excalidraw-crossbuild-core`: the library. Module map in `src/lib.rs`.
  - Foundation: `model`, `json`, `env`, `mutate`, `scene`.
  - Ported upstream modules: `fractional_index`, `reconcile`, `text/`, `rough/`, `geometry/` (including `elbow_arrow`, `frame`, `freedraw`), `restore/`, `embed`, `render/` (display list, SVG export), and the editing operations `actions/` and `transform/`.
  - `obsidian`: the Obsidian plugin's `.excalidraw.md` format, implemented from the format only because the plugin is AGPL.
- `crates/excalidraw-crossbuild-fonts`: bundled Excalidraw fonts and `FontMeasurer`, verified against real browsers (`tests/browser/`).
- `crates/excalidraw-crossbuild-ffi`: UniFFI bindings (`ExcalidrawDocument`). `scripts/gen-bindings.sh` generates Kotlin and Swift; `scripts/build-{android,ios}.sh` package them.
- `golden/`: harness that runs the official JS packages to produce expected outputs. Rust tests compare against them.
- `android/`: Kotlin tests (JVM and emulator), a Canvas renderer and a sample app. `acceptance/`: our files through upstream and the real excalidraw-app, and back.
- `docs/`: specification and research.

## Porting rules

- **Upstream is the spec.** Port from excalidraw/excalidraw at the commit pinned in `golden/UPSTREAM_COMMIT`. A local checkout may exist at `golden/upstream/` (gitignored). Keep upstream's structure and names in snake_case so code can be compared side by side, and name the upstream file and function in each item's doc comment.
- **Match behavior, not just shape.** That includes float arithmetic order where results are persisted, rounding, and which fields get version-bumped. When we knowingly deviate, write `// DEVIATION:` with the reason.
- **Every element change goes through `mutate::mutate_element` or `mutate::bump_version`.** Never set `version`, `version_nonce` or `updated` by hand.
- **Use `rough::jsmath` for trig, rounding and min/max** on any number that gets persisted. It reproduces V8 exactly; std libm does not.
- **Never read the clock or RNG directly.** Randomness and time come from `env::Env`; tests use `DeterministicEnv`, which matches upstream test mode: `reseed(seed)`, ids `id0, id1, …`, `updated = 1`.
- **Text widths come from a `TextMeasurer`.** Upstream's test mode measures a line as its UTF-16 length × 10px, and `text::TestMeasurer` reproduces that so golden tests can compare.
- **The model is lossless.** Unknown JSON properties stay in `Element::extra`; unknown enum values become `Unknown(String)`. `Element::from_json` never rejects a malformed or missing known field: it substitutes a fallback and keeps the original in `Element::shadow`, written back until the field is edited, because upstream's restore passes junk through. Legacy data is migrated in `restore`.
- **Tests:** port upstream's unit tests for the code you port, and add golden cases under `golden/cases/`. Regenerate one case with `golden/generate.sh <case>`.
- **Unfinished work is marked:** `DEVIATION:` for known differences from upstream, and `DUP(...)` for code duplicated until it can be deduplicated.

## Project rules

- **Licences:** the project is MIT. Bundled fonts must be OFL or permissive, never GPL. The Obsidian plugin is AGPL: implement its file format, never copy its code. Test data needs a licence that allows it, and a record of its source.
- **UniFFI stays at the version ubrn supports** (uniffi-bindgen-react-native, which generates the TypeScript): check it before upgrading.
- **Bindings:**
  - An error field can't be named `message`: it clashes with Kotlin's `Throwable.message`. Ours use `reason`.
  - A foreign callback that can throw needs a `Result` whose error implements `From<uniffi::UnexpectedUniFFICallbackError>`. Without it a throw panics, and on WebAssembly that aborts the module.
  - Keep the API scenarios in step: `ApiScenarios.kt`, `ApiScenarios.swift` and `api-scenarios.ts`.
- **Golden files:** regenerate only the cases you changed. `golden/generate.sh` without a case rewrites every expected file.
- **`acceptance/corpus-gen` is its own Cargo workspace:** rebuild it after library changes.
- **Comparing display lists:** an elbow arrow without a shape has NaN centers, so `==` on equal lists is false. Compare their `{:?}` text.
- **Comparing rendered SVGs:** use whole-pixel sizes. Browsers rasterize fractional ones differently.

## Commands

- `cargo test --workspace`
- `cargo fmt --all`
- `cargo clippy --workspace --all-targets`, and for the code only WebAssembly has: `cargo clippy --target wasm32-unknown-unknown -p excalidraw-crossbuild-core -p excalidraw-crossbuild-ffi --lib`
- Web: `scripts/build-web.sh`, then `pnpm test` in `web/packages/excalidraw-crossbuild-web` (Node.js) and `web/apps/demo` (three browsers).
- Kotlin on the JVM: `./gradlew :jvm-tests:test` in `android/`. Swift: `ios/test.sh`.
- CI (`.github/workflows/`) runs all of these. It doesn't run the Android emulator tests or the acceptance tests: run those by hand after changes to rendering or the file format.
- Golden harness: see `golden/README.md`. Acceptance: `acceptance/README.md`. Android: `android/README.md`.
- New ported sources need an entry in `THIRD_PARTY_NOTICES.md`.
