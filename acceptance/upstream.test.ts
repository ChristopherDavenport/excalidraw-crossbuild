/**
 * Acceptance, direction "our output -> upstream": every file the corpus
 * generator wrote (acceptance/corpus-gen) is opened with upstream's own
 * loader and exported with upstream's own SVG export.
 *
 * acceptance/run-upstream.sh copies this file to
 * golden/upstream/packages/excalidraw/tests/acceptance-harness/ and runs it
 * with upstream's vitest config (jsdom, vitest-canvas-mock, isTestEnv()), the
 * same environment as golden/generate.test.ts. Edit the copy in acceptance/.
 *
 * For every file:
 *  (a) `loadFromBlob(file, null, null)` (what excalidraw.com runs when a file
 *      is opened or dropped) resolves, and logs no console errors/warnings;
 *  (b) restore is a no-op: every element field upstream's restore produced
 *      equals the one we wrote, and so do the exported appState keys and
 *      the files;
 *  (c) `exportScene({type: "svg"})` of the loaded scene with the config we
 *      used equals our `export_svg` output byte for byte (fonts not inlined,
 *      as in the golden render ops; the embedded scene is compared as JSON).
 *
 * `.excalidraw.md` files are not something upstream opens: their scene is
 * pulled out with a minimal extraction (the `## Drawing` JSON block,
 * lz-string for `compressed-json`), no Obsidian plugin code.
 *
 * Results: $ACCEPTANCE_OUT/upstream-results.json.
 */
import fs from "fs";
import path from "path";

import { cleanAppStateForExport } from "../../appState";
import { loadFromBlob } from "../../data/blob";
import { decodeSvgBase64Payload } from "../../data/encode";
import { exportScene, serializeSvg } from "../../scene/export";

const CORPUS = process.env.ACCEPTANCE_CORPUS!;
const OUT = process.env.ACCEPTANCE_OUT!;
const UPSTREAM = process.env.ACCEPTANCE_UPSTREAM!;

type Diff = {
  deleted?: boolean;
  file: string;
  id: string;
  type: string;
  path: string;
  ours: unknown;
  upstream: unknown;
};

type Manifest = {
  name: string;
  files: string[];
  exports: { file: string; config: Record<string, unknown> }[];
}[];

const show = (v: unknown) =>
  v === undefined ? "(absent)" : JSON.stringify(v)?.slice(0, 200);

const diffValues = (
  p: string,
  a: any,
  b: any,
  out: { path: string; ours: unknown; upstream: unknown }[],
) => {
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
    const keys = [...new Set([...Object.keys(a), ...Object.keys(b)])].sort();
    for (const k of keys) {
      diffValues(Array.isArray(a) ? `${p}[${k}]` : `${p}.${k}`, a[k], b[k], out);
    }
    return;
  }
  out.push({ path: p, ours: a, upstream: b });
};

const diffElements = (file: string, ours: any[], theirs: any[]): Diff[] => {
  const diffs: Diff[] = [];
  const oursIds = ours.map((e) => e.id);
  const theirIds = theirs.map((e) => e.id);
  if (JSON.stringify(oursIds) !== JSON.stringify(theirIds)) {
    diffs.push({
      file,
      id: "*",
      type: "*",
      path: "(element ids/order)",
      ours: oursIds,
      upstream: theirIds,
    });
  }
  const byId = new Map(theirs.map((e) => [e.id, e]));
  for (const e of ours) {
    const t = byId.get(e.id);
    if (!t) {
      continue;
    }
    const out: { path: string; ours: unknown; upstream: unknown }[] = [];
    diffValues("", e, t, out);
    for (const d of out) {
      diffs.push({
        file,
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

const extractObsidianScene = async (md: string): Promise<string> => {
  // the drawing is the last ```json / ```compressed-json block after "# Drawing"
  const drawing = md.slice(md.lastIndexOf("# Drawing"));
  const m = /```(compressed-json|json)\n([\s\S]*?)\n```/.exec(drawing);
  if (!m) {
    throw new Error("no drawing block in .excalidraw.md");
  }
  if (m[1] === "json") {
    return m[2];
  }
  const lz: any = await import(
    path.join(
      UPSTREAM,
      "node_modules/.pnpm/lz-string@1.5.0/node_modules/lz-string/libs/lz-string.js",
    )
  );
  const text = (lz.default ?? lz).decompressFromBase64(m[2].replace(/\s/g, ""));
  if (!text) {
    throw new Error("compressed-json block does not decompress");
  }
  return text;
};

const MIME: Record<string, string> = {
  ".excalidraw": "application/vnd.excalidraw+json",
  ".svg": "image/svg+xml",
  ".png": "image/png",
  ".md": "application/vnd.excalidraw+json",
};

/** The scene JSON as we wrote it, and the blob upstream is handed. */
const readFile = async (file: string) => {
  const full = path.join(CORPUS, file);
  const bytes = fs.readFileSync(full);
  const ext = path.extname(file);
  if (ext === ".md") {
    const json = await extractObsidianScene(bytes.toString("utf8"));
    return {
      ours: JSON.parse(json),
      blob: new File([json], file.replace(/\.md$/, ""), { type: MIME[ext] }),
    };
  }
  let ours: any;
  if (ext === ".excalidraw") {
    ours = JSON.parse(bytes.toString("utf8"));
  } else if (ext === ".svg") {
    ours = JSON.parse(
      decodeSvgBase64Payload({ svg: bytes.toString("utf8") }),
    );
  } else {
    ours = null; // PNG: compared against the .excalidraw it embeds
  }
  return {
    ours,
    blob: new File([new Uint8Array(bytes)], file, { type: MIME[ext] }),
  };
};

const metadataPayload = (svg: string) => {
  const m = /<metadata>([\s\S]*?)<\/metadata>/.exec(svg);
  if (!m || !m[1].includes("payload-start")) {
    return { svg, payload: null };
  }
  const payload = JSON.parse(decodeSvgBase64Payload({ svg }));
  return { svg: svg.replace(m[1], "(payload)"), payload };
};

const firstDifference = (a: string, b: string) => {
  let i = 0;
  while (i < a.length && a[i] === b[i]) {
    i++;
  }
  return {
    at: i,
    ours: a.slice(Math.max(0, i - 80), i + 160),
    upstream: b.slice(Math.max(0, i - 80), i + 160),
  };
};

/**
 * Restore differences that are legitimate normalizations: upstream's own
 * files change the same way when upstream re-opens them. Each was checked
 * against upstream's code (see acceptance/README.md, "Known differences").
 */
const KNOWN: { why: string; test: (d: Diff) => boolean }[] = [
  {
    why: "new elements have boundElements: null (upstream newElement too); restore writes [] (restore.ts restoreElementWithProperties: `boundElements ?? []`)",
    test: (d) =>
      d.path === "boundElements" &&
      d.ours === null &&
      JSON.stringify(d.upstream) === "[]",
  },
  {
    why: "the Obsidian plugin's scene JSON carries rawText on text elements; upstream restore deletes it (restore.ts `delete element.rawText`)",
    test: (d) =>
      d.file.endsWith(".md") && d.path === "rawText" && d.upstream === undefined,
  },
  {
    why: "tombstones: the .excalidraw.md keeps deleted elements, and upstream's restore repairs deleted containers' boundElements (drops their deleted labels); invisible in the app",
    test: (d) => d.deleted === true && d.path === "boundElements",
  },
  {
    why: "the corpus creates an arrow with the legacy arrowhead name \"dot\"; create_element passes it through like upstream newArrowElement, restore migrates it to \"circle\"",
    test: (d) =>
      /Arrowhead$/.test(d.path) && d.ours === "dot" && d.upstream === "circle",
  },
];

const classify = (d: Diff) => KNOWN.find((k) => k.test(d))?.why ?? null;

/** Test-mode only (`isTestEnv()`): production SVGs carry no data-id. */
const stripTestIds = (svg: string) => svg.replace(/ data-id="[^"]*"/g, "");

const results: any = { files: [], exports: [] };

const withConsoleCapture = async <T>(fn: () => Promise<T>) => {
  const logged: string[] = [];
  const origError = console.error;
  const origWarn = console.warn;
  console.error = (...args: any[]) => logged.push(`error: ${args.join(" ")}`);
  console.warn = (...args: any[]) => logged.push(`warn: ${args.join(" ")}`);
  try {
    return { value: await fn(), logged };
  } finally {
    console.error = origError;
    console.warn = origWarn;
  }
};

const manifest: Manifest = JSON.parse(
  fs.readFileSync(path.join(CORPUS, "manifest.json"), "utf8"),
);

describe("acceptance: our files in upstream", () => {
  afterAll(() => {
    fs.mkdirSync(OUT, { recursive: true });
    fs.writeFileSync(
      path.join(OUT, "upstream-results.json"),
      `${JSON.stringify(results, null, 2)}\n`,
    );
  });

  for (const entry of manifest) {
    for (const file of entry.files) {
      it(`load ${file}`, async () => {
        const { ours: oursRaw, blob } = await readFile(file);
        const ours =
          oursRaw ??
          JSON.parse(
            fs.readFileSync(path.join(CORPUS, `${entry.name}.excalidraw`), "utf8"),
          );
        const record: any = { file, scene: entry.name };
        results.files.push(record);
        let loaded: any;
        const { logged, value } = await withConsoleCapture(async () => {
          try {
            return await loadFromBlob(blob, null, null);
          } catch (error: any) {
            record.error = String(error?.message ?? error);
            return null;
          }
        });
        loaded = value;
        record.console = logged;
        if (!loaded) {
          throw new Error(`loadFromBlob failed: ${record.error}`);
        }
        const theirs = JSON.parse(JSON.stringify(loaded.elements));
        record.elementDiffs = diffElements(file, ours.elements, theirs).map(
          (d) => ({ ...d, known: classify(d) }),
        );
        const appStateOut: any[] = [];
        const exported = JSON.parse(
          JSON.stringify(cleanAppStateForExport(loaded.appState)),
        );
        for (const k of Object.keys(ours.appState ?? {})) {
          diffValues(`appState.${k}`, ours.appState[k], exported[k], appStateOut);
        }
        diffValues("files", ours.files ?? {}, loaded.files ?? {}, appStateOut);
        record.sceneDiffs = appStateOut;
        expect(logged).toEqual([]);
        expect(
          record.elementDiffs.filter((d: any) => !d.known).concat(appStateOut),
        ).toEqual([]);
      });
    }

    for (const exp of entry.exports) {
      it(`export ${exp.file}`, async () => {
        const record: any = { file: exp.file, config: exp.config };
        results.exports.push(record);
        const scene = JSON.parse(
          fs.readFileSync(path.join(CORPUS, `${entry.name}.excalidraw`), "utf8"),
        );
        const loaded = await loadFromBlob(
          new File([JSON.stringify(scene)], `${entry.name}.excalidraw`, {
            type: MIME[".excalidraw"],
          }),
          null,
          null,
        );
        const svg = await exportScene({
          type: "svg",
          data: {
            elements: loaded.elements as any,
            appState: loaded.appState as any,
            files: loaded.files,
          },
          config: { ...exp.config, skipInliningFonts: true } as any,
        });
        const theirs = metadataPayload(stripTestIds(serializeSvg(svg)));
        const ours = metadataPayload(
          fs.readFileSync(path.join(CORPUS, exp.file), "utf8"),
        );
        record.identical = theirs.svg === ours.svg;
        if (!record.identical) {
          record.firstDifference = firstDifference(ours.svg, theirs.svg);
          fs.mkdirSync(path.join(OUT, "upstream-svg"), { recursive: true });
          fs.writeFileSync(path.join(OUT, "upstream-svg", exp.file), theirs.svg);
        }
        if (theirs.payload || ours.payload) {
          const out: any[] = [];
          // jsdom's origin vs the scene's own source
          const strip = (p: any) => p && { ...p, source: undefined };
          diffValues("payload", strip(ours.payload), strip(theirs.payload), out);
          record.payloadDiffs = out;
        }
        expect(record.identical).toBe(true);
        expect(record.payloadDiffs ?? []).toEqual([]);
      });
    }
  }
});
