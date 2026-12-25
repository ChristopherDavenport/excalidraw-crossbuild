//! `restoreAppState` (`packages/excalidraw/data/restore.ts`), reduced to the
//! part a file keeps: `cleanAppStateForExport(restoreAppState(...))`.
//!
//! The rest of the restored `AppState` is editor UI state (tools, zoom,
//! sidebars, ...) and is not modelled.

use serde_json::{json, Value};

use super::js::finite_number;
use crate::model::JsonMap;
use crate::rough::jsmath;
use crate::scene::EXPORTED_APP_STATE_KEYS;

/// `DEFAULT_GRID_SIZE` (`constants.ts`).
pub const DEFAULT_GRID_SIZE: f64 = 20.0;
/// `DEFAULT_GRID_STEP` (`constants.ts`).
pub const DEFAULT_GRID_STEP: f64 = 5.0;
/// `getDefaultAppState().viewBackgroundColor` (`COLOR_PALETTE.white`).
pub const DEFAULT_VIEW_BACKGROUND_COLOR: &str = "#ffffff";

/// `cleanAppStateForExport` (`packages/excalidraw/appState.ts`): only the
/// keys a saved file keeps.
pub fn clean_app_state_for_export(app_state: &JsonMap) -> JsonMap {
    app_state
        .iter()
        .filter(|(k, _)| EXPORTED_APP_STATE_KEYS.contains(&k.as_str()))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect()
}

/// `getNormalizedGridSize` / `getNormalizedGridStep` (`scene/normalize.ts`).
fn normalized_grid(v: f64) -> f64 {
    // clamp(Math.round(v), 1, 100)
    jsmath::min(jsmath::max(jsmath::round(v), 1.0), 100.0)
}

/// `getNormalizedGridSize` (`scene/normalize.ts`): rounded, within 1..=100.
pub fn get_normalized_grid_size(grid_size: f64) -> f64 {
    normalized_grid(grid_size)
}

/// `getNormalizedGridStep` (`scene/normalize.ts`): rounded, within 1..=100.
pub fn get_normalized_grid_step(grid_step: f64) -> f64 {
    normalized_grid(grid_step)
}

/// `cleanAppStateForExport(restoreAppState({...cleanAppStateForExport(app_state)}, null))`,
/// as file loading (`loadSceneOrLibraryFromBlob`, `data/blob.ts`) computes
/// it: grid size and step are normalized, the other exported keys are kept
/// as supplied (any value but a missing one) or get their defaults.
pub fn restore_app_state(app_state: &JsonMap) -> JsonMap {
    let supplied = clean_app_state_for_export(app_state);
    let or_default = |key: &str, default: Value| supplied.get(key).cloned().unwrap_or(default);

    let mut out = JsonMap::new();
    let grid_size = finite_number(supplied.get("gridSize")).unwrap_or(DEFAULT_GRID_SIZE);
    out.insert(
        "gridSize".into(),
        crate::json::number(normalized_grid(grid_size)),
    );
    let grid_step = finite_number(supplied.get("gridStep")).unwrap_or(DEFAULT_GRID_STEP);
    out.insert(
        "gridStep".into(),
        crate::json::number(normalized_grid(grid_step)),
    );
    out.insert(
        "gridModeEnabled".into(),
        or_default("gridModeEnabled", json!(false)),
    );
    out.insert(
        "viewBackgroundColor".into(),
        or_default("viewBackgroundColor", json!(DEFAULT_VIEW_BACKGROUND_COLOR)),
    );
    out.insert(
        "lockedMultiSelections".into(),
        or_default("lockedMultiSelections", json!({})),
    );
    out
}
