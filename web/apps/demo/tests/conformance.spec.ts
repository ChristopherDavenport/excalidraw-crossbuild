// The conformance page in each browser. Prints a table per browser and
// writes conformance-results/<browser>.json, which
// scripts/conformance-report.mjs combines with Android's results.
import { expect, test } from "@playwright/test";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import type { Summary } from "../src/conformance-page";

const outDir = path.join(path.dirname(fileURLToPath(import.meta.url)), "..", "conformance-results");

test("matches upstream: SVG identical, canvas within tolerance", async ({ page, browser }, info) => {
  const errors: string[] = [];
  page.on("pageerror", (e) => errors.push(e.message));
  await page.goto("/conformance.html");
  await page.waitForFunction(() => window.conformance?.done, undefined, { timeout: 170_000 });
  const c = (await page.evaluate(() => window.conformance))!;
  expect(c.error, "the page ran").toBeUndefined();
  expect(errors).toEqual([]);

  const results: Summary[] = c.results;
  // a table in the report, per browser
  const lines = results.map(
    (r) =>
      `${`${r.name} ${r.step}`.padEnd(28)} svg ${r.svgIdentical ? "identical" : "DIFFERS  "}  ` +
      `${r.diffPercent.toFixed(3).padStart(7)} %  ${r.pass ? "ok" : r.known ? `known: ${r.known}` : "MISMATCH"}` +
      `  (bitmaps ${r.bitmapDiffPercent!.toFixed(3)} %)`,
  );
  await info.attach(`conformance-${info.project.name}.txt`, { body: lines.join("\n"), contentType: "text/plain" });
  await page.screenshot({ path: info.outputPath(`conformance-${info.project.name}.png`), fullPage: true });
  console.log(`\n${info.project.name}:\n${lines.join("\n")}`);

  // the results in the shape every platform writes (see Summary)
  fs.mkdirSync(outDir, { recursive: true });
  fs.writeFileSync(
    path.join(outDir, `${info.project.name}.json`),
    JSON.stringify(
      {
        platform: info.project.name,
        environment: `${browser.browserType().name()} ${browser.version()}`,
        threshold: c.threshold,
        radius: c.radius,
        maxDiffPercent: c.maxDiffPercent,
        steps: results.map((r) => ({ ...r, known: r.known ?? null, svgDiff: r.svgDiff ?? null })),
      },
      null,
      2,
    ) + "\n",
  );

  expect(results.length).toBeGreaterThan(30);
  expect(results.filter((r) => !r.svgIdentical).map((r) => `${r.name} ${r.step}: ${r.svgDiff}`)).toEqual([]);
  expect(results.filter((r) => !r.pass && !r.known).map((r) => `${r.name} ${r.step}: ${r.diffPercent.toFixed(3)} %`)).toEqual([]);
  // the bitmap cache stays close to the direct drawing
  expect(
    results
      .filter((r) => r.bitmapDiffPercent! > c.maxBitmapDiffPercent)
      .map((r) => `${r.name} ${r.step}: ${r.bitmapDiffPercent!.toFixed(3)} %`),
  ).toEqual([]);
});
