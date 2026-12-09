// Loads the built fresh app in each browser and reads window.checkResult.
// PLAYWRIGHT_TEST: the demo app's @playwright/test (set by check-packages.sh).
const { chromium, firefox, webkit } = await import(process.env.PLAYWRIGHT_TEST);
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

function chromiumPath() {
  const root = path.join(os.homedir(), ".cache/ms-playwright");
  const dirs = fs.readdirSync(root).filter((d) => /^chromium-\d+$/.test(d)).sort((a, b) => Number(b.split("-")[1]) - Number(a.split("-")[1]));
  for (const d of dirs) for (const exe of ["chrome-linux64/chrome", "chrome-linux/chrome"]) {
    const p = path.join(root, d, exe);
    if (fs.existsSync(p)) return p;
  }
  return undefined;
}

let failed = false;
for (const [name, type] of [["chromium", chromium], ["firefox", firefox], ["webkit", webkit]]) {
  const browser = await type.launch(name === "chromium" ? { executablePath: chromiumPath() } : {});
  const page = await browser.newPage();
  const errors = [];
  page.on("pageerror", (e) => errors.push(e.message));
  await page.goto("http://localhost:4174/");
  await page.waitForFunction(() => window.checkResult, undefined, { timeout: 30000 });
  const result = await page.evaluate(() => window.checkResult);
  // draw a rectangle with the mouse, as a user would
  const box = await page.locator("#editor").boundingBox();
  await page.evaluate(() => { document.querySelector("#editor").tool = "rectangle"; });
  await page.mouse.move(box.x + 400, box.y + 300);
  await page.mouse.down();
  await page.mouse.move(box.x + 500, box.y + 380, { steps: 4 });
  await page.mouse.up();
  const after = await page.evaluate(() => JSON.parse(document.querySelector("#editor").toJson()).elements.map((e) => e.type));
  const ok = result.ready && result.elements === 1 && after.join() === "ellipse,rectangle" && errors.length === 0;
  failed ||= !ok;
  console.log(name, ok ? "ok" : "FAILED", JSON.stringify({ result, after, errors }));
  await browser.close();
}
process.exit(failed ? 1 : 0);
