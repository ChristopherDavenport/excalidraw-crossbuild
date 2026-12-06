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

import { KEYS, cloneJSON, reseed } from "@excalidraw/common";
import { syncInvalidIndices } from "@excalidraw/element";

import type { ExcalidrawElement } from "@excalidraw/element/types";

import { actionSelectAll } from "../../actions/actionSelectAll";
import { restoreElements } from "../../data/restore";
import { Excalidraw } from "../../index";
import { API } from "../helpers/api";
import { Keyboard, Pointer } from "../helpers/ui";
import { TEXT_EDITOR_SELECTOR } from "../queries/dom";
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
  /** also record the drawing state (tool, new element, store actions) */
  recordDrawing?: boolean;
  /** also record the drawing state and the line editor's
   * (`selectedLinearElement` in full, `suggestedBinding`) */
  recordLinearEditor?: boolean;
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

/** the appState keys `appSetState` may set */
const SETTABLE_APP_STATE_KEYS = new Set([
  "boxSelectionMode",
  "gridModeEnabled",
  "gridSize",
  "gridStep",
  // the viewport, 0 x 0 in jsdom (a touch tap with a line tool reads width)
  "width",
  "height",
]);
const isSettableAppStateKey = (key: string) =>
  SETTABLE_APP_STATE_KEYS.has(key) || key.startsWith("currentItem");

/** the drawing part of the editor's state */
const drawingState = () => ({
  activeTool: h.state.activeTool.type,
  activeToolLocked: h.state.activeTool.locked,
  newElement: h.state.newElement?.id ?? null,
  multiElement: h.state.multiElement?.id ?? null,
  selectedLinearElement: h.state.selectedLinearElement?.elementId ?? null,
  editingTextElement: h.state.editingTextElement?.id ?? null,
  penMode: h.state.penMode,
  // set by the first touch or pen pointer down, and kept
  isTouchScreen: (h.app as any).editorInterface.isTouchScreen,
});

/** the line editor's state (`selectedLinearElement`) and the binding
 * suggested while an arrow end is dragged */
const linearEditorState = () => {
  const editor = h.state.selectedLinearElement;
  return {
    selectedLinearElement: editor
      ? {
          elementId: editor.elementId,
          isEditing: editor.isEditing,
          selectedPointsIndices: editor.selectedPointsIndices,
          lastClickedPoint: editor.initialState.lastClickedPoint,
          isDragging: editor.isDragging,
          hoverPointIndex: editor.hoverPointIndex,
          segmentMidPointHoveredCoords: editor.segmentMidPointHoveredCoords,
        }
      : null,
    suggestedBinding: h.state.suggestedBinding?.element?.id ?? null,
  };
};

/** `Store.getScheduledMacroAction`'s precedence */
const strongestAction = (actions: Set<string>) =>
  actions.has("IMMEDIATELY")
    ? "IMMEDIATELY"
    : actions.has("NEVER")
    ? "NEVER"
    : actions.has("EVENTUALLY")
    ? "EVENTUALLY"
    : null;

const runAppCase = async (goldenCase: GoldenCase) => {
  unmountComponent();
  localStorage.clear();
  // as excalidraw-app renders it: keys reach the editor without focus
  await render(<Excalidraw handleKeyboardGlobally={true} />);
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

  // the store actions the editor schedules during an op: macro actions
  // (`scheduleAction`, which `scheduleCapture` and `syncActionResult` go
  // through) and micro actions (`updateScene` with `captureUpdate`)
  let macroActions = new Set<string>();
  let microActions: string[] = [];
  const scheduleAction = h.store.scheduleAction.bind(h.store);
  (h.store as any).scheduleAction = (action: string) => {
    macroActions.add(action);
    return scheduleAction(action as any);
  };
  const scheduleMicroAction = h.store.scheduleMicroAction.bind(h.store);
  (h.store as any).scheduleMicroAction = (params: any) => {
    microActions.push(params.action);
    return scheduleMicroAction(params);
  };

  // one upstream `Pointer` per pointer type and id. Its events are
  // pepjs's `PointerEvent`s, which keep a `pressure` only while a button is
  // down: so events carry `buttons` as a browser's do (1 while pressed, 0 on
  // pointer up and hover), and the op's `pressure` (0.5 by default, what a
  // pressed mouse reports) while pressed. Pointer up reports 0.
  let pressure = 0.5;
  let buttons = 0;
  const pointers = new Map<string, Pointer>();
  const pressed = new Set<string>();
  const pointerKey = (op: Op) =>
    `${op.pointerType ?? "mouse"}:${op.pointerId ?? 1}`;
  const pointerFor = (op: Op) => {
    const type: "mouse" | "touch" | "pen" = op.pointerType ?? "mouse";
    const id: number = op.pointerId ?? 1;
    const key = pointerKey(op);
    let pointer = pointers.get(key);
    if (!pointer) {
      pointer = new Pointer(type, id);
      const getEvent = (pointer as any).getEvent.bind(pointer);
      (pointer as any).getEvent = () => ({
        ...getEvent(),
        pressure,
        buttons,
      });
      pointers.set(key, pointer);
    }
    pressure = op.pressure ?? 0.5;
    return pointer;
  };
  const pointerDown = (op: Op) => {
    const pointer = pointerFor(op);
    buttons = 1;
    pointer.downAt(op.x, op.y);
    pressed.add(pointerKey(op));
  };
  const pointerUp = (op: Op) => {
    const pointer = pointerFor(op);
    buttons = 0;
    pointer.upAt(op.x, op.y);
    pressed.delete(pointerKey(op));
  };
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
      macroActions = new Set();
      microActions = [];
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
        case "appSetState": {
          const { op: _op, ...state } = op;
          for (const key of Object.keys(state)) {
            if (!isSettableAppStateKey(key)) {
              throw new Error(`appSetState: unsupported key "${key}"`);
            }
          }
          act(() => h.setState(state as any));
          break;
        }
        case "appSetTool":
          act(() =>
            h.app.setActiveTool({ type: op.tool, locked: !!op.locked }),
          );
          break;
        case "appKey":
          // a key press (`KEYS` names or a character), with modifiers
          Keyboard.withModifierKeys(modifiersOf(op), () =>
            Keyboard.keyPress(op.key),
          );
          break;
        case "appFinalize":
          // Enter or Escape while drawing a multi-point line (`actionFinalize`)
          Keyboard.keyPress(op.key === "Escape" ? KEYS.ESCAPE : KEYS.ENTER);
          break;
        case "appExitTextEditor": {
          // Escape in the text editor a sticky note opens on pointer up
          const editor =
            document.querySelector<HTMLTextAreaElement>(TEXT_EDITOR_SELECTOR);
          if (!editor) {
            throw new Error("no text editor open");
          }
          Keyboard.exitTextEditor(editor);
          break;
        }
        // pointer events at scene coordinates (x, y), with modifiers
        case "appPointerDown":
          Keyboard.withModifierKeys(modifiersOf(op), () => pointerDown(op));
          extra.previousSelectedElementIds = Object.fromEntries(
            Object.keys(h.state.previousSelectedElementIds)
              .sort()
              .map((id) => [id, true]),
          );
          break;
        case "appPointerMove":
          Keyboard.withModifierKeys(modifiersOf(op), () => {
            const pointer = pointerFor(op);
            // a move without a pointer down is a hover
            buttons = pressed.has(pointerKey(op)) ? 1 : 0;
            pointer.moveTo(op.x, op.y);
          });
          break;
        case "appPointerUp":
          Keyboard.withModifierKeys(modifiersOf(op), () => pointerUp(op));
          extra.capture = captures > 0;
          break;
        case "appClick":
          Keyboard.withModifierKeys(modifiersOf(op), () => {
            pointerDown(op);
            pointerUp(op);
          });
          extra.capture = captures > 0;
          break;
        case "appDoubleClick":
          Keyboard.withModifierKeys(modifiersOf(op), () => {
            const pointer = pointerFor(op);
            buttons = 0;
            pointer.doubleClickAt(op.x, op.y);
          });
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
      if (goldenCase.recordDrawing || goldenCase.recordLinearEditor) {
        Object.assign(extra, drawingState(), {
          storeAction: strongestAction(macroActions),
          storeMicroActions: microActions,
        });
      }
      if (goldenCase.recordLinearEditor) {
        Object.assign(extra, linearEditorState());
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
