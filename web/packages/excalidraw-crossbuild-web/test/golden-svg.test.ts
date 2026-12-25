// exportSvg through the wasm build against upstream's own exportToSvg output
// (golden/expected/render-*.json). The golden runner (tests/golden.rs) checks
// the core; this checks the same holds through the FFI and WebAssembly.
import { readFileSync, readdirSync } from "node:fs";
import { describe, expect, it, beforeAll } from "vitest";
import { init, ExcalidrawDocument, type TextMeasurer } from "../dist/index.js";

const golden = new URL("../../../../golden/", import.meta.url);

/** Upstream's test-mode metrics: 10px per UTF-16 code unit. */
const mono: TextMeasurer = { lineWidth: (text: string) => text.length * 10 };

/**
 * The SVG without its <metadata> contents (an embedded scene's zlib bytes
 * differ by encoder) and without the `data-id` attributes upstream's test
 * mode adds to each element (production exports have none).
 */
function body(svg: string): string {
  return svg
    .replace(/<metadata>[\s\S]*?<\/metadata>/, "<metadata></metadata>")
    .replace(/ data-id="[^"]*"/g, "");
}

const cases = readdirSync(new URL("cases/", golden))
  .filter((f) => f.startsWith("render-"))
  .map((f) => f.replace(/\.json$/, ""));

describe("exportSvg matches upstream", () => {
  beforeAll(() => init());
  for (const name of cases) {
    const c = JSON.parse(readFileSync(new URL(`cases/${name}.json`, golden), "utf8"));
    const e = JSON.parse(readFileSync(new URL(`expected/${name}.json`, golden), "utf8"));
    c.ops.forEach((op: { config?: object; exportingFrameId?: string }, i: number) => {
      const step = e.steps[i];
      const run = op.exportingFrameId || !step?.svg ? it.skip : it;
      run(`${name} step ${i}`, () => {
        const bytes = new TextEncoder().encode(JSON.stringify(c.input));
        const doc = ExcalidrawDocument.open(bytes.buffer as ArrayBuffer, mono);
        // the harness exports with `skipInliningFonts: true` (generate.test.ts)
        const got = doc.exportSvg(JSON.stringify({ ...op.config, skipInliningFonts: true }));
        expect(body(got)).toBe(body(step.svg));
      });
    });
  }
});
