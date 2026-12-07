// Timing on a large scene (perf.html), the web counterpart of Android's
// PerfTest. Opt-in, as timing is slow and machine-dependent:
//
//     PERF=1 pnpm exec playwright test perf
//
// Prints a table per browser and writes perf-results/<browser>.json.
import { expect, test } from "@playwright/test";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import type { PerfReport } from "../src/perf-page";

const outDir = path.join(path.dirname(fileURLToPath(import.meta.url)), "..", "perf-results");

test.skip(process.env.PERF !== "1", "timing runs only with PERF=1");

test("timing on a 2,000-element scene", async ({ page }, info) => {
  test.setTimeout(600_000);
  const errors: string[] = [];
  page.on("pageerror", (e) => errors.push(e.message));
  await page.goto("/perf.html");
  await page.waitForFunction(() => window.perfDone, undefined, { timeout: 590_000, polling: 1000 });
  const report = (await page.evaluate(() => window.perfResults)) as PerfReport;
  expect(report.error, "the page ran").toBeUndefined();
  expect(errors).toEqual([]);

  const project = info.project.name;
  console.log(`\n${project} (${report.userAgent}):\n${report.text}`);
  fs.mkdirSync(outDir, { recursive: true });
  fs.writeFileSync(path.join(outDir, `${project}.json`), JSON.stringify({ browser: project, ...report }, null, 2) + "\n");
  await info.attach(`perf-${project}.txt`, { body: report.text, contentType: "text/plain" });

  expect(report.displayItems).toBe(report.elements);
  expect(report.pathCommands).toBeGreaterThan(0);
  expect(Object.keys(report.results).length).toBe(30);
  // a drag step changes the dragged element only
  expect(report.zoomedOutChangedItems.max).toBe(1);
  // the bitmap-cached frame is the direct one, but for anti-aliasing at
  // the edges (0.2 % off by > 32 when written; a missing label would add
  // dark pixels off by > 128)
  expect(report.bitmaps.count).toBe(report.elements);
  expect(report.bitmapDiff.over32).toBeLessThan(0.01);
  expect(report.bitmapDiff.over128).toBeLessThan(0.0005);
});
