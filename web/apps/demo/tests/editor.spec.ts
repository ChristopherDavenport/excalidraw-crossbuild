import { expect, test, type Page } from "@playwright/test";

async function elements(page: Page): Promise<Array<{ type: string; x: number; isDeleted: boolean }>> {
  return page.evaluate(() => {
    const editor = document.querySelector("#editor") as unknown as { toJson(): string };
    return JSON.parse(editor.toJson()).elements;
  });
}

test("draw, drag, undo and redo with the Lit editor", async ({ page }, info) => {
  const errors: string[] = [];
  page.on("pageerror", (e) => errors.push(e.message));
  await page.goto("/editor.html");
  await page.selectOption("#scene", { label: "empty scene" });
  await page.waitForFunction(() => window.editorReady);
  const box = (await page.locator("#editor").boundingBox())!;

  // draw a rectangle
  await page.click('button[data-tool="rectangle"]');
  await page.mouse.move(box.x + 100, box.y + 100);
  await page.mouse.down();
  await page.mouse.move(box.x + 200, box.y + 160, { steps: 5 });
  await page.mouse.up();
  let els = await elements(page);
  expect(els.map((e) => e.type)).toEqual(["rectangle"]);
  // the tool went back to the selection tool
  await expect(page.locator('button[data-tool="selection"]')).toHaveAttribute("aria-pressed", "true");

  // drag it 50px right
  const x0 = els[0].x;
  await page.mouse.move(box.x + 150, box.y + 101);
  await page.mouse.down();
  await page.mouse.move(box.x + 200, box.y + 101, { steps: 5 });
  await page.mouse.up();
  els = await elements(page);
  expect(els[0].x).toBeGreaterThan(x0 + 20);

  // undo the drag and the drawing, then redo
  await page.locator("#editor").focus();
  await page.keyboard.press("ControlOrMeta+z");
  expect((await elements(page))[0].x).toBe(x0);
  await page.keyboard.press("ControlOrMeta+z");
  expect((await elements(page)).filter((e) => !e.isDeleted)).toHaveLength(0);
  await page.keyboard.press("ControlOrMeta+Shift+z");
  expect((await elements(page)).filter((e) => !e.isDeleted)).toHaveLength(1);

  // freedraw
  await page.click('button[data-tool="freedraw"]');
  await page.mouse.move(box.x + 300, box.y + 300);
  await page.mouse.down();
  for (let i = 1; i <= 20; i++) await page.mouse.move(box.x + 300 + i * 5, box.y + 300 + Math.sin(i / 3) * 20);
  await page.mouse.up();
  expect((await elements(page)).filter((e) => !e.isDeleted).map((e) => e.type)).toEqual(["rectangle", "freedraw"]);

  await page.screenshot({ path: info.outputPath(`editor-${info.project.name}.png`) });
  expect(errors).toEqual([]);
});
