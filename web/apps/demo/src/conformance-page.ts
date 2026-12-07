// Renders the conformance results, and publishes a summary on
// `window.conformance` for the Playwright tests.
import { MAX_BITMAP_DIFF_PERCENT, MAX_DIFF_PERCENT, RADIUS, runAll, THRESHOLD, type StepResult } from "./conformance";

/**
 * One step's result, in the shape every platform writes for
 * scripts/conformance-report.mjs (Android's RenderComparisonTest too).
 */
export interface Summary {
  name: string;
  step: number;
  config: unknown;
  width: number;
  height: number;
  diffPixels: number;
  diffPercent: number;
  pass: boolean;
  known?: string;
  svgIdentical: boolean;
  svgDiff?: string;
  /** Web only: the bitmap-cached canvas against the direct one (see conformance.ts). */
  bitmapDiffPercent?: number;
}

declare global {
  interface Window {
    conformance?: {
      done: boolean;
      error?: string;
      results: Summary[];
      /** The comparison's rule (see conformance.ts). */
      threshold: number;
      radius: number;
      maxDiffPercent: number;
      maxBitmapDiffPercent: number;
    };
  }
}

const tbody = document.querySelector("#summary tbody")!;
const details = document.querySelector("#details")!;
const status = document.querySelector("#status")!;
window.conformance = {
  done: false,
  results: [],
  threshold: THRESHOLD,
  radius: RADIUS,
  maxDiffPercent: MAX_DIFF_PERCENT,
  maxBitmapDiffPercent: MAX_BITMAP_DIFF_PERCENT,
};

function cell(text: string, cls?: string): HTMLTableCellElement {
  const td = document.createElement("td");
  td.textContent = text;
  if (cls) td.className = cls;
  return td;
}

function figure(caption: string, el: HTMLElement): HTMLElement {
  const f = document.createElement("figure");
  const c = document.createElement("figcaption");
  c.textContent = caption;
  f.append(el, c);
  return f;
}

function show(r: StepResult): void {
  const id = `${r.name}-${r.step}`;
  const tr = document.createElement("tr");
  const link = document.createElement("a");
  link.href = `#${id}`;
  link.textContent = r.name;
  const first = document.createElement("td");
  first.append(link);
  const verdict = r.pass ? "ok" : r.known ? `known: ${r.known}` : "MISMATCH";
  tr.append(
    first,
    cell(String(r.step)),
    cell(r.config ? JSON.stringify(r.config) : ""),
    cell(r.svgIdentical ? "identical" : "differs", r.svgIdentical ? "ok" : "bad"),
    cell(`${r.width}×${r.height}`),
    cell(`${r.diffPixels} (${r.diffPercent.toFixed(3)} %)`),
    cell(verdict, r.pass ? "ok" : r.known ? "known" : "bad"),
    cell(
      `${r.bitmapDiffPercent.toFixed(3)} %`,
      r.bitmapDiffPercent <= MAX_BITMAP_DIFF_PERCENT ? "ok" : "bad",
    ),
  );
  tbody.append(tr);

  const h = document.createElement("h3");
  h.id = id;
  h.textContent = `${r.name}, step ${r.step}`;
  const row = document.createElement("div");
  row.className = "row";
  row.append(
    figure("upstream exportToSvg, drawn by this browser", r.upstream),
    figure("ours: display list on a canvas (wasm)", r.ours),
    figure("differing pixels in red", r.diff),
  );
  const small = figure(`bitmap cache against ours: ${r.bitmapDiffPercent.toFixed(3)} %`, r.bitmapDiff);
  small.className = "small";
  row.append(small);
  details.append(h, row);
  if (r.svgDiff) {
    const p = document.createElement("pre");
    p.textContent = `SVG differs ${r.svgDiff}`;
    details.append(p);
  }
  window.conformance!.results.push({
    name: r.name,
    step: r.step,
    config: r.config,
    width: r.width,
    height: r.height,
    diffPixels: r.diffPixels,
    diffPercent: r.diffPercent,
    pass: r.pass,
    known: r.known,
    svgIdentical: r.svgIdentical,
    svgDiff: r.svgDiff,
    bitmapDiffPercent: r.bitmapDiffPercent,
  });
}

runAll((results) => results.forEach(show))
  .then((all) => {
    const svg = all.filter((r) => r.svgIdentical).length;
    const pixels = all.filter((r) => r.pass).length;
    const known = all.filter((r) => !r.pass && r.known).length;
    status.textContent =
      `${all.length} steps in ${navigator.userAgent.match(/(Firefox|Chrome|Version)\/[\d.]+/)?.[0] ?? "this browser"}: ` +
      `SVG identical in ${svg}, canvas within tolerance in ${pixels}` +
      (known ? `, ${known} known differences` : "") + ".";
    window.conformance!.done = true;
  })
  .catch((e: unknown) => {
    status.textContent = `Failed: ${e}`;
    window.conformance!.error = String(e);
    window.conformance!.done = true;
  });
