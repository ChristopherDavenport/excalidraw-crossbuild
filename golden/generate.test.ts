/**
 * Golden output generator. Runs the real upstream excalidraw code on every
 * case in golden/cases/*.json and writes golden/expected/<name>.json.
 *
 * golden/generate.sh copies this file to
 * golden/upstream/packages/excalidraw/tests/golden-harness/generate.test.ts so
 * it runs inside upstream's vitest environment (jsdom, vitest-canvas-mock,
 * isTestEnv() === true) and imports the packages exactly like upstream tests.
 * Edit the copy in golden/, never the one in golden/upstream.
 *
 * See golden/README.md for the case format and the op vocabulary.
 */
import fs from "fs";
import path from "path";

import { arrayToMap, cloneJSON, reseed } from "@excalidraw/common";
import {
  Scene,
  bumpVersion,
  dragSelectedElements,
  getContainerElement,
  getNonDeletedElements,
  mutateElement,
  redrawTextBoundingBox,
  syncInvalidIndices,
  syncMovedIndices,
  updateBoundElements,
} from "@excalidraw/element";

import type {
  ExcalidrawElement,
  ExcalidrawTextElement,
  NonDeletedExcalidrawElement,
  OrderedExcalidrawElement,
} from "@excalidraw/element/types";

import { cleanAppStateForExport } from "../../appState";
import { reconcileElements } from "../../data/reconcile";
import {
  bumpElementVersions,
  restoreAppState,
  restoreElements,
} from "../../data/restore";

// imports of the transform ops (see applyTransformOp)
import {
  LinearElementEditor,
  bindBindingElement,
  computeContainerDimensionForBoundText,
  fixBindingsAfterDeletion,
  getBoundTextMaxHeight,
  updateOriginalContainerCache,
  getBoundTextElementId,
  getCommonBounds,
  getStickyNoteLayout,
  isArrowElement,
  isNonDeletedElement,
  isStickyNoteElement,
  isTextElement,
  newElementWith,
  originalContainerCache,
  refreshTextDimensions,
  transformElements,
  unbindBindingElement,
  updateBoundPoint,
} from "@excalidraw/element";

import {
  actionChangeArrowType,
  actionChangeArrowhead,
  actionChangeBackgroundColor,
  actionChangeFillStyle,
  actionChangeFontFamily,
  actionChangeFontSize,
  actionChangeOpacity,
  actionChangeRoundness,
  actionChangeSloppiness,
  actionChangeStrokeColor,
  actionChangeStrokeStyle,
  actionChangeStrokeWidth,
  actionChangeTextAlign,
  actionChangeVerticalAlign,
  actionDecreaseFontSize,
  actionIncreaseFontSize,
} from "../../actions/actionProperties";
import { actionBindText, actionUnbindText } from "../../actions/actionBoundText";
import { getDefaultAppState } from "../../appState";

// imports of the actions ops (see applyActionsOp)
import {
  getFrameChildrenInsertionIndex,
  newArrowElement,
  newElement as newGenericElement,
  newEmbeddableElement,
  newFrameElement,
  newFreeDrawElement,
  newIframeElement,
  newImageElement,
  newLinearElement,
  newMagicFrameElement,
  newStickyNoteElement,
  newTextElement,
} from "@excalidraw/element";

import { actionDeleteSelected } from "../../actions/actionDeleteSelected";
import { actionDuplicateSelection } from "../../actions/actionDuplicateSelection";
import { actionGroup, actionUngroup } from "../../actions/actionGroup";
import {
  actionBringForward,
  actionBringToFront,
  actionSendBackward,
  actionSendToBack,
} from "../../actions/actionZindex";
import { getDefaultAppState as getDefaultActionsAppState } from "../../appState";
import { AppDuplicate } from "../../components/App.duplicate";
import { selectGroupsForSelectedElements } from "../../components/App.selection";

import type { RemoteExcalidrawElement } from "../../data/reconcile";
import type { AppState } from "../../types";

// HARNESS DEVIATION: in dev/test mode `reconcileElements` and
// `Scene.replaceAllElements` run a leading-edge, 60s-throttled fractional
// index validation that calls `syncInvalidIndices` on copies. Those copies
// draw from the shared PRNG, so whether a case's versionNonces shift depended
// on wall-clock time and on which case ran first. Production never runs the
// validation; neither do we. Only these two module-local validators use
// lodash.throttle among the modules the harness imports.
vi.mock("lodash.throttle", () => ({
  default: () => Object.assign(() => {}, { cancel: () => {}, flush: () => {} }),
}));

// HARNESS DEVIATION: `Scene.triggerUpdate` draws `randomInteger()` for its
// render-cache `sceneNonce` on construction and on every changing
// `scene.mutateElement`. That value is never persisted, but it advances the
// shared PRNG and so shifts every later `versionNonce`. We keep the callbacks
// and drop the draw so a port only has to mirror the draws that end up in
// element data (`mutateElement`, `bumpVersion`, ...).
(Scene.prototype as any).triggerUpdate = function triggerUpdate(this: any) {
  for (const callback of Array.from(this.callbacks as Set<() => void>)) {
    callback();
  }
};

const GOLDEN_DIR =
  process.env.GOLDEN_DIR ?? path.resolve(__dirname, "../../../../..");
const CASES_DIR = path.join(GOLDEN_DIR, "cases");
const EXPECTED_DIR = path.join(GOLDEN_DIR, "expected");
const UPSTREAM_COMMIT = fs
  .readFileSync(path.join(GOLDEN_DIR, "UPSTREAM_COMMIT"), "utf8")
  .trim();
const ONLY = process.env.GOLDEN_CASE;

type Op = { op: string; [key: string]: any };

type GoldenCase = {
  description: string;
  seed: number;
  input: any;
  ops: Op[];
};

type State = {
  elements: ExcalidrawElement[];
  appState: Record<string, any>;
  files: Record<string, any>;
};

type Step = {
  op: string;
  elements?: ExcalidrawElement[];
  appState?: Record<string, any>;
  files?: Record<string, any>;
  error?: string;
};

const getElement = (state: State, id: string) => {
  const element = state.elements.find((el) => el.id === id);
  if (!element) {
    throw new Error(`no element with id "${id}"`);
  }
  return element;
};

/** what `scene.getNonDeletedElementsMap()` returns, without building a Scene */
const nonDeletedElementsMap = (elements: readonly ExcalidrawElement[]) =>
  getNonDeletedElements(elements).elementsMap;

const selectedElementIds = (ids: readonly string[]) =>
  Object.fromEntries(ids.map((id) => [id, true as const]));

// ---------------------------------------------------------------------------
// transform ops (resize/rotate, property actions, text editing, text and
// arrow binding): see "Transform ops" in golden/README.md
// ---------------------------------------------------------------------------

const TRANSFORM_ACTIONS: Record<string, any> = {
  changeStrokeColor: actionChangeStrokeColor,
  changeBackgroundColor: actionChangeBackgroundColor,
  changeFillStyle: actionChangeFillStyle,
  changeStrokeWidth: actionChangeStrokeWidth,
  changeSloppiness: actionChangeSloppiness,
  changeStrokeStyle: actionChangeStrokeStyle,
  changeOpacity: actionChangeOpacity,
  changeFontSize: actionChangeFontSize,
  increaseFontSize: actionIncreaseFontSize,
  decreaseFontSize: actionDecreaseFontSize,
  changeFontFamily: actionChangeFontFamily,
  changeTextAlign: actionChangeTextAlign,
  changeVerticalAlign: actionChangeVerticalAlign,
  changeRoundness: actionChangeRoundness,
  changeArrowhead: actionChangeArrowhead,
  changeArrowType: actionChangeArrowType,
};

/** the parts of `App` the ported action `perform`s use */
const transformApp = (scene: Scene, appState: Record<string, any>) => {
  // every font face counts as loaded: `check` passes, `load` finds nothing new
  const fonts: any = {
    check: () => true,
    load: () => Promise.resolve([]),
    [Symbol.iterator]: function* () {},
  };
  return {
    scene,
    state: appState,
    renderEnvironment: undefined,
    editorInterface: { formFactor: "desktop" },
    props: { ownerDocument: { fonts } },
    fonts: {
      instance: {
        isFamilyLoaded: () => true,
        retryFailedFontFaces: () => {},
        onLoaded: () => {},
        runSceneRepair: (fn: () => void) => fn(),
      },
      repairTextOnFontLoad: () => {},
    },
    dismissLinearEditor: () => {},
  } as any;
};

const transformAppState = (state: State, op: Op) => ({
  ...getDefaultAppState(),
  selectedElementIds: selectedElementIds(op.ids ?? []),
  editingTextElement: op.editingTextId
    ? getElement(state, op.editingTextId)
    : null,
});

const applyTransformOp = (state: State, op: Op) => {
  switch (op.op) {
    // App.selectionTool.ts resize/rotate drag: one transformElements call per
    // pointer position, all against the pointer-down snapshot
    case "transform": {
      const scene = new Scene(state.elements, { skipValidation: true });
      const originalElements = new Map(
        scene
          .getNonDeletedElements()
          .map((element) => [element.id, cloneJSON(element)]),
      );
      const selected = scene.getSelectedElements({
        selectedElementIds: selectedElementIds(op.ids),
      });
      const [x1, y1, x2, y2] = getCommonBounds(selected);
      const pointers: [number, number][] = op.pointers ?? [op.pointer];
      for (const [pointerX, pointerY] of pointers) {
        transformElements(
          originalElements as any,
          op.handle,
          selected,
          scene,
          op.discrete ?? false,
          op.fromCenter ?? false,
          op.keepAspectRatio ?? false,
          pointerX,
          pointerY,
          (x1 + x2) / 2,
          (y1 + y2) / 2,
        );
      }
      return;
    }
    case "changeProperty": {
      const action = TRANSFORM_ACTIONS[op.action];
      if (!action) {
        throw new Error(`unknown action "${op.action}"`);
      }
      const scene = new Scene(state.elements, { skipValidation: true });
      const appState = transformAppState(state, op);
      const result = action.perform(
        state.elements,
        appState,
        cloneJSON(op.value ?? null),
        transformApp(scene, appState),
      );
      if (result && result.elements) {
        state.elements = [...result.elements];
      }
      return;
    }
    case "bindText":
    case "unbindText": {
      const scene = new Scene(state.elements, { skipValidation: true });
      const appState = transformAppState(state, op);
      const action = op.op === "bindText" ? actionBindText : actionUnbindText;
      const result = action.perform(
        state.elements,
        appState as any,
        null,
        transformApp(scene, appState),
      );
      if (result && result.elements) {
        state.elements = [...result.elements];
      }
      return;
    }
    // App.text.ts handleTextWysiwyg: onChange(text), then the editor's
    // handleSubmit (textWysiwyg.tsx), then onSubmit; transcribed, as these
    // are closures inside the App (the view-dependent max width is `maxWidth`)
    case "updateText": {
      const scene = new Scene(state.elements, { skipValidation: true });
      const element = scene.getElement(op.id) as ExcalidrawTextElement;
      const elementsMap = scene.getElementsMapIncludingDeleted();
      const text: string = op.text;
      const maxWidth: number | undefined = op.maxWidth ?? undefined;

      const updateElement = (nextOriginalText: string, isDeleted: boolean) => {
        const latestTextElement = scene.getElement(
          element.id,
        ) as ExcalidrawTextElement;
        if (
          !latestTextElement ||
          !isTextElement(latestTextElement) ||
          latestTextElement.isDeleted
        ) {
          return;
        }
        const container = getContainerElement(latestTextElement, elementsMap);
        const stickyContainer =
          container && isStickyNoteElement(container) ? container : null;
        const stickyLayout = stickyContainer
          ? getStickyNoteLayout(stickyContainer, latestTextElement, {
              originalText: nextOriginalText,
            })
          : null;
        scene.replaceAllElements([
          ...scene.getElementsIncludingDeleted().map((_element) => {
            if (
              stickyLayout &&
              _element.id === stickyContainer?.id &&
              isStickyNoteElement(_element)
            ) {
              return newElementWith(_element, stickyLayout.container);
            }
            if (
              _element.id === latestTextElement.id &&
              isTextElement(_element)
            ) {
              return newElementWith(_element, {
                originalText: nextOriginalText,
                isDeleted: isDeleted ?? _element.isDeleted,
                ...(stickyLayout?.text ??
                  refreshTextDimensions(
                    _element,
                    getContainerElement(_element, elementsMap),
                    elementsMap,
                    nextOriginalText,
                    maxWidth,
                  )),
              });
            }
            return _element;
          }),
        ]);
        if (stickyContainer) {
          const latestContainer = scene.getNonDeletedElement(
            stickyContainer.id,
          );
          if (latestContainer) {
            updateBoundElements(latestContainer, scene);
          }
        }
      };

      // onChange
      updateElement(text, false);
      if (isNonDeletedElement(element)) {
        updateBoundElements(element, scene);
      }

      // `fitContainer`: the persisted part of textWysiwyg's
      // updateWysiwygStyle, which runs after each change (transcribed;
      // textPropertiesUpdated is taken as false, i.e. the font didn't change
      // mid-edit). Grows the container to fit, or shrinks it back toward
      // its height when editing began.
      if (op.fitContainer) {
        const updated = scene.getNonDeletedElement(element.id) as
          | ExcalidrawTextElement
          | undefined;
        const container =
          updated &&
          updated.containerId &&
          getContainerElement(updated, scene.getNonDeletedElementsMap());
        if (
          updated &&
          container &&
          !isArrowElement(container) &&
          !isStickyNoteElement(container)
        ) {
          const maxHeight = getBoundTextMaxHeight(container, updated as any);
          const original =
            originalContainerCache[container.id] ??
            updateOriginalContainerCache(container.id, container.height);
          if (
            updated.height > maxHeight ||
            (container.height > original.height && updated.height < maxHeight)
          ) {
            scene.mutateElement(container, {
              height: computeContainerDimensionForBoundText(
                updated.height,
                container.type,
              ),
            });
            updateBoundElements(container, scene);
          }
        }
      }

      // handleSubmit
      const updatedElement = scene.getElement(
        element.id,
      ) as ExcalidrawTextElement;
      const container =
        updatedElement && !updatedElement.isDeleted
          ? getContainerElement(
              updatedElement,
              scene.getNonDeletedElementsMap(),
            )
          : null;
      if (updatedElement && container) {
        if (text.trim()) {
          const boundTextElementId = getBoundTextElementId(container);
          if (!boundTextElementId || boundTextElementId !== element.id) {
            scene.mutateElement(container, {
              boundElements: (container.boundElements || []).concat({
                type: "text",
                id: element.id,
              }),
            });
          } else if (isArrowElement(container)) {
            bumpVersion(container);
          }
        } else {
          scene.mutateElement(container, {
            boundElements: container.boundElements?.filter(
              (ele) => !isTextElement(ele as any),
            ),
          });
        }
        redrawTextBoundingBox(updatedElement, container, scene);
      }

      // onSubmit
      const isDeleted = !text.trim();
      updateElement(text, isDeleted);
      if (isDeleted) {
        fixBindingsAfterDeletion(scene.getNonDeletedElements(), [element]);
      }
      state.elements = [...scene.getElementsIncludingDeleted()];
      return;
    }
    case "bindArrow":
    case "bindArrowEnd": {
      const scene = new Scene(state.elements, { skipValidation: true });
      const arrow = getElement(state, op.arrowId) as any;
      const target = getElement(state, op.targetId) as any;
      bindBindingElement(
        arrow,
        target,
        op.mode,
        op.startOrEnd,
        scene,
        { value: 1 } as any,
        op.focusPoint ?? undefined,
      );
      if (op.op === "bindArrowEnd") {
        // the focus-point branch of bindOrUnbindBindingElement
        const index =
          op.startOrEnd === "start" ? 0 : arrow.points.length - 1;
        const updates = new Map();
        updates.set(index, {
          point:
            updateBoundPoint(
              arrow,
              op.startOrEnd === "start" ? "startBinding" : "endBinding",
              op.startOrEnd === "start" ? arrow.startBinding : arrow.endBinding,
              target,
              scene.getNonDeletedElementsMap(),
            ) || arrow.points[index],
        });
        LinearElementEditor.movePoints(arrow, scene, updates);
      }
      return;
    }
    case "unbindArrow": {
      const scene = new Scene(state.elements, { skipValidation: true });
      unbindBindingElement(
        getElement(state, op.arrowId) as any,
        op.startOrEnd,
        scene,
      );
      return;
    }
    default:
      throw new Error(`unknown transform op "${op.op}"`);
  }
};

// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// actions ops (element constructors, insertion, paste, delete, duplicate,
// z-order, group/ungroup): see "Actions ops" in golden/README.md
// ---------------------------------------------------------------------------

const ZINDEX_ACTIONS: Record<string, any> = {
  sendBackward: actionSendBackward,
  bringForward: actionBringForward,
  sendToBack: actionSendToBack,
  bringToFront: actionBringToFront,
};

/** the constructor the editor uses for each element type */
const newElementOfType = (type: string, opts: any): ExcalidrawElement => {
  switch (type) {
    case "text":
      return newTextElement(opts);
    case "line":
      return newLinearElement({ ...opts, type: "line" });
    case "arrow":
      return newArrowElement({ ...opts, type: "arrow" });
    case "freedraw":
      return newFreeDrawElement({
        simulatePressure: false,
        ...opts,
        type: "freedraw",
      });
    case "image":
      return newImageElement({ ...opts, type: "image" });
    case "frame":
      return newFrameElement(opts);
    case "magicframe":
      return newMagicFrameElement(opts);
    case "embeddable":
      return newEmbeddableElement({ ...opts, type: "embeddable" });
    case "iframe":
      return newIframeElement({ ...opts, type: "iframe" });
    case "stickynote":
      return newStickyNoteElement({ ...opts, type: "stickynote" });
    default:
      return newGenericElement({ ...opts, type });
  }
};

/**
 * The appState an action sees after the user selected `selectedElementIds`
 * (while editing `editingGroupId`): the selection extended to whole groups,
 * as the editor's selection does.
 */
const actionsAppState = (state: State, op: Op): AppState => {
  selectGroupsForSelectedElements.clearCache();
  const appState = {
    ...getDefaultActionsAppState(),
    editingGroupId: op.editingGroupId ?? null,
    selectedElementIds: selectedElementIds(op.selectedElementIds ?? []),
  } as AppState;
  return {
    ...appState,
    ...selectGroupsForSelectedElements(
      appState,
      getNonDeletedElements(state.elements),
      appState,
      null,
    ),
  } as AppState;
};

/**
 * Mirrors `actionManager.executeAction(action)`: `action.perform(elements,
 * appState, formData, app)`, then `syncActionResult`'s
 * `scene.replaceAllElements(result.elements)`.
 */
const performAction = (state: State, action: any, op: Op, formData?: any) => {
  const scene = new Scene(state.elements, { skipValidation: true });
  const appState = actionsAppState(state, op);
  const app = {
    scene,
    state: appState,
    props: {},
    fonts: { onElementsDuplicated: () => {} },
    // HARNESS DEVIATION: advancing the list markers of duplicated texts is a
    // separate, later undo step in the app (after the commit); not run here
    duplicate: { advanceListMarkers: () => {} },
  } as any;
  const result = action.perform(
    scene.getElementsIncludingDeleted(),
    appState,
    formData ?? null,
    app,
  );
  if (result && result.elements) {
    scene.replaceAllElements(result.elements);
    state.elements = [...scene.getElementsIncludingDeleted()];
  }
};

const applyActionsOp = (state: State, op: Op) => {
  switch (op.op) {
    // a constructor from newElement.ts, then App.insertNewElements([element])
    case "newElement": {
      const element = newElementOfType(op.type, cloneJSON(op.opts ?? {}));
      const scene = new Scene(state.elements, { skipValidation: true });
      const insertionIndex = element.frameId
        ? getFrameChildrenInsertionIndex(
            scene.getElementsIncludingDeleted(),
            element.frameId,
          )
        : null;
      scene.insertElementsAtIndex([element], insertionIndex);
      state.elements = [...scene.getElementsIncludingDeleted()];
      return;
    }
    // Scene.insertElementsAtIndex(elements, index)
    case "insertElements": {
      const scene = new Scene(state.elements, { skipValidation: true });
      scene.insertElementsAtIndex(cloneJSON(op.elements), op.index ?? null);
      state.elements = [...scene.getElementsIncludingDeleted()];
      return;
    }
    // App.addElementsFromPasteOrLibrary: restoreElements, then
    // AppDuplicate.duplicateAtSceneCoords at scene coords (x, y), then
    // scene.replaceAllElements. No frame under the paste position.
    case "paste": {
      const scene = new Scene(state.elements, { skipValidation: true });
      const elements = restoreElements(cloneJSON(op.elements), null, {
        deleteInvisibleElements: true,
      });
      const app = {
        scene,
        props: {},
        getEffectiveGridSize: () => op.gridSize ?? null,
        getTopLayerFrameAtSceneCoords: () => null,
      } as any;
      const duplication = new AppDuplicate(app, {
        getPointerCount: () => 0,
      }).duplicateAtSceneCoords(
        elements,
        { x: op.x, y: op.y },
        {
          retainSeed: op.retainSeed,
          preserveFrameChildrenOrder: op.preserveFrameChildrenOrder,
        },
      );
      if (duplication) {
        scene.replaceAllElements(duplication.nextElements);
        state.elements = [...scene.getElementsIncludingDeleted()];
      }
      return;
    }
    case "deleteSelected": {
      performAction(state, actionDeleteSelected, op, {
        withFrameChildren: op.withFrameChildren ?? false,
      });
      return;
    }
    case "duplicateSelection": {
      performAction(state, actionDuplicateSelection, op);
      return;
    }
    case "zindex": {
      const action = ZINDEX_ACTIONS[op.action];
      if (!action) {
        throw new Error(`unknown zindex action "${op.action}"`);
      }
      performAction(state, action, op);
      return;
    }
    case "group": {
      performAction(state, actionGroup, op);
      return;
    }
    case "ungroup": {
      performAction(state, actionUngroup, op);
      return;
    }
  }
};

/** returns true when the step should carry appState and files */
const applyOp = (state: State, op: Op): boolean => {
  switch (op.op) {
    // data/blob.ts `loadSceneOrLibraryFromBlob`
    case "restore": {
      const localElements = op.localElements ?? null;
      state.elements = restoreElements(state.elements, localElements, {
        refreshDimensions: op.refreshDimensions ?? false,
        repairBindings: op.repairBindings ?? true,
        deleteInvisibleElements: op.deleteInvisibleElements ?? true,
      });
      state.appState = cleanAppStateForExport(
        restoreAppState(
          {
            theme: undefined,
            fileHandle: null,
            ...cleanAppStateForExport(state.appState || {}),
          } as any,
          null,
        ),
      );
      state.files = state.files || {};
      return true;
    }
    case "syncInvalidIndices": {
      syncInvalidIndices(state.elements);
      return false;
    }
    case "reorder": {
      // harness-only: put the elements into the given array (z-) order
      const ids: string[] = op.ids;
      if (
        ids.length !== state.elements.length ||
        new Set(ids).size !== ids.length
      ) {
        throw new Error("reorder: ids must be a permutation of all elements");
      }
      state.elements = ids.map((id) => getElement(state, id));
      return false;
    }
    case "syncMovedIndices": {
      const moved = (op.ids as string[]).map((id) => getElement(state, id));
      syncMovedIndices(state.elements, arrayToMap(moved));
      return false;
    }
    case "mutate": {
      const element = getElement(state, op.id);
      mutateElement(
        element as any,
        nonDeletedElementsMap(state.elements),
        cloneJSON(op.updates),
        op.options,
      );
      return false;
    }
    case "updateBoundElements": {
      const scene = new Scene(state.elements, { skipValidation: true });
      const element = getElement(state, op.id) as NonDeletedExcalidrawElement;
      updateBoundElements(element, scene, {
        simultaneouslyUpdated: op.simultaneouslyUpdated
          ? scene.getSelectedElements({
              selectedElementIds: selectedElementIds(op.simultaneouslyUpdated),
            })
          : undefined,
      });
      return false;
    }
    case "redrawTextBoundingBox": {
      const scene = new Scene(state.elements, { skipValidation: true });
      const text = getElement(state, op.textId) as ExcalidrawTextElement;
      const container =
        "containerId" in op
          ? op.containerId === null
            ? null
            : getElement(state, op.containerId)
          : getContainerElement(text, scene.getNonDeletedElementsMap());
      redrawTextBoundingBox(text, container, scene);
      return false;
    }
    case "moveElements": {
      // packages/excalidraw/components/App.selectionTool.ts drag handler:
      // originalElements = deep copies of all non-deleted elements at
      // pointer down; no snapping; no grid (as when holding Ctrl/Cmd).
      const scene = new Scene(state.elements, { skipValidation: true });
      const originalElements = new Map(
        scene
          .getNonDeletedElements()
          .map((element) => [element.id, cloneJSON(element)]),
      );
      const selected = scene.getSelectedElements({
        selectedElementIds: selectedElementIds(op.ids),
      });
      dragSelectedElements(
        { originalElements } as any,
        selected,
        { x: op.dx, y: op.dy },
        scene,
        { x: 0, y: 0 },
        op.gridSize ?? null,
      );
      return false;
    }
    case "reconcile": {
      const local = cloneJSON(op.local ?? state.elements);
      const remote = cloneJSON(op.remote) as RemoteExcalidrawElement[];
      const localAppState = {
        resizingElement: op.localAppState?.resizingElementId
          ? { id: op.localAppState.resizingElementId }
          : null,
        newElement: op.localAppState?.newElementId
          ? { id: op.localAppState.newElementId }
          : null,
      } as unknown as AppState;
      state.elements = reconcileElements(
        local as OrderedExcalidrawElement[],
        remote,
        localAppState,
      );
      return false;
    }
    case "bumpElementVersions": {
      state.elements = bumpElementVersions(
        state.elements,
        cloneJSON(op.localElements),
      );
      return false;
    }
    case "bumpVersion": {
      const element = getElement(state, op.id);
      bumpVersion(element as any, op.version);
      return false;
    }
    // transform ops
    case "transform":
    case "changeProperty":
    case "updateText":
    case "bindText":
    case "unbindText":
    case "bindArrow":
    case "bindArrowEnd":
    case "unbindArrow": {
      applyTransformOp(state, op);
      return false;
    }
    // actions ops
    case "newElement":
    case "insertElements":
    case "paste":
    case "deleteSelected":
    case "duplicateSelection":
    case "zindex":
    case "group":
    case "ungroup": {
      applyActionsOp(state, op);
      return false;
    }
    default:
      throw new Error(`unknown op "${op.op}"`);
  }
};

const runCase = (goldenCase: GoldenCase) => {
  reseed(goldenCase.seed);
  // module-level state read by the unbindText op: start each run without it
  for (const id of Object.keys(originalContainerCache)) {
    delete originalContainerCache[id];
  }

  const input = cloneJSON(goldenCase.input);
  const isSceneFile = !Array.isArray(input);
  const state: State = {
    elements: isSceneFile ? input.elements ?? [] : input,
    appState: isSceneFile ? input.appState ?? {} : {},
    files: isSceneFile ? input.files ?? {} : {},
  };

  const steps: Step[] = [];
  for (const op of goldenCase.ops) {
    try {
      const withAppState = applyOp(state, op);
      steps.push({
        op: op.op,
        elements: cloneJSON(state.elements),
        ...(withAppState
          ? { appState: cloneJSON(state.appState), files: cloneJSON(state.files) }
          : {}),
      });
    } catch (error: any) {
      steps.push({ op: op.op, error: String(error?.message ?? error) });
      break;
    }
  }
  return steps;
};

const caseFiles = fs
  .readdirSync(CASES_DIR)
  .filter((file) => file.endsWith(".json"))
  .filter((file) => !ONLY || file === `${ONLY}.json`)
  .sort();

describe("golden", () => {
  fs.mkdirSync(EXPECTED_DIR, { recursive: true });

  for (const file of caseFiles) {
    const name = file.replace(/\.json$/, "");

    it(name, () => {
      const goldenCase: GoldenCase = JSON.parse(
        fs.readFileSync(path.join(CASES_DIR, file), "utf8"),
      );

      const steps = runCase(goldenCase);
      // a second run must give the same output, otherwise some value is not
      // driven by reseed()/isTestEnv() and has to be masked by the consumer
      const again = runCase(goldenCase);
      expect(JSON.stringify(again)).toEqual(JSON.stringify(steps));

      const expected = {
        description: goldenCase.description,
        seed: goldenCase.seed,
        upstreamCommit: UPSTREAM_COMMIT,
        steps,
      };
      fs.writeFileSync(
        path.join(EXPECTED_DIR, file),
        `${JSON.stringify(expected, null, 2)}\n`,
      );
    });
  }
});
