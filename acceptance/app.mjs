// Acceptance, check 2: the real excalidraw-app (golden/upstream, pinned
// commit, served locally by acceptance/run.sh) driven with Playwright.
//
//   node acceptance/app.mjs corpus   <app-url> <corpus-dir> <out-dir>
//   node acceptance/app.mjs draw     <app-url> <out-dir>
//   node acceptance/app.mjs reopen   <app-url> <out-dir> <file>...
//
// corpus: every corpus file is opened the way a user opens a file (Ctrl+O,
//   file chooser). We assert no console errors, take a screenshot, read the
//   scene back from the app (window.h, the app's dev/test hook) and diff it
//   against the file, and export the scene to SVG in the browser with the
//   app's own exportScene, compared with our export_svg output.
// draw: editing sessions with mouse and keyboard; the app's own save
//   (Ctrl+S, which downloads the .excalidraw) writes <out>/app-made/*.
// reopen: open files (e.g. those our library edited) in the app, as corpus.
//
// Network requests that leave the local server are blocked and reported.
// Results go to <out-dir>/app-results.json (corpus/reopen) and
// <out-dir>/app-made/sessions.json (draw); screenshots to <out-dir>/screens.

import fs from "fs";
import os from "os";
import path from "path";
import { createRequire } from "module";
import { fileURLToPath } from "url";

const ACC = path.dirname(fileURLToPath(import.meta.url));
const UPSTREAM = path.join(ACC, "..", "golden", "upstream");
const require = createRequire(path.join(UPSTREAM, "package.json"));
const { chromium } = require("playwright");
const lz = require(
  path.join(UPSTREAM, "node_modules/.pnpm/lz-string@1.5.0/node_modules/lz-string"),
);

const [mode, APP, ...rest] = process.argv.slice(2);

function newestChromium() {
  if (process.env.CHROMIUM_PATH) {
    return process.env.CHROMIUM_PATH;
  }
  const root = path.join(os.homedir(), ".cache/ms-playwright");
  const dirs = fs
    .readdirSync(root)
    .filter((d) => /^chromium-\d+$/.test(d))
    .sort((a, b) => Number(b.split("-")[1]) - Number(a.split("-")[1]));
  for (const d of dirs) {
    for (const rel of ["chrome-linux64/chrome", "chrome-linux/chrome"]) {
      const p = path.join(root, d, rel);
      if (fs.existsSync(p)) {
        return p;
      }
    }
  }
  return undefined;
}

// --- diffing ----------------------------------------------------------------

const diffValues = (p, a, b, out) => {
  if (a === b) {
    return;
  }
  if (
    a &&
    b &&
    typeof a === "object" &&
    typeof b === "object" &&
    Array.isArray(a) === Array.isArray(b) &&
    (!Array.isArray(a) || a.length === b.length)
  ) {
    for (const k of [...new Set([...Object.keys(a), ...Object.keys(b)])].sort()) {
      diffValues(Array.isArray(a) ? `${p}[${k}]` : `${p}.${k}`, a[k], b[k], out);
    }
    return;
  }
  out.push({ path: p, file: a, app: b });
};

const diffElements = (fileEls, appEls) => {
  const diffs = [];
  const a = fileEls.map((e) => e.id);
  const b = appEls.map((e) => e.id);
  if (JSON.stringify(a) !== JSON.stringify(b)) {
    diffs.push({ id: "*", type: "*", path: "(element ids/order)", file: a, app: b });
  }
  const byId = new Map(appEls.map((e) => [e.id, e]));
  for (const e of fileEls) {
    const t = byId.get(e.id);
    if (!t) {
      continue;
    }
    const out = [];
    diffValues("", e, t, out);
    for (const d of out) {
      diffs.push({
        id: e.id,
        type: e.type,
        ...d,
        path: d.path.slice(1),
        ...(e.isDeleted ? { deleted: true } : {}),
      });
    }
  }
  return diffs;
};

// Differences that are legitimate normalizations: see acceptance/README.md.
const KNOWN = [
  {
    why: "restore: boundElements null -> []",
    test: (d) =>
      d.path === "boundElements" && d.file === null && JSON.stringify(d.app) === "[]",
  },
  {
    why: "restore deletes the Obsidian plugin's rawText",
    test: (d, file) => file.endsWith(".md") && d.path === "rawText" && d.app === undefined,
  },
  {
    why: "restore repairs tombstones' boundElements",
    test: (d) => d.deleted && d.path === "boundElements",
  },
  {
    why: "restore migrates the legacy arrowhead name",
    test: (d) => /Arrowhead$/.test(d.path) && d.file === "dot" && d.app === "circle",
  },
];

const classify = (d, file) => KNOWN.find((k) => k.test(d, file))?.why ?? null;

// --- scene extraction ---------------------------------------------------------

/** The scene JSON in a file, as the file states it. */
function sceneOf(file) {
  const bytes = fs.readFileSync(file);
  if (file.endsWith(".md")) {
    const md = bytes.toString("utf8");
    const drawing = md.slice(md.lastIndexOf("# Drawing"));
    const m = /```(compressed-json|json)\n([\s\S]*?)\n```/.exec(drawing);
    const text =
      m[1] === "json" ? m[2] : lz.decompressFromBase64(m[2].replace(/\s/g, ""));
    return { scene: JSON.parse(text), openAs: Buffer.from(text), name: path.basename(file, ".md") };
  }
  if (file.endsWith(".svg")) {
    const svg = bytes.toString("utf8");
    const m = /<!-- payload-start -->\s*(.+?)\s*<!-- payload-end -->/s.exec(svg);
    const payload = JSON.parse(Buffer.from(m[1], "base64").toString("latin1"));
    return { scene: decodePayload(payload), openAs: bytes, name: path.basename(file) };
  }
  if (file.endsWith(".png")) {
    return { scene: sceneOfPng(bytes), openAs: bytes, name: path.basename(file) };
  }
  return { scene: JSON.parse(bytes.toString("utf8")), openAs: bytes, name: path.basename(file) };
}

function decodePayload(payload) {
  // { version, encoding: "bstring", compressed, encoded }
  const zlib = require("zlib");
  const bytes = Buffer.from(payload.encoded, "latin1");
  const text = payload.compressed ? zlib.inflateSync(bytes).toString("utf8") : bytes.toString("utf8");
  return JSON.parse(text);
}

function sceneOfPng(bytes) {
  let off = 8;
  while (off < bytes.length) {
    const len = bytes.readUInt32BE(off);
    const type = bytes.toString("latin1", off + 4, off + 8);
    if (type === "tEXt") {
      const data = bytes.subarray(off + 8, off + 8 + len);
      const nul = data.indexOf(0);
      if (data.toString("latin1", 0, nul) === "application/vnd.excalidraw+json") {
        return decodePayload(JSON.parse(data.toString("latin1", nul + 1)));
      }
    }
    off += 12 + len;
  }
  throw new Error("no scene in PNG");
}

// --- browser ----------------------------------------------------------------

const IGNORED_CONSOLE = [
  /^\[vite\]/,
  /Download the React DevTools/,
];

async function launch() {
  return chromium.launch({ executablePath: newestChromium() });
}

/** A fresh profile with the app loaded and the editor ready. */
async function openApp(browser, record, contextOptions = {}) {
  const context = await browser.newContext({
    viewport: { width: 1400, height: 900 },
    ...contextOptions,
    acceptDownloads: true,
  });
  // no File System Access API: the app falls back to <input type=file> and
  // <a download>, which Playwright can drive (browser-fs-access legacy path)
  await context.addInitScript(() => {
    delete window.showOpenFilePicker;
    delete window.showSaveFilePicker;
  });
  record.console = [];
  record.blockedRequests = [];
  const origin = new URL(APP).origin;
  await context.route(
    (url) => url.origin !== origin,
    (route) => {
      record.blockedRequests.push(route.request().url().slice(0, 160));
      route.abort();
    },
  );
  const page = await context.newPage();
  page.on("console", (m) => {
    if (["error", "warning"].includes(m.type())) {
      const text = m.text();
      if (!IGNORED_CONSOLE.some((r) => r.test(text))) {
        record.console.push(`${m.type()}: ${text.slice(0, 300)}`);
      }
    }
  });
  page.on("pageerror", (e) => record.console.push(`pageerror: ${e.message}`));
  // intercept file choosers from the start (a listener added only when the
  // dialog is about to open can miss it)
  page.on("filechooser", (chooser) => page.__onChooser?.(chooser));
  await page.goto(APP);
  await page.waitForFunction(() => window.h && window.h.app, null, { timeout: 120000 });
  // vite-plugin-checker's badge is dev-server UI, not the app
  await page.addStyleTag({ content: "vite-plugin-checker-error-overlay{display:none!important}" });
  return { context, page };
}

async function settle(page) {
  await page.evaluate(() => document.fonts.ready);
  await page.waitForTimeout(1200);
  await page.evaluate(() => document.fonts.ready);
  await page.waitForTimeout(300);
}

async function readScene(page) {
  return page.evaluate(() =>
    JSON.parse(
      JSON.stringify({
        elements: window.h.elements,
        appState: {
          viewBackgroundColor: window.h.state.viewBackgroundColor,
          gridSize: window.h.state.gridSize,
          gridStep: window.h.state.gridStep,
          gridModeEnabled: window.h.state.gridModeEnabled,
          lockedMultiSelections: window.h.state.lockedMultiSelections,
          errorMessage: window.h.state.errorMessage,
          openDialog: window.h.state.openDialog,
        },
        files: Object.keys(window.h.app.files),
      }),
    ),
  );
}

async function openFile(page, name, buffer) {
  const chosen = new Promise((resolve, reject) => {
    page.__onChooser = resolve;
    setTimeout(() => reject(new Error("no file chooser after Ctrl+O")), 15000);
  });
  await page.keyboard.press("Control+o");
  const chooser = await chosen;
  // the MIME type a browser gives a file picked from disk (upstream decides
  // PNG/SVG by blob.type)
  const mimeType = name.endsWith(".png")
    ? "image/png"
    : name.endsWith(".svg")
      ? "image/svg+xml"
      : "";
  await chooser.setFiles({ name, mimeType, buffer });
  await page
    .waitForFunction(() => window.h.elements.length > 0, null, { timeout: 15000 })
    .catch(() => {});
  await settle(page);
}

async function screenshot(page, out, name) {
  // zoom to fit, as a user would after opening
  await page.keyboard.press("Shift+1");
  await page.waitForTimeout(400);
  fs.mkdirSync(path.join(out, "screens"), { recursive: true });
  const file = path.join(out, "screens", `${name}.png`);
  await page.screenshot({ path: file });
  return path.relative(out, file);
}

/**
 * Re-measure every text element with the app's own measureText (real fonts,
 * this browser) and re-wrap every label with its wrapText: what the app
 * computes the next time the user edits it. Our stored width/text should agree.
 */
async function textCheck(page) {
  return page.evaluate(async (root) => {
    const tm = await import(`/@fs${root}/packages/element/src/textMeasurements.ts`);
    const tw = await import(`/@fs${root}/packages/element/src/textWrapping.ts`);
    const te = await import(`/@fs${root}/packages/element/src/textElement.ts`);
    const { getFontString } = await import(`/@fs${root}/packages/common/src/utils.ts`);
    const els = window.h.elements.filter((e) => !e.isDeleted);
    const byId = new Map(els.map((e) => [e.id, e]));
    const out = [];
    for (const el of els) {
      if (el.type !== "text") {
        continue;
      }
      const font = getFontString(el);
      await document.fonts.load(font, el.text);
      const container = el.containerId ? byId.get(el.containerId) : null;
      if (container) {
        const wrapped = tw.wrapText(
          el.originalText,
          font,
          te.getBoundTextMaxWidth(container, el),
        );
        if (wrapped !== el.text) {
          out.push({ id: el.id, check: "wrap", font, stored: el.text, app: wrapped });
        }
      }
      if (container || el.autoResize) {
        const { width } = tm.measureText(el.text, font, el.lineHeight);
        if (width !== el.width) {
          out.push({ id: el.id, check: "width", font, text: el.text, stored: el.width, app: width });
        }
      }
    }
    return out;
  }, UPSTREAM);
}

/** The app's own exportScene on the file's scene, in this browser. */
async function browserExport(page, sceneJson, config) {
  return page.evaluate(
    async ({ sceneJson, config, root }) => {
      const { exportScene, serializeSvg } = await import(
        `/@fs${root}/packages/excalidraw/scene/export.ts`
      );
      const { loadFromBlob } = await import(`/@fs${root}/packages/excalidraw/data/blob.ts`);
      const loaded = await loadFromBlob(
        new File([sceneJson], "scene.excalidraw", { type: "application/vnd.excalidraw+json" }),
        null,
        null,
      );
      const svg = await exportScene({
        type: "svg",
        data: { elements: loaded.elements, appState: loaded.appState, files: loaded.files },
        config: { ...config, skipInliningFonts: true },
      });
      return serializeSvg(svg);
    },
    { sceneJson, config, root: UPSTREAM },
  );
}

const stripPayload = (svg) =>
  svg.replace(/<!-- payload-start -->[\s\S]*?<!-- payload-end -->/, "(payload)");

const firstDifference = (a, b) => {
  let i = 0;
  while (i < a.length && a[i] === b[i]) {
    i++;
  }
  return { at: i, ours: a.slice(Math.max(0, i - 60), i + 140), app: b.slice(Math.max(0, i - 60), i + 140) };
};

async function checkFile(browser, file, out, extra = {}) {
  const record = { file: path.basename(file), ...extra };
  const { scene, openAs, name } = sceneOf(file);
  const { context, page } = await openApp(browser, record);
  try {
    await openFile(page, name, openAs);
    const back = await readScene(page);
    record.elementCount = { file: scene.elements.length, app: back.elements.length };
    record.diffs = diffElements(scene.elements, back.elements).map((d) => ({
      ...d,
      known: classify(d, file),
    }));
    record.appState = back.appState;
    record.textCheck = await textCheck(page);
    record.screenshot = await screenshot(page, out, path.basename(file));
  } catch (e) {
    record.error = String(e?.message ?? e);
  } finally {
    await context.close();
  }
  return record;
}

// --- modes --------------------------------------------------------------------

async function corpusMode(corpus, out) {
  const manifest = JSON.parse(fs.readFileSync(path.join(corpus, "manifest.json"), "utf8"));
  const browser = await launch();
  const results = { files: [], exports: [] };
  for (const entry of manifest) {
    for (const f of entry.files) {
      const r = await checkFile(browser, path.join(corpus, f), out);
      results.files.push(r);
      console.log(
        `${f}: ${r.error ?? "ok"}, console ${r.console.length}, diffs ${r.diffs?.filter((d) => !d.known).length ?? "?"} (+${r.diffs?.filter((d) => d.known).length ?? 0} known), text re-measure ${r.textCheck?.length ?? "?"}`,
      );
    }
    // exportScene in a real browser (real fonts) vs our export_svg
    const rec = {};
    // export_svg dates sticky notes in UTC (the FFI has no time zone)
    const { context, page } = await openApp(browser, rec, { timezoneId: "UTC" });
    const sceneJson = fs.readFileSync(path.join(corpus, `${entry.name}.excalidraw`), "utf8");
    for (const exp of entry.exports) {
      const r = { file: exp.file, config: exp.config };
      try {
        const theirs = stripPayload(
          (await browserExport(page, sceneJson, exp.config)).replace(/ data-id="[^"]*"/g, ""),
        );
        const ours = stripPayload(fs.readFileSync(path.join(corpus, exp.file), "utf8"));
        r.identical = theirs === ours;
        if (!r.identical) {
          r.firstDifference = firstDifference(ours, theirs);
          fs.mkdirSync(path.join(out, "app-svg"), { recursive: true });
          fs.writeFileSync(path.join(out, "app-svg", exp.file), theirs);
        }
      } catch (e) {
        r.error = String(e?.message ?? e);
      }
      results.exports.push(r);
      console.log(`export ${exp.file}: ${r.error ?? (r.identical ? "identical" : "differs")}`);
    }
    results.exports.at(-1).console = rec.console;
    await context.close();
  }
  await browser.close();
  fs.writeFileSync(path.join(out, "app-results.json"), `${JSON.stringify(results, null, 2)}\n`);
  process.exitCode = failed(results) ? 1 : 0;
}

async function reopenMode(out, files) {
  const browser = await launch();
  fs.mkdirSync(out, { recursive: true });
  const resultsFile = path.join(out, "app-reopen-results.json");
  const results = { files: [] };
  for (const f of files) {
    const r = await checkFile(browser, f, out);
    results.files.push(r);
    console.log(
      `${path.basename(f)}: ${r.error ?? "ok"}, console ${r.console.length}, diffs ${r.diffs?.filter((d) => !d.known).length ?? "?"} (+${r.diffs?.filter((d) => d.known).length ?? 0} known), text re-measure ${r.textCheck?.length ?? "?"}`,
    );
  }
  await browser.close();
  fs.writeFileSync(resultsFile, `${JSON.stringify(results, null, 2)}\n`);
  process.exitCode = failed(results) ? 1 : 0;
}

// Editing sessions in the app, with mouse and keyboard only.

async function drag(page, [x1, y1], [x2, y2], steps = 12) {
  await page.mouse.move(x1, y1);
  await page.mouse.down();
  await page.mouse.move(x2, y2, { steps });
  await page.mouse.up();
  await page.waitForTimeout(150);
}

async function typeLabel(page, text) {
  // Enter on a selected container starts editing its label
  await page.keyboard.press("Enter");
  await page.waitForTimeout(200);
  await page.keyboard.type(text, { delay: 15 });
  await page.keyboard.press("Escape");
  await page.waitForTimeout(200);
}

async function tool(page, key) {
  await page.keyboard.press("Escape");
  await page.keyboard.press(key);
  await page.waitForTimeout(100);
}

async function save(page, out, name) {
  const [download] = await Promise.all([
    page.waitForEvent("download"),
    page.keyboard.press("Control+s"),
  ]);
  const file = path.join(out, "app-made", `${name}.excalidraw`);
  await download.saveAs(file);
  return file;
}

const SESSIONS = {
  // shapes with labels, a bound arrow, free text
  async "app-shapes"(page) {
    await tool(page, "r");
    await drag(page, [300, 250], [480, 340]);
    await typeLabel(page, "Drawn in the app");
    await tool(page, "o");
    await drag(page, [700, 230], [880, 350]);
    await typeLabel(page, "Ellipse label that is rather long");
    await tool(page, "a");
    await drag(page, [400, 300], [790, 290], 20);
    await tool(page, "t");
    await page.mouse.click(320, 480);
    await page.waitForTimeout(200);
    await page.keyboard.type("Free text\nsecond line", { delay: 15 });
    await page.keyboard.press("Escape");
    await tool(page, "d");
    await drag(page, [520, 520], [660, 640]);
    await typeLabel(page, "Ok?");
  },
  // a frame, a shape dragged into it, a line and freedraw
  async "app-frame"(page) {
    await tool(page, "f");
    await drag(page, [250, 200], [650, 520]);
    await tool(page, "r");
    await drag(page, [800, 300], [920, 380]);
    await typeLabel(page, "Move me");
    await tool(page, "v");
    // drag the labelled rectangle into the frame
    await drag(page, [860, 305], [450, 330], 25);
    await tool(page, "l");
    await page.mouse.click(300, 600);
    await page.mouse.click(420, 680);
    await page.mouse.click(560, 610);
    await page.keyboard.press("Enter");
    await tool(page, "p");
    await page.mouse.move(700, 600);
    await page.mouse.down();
    for (let i = 0; i <= 30; i++) {
      await page.mouse.move(700 + i * 6, 600 + Math.sin(i / 3) * 30);
    }
    await page.mouse.up();
    await tool(page, "o");
    await drag(page, [300, 260], [380, 320]); // ellipse drawn inside the frame
  },
  // arrows between shapes, then moving a shape so the arrows follow
  async "app-arrows"(page) {
    await tool(page, "r");
    await drag(page, [250, 250], [400, 330]);
    await typeLabel(page, "A");
    await tool(page, "r");
    await drag(page, [700, 250], [850, 330]);
    await typeLabel(page, "B");
    await tool(page, "r");
    await drag(page, [470, 520], [620, 600]);
    await typeLabel(page, "C");
    await tool(page, "a");
    await drag(page, [325, 290], [775, 290], 20);
    await tool(page, "a");
    await drag(page, [775, 300], [545, 560], 20);
    await tool(page, "v");
    await drag(page, [500, 525], [500, 650], 15); // move C down
  },
};

async function drawMode(out) {
  fs.mkdirSync(path.join(out, "app-made"), { recursive: true });
  const browser = await launch();
  const results = [];
  for (const [name, run] of Object.entries(SESSIONS)) {
    const record = { name };
    const { context, page } = await openApp(browser, record);
    try {
      await run(page);
      await settle(page);
      record.screenshot = await screenshot(page, out, `${name}.drawn`);
      record.file = path.relative(out, await save(page, out, name));
      const scene = JSON.parse(fs.readFileSync(path.join(out, record.file), "utf8"));
      record.elementTypes = scene.elements.map((e) => e.type);
    } catch (e) {
      record.error = String(e?.stack ?? e);
    } finally {
      await context.close();
    }
    results.push(record);
    if (record.error || record.console.length) {
      process.exitCode = 1;
    }
    console.log(
      `${name}: ${record.error ?? record.file} ${JSON.stringify(record.elementTypes)}, console ${record.console.length}`,
    );
  }
  await browser.close();
  fs.writeFileSync(
    path.join(out, "app-made", "sessions.json"),
    `${JSON.stringify(results, null, 2)}\n`,
  );
}

/** Exit status: 1 if a file failed to open, logged to the console, changed
 * in a way not listed in KNOWN, or the browser export differs. */
function failed(results) {
  return (
    results.files.some(
      (r) => r.error || r.console?.length || r.diffs?.some((d) => !d.known),
    ) || (results.exports ?? []).some((e) => e.error || !e.identical)
  );
}

if (mode === "corpus") {
  await corpusMode(path.resolve(rest[0]), path.resolve(rest[1]));
} else if (mode === "draw") {
  await drawMode(path.resolve(rest[0]));
} else if (mode === "reopen") {
  await reopenMode(path.resolve(rest[0]), rest.slice(1).map((f) => path.resolve(f)));
} else {
  console.error("usage: app.mjs corpus|draw|reopen <app-url> ...");
  process.exit(2);
}
