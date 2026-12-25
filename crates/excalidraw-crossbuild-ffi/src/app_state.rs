//! The scene's app state: background, name and grid, read and written
//! with the undo capture of the web app's actions.

use excalidraw_crossbuild_core::history::CaptureUpdateAction;
use excalidraw_crossbuild_core::restore::{
    get_normalized_grid_size, get_normalized_grid_step, DEFAULT_GRID_SIZE, DEFAULT_GRID_STEP,
    DEFAULT_VIEW_BACKGROUND_COLOR,
};
use serde_json::Value;

use crate::{Capture, ExcalidrawDocument};

/// The canvas grid (`gridSize`, `gridStep`, `gridModeEnabled`).
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct GridSettings {
    /// Distance between grid lines in scene units; what elements snap to
    /// while grid mode is on.
    pub size: f64,
    /// Every `step`-th line is drawn bold.
    pub step: f64,
    /// Grid mode: the grid is shown and drawing and dragging snap to it.
    pub enabled: bool,
}

#[uniffi::export]
impl ExcalidrawDocument {
    /// The canvas background (`viewBackgroundColor`), `"#ffffff"` if unset.
    pub fn view_background_color(&self) -> String {
        self.lock()
            .scene
            .app_state
            .get("viewBackgroundColor")
            .and_then(Value::as_str)
            .unwrap_or(DEFAULT_VIEW_BACKGROUND_COLOR)
            .to_owned()
    }

    /// The scene's name (`appState.name`), `None` if it has none. Upstream's
    /// `getName()` then shows `"Untitled-YYYY-MM-DD-HHMM"` in local time;
    /// that default is the app's to make. The name is not saved in a
    /// `.excalidraw` file (`cleanAppStateForExport` drops it).
    pub fn name(&self) -> Option<String> {
        self.lock()
            .scene
            .app_state
            .get("name")
            .and_then(Value::as_str)
            .map(str::to_owned)
    }

    /// Rename the scene, as `actionChangeProjectName`
    /// (`actions/actionExport.tsx`): captured `EVENTUALLY`, so the rename
    /// joins the next undo step. `None` removes the name.
    pub fn set_name(&self, name: Option<String>) {
        let mut guard = self.edit(Capture::Now(CaptureUpdateAction::Eventually));
        match name {
            Some(name) => guard
                .scene
                .app_state
                .insert("name".into(), Value::String(name)),
            None => guard.scene.app_state.remove("name"),
        };
    }

    /// The grid settings; missing values have upstream's defaults (20, 5,
    /// off).
    pub fn grid(&self) -> GridSettings {
        let inner = self.lock();
        let app_state = &inner.scene.app_state;
        let num = |k: &str, d: f64| app_state.get(k).and_then(Value::as_f64).unwrap_or(d);
        GridSettings {
            size: num("gridSize", DEFAULT_GRID_SIZE),
            step: num("gridStep", DEFAULT_GRID_STEP),
            enabled: app_state.get("gridModeEnabled").and_then(Value::as_bool) == Some(true),
        }
    }

    /// Turn grid mode on or off, as `actionToggleGridMode` (Ctrl+'):
    /// captured `EVENTUALLY`. The grid is not part of the undo history.
    /// Like the action, it turns object snapping off.
    pub fn set_grid_mode_enabled(&self, enabled: bool) {
        let mut guard = self.edit(Capture::Now(CaptureUpdateAction::Eventually));
        let app_state = &mut guard.scene.app_state;
        app_state.insert("gridModeEnabled".into(), Value::Bool(enabled));
        app_state.insert("objectsSnapModeEnabled".into(), Value::Bool(false));
    }

    /// Set the bold-line interval, as the stats panel's "Grid step" does:
    /// normalized with `getNormalizedGridStep` (rounded, 1 to 100). Not
    /// undoable. Returns the value stored.
    pub fn set_grid_step(&self, step: f64) -> f64 {
        let step = if step.is_finite() {
            get_normalized_grid_step(step)
        } else {
            DEFAULT_GRID_STEP
        };
        let mut guard = self.edit(Capture::Now(CaptureUpdateAction::Eventually));
        guard.scene.app_state.insert(
            "gridStep".into(),
            excalidraw_crossbuild_core::json::number(step),
        );
        step
    }

    /// Set the grid size. The web app has no control for it (only
    /// `updateScene`). Not undoable. Returns the value stored.
    // DEVIATION: `updateScene` stores any value; we normalize with
    // `getNormalizedGridSize` (rounded, 1 to 100), as loading the file
    // again would.
    pub fn set_grid_size(&self, size: f64) -> f64 {
        let size = if size.is_finite() {
            get_normalized_grid_size(size)
        } else {
            DEFAULT_GRID_SIZE
        };
        let mut guard = self.edit(Capture::Now(CaptureUpdateAction::Eventually));
        guard.scene.app_state.insert(
            "gridSize".into(),
            excalidraw_crossbuild_core::json::number(size),
        );
        size
    }

    /// Object snapping (`appState.objectsSnapModeEnabled`, off by default):
    /// a dragged selection snaps to other elements (see
    /// [`ExcalidrawDocument::pointer_move`]).
    pub fn objects_snap_mode_enabled(&self) -> bool {
        self.lock().objects_snap_mode_enabled_inner()
    }

    /// Turn object snapping on or off, as `actionToggleObjectsSnapMode`
    /// (Alt+S): captured `EVENTUALLY`, not part of the undo history. Like
    /// the action, it turns grid mode off.
    pub fn set_objects_snap_mode_enabled(&self, enabled: bool) {
        let mut guard = self.edit(Capture::Now(CaptureUpdateAction::Eventually));
        let app_state = &mut guard.scene.app_state;
        app_state.insert("objectsSnapModeEnabled".into(), Value::Bool(enabled));
        app_state.insert("gridModeEnabled".into(), Value::Bool(false));
    }
}

impl crate::Inner {
    /// `appState.objectsSnapModeEnabled`.
    pub(crate) fn objects_snap_mode_enabled_inner(&self) -> bool {
        self.scene
            .app_state
            .get("objectsSnapModeEnabled")
            .and_then(Value::as_bool)
            == Some(true)
    }
}
