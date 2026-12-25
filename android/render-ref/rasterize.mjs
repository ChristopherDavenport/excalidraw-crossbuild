#!/usr/bin/env node
// Rasterizes upstream's SVGs for the on-device render comparison, the way
// web/apps/demo/src/conformance.ts does in the browser (`wholePixels`,
// `rasterize`): for each step in <dir>/manifest.json (written by
// :jvm-tests:exportRenderScenes), <dir>/upstream/<case>-<step>.svg gets
// whole-pixel `width` and `height` (our exportCanvas size) with its `viewBox`
// widened in proportion, the bundled fonts (<dir>/fonts.css) inlined into its
// `<style class="style-fonts">`, and is drawn as an <img> onto a canvas of
// that size in headless Chromium. The canvas is saved as
// <dir>/expected/<case>-<step>.png.
//
//   node android/render-ref/rasterize.mjs android/build/render-ref
//
// playwright-core comes from crates/excalidraw-crossbuild-fonts/tests/browser
// (npm install there); the browser from ~/.cache/ms-playwright, picked as
// web/apps/demo/playwright.config.ts picks it, so both use the same build.
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { createRequire } from "node:module";
import { fileURLToPath } from "node:url";

const here = path.dirname(fileURLToPath(import.meta.url));
const repo = path.resolve(here, "../..");
const require = createRequire(path.join(repo, "crates/excalidraw-crossbuild-fonts/tests/browser/package.json"));
const pw = require("playwright-core");

const dir = path.resolve(process.argv[2] ?? path.join(repo, "android/build/render-ref"));
const manifest = JSON.parse(fs.readFileSync(path.join(dir, "manifest.json"), "utf8"));
const css = fs.readFileSync(path.join(dir, "fonts.css"), "utf8");
fs.mkdirSync(path.join(dir, "expected"), { recursive: true });

/** conformance.ts `wholePixels`. */
function wholePixels(svg, width, height) {
  const open = svg.match(/<svg[^>]*>/)?.[0];
  const num = (n) => Number(open?.match(new RegExp(` ${n}="([^"]+)"`))?.[1]);
  const vb = open?.match(/ viewBox="([^"]+)"/)?.[1].split(/\s+/).map(Number);
  const [w, h] = [num("width"), num("height")];
  if (!open || !vb || vb.length !== 4 || !(w > 0) || !(h > 0)) return svg;
  const fixed = open
    .replace(/ width="[^"]+"/, ` width="${width}"`)
    .replace(/ height="[^"]+"/, ` height="${height}"`)
    .replace(/ viewBox="[^"]+"/, ` viewBox="${vb[0]} ${vb[1]} ${(vb[2] * width) / w} ${(vb[3] * height) / h}"`);
  return svg.replace(open, fixed);
}

/** Playwright's own Chromium if installed, else CHROMIUM_PATH or the newest under ~/.cache/ms-playwright. */
function chromiumPath() {
  if (process.env.CHROMIUM_PATH) return process.env.CHROMIUM_PATH;
  if (fs.existsSync(pw.chromium.executablePath())) return undefined;
  const root = path.join(os.homedir(), ".cache/ms-playwright");
  if (!fs.existsSync(root)) return undefined;
  const dirs = fs
    .readdirSync(root)
    .filter((d) => /^chromium-\d+$/.test(d))
    .sort((a, b) => Number(b.split("-")[1]) - Number(a.split("-")[1]));
  for (const d of dirs) {
    for (const exe of ["chrome-linux64/chrome", "chrome-linux/chrome"]) {
      const p = path.join(root, d, exe);
      if (fs.existsSync(p)) return p;
    }
  }
  return undefined;
}

const browser = await pw.chromium.launch({ executablePath: chromiumPath() });
console.log(`Chromium ${browser.version()}`);
const page = await browser.newPage({ deviceScaleFactor: 1 });
await page.setContent("<!doctype html><html><body></body></html>");
// conformance.ts `rasterize`: the SVG as an <img>, drawn at its own (whole-pixel) size
await page.evaluate((css) => {
  window.rasterize = async (svg, width, height) => {
    const withFonts = svg.replace(
      /<style class="style-fonts">/,
      `<style class="style-fonts">${css.replace(/[<&]/g, (c) => (c === "<" ? "&lt;" : "&amp;"))}`,
    );
    const url = URL.createObjectURL(new Blob([withFonts], { type: "image/svg+xml" }));
    try {
      const img = new Image();
      img.src = url;
      await img.decode();
      // let web fonts inside the image finish loading
      await new Promise((r) => setTimeout(r, 50));
      const canvas = document.createElement("canvas");
      canvas.width = width;
      canvas.height = height;
      canvas.getContext("2d").drawImage(img, 0, 0);
      return canvas.toDataURL("image/png");
    } finally {
      URL.revokeObjectURL(url);
    }
  };
}, css);

for (const m of manifest) {
  const svg = fs.readFileSync(path.join(dir, "upstream", `${m.name}-${m.step}.svg`), "utf8");
  const png = await page.evaluate(
    ([svg, w, h]) => window.rasterize(svg, w, h),
    [wholePixels(svg, m.width, m.height), m.width, m.height],
  );
  fs.writeFileSync(path.join(dir, "expected", `${m.name}-${m.step}.png`), Buffer.from(png.split(",")[1], "base64"));
  console.log(`${m.name} ${m.step}: ${m.width}x${m.height}`);
}
await browser.close();
