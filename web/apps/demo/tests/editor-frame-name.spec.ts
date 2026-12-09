import { expect, test, type Page } from "@playwright/test";

/** Non-background pixels of the editor's canvas in a rectangle of CSS px. */
async function inkIn(page: Page, x: number, y: number, w: number, h: number): Promise<number> {
  return page.evaluate(
    ([x, y, w, h]) => {
      const canvas = document.querySelector("#editor")!.shadowRoot!.querySelector("canvas")!;
      const r = canvas.width / canvas.getBoundingClientRect().width;
      const data = canvas
        .getContext("2d")!
        .getImageData(Math.round(x * r), Math.round(y * r), Math.round(w * r), Math.round(h * r)).data;
      let n = 0;
      for (let i = 0; i < data.length; i += 4) if (data[i] + data[i + 1] + data[i + 2] < 600) n++;
      return n;
    },
    [x, y, w, h],
  );
}

test("a frame shows its name above its top-left corner, at any zoom", async ({ page }) => {
  const errors: string[] = [];
  page.on("pageerror", (e) => errors.push(e.message));
  await page.goto("/editor.html");
  await page.selectOption("#scene", { label: "empty scene" });
  await page.waitForFunction(() => window.editorReady);
  const box = (await page.locator("#editor").boundingBox())!;

  await page.click('button[data-tool="frame"]');
  await page.mouse.move(box.x + 100, box.y + 120);
  await page.mouse.down();
  await page.mouse.move(box.x + 400, box.y + 320, { steps: 5 });
  await page.mouse.up();
  // deselect, so that no selection overlay is near the label
  await page.locator("#editor").focus();
  await page.keyboard.press("Escape");
  await page.mouse.click(box.x + 600, box.y + 500);

  // "Frame", 14 px, its box 4 px above the frame (upstream's nameOffsetY)
  expect(await inkIn(page, 102, 120 - 24, 60, 20)).toBeGreaterThan(10);
  // nothing well above it
  expect(await inkIn(page, 102, 120 - 70, 60, 20)).toBe(0);

  // zoomed in, the label keeps its size: its ink stays within the same
  // height above the (moved) corner
  const corner = await page.evaluate(() => {
    const editor = document.querySelector("#editor") as unknown as {
      zoom: number;
      sceneToView(x: number, y: number): { x: number; y: number };
      toJson(): string;
    };
    const frame = JSON.parse(editor.toJson()).elements[0];
    editor.zoom = 2;
    return editor.sceneToView(frame.x, frame.y);
  });
  await page.waitForTimeout(100);
  expect(await inkIn(page, corner.x + 2, corner.y - 24, 60, 20)).toBeGreaterThan(10);
  expect(await inkIn(page, corner.x + 2, corner.y - 50, 60, 22)).toBe(0);

  expect(errors).toEqual([]);
});
