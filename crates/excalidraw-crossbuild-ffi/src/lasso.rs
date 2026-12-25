//! The lasso: selecting by drawing a loop around elements, with the lasso
//! tool ([`Tool::Lasso`]) or from the selection tool (Ctrl/Cmd+Alt on an
//! element, or Alt during a box selection).
//!
//! The rules are upstream's (`App.tsx`'s `lassoTrail` handling in
//! `handleCanvasPointerDown`, `onPointerMoveFromPointerDownHandler` and
//! `handleCanvasPointerUp`, `App.selectionTool.ts`), the selection itself
//! `excalidraw_crossbuild_core::actions::lasso` (`LassoTrail`).

use excalidraw_crossbuild_core::actions::app_selection::is_hitting_common_bounding_box_of_selected_elements;
use excalidraw_crossbuild_core::actions::lasso::LassoSession;
use excalidraw_crossbuild_core::actions::selection::{get_selected_elements, SelectedElementsOpts};
use excalidraw_crossbuild_core::geometry::frame::{
    get_element_at_position, ElementAtPositionOptions,
};
use excalidraw_crossbuild_core::geometry::transform_handles::FormFactor as CoreFormFactor;
use excalidraw_crossbuild_core::model::Element;

use crate::drawing::{PointerUp, Tool};
use crate::selection::{PointerAction, PointerKind, PointerModifiers};
use crate::{EditGuard, ExcalidrawDocument, Inner};

/// A lasso gesture: upstream's `lassoTrail` with
/// `activeTool.fromSelection`.
#[derive(Clone, Debug)]
pub(crate) struct LassoGesture {
    session: LassoSession,
    /// Started from the selection tool (`activeTool.fromSelection`): the
    /// pointer up returns to the selection tool.
    from_selection: bool,
}

/// A point in scene coordinates.
#[derive(Debug, Clone, Copy, PartialEq, uniffi::Record)]
pub struct ScenePoint {
    pub x: f64,
    pub y: f64,
}

impl Inner {
    /// `lassoTrail.startPath(origin, keepPreviousSelection)`.
    pub(crate) fn start_lasso(&mut self, x: f64, y: f64, shift: bool, from_selection: bool) {
        self.gesture = None;
        self.pointer = None;
        let session = LassoSession::start([x, y], shift, &mut self.selection);
        self.lasso = Some(LassoGesture {
            session,
            from_selection,
        });
    }

    /// The selected elements, as references.
    fn selected_elements(&self) -> Vec<&Element> {
        let elements = &self.scene.elements;
        get_selected_elements(
            elements,
            &self.selection.selected_element_ids,
            SelectedElementsOpts::default(),
        )
        .into_iter()
        .map(|i| &elements[i])
        .collect()
    }
}

/// The selection tool's Ctrl/Cmd+Alt pointer down on an element
/// (`AppSelectionTool.handleSelectionOnPointerDown`): starts a lasso and
/// switches to the lasso tool `fromSelection`. Returns `None` when it
/// doesn't apply. Call it after the transform handles were tested.
pub(crate) fn selection_tool_pointer_down(
    guard: &mut EditGuard<'_>,
    x: f64,
    y: f64,
    modifiers: PointerModifiers,
) -> Option<PointerAction> {
    if !(modifiers.ctrl_or_cmd && modifiers.alt) {
        return None;
    }
    let ctx = guard.hit_test_context();
    get_element_at_position(
        &guard.scene.elements,
        x,
        y,
        ElementAtPositionOptions::default(),
        &ctx,
    )?;
    guard.start_lasso(x, y, modifiers.shift, true);
    guard.active_tool = Tool::Lasso;
    Some(PointerAction::Lasso)
}

/// The lasso tool's pointer down (`handleCanvasPointerDown`). Returns
/// `None` when the selection tool handles it: on a transform handle, or
/// on the selection (which then drags as with the selection tool).
pub(crate) fn lasso_tool_pointer_down(
    guard: &mut EditGuard<'_>,
    x: f64,
    y: f64,
    pointer: PointerKind,
    modifiers: PointerModifiers,
) -> Option<PointerAction> {
    guard.lasso = None;
    let force = modifiers.alt && modifiers.ctrl_or_cmd;
    if guard.transform_handle_at(x, y, pointer).is_some() && !force {
        return None;
    }
    let ctx = guard.hit_test_context();
    let hit = get_element_at_position(
        &guard.scene.elements,
        x,
        y,
        ElementAtPositionOptions::default(),
        &ctx,
    );
    let hit_selected =
        hit.is_some_and(|i| guard.selection.is_selected(&guard.scene.elements[i].id));
    let hit_common_box = is_hitting_common_bounding_box_of_selected_elements(
        [x, y],
        &guard.selected_elements(),
        guard.zoom,
    );
    if !(force || (!hit_common_box && !hit_selected)) {
        return None;
    }
    // DEVIATION: on a phone or tablet, upstream starts the trail but also
    // selects the element hit, and its first drag moves it (ending the
    // trail); this hands such a pointer down to the selection tool,
    // which does the same without the trail.
    if guard.editor_interface.form_factor != CoreFormFactor::Desktop && hit.is_some() && !force {
        return None;
    }
    guard.start_lasso(x, y, modifiers.shift, false);
    Some(PointerAction::Lasso)
}

/// A pointer move during a lasso (`lassoTrail.addPointToPath`).
///
/// DEVIATION: upstream turns a lasso started from the selection tool
/// back into a box selection when Alt is released; here it stays a lasso.
pub(crate) fn pointer_move(
    guard: &mut EditGuard<'_>,
    x: f64,
    y: f64,
    modifiers: PointerModifiers,
) -> PointerAction {
    let mode = guard.box_selection_mode();
    let zoom = guard.zoom;
    let Inner {
        scene,
        selection,
        lasso,
        ..
    } = &mut **guard;
    if let Some(lasso) = lasso {
        // `app.visibleElements`: the non-deleted elements will do
        let visible: Vec<Element> = scene
            .elements
            .iter()
            .filter(|e| !e.is_deleted)
            .cloned()
            .collect();
        lasso.session.add_point(
            [x, y],
            modifiers.shift,
            &visible,
            &scene.elements,
            zoom,
            mode,
            selection,
        );
    }
    PointerAction::Lasso
}

/// A pointer up or cancel during a lasso (`lassoTrail.endPath()`): the
/// selection stays; a lasso started from the selection tool returns to
/// it on a pointer up (`genuine`) unless the tool is locked, while the
/// lasso tool stays active.
pub(crate) fn pointer_up(guard: &mut EditGuard<'_>, genuine: bool) -> PointerUp {
    if let Some(lasso) = guard.lasso.take() {
        lasso.session.end();
        if genuine && lasso.from_selection && !guard.tool_locked {
            guard.active_tool = Tool::Selection;
        }
    }
    PointerUp {
        selection: guard.selection_record(),
        active_tool: guard.active_tool_record(),
        edit_text_in_container: None,
    }
}

#[uniffi::export]
impl ExcalidrawDocument {
    /// The lasso being drawn, in scene coordinates, for the app to draw
    /// the trail; `None` when no lasso is under way.
    pub fn lasso_path(&self) -> Option<Vec<ScenePoint>> {
        let inner = self.lock();
        let lasso = inner.lasso.as_ref()?;
        Some(
            lasso
                .session
                .path()
                .iter()
                .map(|&[x, y]| ScenePoint { x, y })
                .collect(),
        )
    }
}
