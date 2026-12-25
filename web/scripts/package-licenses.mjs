// Copies the licence files a published package must carry into it (run as
// `prepack`, from the package's directory):
//   LICENSE                  the project's MIT licence
//   THIRD_PARTY_NOTICES.md   the notices of ported code (Excalidraw, roughjs, ...)
// and with --fonts (the WebAssembly package, which embeds the fonts):
//   licenses/OFL-1.1.txt, licenses/MIT-ComicShanns.txt
//   licenses/FONTS.md        the fonts' copyright notices
//                            (crates/excalidraw-crossbuild-fonts/README.md, "Licenses")
// The copies are gitignored; the originals stay the source.
//
//   node ../../scripts/package-licenses.mjs [--fonts]
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const repo = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../..");
const pkg = process.cwd();
const copy = (from, to) => {
  fs.mkdirSync(path.dirname(to), { recursive: true });
  fs.copyFileSync(from, to);
};

copy(path.join(repo, "LICENSE"), path.join(pkg, "LICENSE"));
copy(path.join(repo, "THIRD_PARTY_NOTICES.md"), path.join(pkg, "THIRD_PARTY_NOTICES.md"));

if (process.argv.includes("--fonts")) {
  const fonts = path.join(repo, "crates/excalidraw-crossbuild-fonts");
  for (const f of fs.readdirSync(path.join(fonts, "LICENSES"))) {
    copy(path.join(fonts, "LICENSES", f), path.join(pkg, "licenses", f));
  }
  const readme = fs.readFileSync(path.join(fonts, "README.md"), "utf8");
  const section = readme.match(/^## Licenses\n([\s\S]*?)(?=^## |(?![\s\S]))/m);
  if (!section) throw new Error("no '## Licenses' section in crates/excalidraw-crossbuild-fonts/README.md");
  fs.writeFileSync(
    path.join(pkg, "licenses", "FONTS.md"),
    "# The bundled fonts\n\n" +
      "`excalidraw_crossbuild_ffi.wasm` embeds Excalidraw's fonts. Each keeps its licence;\n" +
      "an app that ships them must reproduce these notices.\n" +
      "The licence texts are in this directory.\n" +
      section[1].replace(/`LICENSES\//g, "`licenses/"),
  );
}
console.log(`licences copied into ${path.relative(repo, pkg)}`);
