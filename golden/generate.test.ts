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

import {
  CaptureUpdateAction,
  History,
  Store,
  getObservedAppState,
} from "@excalidraw/history";
import { orderByFractionalIndex } from "@excalidraw/element";

import type { SceneElementsMap } from "@excalidraw/element/types";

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
/** GOLDEN_CASE names one case, or several with a trailing `*` (a prefix) */
const isSelected = (file: string) =>
  !ONLY ||
  (ONLY.endsWith("*")
    ? file.startsWith(ONLY.slice(0, -1))
    : file === `${ONLY}.json`);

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
  /** created by the first history op (see "History ops" in README.md) */
  history?: HistoryState;
  /** what the last op returned, recorded in its step (transformHandles ops) */
  result?: unknown;
};

type HistoryState = {
  store: Store;
  history: History;
  /** the editor's state as the store and history see it (HistoryAppState) */
  appState: Record<string, any>;
  /** store increments emitted since the last step */
  increments: any[];
};

type Step = {
  op: string;
  elements?: ExcalidrawElement[];
  appState?: Record<string, any>;
  files?: Record<string, any>;
  history?: Record<string, any>;
  /** what the op returned (transformHandles ops) */
  result?: unknown;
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
// scene.getNonDeletedElementsMap()
const nonDeletedElementsMap = (elements: readonly ExcalidrawElement[]) =>
  arrayToMap(getNonDeletedElements(elements));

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
    // actionCopy (its selection: groups, bound text, frame children) and
    // serializeAsClipboardJSON, then the "paste" op with the clipboard's
    // elements at (x, y)
    case "copyPaste": {
      const appState = actionsAppState(state, op);
      const scene = new Scene(state.elements, { skipValidation: true });
      const selected = scene.getSelectedElements({
        selectedElementIds: appState.selectedElementIds,
        includeBoundTextElement: true,
        includeElementsInFrames: true,
      });
      const clipboard = JSON.parse(
        serializeAsClipboardJSON({ elements: selected, files: state.files }),
      );
      applyActionsOp(state, { ...op, op: "paste", elements: clipboard.elements });
      return;
    }
    // App.addElementsFromPasteOrLibrary: restoreElements, then
    // AppDuplicate.duplicateAtSceneCoords at scene coords (x, y), then
    // scene.replaceAllElements. The pasted elements join the frame under
    // the paste position (see topLayerFrameAt), as at zoom 1 with nothing
    // selected.
    case "paste": {
      const scene = new Scene(state.elements, { skipValidation: true });
      const elements = restoreElements(cloneJSON(op.elements), null, {
        deleteInvisibleElements: true,
      });
      const app = {
        scene,
        props: {},
        getEffectiveGridSize: () => op.gridSize ?? null,
        getTopLayerFrameAtSceneCoords: (coords: { x: number; y: number }) =>
          topLayerFrameAt(scene, getDefaultActionsAppState(), coords),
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

// ---------------------------------------------------------------------------
// frames ops (frame membership by geometry: the frame under a point, and
// the membership updates after a drag, a resize and drawing a frame): see
// "Frames ops" in golden/README.md
// ---------------------------------------------------------------------------

import { DEFAULT_COLLISION_THRESHOLD } from "@excalidraw/common";
import { pointFrom } from "@excalidraw/math";
import {
  addElementsToFrame as framesAddElementsToFrame,
  getCommonFrameId,
  getContainingFrame,
  getElementsInNewFrame,
  getElementsInResizingFrame,
  hasBoundingBox,
  hitElementBoundText,
  hitElementBoundingBox,
  hitElementItself,
  isCursorInFrame,
  isFrameClippable,
  isFrameLikeElement,
  isIframeLikeElement,
  replaceAllElementsInFrame,
  updateFrameMembershipOfSelectedElements,
} from "@excalidraw/element";
import { AppSelectionTool } from "../../components/App.selectionTool";

/**
 * `App.getTopLayerFrameAtSceneCoords(sceneCoords, opts)` with
 * `getElementsAtPosition`, `hitElement` and `isClippedByFrameAt`
 * (`components/App.tsx`), TRANSCRIBED: they are methods of the App
 * component. The editor is at `appState.zoom` on a desktop.
 * HARNESS DEVIATION: frames' name labels are not hit tested
 * (`frameNameBoundsCache` depends on the rendered view).
 */
const topLayerFrameAt = (
  scene: Scene,
  appState: Record<string, any>,
  sceneCoords: { x: number; y: number },
  opts?: {
    excludeElementIds?: Record<string, true>;
    currentFrameId?: string | null;
  },
) => {
  const elementsMap = scene.getNonDeletedElementsMap();
  const editorInterface = { userAgent: { isMobileDevice: false } } as any;
  const getElementHitThreshold = (element: ExcalidrawElement) =>
    Math.max(
      element.strokeWidth / 2 + 0.1,
      0.85 * (DEFAULT_COLLISION_THRESHOLD / appState.zoom.value),
    );
  const hitElement = (x: number, y: number, element: any) => {
    if (
      appState.selectedElementIds[element.id] &&
      hasBoundingBox([element], appState as any, editorInterface)
    ) {
      if (
        hitElementBoundingBox(
          pointFrom(x, y),
          element,
          elementsMap,
          getElementHitThreshold(element),
        )
      ) {
        return true;
      }
    }
    if (hitElementBoundText(pointFrom(x, y), element, elementsMap)) {
      return true;
    }
    return hitElementItself({
      point: pointFrom(x, y),
      element,
      threshold: getElementHitThreshold(element),
      elementsMap,
      frameNameBound: null,
    });
  };
  const isClippedByFrameAt = (x: number, y: number, element: any) => {
    const containingFrame = getContainingFrame(element, elementsMap);
    return (
      !!containingFrame &&
      appState.frameRendering.enabled &&
      appState.frameRendering.clip &&
      !isIframeLikeElement(element) &&
      isFrameClippable(element, elementsMap) &&
      !isCursorInFrame({ x, y }, containingFrame as any, elementsMap)
    );
  };
  // getElementsAtPosition(x, y, {includeLockedElements: true})
  const getElementsAtPosition = (x: number, y: number) => {
    const iframeLikes: any[] = [];
    return scene
      .getNonDeletedElements()
      .filter((element) => !(isTextElement(element) && element.containerId))
      .filter((el) => hitElement(x, y, el))
      .filter((element) => !isClippedByFrameAt(x, y, element))
      .filter((el) => {
        if (isIframeLikeElement(el)) {
          iframeLikes.push(el);
          return false;
        }
        return true;
      })
      .concat(iframeLikes);
  };

  const framesUnderCursor = scene
    .getNonDeletedFramesLikes()
    .filter(
      (frame) =>
        !frame.locked && isCursorInFrame(sceneCoords, frame, elementsMap),
    );
  if (!framesUnderCursor.length) {
    return null;
  }
  const topLayerFrame = framesUnderCursor.at(-1)!;
  const hit = getElementsAtPosition(sceneCoords.x, sceneCoords.y).findLast(
    (element) => !opts?.excludeElementIds?.[element.id],
  );
  if (hit) {
    if (isFrameLikeElement(hit) && !hit.locked) {
      return topLayerFrame;
    }
    const hitElementIndex = scene.getElementIndex(hit.id);
    const topLayerFrameIndex = scene.getElementIndex(topLayerFrame.id);
    if (
      hitElementIndex !== -1 &&
      topLayerFrameIndex !== -1 &&
      hitElementIndex <= topLayerFrameIndex
    ) {
      return topLayerFrame;
    }
    const currentFrame = opts?.currentFrameId
      ? framesUnderCursor.find((frame) => frame.id === opts.currentFrameId) ??
        null
      : null;
    if (currentFrame) {
      return currentFrame;
    }
    return hit.frameId
      ? framesUnderCursor.find((frame) => frame.id === hit.frameId) ?? null
      : null;
  }
  return topLayerFrame;
};

const applyFramesOp = (state: State, op: Op) => {
  switch (op.op) {
    // App.selectionTool.ts handleSelectionDragOnPointerUp, run on the real
    // AppSelectionTool with an App stub: the drop at scene coords
    // `pointer` after a `moveElements` of the selection. The state is the
    // one the drag left: selection (extended to groups), editingGroupId,
    // selectedElementsAreBeingDragged and the frameToHighlight the last
    // pointermove set (the frame under `pointer`, unless a frame is
    // dragged).
    case "dropSelection": {
      const scene = new Scene(state.elements, { skipValidation: true });
      const appState: Record<string, any> = {
        ...actionsAppState(state, op),
        selectedElementsAreBeingDragged: true,
        // the viewport at the scene origin: client coords are scene coords
        offsetLeft: 0,
        offsetTop: 0,
      };
      const selected = scene.getSelectedElements(appState as any);
      const [x, y]: [number, number] = op.pointer;
      const opts = {
        currentFrameId: getCommonFrameId(selected),
        excludeElementIds: appState.selectedElementIds,
      };
      appState.frameToHighlight = selected.some((e) => isFrameLikeElement(e))
        ? null
        : topLayerFrameAt(scene, appState, { x, y }, opts);
      const app = {
        scene,
        state: appState,
        setState: () => {},
        getTopLayerFrameAtSceneCoords: (
          sceneCoords: { x: number; y: number },
          frameOpts?: any,
        ) => topLayerFrameAt(scene, appState, sceneCoords, frameOpts),
      } as any;
      new AppSelectionTool(app).handleSelectionDragOnPointerUp({
        clientX: x,
        clientY: y,
      } as any);
      state.elements = [...scene.getElementsIncludingDeleted()];
      return;
    }
    // App.tsx handleCanvasPointerUp, `pointerDownState.resize.isResizing`
    // (transcribed), after a `transform` of the selection
    case "resizeFrameMembership": {
      const scene = new Scene(state.elements, { skipValidation: true });
      const appState = actionsAppState(state, op);
      const elementsMap = scene.getNonDeletedElementsMap();
      let nextElements = updateFrameMembershipOfSelectedElements(
        scene.getElementsIncludingDeleted(),
        appState,
        { scene } as any,
      );
      const selectedFrames = scene
        .getSelectedElements(appState)
        .filter(isFrameLikeElement);
      for (const frame of selectedFrames) {
        nextElements = replaceAllElementsInFrame(
          nextElements,
          getElementsInResizingFrame(
            scene.getElementsIncludingDeleted(),
            frame,
            appState,
            elementsMap,
          ),
          frame,
        );
      }
      scene.replaceAllElements(nextElements);
      state.elements = [...scene.getElementsIncludingDeleted()];
      return;
    }
    // App.tsx handleCanvasPointerUp for a newly drawn frame `frameId`
    // (transcribed)
    case "newFrameMembership": {
      const scene = new Scene(state.elements, { skipValidation: true });
      const frame = getElement(state, op.frameId) as any;
      const elementsInsideFrame = getElementsInNewFrame(
        scene.getElementsIncludingDeleted(),
        frame,
        scene.getNonDeletedElementsMap(),
      );
      scene.replaceAllElements(
        framesAddElementsToFrame(
          scene.getElementsMapIncludingDeleted(),
          elementsInsideFrame,
          frame,
        ),
      );
      state.elements = [...scene.getElementsIncludingDeleted()];
      return;
    }
    // updateFrameMembershipOfSelectedElements(elements, appState, app)
    // (element/src/frame.ts) on its own; no commit
    case "updateFrameMembership": {
      const scene = new Scene(state.elements, { skipValidation: true });
      const appState = {
        selectedElementIds: selectedElementIds(op.selectedElementIds ?? []),
        selectedElementsAreBeingDragged: op.dragging ?? false,
        frameToHighlight: op.frameToHighlightId
          ? getElement(state, op.frameToHighlightId)
          : null,
        editingGroupId: op.editingGroupId ?? null,
      };
      updateFrameMembershipOfSelectedElements(
        state.elements,
        appState as any,
        { scene } as any,
      );
      return;
    }
  }
};


// ---------------------------------------------------------------------------
// history ops (store commits, undo, redo): see "History ops" in
// golden/README.md
// ---------------------------------------------------------------------------

/** the observed part of getDefaultAppState() (with a fixed name) */
const defaultHistoryAppState = () => ({
  name: null,
  editingGroupId: null,
  viewBackgroundColor: "#ffffff",
  selectedElementIds: {},
  selectedGroupIds: {},
  selectedLinearElement: null,
  croppingElementId: null,
  activeLockedId: null,
  lockedMultiSelections: {},
});

/**
 * The store and history as App wires them: durable increments are recorded
 * by history, and every increment is collected (an `onIncrement` host).
 */
const getHistory = (state: State): HistoryState => {
  if (!state.history) {
    const historyState: any = {
      appState: defaultHistoryAppState(),
      increments: [],
    };
    historyState.store = new Store({
      scene: {
        getElementsMapIncludingDeleted: () =>
          arrayToMap(state.elements) as SceneElementsMap,
      },
      get state() {
        return historyState.appState;
      },
    } as any);
    historyState.history = new History(historyState.store);
    historyState.store.onDurableIncrementEmitter.on((increment: any) =>
      historyState.history.record(increment.delta),
    );
    historyState.store.onStoreIncrementEmitter.on((increment: any) =>
      historyState.increments.push(increment),
    );
    state.history = historyState;
  }
  return state.history!;
};

const captureUpdateOf = (name: string) => {
  const action = (CaptureUpdateAction as any)[name];
  if (!action) {
    throw new Error(`unknown captureUpdate "${name}"`);
  }
  return action;
};

/** componentDidUpdate's `store.commit(elementsMap, this.state)` */
const commitStore = (state: State) => {
  const historyState = getHistory(state);
  historyState.store.commit(
    arrayToMap(state.elements) as SceneElementsMap,
    historyState.appState as any,
  );
};

const applyHistoryOp = (state: State, op: Op) => {
  const historyState = getHistory(state);
  switch (op.op) {
    // API.updateScene({elements, captureUpdate}) (App.updateScene), then the
    // commit of the update. Each entry of `elements` is an element, or
    // `{id, with}`: `newElementWith(<current element id>, with)`.
    case "updateScene": {
      const nextElements = (op.elements as any[]).map((entry) =>
        entry.with
          ? newElementWith(getElement(state, entry.id) as any, cloneJSON(entry.with))
          : cloneJSON(entry),
      );
      if (op.captureUpdate) {
        historyState.store.scheduleMicroAction({
          action: captureUpdateOf(op.captureUpdate),
          elements: nextElements,
          appState: undefined,
        });
      }
      state.elements = syncInvalidIndices(nextElements);
      commitStore(state);
      return;
    }
    // this.setState(appState): no commit
    case "setAppState": {
      historyState.appState = { ...historyState.appState, ...op.appState };
      return;
    }
    // store.scheduleAction(captureUpdate), then the commit of the update
    case "commit": {
      if (op.captureUpdate) {
        historyState.store.scheduleAction(captureUpdateOf(op.captureUpdate));
      }
      commitStore(state);
      return;
    }
    // actionUndo / actionRedo (actionHistory.tsx: executeHistoryAction), then
    // syncActionResult (scene.replaceAllElements, setState) and the commit
    case "undo":
    case "redo": {
      const result =
        op.op === "undo"
          ? historyState.history.undo(
              arrayToMap(state.elements) as SceneElementsMap,
              historyState.appState as any,
            )
          : historyState.history.redo(
              arrayToMap(state.elements) as SceneElementsMap,
              historyState.appState as any,
            );
      if (result) {
        const [nextElementsMap, nextAppState] = result;
        const nextElements = orderByFractionalIndex(
          Array.from(nextElementsMap.values()),
        );
        historyState.store.scheduleAction(CaptureUpdateAction.NEVER);
        state.elements = syncInvalidIndices(nextElements);
        historyState.appState = nextAppState;
      } else {
        historyState.store.scheduleAction(CaptureUpdateAction.EVENTUALLY);
      }
      commitStore(state);
      return;
    }
  }
};

/** what a step records of the history state */
const historyStep = (state: State) => {
  const historyState = state.history!;
  return cloneJSON({
    appState: getObservedAppState(historyState.appState as any),
    undoStack: historyState.history.undoStack,
    redoStack: historyState.history.redoStack,
    increments: historyState.increments.splice(0),
  });
};

// ---------------------------------------------------------------------------
// transformHandles ops: the transform-handle geometry of transformHandles.ts
// and resizeTest.ts (see "Transform-handle ops" in golden/README.md). The op
// records its answers in the step's `result`; elements are unchanged.
// ---------------------------------------------------------------------------
import {
  getElementAbsoluteCoords as thGetElementAbsoluteCoords,
  getCommonBounds as thGetCommonBounds,
  getElementWithTransformHandleType as thGetElementWithTransformHandleType,
  getOmitSidesForEditorInterface as thGetOmitSidesForEditorInterface,
  getTransformHandleTypeFromCoords as thGetTransformHandleTypeFromCoords,
  getTransformHandles as thGetTransformHandles,
  getTransformHandlesFromCoords as thGetTransformHandlesFromCoords,
  hasBoundingBox as thHasBoundingBox,
} from "@excalidraw/element";
import { pointRotateRads as thPointRotateRads } from "@excalidraw/math";

/** an EditorInterface from the case's `{ formFactor, isMobileDevice }` */
const transformHandlesEditorInterface = (ei: {
  formFactor: "phone" | "tablet" | "desktop";
  isMobileDevice: boolean;
}) => ({
  formFactor: ei.formFactor,
  desktopUIMode: "full" as const,
  userAgent: { isMobileDevice: ei.isMobileDevice, platform: "other" as const },
  isTouchScreen: ei.isMobileDevice,
  canFitSidebar: ei.formFactor === "desktop",
  isLandscape: true,
});

/**
 * Probe points around a box `[x1, y1, x2, y2, cx, cy]` rotated by `angle`
 * and its handles: each handle's centre, top-left corner and a point just
 * left of it; the box centre; points on its sides, on the box and on the
 * side-resize border (`SIDE_RESIZING_THRESHOLD` = 4 screen px out); a point
 * beyond the top side.
 */
const transformHandlesProbes = (
  handles: Record<string, number[] | undefined>,
  [x1, y1, x2, y2, cx, cy]: number[],
  angle: number,
  zoom: number,
) => {
  const probes: [number, number][] = [];
  for (const key of Object.keys(handles)) {
    const handle = handles[key];
    if (handle) {
      const [x, y, w, h] = handle;
      probes.push([x + w / 2, y + h / 2], [x, y], [x - 1 / zoom, y + h / 2]);
    }
  }
  const box: [number, number][] = [[cx, cy], [cx, y1 - 9 / zoom]];
  for (const out of [0, 4 / zoom]) {
    box.push(
      [cx, y1 - out],
      [x2 + out, cy],
      [cx, y2 + out],
      [x1 - out, y1 + (y2 - y1) / 4],
    );
  }
  for (const [x, y] of box) {
    probes.push(
      thPointRotateRads(
        pointFrom(x, y),
        pointFrom(cx, cy),
        angle as any,
      ) as unknown as [number, number],
    );
  }
  return probes;
};

/**
 * `transformHandles`: for each element of `ids` and each selection of
 * `selections`, at each zoom, pointer type and editor interface, the
 * handles and what the hit tests return at the probe points.
 */
const applyTransformHandlesOp = (state: State, op: Op) => {
  const elements = getNonDeletedElements(state.elements);
  const elementsMap = nonDeletedElementsMap(state.elements);
  const result: any[] = [];
  for (const zoomValue of op.zooms as number[]) {
    const zoom = { value: zoomValue } as any;
    for (const pointerType of op.pointerTypes as any[]) {
      for (const ei of op.editorInterfaces as any[]) {
        const editorInterface = transformHandlesEditorInterface(ei) as any;
        const omitSides = thGetOmitSidesForEditorInterface(editorInterface);
        for (const id of (op.ids ?? []) as string[]) {
          const element = elementsMap.get(id)!;
          const handles = thGetTransformHandles(
            element,
            zoom,
            elementsMap,
            pointerType,
            omitSides,
          );
          const coords = thGetElementAbsoluteCoords(element, elementsMap, true);
          const appState = {
            selectedElementIds: { [id]: true },
            croppingElementId: op.croppingElementId ?? null,
          };
          result.push({
            id,
            zoom: zoomValue,
            pointerType,
            editorInterface: ei,
            handles,
            hasBoundingBox: thHasBoundingBox(
              [element],
              { selectedLinearElement: null } as any,
              editorInterface,
            ),
            probes: transformHandlesProbes(
              handles as any,
              coords,
              element.angle,
              zoomValue,
            ).map(([x, y]) => {
              const hit = thGetElementWithTransformHandleType(
                elements,
                appState as any,
                x,
                y,
                zoom,
                pointerType,
                elementsMap,
                editorInterface,
              );
              return [x, y, hit?.transformHandleType ?? false];
            }),
          });
        }
        for (const ids of (op.selections ?? []) as string[][]) {
          // App.selectionTool.getTransformHandleAt: getCommonBounds(selectedElements)
          const bounds = thGetCommonBounds(
            ids.map((id) => elementsMap.get(id)!),
          );
          const [x1, y1, x2, y2] = bounds;
          const handles = thGetTransformHandlesFromCoords(
            [x1, y1, x2, y2, (x1 + x2) / 2, (y1 + y2) / 2],
            0 as any,
            zoom,
            pointerType,
            omitSides,
          );
          result.push({
            ids,
            zoom: zoomValue,
            pointerType,
            editorInterface: ei,
            bounds,
            handles,
            probes: transformHandlesProbes(
              handles as any,
              [x1, y1, x2, y2, (x1 + x2) / 2, (y1 + y2) / 2],
              0,
              zoomValue,
            ).map(([x, y]) => [
              x,
              y,
              thGetTransformHandleTypeFromCoords(
                bounds,
                x,
                y,
                zoom,
                pointerType,
                editorInterface,
              ),
            ]),
          });
        }
      }
    }
  }
  state.result = result;
};

// ---------------------------------------------------------------------------
// skeleton ops (convertToExcalidrawElements): see "Skeleton ops" in
// golden/README.md. The converted elements replace the state's elements.
// ---------------------------------------------------------------------------

import { convertToExcalidrawElements } from "@excalidraw/element";

const applySkeletonOp = (state: State, op: Op) => {
  state.elements = convertToExcalidrawElements(
    cloneJSON(op.skeleton),
    op.regenerateIds === undefined
      ? undefined
      : { regenerateIds: op.regenerateIds },
  ) as any;
};

// ---------------------------------------------------------------------------
// library ops (.excalidrawlib): see "Library ops" in golden/README.md. The
// library is `state.library`; each op records it, or what it returned, in
// the step's `result`.
// ---------------------------------------------------------------------------

import { LIBRARY_DISABLED_TYPES, randomId } from "@excalidraw/common";
import { deepCopyElement, duplicateElements } from "@excalidraw/element";
import { parseLibraryJSON } from "../../data/blob";
import { serializeLibraryAsJSON } from "../../data/json";
import {
  distributeLibraryItemsOnSquareGrid,
  getLibraryItemsHash,
  mergeLibraryItems,
} from "../../data/library";
import { restoreLibraryItems } from "../../data/restore";

const LIBRARY_OPS = new Set([
  "parseLibrary",
  "restoreLibraryItems",
  "serializeLibrary",
  "addToLibrary",
  "mergeLibraryItems",
  "libraryItemsHash",
  "distributeLibraryItems",
  "insertLibraryItems",
]);

/** the library items with the given ids (all of them without `itemIds`) */
const libraryItemsOf = (state: State, op: Op): any[] => {
  const library: any[] = (state as any).library ?? [];
  return op.itemIds
    ? op.itemIds.map((id: string) => {
        const item = library.find((item) => item.id === id);
        if (!item) {
          throw new Error(`no library item with id "${id}"`);
        }
        return item;
      })
    : library;
};

const applyLibraryOp = (state: State, op: Op) => {
  // `restoreLibraryItems` and `actionAddToLibrary` stamp `created` with
  // `Date.now()`: 1, as `DeterministicEnv` does
  const now = vi.spyOn(Date, "now").mockReturnValue(1);
  try {
    const s = state as any;
    switch (op.op) {
      // data/blob.ts parseLibraryJSON; a JSON-level error is recorded
      case "parseLibrary": {
        const json =
          typeof op.json === "string" ? op.json : JSON.stringify(op.json);
        try {
          s.library = parseLibraryJSON(json, op.defaultStatus);
        } catch (error: any) {
          state.result = { error: String(error?.message ?? error) };
          return;
        }
        state.result = { library: cloneJSON(s.library) };
        return;
      }
      case "restoreLibraryItems": {
        s.library = restoreLibraryItems(
          cloneJSON(op.items),
          op.defaultStatus ?? "unpublished",
        );
        state.result = { library: cloneJSON(s.library) };
        return;
      }
      // the file as saved; `getExportSource()` is the page's origin on the
      // web, set to excalidraw.com's here
      case "serializeLibrary": {
        (window as any).EXCALIDRAW_EXPORT_SOURCE = "https://excalidraw.com";
        try {
          state.result = serializeLibraryAsJSON(libraryItemsOf(state, op));
        } finally {
          delete (window as any).EXCALIDRAW_EXPORT_SOURCE;
        }
        return;
      }
      // actions/actionAddToLibrary.ts perform, with the library at hand
      // instead of `app.library` (async)
      case "addToLibrary": {
        const appState = actionsAppState(state, op);
        const scene = new Scene(state.elements, { skipValidation: true });
        const selectedElements = scene.getSelectedElements({
          selectedElementIds: appState.selectedElementIds,
          includeBoundTextElement: true,
          includeElementsInFrames: true,
        });
        for (const type of LIBRARY_DISABLED_TYPES) {
          if (selectedElements.some((element) => element.type === type)) {
            state.result = { error: `libraryElementTypeError.${type}` };
            return;
          }
        }
        s.library = [
          {
            id: randomId(),
            status: "unpublished",
            elements: selectedElements.map(deepCopyElement),
            created: Date.now(),
          },
          ...(s.library ?? []),
        ];
        state.result = { library: cloneJSON(s.library) };
        return;
      }
      // `items` (raw) are restored as unpublished, then merged in
      case "mergeLibraryItems": {
        const other = restoreLibraryItems(cloneJSON(op.items), "unpublished");
        s.library = mergeLibraryItems(s.library ?? [], other);
        state.result = { library: cloneJSON(s.library) };
        return;
      }
      case "libraryItemsHash": {
        state.result = getLibraryItemsHash(s.library ?? []);
        return;
      }
      case "distributeLibraryItems": {
        state.result = cloneJSON(
          distributeLibraryItemsOnSquareGrid(libraryItemsOf(state, op)),
        );
        return;
      }
      // a click on library items: LibraryMenuItems.getInsertedElements
      // (each item duplicated on its own), distributeLibraryItemsOnSquareGrid,
      // then App.onInsertElements -> addElementsFromPasteOrLibrary at the
      // viewport's centre (x, y): the "paste" op
      case "insertLibraryItems": {
        const items = libraryItemsOf(state, op).map((item) => ({
          ...item,
          elements: duplicateElements({
            type: "everything",
            elements: item.elements,
            randomizeSeed: true,
            preserveFrameChildrenOrder: true,
          }).duplicatedElements,
        }));
        applyActionsOp(state, {
          op: "paste",
          elements: distributeLibraryItemsOnSquareGrid(items),
          x: op.x,
          y: op.y,
          gridSize: op.gridSize,
        });
        return;
      }
    }
  } finally {
    now.mockRestore();
  }
};

/** returns true when the step should carry appState and files */
const applyOp = (state: State, op: Op): boolean => {
  if (LIBRARY_OPS.has(op.op)) {
    applyLibraryOp(state, op);
    return false;
  }
  switch (op.op) {
    // skeleton ops
    case "convertToExcalidrawElements": {
      applySkeletonOp(state, op);
      return false;
    }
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
      const reconciled = reconcileElements(
        local as OrderedExcalidrawElement[],
        remote,
        localAppState,
      );
      if (op.captureUpdate) {
        // App.updateScene({elements, captureUpdate}): a micro action of the
        // change, then scene.replaceAllElements (syncInvalidIndices)
        getHistory(state).store.scheduleMicroAction({
          action: captureUpdateOf(op.captureUpdate),
          elements: reconciled,
          appState: undefined,
        });
        state.elements = syncInvalidIndices(reconciled);
      } else {
        state.elements = reconciled;
      }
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
    case "copyPaste":
    case "deleteSelected":
    case "duplicateSelection":
    case "zindex":
    case "group":
    case "ungroup": {
      applyActionsOp(state, op);
      return false;
    }
    // history ops
    case "updateScene":
    case "setAppState":
    case "commit":
    case "undo":
    case "redo": {
      applyHistoryOp(state, op);
      return false;
    }
    // frames ops
    case "dropSelection":
    case "resizeFrameMembership":
    case "newFrameMembership":
    case "updateFrameMembership": {
      applyFramesOp(state, op);
      return false;
    }
    // transform-handle ops
    case "transformHandles": {
      applyTransformHandlesOp(state, op);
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
        ...(state.history ? { history: historyStep(state) } : {}),
        ...(state.result !== undefined ? { result: state.result } : {}),
      });
      state.result = undefined;
    } catch (error: any) {
      steps.push({ op: op.op, error: String(error?.message ?? error) });
      break;
    }
  }
  return steps;
};

// ---------------------------------------------------------------------------
// render ops (exportToSvg): see "Render ops" in golden/README.md. Cases named
// `render-*` run here, asynchronously (exports are async), instead of in the
// "golden" suite below. Their other ops go through `applyOp`.
// ---------------------------------------------------------------------------

import { serializeAsClipboardJSON } from "../../clipboard";
import { exportScene, serializeSvg } from "../../scene/export";

const RENDER_CASE_PREFIX = "render-";

const runRenderCase = async (goldenCase: GoldenCase) => {
  reseed(goldenCase.seed);
  const input = cloneJSON(goldenCase.input);
  const isSceneFile = !Array.isArray(input);
  const state: State = {
    elements: isSceneFile ? input.elements ?? [] : input,
    appState: isSceneFile ? input.appState ?? {} : {},
    files: isSceneFile ? input.files ?? {} : {},
  };
  const steps: (Step & { svg?: string })[] = [];
  for (const op of goldenCase.ops) {
    try {
      if (op.op === "exportToSvg") {
        // fonts are never inlined: the golden records the <style> without
        // the @font-face data (see "Render ops" in golden/README.md)
        const svg = await exportScene({
          type: "svg",
          data: {
            elements: cloneJSON(state.elements) as any,
            appState: cloneJSON(state.appState) as any,
            files: cloneJSON(state.files),
          },
          config: {
            ...(op.config ?? {}),
            ...(op.exportingFrameId
              ? { exportingFrame: getElement(state, op.exportingFrameId) }
              : {}),
            skipInliningFonts: true,
          } as any,
        });
        steps.push({ op: op.op, svg: serializeSvg(svg) });
      } else {
        const withAppState = applyOp(state, op);
        steps.push({
          op: op.op,
          elements: cloneJSON(state.elements),
          ...(withAppState
            ? {
                appState: cloneJSON(state.appState),
                files: cloneJSON(state.files),
              }
            : {}),
        });
      }
    } catch (error: any) {
      steps.push({ op: op.op, error: String(error?.message ?? error) });
      break;
    }
  }
  return steps;
};

describe.runIf(
  fs.readdirSync(CASES_DIR).some(
    (file) =>
      file.startsWith(RENDER_CASE_PREFIX) && isSelected(file),
  ),
)("golden-render", () => {
  fs.mkdirSync(EXPECTED_DIR, { recursive: true });

  const renderCaseFiles = fs
    .readdirSync(CASES_DIR)
    .filter((file) => file.startsWith(RENDER_CASE_PREFIX))
    .filter((file) => file.endsWith(".json"))
    .filter((file) => isSelected(file))
    .sort();

  for (const file of renderCaseFiles) {
    it(file.replace(/\.json$/, ""), async () => {
      const goldenCase: GoldenCase = JSON.parse(
        fs.readFileSync(path.join(CASES_DIR, file), "utf8"),
      );
      const steps = await runRenderCase(goldenCase);
      const again = await runRenderCase(goldenCase);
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

const caseFiles = fs
  .readdirSync(CASES_DIR)
  .filter((file) => file.endsWith(".json"))
  .filter((file) => !file.startsWith(RENDER_CASE_PREFIX))
  // `app-*` cases drive the real editor: generate-app.test.tsx runs them
  .filter((file) => !file.startsWith("app-"))
  .filter((file) => isSelected(file))
  .sort();

describe.runIf(caseFiles.length > 0)("golden", () => {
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
