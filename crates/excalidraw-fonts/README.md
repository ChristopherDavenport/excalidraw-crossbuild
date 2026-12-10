# excalidraw-fonts

Excalidraw's fonts, bundled, and `FontMeasurer`: a deterministic
`excalidraw_core::text::TextMeasurer` that computes what a browser canvas'
`measureText(text).width` returns (with `textRendering = "optimizeLegibility"`,
as upstream sets it). Text then wraps and sizes the same on Android, iOS and
the web app, without platform text APIs.

```rust
use excalidraw_fonts::{Engine, Family, FontMeasurer};

let m = FontMeasurer::new(); // Engine::Chromium
let w = m.measure("Hello, world!", "20px Excalifont, Xiaolai, sans-serif, Segoe UI Emoji");
assert_eq!(w, 113.31991577148438); // Chromium 151's measureText

// raw TrueType bytes, per unicode-range subset, for a renderer
for face in Family::Excalifont.faces() {
    let (_bytes, _range) = (face.data(), face.unicode_range_css());
}
```

## API

- `FontMeasurer` implements `TextMeasurer` (with the character width cache
  upstream's `charWidth` uses). `measure(text, font)`, `covers(text, font)`
  (whether every character is drawn by a font the string names),
  `register_font(css_family, ttf_bytes, unicode_range)` for custom fonts or
  runtime-downloaded Xiaolai, `with_fallback(FallbackMeasurer)` for what no
  bundled font covers, `with_generic_families` for what `sans-serif` and
  `monospace` stand for, `with_engine(Engine)`.
- `Family`: the bundled families, `from_css_name`, `from_id` (element
  `fontFamily`), `faces()`, `face_for(char)`, `file_metrics()` (from the
  file), `metadata()` (upstream's `FONT_METADATA`, which layout uses),
  `license()`.
- `FontFace`: one upstream `@font-face`: `data()` (TrueType), `unicode_ranges()`.
- `parse_font`: the CSS font shorthand.

## How it measures

- The family list is walked per character, as CSS font matching does: the
  first family with a face whose `unicode-range` holds the character and whose
  font has a glyph for it. Within a family the last-declared face is tried
  first. A base character and its combining marks stay together.
- The line is split into script runs, then into runs of one face, each shaped
  with rustybuzz (a HarfBuzz port) with HarfBuzz's default features (kerning,
  ligatures, contextual alternates). The subsets are separate fonts, as in the
  browser: no kerning across two of them.
- Advances are computed as the browsers on Linux and Android do: FreeType's
  16.16 linear advance (`FT_Set_Char_Size` in 26.6, `FT_MulDiv`) plus
  HarfBuzz's single-precision scaling of the GPOS adjustment
  (`roundf(v * x_scale / upem)`), summed in single precision.
- No engine builds the font at a size like 100/7 px (zoomed or scaled
  text) as given. Chromium truncates it to hundredths of a pixel (Blink's
  `FontCacheKey`): 14.285714px draws as 14.28px, which is 0.1px narrower
  over 100px of text than the exact size. Firefox rounds it to 7 significant
  bits and then to 1/60 px: 17.123457px draws as 17px. WebKit uses it as
  given. FreeType then truncates (Firefox: rounds) to 26.6.
- `Engine` selects the layout rules that differ between browser engines:

  | | Chromium | WebKit | Firefox |
  |---|---|---|---|
  | shaped as one piece | the whole line | each word with its trailing space | each word, each space |
  | font size | truncated to 1/100 px | as given | 7 significant bits, then 1/60 px |
  | sum | per word/space in f32 (per run if the font kerns the space) | per glyph in f32 | app units (1/60 px) per glyph |
  | U+00A0 | face picked by its range, drawn as a space | same | a space before picking |
  | base + combining mark | a face having all, or the composed form (é) | the face the base's range picks, if its font has the marks | as Chromium |

  The kerning difference is the one that matters: "A V A T A R" in Liberation
  Sans at 36px is 182.81px in Chromium, 187.44px in WebKit and 194.05px in
  Firefox. At sizes that are not whole pixels the size rule matters too
  (0.1% of the width at 14.285714px).

## Families and coverage

| Family | Faces | Covers | License |
|---|---|---|---|
| Excalifont | 7 subsets | Latin, Latin-ext, Greek, Cyrillic | OFL-1.1 |
| Virgil | 1 | Latin, Greek, Cyrillic | OFL-1.1 |
| Nunito | 5 subsets (weight 500, as upstream) | Latin, Latin-ext, Cyrillic, Vietnamese | OFL-1.1 |
| Lilita One | 2 subsets | Latin, Latin-ext | OFL-1.1 |
| Comic Shanns | 4 subsets | Latin, Latin-ext | MIT |
| Liberation Sans 2.1.5 (see below) | 1 | Latin incl. Extended-A/B/Additional, IPA, Greek, Cyrillic, combining marks | OFL-1.1 |
| Cascadia Code | 1 | Latin, Greek, Cyrillic, box drawing | OFL-1.1 |
| Assistant (regular only) | 1 | Latin, Hebrew | OFL-1.1 |
| Xiaolai (`cjk` feature) | 209 subsets | Chinese, Japanese kana | OFL-1.1 |

Upstream's descriptors are in `fonts/faces.tsv`, generated from
`packages/excalidraw/fonts/*/index.ts` by `scripts/gen-manifest.mjs`.

### Liberation Sans: 2.1.5 instead of upstream's 1.05

`DEVIATION:` excalidraw.com ships Liberation Sans 1.05 (2007 Ascender data),
which is not OFL. Every font here must be OFL (or permissive), so the crate
ships the official OFL release instead, unchanged:

- `fonts/Liberation/LiberationSans-Regular.ttf` from liberation-fonts 2.1.5,
  <https://github.com/liberationfonts/liberation-fonts/files/7261482/liberation-fonts-ttf-2.1.5.tar.gz>
  (the release publishes no checksum; recorded here: tarball sha256
  `7191c669bf38899f73a2094ed00f7b800553364f90e2637010a69c0e268f25d0`,
  `LiberationSans-Regular.ttf` sha256
  `76d04c18ea243f426b7de1f3ad208e927008f961dc5945e5aad352d0dfde8ee8`).
  It is committed as the release's `.ttf`, so the checksum can be checked;
  `build.rs` embeds `.ttf` files as they are.

What changes against the web app (measured with this crate's shaper on the
two files, and in the browsers with 2.1.5 loaded):

- Advances: identical for all 495 characters both have in Latin, Latin-1,
  Latin Extended-A/B, Greek and Cyrillic, except U+00B7 MIDDLE DOT (569 ->
  682 units, +0.055em: +1.99px at 36px).
- Kerning: identical for all 192,721 pairs from Basic Latin, Latin-1,
  Latin Extended-A, Greek and Cyrillic (pairs with a
  raw U+00A0 differ, but every engine draws U+00A0 as a space).
- On the corpus (11,814 widths in Liberation Sans first or as the
  `sans-serif` stand-in), 6 change, all strings with "·", by at most 1.99px
  (0.76% of the line).
- Coverage: 2.1.5 has 1,669 characters 1.05 lacks (Latin Extended-B and
  Additional, IPA, spacing modifiers, combining marks, Greek Extended,
  Cyrillic supplement, ...), which the web app draws with a system fallback
  font; 1.05 has U+2011 NON-BREAKING HYPHEN (and three private-use
  characters) that 2.1.5 lacks.

So text in Liberation Sans or Helvetica (id 2, and the `sans-serif`
fallback of every other family) lays out as in the web app unless it
contains "·", U+2011, or characters 1.05 does not cover.

Stand-ins for system families (`// DEVIATION:` in the code): `Helvetica`
(id 2) and `sans-serif` resolve to Liberation Sans (metric-compatible with
Arial and Helvetica, and the family upstream uses for server-side export);
`monospace` resolves to Cascadia. Browsers use the platform's fonts there.

Not bundled, by choice:

- **Emoji** (`Segoe UI Emoji` is a system font upstream too; color emoji fonts
  are 10+ MB). Characters no font covers go to the `FallbackMeasurer` if the
  app sets one (it can measure with the platform's emoji font), else to an
  estimate: 1.25em per emoji (ZWJ sequences and flags once), 1em per East
  Asian wide character, 0.6em otherwise. Hangul, Arabic, Devanagari, Thai etc.
  are in the same position.
- **Xiaolai** (CJK, 13 MB of WOFF2, 22 MB decoded) is behind the `cjk`
  feature, default off, and its files are not committed:
  `scripts/fetch-cjk.sh` copies them from `golden/upstream` or downloads them
  at the pinned commit. Apps that want CJK without the size can instead
  download the subsets they need and `register_font("Xiaolai", bytes, range)`
  them, which is what the web app does (it loads subsets on demand). Without
  either, CJK falls to the fallback measurer.

## Size

- Repository: 386 KB of WOFF2 plus the 401 KB Liberation Sans `.ttf`, 108 KB
  face table, 644 KB browser data (`tests/data`), 6 KB licenses.
- Binary: the WOFF2 fonts are decoded to TrueType at build time (`build.rs`,
  with the pure-Rust `wuff`) and embedded with the `.ttf`, about 1.3 MB
  (Xiaolai: +22 MB). TrueType
  is what Android's `Typeface` and CoreText take, and needs no decoding at
  runtime; it compresses well in an APK/IPA.

## Licenses

The fonts keep their licenses; the crate's code is MIT. `LICENSES/` holds
the texts and `Family::license()` the copyright notices, which an app shipping
the fonts must reproduce (e.g. on an about screen):

- OFL-1.1 (`LICENSES/OFL-1.1.txt`): Excalifont (c) 2024 Excalidraw; Virgil
  (c) 2011 Your Own Font Foundry; Nunito (c) 2014 The Nunito Project Authors;
  Lilita One (c) 2011 Juan Montoreano, Reserved Font Names "Lilita One";
  Cascadia Code (c) 2019- Microsoft, Reserved Font Name "Cascadia Code"
  (this 2005.15 release's `name` table still carries Microsoft's boilerplate;
  the release is OFL per github.com/microsoft/cascadia-code); Assistant (c)
  2020 The Assistant Project Authors, (c) 2010 The Source Sans Pro Authors,
  Reserved Font Name "Source"; Xiaolai (c) 2020 LXGW; Liberation Sans 2.1.5:
  digitized data (c) 2010 Google Corporation with Reserved Font Arimo, Tinos
  and Cousine, (c) 2012 Red Hat, Inc. with Reserved Font Name "Liberation"
  (from the release's LICENSE header).
- MIT (`LICENSES/MIT-ComicShanns.txt`): Comic Shanns.

Every font is OFL-1.1 except Comic Shanns (MIT).

The files are upstream's (Liberation Sans: the release's), unchanged except
for the WOFF2-to-TrueType decoding at build time; several are subsets
upstream (or Google Fonts) made.

### Reserved Font Names (checked 2026-12-09)

Under OFL-1.1 a "Modified Version" includes one made "by changing formats",
and condition 3 says no Modified Version may use a Reserved Font Name "as
presented to the users" without the holder's written permission. The OFL FAQ
(1.1-update8) adds that subsetting a font is modification (2.6), and that a
format change is, except a WOFF/WOFF2 wrapping of unchanged data (2.2, 2.2.1).

| Font | Reserved name | Our file | Status |
|---|---|---|---|
| Lilita One | "Lilita One" (the font's notice); "Lilita" (Google Fonts' current `OFL.txt`) | two Google Fonts subsets (Latin, Latin-ext) | **modified, carries the reserved name** |
| Cascadia Code | "Cascadia Code" | upstream's 65 KB subset (the release is several hundred KB) | **modified, carries the reserved name** |
| Assistant | "Source" (from Source Sans Pro) | upstream's file | fine: its name is Assistant, not Source |
| Liberation Sans | "Liberation"; Arimo, Tinos, Cousine | the release's TTF, byte for byte | fine: not modified |
| Others | none | | fine |

**For now (2026-12-09) the two are shipped renamed:** build.rs (`RENAMED`)
rewrites the `name` table of the built TrueType files, so the fonts present
themselves as **Excalidraw Mobile Heading** (the Lilita One subsets) and
**Excalidraw Mobile Code** (the Cascadia Code subset), with
`ExcalidrawMobileHeading-Regular` / `ExcalidrawMobileCode-Regular` as
PostScript names. The copyright and licence records, and the glyphs, are
unchanged; `tests/reserved_names.rs` checks it. Everything we ship is built
from those files: the Rust crate's `FontFace::data`, the `.so`/`.wasm`
libraries and the npm package. SVG exports (`exportSvg` in the FFI, unless
`skipInliningFonts`) also distribute them: each face the texts use is
embedded whole, as these renamed TrueType files (`data:font/ttf` URLs), not
the original WOFF2, declared under the CSS family name (`"Lilita One"`,
`"Cascadia"`, see below).

What keeps the old names, on purpose: the CSS family names (`Family::css_name`:
"Lilita One", "Cascadia") are upstream's identifiers for `fontFamily` 7 and 3
in the scene format. Scenes, SVG exports (`font-family`), display lists and
the renderers' font registration refer to the fonts by them, exactly as
upstream and excalidraw.com do; they are references to the family, not the
name our modified file presents.

**Follow up before release (open):**
- decide for good: keep these renames, choose other names, ship the
  unmodified originals (the full Lilita One from google/fonts and Cascadia
  Code from Microsoft's release; larger, and then no rename is needed), or
  get the holders' permission;
- whether the CSS identifiers above are acceptable to the holders (OFL FAQ
  2.x on webfonts; upstream does the same);
- the source files in `fonts/` (upstream's WOFF2 subsets) still carry the
  reserved names: publishing this crate's source distributes them as they
  are, as upstream's repository does.

## Verification against browsers

`tests/browser/measure.mjs` loads the same font files through the FontFace
API with upstream's descriptors, measures a corpus (`corpus.mjs`: every ASCII
character, pangrams, kerning pairs, ligatures, spaces, NBSP, Latin-ext,
Greek, Cyrillic, mixed scripts, combining marks, symbols, long lines, CJK,
emoji; 12 font strings x 16 sizes: 16, 20, 27.5, 28, 36 and 11 that are
not multiples of 1/64 px, 9.333333333333334 to 41.37931034482759) with canvas
`measureText` in Chromium, WebKit and Firefox via Playwright, and writes
`tests/data/{corpus,chromium,webkit,firefox}.json`. `tests/browser_parity.rs`
compares (`cargo test -p excalidraw-fonts --test browser_parity -- --nocapture`
prints the report):

```sh
cd crates/excalidraw-fonts/tests/browser && npm install && node measure.mjs
```

Results (with Liberation Sans 2.1.5 in the browsers too; cases fully
covered by bundled fonts: 30,976 without `cjk`, of which 21,296 at the 11
fractional sizes; 31,088 and 21,373 with `cjk`; WebKit draws a few
combining-mark cases with fonts it was not given, so it has about 150
fewer):

| Browser | Engine | Exact, all sizes | Exact, fractional sizes | Max deviation |
|---|---|---|---|---|
| Chromium 151 (Linux) | Chromium | 100% | 100% | 0 |
| WebKit 26 (Playwright, Linux) | WebKit | 100% | 100% | 0 |
| Firefox 141 (Linux) | Firefox | 100% | 100% | 0 |
| WebKit 26 | Chromium | 68% | | 13.4 px (combining marks), 4.6 px (kerning across spaces) |

The widths are stored as the shortest decimal of the browser's
single-precision value, which keeps the three files at about 300 KB each.

Caveats:

- The browsers ran on Linux (FreeType + HarfBuzz). Chrome on macOS/Windows
  and Safari take advances from CoreText/DirectWrite, which may differ from
  FreeType's 16.16 values by about 1e-5 px per glyph. The layout rules
  (`Engine`) are engine code shared across platforms, so `Engine::WebKit` is
  the best available model of Safari, but Safari itself was not measured.
- Chromium reuses font data across sizes that share a cache key, so on a
  page that has already drawn a size close by (in hundredths of a pixel) it
  can draw a size with the earlier one's data. Measuring cold, as here, it
  follows the rule above.
- The size rules were measured, not read from the engines' sources (apart
  from Blink's `FontCacheKey`). Beyond the corpus they were checked on
  sweeps (Chromium 9-17 px, Firefox 13-15 px, in steps of 0.01 px) and on
  150 random sizes from 4 to 90 px with a mixed-script line, where WebKit
  and Firefox matched every width and Chromium all but one, by one
  single-precision ulp (0.00006 px on a 766 px line).
