/**
 * Golden output generator for the cases that drive the real editor: cases
 * named `app-*` in golden/cases/ (see "App ops" in golden/README.md).
 *
 * Each case renders upstream's <Excalidraw/> (as upstream's own tests do,
 * through tests/test-utils), loads its elements and replays pointer events
 * and selection calls on it, recording the selection after each op. At zoom
 * 1 and no scroll, client coordinates are scene coordinates.
 *
 * golden/generate.sh copies this file next to generate.test.ts in
 * golden/upstream/packages/excalidraw/tests/golden-harness/. Edit the copy in
 * golden/, never the one in golden/upstream.
 */
import fs from "fs";
import path from "path";

import React from "react";

import { cloneJSON, reseed } from "@excalidraw/common";
import { syncInvalidIndices } from "@excalidraw/element";

import type { ExcalidrawElement } from "@excalidraw/element/types";

import { actionSelectAll } from "../../actions/actionSelectAll";
import { restoreElements } from "../../data/restore";
import { Excalidraw } from "../../index";
import { API } from "../helpers/api";
import { Keyboard, Pointer } from "../helpers/ui";
import { act, render, unmountComponent } from "../test-utils";

const GOLDEN_DIR =
  process.env.GOLDEN_DIR ?? path.resolve(__dirname, "../../../../..");
const CASES_DIR = path.join(GOLDEN_DIR, "cases");
const EXPECTED_DIR = path.join(GOLDEN_DIR, "expected");
const UPSTREAM_COMMIT = fs
  .readFileSync(path.join(GOLDEN_DIR, "UPSTREAM_COMMIT"), "utf8")
  .trim();
const ONLY = process.env.GOLDEN_CASE;
/** GOLDEN_CASE names one case, or several with a trailing `*` (a prefix) */
const isSelected = (file: string) =>
  !ONLY ||
  (ONLY.endsWith("*")
    ? file.startsWith(ONLY.slice(0, -1))
    : file === `${ONLY}.json`);

const APP_CASE_PREFIX = "app-";

type Op = { op: string; [key: string]: any };

type GoldenCase = {
  description: string;
  seed: number;
  input: any;
  ops: Op[];
};

type Step = {
  op: string;
  elements?: readonly ExcalidrawElement[];
  appState?: Record<string, any>;
  error?: string;
};

const { h } = window;

const modifiersOf = (op: Op) => ({
  shift: !!op.shift,
  ctrl: !!op.ctrl,
  alt: !!op.alt,
});

/** the selection part of the editor's state */
const selectionState = () => ({
  selectedElementIds: Object.fromEntries(
    Object.keys(h.state.selectedElementIds)
      .filter((id) => h.state.selectedElementIds[id])
      .sort()
      .map((id) => [id, true]),
  ),
  selectedGroupIds: { ...h.state.selectedGroupIds },
  editingGroupId: h.state.editingGroupId,
});

const runAppCase = async (goldenCase: GoldenCase) => {
  unmountComponent();
  localStorage.clear();
  await render(<Excalidraw />);
  // the editor's own draws (render caches) come before the case's
  reseed(goldenCase.seed);

  const input = cloneJSON(goldenCase.input);
  let elements: ExcalidrawElement[] = Array.isArray(input)
    ? input
    : input.elements ?? [];
  let loaded = false;
  // count the editor's `store.scheduleCapture()` calls during an op
  let captures = 0;
  const scheduleCapture = h.store.scheduleCapture.bind(h.store);
  (h.store as any).scheduleCapture = () => {
    captures++;
    return scheduleCapture();
  };

  const mouse = new Pointer("mouse");
  const steps: Step[] = [];
  for (const op of goldenCase.ops) {
    try {
      // ops on the elements before they're loaded into the editor
      if (op.op === "restore" || op.op === "syncInvalidIndices") {
        if (loaded) {
          throw new Error(`${op.op} after the editor loaded the elements`);
        }
        if (op.op === "restore") {
          elements = restoreElements(elements, null, {
            refreshDimensions: false,
            repairBindings: true,
            deleteInvisibleElements: true,
          }) as ExcalidrawElement[];
        } else {
          syncInvalidIndices(elements as any);
        }
        steps.push({ op: op.op, elements: cloneJSON(elements) });
        continue;
      }
      if (!loaded) {
        API.setElements(elements);
        loaded = true;
      }

      captures = 0;
      const extra: Record<string, any> = {};
      switch (op.op) {
        // AppSelection (App.selection.ts)
        case "appSelect":
          act(() =>
            h.app.selection.select(op.ids, {
              deep: !!op.deep,
              includeLocked: !!op.includeLocked,
            }),
          );
          break;
        case "appAdd":
          act(() =>
            h.app.selection.add(op.ids, { includeLocked: !!op.includeLocked }),
          );
          break;
        case "appRemove":
          act(() => h.app.selection.remove(op.ids));
          break;
        case "appClear":
          act(() => h.app.selection.clear());
          break;
        case "appSetState":
          // only what the selection reads
          act(() => h.setState({ boxSelectionMode: op.boxSelectionMode }));
          break;
        // pointer events at scene coordinates (x, y), with modifiers
        case "appPointerDown":
          Keyboard.withModifierKeys(modifiersOf(op), () =>
            mouse.downAt(op.x, op.y),
          );
          extra.previousSelectedElementIds = Object.fromEntries(
            Object.keys(h.state.previousSelectedElementIds)
              .sort()
              .map((id) => [id, true]),
          );
          break;
        case "appPointerMove":
          Keyboard.withModifierKeys(modifiersOf(op), () =>
            mouse.moveTo(op.x, op.y),
          );
          break;
        case "appPointerUp":
          Keyboard.withModifierKeys(modifiersOf(op), () =>
            mouse.upAt(op.x, op.y),
          );
          extra.capture = captures > 0;
          break;
        case "appClick":
          Keyboard.withModifierKeys(modifiersOf(op), () =>
            mouse.clickAt(op.x, op.y),
          );
          extra.capture = captures > 0;
          break;
        case "appDoubleClick":
          Keyboard.withModifierKeys(modifiersOf(op), () =>
            mouse.doubleClickAt(op.x, op.y),
          );
          extra.capture = captures > 0;
          break;
        case "appSelectAll":
          act(() => {
            h.app.actionManager.executeAction(actionSelectAll);
          });
          break;
        default:
          throw new Error(`unknown op "${op.op}"`);
      }
      steps.push({
        op: op.op,
        elements: cloneJSON(h.elements),
        appState: { ...selectionState(), ...extra },
      });
    } catch (error: any) {
      steps.push({ op: op.op, error: String(error?.message ?? error) });
      break;
    }
  }
  unmountComponent();
  return steps;
};

const appCaseFiles = fs
  .readdirSync(CASES_DIR)
  .filter((file) => file.startsWith(APP_CASE_PREFIX))
  .filter((file) => file.endsWith(".json"))
  .filter((file) => isSelected(file))
  .sort();

describe.runIf(appCaseFiles.length > 0)("golden-app", () => {
  fs.mkdirSync(EXPECTED_DIR, { recursive: true });

  for (const file of appCaseFiles) {
    it(file.replace(/\.json$/, ""), async () => {
      const goldenCase: GoldenCase = JSON.parse(
        fs.readFileSync(path.join(CASES_DIR, file), "utf8"),
      );
      const steps = await runAppCase(goldenCase);
      // a second run must give the same output
      const again = await runAppCase(goldenCase);
      expect(JSON.stringify(again)).toEqual(JSON.stringify(steps));
      fs.writeFileSync(
        path.join(EXPECTED_DIR, file),
        `${JSON.stringify(
          {
            description: goldenCase.description,
            seed: goldenCase.seed,
            upstreamCommit: UPSTREAM_COMMIT,
            steps,
          },
          null,
          2,
        )}\n`,
      );
    });
  }
});
