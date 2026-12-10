//! The selection tool's effect on the selection, as pure functions over an
//! [`ElementsState`]: what a pointer down selects, box selection while the
//! pointer moves, what a click (a pointer up without a drag) does,
//! entering a group on double click, and select all.
//!
//! Port of `AppSelectionTool` (`packages/excalidraw/components/App.selectionTool.ts`:
//! `handleSelectionOnPointerDown`, `handleBoxSelectionOnPointerMove`,
//! `handleSelectionOnPointerUp`, `clearSelection`, the alt-click cycling)
//! and the parts of `App.tsx` they rely on (`initialPointerDownState`,
//! `maybeDragNewGenericElement` for the selection box, the history capture
//! of `onPointerUpFromPointerDownHandler`, the group branch of
//! `handleCanvasDoubleClick`), and of `actionSelectAll`.
//!
//! # Call order
//!
//! 1. Pointer down: the caller first checks the transform handles of the
//!    selection (and resizes instead). Otherwise
//!    [`handle_selection_on_pointer_down`] updates the selection and returns
//!    a [`SelectionPointerDown`] the caller keeps until pointer up.
//! 2. Each pointer move: [`handle_selection_on_pointer_move`] box-selects,
//!    or tells the caller to drag the selection (dragging is not ported
//!    here).
//! 3. Pointer up: [`handle_selection_on_pointer_up`] completes a click and
//!    returns whether the gesture is an undo step (`store.scheduleCapture()`).
//!
//! A double click comes after its two clicks:
//! [`handle_canvas_double_click`] (after `line_editor::double_click`), or
//! its group part alone, [`handle_double_click_on_group`]. Select all is
//! [`action_select_all`].
//!
//! # State ordering
//!
//! Upstream reads `this.state` while its `setState` calls are batched: an
//! object `setState` computed from `this.state` sees the state the event
//! started with, an updater function sees the result of the updates queued
//! before it. The functions here keep both (the "snapshot" and the pending
//! state) and apply the updates in upstream's order. Hit tests read the
//! snapshot's selection, so the given [`HitTestContext`]'s
//! `selected_element_ids` is replaced by the state's.
//!
//! # Not modeled
//!
//! Upstream's pointer down creates a selection element (`newElement`: an id
//! and a seed) and box selection mutates it (a `versionNonce` per change).
//! It is never persisted, but its draws advance the shared PRNG, so the
//! functions here draw them from the [`Env`] too; the selection box itself
//! is plain geometry.
//!
//! The line editor's parts (`selectedLinearElement`) are here as far as
//! they change the selection; its pointer handling, which changes points,
//! is `actions::line_editor`'s, which calls these.
//!
//! DEVIATION: links, image cropping, embeds and the lasso are not modeled,
//! nor is the text editor (a double click only says what it opens on);
//! each place upstream handles them says so.

use std::collections::BTreeSet;

use super::app_selection::{
    self, is_a_selected_element, is_hitting_common_bounding_box_of_selected_elements, SelectOptions,
};
use super::app_text::{
    get_text_bindable_container_at_position, start_text_editing, TextEditingContext,
    TextEditingTarget,
};
use super::groups::{
    get_elements_in_group, get_selected_group_id_for_element, get_selected_group_ids,
    is_element_in_group, is_selected_via_group,
};
use super::selection::{
    get_elements_within_selection, get_selected_elements, is_some_element_selected,
    select_groups_for_selected_elements, BoxSelectionMode, SelectedElementsOpts,
};
use super::ElementsState;
use crate::env::Env;
use crate::geometry::bounds::Bounds;
use crate::geometry::collision::hit_element_itself;
use crate::geometry::collision::{hit_element_bounding_box_only, HitTestArgs};
use crate::geometry::drag_elements::DRAGGING_THRESHOLD;
use crate::geometry::frame::{
    get_element_at_position, get_element_hit_threshold, get_elements_at_position,
    ElementAtPositionOptions, HitTestContext,
};
use crate::geometry::linear_element_editor::{handle_box_selection, LinearElementEditor};
use crate::geometry::math::{point_distance, Point};
use crate::geometry::type_checks::{
    has_bound_text_element, is_arrow_element, is_elbow_arrow, is_iframe_like_element,
    is_image_element, is_line_element, is_linear_element, is_text_bindable_container,
    is_text_element, ElementsMap,
};
use crate::model::{Element, ElementData};
use crate::rough::shape::is_transparent;
use crate::text::element::get_container_center;

/// The modifier keys of a pointer event (`event.shiftKey`,
/// `event[KEYS.CTRL_OR_CMD]`, `event.altKey`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SelectionModifiers {
    pub shift: bool,
    /// Ctrl, or Cmd on Apple platforms.
    pub ctrl_or_cmd: bool,
    pub alt: bool,
}

/// The selection part of upstream's `PointerDownState`, from pointer down
/// to pointer up. Keep it for the whole gesture and pass it to the move
/// and up handlers.
#[derive(Clone, Debug, PartialEq)]
pub struct SelectionPointerDown {
    /// `origin`: where the pointer went down (scene coordinates).
    pub origin: Point,
    /// `withCmdOrCtrl`.
    pub with_cmd_or_ctrl: bool,
    /// `hit.element`: the element hit, as it was at pointer down.
    pub hit_element: Option<Element>,
    /// `hit.allHitElements`: ids of the unlocked elements under the
    /// pointer, bottom to top.
    pub all_hit_elements: Vec<String>,
    /// `hit.wasAddedToSelection`: the pointer down selected the hit element.
    pub was_added_to_selection: bool,
    /// `hit.hasHitCommonBoundingBoxOfSelectedElements`.
    pub has_hit_common_bounding_box_of_selected_elements: bool,
    /// `hit.cycleTarget`: the element an alt-click selects on pointer up.
    pub cycle_target: Option<String>,
    /// `appState.previousSelectedElementIds`: the selection before the
    /// gesture; the pointer up compares it to decide on an undo step.
    pub previous_selected_element_ids: BTreeSet<String>,
    /// `drag.hasOccurred`: a move dragged the selection (or, with
    /// Ctrl/Cmd, would have), so the pointer up is no click.
    pub drag_has_occurred: bool,
    /// `boxSelection.hasOccurred`.
    pub box_selection_has_occurred: bool,
    /// `hit.hasBeenDuplicated`: an Alt-drag duplicated the selection
    /// (`duplicate::duplicate_dragged_selection`); the drag goes on with
    /// the copies, Alt held or not.
    pub has_been_duplicated: bool,
    /// `appState.selectionElement`'s `[x, y, width, height]`.
    pub selection_element: [f64; 4],
    /// `hit.arrowLabel`: the press grabbed the selected arrow's label
    /// (`LinearElementEditor.handlePointerDown`'s `hitBoundText`), so the
    /// gesture drags it along the arrow.
    pub hit_arrow_label: bool,
}

impl SelectionPointerDown {
    /// The selection box (`[x1, y1, x2, y2]`), once box selection started:
    /// what the app draws. On the first move it is still the empty box at
    /// the origin, as upstream's.
    pub fn selection_box(&self) -> Option<Bounds> {
        let [x, y, width, height] = self.selection_element;
        self.box_selection_has_occurred
            .then_some([x, y, x + width, y + height])
    }
}

/// `AppSelectionTool.getSelectableUnit(element)`: the group a click would
/// select (the outermost one within the edited group), or the element
/// itself.
fn get_selectable_unit<'a>(element: &'a Element, state: &ElementsState) -> &'a str {
    let editing_group_index = state
        .editing_group_id()
        .and_then(|e| element.group_ids.iter().position(|g| g == e));
    let group_ids = match editing_group_index {
        Some(i) => &element.group_ids[..i],
        None => &element.group_ids[..],
    };
    group_ids.last().map_or(element.id.as_str(), String::as_str)
}

/// `AppSelectionTool.getCyclableSelectedUnit()`: the selected unit, if
/// exactly one is selected.
fn get_cyclable_selected_unit<'a>(
    elements: &'a [Element],
    state: &ElementsState,
) -> Option<&'a str> {
    // none while the line editor is open (the crop editor is not modeled)
    if state
        .selected_linear_element
        .as_ref()
        .is_some_and(|l| l.is_editing)
    {
        return None;
    }
    let mut units: Vec<&str> = Vec::new();
    for i in get_selected_elements(
        elements,
        &state.selected_element_ids,
        SelectedElementsOpts::default(),
    ) {
        let unit = get_selectable_unit(&elements[i], state);
        if !units.contains(&unit) {
            units.push(unit);
        }
    }
    match units[..] {
        [unit] => Some(unit),
        _ => None,
    }
}

/// `AppSelectionTool.canCycleSelection()`: whether an alt-click on the
/// selection (over other elements) cycles it.
pub fn can_cycle_selection(elements: &[Element], state: &ElementsState) -> bool {
    get_cyclable_selected_unit(elements, state).is_some()
}

/// `AppSelectionTool.getSelectionCycleTarget(event, hitElements)`: the
/// element an alt-click selects: the selectable unit below the selected
/// one among `hit_elements` (positions, bottom to top), wrapping around to
/// the topmost. Inside an edited group it cycles through the group's
/// elements only.
fn get_selection_cycle_target(
    elements: &[Element],
    state: &ElementsState,
    modifiers: SelectionModifiers,
    hit_elements: &[usize],
) -> Option<usize> {
    if !modifiers.alt || modifiers.ctrl_or_cmd || modifiers.shift {
        return None;
    }
    let selected_unit = get_cyclable_selected_unit(elements, state)?;

    let editing_group_id = state.editing_group_id();
    // topmost first, each unit at its topmost hit element
    let mut units: Vec<(&str, usize)> = Vec::new();
    for &i in hit_elements.iter().rev() {
        let element = &elements[i];
        if editing_group_id.is_some_and(|g| !is_element_in_group(element, g)) {
            continue;
        }
        let unit = get_selectable_unit(element, state);
        if !units.iter().any(|(u, _)| *u == unit) {
            units.push((unit, i));
        }
    }
    let selected_index = units.iter().position(|(u, _)| *u == selected_unit)?;
    // (the selected unit itself if alone)
    Some(units[(selected_index + 1) % units.len()].1)
}

/// `AppSelectionTool.clearSelection(hitElement)`, applied to the pending
/// state: deselects all, keeping the edited group if the hit element is
/// in it.
fn clear_selection(next: &mut ElementsState, hit_element: Option<&Element>) {
    // (updater) Continue editing the same group if the user selected a
    // different element from it
    let editing_group_id = next
        .editing_group_id()
        .filter(|g| hit_element.is_some_and(|e| is_element_in_group(e, g)))
        .map(str::to_owned);
    next.selected_element_ids.clear();
    next.selected_group_ids.clear();
    next.editing_group_id = editing_group_id;
    next.selected_linear_element = None;
    // DEVIATION: `activeEmbeddable` is not modeled.
    // (`previousSelectedElementIds` is set by the caller.)
}

/// `newElement({ type: "selection", ... })`: the selection element a
/// selection pointer down creates draws an id and a seed.
pub fn create_selection_element(env: &mut dyn Env) {
    let _ = env.random_id();
    let _ = env.random_integer();
}

/// The hit test context as upstream's `this.state` gives it: the
/// selection the event started with.
fn hit_test_context(ctx: &HitTestContext, snapshot: &ElementsState) -> HitTestContext {
    HitTestContext {
        selected_element_ids: snapshot.selected_element_ids.clone(),
        ..ctx.clone()
    }
}

/// `AppSelectionTool.handleSelectionOnPointerDown(event, pointerDownState)`
/// with the selection tool, and `App.initialPointerDownState`: selects
/// what a pointer down at `origin` (scene coordinates) selects.
///
/// - On an unselected element: selects it (with its group), unless Shift
///   adds it to the selection; outside the edited group, leaves the group.
/// - Ctrl/Cmd: selects the element itself (deep selection).
/// - On empty canvas (and not within the selection's common bounding
///   box): clears the selection, unless Shift.
/// - Alt over a single selected unit: nothing yet; the pointer up selects
///   the next element below (`cycle_target`).
/// - Locked elements are never hit, and one on top hides those below
///   unless one of them is selected.
///
/// Call it only if the pointer is not on a transform handle of the
/// selection (upstream resizes then). With a line editor
/// ([`ElementsState::selected_linear_element`]), call
/// `actions::line_editor::selection_pointer_down` instead, which runs the
/// editor's pointer down first.
///
/// It creates the selection element ([`create_selection_element`]).
///
/// DEVIATION: the branches for the text editor handing over a press
/// (`hitEditedElement`), link icons (`hitLinkElement`) and image cropping
/// are not modeled, and neither is `activeLockedId` (the locked element a
/// click highlights for unlocking).
pub fn handle_selection_on_pointer_down(
    elements: &[Element],
    state: &mut ElementsState,
    origin: Point,
    modifiers: SelectionModifiers,
    ctx: &HitTestContext,
    env: &mut dyn Env,
) -> SelectionPointerDown {
    let pointer_down =
        handle_selection_on_pointer_down_with_hit(elements, state, origin, modifiers, ctx, None);
    create_selection_element(env);
    pointer_down
}

/// [`handle_selection_on_pointer_down`] after the line editor's pointer
/// down, which may have hit its element (`editor_hit`: a point handle or
/// a midpoint beyond the element's own hit area). `state` has the line
/// editor the editor's pointer down left; it creates no selection element.
pub(crate) fn handle_selection_on_pointer_down_with_hit(
    elements: &[Element],
    state: &mut ElementsState,
    origin: Point,
    modifiers: SelectionModifiers,
    ctx: &HitTestContext,
    editor_hit: Option<&str>,
) -> SelectionPointerDown {
    let snapshot = state.clone();
    let ctx = hit_test_context(ctx, &snapshot);
    let mut next = state.clone();

    // App.initialPointerDownState
    let selected_elements: Vec<&Element> = get_selected_elements(
        elements,
        &snapshot.selected_element_ids,
        SelectedElementsOpts::default(),
    )
    .into_iter()
    .map(|i| &elements[i])
    .collect();
    let mut pointer_down = SelectionPointerDown {
        origin,
        with_cmd_or_ctrl: modifiers.ctrl_or_cmd,
        hit_element: None,
        all_hit_elements: Vec::new(),
        was_added_to_selection: false,
        has_hit_common_bounding_box_of_selected_elements:
            is_hitting_common_bounding_box_of_selected_elements(
                origin,
                &selected_elements,
                ctx.zoom,
            ),
        cycle_target: None,
        has_been_duplicated: false,
        hit_arrow_label: false,
        // every path below sets `previousSelectedElementIds` to this
        previous_selected_element_ids: snapshot.selected_element_ids.clone(),
        drag_has_occurred: false,
        box_selection_has_occurred: false,
        // DEVIATION: upstream creates the selection element at the origin
        // snapped to the grid (when on); the grid is not modeled. It only
        // shows in the first move's box, which is still empty.
        selection_element: [origin[0], origin[1], 0.0, 0.0],
    };

    let [x, y] = origin;
    let all_hit_elements = get_elements_at_position(elements, x, y, false, true, &ctx);
    let unlocked_hit_elements: Vec<usize> = all_hit_elements
        .iter()
        .copied()
        .filter(|&i| !elements[i].locked)
        .collect();

    // Cannot set preferSelected in getElementAtPosition as we do in pointer move; consider:
    // A & B: both unlocked, A selected, B on top, A & B overlaps in some way
    // we want to select B when clicking on the overlapping area
    let hit_element_might_be_locked = get_element_at_position(
        elements,
        x,
        y,
        ElementAtPositionOptions {
            all_hit_elements: Some(&all_hit_elements),
            ..Default::default()
        },
        &ctx,
    );

    let hit_element: Option<usize> = if hit_element_might_be_locked
        .is_some_and(|i| elements[i].locked)
        && !unlocked_hit_elements
            .iter()
            .any(|&i| snapshot.is_selected(&elements[i].id))
    {
        None
    } else {
        // hitElement may already be set by the line editor
        editor_hit
            .and_then(|id| ElementsMap::non_deleted(elements).index_of(id))
            .or_else(|| {
                get_element_at_position(elements, x, y, ElementAtPositionOptions::default(), &ctx)
            })
    };
    let hit: Option<&Element> = hit_element.map(|i| &elements[i]);
    pointer_down.hit_element = hit.cloned();

    // For overlapped elements one position may hit multiple elements
    pointer_down.all_hit_elements = unlocked_hit_elements
        .iter()
        .map(|&i| elements[i].id.clone())
        .collect();

    // the selection cycles on pointerup — or, on an alt-drag, is what's
    // duplicated
    if let Some(target) =
        get_selection_cycle_target(elements, &snapshot, modifiers, &unlocked_hit_elements)
    {
        pointer_down.cycle_target = Some(elements[target].id.clone());
        return pointer_down;
    }

    let some_hit_element_is_selected = unlocked_hit_elements
        .iter()
        .any(|&i| snapshot.is_selected(&elements[i].id))
        || is_a_selected_element(&snapshot, hit);
    let editing = snapshot
        .selected_linear_element
        .as_ref()
        .filter(|l| l.is_editing)
        .map(|l| l.element_id.clone());
    if (hit.is_none() || !some_hit_element_is_selected)
        && !modifiers.shift
        && !pointer_down.has_hit_common_bounding_box_of_selected_elements
        && (editing.is_none() || hit.is_some_and(|h| Some(&h.id) != editing.as_ref()))
    {
        clear_selection(&mut next, hit);
    }

    if let Some(editing_id) = editing {
        // (updater) the editor stays open on a press on its element; its
        // element stays selected
        let hit_is_edited = hit.is_some_and(|h| h.id == editing_id);
        match next.selected_linear_element.as_mut() {
            Some(editor) => {
                editor.is_editing = hit_is_edited;
                next.selected_element_ids = [editor.element_id.clone()].into_iter().collect();
            }
            None => next.selected_element_ids.clear(),
        }
    } else if let Some(hit) = hit {
        // == deep selection ==
        // on CMD/CTRL, drill down to hit element regardless of groups etc.
        if modifiers.ctrl_or_cmd {
            if modifiers.alt {
                // DEVIATION: ctrl + alt starts the lasso upstream, which is
                // not modeled: the selection is left as cleared above.
                *state = next;
                return pointer_down;
            }
            if !snapshot.is_selected(&hit.id) {
                pointer_down.was_added_to_selection = true;
            }
            app_selection::select(
                elements,
                &mut next,
                [hit.id.as_str()],
                SelectOptions {
                    deep: true,
                    include_locked: false,
                },
            );
            *state = next;
            return pointer_down;
        }

        // deselect if item is selected
        // if shift is not clicked, this will always return true
        // otherwise, it will trigger selection based on current
        // state of the box
        if !snapshot.is_selected(&hit.id) {
            // if we are currently editing a group, exiting editing mode and deselect the group.
            if snapshot
                .editing_group_id()
                .is_some_and(|g| !is_element_in_group(hit, g))
            {
                app_selection::clear(&mut next);
            }

            // Add hit element to selection. At this point if we're not holding
            // SHIFT the previously selected element(s) were deselected above
            if !some_hit_element_is_selected
                && !pointer_down.has_hit_common_bounding_box_of_selected_elements
            {
                app_selection::add(elements, &mut next, [hit.id.as_str()], false);
                pointer_down.was_added_to_selection = true;
            }
        }
    }

    *state = next;
    pointer_down
}

/// What a pointer move does with the selection tool (see
/// [`handle_selection_on_pointer_move`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectionPointerMove {
    /// Drag the selected elements by `pointer - origin`: the caller does
    /// (`dragSelectedElements`), duplicating them first with Alt
    /// (`duplicateDraggedSelection`).
    DragSelection,
    /// Nothing: an alt-click still within the drag threshold, a selection
    /// of locked elements only, or the lasso (not modeled).
    None,
    /// The selection box moved and the selection follows it.
    BoxSelection,
}

/// A pointer move between [`handle_selection_on_pointer_down`] and
/// [`handle_selection_on_pointer_up`] with the selection tool: the start of
/// `AppSelectionTool.handleSelectionDragOnPointerMove` (whether the move
/// drags the selection), else [`handle_box_selection_on_pointer_move`].
///
/// A pointer down on a selected element or within the selection's common
/// bounding box drags the selection, unless with Ctrl/Cmd: then the move
/// counts as a drag (`drag_has_occurred`) but box-selects. `state` is the
/// current selection; `pointer` is in scene coordinates.
///
/// In the line editor, a Shift drag from its line box-selects points.
/// With a line editor, `actions::line_editor::selection_pointer_move`
/// handles the drags of its points first, then calls this.
///
/// DEVIATION: lasso dragging and image cropping are not modeled.
#[allow(clippy::too_many_arguments)]
pub fn handle_selection_on_pointer_move(
    elements: &[Element],
    state: &mut ElementsState,
    pointer_down: &mut SelectionPointerDown,
    pointer: Point,
    modifiers: SelectionModifiers,
    box_selection_mode: BoxSelectionMode,
    ctx: &HitTestContext,
    env: &mut dyn Env,
) -> SelectionPointerMove {
    let has_hit_a_selected_element = pointer_down
        .all_hit_elements
        .iter()
        .any(|id| state.is_selected(id));

    let is_selecting_points_in_line_editor = modifiers.shift
        && state.selected_linear_element.as_ref().is_some_and(|l| {
            l.is_editing
                && pointer_down
                    .hit_element
                    .as_ref()
                    .is_some_and(|h| h.id == l.element_id)
        });

    if (has_hit_a_selected_element || pointer_down.has_hit_common_bounding_box_of_selected_elements)
        && !is_selecting_points_in_line_editor
    {
        let selected_elements = get_selected_elements(
            elements,
            &state.selected_element_ids,
            SelectedElementsOpts::default(),
        );
        if !selected_elements.is_empty() && selected_elements.iter().all(|&i| elements[i].locked) {
            return SelectionPointerMove::None;
        }

        // an alt-drag duplicates only once it's a deliberate drag, leaving
        // alt-clicks to cycle the selection
        if modifiers.alt
            && !pointer_down.drag_has_occurred
            && point_distance(pointer_down.origin, pointer) * ctx.zoom < DRAGGING_THRESHOLD
        {
            return SelectionPointerMove::None;
        }

        // Marking that click was used for dragging to check
        // if elements should be deselected on pointerup
        pointer_down.drag_has_occurred = true;

        // prevent dragging even if we're no longer holding cmd/ctrl otherwise
        // it would have weird results (stuff jumping all over the screen)
        if !selected_elements.is_empty() && !pointer_down.with_cmd_or_ctrl {
            return SelectionPointerMove::DragSelection;
        }
    }

    if modifiers.alt {
        // DEVIATION: Alt switches the selection box to the lasso upstream,
        // which is not modeled.
        return SelectionPointerMove::None;
    }
    handle_box_selection_on_pointer_move(
        elements,
        state,
        pointer_down,
        pointer,
        modifiers,
        box_selection_mode,
        env,
    );
    SelectionPointerMove::BoxSelection
}

/// The selection box part of a pointer move (see
/// [`handle_selection_on_pointer_move`], which decides whether the move
/// box-selects): `App.maybeDragNewGenericElement` on the selection
/// element, then `AppSelectionTool.handleBoxSelectionOnPointerMove` selects
/// what the box selects.
///
/// Without Shift the box replaces the selection; with Ctrl/Cmd it keeps the
/// element hit at pointer down unless the box selects something.
///
/// As upstream's, the box only follows the pointer from the second move
/// on: the first one box-selects with the empty box at the origin.
///
/// In the line editor, the box selects its points instead
/// ([`handle_box_selection`]). A box selecting a lone line or arrow gives
/// it a line editor.
///
/// DEVIATION: `showHyperlinkPopup` is not modeled.
pub fn handle_box_selection_on_pointer_move(
    elements: &[Element],
    state: &mut ElementsState,
    pointer_down: &mut SelectionPointerDown,
    pointer: Point,
    modifiers: SelectionModifiers,
    box_selection_mode: BoxSelectionMode,
    env: &mut dyn Env,
) {
    // App.maybeDragNewGenericElement: dragNewElement on the selection
    // element (its aspect ratio is never kept)
    if pointer_down.box_selection_has_occurred {
        let [origin_x, origin_y] = pointer_down.origin;
        let [x, y] = pointer;
        let width = (origin_x - x).abs();
        let height = (origin_y - y).abs();
        let new_x = if x < origin_x {
            origin_x - width
        } else {
            origin_x
        };
        let new_y = if y < origin_y {
            origin_y - height
        } else {
            origin_y
        };
        if width != 0.0 && height != 0.0 {
            let next = [new_x, new_y, width, height];
            if next != pointer_down.selection_element {
                // `mutateElement` on the selection element
                let _ = env.random_integer();
            }
            pointer_down.selection_element = next;
        }
    }

    pointer_down.box_selection_has_occurred = true;

    // box-select line editor points
    if let Some(editor) = state
        .selected_linear_element
        .as_mut()
        .filter(|l| l.is_editing)
    {
        let [x, y, width, height] = pointer_down.selection_element;
        handle_box_selection(
            editor,
            [x, y, x + width, y + height],
            modifiers.shift,
            ElementsMap::non_deleted(elements),
        );
        return;
    }

    let snapshot = state.clone();
    let mut next = state.clone();
    // scene.getNonDeletedElements()
    let non_deleted: Vec<Element> = elements.iter().filter(|e| !e.is_deleted).cloned().collect();
    let hit_element_id = pointer_down.hit_element.as_ref().map(|e| e.id.as_str());

    let mut should_reuse_selection = true;
    if !modifiers.shift && is_some_element_selected(elements, &snapshot) {
        if let (true, Some(hit_id)) = (pointer_down.with_cmd_or_ctrl, hit_element_id) {
            next = select_groups_for_selected_elements(
                &ElementsState {
                    selected_element_ids: [hit_id.to_owned()].into_iter().collect(),
                    ..next.clone()
                },
                &non_deleted,
            );
        } else {
            should_reuse_selection = false;
        }
    }

    let [x, y, width, height] = pointer_down.selection_element;
    let elements_within_selection = get_elements_within_selection(
        &non_deleted,
        [x, y, x + width, y + height],
        ElementsMap::new(&non_deleted),
        false,
        box_selection_mode,
    );

    // (updater)
    let mut next_selected_element_ids: BTreeSet<String> = if should_reuse_selection {
        next.selected_element_ids.clone()
    } else {
        BTreeSet::new()
    };
    next_selected_element_ids.extend(
        elements_within_selection
            .iter()
            .map(|&i| non_deleted[i].id.clone()),
    );
    if let Some(hit_id) = hit_element_id {
        // if using ctrl/cmd, select the hitElement only if we
        // haven't box-selected anything else
        if elements_within_selection.is_empty() {
            next_selected_element_ids.insert(hit_id.to_owned());
        } else {
            next_selected_element_ids.remove(hit_id);
        }
    }
    let editing_group_id = if should_reuse_selection {
        next.editing_group_id.clone()
    } else {
        None
    };
    // select linear element only when we haven't box-selected anything else
    let selected_linear_element = match elements_within_selection[..] {
        [only] if is_linear_element(&non_deleted[only]) => {
            Some(LinearElementEditor::new(&non_deleted[only], false))
        }
        _ => None,
    };
    *state = select_groups_for_selected_elements(
        &ElementsState {
            selected_element_ids: next_selected_element_ids,
            selected_group_ids: Default::default(),
            editing_group_id,
            selected_linear_element,
        },
        &non_deleted,
    );
}

/// The pointer up of a selection gesture: the selection part of
/// `App.onPointerUpFromPointerDownHandler` and
/// `AppSelectionTool.handleSelectionOnPointerUp`. Returns whether the
/// gesture is an undo step (upstream's `store.scheduleCapture()`); commit
/// history then.
///
/// A click (no drag) on the element hit at pointer down selects it alone
/// (with its group), or with Shift toggles it in the selection; an
/// alt-click selects the cycle target; a click hitting only the bounding
/// box of the hit element, or only the selection's common bounding box,
/// clears the selection.
///
/// `modifiers` are the pointer up's. With a line editor, call
/// `actions::line_editor::selection_pointer_up`, which ends the editor's
/// gesture first.
///
/// DEVIATION: a click on a lone selected text (or on its container's
/// label) starts text editing upstream, without an undo step; text editing
/// is not modeled, so the caller that starts it must not capture.
/// `activeLockedId`, the lasso and image cropping are not modeled either.
pub fn handle_selection_on_pointer_up(
    elements: &[Element],
    state: &mut ElementsState,
    pointer_down: &SelectionPointerDown,
    modifiers: SelectionModifiers,
    ctx: &HitTestContext,
) -> SelectionPointerUp {
    let snapshot = state.clone();
    handle_selection_on_pointer_up_from(elements, &snapshot, state, pointer_down, modifiers, ctx)
}

/// What [`handle_selection_on_pointer_up`] did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SelectionPointerUp {
    /// The gesture is an undo step (`store.scheduleCapture()`): commit
    /// history.
    pub capture: bool,
    /// The click left the line editor (`actionToggleLinearEditor`), an undo
    /// step too.
    pub left_line_editor: bool,
    /// Upstream's handler returned early (a click clearing the selection):
    /// the app's pointer up ends there.
    pub handled: bool,
}

/// [`handle_selection_on_pointer_up`] with the state the pointer up
/// started with (`snapshot`, upstream's `this.state`) and the state its
/// earlier updates left (`state`).
pub(crate) fn handle_selection_on_pointer_up_from(
    elements: &[Element],
    snapshot: &ElementsState,
    state: &mut ElementsState,
    pointer_down: &SelectionPointerDown,
    modifiers: SelectionModifiers,
    ctx: &HitTestContext,
) -> SelectionPointerUp {
    let drag_has_occurred = pointer_down.drag_has_occurred;
    let mut next = state.clone();
    let editing = snapshot
        .selected_linear_element
        .as_ref()
        .is_some_and(|l| l.is_editing);

    // onPointerUpFromPointerDownHandler: a click not hitting the selection
    let mut capture = !pointer_down.box_selection_has_occurred
        && !pointer_down
            .all_hit_elements
            .iter()
            .any(|id| snapshot.is_selected(id));

    // handleSelectionOnPointerUp
    let hit_element = pointer_down.hit_element.as_ref();

    // alt-click: select the element below the selected one
    let cycle_target = if drag_has_occurred {
        None
    } else {
        pointer_down.cycle_target.as_deref()
    };
    if let Some(target) = cycle_target {
        app_selection::select(elements, &mut next, [target], SelectOptions::default());
    }

    if let Some(hit) = hit_element {
        if cycle_target.is_none()
            && !drag_has_occurred
            && !pointer_down.was_added_to_selection
            // if we're editing a line, pointerup shouldn't switch selection if
            // box selected
            && (!editing || !pointer_down.box_selection_has_occurred)
        {
            // when inside line editor, shift selects points instead
            if modifiers.shift && !editing {
                if snapshot.is_selected(&hit.id) {
                    if is_selected_via_group(snapshot, hit)
                        // if not dragging a linear element point (outside editor)
                        || !snapshot
                            .selected_linear_element
                            .as_ref()
                            .is_some_and(|l| l.is_dragging)
                    {
                        app_selection::remove(elements, &mut next, [hit.id.as_str()]);
                    }
                } else if let Some(frame_id) = hit
                    .frame_id
                    .as_deref()
                    .filter(|f| !f.is_empty() && snapshot.is_selected(f))
                {
                    // when hitElement is part of a selected frame, deselect the frame
                    // to avoid frame and containing elements selected simultaneously
                    let mut next_selected_element_ids = next.selected_element_ids.clone();
                    next_selected_element_ids.insert(hit.id.clone());
                    // deselect the frame
                    next_selected_element_ids.remove(frame_id);
                    // deselect groups containing the frame
                    let non_deleted: Vec<Element> =
                        elements.iter().filter(|e| !e.is_deleted).cloned().collect();
                    if let Some(frame) = ElementsMap::new(elements).get(frame_id) {
                        for group_id in &frame.group_ids {
                            for element in get_elements_in_group(&non_deleted, group_id) {
                                next_selected_element_ids.remove(&element.id);
                            }
                        }
                    }
                    next = select_groups_for_selected_elements(
                        &ElementsState {
                            selected_element_ids: next_selected_element_ids,
                            selected_group_ids: Default::default(),
                            editing_group_id: next.editing_group_id.clone(),
                            selected_linear_element: next.selected_linear_element.clone(),
                        },
                        elements,
                    );
                    // DEVIATION: `showHyperlinkPopup` is not modeled.
                } else {
                    // add element to selection while keeping prev elements selected
                    next.selected_element_ids.insert(hit.id.clone());
                }
            } else {
                app_selection::select(
                    elements,
                    &mut next,
                    [hit.id.as_str()],
                    SelectOptions::default(),
                );
            }
        }
    }

    let elements_map = ElementsMap::non_deleted(elements);
    let hits_only_bounding_box = match hit_element {
        Some(hit) => hit_element_bounding_box_only(
            HitTestArgs {
                point: pointer_down.origin,
                element: hit,
                threshold: get_element_hit_threshold(hit, ctx.zoom),
                elements_map,
                // DEVIATION: frames' name labels are not hit (see `hit_element`)
                frame_name_bound: None,
                override_should_test_inside: false,
            },
            elements_map,
        ),
        None => pointer_down.has_hit_common_bounding_box_of_selected_elements,
    };
    if cycle_target.is_none()
        && !hit_element.is_some_and(is_elbow_arrow)
        && !drag_has_occurred
        && hits_only_bounding_box
    {
        let mut left_line_editor = false;
        if editing {
            // Exit editing mode but keep the element selected
            // (`actionToggleLinearEditor`)
            if let Some(editor) = next.selected_linear_element.as_mut() {
                editor.is_editing = !editor.is_editing;
                left_line_editor = true;
            }
        } else {
            // Deselect selected elements
            app_selection::clear(&mut next);
        }
        *state = next;
        return SelectionPointerUp {
            capture,
            left_line_editor,
            handled: true,
        };
    }

    *state = next;

    // the second capture: what the gesture left selected (as `this.state`
    // had it when the pointer up started)
    capture = capture
        || is_some_element_selected(elements, snapshot)
        || pointer_down.previous_selected_element_ids != snapshot.selected_element_ids;
    SelectionPointerUp {
        capture,
        left_line_editor: false,
        handled: false,
    }
}

/// The group part of `App.handleCanvasDoubleClick` with the selection
/// tool: a double click at `point` on an element of a selected group enters
/// the group (`editingGroupId`) and selects the element alone. Returns
/// whether it did; it is then an undo step (commit history).
///
/// Upstream does nothing on an alt double click. Before the group part, it
/// toggles the line editor of a lone selected line (or arrow, with
/// Ctrl/Cmd), which `actions::line_editor::double_click` does before
/// calling this, and crops a lone selected image; after it, it edits or
/// creates text. DEVIATION: cropping and text are not modeled: for them
/// this returns false without changing the selection.
pub fn handle_double_click_on_group(
    elements: &[Element],
    state: &mut ElementsState,
    point: Point,
    modifiers: SelectionModifiers,
    ctx: &HitTestContext,
) -> bool {
    // alt-clicks cycle the selection, so their double-click does nothing
    if modifiers.alt {
        return false;
    }

    let selected_elements = get_selected_elements(
        elements,
        &state.selected_element_ids,
        SelectedElementsOpts::default(),
    );
    if let [lone] = selected_elements[..] {
        let lone = &elements[lone];
        if is_linear_element(lone)
            && ((modifiers.ctrl_or_cmd && is_arrow_element(lone) && !is_elbow_arrow(lone))
                || is_line_element(lone))
        {
            // the line editor
            return false;
        }
        if is_image_element(lone) {
            // cropping
            return false;
        }
    }

    if get_selected_group_ids(state).is_empty() {
        return false;
    }
    let ctx = hit_test_context(ctx, state);
    let Some(hit) = get_element_at_position(
        elements,
        point[0],
        point[1],
        ElementAtPositionOptions::default(),
        &ctx,
    ) else {
        return false;
    };
    let hit = &elements[hit];
    let Some(selected_group_id) = get_selected_group_id_for_element(hit, &state.selected_group_ids)
    else {
        return false;
    };
    *state = select_groups_for_selected_elements(
        &ElementsState {
            selected_element_ids: [hit.id.clone()].into_iter().collect(),
            selected_group_ids: Default::default(),
            editing_group_id: Some(selected_group_id.to_owned()),
            // (`...prevState`)
            selected_linear_element: state.selected_linear_element.clone(),
        },
        elements,
    );
    true
}

/// `App.isIframeLikeInteractive(element)`: an AI-generated iframe isn't
/// interactive while its generation is still in progress
/// (`customData.generationData.status === "pending"`).
///
/// DEVIATION: the app's own generations (`magicGenerations`) are not
/// modeled, only the element's `customData`.
pub fn is_iframe_like_interactive(element: &Element) -> bool {
    if matches!(element.data, ElementData::Iframe) {
        let status = element
            .custom_data
            .as_option()
            .and_then(|d| d.get("generationData"))
            .and_then(|d| d.get("status"));
        return status.and_then(|s| s.as_str()) != Some("pending");
    }
    true
}

/// What a double click does besides the line editor
/// ([`handle_canvas_double_click`]).
#[derive(Clone, Debug, PartialEq)]
pub enum CanvasDoubleClick {
    /// Nothing.
    None,
    /// Entered this group (`editingGroupId`), selecting the element
    /// clicked alone: an undo step.
    EnteredGroup(String),
    /// Activated this iframe or embeddable (`activeEmbeddable`).
    Embeddable(String),
    /// Opens the text editor (`startTextEditing`).
    EditText(TextEditingTarget),
}

/// `App.handleCanvasDoubleClick(event)` with the selection tool, after its
/// line editor part (`actions::line_editor::double_click`, which the caller
/// runs first and stops at when it handled the double click): a double
/// click at `point`
///
/// - with Alt does nothing (alt-clicks cycle the selection);
/// - on a lone selected image does nothing here: the caller, which keeps
///   the crop editor's state, uncrops a side or starts cropping first
///   (`maybeUncropSides`, `startImageCropping`; the FFI's `double_tap`);
/// - on an element of a selected group enters the group
///   ([`handle_double_click_on_group`]'s part);
/// - on an iframe or embeddable activates it (if interactive,
///   [`is_iframe_like_interactive`]), and does nothing else;
/// - else, unless the line editor is editing, edits text
///   ([`start_text_editing`]): in a single selected text container, or
///   the one at the point (`getTextBindableContainerAtPosition`), unless
///   Ctrl/Cmd is held; the point moves to the container's center when it
///   has a label, is filled or its outline is hit.
///
/// The caller checks the rest of upstream's guards: a line being placed
/// point by point (`multiElement`) and any tool but the selection tool
/// mean nothing happens, and so does a text being edited
/// (`editingTextElement`).
///
/// DEVIATION: view mode (`viewModeEnabled`) is not modeled.
pub fn handle_canvas_double_click(
    elements: &[Element],
    state: &mut ElementsState,
    point: Point,
    modifiers: SelectionModifiers,
    ctx: &TextEditingContext<'_>,
) -> CanvasDoubleClick {
    // alt-clicks cycle the selection, so their double-click does nothing
    if modifiers.alt {
        return CanvasDoubleClick::None;
    }
    let selected_elements = get_selected_elements(
        elements,
        &state.selected_element_ids,
        SelectedElementsOpts::default(),
    );
    let [scene_x, scene_y] = point;

    if let [lone] = selected_elements[..] {
        let lone = &elements[lone];
        let editing_it = state
            .selected_linear_element
            .as_ref()
            .is_some_and(|l| l.is_editing && l.element_id == lone.id);
        if is_line_element(lone) && editing_it {
            // the line editor's (`line_editor::double_click` handles it)
            return CanvasDoubleClick::None;
        }
        if is_image_element(lone) {
            // the caller's (`maybeUncropSides`, `startImageCropping`)
            return CanvasDoubleClick::None;
        }
    }

    let hit_ctx = hit_test_context(ctx.hit_test, state);
    if !get_selected_group_ids(state).is_empty() {
        let hit_element = get_element_at_position(
            elements,
            scene_x,
            scene_y,
            ElementAtPositionOptions::default(),
            &hit_ctx,
        );
        if let Some(hit) = hit_element {
            let hit = &elements[hit];
            if let Some(selected_group_id) =
                get_selected_group_id_for_element(hit, &state.selected_group_ids)
            {
                let selected_group_id = selected_group_id.to_owned();
                *state = select_groups_for_selected_elements(
                    &ElementsState {
                        selected_element_ids: [hit.id.clone()].into_iter().collect(),
                        selected_group_ids: Default::default(),
                        editing_group_id: Some(selected_group_id.clone()),
                        // (`...prevState`)
                        selected_linear_element: state.selected_linear_element.clone(),
                    },
                    elements,
                );
                return CanvasDoubleClick::EnteredGroup(selected_group_id);
            }
        }
    }

    // (`viewModeEnabled` is not modeled)
    let hit_element = get_element_at_position(
        elements,
        scene_x,
        scene_y,
        ElementAtPositionOptions::default(),
        &hit_ctx,
    )
    .map(|i| &elements[i]);
    if let Some(hit) = hit_element.filter(|e| is_iframe_like_element(e)) {
        if is_iframe_like_interactive(hit) {
            return CanvasDoubleClick::Embeddable(hit.id.clone());
        }
        return CanvasDoubleClick::None;
    }

    // shouldn't edit/create text when inside line editor (often false positive)
    if state
        .selected_linear_element
        .as_ref()
        .is_some_and(|l| l.is_editing)
    {
        return CanvasDoubleClick::None;
    }

    let container = if modifiers.ctrl_or_cmd {
        // skip binding to container on dblclick when holding ctrl
        None
    } else if let [lone] = selected_elements[..] {
        // a single selected element is what the double-click is about —
        // typing into it — wherever the click lands
        Some(lone).filter(|&i| is_text_bindable_container(&elements[i], false))
    } else {
        get_text_bindable_container_at_position(elements, scene_x, scene_y, ctx.hit_test)
    };

    let (mut scene_x, mut scene_y) = (scene_x, scene_y);
    if let Some(container) = container.map(|i| &elements[i]) {
        let elements_map = ElementsMap::non_deleted(elements);
        if has_bound_text_element(container)
            || !is_transparent(&container.background_color)
            || hit_element_itself(HitTestArgs {
                point: [scene_x, scene_y],
                element: container,
                elements_map,
                threshold: get_element_hit_threshold(container, ctx.hit_test.zoom),
                frame_name_bound: None,
                override_should_test_inside: false,
            })
        {
            (scene_x, scene_y) = get_container_center(container, elements);
        }
    }

    // (`insertAtParentCenter: !event.altKey`, and Alt returned above)
    let insert_at_parent_center = true;
    CanvasDoubleClick::EditText(start_text_editing(
        elements,
        state,
        scene_x,
        scene_y,
        insert_at_parent_center,
        container,
        ctx,
    ))
}

/// `actionSelectAll.perform`: the state selecting every element but bound
/// texts and locked ones, with their groups, outside any edited group. It
/// is an undo step (`CaptureUpdateAction.IMMEDIATELY`).
///
/// A lone line or arrow gets a line editor.
///
/// DEVIATION: upstream does nothing while the line editor is open; don't
/// call it then.
pub fn action_select_all(elements: &[Element]) -> ElementsState {
    let selected_element_ids: BTreeSet<String> = elements
        .iter()
        .filter(|e| {
            // `isTextElement(element) && element.containerId` (truthy)
            let is_bound_text = is_text_element(e)
                && e.text()
                    .and_then(|t| t.container_id.as_deref())
                    .is_some_and(|c| !c.is_empty());
            !e.is_deleted && !is_bound_text && !e.locked
        })
        .map(|e| e.id.clone())
        .collect();
    // single linear element selected (upstream checks the first element)
    let selected_linear_element = match (selected_element_ids.len(), elements.first()) {
        (1, Some(first)) if is_linear_element(first) => {
            Some(LinearElementEditor::new(first, false))
        }
        _ => None,
    };
    select_groups_for_selected_elements(
        &ElementsState {
            selected_element_ids,
            selected_group_ids: Default::default(),
            editing_group_id: None,
            selected_linear_element,
        },
        elements,
    )
}
