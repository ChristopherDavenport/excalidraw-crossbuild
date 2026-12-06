//! Port of `packages/history/src/types.ts` and the observed app state helpers
//! of `storeSnapshot.ts`.
//!
//! App states are JSON objects keyed by upstream's property names, so that
//! deltas over them read like upstream's.
//!
//! - `HistoryAppState`: the editor state the store reads and history
//!   writes. It must have the keys of [`OBSERVED_KEYS`]; other keys are kept
//!   as they are. `selectedLinearElement` is `null` or an object with at
//!   least `elementId` and `isEditing`.
//! - `ObservedAppState`: those keys only, see [`get_observed_app_state`].

use serde_json::{json, Value};

use crate::model::JsonMap;

/// The observed keys, in `getObservedAppState`'s order.
pub const OBSERVED_KEYS: [&str; 9] = [
    "name",
    "editingGroupId",
    "viewBackgroundColor",
    "selectedElementIds",
    "selectedGroupIds",
    "croppingElementId",
    "activeLockedId",
    "lockedMultiSelections",
    "selectedLinearElement",
];

/// `ObservedStandaloneAppState`'s keys.
pub const STANDALONE_KEYS: [&str; 2] = ["name", "viewBackgroundColor"];

/// `COLOR_PALETTE.white`.
pub const DEFAULT_VIEW_BACKGROUND_COLOR: &str = "#ffffff";

/// `getObservedAppState(appState)` (`storeSnapshot.ts`). Keys the app state
/// lacks (`undefined` upstream) are left out.
pub fn get_observed_app_state(app_state: &JsonMap) -> JsonMap {
    let mut observed = JsonMap::new();
    for key in OBSERVED_KEYS {
        if key == "selectedLinearElement" {
            let value = match app_state.get(key) {
                Some(Value::Object(linear)) => json!({
                    "elementId": linear.get("elementId").cloned().unwrap_or(Value::Null),
                    "isEditing": linear.get("isEditing").is_some_and(truthy),
                }),
                _ => Value::Null,
            };
            observed.insert(key.into(), value);
        } else if let Some(value) = app_state.get(key) {
            observed.insert(key.into(), value.clone());
        }
    }
    observed
}

/// `getDefaultObservedAppState()` (`storeSnapshot.ts`), in its key order.
pub fn get_default_observed_app_state() -> JsonMap {
    let Value::Object(map) = json!({
        "name": null,
        "editingGroupId": null,
        "viewBackgroundColor": DEFAULT_VIEW_BACKGROUND_COLOR,
        "selectedElementIds": {},
        "selectedGroupIds": {},
        "selectedLinearElement": null,
        "croppingElementId": null,
        "activeLockedId": null,
        "lockedMultiSelections": {},
    }) else {
        unreachable!()
    };
    map
}

/// A `HistoryAppState` with the defaults of a new editor for the observed
/// keys (`getDefaultAppState()`'s values).
pub fn default_history_app_state() -> JsonMap {
    let mut state = get_default_observed_app_state();
    // `getDefaultAppState().name` is a dated title; hosts set their own
    state.insert("name".into(), Value::Null);
    state
}

/// JS truthiness of a JSON value.
pub(crate) fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0 && !f.is_nan()),
        Value::String(s) => !s.is_empty(),
        Value::Array(_) | Value::Object(_) => true,
    }
}
