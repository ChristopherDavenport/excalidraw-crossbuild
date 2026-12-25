//! The undo and redo actions. Port of
//! `packages/excalidraw/actions/actionHistory.tsx`, and of the part of
//! `App.syncActionResult` that commits their result.

use crate::env::Env;
use crate::fractional_index::{order_by_fractional_index, sync_invalid_indices};
use crate::history::{elements_map, CaptureUpdateAction, History, Store};
use crate::model::{Element, JsonMap};
use crate::text::TextMeasurer;

/// An `ActionResult` of the history actions.
#[derive(Clone, Debug)]
pub struct HistoryActionResult {
    /// The next elements, ordered by fractional index; `None` when there
    /// was nothing to undo or redo.
    pub elements: Option<Vec<Element>>,
    pub app_state: Option<JsonMap>,
    pub capture_update: CaptureUpdateAction,
}

/// `executeHistoryAction(app, appState, updater)`. The editor blocks history
/// during a gesture (drawing, resizing, dragging, editing text); hosts pass
/// `in_gesture` for that.
#[allow(clippy::too_many_arguments)]
fn execute_history_action(
    history: &mut History,
    store: &mut Store,
    elements: &[Element],
    app_state: &JsonMap,
    in_gesture: bool,
    undo: bool,
    m: &dyn TextMeasurer,
    env: &mut dyn Env,
) -> HistoryActionResult {
    let nothing = HistoryActionResult {
        elements: None,
        app_state: None,
        capture_update: CaptureUpdateAction::Eventually,
    };
    if in_gesture {
        return nothing;
    }
    let map = elements_map(elements);
    let result = if undo {
        history.undo(store, &map, app_state, m, env)
    } else {
        history.redo(store, &map, app_state, m, env)
    };
    let Some((next_map, next_app_state)) = result else {
        return nothing;
    };
    // order by fractional indices in case the map was accidentally modified
    let mut next_elements: Vec<Element> = next_map.values().map(|e| e.as_ref().clone()).collect();
    order_by_fractional_index(&mut next_elements);
    HistoryActionResult {
        elements: Some(next_elements),
        app_state: Some(next_app_state),
        capture_update: CaptureUpdateAction::Never,
    }
}

/// `actionUndo.perform` (`createUndoAction`).
pub fn action_undo(
    history: &mut History,
    store: &mut Store,
    elements: &[Element],
    app_state: &JsonMap,
    in_gesture: bool,
    m: &dyn TextMeasurer,
    env: &mut dyn Env,
) -> HistoryActionResult {
    execute_history_action(
        history, store, elements, app_state, in_gesture, true, m, env,
    )
}

/// `actionRedo.perform` (`createRedoAction`).
pub fn action_redo(
    history: &mut History,
    store: &mut Store,
    elements: &[Element],
    app_state: &JsonMap,
    in_gesture: bool,
    m: &dyn TextMeasurer,
    env: &mut dyn Env,
) -> HistoryActionResult {
    execute_history_action(
        history, store, elements, app_state, in_gesture, false, m, env,
    )
}

/// `App.syncActionResult(result)` for a history action: schedules its
/// capture mode, replaces the scene's elements
/// (`scene.replaceAllElements`, which runs `syncInvalidIndices`) and the app
/// state. The host then commits (`store.commit(elements, appState)`), as
/// the editor does after the update. Returns whether anything changed.
pub fn sync_action_result(
    result: HistoryActionResult,
    store: &mut Store,
    elements: &mut Vec<Element>,
    app_state: &mut JsonMap,
    env: &mut dyn Env,
) -> bool {
    store.schedule_action(result.capture_update);
    let mut changed = false;
    if let Some(mut next) = result.elements {
        // upstream throws if no key can be generated; keep the order then
        let _ = sync_invalid_indices(&mut next, env);
        *elements = next;
        changed = true;
    }
    if let Some(next) = result.app_state {
        *app_state = next;
        changed = true;
    }
    changed
}
