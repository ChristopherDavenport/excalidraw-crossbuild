import { expect, test } from "@playwright/test";
import type { Summary } from "../src/conformance-page";

test("matches upstream: SVG identical, canvas within tolerance", async ({ page }, info) => {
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
      `${r.diffPercent.toFixed(3).padStart(7)} %  ${r.pass ? "ok" : r.known ? `known: ${r.known}` : "MISMATCH"}`,
  );
  await info.attach(`conformance-${info.project.name}.txt`, { body: lines.join("\n"), contentType: "text/plain" });
  await page.screenshot({ path: info.outputPath(`conformance-${info.project.name}.png`), fullPage: true });
  console.log(`\n${info.project.name}:\n${lines.join("\n")}`);

  expect(results.length).toBeGreaterThan(30);
  expect(results.filter((r) => !r.svgIdentical).map((r) => `${r.name} ${r.step}: ${r.svgDiff}`)).toEqual([]);
  expect(results.filter((r) => !r.pass && !r.known).map((r) => `${r.name} ${r.step}: ${r.diffPercent.toFixed(3)} %`)).toEqual([]);
});
