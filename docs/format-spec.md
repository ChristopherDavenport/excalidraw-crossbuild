# Excalidraw format and edit semantics (porting reference)

Derived from excalidraw/excalidraw at commit `597a2c8` (2026-12-05). Paths are relative to that repo. This file summarizes the behavior a port must reproduce; when in doubt, the source is the spec.

## Watch these four things first

1. **Restore changes versions.** `restoreElements` calls `syncInvalidIndices`, which goes through `mutateElement`. Any element whose index gets reassigned has its `version` and `versionNonce` bumped.
2. **Unknown properties must survive.** Restore keeps every property it does not recognise. Pass unknown JSON fields through untouched.
3. **The bounds of lines and arrows depend on the rough generator.** The rotation centre and bounding box come from the min/max of the generated rough curve ops, not the raw points (`packages/element/src/bounds.ts`, `getMinMaxXYFromCurvePathOps`, roughly lines 1356–1387). Matching the web app therefore requires an exact port of the seeded rough generator.
4. **Several newer types and fields must be modelled:** `stickynote`, string font families (`"google:Roboto"`), `created`, `labelPosition`, `strokeOptions`, `polygon`, and binding `mode`.

## 1. Files

### `.excalidraw`

- Written by `serializeAsJSON` (`packages/excalidraw/data/json.ts`) as `JSON.stringify(data, null, 2)`.
- Shape: `{type:"excalidraw", version:2, source, elements, appState, files}`.
- MIME type: `application/vnd.excalidraw+json`.
- `.excalidrawlib`: `{type:"excalidrawlib", version:2, libraryItems}`.
- **appState:** only keys with `export:true` in `APP_STATE_STORAGE_CONF` (`packages/excalidraw/appState.ts`) are written: `gridSize`, `gridStep`, `gridModeEnabled`, `viewBackgroundColor`, `lockedMultiSelections`.
- **files:** `fileId → {mimeType, id, dataURL, created, lastRetrieved?, version?}`. Files referenced only by deleted elements are dropped (`filterOutDeletedFiles`).

### Embedded scene payload (`data/encode.ts`)

- Wrapper: `{"version":"1","encoding":"bstring","compressed":true,"encoded":<latin1 byte-string>}`.
- `encoded` is zlib-deflate of the UTF-8 scene JSON. If `compressed` is false, it is the plain UTF-8 bytes as a byte string.
- Legacy files may contain raw scene JSON with no `encoded` key.

### `.excalidraw.png` (`data/image.ts`)

A `tEXt` chunk with keyword `application/vnd.excalidraw+json`, inserted just before `IEND`. The text is the JSON-stringified wrapper.

### `.excalidraw.svg` (`scene/export.ts`, `encodeSvgBase64Payload`)

Inside `<metadata>`, these comments appear in order:

- `<!-- svg-source:excalidraw -->`
- `<!-- payload-type:application/vnd.excalidraw+json -->`
- `<!-- payload-version:2 -->`
- `<!-- payload-start -->`, then base64 of the wrapper JSON's latin1 bytes, then `<!-- payload-end -->`.

Payload version 1, or a missing version comment, means the base64 is over UTF-8.

### Clipboard (`packages/excalidraw/clipboard.ts`)

- Compact JSON: `{type:"excalidraw/clipboard", elements, files}`.
- Written under both `application/vnd.excalidraw.clipboard+json` and `text/plain`.
- A copied element whose frame is not also copied gets `frameId: null`.
- Paste also accepts types `excalidraw` and `excalidraw-api/clipboard`.

## 2. Element model (`packages/element/src/types.ts`)

### Base fields and defaults

| Field | Default / range | Notes |
|---|---|---|
| `id`, `type` | | |
| `x`, `y`, `width`, `height` | | |
| `angle` | | Radians |
| `strokeColor` | `#1e1e1e` | |
| `backgroundColor` | `"transparent"` | |
| `fillStyle` | `"solid"` | Also `hachure`, `cross-hatch`, `zigzag` |
| `strokeWidth` | 2 | Values 1/2/4; freedraw uses 0.5/1/2 |
| `strokeStyle` | | `solid`, `dashed`, `dotted` |
| `roughness` | 1 | 0, 1 or 2 |
| `opacity` | 100 | 0–100 |
| `seed` | random | Integer below 2^31 |
| `version` | 1 | At least 1 |
| `versionNonce` | 0 | |
| `index` | null | Fractional index string |
| `isDeleted` | | |
| `groupIds` | | Innermost group first |
| `frameId` | | |
| `boundElements` | null | `[{id, type:"arrow"\|"text"}]` |
| `updated` | | Milliseconds |
| `created` | | Milliseconds or null; never changed by mutate |
| `link`, `locked` | | |
| `customData` | | Optional |
| `roundness` | | `{type: 1 legacy \| 2 proportional \| 3 adaptive, value?}` or null |

For corner radius: adaptive defaults to 32px and proportional is 0.25 (`getCornerRadius`, `element/src/utils.ts`). New-element defaults come from `element/src/newElement.ts`.

### Types

- **Shapes:** `rectangle`, `diamond`, `ellipse`, `embeddable`, `iframe`.
- **stickynote:** adds `baseHeight`.
- **frame**, **magicframe:** add `name`.
- **image:** `fileId`, `status` (`pending` / `saved` / `error`), `scale` `[±1, ±1]`, `crop` (`{x, y, width, height, naturalWidth, naturalHeight}` or null).
- **text:**
  - `fontSize`.
  - `fontFamily`: a number or a string `"provider:Name"`. Built-in ids: Virgil 1, Helvetica 2, Cascadia 3, Excalifont 5 (default), Nunito 6, Lilita One 7, Comic Shanns 8, Liberation Sans 9, Assistant 10. Fallbacks: Xiaolai 100, generic 998/999, emoji 1000.
  - `text` (wrapped) and `originalText`.
  - `textAlign` (default left) and `verticalAlign` (default top; bound text is usually middle).
  - `containerId`, `autoResize` (default true).
  - `lineHeight`: unitless, per font (`common/src/font-metadata.ts`).
  - `labelPosition`: 0–1 along an arrow, or null.
  - `baseFontSize`: sticky notes only.
- **line** and **arrow:**
  - `points` are relative to `x,y`, and `points[0]` is always `[0,0]`. `width`/`height` are the extent of the points (`getSizeFromPoints`).
  - `startBinding`/`endBinding`: `{elementId, fixedPoint:[rx, ry], mode:"inside"|"orbit"|"skip"}`. `fixedPoint` is a ratio of the target's width and height.
  - `startArrowhead`/`endArrowhead`: `arrow`, `bar`, `circle`, `circle_outline`, `triangle(_outline)`, `diamond(_outline)`, `cardinality_*`.
  - line adds `polygon`. arrow adds `elbowed`; elbow arrows add `fixedSegments` (`[{start, end, index}]`), `startIsSpecial` and `endIsSpecial`.
- **freedraw:** `points`, `pressures`, `simulatePressure`, `strokeOptions{variability:"variable"|"constant", streamline}`.

## 3. Normalization: `restore` (`packages/excalidraw/data/restore.ts`)

### Every element (`restoreElementWithProperties`)

- Missing base fields get their defaults; `version` becomes `version || 1`.
- Negative width or height is flipped and x/y shifted (`getNormalizedDimensions`).
- `strokeSharpness:"round"` becomes `roundness`: legacy for rectangle, diamond and ellipse, proportional otherwise.
- `boundElementIds` becomes arrow entries in `boundElements`.
- `link` is sanitised.
- `strokeSharpness`, `boundElementIds` and `moveMidPointsWithElement` are deleted. All other unknown properties are kept.

### text

- Drop `rawText`.
- Split a legacy `font:"20px Virgil"` into `fontSize` and `fontFamily`. A non-numeric `fontSize` becomes 20.
- A missing `lineHeight` is detected as `height / lines / fontSize`, else the font's default.
- `originalText` defaults to `text`. `labelPosition` is clamped to 0–1.
- Unknown font families are kept as they are.
- Text dimensions are re-measured with canvas `measureText` (`refreshTextDimensions`, `textMeasurements.ts`). A port needs real font metrics.

### line (also legacy `"draw"`)

- Drop invalid points. Fewer than 2 points becomes `[[0,0],[w,h]]`.
- Re-base points so `p0` is `[0,0]`, shifting x/y.
- Set bindings to null. Keep `polygon` only for valid polygons.

### arrow

- A missing `endArrowhead` becomes `"arrow"`.
- Rename legacy arrowheads: `dot` becomes `circle`, `crowfoot_*` becomes `cardinality_*`.
- Bindings go through `repairBinding`. If `mode` is present, keep it and run `normalizeFixedPoint`:
  - Clamp to ±10.
  - Values within 1e-4 of 0.5 become 0.5001.
  - Invalid values become `[0.5001, 0.5001]`.
- Legacy v1 bindings (focus and gap) are migrated to `fixedPoint` plus a `mode`.

### Other types

- freedraw: `pressures` default to 0.5.
- image: `status` defaults to `pending`, `scale` to `[1,1]`.
- frame: `name` defaults to null.
- Linear elements larger than 75,000 px are marked deleted.

### Whole scene

1. Drop `selection` elements.
2. Give duplicate ids new random ids.
3. Run `syncInvalidIndices`.

**With `repairBindings`** (always on when loading a file, `data/blob.ts`):

- Drop a `frameId` that points at a missing frame.
- Dedupe container `boundElements` and remove deleted entries.
- Set a missing text `containerId`.
- Set bound text `angle` to the container's angle (0 for arrows).
- Drop arrow bindings to missing elements.
- Move bound text directly after its container.
- Repair sticky notes and fix invalid elbow arrows.

**With `deleteInvisibleElements`:** empty text and zero-size elements are marked `isDeleted` and version-bumped.

**`restoreAppState`:**

- Merges in order: supplied, then local, then default.
- Migrates a numeric `zoom`.
- Normalises grid size and step.
- Maps `isSidebarDocked` to `defaultSidebarDockedPreference`.

## 4. Mutation (`packages/element/src/mutateElement.ts`)

### `mutateElement`

- Applies only keys whose values changed. `points` are compared element-wise, ignoring index 0.
- If `points` change, `width` and `height` are recomputed.
- Elbow arrows are re-routed (`updateElbowArrowPoints`) and get `angle` 0.
- On any change: `version++`, `versionNonce = randomInteger()`, `updated = Date.now()`.

### Related helpers

- `newElementWith` is the immutable equivalent.
- `bumpVersion(el, v?)` sets `version = (v ?? version) + 1` with a new nonce and timestamp.

### Fractional indices (`element/src/fractionalIndex.ts`, `packages/fractional-indexing`)

- The vendored implementation is rocicorp's, with base-62 digits `0-9A-Za-z`.
- Array order is z-order, and indices must be strictly increasing compared as plain strings (code points).
- `syncInvalidIndices` fills each run of invalid indices with `generateNKeysBetween(prevValid, nextValid, n)`.
- `syncMovedIndices` does the same for an explicit set of moved elements and falls back to `syncInvalidIndices` on failure.

### Merging (`data/reconcile.ts`)

**`reconcileElements`:**

1. For each remote element, keep the local copy if:
   - it is being resized or created, or
   - local `version` is greater, or
   - versions are equal and local `versionNonce <= remote`.
   
   Otherwise take the remote copy.
2. Append local-only elements.
3. Sort by `index`, breaking ties by `id`.
4. Run `syncInvalidIndices`.

**`bumpElementVersions`:** on import, a conflicting element is bumped to `local.version + 1`.

## 5. Derived updates when editing

### Bound text (`element/src/textElement.ts`)

- `redrawTextBoundingBox` wraps `originalText` to `getBoundTextMaxWidth`. Height is `lines × fontSize × lineHeight`.
- If the text overflows, the container grows via `computeContainerDimensionForBoundText`, with padding `p = 5`:

  | Container | Container size for text size `d` | Max text width for container width `w` |
  |---|---|---|
  | rectangle | `d + 2p` | `w − 10` |
  | ellipse | `round((d + 2p) / √2 · 2)` | `round(w/2 · √2) − 10` |
  | diamond | `2(d + 2p)` | `round(w/2) − 10` |
  | arrow | `d + 80` | `max(0.7w, fontSize · 11)` |
  | stickynote | | Padding is 16 |

- Position comes from `getContainerCoords` and `computeBoundTextPosition`, then rotation about the content centre.
- Arrow labels are placed at `labelPosition` along the path (`LinearElementEditor.getBoundTextElementPosition`).

### Arrows when a shape moves (`element/src/binding.ts`)

- `updateBoundElements` runs for each bound arrow after a bindable element changes.
- Focus point: `fixedPoint` ratio × the target's box, rotated about the target's centre (`getGlobalFixedPointForBindableElement`).
- `inside` mode puts the endpoint exactly on the focus point.
- `orbit` mode intersects the segment from the focus point to the arrow's other end with the target's outline, offset by the gap `5 + strokeWidth/2` (`getBindingGap`). There are short-arrow fallbacks (minimum length 10).
- Points are then converted back to local coordinates and re-normalised.

### Groups and frames

- **Groups** (`element/src/groups.ts`): selecting an element selects its outermost group (the last `groupIds` entry) unless that group is being edited. `defragmentGroups` keeps group members contiguous.
- **Frames** (`element/src/frame.ts`): children reference the frame by `frameId` and are ordered below it (`getFrameChildrenInsertionIndex`). The frame clips them.

### Coordinates

- Non-linear elements rotate about `(x + w/2, y + h/2)`.
- Linear elements store points unrotated, relative to `x,y`. Their rotation centre is the centre of `getElementAbsoluteCoords`, which uses the rough curve bounds.
- Elbow arrows are never rotated.
- Freedraw bounds come from the points.

## 6. Rendering

### Rough engine

- `packages/sloppy` is a port of roughjs 4.6.4 with byte-identical output.
- PRNG: `seed = imul(48271, seed)`, value `(seed & 0x7fffffff) / 2^31` (`packages/math/src/random.ts`).

### Rough options (`generateRoughOptions`, `element/src/shape.ts`)

- `seed`.
- `roughness` via `adjustRoughness` (reduced for small shapes).
- `strokeWidth`, plus 0.5 if the stroke is not solid.
- `disableMultiStroke` when the stroke is not solid.
- Dash arrays: dashed `[8, 8+sw]`, dotted `[1.5, 6+sw]`.
- `fillWeight` `sw/2`, `hachureGap` `sw×4`.
- `preserveVertices` when roughness < 2.
- `fillStyle`, and `fill` when the background is not transparent.
- Ellipses use `curveFitting: 1`.

### Shapes

- **Rectangle:** a rounded path when it has roundness, otherwise a rectangle.
- **Diamond:** a path or a polygon.
- **Line/arrow:** `linearPath`; `polygon` when filled; `curve` when rounded. Elbow arrows are a path with rounded corners.
- **Arrowheads:** roughness `min(…, 1)` or 0.5, without multistroke.

### Freedraw

- perfect-freehand 1.2.0 `getStroke` with `size = sw × 4.25`, `thinning 0.6`, `smoothing 0.5`, streamline, `easeOutSine`, `last: true`.
- When `variability` is `constant`, the laser-pointer outline is used instead.

### Text and fonts

- The baseline offset comes from `getVerticalOffset` (ascender and descender per font). Fallback chains come from `getFontFamilyString`.
- Font files are in `packages/excalidraw/fonts/<Family>/*.woff2`. Helvetica is the system font. Xiaolai is the CJK fallback, split into 210 subset files.
