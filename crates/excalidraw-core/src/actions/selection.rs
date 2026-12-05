//! Selection lookups: `getSelectedElements` (`packages/element/src/selection.ts`)
//! and `selectGroupsForSelectedElements`
//! (`packages/excalidraw/components/App.selection.ts`).

use std::collections::{BTreeMap, BTreeSet, HashSet};

use super::frame::get_frame_children;
use super::ElementsState;
use crate::geometry::type_checks::{is_bound_to_container, is_frame_like_element};
use crate::model::Element;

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
/// not needed here.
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
    }
}
