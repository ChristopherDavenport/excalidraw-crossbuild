// The Lit editor's two-finger pan and zoom, hover, cursors and transform
// handles. Touch is dispatched as synthetic PointerEvents, which every
// browser accepts (Playwright has no multi-touch).
import { expect, test, type Page } from "@playwright/test";

interface Editor extends HTMLElement {
  zoom: number;
  tool: string;
  doc: {
    elementsJson(includeDeleted: boolean): string;
    selectionOverlay(pointer: number | undefined): {
      handles: Array<{ handle: string; x: number; y: number; width: number; height: number }>;
    };
  };
  viewToScene(x: number, y: number): { x: number; y: number };
  sceneToView(x: number, y: number): { x: number; y: number };
  renderRoot: ShadowRoot;
}

async function open(page: Page): Promise<{ x: number; y: number; width: number; height: number }> {
  const errors: string[] = [];
  page.on("pageerror", (e) => errors.push(e.message));
  await page.goto("/editor.html");
  await page.selectOption("#scene", { label: "empty scene" });
  await page.waitForFunction(() => window.editorReady);
  return (await page.locator("#editor").boundingBox())!;
}

/** Dispatches a touch PointerEvent on the editor's canvas at view (CSS) point (x, y). */
async function touch(page: Page, type: string, id: number, x: number, y: number): Promise<void> {
  await page.evaluate(
    ({ type, id, x, y }) => {
      const editor = document.querySelector("#editor") as unknown as Editor;
      const canvas = editor.renderRoot.querySelector("canvas")!;
      const r = canvas.getBoundingClientRect();
      canvas.dispatchEvent(
        new PointerEvent(type, {
          pointerId: id,
          pointerType: "touch",
          isPrimary: id === 1,
          button: type === "pointermove" ? -1 : 0,
          buttons: type === "pointerup" ? 0 : 1,
          clientX: r.left + x,
          clientY: r.top + y,
          pressure: type === "pointerup" ? 0 : 0.5,
          bubbles: true,
          composed: true,
        }),
      );
    },
    { type, id, x, y },
  );
}

async function live(page: Page): Promise<Array<{ type: string; points?: number[][]; x: number; y: number }>> {
  return page.evaluate(() => {
    const editor = document.querySelector("#editor") as unknown as Editor;
    return JSON.parse(editor.doc.elementsJson(false));
  });
}

test("two fingers pan and zoom about their center", async ({ page }) => {
  await open(page);
  const zoom0 = await page.evaluate(() => (document.querySelector("#editor") as unknown as Editor).zoom);
  // the scene point under the fingers' starting center
  const anchor = await page.evaluate(() => (document.querySelector("#editor") as unknown as Editor).viewToScene(300, 200));
  await touch(page, "pointerdown", 1, 250, 200);
  await touch(page, "pointerdown", 2, 350, 200);
  // spread to twice the distance, the center moving 40px right
  for (let i = 1; i <= 5; i++) {
    await touch(page, "pointermove", 1, 250 + 40 * (i / 5) - 50 * (i / 5), 200);
    await touch(page, "pointermove", 2, 350 + 40 * (i / 5) + 50 * (i / 5), 200);
  }
  const after = await page.evaluate(() => {
    const editor = document.querySelector("#editor") as unknown as Editor;
    return { zoom: editor.zoom, under: editor.sceneToView(0, 0) };
  });
  expect(after.zoom / zoom0).toBeCloseTo(2, 5);
  // the anchor followed the center to (340, 200)
  const moved = await page.evaluate(
    (a) => (document.querySelector("#editor") as unknown as Editor).sceneToView(a.x, a.y),
    anchor,
  );
  expect(moved.x).toBeCloseTo(340, 3);
  expect(moved.y).toBeCloseTo(200, 3);
  await touch(page, "pointerup", 1, 240, 200);
  await touch(page, "pointerup", 2, 440, 200);
  // nothing was drawn or selected
  expect(await live(page)).toEqual([]);
});

test("a second finger ends a drawing and draws nothing", async ({ page }) => {
  await open(page);
  await page.click('button[data-tool="freedraw"]');
  await touch(page, "pointerdown", 1, 100, 100);
  await touch(page, "pointermove", 1, 104, 101);
  await touch(page, "pointerdown", 2, 300, 300);
  await touch(page, "pointermove", 2, 320, 320);
  await touch(page, "pointerup", 2, 320, 320);
  await touch(page, "pointerup", 1, 104, 101);
  // a short freedraw stroke is discarded, and the second finger drew nothing
  expect(await live(page)).toEqual([]);
});

test("hover: the next point of a line follows the mouse", async ({ page }) => {
  const box = await open(page);
  await page.click('button[data-tool="line"]');
  // a mouse click starts placing points
  await page.mouse.click(box.x + 100, box.y + 100);
  await page.mouse.move(box.x + 180, box.y + 140, { steps: 4 });
  const [line] = await live(page);
  expect(line.type).toBe("line");
  const last = line.points!.at(-1)!;
  expect(last[0]).toBeGreaterThan(50);
  expect(last[1]).toBeGreaterThan(25);
  await page.keyboard.press("Escape");
});

test("cursors and the round rotation handle", async ({ page }) => {
  const box = await open(page);
  await page.click('button[data-tool="rectangle"]');
  await page.mouse.move(box.x + 100, box.y + 100);
  await page.mouse.down();
  await page.mouse.move(box.x + 300, box.y + 220, { steps: 5 });
  await page.mouse.up();

  const cursor = () =>
    page.evaluate(() => {
      const editor = document.querySelector("#editor") as unknown as Editor;
      return editor.renderRoot.querySelector("canvas")!.style.cursor;
    });
  const handles = await page.evaluate(() => {
    const editor = document.querySelector("#editor") as unknown as Editor;
    // PointerKind.Mouse
    return editor.doc.selectionOverlay(2).handles.map((h) => {
      const a = editor.sceneToView(h.x, h.y);
      const b = editor.sceneToView(h.x + h.width, h.y + h.height);
      return { handle: h.handle, x: a.x, y: a.y, w: b.x - a.x, h: b.y - a.y };
    });
  });
  const at = (name: string) => handles.find((h) => h.handle === name)!;

  await page.mouse.move(box.x + 200, box.y + 160);
  expect(await cursor()).toBe("move");
  const se = at("se");
  await page.mouse.move(box.x + se.x + se.w / 2, box.y + se.y + se.h / 2);
  expect(await cursor()).toBe("nwse-resize");
  const rot = at("rotation");
  await page.mouse.move(box.x + rot.x + rot.w / 2, box.y + rot.y + rot.h / 2);
  expect(await cursor()).toBe("grab");
  await page.mouse.move(box.x + 500, box.y + 400);
  expect(await cursor()).toBe("");

  // the rotation handle is a circle: its box's corner is not painted, its
  // left edge is (in the selection color)
  const pixel = (x: number, y: number) =>
    page.evaluate(
      ({ x, y }) => {
        const editor = document.querySelector("#editor") as unknown as Editor;
        const canvas = editor.renderRoot.querySelector("canvas")!;
        const k = canvas.width / canvas.getBoundingClientRect().width;
        return Array.from(canvas.getContext("2d")!.getImageData(Math.floor(x * k), Math.floor(y * k), 1, 1).data);
      },
      { x, y },
    );
  const corner = await pixel(rot.x + 0.5, rot.y + 0.5);
  expect(corner.slice(0, 3)).toEqual([255, 255, 255]);
  const edge = await pixel(rot.x + 0.5, rot.y + rot.h / 2);
  // blue-violet (#6965db), anti-aliased against white
  expect(edge[2] - edge[1]).toBeGreaterThan(20);
});
