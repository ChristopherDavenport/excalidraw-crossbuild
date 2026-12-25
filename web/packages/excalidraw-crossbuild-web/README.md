# excalidraw-crossbuild-web

Read, normalize, edit, render and write [Excalidraw](https://excalidraw.com)
scenes the way the official JS library does: the Rust core of
excalidraw-crossbuild-web compiled to WebAssembly. The API is the one the Kotlin and
Swift bindings have, generated from the same Rust crate. It runs in browsers
and in Node.js.

```ts
import { init, ExcalidrawDocument, drawDisplayList, loadBundledFonts } from "excalidraw-crossbuild-web";

await init(); // once, before anything else
const doc = ExcalidrawDocument.open(await (await fetch("/drawing.excalidraw")).arrayBuffer());
const id = doc.createElement("ellipse", JSON.stringify({ x: 0, y: 0, width: 80, height: 40 }));
doc.undo();
const json = doc.toJson(false);

await loadBundledFonts(); // the fonts text was measured with
drawDisplayList(canvas.getContext("2d")!, doc.displayList(false));
```

- `init(source?)` loads `excalidraw_crossbuild_ffi.wasm`, by default the copy next to the
  bundle. Vite, webpack 5 and Node.js resolve it. Pass a URL, bytes or a
  `WebAssembly.Module` otherwise.
- Elements cross as Excalidraw JSON strings. Records are plain objects.
  Enums with data are `{ tag, inner }`.
- Errors are thrown as `ExcalidrawError`; test with
  `ExcalidrawError.instanceOf(e)`.
- `open` and `newEmpty` return `ExcalidrawDocumentLike`, whose type doesn't
  declare the default arguments the class has (a ubrn limitation). Pass them
  explicitly, e.g. `pointerDown(x, y, kind, modifiers, 0.5)`.
- A `TextMeasurer` written in JavaScript must not throw: a throw aborts the
  WebAssembly module.
- Rendering:
  - `drawDisplayList(ctx, list, { background, images })` paints a display
    list in scene coordinates; set up pan and zoom on the context first.
  - `renderCanvasExport(doc.exportCanvas(config))` paints a PNG-export layout.
  - `loadSceneImages(doc)` decodes the scene's image files for `images`.
  - For a view that redraws often, use `doc.displayListSession(dark)` and a
    `DisplayListMirror`: `drawDisplayList(ctx, mirror.apply(session.update(viewport)))`.
    Only changed items cross from WebAssembly, and only they rebuild their
    `Path2D`s, which the renderer caches per item object. Free the session
    with `uniffiDestroy()` when replacing it. See "Incremental drawing" in
    web/README.md.

See [web/README.md](../../README.md) in the repository for building and
testing. Licence: MIT; the generated bindings and the `@ubjs/*` runtime are
MPL-2.0 (uniffi-bindgen-react-native).
