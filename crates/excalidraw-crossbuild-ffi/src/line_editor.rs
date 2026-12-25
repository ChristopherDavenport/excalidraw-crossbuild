//! The line editor (`appState.selectedLinearElement`): a selected line or
//! arrow shows handles on its points, which the selection tool's gestures
//! drag; in the editor proper (double tap, Enter or
//! [`ExcalidrawDocument::enter_line_editor`]) points can be selected, added
//! from segment midpoints, deleted and duplicated.
//!
//! The rules are upstream's `LinearElementEditor` and the parts of `App`
//! that drive it, ported in `excalidraw_crossbuild_core::actions::line_editor`; the
//! handles are `renderLinearPointHandles`, ported in
//! `excalidraw_crossbuild_core::render::selection_overlay::get_line_editor_overlay`.

use excalidraw_crossbuild_core::actions::drawing_tool::DrawingPointer;
use excalidraw_crossbuild_core::actions::line_editor::{
    self, LineEditorContext, LineEditorOutcome,
};
use excalidraw_crossbuild_core::actions::selection::{get_selected_elements, SelectedElementsOpts};
use excalidraw_crossbuild_core::actions::ElementsState;
use excalidraw_crossbuild_core::env::Env;
use excalidraw_crossbuild_core::geometry::linear_element_editor::{
    LinearElementEditor, SuggestedBinding,
};
use excalidraw_crossbuild_core::geometry::type_checks::{is_elbow_arrow, is_linear_element};
use excalidraw_crossbuild_core::history::CaptureUpdateAction;
use excalidraw_crossbuild_core::model::Element;
use excalidraw_crossbuild_core::render::selection_overlay::get_line_editor_overlay;

use crate::selection::PointerModifiers;
use crate::{Capture, EditGuard, ExcalidrawDocument, Inner};

/// The line editor's state.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct LineEditor {
    /// The line or arrow.
    pub element_id: String,
    /// The editor proper is open: points can be selected, added and
    /// deleted. Otherwise only the ends (and midpoints of a line of two
    /// points) can be dragged.
    pub is_editing: bool,
    /// The selected points, by index, sorted.
    pub selected_points_indices: Vec<u32>,
    /// The point under the pointer, if any.
    pub hover_point_index: Option<u32>,
}

impl From<&LinearElementEditor> for LineEditor {
    fn from(l: &LinearElementEditor) -> Self {
        Self {
            element_id: l.element_id.clone(),
            is_editing: l.is_editing,
            selected_points_indices: l
                .selected_points_indices
                .iter()
                .flatten()
                .map(|&i| i as u32)
                .collect(),
            hover_point_index: u32::try_from(l.hover_point_index).ok(),
        }
    }
}

/// A handle of the line editor in scene coordinates: a circle of `radius`
/// (already scaled for the zoom), stroked `1 / zoom` wide in `#5e5ad8`
/// unless `midpoint`, and filled `rgba(255, 255, 255, 0.9)`, or
/// `rgba(134, 131, 226, 0.9)` when `selected`, or
/// `rgba(177, 151, 252, 0.7)` when `midpoint`. An `overlapping` point (on
/// top of the one before it) is filled only when selected.
#[derive(Debug, Clone, Copy, PartialEq, uniffi::Record)]
pub struct LinePointHandle {
    pub x: f64,
    pub y: f64,
    pub radius: f64,
    pub selected: bool,
    pub midpoint: bool,
    pub overlapping: bool,
}

/// What the web editor draws for the line editor, in scene coordinates.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct LineEditorHandles {
    pub element_id: String,
    /// In paint order. Outside the editor the points' handles are half
    /// size, and only a line of two points and an elbow arrow have
    /// midpoints.
    pub handles: Vec<LinePointHandle>,
    /// The hovered point or elbow arrow segment, drawn as a disc of radius
    /// `10 / zoom` filled `rgba(105, 101, 219, 0.4)`.
    pub highlight_x: Option<f64>,
    pub highlight_y: Option<f64>,
}

impl Inner {
    /// Run `f` on the elements, selection and suggested binding with the
    /// editor state the line editor reads.
    pub(crate) fn with_line_editor<R>(
        &mut self,
        f: impl FnOnce(
            &mut Vec<Element>,
            &mut ElementsState,
            &mut Option<SuggestedBinding>,
            &LineEditorContext<'_>,
            &mut dyn Env,
        ) -> R,
    ) -> R {
        let hit_test = self.hit_test_context();
        let ctx = LineEditorContext {
            grid_size: self.effective_grid_size(),
            zoom: self.zoom,
            binding_enabled: self.binding_preference,
            is_midpoint_snapping_enabled: self.midpoint_snapping,
            hit_test: &hit_test,
        };
        let Inner {
            scene,
            selection,
            suggested_binding,
            env,
            ..
        } = self;
        f(
            &mut scene.elements,
            selection,
            suggested_binding,
            &ctx,
            env.as_mut(),
        )
    }

    /// The pointer hovers at (x, y) (`handleCanvasPointerMove` without a
    /// button): the line editor's hovered point and midpoint follow.
    pub(crate) fn line_editor_hover(&mut self, pointer: &DrawingPointer) -> LineEditorOutcome {
        self.last_move = Some([pointer.x, pointer.y]);
        if self.selection.selected_linear_element.is_none() {
            return LineEditorOutcome::default();
        }
        self.with_line_editor(|elements, selection, _, ctx, env| {
            line_editor::hover(elements, selection, pointer, ctx, env)
        })
    }
}

/// Apply a line editor call's undo capture.
pub(crate) fn apply_line_outcome(guard: &mut EditGuard<'_>, outcome: &LineEditorOutcome) {
    if let Some(action) = outcome.capture {
        guard.capture = Some(Capture::Now(action));
    }
}

/// `cursor.refreshHover()` after a pointer up: a hover at the last pointer
/// move (or at the pointer up, if the pointer never moved).
pub(crate) fn refresh_hover(
    guard: &mut EditGuard<'_>,
    x: f64,
    y: f64,
    modifiers: PointerModifiers,
) {
    let [x, y] = guard.last_move.unwrap_or([x, y]);
    let pointer = DrawingPointer {
        modifiers: modifiers.into(),
        ..DrawingPointer::mouse(x, y)
    };
    let outcome = guard.line_editor_hover(&pointer);
    apply_line_outcome(guard, &outcome);
}

#[uniffi::export]
impl ExcalidrawDocument {
    /// The line editor, if a line or arrow has one: the lone selected line
    /// or arrow, or the one being drawn.
    pub fn line_editor(&self) -> Option<LineEditor> {
        let inner = self.lock();
        match &inner.drawing {
            Some(session) => session.linear_editor().map(LineEditor::from),
            None => inner
                .selection
                .selected_linear_element
                .as_ref()
                .map(LineEditor::from),
        }
    }

    /// The line editor's point handles and hover highlight, as the web
    /// editor draws them (`None` without a line editor).
    pub fn line_editor_handles(&self) -> Option<LineEditorHandles> {
        let inner = self.lock();
        if inner.drawing.is_some() {
            return None;
        }
        let overlay = get_line_editor_overlay(&inner.scene.elements, &inner.selection, inner.zoom)?;
        Some(LineEditorHandles {
            element_id: overlay.element_id,
            handles: overlay
                .handles
                .into_iter()
                .map(|h| LinePointHandle {
                    x: h.x,
                    y: h.y,
                    radius: h.radius,
                    selected: h.selected,
                    midpoint: h.midpoint,
                    overlapping: h.overlapping,
                })
                .collect(),
            highlight_x: overlay.highlight.map(|[x, _]| x),
            highlight_y: overlay.highlight.map(|[_, y]| y),
        })
    }

    /// Open the editor of the lone selected line or arrow, as Enter
    /// (Ctrl/Cmd+Enter for an arrow) does on the web. Elbow arrows have no
    /// editor. Returns whether the editor is open.
    pub fn enter_line_editor(&self) -> bool {
        let mut guard = self.edit(Capture::Now(CaptureUpdateAction::Eventually));
        if guard.drawing.is_some() {
            return false;
        }
        let Inner {
            scene, selection, ..
        } = &mut *guard;
        let elements = &scene.elements;
        let selected = get_selected_elements(
            elements,
            &selection.selected_element_ids,
            SelectedElementsOpts::default(),
        );
        let [only] = selected[..] else {
            return false;
        };
        let element = &elements[only];
        if !is_linear_element(element) || is_elbow_arrow(element) {
            return false;
        }
        // DEVIATION: a line selected through the API rather than a tap has
        // no editor yet; it gets one here, as a tap would give it
        if selection
            .selected_linear_element
            .as_ref()
            .map_or(true, |l| l.element_id != element.id)
        {
            selection.selected_linear_element = Some(LinearElementEditor::new(element, false));
        }
        let outcome = line_editor::enter_key(elements, selection, true);
        let editing = selection
            .selected_linear_element
            .as_ref()
            .is_some_and(|l| l.is_editing);
        apply_line_outcome(&mut guard, &outcome);
        editing
    }

    /// Close the line editor, as Escape does on the web (`actionFinalize`):
    /// the line stays selected. Returns whether an editor was open.
    pub fn exit_line_editor(&self) -> bool {
        let mut guard = self.edit(Capture::Now(CaptureUpdateAction::Eventually));
        let editing = guard.drawing.is_none()
            && guard
                .selection
                .selected_linear_element
                .as_ref()
                .is_some_and(|l| l.is_editing);
        if !editing {
            return false;
        }
        let outcome = guard.with_line_editor(|elements, selection, suggested, ctx, env| {
            line_editor::action_finalize(elements, selection, suggested, ctx, env)
        });
        apply_line_outcome(&mut guard, &outcome);
        true
    }
}

/// With the line editor open and points selected, the delete action
/// deletes the points (`actionDeleteSelected`'s line editor branch).
/// Returns `None` when it is not the line editor's.
pub(crate) fn delete_selected_points(guard: &mut EditGuard<'_>) -> Option<LineEditorOutcome> {
    let Inner {
        scene,
        selection,
        env,
        ..
    } = &mut **guard;
    line_editor::action_delete_selected_points(&mut scene.elements, selection, env.as_mut())
}

/// With the line editor open, Cmd+D duplicates the selected points
/// (`actionDuplicateSelection`'s line editor branch). Returns `None` when
/// it is not the line editor's.
pub(crate) fn duplicate_selected_points(guard: &mut EditGuard<'_>) -> Option<LineEditorOutcome> {
    let Inner {
        scene,
        selection,
        env,
        ..
    } = &mut **guard;
    line_editor::action_duplicate_selected_points(&mut scene.elements, selection, env.as_mut())
}
