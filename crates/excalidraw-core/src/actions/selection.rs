//! Selection lookups: `packages/element/src/selection.ts` (`getSelectedElements`,
//! `getElementsWithinSelection`, `isSomeElementSelected`,
//! `excludeElementsInFramesFromSelection`) and `selectGroupsForSelectedElements`
//! (`packages/excalidraw/components/App.selection.ts`).

use std::collections::{BTreeMap, BTreeSet, HashSet};

use super::frame::get_frame_children;
use super::ElementsState;
use crate::geometry::bounds::Bounds;
use crate::geometry::frame::{elements_overlapping_bbox, BBoxOverlap, OverlapOptions};
use crate::geometry::type_checks::{is_bound_to_container, is_frame_like_element, ElementsMap};
use crate::model::Element;
use crate::rough::jsmath;

/// `BoxSelectionMode` (`element/src/types.ts`, `appState.boxSelectionMode`):
/// `Contain` (the default) selects the elements inside the box, `Overlap`
/// also those it overlaps.
pub type BoxSelectionMode = BBoxOverlap;

/// `excludeElementsInFramesFromSelection(selectedElements)`: frames and
/// their children are not selected at the same time, so the children of
/// the frames among `selected_elements` are dropped.
pub fn exclude_elements_in_frames_from_selection<'a>(
    selected_elements: &[&'a Element],
) -> Vec<&'a Element> {
    let frames_in_selection: HashSet<&str> = selected_elements
        .iter()
        .filter(|e| is_frame_like_element(e))
        .map(|e| e.id.as_str())
        .collect();
    selected_elements
        .iter()
        .copied()
        .filter(|e| {
            !e.frame_id
                .as_deref()
                .is_some_and(|f| !f.is_empty() && frames_in_selection.contains(f))
        })
        .collect()
}

/// `getElementsWithinSelection(elements, selection, elementsMap,
/// excludeElementsInFrames, boxSelectionMode)`: positions in `elements` of
/// the elements a selection box selects (locked elements and bound texts
/// never are; groups count whole, see [`elements_overlapping_bbox`]).
///
/// Upstream takes the selection element and only reads its absolute coords
/// (`getElementAbsoluteCoords`, `[x, y, x + width, y + height]` for a
/// selection element), so `selection` is those coords: two opposite
/// corners, in any order.
pub fn get_elements_within_selection(
    elements: &[Element],
    selection: Bounds,
    elements_map: ElementsMap<'_>,
    exclude_elements_in_frames: bool,
    box_selection_mode: BoxSelectionMode,
) -> Vec<usize> {
    let [selection_start_x, selection_start_y, selection_end_x, selection_end_y] = selection;
    let selection_bounds = [
        jsmath::min(selection_start_x, selection_end_x),
        jsmath::min(selection_start_y, selection_end_y),
        jsmath::max(selection_start_x, selection_end_x),
        jsmath::max(selection_start_y, selection_end_y),
    ];
    elements_overlapping_bbox(
        elements,
        elements_map,
        selection_bounds,
        OverlapOptions {
            kind: box_selection_mode,
            exclude_elements_in_frames,
            ignore_unselectable: true,
            include_stroke: true,
        },
    )
}

/// `isSomeElementSelected(elements, appState)`: whether a non-deleted
/// element of `elements` is selected (upstream is passed the non-deleted
/// elements; the memoization is not needed here).
pub fn is_some_element_selected(elements: &[Element], state: &ElementsState) -> bool {
    elements
        .iter()
        .any(|e| !e.is_deleted && state.is_selected(&e.id))
}

/// Options of `getSelectedElements`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SelectedElementsOpts {
    /// Also return the (non-deleted) text bound to a selected container.
    pub include_bound_text_element: bool,
    /// Also return the children of selected frames (deleted ones included,
    /// as upstream), each frame after its children.
    pub include_elements_in_frames: bool,
}

/// `getSelectedElements(elements, appState, opts)`: positions in `elements`
/// of the selected non-deleted elements, in array order (see
/// [`SelectedElementsOpts`] for what else is included).
pub fn get_selected_elements(
    elements: &[Element],
    selected_element_ids: &BTreeSet<String>,
    opts: SelectedElementsOpts,
) -> Vec<usize> {
    let mut added_elements: HashSet<&str> = HashSet::new();
    // selection can only contain non-deleted elements
    let mut selected_elements: Vec<usize> = Vec::new();
    for (i, element) in elements.iter().enumerate() {
        if selected_element_ids.contains(&element.id) {
            if !element.is_deleted {
                selected_elements.push(i);
                added_elements.insert(&element.id);
            }
            continue;
        }
        if opts.include_bound_text_element && is_bound_to_container(element) && !element.is_deleted
        {
            let container_id = element
                .text()
                .and_then(|t| t.container_id.as_deref())
                .unwrap_or("");
            if selected_element_ids.contains(container_id) {
                selected_elements.push(i);
                added_elements.insert(&element.id);
                continue;
            }
        }
    }

    if opts.include_elements_in_frames {
        let mut elements_to_include = Vec::new();
        for &i in &selected_elements {
            let element = &elements[i];
            if is_frame_like_element(element) {
                for child in get_frame_children(elements, &element.id) {
                    if !added_elements.contains(elements[child].id.as_str()) {
                        elements_to_include.push(child);
                    }
                }
            }
            elements_to_include.push(i);
        }
        return elements_to_include;
    }

    selected_elements
}

/// [`get_selected_elements`] for a state.
pub fn get_selected_elements_for(
    elements: &[Element],
    state: &ElementsState,
    opts: SelectedElementsOpts,
) -> Vec<usize> {
    get_selected_elements(elements, &state.selected_element_ids, opts)
}

/// `selectGroupsForSelectedElements(appState, elements, prevAppState, null)`
/// (`App.selection.ts`): selecting an element selects its outermost group
/// below the edited one, and so every element of that group.
///
/// `elements` may include deleted elements; they are ignored (upstream is
/// passed `getNonDeletedElements(...)`). The memoization upstream does is
/// not needed here. The line editor is `state`'s: upstream's callers spread
/// the result over the previous state.
pub fn select_groups_for_selected_elements(
    state: &ElementsState,
    elements: &[Element],
) -> ElementsState {
    let non_deleted: Vec<Element> = elements.iter().filter(|e| !e.is_deleted).cloned().collect();
    let selected = get_selected_elements(
        &non_deleted,
        &state.selected_element_ids,
        SelectedElementsOpts::default(),
    );

    if selected.is_empty() {
        return ElementsState {
            selected_group_ids: BTreeMap::new(),
            editing_group_id: None,
            selected_element_ids: state.selected_element_ids.clone(),
            selected_linear_element: state.selected_linear_element.clone(),
        };
    }

    let editing = state.editing_group_id();
    let mut selected_group_ids: BTreeMap<String, bool> = BTreeMap::new();
    // Gather all the groups withing selected elements
    for &i in &selected {
        let mut group_ids: &[String] = &non_deleted[i].group_ids;
        if let Some(editing) = editing {
            // handle the case where a group is nested within a group
            if let Some(index) = group_ids.iter().position(|g| g == editing) {
                group_ids = &group_ids[..index];
            }
        }
        if let Some(last) = group_ids.last() {
            selected_group_ids.insert(last.clone(), true);
        }
    }

    // Gather all the elements within selected groups
    let mut group_elements_count: BTreeMap<String, usize> = BTreeMap::new();
    let mut selected_element_ids = state.selected_element_ids.clone();
    for element in &non_deleted {
        let group_id = element
            .group_ids
            .iter()
            .find(|g| selected_group_ids.get(g.as_str()) == Some(&true));
        if let Some(group_id) = group_id {
            selected_element_ids.insert(element.id.clone());
            *group_elements_count.entry(group_id.clone()).or_default() += 1;
        }
    }

    for (group_id, count) in group_elements_count {
        // If there is one element in the group, and the group is selected or
        // it's being edited, it's not a group
        if count < 2 && selected_group_ids.get(&group_id) == Some(&true) {
            selected_group_ids.insert(group_id, false);
        }
    }

    ElementsState {
        editing_group_id: state.editing_group_id.clone(),
        selected_group_ids,
        selected_element_ids,
        selected_linear_element: state.selected_linear_element.clone(),
    }
}
