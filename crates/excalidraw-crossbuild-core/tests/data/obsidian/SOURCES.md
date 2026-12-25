# Sources of the Obsidian test data

`.excalidraw.md` drawings written by the Obsidian Excalidraw plugin, or
mirroring its layout. Files are byte-for-byte copies of their sources.

## lz-string vectors

`lz_string_vectors.json`: inputs and the output of `compressToBase64`, plus
`decompressFromBase64` edge cases, produced with the lz-string npm package
(1.5.0, MIT, https://github.com/pieroxy/lz-string) under Node.js.

## Plugin test vault (CC0-1.0)

From zsviczian/obsidian-excalidraw-plugin at
8933e698acfd4697adc1db11cc025f378cade2c9, `tests/vault/`. Its fixture
manifest (`tests/fixtures/manifest.json`) lists them as generated synthetic
fixtures under CC0-1.0:

- `Compressed.excalidraw.md`, `Uncompressed.excalidraw.md`, `Legacy.excalidraw`
  (`Drawings/`)
- `Truncated.excalidraw.md`, `Corrupt.excalidraw.md` (`Invalid/`)

## Public vaults (MIT)

| File | Source |
| --- | --- |
| `learningos-troodon.md` | LearningOS/os-lectures@40cd556450c25c16956a3d75a70a528430b86e27 `lec7/figs/troodon.md` |
| `learningos-pipe-fds.md` | LearningOS/os-lectures@40cd556450c25c16956a3d75a70a528430b86e27 `lec10/figs/pipe-fds.md` |
| `learningos-philo-5.md` | LearningOS/os-lectures@40cd556450c25c16956a3d75a70a528430b86e27 `lec12/figs/philo-5.md` |
| `kulapoo-sample-drawing.md` | kulapoo/obsidian-template@03a5d9540f5d09ec2c89f155472cee649bbce03c `notes/Sample Drawing.md` |
| `anasberka-mainmap.md` | AnasBerka/2nd-brain-base@c1f392712565e80135551bfda0b75710f0ad3f6f `00 - Main vault/MainMap.md` |
| `aircjm-drawing.md` | aircjm/knowledge-garden@b8deeceb443824bb2efa703502f6ae63fb2979ca `Extras/Draws/图 2022-07-14.md` |
| `saberzero1-drawing.excalidraw.md` | saberzero1/quartz-syncer@9415071f4497c2bd90a45e93718d97b410cbac4b `docs/Settings/Integrations/Drawing.excalidraw.md` |

Copyright notices of these repositories:

- Copyright (c) 2020 the Learning Hub of OS Course
- Copyright (c) 2023 kulapoo
- Copyright (c) 2025 Anas BERKA
- Copyright (c) 2022 oldwinter
- Copyright (c) 2025 Emile Bangma

They are distributed under the MIT License:

> Permission is hereby granted, free of charge, to any person obtaining a copy
> of this software and associated documentation files (the "Software"), to deal
> in the Software without restriction, including without limitation the rights
> to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
> copies of the Software, and to permit persons to whom the Software is
> furnished to do so, subject to the following conditions:
>
> The above copyright notice and this permission notice shall be included in
> all copies or substantial portions of the Software.
>
> THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
> IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
> FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
> AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
> LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
> OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
> SOFTWARE.

## Synthetic

Written for these tests (compressed with the lz-string npm package), covering
layouts seen in real files that the samples above lack:

- `synthetic-commented-out.excalidraw.md`: `%%` before `# Excalidraw Data`,
  back-of-the-card notes ending in `#`, the `^_dummy!_` entry, Element Links,
  every kind of Embedded Files entry, a deleted text element.
- `synthetic-legacy-links.excalidraw.md`: pre-2.0 layout with a non-text
  element's link under Text Elements and the old text element-link prefix.
- `synthetic-single-line.excalidraw.md`: the drawing JSON on one line after
  `# Drawing`, without a code fence.

## CRLF variants (derived)

Copies of files above with each LF turned into CRLF (`sed 's/$/\r/'`), and
otherwise unchanged; same license and provenance as the file they derive
from. `.gitattributes` here keeps Git from converting line endings.

- `crlf-synthetic-commented-out.excalidraw.md` from
  `synthetic-commented-out.excalidraw.md` (compressed; every section).
- `crlf-Uncompressed.excalidraw.md` from `Uncompressed.excalidraw.md` (CC0;
  a `json` block).
- `crlf-learningos-pipe-fds.md` from `learningos-pipe-fds.md` (MIT;
  compressed). The source does not end in a newline, so this file ends in a
  lone CR.
