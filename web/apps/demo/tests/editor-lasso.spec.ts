import { expect, test, type Page } from "@playwright/test";

type Editor = {
  tool: string;
  doc: { selection(): { elementIds: string[] }; lassoPath(): unknown[] | undefined };
  toJson(): string;
};

async function selected(page: Page): Promise<string[]> {
  return page.evaluate(() => {
    const editor = document.querySelector("#editor") as unknown as Editor;
    return [...editor.doc.selection().elementIds].sort();
  });
}

async function ids(page: Page): Promise<string[]> {
  return page.evaluate(() => {
    const editor = document.querySelector("#editor") as unknown as Editor;
    return JSON.parse(editor.toJson()).elements.map((e: { id: string }) => e.id);
  });
}

test("the lasso tool selects the elements it encloses and stays active", async ({ page }) => {
  const errors: string[] = [];
  page.on("pageerror", (e) => errors.push(e.message));
  await page.goto("/editor.html");
  await page.selectOption("#scene", { label: "empty scene" });
  await page.waitForFunction(() => window.editorReady);
  const box = (await page.locator("#editor").boundingBox())!;

  // three rectangles in a row
  for (const x of [60, 200, 340]) {
    await page.click('button[data-tool="rectangle"]');
    await page.mouse.move(box.x + x, box.y + 100);
    await page.mouse.down();
    await page.mouse.move(box.x + x + 60, box.y + 160, { steps: 4 });
    await page.mouse.up();
  }
  const all = await ids(page);
  expect(all).toHaveLength(3);

  // a loop around the first two
  await page.click('button[data-tool="lasso"]');
  await expect(page.locator('button[data-tool="lasso"]')).toHaveAttribute("aria-pressed", "true");
  const loop = [
    [30, 70],
    [300, 70],
    [300, 190],
    [30, 190],
    [30, 75],
  ];
  await page.mouse.move(box.x + loop[0][0], box.y + loop[0][1]);
  await page.mouse.down();
  for (const [x, y] of loop.slice(1)) await page.mouse.move(box.x + x, box.y + y, { steps: 8 });

  // mid-gesture: the core has a path, and the trail is drawn (accent-colored
  // pixels along the top edge, between the rectangles' tops and the loop)
  const pathLength = await page.evaluate(
    () => (document.querySelector("#editor") as unknown as Editor).doc.lassoPath()?.length ?? 0,
  );
  expect(pathLength).toBeGreaterThan(2);
  const trail = await page.evaluate(() => {
    const editor = document.querySelector("#editor") as HTMLElement;
    const canvas = editor.shadowRoot!.querySelector("canvas")!;
    const ctx = canvas.getContext("2d")!;
    const r = canvas.getBoundingClientRect();
    const sx = canvas.width / r.width;
    const sy = canvas.height / r.height;
    // a horizontal strip around y = 70 from x = 60 to 280
    const data = ctx.getImageData(Math.round(60 * sx), Math.round(66 * sy), Math.round(220 * sx), Math.round(9 * sy)).data;
    let colored = 0;
    for (let i = 0; i < data.length; i += 4) {
      const [red, green, blue, a] = [data[i], data[i + 1], data[i + 2], data[i + 3]];
      if (a > 0 && blue > red + 40 && blue > green + 40) colored++;
    }
    return colored;
  });
  expect(trail).toBeGreaterThan(10);

  await page.mouse.up();
  expect(await selected(page)).toEqual(all.slice(0, 2).sort());
  expect(await page.evaluate(() => (document.querySelector("#editor") as unknown as Editor).tool)).toBe("lasso");
  await expect(page.locator('button[data-tool="lasso"]')).toHaveAttribute("aria-pressed", "true");
  expect(await page.evaluate(() => (document.querySelector("#editor") as unknown as Editor).doc.lassoPath())).toBeUndefined();
  expect(errors).toEqual([]);
});
