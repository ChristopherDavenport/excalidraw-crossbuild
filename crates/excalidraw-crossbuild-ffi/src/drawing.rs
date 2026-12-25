//! Drawing with the editor's tools: the active tool, the style new elements
//! get, and the pointer events of a drawing gesture (a shape dragged out, a
//! freedraw stroke, a line or arrow dragged, tapped or placed point by
//! point).
//!
//! The rules are upstream's (`App.tsx`'s drawing tools, `dragNewElement`,
//! `LinearElementEditor`, `actionFinalize`), ported in
//! `excalidraw_crossbuild_core::actions::drawing_tool`. The pointer events themselves
//! are [`ExcalidrawDocument::pointer_down`] and friends, which dispatch here
//! when a drawing tool is active.

use excalidraw_crossbuild_core::actions::drawing_tool::{
    action_finalize, drawing_hover, drawing_hover_adds_point, drawing_pointer_down,
    drawing_pointer_move, drawing_pointer_up, set_drawing_tool_active, DrawingContext,
    DrawingOutcome, DrawingPointer, DrawingSession, DrawingTool,
};
use excalidraw_crossbuild_core::actions::selection_tool::SelectionModifiers;
use excalidraw_crossbuild_core::actions::ElementsState;
use excalidraw_crossbuild_core::env::Env;
use excalidraw_crossbuild_core::geometry::linear_element_editor::LinearElementEditor;
use excalidraw_crossbuild_core::history::CaptureUpdateAction;
use excalidraw_crossbuild_core::model::{Element, StrokeVariability};
use excalidraw_crossbuild_core::scene::trigger_update;
use serde_json::Value;

use crate::selection::{PointerAction, PointerKind, PointerModifiers, Selection};
use crate::{parse_object, Capture, EditGuard, ExcalidrawDocument, ExcalidrawError, Inner};

/// The editor's tools: the selection tool, or one that draws.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, uniffi::Enum)]
pub enum Tool {
    #[default]
    Selection,
    Rectangle,
    Diamond,
    Ellipse,
    StickyNote,
    Frame,
    Freedraw,
    Line,
    Arrow,
    /// Selects what a loop drawn around elements encloses (see
    /// [`ExcalidrawDocument::lasso_path`]); stays active after each lasso.
    Lasso,
}

impl Tool {
    /// The drawing tool, or `None` for the selection and lasso tools.
    pub(crate) fn drawing(self) -> Option<DrawingTool> {
        Some(match self {
            Tool::Selection | Tool::Lasso => return None,
            Tool::Rectangle => DrawingTool::Rectangle,
            Tool::Diamond => DrawingTool::Diamond,
            Tool::Ellipse => DrawingTool::Ellipse,
            Tool::StickyNote => DrawingTool::StickyNote,
            Tool::Frame => DrawingTool::Frame,
            Tool::Freedraw => DrawingTool::Freedraw,
            Tool::Line => DrawingTool::Line,
            Tool::Arrow => DrawingTool::Arrow,
        })
    }
}

/// The active tool. A locked tool stays active after drawing (and leaves
/// what it drew unselected); otherwise the editor returns to the selection
/// tool, except after a freedraw stroke.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct ActiveTool {
    pub tool: Tool,
    pub locked: bool,
}

/// What a pointer up leaves.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct PointerUp {
    pub selection: Selection,
    /// The tool after the gesture: drawing usually returns to the selection
    /// tool.
    pub active_tool: ActiveTool,
    /// A sticky note was drawn: the web editor now edits its label, so the
    /// app opens its text editor for this note.
    pub edit_text_in_container: Option<String>,
}

impl Inner {
    pub(crate) fn active_tool_record(&self) -> ActiveTool {
        ActiveTool {
            tool: self.active_tool,
            locked: self.tool_locked,
        }
    }

    /// `app.getEffectiveGridSize()`: the grid size when grid mode is on.
    pub(crate) fn effective_grid_size(&self) -> Option<f64> {
        let app_state = &self.scene.app_state;
        if app_state.get("gridModeEnabled").and_then(Value::as_bool) != Some(true) {
            return None;
        }
        app_state.get("gridSize").and_then(Value::as_f64)
    }

    /// Run `f` on the elements, selection and drawing session with the
    /// editor state drawing reads.
    fn with_drawing<R>(
        &mut self,
        f: impl FnOnce(
            &mut Vec<Element>,
            &mut ElementsState,
            &mut Option<DrawingSession>,
            &DrawingContext<'_>,
            &mut dyn Env,
        ) -> R,
    ) -> R {
        let style = self.item_style.clone();
        let hit_test = self.hit_test_context();
        let ctx = DrawingContext {
            style: &style,
            grid_size: self.effective_grid_size(),
            zoom: self.zoom,
            tool_locked: self.tool_locked,
            is_touch_screen: self.is_touch_screen,
            viewport_width: self.viewport_width,
            pen_mode: self.pen_mode,
            hit_test: &hit_test,
            binding_enabled: self.binding_preference,
            is_midpoint_snapping_enabled: self.midpoint_snapping,
        };
        let Inner {
            scene,
            selection,
            drawing,
            env,
            ..
        } = self;
        f(&mut scene.elements, selection, drawing, &ctx, env.as_mut())
    }

    /// The element being drawn, if any.
    fn drawing_element_id(&self) -> Option<String> {
        self.drawing
            .as_ref()
            .and_then(DrawingSession::element_id)
            .map(str::to_owned)
    }
}

pub(crate) fn drawing_pointer(
    x: f64,
    y: f64,
    pointer: PointerKind,
    modifiers: PointerModifiers,
    pressure: f64,
) -> DrawingPointer {
    DrawingPointer {
        x,
        y,
        pointer_type: pointer.into(),
        pressure,
        modifiers: SelectionModifiers::from(modifiers),
    }
}

/// Apply what a drawing call did: its undo capture, the tool reverting,
/// and the line editor's element. An element removed with
/// `updateScene({captureUpdate: NEVER})` goes to the store as upstream's
/// micro action, from the elements as they were before the call
/// (`before`), so that no undo step ever has it.
fn apply_outcome(guard: &mut EditGuard<'_>, outcome: &DrawingOutcome, before: Option<&[Element]>) {
    if outcome.update_scene_never {
        if let Some(before) = before.filter(|b| b.len() != guard.scene.elements.len()) {
            guard.sync_history_app_state();
            let inner: &mut Inner = guard;
            inner.store.schedule_micro_action(
                CaptureUpdateAction::Never,
                before,
                &inner.history_app_state,
                Some(&inner.scene.elements),
                None,
                inner.env.as_mut(),
            );
            trigger_update(inner.env.as_mut());
        }
    }
    if let Some(action) = outcome.capture {
        guard.capture = Some(Capture::Now(action));
    }
    if outcome.revert_tool {
        guard.active_tool = Tool::Selection;
    }
    if let Some(linear) = &outcome.selected_linear_element {
        // deleted elements too: upstream keeps the editor of a line that
        // finalizing removed
        let editor = linear.as_ref().and_then(|id| {
            guard
                .scene
                .elements
                .iter()
                .find(|e| &e.id == id)
                .map(|e| LinearElementEditor::new(e, false))
        });
        guard.selection.selected_linear_element = editor;
    }
}

/// A pointer down with a drawing tool (`handleCanvasPointerDown`).
pub(crate) fn pointer_down(
    guard: &mut EditGuard<'_>,
    tool: DrawingTool,
    x: f64,
    y: f64,
    pointer: PointerKind,
    modifiers: PointerModifiers,
    pressure: f64,
) -> PointerAction {
    let event = drawing_pointer(x, y, pointer, modifiers, pressure);
    // a second pointer may end a stroke, removing it
    let before = guard
        .drawing
        .as_ref()
        .is_some_and(DrawingSession::is_pointer_down)
        .then(|| guard.scene.elements.clone());
    let outcome = guard.with_drawing(|elements, selection, session, ctx, env| {
        drawing_pointer_down(elements, selection, session, tool, event, ctx, env)
    });
    apply_outcome(guard, &outcome, before.as_deref());
    PointerAction::Draw {
        element_id: guard.drawing_element_id(),
    }
}

/// A pointer move while drawing: drags the new element, or (no pointer
/// down) moves the next point of a line placed point by point.
pub(crate) fn pointer_move(
    guard: &mut EditGuard<'_>,
    x: f64,
    y: f64,
    modifiers: PointerModifiers,
    pressure: f64,
) -> PointerAction {
    let Some(session) = &guard.drawing else {
        return PointerAction::None;
    };
    // the pointer kind only matters on pointer down
    let event = drawing_pointer(x, y, PointerKind::Mouse, modifiers, pressure);
    let outcome = if session.is_pointer_down() {
        guard.with_drawing(|elements, _, session, ctx, env| {
            drawing_pointer_move(elements, session, event, ctx, env)
        })
    } else if session.is_placing_points() {
        if drawing_hover_adds_point(&guard.scene.elements, &guard.drawing, &event) {
            // upstream captures the scene before the point is added
            guard.commit(Some(CaptureUpdateAction::Immediately));
        }
        guard.with_drawing(|elements, _, session, ctx, env| {
            drawing_hover(elements, session, event, ctx, env)
        })
    } else {
        return PointerAction::None;
    };
    apply_outcome(guard, &outcome, None);
    PointerAction::Draw {
        element_id: guard.drawing_element_id(),
    }
}

/// A pointer up (`genuine`) or cancel while drawing. Browsers report a
/// pressure of 0 on pointer up, which a stroke's last point records.
pub(crate) fn pointer_up(
    guard: &mut EditGuard<'_>,
    x: f64,
    y: f64,
    modifiers: PointerModifiers,
    genuine: bool,
) -> PointerUp {
    let event = drawing_pointer(x, y, PointerKind::Mouse, modifiers, 0.0);
    // an invisibly small shape is removed
    let before = guard.scene.elements.clone();
    let outcome = guard.with_drawing(|elements, selection, session, ctx, env| {
        drawing_pointer_up(elements, selection, session, event, ctx, env, genuine)
    });
    apply_outcome(guard, &outcome, Some(&before));
    PointerUp {
        selection: guard.selection_record(),
        active_tool: guard.active_tool_record(),
        edit_text_in_container: outcome.edit_text_in_container,
    }
}

/// Whether pointer events go to the drawing tools: a drawing tool is
/// active, or a drawing gesture is still under way (a click that finished
/// a line may already have reverted the tool).
pub(crate) fn is_drawing(inner: &Inner) -> bool {
    inner.active_tool.drawing().is_some()
        || inner
            .drawing
            .as_ref()
            .is_some_and(DrawingSession::is_pointer_down)
}

/// Whether this pointer down is the first with a pen.
pub(crate) fn is_first_pen(inner: &Inner, pointer: PointerKind) -> bool {
    pointer == PointerKind::Pen && !inner.pen_detected
}

/// What a first pen pointer down does on the web, after the pointer's own
/// handling (upstream's state update is batched, so the stroke it starts
/// keeps the old variability): pen mode turns on, and strokes vary in
/// width.
pub(crate) fn pen_detected(inner: &mut Inner) {
    inner.pen_mode = true;
    inner.pen_detected = true;
    inner.item_style.stroke_variability = StrokeVariability::Variable;
}

#[uniffi::export]
impl ExcalidrawDocument {
    /// Make `tool` the active tool, as picking it in the web editor's
    /// toolbar does. A drawing tool clears the selection and ends a line
    /// being placed point by point; the selection tool keeps the
    /// selection. `locked` keeps the tool after each drawing.
    ///
    /// DEVIATION: switching to the selection tool also ends a line being
    /// placed point by point (upstream leaves it, stale, in `newElement`).
    pub fn set_active_tool(&self, tool: Tool, locked: bool) {
        let action = if tool == Tool::Freedraw {
            CaptureUpdateAction::Immediately
        } else {
            CaptureUpdateAction::Eventually
        };
        let mut guard = self.edit(Capture::Now(action));
        guard.gesture = None;
        guard.pointer = None;
        guard.lasso = None;
        guard.active_tool = tool;
        guard.tool_locked = locked;
        if tool.drawing().is_some() {
            let Inner {
                selection, drawing, ..
            } = &mut *guard;
            set_drawing_tool_active(selection, drawing);
            guard.selection.selected_linear_element = None;
        } else {
            guard.drawing = None;
        }
        // the lasso tool starts from an empty selection (`setActiveTool`
        // without `keepSelection`)
        if tool == Tool::Lasso {
            guard.selection.selected_element_ids.clear();
            guard.selection.selected_group_ids.clear();
            guard.selection.editing_group_id = None;
        }
    }

    /// The active tool.
    pub fn active_tool(&self) -> ActiveTool {
        self.lock().active_tool_record()
    }

    /// Set the style new elements get, with the web editor's appState keys
    /// (what its property panel changes when nothing is selected), e.g.
    /// `{"currentItemStrokeColor":"#e03131","currentItemStrokeWidthKey":"bold",
    /// "currentItemRoundness":"sharp","currentItemArrowType":"elbow",
    /// "currentItemEndArrowhead":"triangle"}`. Other keys are ignored; on a
    /// wrongly typed value nothing changes.
    pub fn set_current_item(&self, style_json: String) -> Result<(), ExcalidrawError> {
        let style = parse_object(&style_json)?;
        self.lock()
            .item_style
            .apply_json(&style)
            .map_err(|reason| ExcalidrawError::InvalidJson { reason })
    }

    /// The style new elements get, as the web editor's `currentItem*`
    /// appState keys (JSON).
    pub fn current_item(&self) -> String {
        Value::Object(self.lock().item_style.to_json()).to_string()
    }

    /// The size of the canvas in CSS pixels (dp). A tap with the line or
    /// arrow tool draws a line 70% of the width long, at most 100px; an
    /// inserted image is at most half the height tall on screen (see
    /// [`Self::insert_images`]).
    pub fn set_viewport_size(&self, width: f64, height: f64) {
        let mut inner = self.lock();
        if width.is_finite() && width >= 0.0 {
            inner.viewport_width = width;
        }
        if height.is_finite() && height >= 0.0 {
            inner.viewport_height = height;
        }
    }

    /// Pen mode: fingers don't draw, only the pen does (fingers still
    /// select and pan). The web editor turns it on at the first pen
    /// stroke, and switches strokes to varying width then.
    pub fn set_pen_mode(&self, enabled: bool) {
        self.lock().pen_mode = enabled;
    }

    /// Whether pen mode is on.
    pub fn pen_mode(&self) -> bool {
        self.lock().pen_mode
    }

    /// Finish the line or arrow being placed point by point, as Enter,
    /// Escape or the web editor's "done" button do: the point following
    /// the pointer is dropped and the line is selected. Does nothing
    /// otherwise.
    pub fn finalize_drawing(&self) -> Selection {
        let mut guard = self.edit(Capture::Now(CaptureUpdateAction::Eventually));
        if guard
            .drawing
            .as_ref()
            .is_some_and(DrawingSession::is_placing_points)
        {
            let outcome = guard.with_drawing(|elements, selection, session, ctx, env| {
                action_finalize(elements, selection, session, None, ctx, env)
            });
            apply_outcome(&mut guard, &outcome, None);
        }
        guard.selection_record()
    }

    /// Whether arrows bind to the shapes their ends are on as they are drawn
    /// (the web editor's "bind arrows" preference, on by default). Holding
    /// Ctrl or Cmd (`PointerModifiers::ctrl_or_cmd`) flips it for that
    /// pointer event.
    pub fn set_binding_preference(&self, enabled: bool) {
        self.lock().binding_preference = enabled;
    }

    /// Whether arrows bind as they are drawn (see
    /// [`Self::set_binding_preference`]).
    pub fn binding_preference(&self) -> bool {
        self.lock().binding_preference
    }

    /// Whether an arrow end near the middle of a shape's side snaps to it
    /// (on by default).
    pub fn set_midpoint_snapping(&self, enabled: bool) {
        self.lock().midpoint_snapping = enabled;
    }

    /// The shape the end of the arrow being drawn, or dragged in the line
    /// editor, would bind to, for the app to highlight
    /// (`appState.suggestedBinding`).
    pub fn suggested_binding(&self) -> Option<String> {
        let inner = self.lock();
        // the line editor's, while it drags an arrow's end
        let inner_suggested = inner
            .suggested_binding
            .as_ref()
            .map(|b| b.element_id.clone());
        inner.drawing.as_ref().map_or(inner_suggested, |session| {
            session.suggested_binding().map(|b| b.element_id.clone())
        })
    }

    /// The element being drawn, if any.
    pub fn drawing_element(&self) -> Option<String> {
        self.lock().drawing_element_id()
    }

    /// Whether a line or arrow is being placed point by point (a mouse
    /// click with the line tool): later clicks add points, pointer moves
    /// without a button preview the next one, and a click on the last
    /// point, on the first (closing a line) or [`Self::finalize_drawing`]
    /// finishes it.
    pub fn is_placing_points(&self) -> bool {
        self.lock()
            .drawing
            .as_ref()
            .is_some_and(DrawingSession::is_placing_points)
    }
}
