#!/usr/bin/env node
// Rasterizes <dir>/svg/*.svg (written by :jvm-tests:exportRenderScenes) to
// <dir>/expected/*.png with headless Chromium, with the Excalidraw fonts
// loaded through @font-face (same families and unicode-range descriptors as
// upstream), so text in the reference uses the fonts the app draws with.
//
//   node android/render-ref/rasterize.mjs android/build/render-ref
//
// playwright-core comes from crates/excalidraw-fonts/tests/browser
// (npm install there); the browser from ~/.cache/ms-playwright.
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { createRequire } from "node:module";
import { fileURLToPath } from "node:url";

const here = path.dirname(fileURLToPath(import.meta.url));
const repo = path.resolve(here, "../..");
const fontsDir = path.join(repo, "crates/excalidraw-fonts/fonts");
const require = createRequire(path.join(repo, "crates/excalidraw-fonts/tests/browser/package.json"));
const pw = require("playwright-core");

const dir = path.resolve(process.argv[2] ?? path.join(repo, "android/build/render-ref"));
const manifest = JSON.parse(fs.readFileSync(path.join(dir, "manifest.json"), "utf8"));
fs.mkdirSync(path.join(dir, "expected"), { recursive: true });

// @font-face rules from faces.tsv (CJK faces are optional and skipped)
const DESCRIPTORS = { Nunito: "font-weight: 500;" };
const faces = fs
  .readFileSync(path.join(fontsDir, "faces.tsv"), "utf8")
  .split("\n")
  .filter((l) => l && !l.startsWith("#") && !l.startsWith("cjk:"))
  .map((l) => l.split("\t"));
let css = "";
const rule = (family, file, range) => {
  const data = fs.readFileSync(path.join(fontsDir, file)).toString("base64");
  css += `@font-face { font-family: "${family}"; src: url(data:font/woff2;base64,${data}) format("woff2");` +
    (range ? ` unicode-range: ${range};` : "") + ` ${DESCRIPTORS[family] ?? ""} }\n`;
};
for (const [family, file, range] of faces) rule(family, file, range);
// The bundled measurer stands Liberation Sans in for Helvetica (and for
// sans-serif, which a page cannot redefine); do the same here.
const liberation = faces.find(([f]) => f === "Liberation Sans");
if (liberation) rule("Helvetica", liberation[1], liberation[2]);

function chromiumPath() {
  if (process.env.CHROMIUM_PATH) return process.env.CHROMIUM_PATH;
  if (fs.existsSync(pw.chromium.executablePath())) return undefined;
  const root = path.join(os.homedir(), ".cache/ms-playwright");
  const dirs = fs.readdirSync(root).filter((d) => d.startsWith("chromium-"))
    .sort((a, b) => Number(b.split("-").pop()) - Number(a.split("-").pop()));
  for (const d of dirs) {
    for (const r of ["chrome-linux64/chrome", "chrome-linux/chrome"]) {
      const p = path.join(root, d, r);
      if (fs.existsSync(p)) return p;
    }
  }
}

const browser = await pw.chromium.launch({ executablePath: chromiumPath() });
const page = await browser.newPage({ deviceScaleFactor: 1 });
for (const m of manifest) {
  const svg = fs.readFileSync(path.join(dir, "svg", `${m.name}.svg`), "utf8");
  const w = Math.round(m.width * m.scale);
  const h = Math.round(m.height * m.scale);
  await page.setViewportSize({ width: w, height: h });
  await page.setContent(
    `<!doctype html><html><head><style>${css} html,body{margin:0;padding:0;background:transparent} svg{display:block}</style></head><body>${svg}</body></html>`,
  );
  await page.evaluate(async () => {
    // make sure every face used by the SVG text has loaded
    const texts = [...document.querySelectorAll("text")];
    await Promise.all(texts.map((t) => {
      const cs = getComputedStyle(t);
      return document.fonts.load(`${cs.fontSize} ${cs.fontFamily}`, t.textContent || "a").catch(() => {});
    }));
    await document.fonts.ready;
    await Promise.all([...document.querySelectorAll("image")].map((img) =>
      img.getBBox && new Promise((r) => setTimeout(r, 50))));
  });
  await page.screenshot({
    path: path.join(dir, "expected", `${m.name}.png`),
    clip: { x: 0, y: 0, width: w, height: h },
    omitBackground: true,
  });
  console.log(`${m.name}: ${w}x${h}`);
}
await browser.close();
