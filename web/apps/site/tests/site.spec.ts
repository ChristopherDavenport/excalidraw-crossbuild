import { expect, test, type Page } from "@playwright/test";
import fs from "node:fs";

test.beforeEach(async ({ page }) => {
  page.on("pageerror", (e) => expect.soft(e.message, "page error").toBe(""));
  page.on("console", (m) => {
    if (m.type() === "error") expect.soft(m.text(), "console error").toBe("");
  });
  await page.goto("./");
  await expect(page.locator("#loading")).toBeHidden();
});

const info = (page: Page) => page.locator("#info");

async function center(page: Page): Promise<{ x: number; y: number }> {
  const box = (await page.locator("#editor").boundingBox())!;
  return { x: box.x + box.width / 2, y: box.y + box.height / 2 };
}

async function drag(page: Page, dx: number, dy: number): Promise<void> {
  const { x, y } = await center(page);
  await page.mouse.move(x, y);
  await page.mouse.down();
  await page.mouse.move(x + dx, y + dy, { steps: 5 });
  await page.mouse.up();
}

test("draws, styles, undoes, and follows the tool", async ({ page }, testInfo) => {
  await expect(info(page)).toContainText("elements");
  // the drawing is in the middle: as much room at its left as at its right
  const [left, right] = await page.locator("#editor").evaluate((e) => {
    const c = e.shadowRoot!.querySelector("canvas")!;
    const { data } = c.getContext("2d")!.getImageData(0, 0, c.width, c.height);
    const xs: number[] = [];
    for (let i = 0; i < data.length; i += 4) if (data[i] + data[i + 1] + data[i + 2] < 600) xs.push((i / 4) % c.width);
    return [xs.reduce((a, b) => Math.min(a, b)) / c.width, 1 - xs.reduce((a, b) => Math.max(a, b)) / c.width];
  });
  expect(Math.abs(left - right)).toBeLessThan(0.03);
  await page.screenshot({ path: testInfo.outputPath("welcome.png") });
  await page.selectOption("#example", "Empty canvas");
  await expect(info(page)).toContainText("0 elements");
  const rectangle = page.getByRole("button", { name: "Rectangle" });
  await rectangle.click();
  await expect(rectangle).toHaveAttribute("aria-pressed", "true");
  await drag(page, 120, 80);
  await expect(info(page)).toContainText("1 elements");
  await expect(rectangle).toHaveAttribute("aria-pressed", "false");

  const styles = page.locator("#style");
  if (!(await styles.evaluate((d: HTMLDetailsElement) => d.open))) await styles.locator("summary").click();
  for (const name of ["Red", "Yellow", "Cross", "Bold", "Dashed", "Wild"]) {
    await styles.getByRole("button", { name, exact: true }).click();
  }
  const [element] = JSON.parse(await page.locator("#editor").evaluate((e: any) => e.doc.elementsJson(false)));
  expect(element).toMatchObject({
    strokeColor: "#e03131", backgroundColor: "#ffec99", fillStyle: "cross-hatch", strokeStyle: "dashed", roughness: 2,
  });
  await expect(page.locator("#message")).toBeHidden();

  await page.getByRole("button", { name: "Delete" }).click();
  await expect(info(page)).toContainText("0 elements");
  await page.getByRole("button", { name: "Undo" }).click();
  await expect(info(page)).toContainText("1 elements");
});

test("saves files it can open again", async ({ page }) => {
  const count = (await info(page).textContent())!.split(" ")[0];
  for (const format of ["json", "png", "svg", "obsidian"]) {
    const downloading = page.waitForEvent("download");
    await page.selectOption("#save", format);
    const file = await downloading;
    await page.selectOption("#example", "Empty canvas");
    await expect(info(page)).toContainText("0 elements");
    await page.setInputFiles("#file", {
      name: file.suggestedFilename(), mimeType: "", buffer: fs.readFileSync(await file.path()),
    });
    await expect(info(page), format).toContainText(`${count} elements`);
    await page.selectOption("#example", "Welcome");
  }
});

test("inserts an image, and draws it", async ({ page }) => {
  await page.selectOption("#example", "Empty canvas");
  // a red square
  const png = await page.evaluate(() => {
    const c = document.createElement("canvas");
    c.width = c.height = 100;
    const ctx = c.getContext("2d")!;
    ctx.fillStyle = "#ff0000";
    ctx.fillRect(0, 0, 100, 100);
    return c.toDataURL("image/png").split(",")[1];
  });
  await page.setInputFiles("#file", { name: "red.png", mimeType: "image/png", buffer: Buffer.from(png, "base64") });
  await expect(info(page)).toContainText("1 elements");
  await expect
    .poll(() =>
      page.locator("#editor").evaluate((e) => {
        const c = e.shadowRoot!.querySelector("canvas")!;
        return [...c.getContext("2d")!.getImageData(c.width / 2, c.height / 2, 1, 1).data];
      }),
    )
    .toEqual([255, 0, 0, 255]);
});

test("copies and pastes", async ({ page }) => {
  await page.selectOption("#example", "Empty canvas");
  await page.getByRole("button", { name: "Ellipse" }).click();
  await drag(page, 100, 60);
  await expect(info(page)).toContainText("1 elements");
  // the events as the browser sends them, with one clipboard for both
  await page.evaluate(() => {
    const clipboardData = new DataTransfer();
    for (const type of ["copy", "paste"]) {
      document.body.dispatchEvent(new ClipboardEvent(type, { clipboardData, bubbles: true, cancelable: true }));
    }
  });
  await expect(info(page)).toContainText("2 elements");
});

test("shows every example, in both themes", async ({ page }, testInfo) => {
  for (const [name, count] of [["Fonts", "10"], ["5,000 shapes", "5,000"]]) {
    await page.selectOption("#example", name);
    await expect(info(page)).toContainText(`${count} elements`);
    await page.screenshot({ path: testInfo.outputPath(`${name}.png`) });
  }
  await page.selectOption("#example", "Welcome");
  await page.getByLabel("Dark").check();
  await page.screenshot({ path: testInfo.outputPath("dark.png") });
  await page.getByRole("button", { name: "About" }).click();
  await page.screenshot({ path: testInfo.outputPath("about.png") });
  for (const link of await page.locator("#about a[href^='./']").all()) {
    const response = await page.request.get((await link.getAttribute("href"))!);
    expect(response.ok()).toBe(true);
    expect((await response.text()).startsWith("<!doctype")).toBe(false);
  }
});
