// The Lit editor's text editing: a textarea over the canvas, opened by a
// double click or the text tool, committed by Escape or a click outside.
import { expect, test, type Page } from "@playwright/test";

interface Editor extends HTMLElement {
  tool: string;
  doc: { elementsJson(includeDeleted: boolean): string };
  renderRoot: ShadowRoot;
}

interface El {
  id: string;
  type: string;
  text?: string;
  containerId?: string | null;
}

async function open(page: Page): Promise<{ x: number; y: number; width: number; height: number }> {
  const errors: string[] = [];
  page.on("pageerror", (e) => errors.push(e.message));
  await page.goto("/editor.html");
  await page.selectOption("#scene", { label: "empty scene" });
  await page.waitForFunction(() => window.editorReady);
  return (await page.locator("#editor").boundingBox())!;
}

async function live(page: Page): Promise<El[]> {
  return page.evaluate(() => {
    const editor = document.querySelector("#editor") as unknown as Editor;
    return JSON.parse(editor.doc.elementsJson(false));
  });
}

async function textareaOpen(page: Page): Promise<boolean> {
  return page.evaluate(() => {
    const editor = document.querySelector("#editor") as unknown as Editor;
    return editor.renderRoot.querySelector("textarea") !== null;
  });
}

test("double click on empty canvas types a new text", async ({ page }) => {
  const box = await open(page);
  await page.mouse.dblclick(box.x + 200, box.y + 150);
  expect(await textareaOpen(page)).toBe(true);
  await page.keyboard.type("hello");
  await page.keyboard.press("Escape");
  expect(await textareaOpen(page)).toBe(false);
  const els = await live(page);
  expect(els.map((e) => [e.type, e.text])).toEqual([["text", "hello"]]);

  // edit it: select all, type, click outside
  await page.mouse.dblclick(box.x + 210, box.y + 160);
  expect(await textareaOpen(page)).toBe(true);
  await page.keyboard.press("ControlOrMeta+a");
  await page.keyboard.type("bye");
  await page.mouse.click(box.x + 500, box.y + 400);
  expect(await textareaOpen(page)).toBe(false);
  expect((await live(page)).map((e) => e.text)).toEqual(["bye"]);

  // Undo: first the click outside's deselection (upstream's history
  // records selection changes), then the text, in one step, to "hello".
  await page.keyboard.press("ControlOrMeta+z");
  expect((await live(page)).map((e) => e.text)).toEqual(["bye"]);
  await page.keyboard.press("ControlOrMeta+z");
  expect((await live(page)).map((e) => e.text)).toEqual(["hello"]);
});

test("double click inside a rectangle types its label", async ({ page }) => {
  const box = await open(page);
  await page.click('button[data-tool="rectangle"]');
  await page.mouse.move(box.x + 100, box.y + 100);
  await page.mouse.down();
  await page.mouse.move(box.x + 300, box.y + 220, { steps: 5 });
  await page.mouse.up();
  await page.mouse.dblclick(box.x + 200, box.y + 160);
  expect(await textareaOpen(page)).toBe(true);
  await page.keyboard.type("label");
  await page.keyboard.press("Escape");
  const els = await live(page);
  const rect = els.find((e) => e.type === "rectangle")!;
  const text = els.find((e) => e.type === "text")!;
  expect(text.text).toBe("label");
  expect(text.containerId).toBe(rect.id);

  // The new label is one undo step, as upstream's: the rectangle stays,
  // unlabelled.
  await page.keyboard.press("ControlOrMeta+z");
  expect((await live(page)).map((e) => e.type)).toEqual(["rectangle"]);
});

test("the text tool's click types a new text, then the tool is selection", async ({ page }) => {
  const box = await open(page);
  await page.click('button[data-tool="text"]');
  await page.mouse.click(box.x + 150, box.y + 120);
  expect(await textareaOpen(page)).toBe(true);
  await page.keyboard.type("tool");
  await page.keyboard.press("Escape");
  expect((await live(page)).map((e) => [e.type, e.text])).toEqual([["text", "tool"]]);
  expect(await page.evaluate(() => (document.querySelector("#editor") as unknown as Editor).tool)).toBe(
    "selection",
  );
});

test("Escape with nothing typed creates nothing", async ({ page }) => {
  const box = await open(page);
  await page.mouse.dblclick(box.x + 200, box.y + 150);
  expect(await textareaOpen(page)).toBe(true);
  await page.keyboard.press("Escape");
  expect(await textareaOpen(page)).toBe(false);
  expect(await live(page)).toEqual([]);
});
