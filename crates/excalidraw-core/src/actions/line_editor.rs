//! The line editor: editing the points of a line or arrow.
//!
//! Port of `LinearElementEditor`'s pointer handling and point operations
//! (`packages/element/src/linearElementEditor.ts`: `handlePointerDown`,
//! `handlePointDragging`, `handlePointerUp`, `handlePointerMoveInEditMode`,
//! `duplicateSelectedPoints`, `deletePoints`, `addPoints`,
//! `shouldAddMidpoint`, `addMidpoint`, `moveFixedSegment`,
//! `deleteFixedSegment`), and of the editor's place in the app: the line
//! editor branches of `App.tsx` (pointer move and up, hover,
//! `handleHoverSelectedLinearElement`, double click, Enter) and of
//! `App.selectionTool.ts`, `actionFinalize` while editing,
//! `actionToggleLinearEditor`, and the point branches of
//! `actionDeleteSelected` and `actionDuplicateSelection`.
//!
//! The editor's state is [`LinearElementEditor`], kept in
//! [`ElementsState::selected_linear_element`]: a lone selected line or
//! arrow has one that isn't editing (its ends can be dragged, and a
//! two-point line's middle), and the editor proper (`is_editing`), entered
//! with a double click or Enter, edits every point.
//!
//! # Using it with the selection tool
//!
//! The selection tool's gesture goes through [`selection_pointer_down`],
//! [`selection_pointer_move`] and [`selection_pointer_up`] (which call
//! `selection_tool`'s functions), a hover (a pointer move with no button
//! down) through [`hover`], a double click through [`double_click`], and
//! keys through [`enter_key`], [`action_finalize`] (Escape while editing),
//! [`action_delete_selected_points`] and
//! [`action_duplicate_selected_points`].
//!
//! Each returns a [`LineEditorOutcome`]: what to capture for undo, and
//! whether to refresh the hover. Upstream's pointer up dispatches a
//! synthetic pointer move at the last pointer position
//! (`App.cursor.refreshHover`), with the modifier keys held then (as the
//! last key or pointer move event had them): the host calls [`hover`]
//! with those when `refresh_hover` is set.
//!
//! Like upstream's scene, a mutation of an element draws a `sceneNonce`
//! ([`trigger_update`]), and so does an action that returns elements.
//!
//! The focus point handles of a bound arrow (`geometry::focus`) are
//! hovered, pressed, dragged and released through the same calls.
//!
//! DEVIATION: dragging an arrow's label along it
//! (`arrowText.maybeDragLabel`) are not modeled, nor is re-wrapping an
//! arrow's label while its points move (`handleBindTextResize`, which needs
//! a text measurer).
//!
//! DEVIATION: `componentDidUpdate`'s deferred `actionFinalize`, when the
//! edited line is no longer selected (after an undo, a remote change or an
//! API selection), is not run here; the host calls [`action_finalize`].

use super::arrow_text::{get_bound_text_grab_offset, maybe_drag_label};
use super::drawing_tool::{
    close_line_polygon, get_locked_linear_cursor_align_size, is_invisibly_small_element,
    is_valid_polygon, DrawingPointer,
};
use super::frame::remove_arrows_without_end_in_frame;
use super::selection::{get_selected_elements, SelectedElementsOpts};
use super::selection_tool::{
    create_selection_element, handle_selection_on_pointer_down_with_hit,
    handle_selection_on_pointer_move, handle_selection_on_pointer_up_from, SelectionModifiers,
    SelectionPointerDown, SelectionPointerMove, SelectionPointerUp,
};
use super::{selection::BoxSelectionMode, ElementsState};
use crate::env::Env;
use crate::geometry::arrow_stacking::move_arrow_above_bindable;
use crate::geometry::binding::{
    BindingInitialState, BindingState, BindingStrategyOpts, StartOrEnd,
};
use crate::geometry::bounds::get_grid_point;
use crate::geometry::collision::get_elbow_drag_enclosing_ids;
use crate::geometry::drag_elements::DRAGGING_THRESHOLD;
use crate::geometry::elbow_arrow::fixed_segments_json;
use crate::geometry::focus::{
    handle_focus_point_drag, handle_focus_point_hover, handle_focus_point_pointer_down,
    handle_focus_point_pointer_up, FocusPointAppState,
};
use crate::geometry::frame::HitTestContext;
use crate::geometry::heading::{heading_is_horizontal, vector_to_heading};
use crate::geometry::linear_element_editor::{
    are_points_equal, create_point_at, get_element_absolute_coords, get_point_global_coordinates,
    get_point_index_under_cursor, get_segment_mid_point_index, get_segment_midpoint_hit_coords,
    is_point_handle, move_points, normalize_selected_points, point_dragging_updates, set_points,
    update_normalized_points, BindingUpdates, LinearEditorInitialState, LinearElementEditor,
    MovePointsOptions, PointDraggingContext, PointDraggingUpdates, PointUpdate,
    PointsPositionUpdates, SegmentMidpoint, SuggestedBinding,
};
use crate::geometry::math::{point_distance, point_rotate_rads, vector_from_point, Point};
use crate::geometry::type_checks::{
    is_arrow_element, is_elbow_arrow, is_line_element, is_linear_element, ElementsMap,
};
use crate::history::CaptureUpdateAction;
use crate::model::{Element, ElementData, FixedSegment, JsonMap};
use crate::mutate::{mutate_element, scene_mutate_element};
use crate::rough::jsmath;
use crate::scene::trigger_update;
use crate::transform::arrow_binding::bind_or_unbind_binding_element;

// ---------------------------------------------------------------------------
// The editor state the operations read
// ---------------------------------------------------------------------------

/// The editor state the line editor reads (upstream's `app.state`).
#[derive(Clone, Copy, Debug)]
pub struct LineEditorContext<'a> {
    /// `app.getEffectiveGridSize()`: the grid size if grid mode is on.
    pub grid_size: Option<f64>,
    /// `appState.zoom.value`.
    pub zoom: f64,
    /// `appState.bindingPreference`: arrows bind to shapes. Holding Ctrl
    /// flips it for that event (`appState.isBindingEnabled`).
    pub binding_enabled: bool,
    /// `appState.isMidpointSnappingEnabled`.
    pub is_midpoint_snapping_enabled: bool,
    /// For hit tests.
    pub hit_test: &'a HitTestContext,
}

impl LineEditorContext<'_> {
    /// The `appState` the focus point functions read, Ctrl flipping
    /// `isBindingEnabled`.
    fn focus_app_state(&self, ctrl_or_cmd: bool) -> FocusPointAppState {
        FocusPointAppState {
            is_binding_enabled: self.binding_enabled != ctrl_or_cmd,
            zoom: self.zoom,
        }
    }

    fn drag(&self, new_arrow: bool) -> PointDragContext {
        PointDragContext {
            grid_size: self.grid_size,
            zoom: self.zoom,
            binding_enabled: self.binding_enabled,
            is_midpoint_snapping_enabled: self.is_midpoint_snapping_enabled,
            new_arrow,
        }
    }
}

/// What dragging points reads, shared by drawing and the line editor.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PointDragContext {
    pub grid_size: Option<f64>,
    pub zoom: f64,
    pub binding_enabled: bool,
    pub is_midpoint_snapping_enabled: bool,
    /// `!!appState.newElement`: the line is being drawn.
    pub new_arrow: bool,
}

impl PointDragContext {
    /// `appState.isBindingEnabled` for an event: the preference, flipped
    /// while Ctrl is held.
    pub(crate) fn is_binding_enabled(&self, pointer: &DrawingPointer) -> bool {
        self.binding_enabled != pointer.modifiers.ctrl_or_cmd
    }

    /// The `appState` the binding strategies read.
    pub(crate) fn binding_state<'b>(
        &self,
        pointer: &DrawingPointer,
        initial_state: Option<&'b BindingInitialState>,
    ) -> BindingState<'b> {
        BindingState {
            is_binding_enabled: self.is_binding_enabled(pointer),
            is_midpoint_snapping_enabled: self.is_midpoint_snapping_enabled,
            grid_mode_enabled: self.grid_size.is_some(),
            grid_size: self.grid_size.unwrap_or(0.0),
            zoom: self.zoom,
            initial_state,
        }
    }

    /// `event[KEYS.CTRL_OR_CMD] ? null : app.getEffectiveGridSize()`.
    pub(crate) fn grid(&self, pointer: &DrawingPointer) -> Option<f64> {
        if pointer.modifiers.ctrl_or_cmd {
            None
        } else {
            self.grid_size
        }
    }
}

/// What a line editor call did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LineEditorOutcome {
    /// How the change is to be captured for undo: `Some(Immediately)` when
    /// upstream schedules a capture (or an action captures), `None` for an
    /// ordinary update (captured with the next undo step).
    pub capture: Option<CaptureUpdateAction>,
    /// Whether upstream called `store.scheduleCapture()` (as opposed to an
    /// action capturing its result).
    pub scheduled_capture: bool,
    /// Upstream's pointer up ended with `cursor.refreshHover()`: the host
    /// calls [`hover`] at the last pointer move position (or this pointer
    /// up's, if the pointer never moved), with the modifier keys held now.
    pub refresh_hover: bool,
    /// The call was the line editor's: the host has nothing else to do
    /// with the event.
    pub handled: bool,
}

impl LineEditorOutcome {
    fn capture(&mut self, action: CaptureUpdateAction) {
        let rank = |a: Option<CaptureUpdateAction>| match a {
            Some(CaptureUpdateAction::Immediately) => 2,
            Some(CaptureUpdateAction::Never) => 1,
            _ => 0,
        };
        if rank(Some(action)) > rank(self.capture) {
            self.capture = Some(action);
        }
    }

    /// `store.scheduleCapture()`.
    fn schedule_capture(&mut self) {
        self.scheduled_capture = true;
        self.capture(CaptureUpdateAction::Immediately);
    }

    /// Both outcomes, as one event's.
    pub fn merge(&mut self, other: LineEditorOutcome) {
        if let Some(c) = other.capture {
            self.capture(c);
        }
        self.scheduled_capture |= other.scheduled_capture;
        self.refresh_hover |= other.refresh_hover;
        self.handled |= other.handled;
    }

    /// An action's result with `captureUpdate: IMMEDIATELY`; with elements,
    /// `syncActionResult` replaces the scene's.
    fn action_result(&mut self, with_elements: bool, env: &mut dyn Env) {
        self.capture(CaptureUpdateAction::Immediately);
        self.handled = true;
        if with_elements {
            trigger_update(env);
        }
    }
}

fn index_of(elements: &[Element], id: &str) -> Option<usize> {
    ElementsMap::non_deleted(elements)
        .index_of(id)
        .filter(|&i| !elements[i].is_deleted)
}

fn points_of(element: &Element) -> Vec<Point> {
    element.points().unwrap_or(&[]).to_vec()
}

/// `scene.mutateElement(element, updates)` with a closure: the scene
/// updates when the element changed.
pub(crate) fn scene_mutate(
    element: &mut Element,
    env: &mut dyn Env,
    f: impl FnOnce(&mut Element),
) -> bool {
    let changed = mutate_element(element, env, f);
    if changed {
        trigger_update(env);
    }
    changed
}

/// `scene.mutateElement(element, updates)` with a JSON update (an elbow
/// arrow is routed again): the scene updates when the element changed.
fn scene_mutate_json(elements: &mut [Element], index: usize, updates: &JsonMap, env: &mut dyn Env) {
    let version = elements[index].version;
    // (cannot fail: the updates are well-formed)
    let _ = scene_mutate_element(elements, index, env, updates);
    if elements[index].version != version {
        trigger_update(env);
    }
}

/// `LinearElementEditor.movePoints`, whose `scene.mutateElement` updates
/// the scene when the element changed.
pub(crate) fn scene_move_points(
    elements: &mut [Element],
    index: usize,
    positions: PointsPositionUpdates,
    other_updates: Option<BindingUpdates>,
    options: MovePointsOptions,
    env: &mut dyn Env,
) {
    let version = elements[index].version;
    move_points(elements, index, positions, other_updates, options, env);
    if elements[index].version != version {
        trigger_update(env);
    }
}

// ---------------------------------------------------------------------------
// Dragging points (shared with drawing)
// ---------------------------------------------------------------------------

/// `determineCustomLinearAngle(pivotPoint, draggedPoint)`.
pub(crate) fn determine_custom_linear_angle(pivot: Point, dragged: Point) -> f64 {
    jsmath::atan2(dragged[1] - pivot[1], dragged[0] - pivot[0])
}

/// `LinearElementEditor._getShiftLockedDelta`: the local offset from the
/// reference point to the pointer, locked to 15° steps.
pub(crate) fn get_shift_locked_delta(
    element: &Element,
    elements_map: ElementsMap<'_>,
    reference_point: Point,
    scene_pointer: Point,
    grid_size: Option<f64>,
    custom_line_angle: Option<f64>,
) -> Point {
    let reference = get_point_global_coordinates(element, reference_point, elements_map);
    if is_elbow_arrow(element) {
        return [
            scene_pointer[0] - reference[0],
            scene_pointer[1] - reference[1],
        ];
    }
    let [grid_x, grid_y] = get_grid_point(scene_pointer[0], scene_pointer[1], grid_size);
    let (width, height) = get_locked_linear_cursor_align_size(
        reference[0],
        reference[1],
        grid_x,
        grid_y,
        custom_line_angle,
    );
    point_rotate_rads([width, height], [0.0, 0.0], -element.angle)
}

/// The delta that moves `dragged` (whose neighbor is `pivot`) to the
/// pointer (less the editor's `pointerOffset`): locked to 15° steps with
/// Shift, on the grid otherwise.
#[allow(clippy::too_many_arguments)]
pub(crate) fn dragged_point_delta(
    elements: &[Element],
    index: usize,
    pivot: Point,
    dragged: Point,
    scene_pointer: Point,
    pointer_offset: Point,
    custom_line_angle: f64,
    angle_locked: bool,
    pointer: &DrawingPointer,
    ctx: &PointDragContext,
) -> Point {
    let element = &elements[index];
    let map = ElementsMap::non_deleted(elements);
    let grid = ctx.grid(pointer);
    if angle_locked {
        let [width, height] = get_shift_locked_delta(
            element,
            map,
            pivot,
            scene_pointer,
            grid,
            Some(custom_line_angle),
        );
        let target = [width + pivot[0], height + pivot[1]];
        [target[0] - dragged[0], target[1] - dragged[1]]
    } else {
        let next = create_point_at(
            element,
            map,
            scene_pointer[0] - pointer_offset[0],
            scene_pointer[1] - pointer_offset[1],
            grid,
        );
        [next[0] - dragged[0], next[1] - dragged[1]]
    }
}

/// The point drag `handlePointDragging` and `handlePointerMove` share:
/// `pointDraggingUpdates`, `movePoints` with the new bindings, and
/// `moveArrowAboveBindable` (when only one end moves). Returns the drag's
/// suggested binding (`updates?.suggestedBinding`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn drag_points(
    elements: &mut [Element],
    index: usize,
    editor: &LinearElementEditor,
    selected: &[usize],
    delta: Point,
    scene_pointer: Point,
    pointer: &DrawingPointer,
    angle_locked: bool,
    suggested_binding: Option<&SuggestedBinding>,
    ctx: &PointDragContext,
    env: &mut dyn Env,
) -> Option<SuggestedBinding> {
    let binding_state = ctx.binding_state(pointer, Some(&editor.initial_state.binding));
    let PointDraggingUpdates {
        positions,
        updates,
        start_inside,
        end_inside,
        hit,
    } = point_dragging_updates(
        selected,
        delta[0],
        delta[1],
        scene_pointer[0],
        scene_pointer[1],
        ElementsMap::non_deleted(elements),
        &elements[index],
        &PointDraggingContext {
            binding: binding_state,
            new_arrow: ctx.new_arrow,
            grid_size: ctx.grid(pointer),
            suggested_binding,
            pointer_offset: editor.pointer_offset,
        },
        angle_locked,
        pointer.modifiers.alt,
    );
    let (start_binding, end_binding, suggested) = match updates {
        Some(u) => (u.start_binding, u.end_binding, u.suggested_binding),
        None => (None, None, None),
    };
    scene_move_points(
        elements,
        index,
        positions,
        Some(BindingUpdates {
            start_binding,
            end_binding,
        }),
        MovePointsOptions {
            is_binding_enabled: Some(binding_state.is_binding_enabled),
            is_midpoint_snapping_enabled: Some(
                ctx.is_midpoint_snapping_enabled && !angle_locked && ctx.grid_size.is_none(),
            ),
            start_inside,
            end_inside,
            ..Default::default()
        },
        env,
    );

    // Move the arrow over the bindable object in terms of z-index
    let n = elements[index].points().map_or(0, <[Point]>::len);
    let start_is_selected = selected.contains(&0);
    let end_is_selected = n > 0 && selected.contains(&(n - 1));
    if is_arrow_element(&elements[index]) && start_is_selected != end_is_selected {
        if let Some(hit) = hit {
            let id = elements[index].id.clone();
            move_arrow_above_bindable(elements, &id, &hit, env);
        }
    }
    suggested
}

/// `projectFixedPointOntoDiagonal` for the line editor's `altFocusPoint`:
/// where the other end binds on `bindable_id` once the dragged end leaves
/// it, from the arrow's position.
pub(crate) fn alt_focus_point(
    elements: &[Element],
    arrow_id: &str,
    bindable_id: &str,
    angle_locked: bool,
    ctx: &PointDragContext,
) -> Option<Point> {
    let map = ElementsMap::non_deleted(elements);
    let (arrow, bindable) = (map.get(arrow_id)?, map.get(bindable_id)?);
    crate::geometry::utils::project_fixed_point_onto_diagonal(
        arrow,
        [arrow.x, arrow.y],
        bindable,
        StartOrEnd::Start,
        map,
        ctx.zoom,
        ctx.is_midpoint_snapping_enabled && !angle_locked && ctx.grid_size.is_none(),
    )
}

/// The id of the element the arrow's end is bound to.
pub(crate) fn bound_element_id(element: &Element, start_or_end: StartOrEnd) -> Option<String> {
    let l = element.linear()?;
    match start_or_end {
        StartOrEnd::Start => l.start_binding.as_ref(),
        StartOrEnd::End => l.end_binding.as_ref(),
    }
    .map(|b| b.element_id.clone())
}

/// `LinearElementEditor.handlePointDragging(event, app, scenePointerX,
/// scenePointerY, linearElementEditor)`: moves the selected point(s) to the
/// pointer (the pressed one follows it), binding an arrow's dragged end.
/// Returns the editor upstream's returned state has, and its
/// `suggestedBinding`.
///
/// DEVIATION: an arrow's label isn't re-wrapped (`handleBindTextResize`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn handle_point_dragging(
    elements: &mut [Element],
    index: usize,
    editor: &LinearElementEditor,
    suggested_binding: Option<&SuggestedBinding>,
    scene_pointer: Point,
    pointer: &DrawingPointer,
    ctx: &PointDragContext,
    env: &mut dyn Env,
) -> (LinearElementEditor, Option<SuggestedBinding>) {
    let mut next = editor.clone();
    let points = points_of(&elements[index]);
    if points.len() < 2 {
        // upstream asserts the element has two points
        return (next, None);
    }
    let elbowed = editor.elbowed;
    let mut selected = editor.selected_points_indices.clone().unwrap_or_default();
    let mut last_clicked_point = editor.initial_state.last_clicked_point;
    let last = points.len() - 1;
    if elbowed {
        if let Some(slot) = selected.iter_mut().find(|i| **i > 0 && **i != last) {
            *slot = last;
            last_clicked_point = last as isize;
        }
    }
    if last_clicked_point < 0
        || !selected.contains(&(last_clicked_point as usize))
        || last_clicked_point as usize > last
    {
        // upstream logs an error and falls back to the last point
        last_clicked_point = last as isize;
    }
    let lcp = last_clicked_point as usize;
    // point that's being dragged (out of all selected points)
    let dragging_point = points[lcp];
    // The adjacent point to the one dragged point
    let pivot = points[if lcp == 0 { 1 } else { lcp - 1 }];
    let single_point_dragged = selected.len() == 1;
    let custom_line_angle = editor
        .custom_line_angle
        .unwrap_or_else(|| determine_custom_linear_angle(pivot, dragging_point));
    let start_is_selected = selected.contains(&0);
    let end_is_selected = selected.contains(&last);
    let angle_locked = pointer.modifiers.shift && single_point_dragged;

    let delta = dragged_point_delta(
        elements,
        index,
        pivot,
        dragging_point,
        scene_pointer,
        editor.pointer_offset,
        custom_line_angle,
        angle_locked,
        pointer,
        ctx,
    );
    let updates_suggested_binding = drag_points(
        elements,
        index,
        editor,
        &selected,
        delta,
        scene_pointer,
        pointer,
        angle_locked,
        suggested_binding,
        ctx,
        env,
    );

    // (moving the arrow above the element it binds to reorders the elements)
    let index = index_of(elements, &editor.element_id).unwrap_or(index);
    // Set the suggested binding from the updates if available
    let element = &elements[index];
    let next_suggested_binding = if is_arrow_element(element)
        && !element.locked
        && ctx.is_binding_enabled(pointer)
        && (start_is_selected || end_is_selected)
    {
        updates_suggested_binding.clone()
    } else {
        None
    };

    // Update selected points for elbow arrows because elbow arrows add and
    // remove points as they route
    let n = element.points().map_or(0, <[Point]>::len);
    let new_selected = if elbowed {
        vec![if end_is_selected {
            n.saturating_sub(1)
        } else {
            0
        }]
    } else {
        selected
    };
    let new_last_clicked_point = if elbowed {
        new_selected[0] as isize
    } else {
        last_clicked_point
    };
    let new_selected_mid_point_hovered_coords = if !start_is_selected && !end_is_selected {
        Some(get_point_global_coordinates(
            element,
            dragging_point,
            ElementsMap::non_deleted(elements),
        ))
    } else {
        None
    };

    // The "other" end's element, which the end dragged isn't over (or in the
    // binding gap of)
    let suggested_id = updates_suggested_binding.as_ref().map(|b| &b.element_id);
    let alt_focus_point_bindable = if end_is_selected {
        bound_element_id(element, StartOrEnd::Start).filter(|id| Some(id) != suggested_id)
    } else {
        None
    }
    .or_else(|| {
        if start_is_selected {
            bound_element_id(element, StartOrEnd::End).filter(|id| Some(id) != suggested_id)
        } else {
            None
        }
    });
    if editor.initial_state.binding.alt_focus_point.is_none() && is_arrow_element(element) {
        // We only set it once per arrow drag
        if let Some(bindable) = alt_focus_point_bindable {
            let id = element.id.clone();
            next.initial_state.binding.alt_focus_point =
                alt_focus_point(elements, &id, &bindable, angle_locked, ctx);
        }
    }

    next.selected_points_indices = Some(new_selected);
    next.initial_state.last_clicked_point = new_last_clicked_point;
    next.segment_mid_point_hovered_coords = new_selected_mid_point_hovered_coords;
    next.hover_point_index = new_last_clicked_point;
    next.is_dragging = true;
    next.custom_line_angle = Some(custom_line_angle);
    next.last_point_is_committed = false;
    (next, next_suggested_binding)
}

/// `LinearElementEditor.handlePointerUp(event, editingLinearElement,
/// appState, scene)`: a dragged end that closes a loop closes a line into
/// a polygon and snaps to the other end. Returns the editor with the
/// gesture ended: a click (no drag, no Shift) keeps only the point pressed
/// selected, a Shift click on a selected point deselects it.
pub(crate) fn handle_pointer_up(
    elements: &mut [Element],
    editor: &LinearElementEditor,
    shift: bool,
    zoom: f64,
    env: &mut dyn Env,
) -> LinearElementEditor {
    let Some(index) = index_of(elements, &editor.element_id) else {
        return editor.clone();
    };
    if editor.is_dragging {
        for selected in editor.selected_points_indices.clone().unwrap_or_default() {
            let points = points_of(&elements[index]);
            let last = points.len().saturating_sub(1);
            if (selected == 0 || selected == last)
                && crate::geometry::utils::is_path_a_loop(&points, zoom)
            {
                if is_line_element(&elements[index]) {
                    // (`informMutation: false`)
                    if let Some(closed) = close_line_polygon(&points) {
                        mutate_element(&mut elements[index], env, |e| {
                            if let ElementData::Line { polygon, .. } = &mut e.data {
                                *polygon = true;
                            }
                            set_points(e, closed);
                        });
                    }
                }
                let points = points_of(&elements[index]);
                let other = if selected == 0 {
                    points[points.len() - 1]
                } else {
                    points[0]
                };
                let mut updates = PointsPositionUpdates::new();
                updates.insert(selected, PointUpdate::new(other));
                scene_move_points(
                    elements,
                    index,
                    updates,
                    None,
                    MovePointsOptions::default(),
                    env,
                );
            }
        }
    }

    let mut next = editor.clone();
    next.segment_mid_point_hovered_coords = None;
    next.hover_point_index = -1;
    let last_clicked_point = editor.initial_state.last_clicked_point;
    let is_last_clicked = |s: &Option<Vec<usize>>| {
        usize::try_from(last_clicked_point)
            .ok()
            .is_some_and(|l| s.as_ref().is_some_and(|s| s.contains(&l)))
    };
    // if clicking without previously dragging a point(s), and not holding
    // shift, deselect all points except the one clicked. If holding shift,
    // toggle the point.
    next.selected_points_indices = if editor.is_dragging || shift {
        if !editor.is_dragging
            && shift
            && is_last_clicked(&editor.initial_state.prev_selected_points_indices)
        {
            editor.selected_points_indices.as_ref().map(|s| {
                s.iter()
                    .copied()
                    .filter(|&i| i as isize != last_clicked_point)
                    .collect()
            })
        } else {
            editor.selected_points_indices.clone()
        }
    } else if is_last_clicked(&editor.selected_points_indices) {
        Some(vec![last_clicked_point as usize])
    } else {
        editor.selected_points_indices.clone()
    };
    next.is_dragging = false;
    next.custom_line_angle = None;
    next.initial_state.binding.origin = None;
    next.initial_state.binding.arrow_start_is_inside = false;
    next.initial_state
        .binding
        .arrow_other_endpoint_initial_binding = None;
    next.initial_state.binding.elbow_drag_enclosing_ids = None;
    next
}

// ---------------------------------------------------------------------------
// The editor's pointer down and hover
// ---------------------------------------------------------------------------

/// What `editor_pointer_down` returns (`LinearElementEditor.handlePointerDown`'s
/// result).
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct EditorPointerDown {
    /// Alt+click in the editor added (or committed) a point at the end: the
    /// pointer down ends there.
    pub did_add_point: bool,
    /// The editor's element, when a point handle, a midpoint or the arrow's
    /// label was hit.
    pub hit_element: Option<String>,
    /// `hitBoundText`: the press grabbed the arrow's label
    /// ([`get_bound_text_grab_offset`]).
    pub hit_bound_text: bool,
    /// The editor after the pointer down.
    pub editor: Option<LinearElementEditor>,
}

/// `LinearElementEditor.handlePointerDown(event, app, store, scenePointer,
/// linearElementEditor, scene)`: a press on a point handle selects it (Shift
/// adds it to the selection), a press on a segment's midpoint readies it to
/// be dragged out as a new point, and Alt+click in the editor adds a point
/// at the end; a press on an arrow's label grabs it (`hitBoundText`), to be
/// dragged along the arrow.
pub(crate) fn editor_pointer_down(
    elements: &mut [Element],
    editor: &LinearElementEditor,
    scene_pointer: Point,
    modifiers: SelectionModifiers,
    ctx: &LineEditorContext<'_>,
    outcome: &mut LineEditorOutcome,
    env: &mut dyn Env,
) -> EditorPointerDown {
    let mut ret = EditorPointerDown::default();
    let Some(index) = index_of(elements, &editor.element_id) else {
        return ret;
    };
    let map = ElementsMap::non_deleted(elements);
    let segment_midpoint =
        get_segment_midpoint_hit_coords(editor, scene_pointer, editor.is_editing, ctx.zoom, map);
    let mut segment_midpoint_index = None;

    if let Some(mid) = segment_midpoint {
        segment_midpoint_index = Some(get_segment_mid_point_index(
            editor,
            editor.is_editing,
            ctx.zoom,
            mid,
            map,
        ));
    } else if modifiers.alt && editor.is_editing {
        if editor.last_uncommitted_point.is_none() {
            let element = &elements[index];
            let grid = if modifiers.ctrl_or_cmd {
                None
            } else {
                ctx.grid_size
            };
            let point = create_point_at(element, map, scene_pointer[0], scene_pointer[1], grid);
            let mut points = points_of(element);
            points.push(point);
            scene_mutate(&mut elements[index], env, |e| set_points(e, points));
        }
        outcome.schedule_capture();
        let element = &elements[index];
        let mut next = editor.clone();
        next.initial_state = LinearEditorInitialState {
            prev_selected_points_indices: editor.selected_points_indices.clone(),
            last_clicked_point: -1,
            segment_midpoint: SegmentMidpoint {
                value: segment_midpoint,
                index: segment_midpoint_index,
                added: false,
            },
            binding: BindingInitialState {
                origin: Some(scene_pointer),
                arrow_other_endpoint_initial_binding: element
                    .linear()
                    .and_then(|l| l.start_binding.clone()),
                ..Default::default()
            },
        };
        next.selected_points_indices = Some(vec![element
            .points()
            .map_or(0, <[Point]>::len)
            .saturating_sub(1)]);
        next.last_uncommitted_point = None;
        ret.editor = Some(next);
        ret.did_add_point = true;
        return ret;
    }

    let element = &elements[index];
    let point_index_under_cursor =
        get_point_index_under_cursor(element, map, ctx.zoom, scene_pointer[0], scene_pointer[1]);
    let clicked_point_is_handle = is_point_handle(element, point_index_under_cursor);
    let bound_text_grab_offset = get_bound_text_grab_offset(
        elements,
        editor,
        scene_pointer,
        clicked_point_is_handle,
        segment_midpoint.is_some(),
        ctx.hit_test,
    );
    let element = &elements[index];

    // when the label grab wins (possible over a non-interactive elbow route
    // point), the click must not double as a point click
    let clicked_point_index = if bound_text_grab_offset.is_some() {
        -1
    } else {
        point_index_under_cursor
    };
    ret.hit_bound_text = bound_text_grab_offset.is_some();

    if clicked_point_index >= 0 || segment_midpoint.is_some() || bound_text_grab_offset.is_some() {
        ret.hit_element = Some(element.id.clone());
    }

    let points = points_of(element);
    let target_point = usize::try_from(clicked_point_index).ok().map(|i| {
        let [x1, y1, x2, y2, _, _] = get_element_absolute_coords(element, map, false);
        point_rotate_rads(
            [element.x + points[i][0], element.y + points[i][1]],
            [(x1 + x2) / 2.0, (y1 + y2) / 2.0],
            element.angle,
        )
    });

    let next_selected_points_indices = if clicked_point_index > -1 || modifiers.shift {
        let selected = editor.selected_points_indices.as_deref().unwrap_or(&[]);
        if modifiers.shift
            || usize::try_from(clicked_point_index).is_ok_and(|i| selected.contains(&i))
        {
            let mut all: Vec<isize> = selected.iter().map(|&i| i as isize).collect();
            all.push(clicked_point_index);
            normalize_selected_points(&all)
        } else {
            Some(vec![clicked_point_index as usize])
        }
    } else {
        None
    };
    let last = points.len().saturating_sub(1) as isize;
    let elbow_drag_enclosing_ids = match target_point {
        Some(target)
            if is_elbow_arrow(element)
                && (clicked_point_index == 0 || clicked_point_index == last) =>
        {
            let binding = element.linear().and_then(|l| {
                if clicked_point_index == 0 {
                    l.start_binding.as_ref()
                } else {
                    l.end_binding.as_ref()
                }
            });
            get_elbow_drag_enclosing_ids(target, binding, map, ctx.zoom)
        }
        _ => None,
    };
    let linear = element.linear();
    let mut next = editor.clone();
    next.initial_state = LinearEditorInitialState {
        prev_selected_points_indices: editor.selected_points_indices.clone(),
        last_clicked_point: clicked_point_index,
        segment_midpoint: SegmentMidpoint {
            value: segment_midpoint,
            index: segment_midpoint_index,
            added: false,
        },
        binding: BindingInitialState {
            origin: Some(scene_pointer),
            // (`arrowStartIsInside` is for a new arrow only)
            arrow_other_endpoint_initial_binding: if next_selected_points_indices
                .as_ref()
                .is_some_and(|s| s.contains(&0))
            {
                linear.and_then(|l| l.end_binding.clone())
            } else {
                linear.and_then(|l| l.start_binding.clone())
            },
            elbow_drag_enclosing_ids,
            ..Default::default()
        },
    };
    next.selected_points_indices = next_selected_points_indices;
    next.pointer_offset = match target_point {
        Some(t) => [scene_pointer[0] - t[0], scene_pointer[1] - t[1]],
        None => bound_text_grab_offset.unwrap_or([0.0, 0.0]),
    };
    ret.editor = Some(next);
    ret
}

/// `LinearElementEditor.handlePointerMoveInEditMode(event, scenePointerX,
/// scenePointerY, app)`: in the editor, with Alt held a hover adds a point
/// at the end that follows the pointer (uncommitted until a click); without
/// it, that point is removed. Returns the editor, or `None` outside the
/// editor.
pub(crate) fn handle_pointer_move_in_edit_mode(
    elements: &mut [Element],
    editor: &LinearElementEditor,
    pointer: &DrawingPointer,
    ctx: &LineEditorContext<'_>,
    env: &mut dyn Env,
) -> Option<LinearElementEditor> {
    if !editor.is_editing {
        return None;
    }
    let Some(index) = index_of(elements, &editor.element_id) else {
        return Some(editor.clone());
    };
    let points = points_of(&elements[index]);
    let last_point = points.last().copied();
    // (upstream compares the point objects)
    let last_is_uncommitted =
        editor.last_uncommitted_point.is_some() && last_point == editor.last_uncommitted_point;

    if !pointer.modifiers.alt {
        if last_is_uncommitted {
            delete_points(elements, index, editor, &[points.len() - 1], env);
        }
        let mut next = editor.clone();
        next.last_uncommitted_point = None;
        return Some(next);
    }

    let map = ElementsMap::non_deleted(elements);
    let element = &elements[index];
    let new_point = if pointer.modifiers.shift && points.len() >= 2 {
        // `shouldRotateWithDiscreteAngle`
        let anchor = points[points.len() - 2];
        let [width, height] = get_shift_locked_delta(
            element,
            map,
            anchor,
            [pointer.x, pointer.y],
            if pointer.modifiers.ctrl_or_cmd {
                None
            } else {
                ctx.grid_size
            },
            None,
        );
        [width + anchor[0], height + anchor[1]]
    } else {
        create_point_at(
            element,
            map,
            pointer.x - editor.pointer_offset[0],
            pointer.y - editor.pointer_offset[1],
            if pointer.modifiers.ctrl_or_cmd || is_elbow_arrow(element) {
                None
            } else {
                ctx.grid_size
            },
        )
    };

    if last_is_uncommitted {
        let mut updates = PointsPositionUpdates::new();
        updates.insert(points.len() - 1, PointUpdate::new(new_point));
        scene_move_points(
            elements,
            index,
            updates,
            None,
            MovePointsOptions::default(),
            env,
        );
    } else {
        add_points(elements, index, &[new_point], env);
    }
    let mut next = editor.clone();
    next.last_uncommitted_point = elements[index].points().and_then(|p| p.last().copied());
    Some(next)
}

/// `App.handleHoverSelectedLinearElement(linearElementEditor, scenePointerX,
/// scenePointerY)`: the point handle and the segment midpoint under the
/// pointer, and the focus point handle of a bound arrow
/// (`hoveredFocusPointBinding`).
fn hover_selected_linear_element(
    elements: &[Element],
    editor: &mut LinearElementEditor,
    scene_pointer: Point,
    ctrl_or_cmd: bool,
    ctx: &LineEditorContext<'_>,
) {
    let map = ElementsMap::non_deleted(elements);
    let Some(element) = map.get(&editor.element_id).filter(|e| !e.is_deleted) else {
        return;
    };
    let hover_point_index =
        get_point_index_under_cursor(element, map, ctx.zoom, scene_pointer[0], scene_pointer[1]);
    let segment_mid_point_hovered_coords = if is_point_handle(element, hover_point_index) {
        None
    } else {
        get_segment_midpoint_hit_coords(editor, scene_pointer, editor.is_editing, ctx.zoom, map)
    };
    editor.hover_point_index = hover_point_index;
    if !are_points_equal(
        editor.segment_mid_point_hovered_coords,
        segment_mid_point_hovered_coords,
    ) {
        editor.segment_mid_point_hovered_coords = segment_mid_point_hovered_coords;
    }

    // Check for focus point hover
    let hovered_focus_point_binding = element
        .linear()
        .filter(|l| l.start_binding.is_some() || l.end_binding.is_some())
        .and_then(|_| {
            handle_focus_point_hover(
                element,
                scene_pointer[0],
                scene_pointer[1],
                map,
                ctx.focus_app_state(ctrl_or_cmd),
            )
        });
    if editor.focus.hovered_focus_point_binding != hovered_focus_point_binding {
        editor.is_dragging = false;
        editor.focus.hovered_focus_point_binding = hovered_focus_point_binding;
    }
}

/// A pointer move with no button pressed (`App.handleCanvasPointerMove`)
/// while a line or arrow is selected: in the editor, Alt adds a point that
/// follows the pointer (`handle_pointer_move_in_edit_mode`); then the
/// point handle and segment midpoint under the pointer are noted
/// (`hoverPointIndex`, `segmentMidPointHoveredCoords`).
///
/// Call it also with the modifier keys held when a pointer up asks for it
/// ([`LineEditorOutcome::refresh_hover`]).
///
/// DEVIATION: upstream skips the hover part while the pointer is on a
/// transform handle of a lone selected line outside the editor.
pub fn hover(
    elements: &mut [Element],
    state: &mut ElementsState,
    pointer: &DrawingPointer,
    ctx: &LineEditorContext<'_>,
    env: &mut dyn Env,
) -> LineEditorOutcome {
    let mut outcome = LineEditorOutcome::default();
    let Some(editor) = state.selected_linear_element.clone() else {
        return outcome;
    };
    let mut editor = editor;
    if editor.is_editing && !editor.is_dragging {
        if let Some(next) = handle_pointer_move_in_edit_mode(elements, &editor, pointer, ctx, env) {
            editor = next;
        }
    }
    hover_selected_linear_element(
        elements,
        &mut editor,
        [pointer.x, pointer.y],
        pointer.modifiers.ctrl_or_cmd,
        ctx,
    );
    outcome.handled = editor != *state.selected_linear_element.as_ref().unwrap_or(&editor);
    state.selected_linear_element = Some(editor);
    outcome
}

// ---------------------------------------------------------------------------
// Point operations
// ---------------------------------------------------------------------------

/// `LinearElementEditor.deletePoints(element, app, pointIndices)`.
pub(crate) fn delete_points(
    elements: &mut [Element],
    index: usize,
    editor: &LinearElementEditor,
    point_indices: &[usize],
    env: &mut dyn Env,
) {
    let element = &elements[index];
    let points = points_of(element);
    let is_uncommitted_point = editor.is_editing
        && editor.last_uncommitted_point.is_some()
        && editor.last_uncommitted_point == points.last().copied();
    let mut next_points: Vec<Point> = points
        .iter()
        .enumerate()
        .filter(|(i, _)| !point_indices.contains(i))
        .map(|(_, p)| *p)
        .collect();
    let is_polygon = matches!(element.data, ElementData::Line { polygon: true, .. });
    // keep polygon intact if deleting start/end point or uncommitted point
    if is_polygon
        && (is_uncommitted_point
            || point_indices.contains(&0)
            || point_indices.contains(&points.len().saturating_sub(1)))
    {
        if let Some(&last) = next_points.last() {
            next_points[0] = last;
        }
    }
    let version = elements[index].version;
    update_normalized_points(elements, index, next_points, env);
    if elements[index].version != version {
        trigger_update(env);
    }
}

/// `LinearElementEditor.addPoints(element, scene, addedPoints)`.
pub(crate) fn add_points(
    elements: &mut [Element],
    index: usize,
    added_points: &[Point],
    env: &mut dyn Env,
) {
    let element = &elements[index];
    let mut next_points = points_of(element);
    next_points.extend_from_slice(added_points);
    if matches!(element.data, ElementData::Line { polygon: true, .. }) {
        let last = next_points[next_points.len() - 1];
        next_points[0] = last;
    }
    let version = elements[index].version;
    update_normalized_points(elements, index, next_points, env);
    if elements[index].version != version {
        trigger_update(env);
    }
}

/// `LinearElementEditor.duplicateSelectedPoints(appState, scene)`: after
/// each selected point, a point halfway to the next (or a copy of the last,
/// moved 30px down and right) is added and selected instead. Returns false
/// when there's nothing to duplicate (upstream's invariants).
pub(crate) fn duplicate_selected_points(
    elements: &mut [Element],
    editor: &mut LinearElementEditor,
    env: &mut dyn Env,
) -> bool {
    if !editor.is_editing {
        return false;
    }
    let (Some(index), Some(selected)) = (
        index_of(elements, &editor.element_id),
        editor.selected_points_indices.clone(),
    ) else {
        return false;
    };
    let points = points_of(&elements[index]);
    let mut next_selected = Vec::new();
    let mut point_added_to_end = false;
    let mut index_cursor: isize = -1;
    let mut next_points = Vec::with_capacity(points.len() + selected.len());
    for (i, &p) in points.iter().enumerate() {
        index_cursor += 1;
        next_points.push(p);
        if selected.contains(&i) {
            let next_point = points.get(i + 1);
            if next_point.is_none() {
                point_added_to_end = true;
            }
            next_points.push(match next_point {
                Some(n) => [(p[0] + n[0]) / 2.0, (p[1] + n[1]) / 2.0],
                None => p,
            });
            next_selected.push((index_cursor + 1) as usize);
            index_cursor += 1;
        }
    }
    scene_mutate(&mut elements[index], env, |e| set_points(e, next_points));

    // temp hack to ensure the line doesn't move when adding point to the end,
    // potentially expanding the bounding box
    if point_added_to_end {
        let points = points_of(&elements[index]);
        let last = points[points.len() - 1];
        let mut updates = PointsPositionUpdates::new();
        updates.insert(
            points.len() - 1,
            PointUpdate::new([last[0] + 30.0, last[1] + 30.0]),
        );
        scene_move_points(
            elements,
            index,
            updates,
            None,
            MovePointsOptions::default(),
            env,
        );
    }
    editor.selected_points_indices = Some(next_selected);
    true
}

/// `LinearElementEditor.shouldAddMidpoint(linearElementEditor,
/// pointerCoords, appState, elementsMap)`: whether a drag from a segment's
/// midpoint has gone far enough to add it as a point (in the editor, any
/// distance).
pub(crate) fn should_add_midpoint(
    elements: &[Element],
    editor: &LinearElementEditor,
    pointer: Point,
    zoom: f64,
) -> bool {
    let Some(element) = ElementsMap::non_deleted(elements).get(&editor.element_id) else {
        return false;
    };
    // Elbow arrows don't allow midpoints
    if is_elbow_arrow(element) {
        return false;
    }
    let segment_midpoint = &editor.initial_state.segment_midpoint;
    let Some(origin) = editor.initial_state.binding.origin else {
        return false;
    };
    if segment_midpoint.added
        || segment_midpoint.value.is_none()
        || segment_midpoint.index.is_none()
    {
        return false;
    }
    let dist = point_distance(origin, pointer);
    editor.is_editing || dist >= DRAGGING_THRESHOLD / zoom
}

/// `LinearElementEditor.addMidpoint(linearElementEditor, pointerCoords,
/// app, snapToGrid, scene)`: the segment's midpoint becomes a point at the
/// pointer, selected and pressed. Returns the editor's next
/// `initialState` and selected points.
pub(crate) fn add_midpoint(
    elements: &mut [Element],
    editor: &LinearElementEditor,
    pointer: Point,
    grid_size: Option<f64>,
    snap_to_grid: bool,
    env: &mut dyn Env,
) -> Option<(LinearEditorInitialState, Vec<usize>)> {
    let index = index_of(elements, &editor.element_id)?;
    let segment_index =
        usize::try_from(editor.initial_state.segment_midpoint.index.unwrap_or(0)).unwrap_or(0);
    let element = &elements[index];
    let map = ElementsMap::non_deleted(elements);
    let midpoint = create_point_at(
        element,
        map,
        pointer[0],
        pointer[1],
        if snap_to_grid && !is_elbow_arrow(element) {
            grid_size
        } else {
            None
        },
    );
    let mut points = points_of(element);
    let at = segment_index.min(points.len());
    points.insert(at, midpoint);
    scene_mutate(&mut elements[index], env, |e| set_points(e, points));

    let mut initial_state = editor.initial_state.clone();
    initial_state.segment_midpoint.added = true;
    initial_state.last_clicked_point = segment_index as isize;
    Some((initial_state, vec![segment_index]))
}

/// `LinearElementEditor.moveFixedSegment(linearElement, index, x, y,
/// scene)`: an elbow arrow's segment `index` is fixed at the pointer (its
/// cross axis follows it) and the arrow routed again. Returns the editor
/// with the segment's new midpoint hovered and pressed.
pub(crate) fn move_fixed_segment(
    elements: &mut [Element],
    editor: &LinearElementEditor,
    index: isize,
    x: f64,
    y: f64,
    env: &mut dyn Env,
) -> LinearElementEditor {
    let Some(ei) = index_of(elements, &editor.element_id) else {
        return editor.clone();
    };
    if !is_elbow_arrow(&elements[ei]) {
        return editor.clone();
    }
    let element = &elements[ei];
    let points = points_of(element);
    let Ok(i) = usize::try_from(index) else {
        return editor.clone();
    };
    if i == 0 || i >= points.len() {
        return editor.clone();
    }
    let is_horizontal = heading_is_horizontal(vector_to_heading(vector_from_point(
        points[i],
        points[i - 1],
    )));
    let mut fixed: std::collections::BTreeMap<i64, FixedSegment> = element
        .arrow()
        .and_then(|a| a.fixed_segments.as_option())
        .map(|segs| segs.iter().map(|s| (s.index, s.clone())).collect())
        .unwrap_or_default();
    fixed.insert(
        i as i64,
        FixedSegment {
            index: i as i64,
            start: [
                if !is_horizontal {
                    x - element.x
                } else {
                    points[i - 1][0]
                },
                if is_horizontal {
                    y - element.y
                } else {
                    points[i - 1][1]
                },
            ],
            end: [
                if !is_horizontal {
                    x - element.x
                } else {
                    points[i][0]
                },
                if is_horizontal {
                    y - element.y
                } else {
                    points[i][1]
                },
            ],
        },
    );
    let next_fixed_segments: Vec<FixedSegment> = fixed.into_values().collect();
    let offset = next_fixed_segments
        .iter()
        .filter(|s| s.index < i as i64)
        .count();
    let mut updates = JsonMap::new();
    updates.insert(
        "fixedSegments".into(),
        fixed_segments_json(&next_fixed_segments),
    );
    scene_mutate_json(elements, ei, &updates, env);

    let element = &elements[ei];
    let Some(segment) = element
        .arrow()
        .and_then(|a| a.fixed_segments.as_option())
        .and_then(|segs| segs.get(offset))
        .cloned()
    else {
        return editor.clone();
    };
    let point = [
        element.x + (segment.start[0] + segment.end[0]) / 2.0,
        element.y + (segment.start[1] + segment.end[1]) / 2.0,
    ];
    let mut next = editor.clone();
    next.segment_mid_point_hovered_coords = Some(point);
    next.initial_state.segment_midpoint = SegmentMidpoint {
        added: false,
        index: Some(segment.index as isize),
        value: Some(point),
    };
    next
}

/// `LinearElementEditor.deleteFixedSegment(element, scene, index)`: an elbow
/// arrow's segment is routed freely again.
pub(crate) fn delete_fixed_segment(
    elements: &mut [Element],
    index: usize,
    segment_index: isize,
    env: &mut dyn Env,
) {
    let segments: Option<Vec<FixedSegment>> = elements[index]
        .arrow()
        .and_then(|a| a.fixed_segments.as_option())
        .map(|segs| {
            segs.iter()
                .filter(|s| s.index as isize != segment_index)
                .cloned()
                .collect()
        });
    let mut updates = JsonMap::new();
    updates.insert(
        "fixedSegments".into(),
        segments.map_or(serde_json::Value::Null, |s| fixed_segments_json(&s)),
    );
    scene_mutate_json(elements, index, &updates, env);
}

// ---------------------------------------------------------------------------
// The selection tool's gesture with a line editor
// ---------------------------------------------------------------------------

/// Whether the selection's transform handles are off because of the line
/// editor (`SelectionTool.getTransformHandleAt`'s first check): for a lone
/// selected line or arrow while editing it, while a point handle is
/// hovered, for an elbow arrow, and for a line of two points.
pub fn hides_transform_handles(elements: &[Element], state: &ElementsState) -> bool {
    let selected = get_selected_elements(
        elements,
        &state.selected_element_ids,
        SelectedElementsOpts::default(),
    );
    let [only] = selected[..] else {
        return false;
    };
    let element = &elements[only];
    state
        .selected_linear_element
        .as_ref()
        .is_some_and(|l| l.is_editing || l.hover_point_index != -1)
        || is_elbow_arrow(element)
        || (is_linear_element(element) && element.points().map_or(0, <[Point]>::len) == 2)
}

/// What [`selection_pointer_down`] started.
#[derive(Clone, Debug, PartialEq)]
pub enum LineEditorPointerDown {
    /// An Alt+click in the editor added (or committed) a point at the end.
    /// The gesture ends here: upstream doesn't follow its pointer moves or
    /// pointer up.
    AddedPoint,
    /// The selection tool's gesture, which the editor's pointer down may
    /// have readied a point or midpoint drag for.
    Gesture(Box<SelectionPointerDown>),
}

/// The selection tool's pointer down (`SelectionTool.handleSelectionOnPointerDown`
/// and `App.createGenericElementOnPointerDown`) with the line editor's
/// first (`editor_pointer_down`): a press on a point handle or midpoint
/// of the selected line readies a drag, and keeps the line selected even
/// beyond its own hit area; in the editor, a press elsewhere leaves it.
///
/// Call it only if the pointer is not on a transform handle (see
/// [`hides_transform_handles`]).
pub fn selection_pointer_down(
    elements: &mut [Element],
    state: &mut ElementsState,
    origin: Point,
    modifiers: SelectionModifiers,
    ctx: &LineEditorContext<'_>,
    env: &mut dyn Env,
) -> (LineEditorPointerDown, LineEditorOutcome) {
    let mut outcome = LineEditorOutcome::default();
    let mut editor_hit = None;
    let mut hit_arrow_label = false;
    if let Some(editor) = state.selected_linear_element.clone() {
        let ret = editor_pointer_down(elements, &editor, origin, modifiers, ctx, &mut outcome, env);
        if let Some(next) = ret.editor {
            state.selected_linear_element = Some(next);
        }
        if ret.did_add_point {
            outcome.handled = true;
            return (LineEditorPointerDown::AddedPoint, outcome);
        }
        editor_hit = ret.hit_element;
        hit_arrow_label = ret.hit_bound_text;

        // Also check at current pointer position if focus point is being
        // hovered (in case we're clicking directly without a prior move event)
        let map = ElementsMap::non_deleted(elements);
        if let Some(arrow) = map.get(&editor.element_id).filter(|e| is_arrow_element(e)) {
            let down = handle_focus_point_pointer_down(
                arrow,
                origin,
                map,
                ctx.focus_app_state(modifiers.ctrl_or_cmd),
            );
            // If focus point is hit, update state and prevent element selection
            if let Some(hit) = down.hit_focus_point {
                let mut next = editor.clone();
                next.focus.hovered_focus_point_binding = Some(hit);
                next.focus.dragged_focus_point_binding = Some(hit);
                next.focus.pointer_offset = down.pointer_offset;
                next.focus.arrow_other_endpoint_initial_binding =
                    down.arrow_other_endpoint_initial_binding;
                state.selected_linear_element = Some(next);
                // `App.initialPointerDownState`, with only the editor's hit
                let hit_element = editor_hit.as_deref().and_then(|id| map.get(id)).cloned();
                let pointer_down = SelectionPointerDown {
                    origin,
                    with_cmd_or_ctrl: modifiers.ctrl_or_cmd,
                    hit_element,
                    all_hit_elements: Vec::new(),
                    was_added_to_selection: false,
                    // a lone selected arrow
                    has_hit_common_bounding_box_of_selected_elements: false,
                    cycle_target: None,
                    previous_selected_element_ids: state.selected_element_ids.clone(),
                    drag_has_occurred: false,
                    box_selection_has_occurred: false,
                    has_been_duplicated: false,
                    selection_element: [origin[0], origin[1], 0.0, 0.0],
                    hit_arrow_label,
                };
                create_selection_element(env);
                return (
                    LineEditorPointerDown::Gesture(Box::new(pointer_down)),
                    outcome,
                );
            }
        }
    }
    let mut pointer_down = handle_selection_on_pointer_down_with_hit(
        elements,
        state,
        origin,
        modifiers,
        ctx.hit_test,
        editor_hit.as_deref(),
    );
    pointer_down.hit_arrow_label = hit_arrow_label;
    create_selection_element(env);
    (
        LineEditorPointerDown::Gesture(Box::new(pointer_down)),
        outcome,
    )
}

/// What [`selection_pointer_move`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineEditorPointerMove {
    /// The line editor handled it: a point, a new midpoint point or an
    /// elbow arrow's segment was dragged (or a midpoint press waits for the
    /// drag to go far enough).
    Editor,
    /// The selection tool's ([`handle_selection_on_pointer_move`]).
    Selection(SelectionPointerMove),
}

/// A pointer move during the selection tool's gesture
/// (`App.onPointerMoveFromPointerDownHandler`), after the canvas's own
/// (which in the editor removes a point Alt added): an elbow arrow's
/// pressed segment moves (`moveFixedSegment`); a pressed midpoint, dragged
/// far enough, becomes a point (`addMidpoint`); a pressed point is dragged
/// (`handlePointDragging`); otherwise the selection tool's drag or box
/// selection runs (in the editor, Shift box-selects points).
#[allow(clippy::too_many_arguments)]
pub fn selection_pointer_move(
    elements: &mut [Element],
    state: &mut ElementsState,
    suggested_binding: &mut Option<SuggestedBinding>,
    pointer_down: &mut SelectionPointerDown,
    pointer: &DrawingPointer,
    box_selection_mode: BoxSelectionMode,
    ctx: &LineEditorContext<'_>,
    env: &mut dyn Env,
) -> (LineEditorPointerMove, LineEditorOutcome) {
    let outcome = LineEditorOutcome::default();
    let scene_pointer = [pointer.x, pointer.y];

    // handleCanvasPointerMove (flushSync)
    if let Some(editor) = state
        .selected_linear_element
        .clone()
        .filter(|l| l.is_editing && !l.is_dragging)
    {
        if let Some(next) = handle_pointer_move_in_edit_mode(elements, &editor, pointer, ctx, env) {
            state.selected_linear_element = Some(next);
        }
    }

    if let Some(editor) = state.selected_linear_element.clone() {
        if drag_fixed_segment(elements, state, pointer, ctx, env) {
            return (LineEditorPointerMove::Editor, outcome);
        }

        // Handle focus point dragging if needed
        if editor.focus.dragged_focus_point_binding.is_some() {
            handle_focus_point_drag(
                elements,
                &editor.element_id,
                &editor.focus,
                scene_pointer,
                ctx.focus_app_state(pointer.modifiers.ctrl_or_cmd),
                ctx.grid_size,
                pointer.modifiers.alt,
                env,
            );
            trigger_update(env);
            let mut next = editor.clone();
            next.is_dragging = false;
            next.selected_points_indices = None;
            next.initial_state.last_clicked_point = -1;
            state.selected_linear_element = Some(next);
            return (LineEditorPointerMove::Editor, outcome);
        }

        // `arrowText.maybeDragLabel`
        let label = maybe_drag_label(
            elements,
            &editor,
            pointer_down.hit_arrow_label,
            pointer_down.origin,
            scene_pointer,
            ctx.zoom,
            env,
        );
        if let Some(next) = label.editor {
            pointer_down.drag_has_occurred = true;
            state.selected_linear_element = Some(next);
        }
        if label.owned {
            return (LineEditorPointerMove::Editor, outcome);
        }

        if should_add_midpoint(elements, &editor, scene_pointer, ctx.zoom) {
            let Some((initial_state, selected)) = add_midpoint(
                elements,
                &editor,
                scene_pointer,
                ctx.grid_size,
                !pointer.modifiers.ctrl_or_cmd,
                env,
            ) else {
                return (LineEditorPointerMove::Editor, outcome);
            };
            let mut next = editor.clone();
            next.initial_state = initial_state;
            next.selected_points_indices = Some(selected);
            next.segment_mid_point_hovered_coords = None;
            next.is_dragging = true;
            state.selected_linear_element = Some(next);
            return (LineEditorPointerMove::Editor, outcome);
        } else if editor.initial_state.segment_midpoint.value.is_some()
            && !editor.initial_state.segment_midpoint.added
        {
            return (LineEditorPointerMove::Editor, outcome);
        } else if editor.initial_state.last_clicked_point > -1 {
            let Some(index) = index_of(elements, &editor.element_id) else {
                return (LineEditorPointerMove::Editor, outcome);
            };
            let (next, next_suggested) = handle_point_dragging(
                elements,
                index,
                &editor,
                suggested_binding.as_ref(),
                scene_pointer,
                pointer,
                &ctx.drag(false),
                env,
            );
            pointer_down.drag_has_occurred = true;
            // PERF: upstream skips the state update when nothing it shows
            // changed (`suggestedBinding` is compared by reference: a binding
            // found again is a new object)
            let changed = next_suggested.is_some()
                || suggested_binding.is_some()
                || next.selected_points_indices.as_deref().unwrap_or(&[])
                    != editor.selected_points_indices.as_deref().unwrap_or(&[])
                || next.hover_point_index != editor.hover_point_index
                || next.custom_line_angle != editor.custom_line_angle
                || next.is_dragging != editor.is_dragging
                || next.initial_state.binding.alt_focus_point
                    != editor.initial_state.binding.alt_focus_point;
            if changed {
                state.selected_linear_element = Some(next);
                *suggested_binding = next_suggested;
            }
            return (LineEditorPointerMove::Editor, outcome);
        }
    }

    let modifiers = pointer.modifiers;
    let moved = handle_selection_on_pointer_move(
        elements,
        state,
        pointer_down,
        scene_pointer,
        modifiers,
        box_selection_mode,
        ctx.hit_test,
        env,
    );
    (LineEditorPointerMove::Selection(moved), outcome)
}

/// The part of the selection tool's drag (`App.onPointerMoveFromPointerDownHandler`)
/// that comes before its check of the event's target: a pressed segment of
/// an elbow arrow follows the pointer (`moveFixedSegment`). Returns whether
/// it did. [`selection_pointer_move`] runs it first.
///
/// Call it on its own for a pointer move whose target isn't an element
/// (jsdom's pointer event polyfill also dispatches each move to the window,
/// so upstream's tests run it twice per move).
pub fn drag_fixed_segment(
    elements: &mut [Element],
    state: &mut ElementsState,
    pointer: &DrawingPointer,
    ctx: &LineEditorContext<'_>,
    env: &mut dyn Env,
) -> bool {
    let Some(editor) = state.selected_linear_element.clone() else {
        return false;
    };
    // an elbow arrow's segment
    if let Some(index) = editor
        .initial_state
        .segment_midpoint
        .index
        .filter(|&i| editor.elbowed && i != 0)
    {
        let [grid_x, grid_y] = get_grid_point(pointer.x, pointer.y, ctx.drag(false).grid(pointer));
        let map = ElementsMap::non_deleted(elements);
        let index = if index < 0 {
            let probe = LinearElementEditor {
                segment_mid_point_hovered_coords: None,
                ..editor.clone()
            };
            get_segment_midpoint_hit_coords(
                &probe,
                [grid_x, grid_y],
                editor.is_editing,
                ctx.zoom,
                map,
            )
            .map_or(-1, |coords| {
                get_segment_mid_point_index(&editor, editor.is_editing, ctx.zoom, coords, map)
            })
        } else {
            index
        };
        let ret = move_fixed_segment(elements, &editor, index, grid_x, grid_y, env);
        let mut next = editor.clone();
        next.is_dragging = true;
        next.segment_mid_point_hovered_coords = ret.segment_mid_point_hovered_coords;
        next.initial_state = ret.initial_state;
        state.selected_linear_element = Some(next);
        return true;
    }

    false
}

/// The selection tool's pointer up (`App.onPointerUpFromPointerDownHandler`)
/// with the line editor's parts: in the editor, the point drag ends
/// (`handlePointerUp`, `actionFinalize` binding a dragged arrow end), and
/// the editor stays open; outside it, a dragged end of a selected line or
/// arrow is finalized the same way and an elbow arrow normalized; a click
/// on a lone line or arrow gives it an editor. Then
/// [`handle_selection_on_pointer_up`](super::selection_tool::handle_selection_on_pointer_up)
/// runs.
///
/// The outcome asks for the hover to be refreshed unless the selection's
/// pointer up ended early.
#[allow(clippy::too_many_arguments)]
pub fn selection_pointer_up(
    elements: &mut [Element],
    state: &mut ElementsState,
    suggested_binding: &mut Option<SuggestedBinding>,
    pointer_down: &SelectionPointerDown,
    pointer: &DrawingPointer,
    ctx: &LineEditorContext<'_>,
    env: &mut dyn Env,
) -> (SelectionPointerUp, LineEditorOutcome) {
    let mut outcome = LineEditorOutcome::default();
    let snapshot = state.clone();
    let hit_id = pointer_down.hit_element.as_ref().map(|e| e.id.clone());

    if let Some(editor) = snapshot.selected_linear_element.clone() {
        if editor.is_editing && editor.focus.dragged_focus_point_binding.is_none() {
            if !pointer_down.box_selection_has_occurred
                && hit_id.as_ref() != Some(&editor.element_id)
            {
                outcome.merge(action_finalize(
                    elements,
                    state,
                    suggested_binding,
                    ctx,
                    env,
                ));
            } else {
                let editing =
                    handle_pointer_up(elements, &editor, pointer.modifiers.shift, ctx.zoom, env);
                finalize_with_pointer(
                    elements,
                    state,
                    suggested_binding,
                    &editor,
                    pointer,
                    pointer_down.hit_arrow_label,
                    ctx,
                    &mut outcome,
                    env,
                );
                state.selected_linear_element = Some(editing);
                *suggested_binding = None;
            }
        } else {
            // Normalize elbow arrow points, remove close parallel segments
            if editor.elbowed {
                if let Some(index) = index_of(elements, &editor.element_id) {
                    scene_mutate_json(elements, index, &JsonMap::new(), env);
                }
            }
            if editor.focus.dragged_focus_point_binding.is_some() {
                handle_focus_point_pointer_up(elements, &editor.element_id, &editor.focus, env);
                trigger_update(env);
                if let Some(next) = state.selected_linear_element.as_mut() {
                    next.focus.dragged_focus_point_binding = None;
                    next.focus.arrow_other_endpoint_initial_binding = None;
                }
            } else if hit_id.as_ref() != Some(&editor.element_id) {
                // no line editor handles with more than one element selected
                if get_selected_elements(
                    elements,
                    &snapshot.selected_element_ids,
                    SelectedElementsOpts::default(),
                )
                .len()
                    > 1
                {
                    state.selected_linear_element = None;
                }
            } else if editor.is_dragging {
                finalize_with_pointer(
                    elements,
                    state,
                    suggested_binding,
                    &editor,
                    pointer,
                    pointer_down.hit_arrow_label,
                    ctx,
                    &mut outcome,
                    env,
                );
            }
        }
    }

    // a click on a lone line or arrow gives it an editor
    if let Some(hit) = pointer_down.hit_element.as_ref() {
        if snapshot
            .selected_linear_element
            .as_ref()
            .map(|l| &l.element_id)
            != Some(&hit.id)
            && is_linear_element(hit)
            && get_selected_elements(
                elements,
                &snapshot.selected_element_ids,
                SelectedElementsOpts::default(),
            )
            .len()
                == 1
        {
            if let Some(index) = index_of(elements, &hit.id) {
                state.selected_linear_element =
                    Some(LinearElementEditor::new(&elements[index], false));
            }
        }
    }

    let up = handle_selection_on_pointer_up_from(
        elements,
        &snapshot,
        state,
        pointer_down,
        pointer.modifiers,
        ctx.hit_test,
    );
    if up.left_line_editor {
        outcome.capture(CaptureUpdateAction::Immediately);
    }
    if up.handled {
        return (up, outcome);
    }
    if up.capture {
        outcome.schedule_capture();
    }
    *suggested_binding = None;
    outcome.refresh_hover = true;
    (up, outcome)
}

/// `actionFinalize` with a pointer (`data`), for the line editor's element:
/// the gesture ends ([`handle_pointer_up`]), an arrow's dragged ends bind
/// or unbind where they are, an edited line that no longer closes stops
/// being a polygon, and an element left invisibly small is deleted. The
/// editor ends up with no point selected, out of the editor.
///
/// `editor` is the editor before the pointer up (`appState`'s).
/// `hit_bound_text` (`data.hitBoundText`, the gesture dragged the arrow's
/// label) skips the rebinding: a label drag moves no endpoint.
#[allow(clippy::too_many_arguments)]
fn finalize_with_pointer(
    elements: &mut [Element],
    state: &mut ElementsState,
    suggested_binding: &mut Option<SuggestedBinding>,
    editor: &LinearElementEditor,
    pointer: &DrawingPointer,
    hit_bound_text: bool,
    ctx: &LineEditorContext<'_>,
    outcome: &mut LineEditorOutcome,
    env: &mut dyn Env,
) {
    let Some(index) = index_of(elements, &editor.element_id) else {
        return;
    };
    let linear_element_editor =
        handle_pointer_up(elements, editor, pointer.modifiers.shift, ctx.zoom, env);
    let id = elements[index].id.clone();

    if is_arrow_element(&elements[index])
        && editor.segment_mid_point_hovered_coords.is_none()
        // a label drag along the arrow moves no endpoint, so it must not
        // rebind either of them
        && !hit_bound_text
    {
        let points = points_of(&elements[index]);
        let selected = editor
            .selected_points_indices
            .clone()
            .unwrap_or_else(|| vec![points.len().saturating_sub(1)]);
        let angle_locked = pointer.modifiers.shift;
        let drag = ctx.drag(false);
        let grid = drag.grid(pointer);
        let map = ElementsMap::non_deleted(elements);
        let mut dragged = PointsPositionUpdates::new();
        for i in selected {
            let point = if angle_locked {
                points.get(i).copied().unwrap_or([0.0, 0.0])
            } else {
                create_point_at(
                    &elements[index],
                    map,
                    pointer.x - linear_element_editor.pointer_offset[0],
                    pointer.y - linear_element_editor.pointer_offset[1],
                    grid,
                )
            };
            dragged.insert(i, PointUpdate::new(point));
        }
        bind_or_unbind_binding_element(
            elements,
            &id,
            &dragged,
            pointer.x,
            pointer.y,
            &drag.binding_state(pointer, Some(&editor.initial_state.binding)),
            &BindingStrategyOpts {
                new_arrow: false,
                alt_key: pointer.modifiers.alt,
                angle_locked,
                grid_size: ctx.grid_size,
                ..Default::default()
            },
            env,
        );
    } else if is_line_element(&elements[index])
        && editor.is_editing
        && !is_valid_polygon(&points_of(&elements[index]))
    {
        scene_mutate(&mut elements[index], env, |e| {
            if let ElementData::Line { polygon, .. } = &mut e.data {
                *polygon = false;
            }
        });
    }
    // with its ends where they ended up
    remove_arrows_without_end_in_frame(elements, std::slice::from_ref(&id), env);

    let too_few = elements[index].points().map_or(0, <[Point]>::len) < 2;
    if is_invisibly_small_element(&elements[index]) {
        // upstream marks it deleted twice, keeping the second
        // (`newElementWith`)
        let _ = env.random_integer();
    }
    if too_few || is_invisibly_small_element(&elements[index]) {
        mutate_element(&mut elements[index], env, |e| e.is_deleted = true);
    }

    let mut next = linear_element_editor;
    next.selected_points_indices = None;
    next.is_editing = false;
    next.initial_state.last_clicked_point = -1;
    next.pointer_offset = [0.0, 0.0];
    state.selected_linear_element = Some(next);
    *suggested_binding = None;
    outcome.action_result(true, env);
}

// ---------------------------------------------------------------------------
// Actions and keys
// ---------------------------------------------------------------------------

/// `actionFinalize` with no line being drawn (Escape in the editor, or a
/// pointer up off the edited line): the selected element closes into a
/// polygon if its ends meet (a line), an invisibly small one is deleted,
/// and a line or arrow gets a new editor, out of the editor.
pub fn action_finalize(
    elements: &mut [Element],
    state: &mut ElementsState,
    suggested_binding: &mut Option<SuggestedBinding>,
    ctx: &LineEditorContext<'_>,
    env: &mut dyn Env,
) -> LineEditorOutcome {
    let mut outcome = LineEditorOutcome::default();
    let element_index = match state.selected_element_ids.iter().collect::<Vec<_>>()[..] {
        [only] => index_of(elements, only),
        _ => None,
    };

    let mut selected_linear_element = state.selected_linear_element.clone();
    if let Some(i) = element_index {
        if is_invisibly_small_element(&elements[i]) {
            mutate_element(&mut elements[i], env, |e| e.is_deleted = true);
        }
        if is_linear_element(&elements[i]) {
            // If the multi point line closes the loop, set the last point to
            // first point. This ensures that loop remains closed at different
            // scales.
            let points = points_of(&elements[i]);
            if crate::geometry::utils::is_path_a_loop(&points, ctx.zoom)
                && is_line_element(&elements[i])
            {
                let first = points[0];
                let mut closed = points.clone();
                let n = closed.len();
                closed[n - 1] = first;
                scene_mutate(&mut elements[i], env, |e| {
                    set_points(e, closed);
                    if let ElementData::Line { polygon, .. } = &mut e.data {
                        *polygon = true;
                    }
                });
            }
            if is_line_element(&elements[i]) && !is_valid_polygon(&points_of(&elements[i])) {
                scene_mutate(&mut elements[i], env, |e| {
                    if let ElementData::Line { polygon, .. } = &mut e.data {
                        *polygon = false;
                    }
                });
            }
            // To select the linear element when user has finished mutipoint
            // editing
            selected_linear_element = Some(LinearElementEditor::new(&elements[i], false));
        }
        state.selected_element_ids.insert(elements[i].id.clone());
    }
    state.selected_linear_element = selected_linear_element.map(|mut l| {
        l.initial_state.last_clicked_point = -1;
        l.initial_state.binding.origin = None;
        l
    });
    *suggested_binding = None;
    outcome.action_result(true, env);
    outcome
}

/// `actionToggleLinearEditor`: enters or leaves the editor of the selected
/// line or arrow.
pub fn action_toggle_linear_editor(state: &mut ElementsState) -> LineEditorOutcome {
    let mut outcome = LineEditorOutcome::default();
    if let Some(editor) = state.selected_linear_element.as_mut() {
        editor.is_editing = !editor.is_editing;
        outcome.capture(CaptureUpdateAction::Immediately);
        outcome.handled = true;
    }
    outcome
}

/// Enter (`App.onKeyDown`): enters the editor of a lone selected line, or
/// with Ctrl/Cmd of a lone selected arrow (not an elbow arrow, though the
/// key still captures).
pub fn enter_key(
    elements: &[Element],
    state: &mut ElementsState,
    ctrl_or_cmd: bool,
) -> LineEditorOutcome {
    let mut outcome = LineEditorOutcome::default();
    let selected = get_selected_elements(
        elements,
        &state.selected_element_ids,
        SelectedElementsOpts::default(),
    );
    let [only] = selected[..] else {
        return outcome;
    };
    let element = &elements[only];
    if !(ctrl_or_cmd || is_line_element(element)) || !is_linear_element(element) {
        return outcome;
    }
    let editing_it = state
        .selected_linear_element
        .as_ref()
        .is_some_and(|l| l.is_editing && l.element_id == element.id);
    if !editing_it {
        outcome.schedule_capture();
        outcome.handled = true;
        if !is_elbow_arrow(element) {
            outcome.merge(action_toggle_linear_editor(state));
        }
    }
    outcome
}

/// A double click (`App.handleCanvasDoubleClick`) on a lone selected line
/// enters its editor (an arrow's with Ctrl/Cmd); on an elbow arrow's fixed
/// segment it releases the segment (`deleteFixedSegment`). Returns
/// `handled: false` when the double click is for the rest of the app (the
/// group editing of `handle_double_click_on_group`).
pub fn double_click(
    elements: &mut [Element],
    state: &mut ElementsState,
    pointer: &DrawingPointer,
    ctx: &LineEditorContext<'_>,
    env: &mut dyn Env,
) -> LineEditorOutcome {
    let mut outcome = LineEditorOutcome::default();
    // alt-clicks cycle the selection, so their double-click does nothing
    if pointer.modifiers.alt {
        return outcome;
    }
    let selected = get_selected_elements(
        elements,
        &state.selected_element_ids,
        SelectedElementsOpts::default(),
    );
    let [only] = selected[..] else {
        return outcome;
    };
    let element = &elements[only];
    if !is_linear_element(element) {
        return outcome;
    }
    let editing_it = state
        .selected_linear_element
        .as_ref()
        .is_some_and(|l| l.is_editing && l.element_id == element.id);
    let is_simple_arrow = is_arrow_element(element) && !is_elbow_arrow(element);
    if ((pointer.modifiers.ctrl_or_cmd && is_simple_arrow) || is_line_element(element))
        && !editing_it
    {
        return action_toggle_linear_editor(state);
    }
    if let (Some(editor), true) = (
        state.selected_linear_element.clone(),
        is_elbow_arrow(element),
    ) {
        let scene_pointer = [pointer.x, pointer.y];
        let map = ElementsMap::non_deleted(elements);
        let hit_coords = get_segment_midpoint_hit_coords(
            &editor,
            scene_pointer,
            editor.is_editing,
            ctx.zoom,
            map,
        );
        let mid_point = hit_coords.map_or(-1, |c| {
            get_segment_mid_point_index(&editor, editor.is_editing, ctx.zoom, c, map)
        });
        if mid_point > 0 {
            outcome.schedule_capture();
            outcome.handled = true;
            delete_fixed_segment(elements, only, mid_point, env);
            let map = ElementsMap::non_deleted(elements);
            let probe = LinearElementEditor {
                segment_mid_point_hovered_coords: None,
                ..editor.clone()
            };
            let next_coords = get_segment_midpoint_hit_coords(
                &probe,
                scene_pointer,
                editor.is_editing,
                ctx.zoom,
                map,
            );
            let next_index = next_coords
                .map(|c| get_segment_mid_point_index(&editor, editor.is_editing, ctx.zoom, c, map));
            let mut next = editor;
            next.initial_state.segment_midpoint = SegmentMidpoint {
                index: next_index,
                value: hit_coords,
                added: false,
            };
            next.segment_mid_point_hovered_coords = next_coords;
            state.selected_linear_element = Some(next);
            return outcome;
        }
    } else if editing_it && is_line_element(element) {
        outcome.handled = true;
    }
    outcome
}

/// `actionDeleteSelected` in the editor: deletes the selected points (the
/// point before the first becomes selected), or the element when all are
/// selected. Does nothing without a selected point. Returns `None` outside
/// the editor, where the elements are deleted
/// (`actions::delete::delete_selected_elements`).
pub fn action_delete_selected_points(
    elements: &mut [Element],
    state: &mut ElementsState,
    env: &mut dyn Env,
) -> Option<LineEditorOutcome> {
    let editor = state
        .selected_linear_element
        .clone()
        .filter(|l| l.is_editing)?;
    let mut outcome = LineEditorOutcome::default();
    let Some(index) = index_of(elements, &editor.element_id) else {
        return Some(outcome);
    };
    // no point selected: do nothing, as deleting the whole element is most
    // likely a mistake
    let Some(selected) = editor.selected_points_indices.clone() else {
        return Some(outcome);
    };
    if selected.len() >= elements[index].points().map_or(0, <[Point]>::len) {
        mutate_element(&mut elements[index], env, |e| e.is_deleted = true);
        let next = super::delete::handle_group_editing_state(state.clone(), elements);
        *state = ElementsState {
            selected_linear_element: None,
            ..next
        };
        outcome.action_result(true, env);
        return Some(outcome);
    }
    delete_points(elements, index, &editor, &selected, env);
    if let Some(l) = state.selected_linear_element.as_mut() {
        l.selected_points_indices = Some(vec![if selected[0] > 0 { selected[0] - 1 } else { 0 }]);
    }
    outcome.action_result(true, env);
    Some(outcome)
}

/// `actionDuplicateSelection` in the editor
/// ([`duplicate_selected_points`]). Returns `None` outside the editor.
pub fn action_duplicate_selected_points(
    elements: &mut [Element],
    state: &mut ElementsState,
    env: &mut dyn Env,
) -> Option<LineEditorOutcome> {
    let mut editor = state
        .selected_linear_element
        .clone()
        .filter(|l| l.is_editing)?;
    let mut outcome = LineEditorOutcome::default();
    if duplicate_selected_points(elements, &mut editor, env) {
        state.selected_linear_element = Some(editor);
        outcome.action_result(true, env);
    }
    Some(outcome)
}
