import { expect, test, type Page } from "@playwright/test";

type El = { id: string; type: string; x: number; y: number; width: number; height: number };
type Editor = HTMLElement & {
  tool: string;
  doc: {
    selection(): { elementIds: string[] };
    selectionOverlay(pointer: number): { focusPoints: { x: number; y: number; radius: number }[] };
    snapLines(): unknown[];
    croppingElementId(): string | undefined;
    bindArrow(arrowId: string, end: number, targetId: string, mode: number, focusX: number, focusY: number): boolean;
    insertImages(images: { mimeType: string; bytes: ArrayBuffer }[], x: number, y: number): string[];
  };
  toJson(): string;
  refresh(): void;
  sceneToView(x: number, y: number): { x: number; y: number };
  viewToScene(x: number, y: number): { x: number; y: number };
};

async function elements(page: Page): Promise<El[]> {
  return page.evaluate(() => JSON.parse((document.querySelector("#editor") as unknown as Editor).toJson()).elements);
}

async function open(page: Page): Promise<{ x: number; y: number }> {
  await page.goto("/editor.html");
  await page.selectOption("#scene", { label: "empty scene" });
  await page.waitForFunction(() => window.editorReady);
  return (await page.locator("#editor").boundingBox())!;
}

async function drawRect(page: Page, box: { x: number; y: number }, x: number, y: number, w: number, h: number) {
  await page.click('button[data-tool="rectangle"]');
  await page.mouse.move(box.x + x, box.y + y);
  await page.mouse.down();
  await page.mouse.move(box.x + x + w, box.y + y + h, { steps: 4 });
  await page.mouse.up();
}

/**
 * Pixels of the editor canvas in a view rectangle (CSS px) that match
 * `kind`: "snap" is the snap lines' red, "focus" the focus points' accent.
 */
async function countPixels(page: Page, x: number, y: number, w: number, h: number, kind: "snap" | "focus") {
  return page.evaluate(
    ([x, y, w, h, kind]) => {
      const canvas = (document.querySelector("#editor") as HTMLElement).shadowRoot!.querySelector("canvas")!;
      const ctx = canvas.getContext("2d")!;
      const r = canvas.getBoundingClientRect();
      const sx = canvas.width / r.width;
      const sy = canvas.height / r.height;
      const data = ctx.getImageData(
        Math.max(0, Math.round((x as number) * sx)),
        Math.max(0, Math.round((y as number) * sy)),
        Math.max(1, Math.round((w as number) * sx)),
        Math.max(1, Math.round((h as number) * sy)),
      ).data;
      let n = 0;
      for (let i = 0; i < data.length; i += 4) {
        const [red, green, blue] = [data[i], data[i + 1], data[i + 2]];
        if (kind === "snap" ? red > green + 40 && red > blue + 40 : blue > red + 15 && blue > green + 15) n++;
      }
      return n;
    },
    [x, y, w, h, kind] as const,
  );
}

test("object snapping aligns a dragged rectangle and draws the snap line", async ({ page }) => {
  const errors: string[] = [];
  page.on("pageerror", (e) => errors.push(e.message));
  const box = await open(page);
  await page.check("#snap");
  await drawRect(page, box, 60, 60, 80, 60);
  await drawRect(page, box, 260, 160, 80, 60);
  const [a, b0] = await elements(page);

  // drag the second up so that its top comes within a few px of the first's
  await page.mouse.move(box.x + 300, box.y + 190);
  await page.mouse.down();
  await page.mouse.move(box.x + 300, box.y + 150, { steps: 4 });
  await page.mouse.move(box.x + 300, box.y + 93, { steps: 6 });
  const lines = await page.evaluate(() => (document.querySelector("#editor") as unknown as Editor).doc.snapLines().length);
  expect(lines).toBeGreaterThan(0);
  // the snap line runs along the tops (view y of a.y), between the two
  const top = await page.evaluate(
    ([x, y]) => (document.querySelector("#editor") as unknown as Editor).sceneToView(x, y),
    [a.x, a.y] as const,
  );
  expect(await countPixels(page, top.x + a.width + 20, top.y - 3, 80, 7, "snap")).toBeGreaterThan(5);
  await page.mouse.up();

  const b = (await elements(page)).find((e) => e.id === b0.id)!;
  expect(Math.abs(b.y - a.y)).toBeLessThan(0.01);
  expect(await page.evaluate(() => (document.querySelector("#editor") as unknown as Editor).doc.snapLines().length)).toBe(0);
  expect(errors).toEqual([]);
});

test("a selected bound arrow shows its focus points", async ({ page }) => {
  const errors: string[] = [];
  page.on("pageerror", (e) => errors.push(e.message));
  const box = await open(page);
  await drawRect(page, box, 60, 100, 100, 80);
  await drawRect(page, box, 320, 100, 100, 80);
  await page.click('button[data-tool="arrow"]');
  await page.mouse.move(box.x + 110, box.y + 140);
  await page.mouse.down();
  await page.mouse.move(box.x + 370, box.y + 140, { steps: 10 });
  await page.mouse.up();

  const arrow = (await elements(page)).find((e) => e.type === "arrow")!;
  expect(arrow).toBeDefined();
  // drawn from deep inside, the ends bind "inside" with the focus point on
  // the end itself (not shown); orbit bindings aimed at the centers show it
  const rects = (await elements(page)).filter((e) => e.type === "rectangle");
  await page.evaluate(
    ([arrowId, rects]) => {
      const editor = document.querySelector("#editor") as unknown as Editor;
      (rects as El[]).forEach((r, end) =>
        editor.doc.bindArrow(arrowId as string, end, r.id, 0, r.x + r.width / 2, r.y + r.height / 2),
      );
      editor.refresh();
    },
    [arrow.id, rects] as const,
  );
  const focus = await page.evaluate(() => {
    const editor = document.querySelector("#editor") as unknown as Editor;
    editor.refresh();
    return editor.doc.selectionOverlay(0).focusPoints.map((f) => ({ ...editor.sceneToView(f.x, f.y), r: f.radius }));
  });
  expect(focus.length).toBe(2);
  for (const f of focus) {
    // the circle's outline (accent at 0.6 alpha) around the point
    expect(await countPixels(page, f.x - 10, f.y - 10, 20, 20, "focus")).toBeGreaterThan(3);
  }
  expect(errors).toEqual([]);
});

test("double click on an image opens the crop editor; Escape closes it", async ({ page }) => {
  const errors: string[] = [];
  page.on("pageerror", (e) => errors.push(e.message));
  const box = await open(page);
  const image = await page.evaluate(async () => {
    const canvas = document.createElement("canvas");
    canvas.width = 64;
    canvas.height = 64;
    const ctx = canvas.getContext("2d")!;
    ctx.fillStyle = "#2f9e44";
    ctx.fillRect(0, 0, 64, 64);
    const blob = await new Promise<Blob>((resolve) => canvas.toBlob((b) => resolve(b!), "image/png"));
    const editor = document.querySelector("#editor") as unknown as Editor;
    const center = editor.viewToScene(200, 150);
    const [id] = editor.doc.insertImages([{ mimeType: "image/png", bytes: await blob.arrayBuffer() }], center.x, center.y);
    editor.refresh();
    return id;
  });
  const el = (await elements(page)).find((e) => e.id === image)!;
  expect(el.type).toBe("image");
  const mid = await page.evaluate(
    ([x, y]) => (document.querySelector("#editor") as unknown as Editor).sceneToView(x, y),
    [el.x + el.width / 2, el.y + el.height / 2] as const,
  );
  await page.mouse.dblclick(box.x + mid.x, box.y + mid.y);
  const cropping = () =>
    page.evaluate(() => (document.querySelector("#editor") as unknown as Editor).doc.croppingElementId() ?? null);
  expect(await cropping()).toBe(image);
  await page.keyboard.press("Escape");
  expect(await cropping()).toBeNull();

  // Enter on the lone selected image opens it again, Enter closes it
  await page.mouse.click(box.x + mid.x, box.y + mid.y);
  await page.keyboard.press("Enter");
  expect(await cropping()).toBe(image);
  await page.keyboard.press("Enter");
  expect(await cropping()).toBeNull();
  expect(errors).toEqual([]);
});
