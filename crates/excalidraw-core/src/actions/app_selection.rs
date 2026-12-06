//! Port of `packages/excalidraw/components/App.selection.ts`: the selection
//! rules (`getSelectionStateForElements`, `getSelectionStateAddingElements`,
//! `getSelectionStateRemovingElements`) and the `AppSelection` class
//! (`select`, `add`, `remove`, `clear`, ...) as free functions over an
//! [`ElementsState`].
//!
//! The rules: an element is selected with its group (within the edited
//! group), a frame and its children aren't selected at the same time,
//! locked elements aren't selected (unless asked), and bound text is left
//! to its container.
//!
//! `elements` is always the scene's array (deleted elements included); the
//! functions read its non-deleted elements, as upstream reads
//! `scene.getNonDeletedElements()`.
//!
//! The selection rules also give a lone selected line or arrow its line
//! editor (`withLinearElementEditor`, [`ElementsState::selected_linear_element`]).

use std::collections::{BTreeSet, HashSet};

use super::groups::get_selected_group_for_element;
use super::selection::{
    get_selected_elements, select_groups_for_selected_elements, SelectedElementsOpts,
};
use super::ElementsState;
use crate::geometry::bounds::get_common_bounds;
use crate::geometry::frame::DEFAULT_COLLISION_THRESHOLD;
use crate::geometry::linear_element_editor::LinearElementEditor;
use crate::geometry::math::Point;
use crate::geometry::type_checks::{
    is_bound_to_container, is_frame_like_element, is_linear_element, ElementsMap,
};
use crate::model::Element;
use crate::rough::jsmath;

/// `DEFAULT_TRANSFORM_HANDLE_SPACING` (`common/src/constants.ts`).
// DUP(transform_handles): `geometry::transform_handles` defines it too.
const DEFAULT_TRANSFORM_HANDLE_SPACING: f64 = 2.0;

/// The element's `frameId` if set (JS truthiness: `""` is none).
fn frame_id_of(element: &Element) -> Option<&str> {
    element.frame_id.as_deref().filter(|f| !f.is_empty())
}

/// `getFramesSelectedViaGroups(elements, allElements, editingGroupId)`: the
/// frames that selecting `elements` selects through their groups (their
/// outermost group within the edited one), for the elements that are
/// neither frames nor in frames.
pub fn get_frames_selected_via_groups(
    elements: &[&Element],
    all_elements: &[Element],
    editing_group_id: Option<&str>,
) -> HashSet<String> {
    let editing_group_id = editing_group_id.filter(|g| !g.is_empty());
    let mut group_ids: HashSet<&str> = HashSet::new();
    for element in elements {
        if is_frame_like_element(element) || frame_id_of(element).is_some() {
            continue;
        }
        let editing_group_index =
            editing_group_id.and_then(|e| element.group_ids.iter().position(|g| g == e));
        let element_group_ids = match editing_group_index {
            Some(i) => &element.group_ids[..i],
            None => &element.group_ids[..],
        };
        if let Some(last) = element_group_ids.last() {
            group_ids.insert(last);
        }
    }

    let mut frame_ids = HashSet::new();
    if !group_ids.is_empty() {
        for element in all_elements.iter().filter(|e| !e.is_deleted) {
            if is_frame_like_element(element)
                && element
                    .group_ids
                    .iter()
                    .any(|g| group_ids.contains(g.as_str()))
            {
                frame_ids.insert(element.id.clone());
            }
        }
    }
    frame_ids
}

/// `getSelectionStateForElements(targetElements, allElements, appState,
/// deep)`: the selection of `target_elements` alone, with their groups
/// (within the edited group). A frame wins over its children and bound
/// text is left to its container.
///
/// With `deep` (Ctrl/Cmd+click), the elements themselves are selected
/// rather than their groups, and their innermost group is edited if they
/// share it (no group otherwise).
pub fn get_selection_state_for_elements(
    target_elements: &[&Element],
    all_elements: &[Element],
    state: &ElementsState,
    deep: bool,
) -> ElementsState {
    let elements: Vec<&Element> = target_elements
        .iter()
        .copied()
        .filter(|e| !is_bound_to_container(e))
        .collect();

    let mut editing_group_id = state.editing_group_id.clone();
    if deep {
        let innermost_group_ids: HashSet<Option<&String>> =
            elements.iter().map(|e| e.group_ids.first()).collect();
        editing_group_id = if innermost_group_ids.len() == 1 {
            innermost_group_ids.into_iter().next().flatten().cloned()
        } else {
            None
        };
    }

    // frames win over their children: frames selected, or selected through
    // the groups (not when deep, selecting no groups)
    let mut selected_frame_ids = if deep {
        HashSet::new()
    } else {
        get_frames_selected_via_groups(&elements, all_elements, editing_group_id.as_deref())
    };
    for element in &elements {
        if is_frame_like_element(element) {
            selected_frame_ids.insert(element.id.clone());
        }
    }
    let selected_element_ids: BTreeSet<String> = elements
        .iter()
        .filter(|e| !frame_id_of(e).is_some_and(|f| selected_frame_ids.contains(f)))
        .map(|e| e.id.clone())
        .collect();

    let next = if deep {
        ElementsState {
            selected_element_ids,
            selected_group_ids: Default::default(),
            editing_group_id,
            selected_linear_element: None,
        }
    } else {
        select_groups_for_selected_elements(
            &ElementsState {
                selected_element_ids,
                selected_group_ids: Default::default(),
                editing_group_id,
                selected_linear_element: None,
            },
            all_elements,
        )
    };
    with_linear_element_editor(next, all_elements, state)
}

/// `getSelectionStateAddingElements(targetElements, allElements,
/// appState)`: the selection with `target_elements` added, with their
/// groups (within the edited group).
///
/// A frame and its children aren't selected at the same time: an added
/// frame deselects its children, an added child of a selected (or added)
/// frame is left out, and adding elements grouped with frames deselects
/// those frames' children (and leaves the added ones out).
///
/// DEVIATION: in upstream's element link selector dialog the added elements
/// replace the selection; dialogs are not modeled.
pub fn get_selection_state_adding_elements(
    target_elements: &[&Element],
    all_elements: &[Element],
    state: &ElementsState,
) -> ElementsState {
    let elements: Vec<&Element> = target_elements
        .iter()
        .copied()
        .filter(|e| !is_bound_to_container(e))
        .collect();

    let mut next_selected_element_ids = state.selected_element_ids.clone();
    for element in &elements {
        next_selected_element_ids.insert(element.id.clone());
    }

    // frames win over their children: the added frames, and the frames
    // selected through the groups of the added elements
    let added_frame_ids: HashSet<&str> = elements
        .iter()
        .filter(|e| is_frame_like_element(e))
        .map(|e| e.id.as_str())
        .collect();
    let frames_in_added_groups =
        get_frames_selected_via_groups(&elements, all_elements, state.editing_group_id());
    for element in &elements {
        if let Some(frame_id) = frame_id_of(element) {
            if !is_frame_like_element(element)
                && (next_selected_element_ids.contains(frame_id)
                    || frames_in_added_groups.contains(frame_id))
            {
                next_selected_element_ids.remove(&element.id);
            }
        }
    }

    // deselect the previously selected children of those frames (and their
    // groups)
    if !added_frame_ids.is_empty() || !frames_in_added_groups.is_empty() {
        let non_deleted = || all_elements.iter().filter(|e| !e.is_deleted);
        let mut deselected_group_ids: HashSet<&str> = HashSet::new();
        for element in non_deleted() {
            let Some(frame_id) = frame_id_of(element) else {
                continue;
            };
            if !state.is_selected(&element.id) {
                continue;
            }
            if added_frame_ids.contains(frame_id) {
                next_selected_element_ids.remove(&element.id);
            }
            if frames_in_added_groups.contains(frame_id) {
                next_selected_element_ids.remove(&element.id);
                deselected_group_ids.extend(element.group_ids.iter().map(String::as_str));
            }
        }
        if !deselected_group_ids.is_empty() {
            for element in non_deleted() {
                if element
                    .group_ids
                    .iter()
                    .any(|g| deselected_group_ids.contains(g.as_str()))
                {
                    next_selected_element_ids.remove(&element.id);
                }
            }
        }
    }

    let next = select_groups_for_selected_elements(
        &ElementsState {
            selected_element_ids: next_selected_element_ids,
            selected_group_ids: Default::default(),
            editing_group_id: state.editing_group_id.clone(),
            selected_linear_element: None,
        },
        all_elements,
    );
    with_linear_element_editor(next, all_elements, state)
}

/// `getSelectionStateRemovingElements(targetElements, allElements,
/// appState)`: the selection with `target_elements` removed, along with
/// the group each is selected via (if any).
pub fn get_selection_state_removing_elements(
    target_elements: &[&Element],
    all_elements: &[Element],
    state: &ElementsState,
) -> ElementsState {
    let mut next_selected_element_ids = state.selected_element_ids.clone();
    let mut removed_group_ids: HashSet<&str> = HashSet::new();
    for element in target_elements {
        next_selected_element_ids.remove(&element.id);
        if let Some(group_id) = get_selected_group_for_element(state, element) {
            removed_group_ids.insert(group_id);
        }
    }
    if !removed_group_ids.is_empty() {
        for element in all_elements.iter().filter(|e| !e.is_deleted) {
            if element
                .group_ids
                .iter()
                .any(|g| removed_group_ids.contains(g.as_str()))
            {
                next_selected_element_ids.remove(&element.id);
            }
        }
    }

    let next = select_groups_for_selected_elements(
        &ElementsState {
            selected_element_ids: next_selected_element_ids,
            selected_group_ids: Default::default(),
            editing_group_id: state.editing_group_id.clone(),
            selected_linear_element: None,
        },
        all_elements,
    );
    with_linear_element_editor(next, all_elements, state)
}

/// `getLinearElementEditor(targetElements, allElements, appState)`: the
/// line editor of a lone selected line or arrow (with its labels): the
/// current one if it's already that element's.
pub fn get_linear_element_editor(
    target_elements: &[&Element],
    state: &ElementsState,
) -> Option<LinearElementEditor> {
    let mut linears = target_elements.iter().filter(|e| is_linear_element(e));
    let (Some(linear), None) = (linears.next(), linears.next()) else {
        return None;
    };
    let bound_elements: Vec<&str> = linear
        .bound_elements
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .map(|b| b.id.as_str())
        .collect();
    let only_single_linear_selected = target_elements
        .iter()
        .all(|e| e.id == linear.id || bound_elements.contains(&e.id.as_str()));
    if !only_single_linear_selected {
        return None;
    }
    // keep the current one, e.g. not to reset its `hoverPointIndex`
    match &state.selected_linear_element {
        Some(current) if current.element_id == linear.id => Some(current.clone()),
        _ => Some(LinearElementEditor::new(linear, false)),
    }
}

/// `withLinearElementEditor(selectionState, allElements, appState)`: the
/// selection state with the line editor of what it selects.
fn with_linear_element_editor(
    mut next: ElementsState,
    all_elements: &[Element],
    state: &ElementsState,
) -> ElementsState {
    let targets: Vec<&Element> = get_selected_elements(
        all_elements,
        &next.selected_element_ids,
        SelectedElementsOpts::default(),
    )
    .into_iter()
    .map(|i| &all_elements[i])
    .collect();
    next.selected_linear_element = get_linear_element_editor(&targets, state);
    next
}

/// Options of [`select`] (`SelectOptions`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SelectOptions {
    /// Select the elements themselves rather than their groups, editing
    /// their innermost group if they share it, as Ctrl/Cmd+click does.
    pub deep: bool,
    /// Select locked elements too.
    pub include_locked: bool,
}

/// `AppSelection.resolve(elementsOrIds, includeLocked)`: the scene's
/// non-deleted elements with the given ids, once each in first-given
/// order, skipping missing ones and (unless `include_locked`) locked ones.
pub fn resolve<I, S>(elements: &[Element], ids: I, include_locked: bool) -> Vec<&Element>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let elements_map = ElementsMap::non_deleted(elements);
    let mut seen: HashSet<String> = HashSet::new();
    let mut resolved = Vec::new();
    for id in ids {
        let id = id.as_ref();
        if let Some(element) = elements_map.get(id) {
            if (include_locked || !element.locked) && seen.insert(id.to_owned()) {
                resolved.push(element);
            }
        }
    }
    resolved
}

/// `AppSelection.select(elementsOrIds, opts)`: selects the elements alone,
/// with their groups unless `deep` (see
/// [`get_selection_state_for_elements`]).
///
/// The `captureUpdate` option is the caller's: commit history as asked.
///
/// DEVIATION: what upstream ends or updates along with the selection is
/// not modeled: text editing (`beforeChange` submits the edited text unless
/// it is selected), image cropping, the link popup and the active embed
/// (`withFollowingState`).
pub fn select<I, S>(elements: &[Element], state: &mut ElementsState, ids: I, opts: SelectOptions)
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let targets = resolve(elements, ids, opts.include_locked);
    *state = get_selection_state_for_elements(&targets, elements, state, opts.deep);
}

/// `AppSelection.add(elementsOrIds, opts)`: adds the elements, with their
/// groups, to the selection (see [`get_selection_state_adding_elements`]).
///
/// DEVIATION: as for [`select`], text editing, cropping, the link popup and
/// the active embed are not modeled.
pub fn add<I, S>(elements: &[Element], state: &mut ElementsState, ids: I, include_locked: bool)
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let targets = resolve(elements, ids, include_locked);
    *state = get_selection_state_adding_elements(&targets, elements, state);
}

/// `AppSelection.remove(elementsOrIds, opts)`: removes the elements (locked
/// ones too) from the selection, with the group they're selected via (see
/// [`get_selection_state_removing_elements`]).
///
/// DEVIATION: as for [`select`], cropping, the link popup and the active
/// embed are not modeled.
pub fn remove<I, S>(elements: &[Element], state: &mut ElementsState, ids: I)
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let targets = resolve(elements, ids, true);
    *state = get_selection_state_removing_elements(&targets, elements, state);
}

/// `AppSelection.clear(opts)`: clears the selection and leaves the edited
/// group. The line editor stays, as upstream's (the selection tool's
/// pointer down drops it).
///
/// DEVIATION: upstream also ends image cropping, deactivates the embed and
/// hides the link popup; none of them is modeled.
pub fn clear(state: &mut ElementsState) {
    *state = ElementsState {
        selected_linear_element: state.selected_linear_element.take(),
        ..ElementsState::default()
    };
}

/// The selection upkeep of `App.componentDidUpdate` (after the store
/// commit): the selection may only contain elements that are in the scene
/// and not deleted. Returns whether any were dropped.
pub fn drop_deleted(state: &mut ElementsState, elements: &[Element]) -> bool {
    let live: HashSet<&str> = elements
        .iter()
        .filter(|e| !e.is_deleted)
        .map(|e| e.id.as_str())
        .collect();
    let before = state.selected_element_ids.len();
    state
        .selected_element_ids
        .retain(|id| live.contains(id.as_str()));
    state.selected_element_ids.len() != before
}

/// `AppSelection.isASelectedElement(hitElement)`.
pub fn is_a_selected_element(state: &ElementsState, hit_element: Option<&Element>) -> bool {
    hit_element.is_some_and(|e| state.is_selected(&e.id))
}

/// `AppSelection.isHittingCommonBoundingBoxOfSelectedElements(point,
/// selectedElements)`: whether `point` is within the common bounding box
/// of two or more selected elements, grown by the handles' spacing and the
/// collision threshold (both in screen pixels, hence divided by `zoom`).
pub fn is_hitting_common_bounding_box_of_selected_elements(
    point: Point,
    selected_elements: &[&Element],
    zoom: f64,
) -> bool {
    if selected_elements.len() < 2 {
        return false;
    }

    // How many pixels off the shape boundary we still consider a hit
    let threshold = jsmath::max(DEFAULT_COLLISION_THRESHOLD / zoom, 1.0);
    let bounds_padding = (DEFAULT_TRANSFORM_HANDLE_SPACING * 2.0) / zoom;
    // `getCommonBounds(selectedElements)`: the map is the selection itself
    let selected: Vec<Element> = selected_elements.iter().map(|&e| e.clone()).collect();
    let [x1, y1, x2, y2] = get_common_bounds(&selected, None);
    let [x, y] = point;
    x > x1 - bounds_padding - threshold
        && x < x2 + bounds_padding + threshold
        && y > y1 - bounds_padding - threshold
        && y < y2 + bounds_padding + threshold
}
