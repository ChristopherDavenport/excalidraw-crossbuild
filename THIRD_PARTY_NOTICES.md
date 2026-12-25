# Third-party notices

excalidraw-crossbuild ports code from the projects below, and its tests use data
from some of them. Their licences require these notices to be kept with
copies of the code. The bundled fonts and their licences are listed in
[crates/excalidraw-crossbuild-fonts/README.md](crates/excalidraw-crossbuild-fonts/README.md) and
`crates/excalidraw-crossbuild-fonts/LICENSES/`. The Obsidian test drawings are listed in
[crates/excalidraw-crossbuild-core/tests/data/obsidian/SOURCES.md](crates/excalidraw-crossbuild-core/tests/data/obsidian/SOURCES.md).

## MIT-licensed sources

| Project | Copyright | Used for |
|---|---|---|
| [Excalidraw](https://github.com/excalidraw/excalidraw), including its `sloppy` (roughjs fork) and `laser-pointer` packages | Copyright (c) 2020 Excalidraw | most of `excalidraw-crossbuild-core` is a port; in `web/`, the bitmap cache of `canvas-renderer.ts` (`renderElement.ts`) and the Lit editor's text editor, gestures and cursors (`textWysiwyg.tsx`, `App.tsx`, `resizeTest.ts`); the `golden/` harness runs it; test fixtures in `crates/excalidraw-crossbuild-core/tests/data/embed/` and `tests/data/library/` |
| [roughjs](https://github.com/rough-stuff/rough) | Copyright (c) 2019 Preet Shihn | `rough/` (via Excalidraw's fork) |
| [points-on-curve](https://github.com/pshihn/bezier-points) | Copyright (c) 2020 Preet Shihn | `rough/` |
| [points-on-path](https://github.com/pshihn/points-on-path) | Copyright (c) 2020 Preet Shihn | `rough/` |
| [path-data-parser](https://github.com/pshihn/path-data-parser) | Copyright (c) 2020 Preet Shihn | `rough/` |
| [hachure-fill](https://github.com/pshihn/hachure-fill) | Copyright (c) 2023 Preet Shihn | `rough/hachure.rs` |
| [perfect-freehand](https://github.com/steveruizok/perfect-freehand) | Copyright (c) 2021 Stephen Ruiz Ltd | `geometry/perfect_freehand.rs` |
| [TinyColor](https://github.com/bgrins/TinyColor) | Copyright (c), Brian Grinstead, http://briangrinstead.com | colour parsing in `rough/` and `render/color.rs` |
| [lz-string](https://github.com/pieroxy/lz-string) | Copyright (c) 2013 pieroxy | `obsidian/lz_string.rs` |

Each is distributed under the MIT License:

> Permission is hereby granted, free of charge, to any person obtaining a copy
> of this software and associated documentation files (the "Software"), to deal
> in the Software without restriction, including without limitation the rights
> to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
> copies of the Software, and to permit persons to whom the Software is
> furnished to do so, subject to the following conditions:
> 
> The above copyright notice and this permission notice shall be included in all
> copies or substantial portions of the Software.
> 
> THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
> IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
> FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
> AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
> LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
> OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
> SOFTWARE.

## CC0-1.0

- [fractional-indexing](https://github.com/rocicorp/fractional-indexing) (rocicorp), ported in `fractional_index.rs` via Excalidraw's copy.
- Five test drawings from the Obsidian Excalidraw plugin's fixture set, which the fixtures manifest dedicates to CC0 (see the Obsidian `SOURCES.md`). No plugin code is used.

## V8 (BSD-3-Clause)

`js_sort_permutation` in `fractional_index.rs` ports V8's `Array.prototype.sort`
(`third_party/v8/builtins/array-sort.tq`).

> Copyright 2014, the V8 project authors. All rights reserved.
>
> Redistribution and use in source and binary forms, with or without
> modification, are permitted provided that the following conditions are
> met:
>
> * Redistributions of source code must retain the above copyright
>   notice, this list of conditions and the following disclaimer.
> * Redistributions in binary form must reproduce the above
>   copyright notice, this list of conditions and the following
>   disclaimer in the documentation and/or other materials provided
>   with the distribution.
> * Neither the name of Google Inc. nor the names of its
>   contributors may be used to endorse or promote products derived
>   from this software without specific prior written permission.
>
> THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS
> "AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT
> LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR
> A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT
> OWNER OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL,
> SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT
> LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE,
> DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY
> THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
> (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
> OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.

## fdlibm

`rough/jsmath.rs` and `transform/js.rs` port fdlibm
functions as V8 vendors them (`src/base/ieee754.cc`).

> Copyright (C) 1993-2004 by Sun Microsystems, Inc. All rights reserved.
> Developed at SunSoft, a Sun Microsystems, Inc. business.
> Permission to use, copy, modify, and distribute this software is freely
> granted, provided that this notice is preserved.

## Libraries linked into the binaries (MPL-2.0)

The built libraries (`libexcalidraw_crossbuild_ffi.so`, the iOS framework, `excalidraw_crossbuild_ffi.wasm`) and the generated bindings contain code from these libraries, used unmodified. Their source is available where they are published:

- [UniFFI](https://github.com/mozilla/uniffi-rs) (Mozilla, MPL-2.0): the scaffolding in every build and the generated Kotlin and Swift.
- [uniffi-bindgen-react-native](https://github.com/jhugman/uniffi-bindgen-react-native) (MPL-2.0): `uniffi-runtime-wasm` in the `.wasm`, the generated TypeScript, and the npm runtime packages `@ubjs/core` and `@ubjs/wasm` the web package depends on.
