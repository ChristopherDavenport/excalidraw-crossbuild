#!/usr/bin/env node
// Measures the corpus (corpus.mjs) with canvas measureText in real browsers,
// with the bundled font files loaded through @font-face (FontFace API, same
// families and unicode-range descriptors as upstream), and writes
//   tests/data/corpus.json         font strings, sizes, texts
//   tests/data/<engine>.json       widths, [font][size][text], as f32
//
//   cd crates/excalidraw-crossbuild-fonts/tests/browser
//   npm install                    # playwright-core, pinned in package.json
//   node measure.mjs [chromium] [webkit] [firefox]
//
// Needs the Xiaolai files (scripts/fetch-cjk.sh) so the CJK cases measure
// with the real fallback font. The browsers come from ~/.cache/ms-playwright
// (`npx playwright-core install chromium webkit firefox`); set
// CHROMIUM_PATH / WEBKIT_PATH / FIREFOX_PATH to use other builds.
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

import { FONTS, SIZES, TEXTS } from "./corpus.mjs";

const here = path.dirname(fileURLToPath(import.meta.url));
const crate = path.resolve(here, "../..");
const dataDir = path.join(crate, "tests/data");
const fontsDir = path.join(crate, "fonts");

let pw;
try {
  pw = await import("playwright-core");
} catch {
  console.error("playwright-core missing: run `npm install` in", here);
  process.exit(1);
}

// @font-face descriptors per family, as upstream registers them
// (packages/excalidraw/fonts/*/index.ts): Nunito's faces have weight 500
const DESCRIPTORS = { Nunito: { weight: "500" } };

const faces = fs
  .readFileSync(path.join(fontsDir, "faces.tsv"), "utf8")
  .split("\n")
  .filter((l) => l && !l.startsWith("#"))
  .map((l) => {
    const [fam, file, range] = l.split("\t");
    const family = fam.replace(/^\w+:/, "");
    return { family, file, range };
  });
const missing = faces.filter((f) => !fs.existsSync(path.join(fontsDir, f.file)));
if (missing.length) {
  console.error(
    `${missing.length} font files missing (${missing[0].file}...): run scripts/fetch-cjk.sh`,
  );
  process.exit(1);
}

function newestInstalled(prefix, rel) {
  const root = path.join(os.homedir(), ".cache/ms-playwright");
  if (!fs.existsSync(root)) return undefined;
  const dirs = fs
    .readdirSync(root)
    .filter((d) => d.startsWith(prefix + "-"))
    .sort((a, b) => Number(b.split("-").pop()) - Number(a.split("-").pop()));
  for (const d of dirs) {
    for (const r of rel) {
      const p = path.join(root, d, r);
      if (fs.existsSync(p)) return p;
    }
  }
  return undefined;
}

const ENGINES = {
  chromium: () =>
    pw.chromium.launch({
      executablePath:
        process.env.CHROMIUM_PATH ??
        (fs.existsSync(pw.chromium.executablePath())
          ? undefined
          : newestInstalled("chromium", ["chrome-linux64/chrome", "chrome-linux/chrome"])),
    }),
  webkit: () => pw.webkit.launch({ executablePath: process.env.WEBKIT_PATH }),
  firefox: () => pw.firefox.launch({ executablePath: process.env.FIREFOX_PATH }),
};

async function measure(engine) {
  const browser = await ENGINES[engine]();
  const page = await browser.newPage();
  await page.route("http://fonts.test/**", (route) => {
    const p = decodeURIComponent(new URL(route.request().url()).pathname).slice(1);
    if (p === "index.html") {
      return route.fulfill({ contentType: "text/html", body: "<!doctype html><html><body></body></html>" });
    }
    return route.fulfill({
      contentType: p.endsWith(".ttf") ? "font/ttf" : "font/woff2",
      body: fs.readFileSync(path.join(fontsDir, p)),
    });
  });
  await page.goto("http://fonts.test/index.html");
  const loaded = await page.evaluate(
    async ({ faces, descriptors }) => {
      const all = faces.map((f) => {
        const d = { ...(descriptors[f.family] ?? {}) };
        if (f.range) d.unicodeRange = f.range;
        const face = new FontFace(f.family, `url(/${encodeURI(f.file)})`, d);
        document.fonts.add(face);
        return face.load();
      });
      await Promise.all(all);
      await document.fonts.ready;
      return document.fonts.size;
    },
    { faces, descriptors: DESCRIPTORS },
  );
  const result = await page.evaluate(
    ({ fonts, sizes, texts }) => {
      const ctx = document.createElement("canvas").getContext("2d");
      ctx.textRendering = "optimizeLegibility";
      return fonts.map((family) =>
        sizes.map((size) => {
          ctx.font = `${size}px ${family}`;
          return texts.map((t) => ctx.measureText(t).width);
        }),
      );
    },
    { fonts: FONTS, sizes: SIZES, texts: TEXTS },
  );
  const userAgent = await page.evaluate(() => navigator.userAgent);
  const version = browser.version();
  await browser.close();
  console.log(`${engine} ${version}: ${loaded} faces loaded`);
  return { engine, version, userAgent, widths: result.map((f) => f.map((s) => s.map(f32))) };
}

// measureText returns a float: write the shortest decimal that reads back
// as the same float (via a double, as the Rust test reads it), which
// halves the files
function f32(w) {
  if (Math.fround(w) !== w) return w;
  for (let p = 1; p <= 9; p++) {
    const s = Number(w.toPrecision(p));
    if (Math.fround(s) === w) return s;
  }
  return w;
}

const requested = process.argv.slice(2).length ? process.argv.slice(2) : ["chromium", "webkit", "firefox"];
fs.mkdirSync(dataDir, { recursive: true });
fs.writeFileSync(
  path.join(dataDir, "corpus.json"),
  JSON.stringify({ fonts: FONTS, sizes: SIZES, texts: TEXTS }, null, 1) + "\n",
);
for (const engine of requested) {
  const out = await measure(engine);
  fs.writeFileSync(
    path.join(dataDir, `${engine}.json`),
    JSON.stringify(out) + "\n",
  );
}
