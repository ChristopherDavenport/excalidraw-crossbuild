import { expect, test } from "@playwright/test";

test("the Kotlin API scenarios pass", async ({ page }, info) => {
  const errors: string[] = [];
  page.on("pageerror", (e) => errors.push(e.message));
  await page.goto("/scenarios.html");
  await page.waitForFunction(() => window.scenarios?.done, undefined, { timeout: 120_000 });
  const results = (await page.evaluate(() => window.scenarios!.results))!;
  console.log(
    `\n${info.project.name}: ${results.filter((r) => r.status === "pass").length} passed, ` +
      `${results.filter((r) => r.status === "skip").length} skipped`,
  );
  expect(errors).toEqual([]);
  expect(results.length).toBeGreaterThan(25);
  expect(results.filter((r) => r.status === "fail").map((r) => `${r.name}: ${r.message}`)).toEqual([]);
});
