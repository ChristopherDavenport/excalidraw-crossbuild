# Acceptance tests

The golden harness (`golden/`) proves that each operation matches upstream
step by step. These tests check the whole loop end to end:

1. Files our library writes are accepted by the real Excalidraw unchanged.
2. Files the real Excalidraw writes can be opened, edited and saved by our
   library, and the result opens again in the app.

Both directions use the upstream commit pinned in `golden/UPSTREAM_COMMIT`.

```sh
acceptance/run.sh              # everything (~10 min); exit status 1 on any failure
SKIP_APP=1 acceptance/run.sh   # corpus and vitest checks only (~1 min)
```

The script needs what `golden/setup.sh` installs (the upstream checkout with
its pnpm dependencies), a Rust toolchain, Python 3 for the summaries, and a
Chromium build under `~/.cache/ms-playwright` (the newest one there is used,
or set `CHROMIUM_PATH`). The Playwright driver is upstream's own pinned
`playwright` package from `golden/upstream/node_modules`. Everything is written
to `acceptance/out/`, which is deleted at the start of each run and is gitignored.

## What runs

| Step | What | Output |
|---|---|---|
| corpus | `corpus-gen` (a separate Cargo workspace, not part of the library) drives the public `ExcalidrawDocument` API the way an app would and saves 13 scenes as `.excalidraw`, `.excalidraw.svg` (`export_svg({"embedScene":true})`), `.excalidraw.png` and `.excalidraw.md` (`to_obsidian_markdown`), plus a dark-theme `.dark.svg` | `out/corpus/`, `out/corpus/manifest.json` |
| corpus, test-mode text | the same scenes with text measured as in upstream's test mode (10px per UTF-16 code unit), so that jsdom's exports can be compared byte for byte | `out/corpus-mono/` |
| 1. upstream (vitest) | `upstream.test.ts`, copied into `golden/upstream/packages/excalidraw/tests/acceptance-harness/` and run with upstream's vitest config: (a) `loadFromBlob` succeeds and logs nothing; (b) restore is a no-op: every element field, exported appState key and file is compared; (c) upstream's `exportScene({type:"svg"})` equals our `export_svg` output byte for byte, with the embedded scene compared as JSON | `out/upstream-mono/upstream-results.json`, `out/upstream/…` |
| 2a. app, corpus | `app.mjs corpus` serves `excalidraw-app` with vite (dev mode, collaboration not started, external requests blocked) and opens every corpus file with Ctrl+O. It checks for console errors, takes a screenshot, reads the scene back through `window.h` (the app's dev hook) and diffs it against the file. It also re-measures and re-wraps every text with the app's own `measureText`/`wrapText` in the browser, and runs the app's `exportScene` in the browser and compares it with ours | `out/app/app-results.json`, `out/app/screens/` |
| 2b. app, drawing | `app.mjs draw` runs three editing sessions with mouse and keyboard (shapes with typed labels, bound arrows, free text, a frame with a shape dragged into it, a line, freedraw) and saves them with Ctrl+S | `out/app/app-made/` |
| 2c. library | `corpus-gen app-edit` opens each app-made file, reports what changed on opening, edits it (types into a label, drags a bound shape, restyles, adds a labelled shape with a bound arrow, resizes a frame, rotates a shape) and saves all four formats | `out/app/edited/*.report.json` |
| 2d. app, reopen | `app.mjs reopen` opens the edited files in the app, as in 2a | `out/app/app-reopen-results.json`, `out/app/screens/*.edited.*` |

`summarize.py` and `summarize-app.py` print the results grouped by element
type and field. Use `--detail <regex>` to list every occurrence of a group.

Individual steps:

```sh
acceptance/run-upstream.sh acceptance/out/corpus-mono acceptance/out/upstream-mono
node acceptance/app.mjs corpus http://127.0.0.1:3101/ acceptance/out/corpus acceptance/out/app
node acceptance/app.mjs reopen http://127.0.0.1:3101/ <out-dir> file.excalidraw ...
acceptance/corpus-gen/target/release/acceptance-corpus-gen measure "20px Excalifont" "text"
```

## Corpus

| Scene | Covers |
|---|---|
| `all-types` | every element type (rectangle, diamond, ellipse, text, line, polygon, arrow, freedraw with and without pressure, pasted image with its file, frame, magic frame, embeddable, iframe, sticky note with text), link, locked, dashed and dotted lines, opacity |
| `labels` | labels in rectangles, ellipses, diamonds and on arrows; typing that wraps and grows the container; label alignment, size and font family; all eight font families |
| `arrows` | straight, curved and elbow arrows bound at both ends; moving the targets; inside binding; unbinding; arrowheads; an arrow dragged on its own; changing an arrow to elbow |
| `frames` | dragging shapes and a group into frames, between frames and partly out; moving a frame; resizing a frame over and away from shapes; a magic frame with a child |
| `groups-zorder` | groups, nested groups, ungroup, duplicate, all four z-order actions, rotating a group |
| `transforms` | every resize handle, aspect ratio, from center, flips, free and snapped rotation, labelled containers, text corner and side resize (fractional font sizes), lines, arrows, images, multi-selection, freedraw |
| `styles` | every style action on mixed selections |
| `text-edits` | typing in several commits, growing and shrinking containers, clearing a label, deleting free text by emptying it |
| `clipboard` | copy and paste of labelled shapes with a bound arrow, copy of a container alone, duplicating a frame with a child, deletes that unbind arrows, pasting between two documents |
| `reconcile` | two copies of one file edited independently (move, text edit, restyle, delete, add, conflicting moves) and merged with `reconcile` |
| `flowchart` | a realistic diagram: labelled steps, bound arrows with labels, a decision, an elbow arrow, a frame resized around part of it, a grouped legend |
| `unicode-text` | accents, Greek and Cyrillic, Hebrew and Arabic, emoji, CJK |
| `obsidian-roundtrip` | `flowchart.excalidraw.md` opened, edited and saved again |

## Known differences

Upstream's restore changes these fields on load, and these changes are expected.
The tests list them as `known` and don't fail on them:

- **`boundElements: null` becomes `[]`.** New elements have `null`, as
  upstream's `newElement` gives them, and the app's own saved files have
  `null` too. `restoreElementWithProperties` writes `boundElements ?? []`.
- **`rawText` is dropped from `.excalidraw.md` text elements.** The Obsidian
  plugin's scene JSON carries it, and upstream's restore deletes it.
- **Tombstones in `.excalidraw.md`.** The markdown writer keeps deleted
  elements, and upstream's restore repairs the `boundElements` of a deleted
  container, removing its deleted label. These elements are not visible.
- **Legacy arrowhead names.** `all-types` creates an arrow with the old name
  `"dot"` on purpose. `create_element` passes it through, as upstream's
  `newArrowElement` does, and restore migrates it to `"circle"`.

These are harness effects, not library problems:

- In jsdom (vitest), text is measured at 10px per UTF-16 code unit. That's
  why the jsdom exports are compared against `out/corpus-mono`. With the
  bundled-font corpus, only frame-name labels differ in the exports, because
  their width is measured at export time. The browser export in step 2a
  checks the bundled-font corpus with real fonts.
- jsdom's SVG has `data-id` attributes (`isTestEnv()`). They are removed
  before the comparison.
- Our `export_svg` dates sticky notes in UTC. The browser export in step 2a
  runs with `timezoneId: "UTC"` so the two can be compared.

## Open findings (why `run.sh` currently exits 1)

These are library issues, reported to the library owners and not hidden by the tests:

- **Text widths at some fractional font sizes.** These sizes come from
  corner-resizing text or a labelled container. Integer and .5 sizes match
  Chromium exactly. Others don't: `14.285714285714286px Helvetica` gives
  "IFrame element" 100.0036 (ours) against 99.8943 (Chromium), and
  `26.407766990291265px Excalifont` gives "with its" 100.2647 against 100.2049.
  This shows up as the `all-types` browser-export difference (the embeddable
  and iframe placeholder labels) and as `width` mismatches in the
  `transforms` text check. Check it with `corpus-gen measure`.
- **`copy` doesn't include labels.** `ExcalidrawDocument::copy([container])`
  leaves out the container's label, which upstream's `actionCopy` includes
  (`includeBoundTextElement`). See `apiErrors` of `clipboard` in
  `out/corpus/manifest.json`.

Expected and not counted as failures: in `unicode-text`, text in scripts the
bundled fonts don't cover (Hebrew, Arabic, emoji, CJK without the `cjk`
feature) is measured with an estimate. In `transforms`, a corner resize
stores the scaled width instead of re-measuring, as upstream's
`resizeSingleTextElement` does.
