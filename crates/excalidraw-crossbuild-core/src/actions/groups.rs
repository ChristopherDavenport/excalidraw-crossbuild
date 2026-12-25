//! Port of `packages/element/src/groups.ts`.
//!
//! `groupIds` lists an element's groups innermost first, so the last entry
//! is the outermost group.

use std::collections::{BTreeMap, HashSet};

use super::ElementsState;
use crate::geometry::type_checks::{get_bound_text_element, is_bound_to_container, ElementsMap};
use crate::model::Element;

/// `selectGroup(groupId, appState, elements)`: selects every element of
/// `group_id` among the non-deleted `elements`. A group with fewer than two
/// members is no group: it is deselected (and stops being edited) if it was
/// selected or edited, otherwise the state is returned unchanged.
pub fn select_group(group_id: &str, state: &ElementsState, elements: &[Element]) -> ElementsState {
    let elements_in_group: Vec<&str> = elements
        .iter()
        .filter(|e| e.group_ids.iter().any(|g| g == group_id))
        .map(|e| e.id.as_str())
        .collect();
    // `Object.keys(elementsInGroup)`: unique ids
    let unique: HashSet<&str> = elements_in_group.iter().copied().collect();

    if unique.len() < 2 {
        if state.is_group_selected(group_id) || state.editing_group_id.as_deref() == Some(group_id)
        {
            let mut selected_group_ids = state.selected_group_ids.clone();
            selected_group_ids.insert(group_id.to_owned(), false);
            return ElementsState {
                selected_element_ids: state.selected_element_ids.clone(),
                selected_group_ids,
                editing_group_id: None,
                selected_linear_element: state.selected_linear_element.clone(),
            };
        }
        return state.clone();
    }

    let mut selected_group_ids = state.selected_group_ids.clone();
    selected_group_ids.insert(group_id.to_owned(), true);
    let mut selected_element_ids = state.selected_element_ids.clone();
    selected_element_ids.extend(elements_in_group.into_iter().map(str::to_owned));
    ElementsState {
        editing_group_id: state.editing_group_id.clone(),
        selected_group_ids,
        selected_element_ids,
        selected_linear_element: state.selected_linear_element.clone(),
    }
}

/// `isSelectedViaGroup(appState, element)`.
pub fn is_selected_via_group(state: &ElementsState, element: &Element) -> bool {
    get_selected_group_for_element(state, element).is_some()
}

/// `getSelectedGroupForElement(appState, element)`: the first of the
/// element's groups (innermost first) that is selected, skipping the one
/// being edited.
pub fn get_selected_group_for_element<'a>(
    state: &ElementsState,
    element: &'a Element,
) -> Option<&'a str> {
    element
        .group_ids
        .iter()
        .filter(|g| state.editing_group_id.as_deref() != Some(g.as_str()))
        .find(|g| state.is_group_selected(g))
        .map(String::as_str)
}

/// `getSelectedGroupIds(appState)`: the groups marked selected.
pub fn get_selected_group_ids(state: &ElementsState) -> Vec<String> {
    state
        .selected_group_ids
        .iter()
        .filter(|(_, selected)| **selected)
        .map(|(g, _)| g.clone())
        .collect()
}

/// `selectGroupsFromGivenElements(elements, appState)`: the groups to
/// select for the given (non-deleted) elements: for each element its
/// outermost group below the edited one, if that group has two or more
/// members.
pub fn select_groups_from_given_elements(
    elements: &[Element],
    state: &ElementsState,
) -> BTreeMap<String, bool> {
    let mut next = ElementsState {
        selected_group_ids: BTreeMap::new(),
        ..state.clone()
    };

    for element in elements {
        let mut group_ids: &[String] = &element.group_ids;
        if let Some(editing) = state.editing_group_id() {
            if let Some(i) = group_ids.iter().position(|g| g == editing) {
                group_ids = &group_ids[..i];
            }
        }
        if let Some(group_id) = group_ids.last() {
            if next.selected_group_ids.get(group_id) == Some(&true) {
                continue;
            }
            next = select_group(group_id, &next, elements);
        }
    }

    next.selected_group_ids
}

/// `editGroupForSelectedElement(appState, element)`: enters the element's
/// innermost group and selects only the element.
pub fn edit_group_for_selected_element(element: &Element) -> ElementsState {
    ElementsState {
        editing_group_id: element.group_ids.first().cloned(),
        selected_group_ids: BTreeMap::new(),
        selected_element_ids: [element.id.clone()].into_iter().collect(),
        selected_linear_element: None,
    }
}

/// `isElementInGroup(element, groupId)`.
pub fn is_element_in_group(element: &Element, group_id: &str) -> bool {
    element.group_ids.iter().any(|g| g == group_id)
}

/// `getElementsInGroup(elements, groupId)`: the members of `group_id`, in
/// array order.
pub fn get_elements_in_group<'a>(elements: &'a [Element], group_id: &str) -> Vec<&'a Element> {
    elements
        .iter()
        .filter(|e| is_element_in_group(e, group_id))
        .collect()
}

/// [`get_elements_in_group`] as positions in `elements`.
pub fn get_element_indices_in_group(elements: &[Element], group_id: &str) -> Vec<usize> {
    elements
        .iter()
        .enumerate()
        .filter(|(_, e)| is_element_in_group(e, group_id))
        .map(|(i, _)| i)
        .collect()
}

/// `getSelectedGroupIdForElement(element, selectedGroupIds)`.
pub fn get_selected_group_id_for_element<'a>(
    element: &'a Element,
    selected_group_ids: &BTreeMap<String, bool>,
) -> Option<&'a str> {
    element
        .group_ids
        .iter()
        .find(|g| selected_group_ids.get(g.as_str()) == Some(&true))
        .map(String::as_str)
}

/// `addToGroup(prevGroupIds, newGroupId, editingGroupId)`: inserts the new
/// group just below the edited group (it becomes a subgroup of it), or as
/// the outermost group.
pub fn add_to_group(
    prev_group_ids: &[String],
    new_group_id: &str,
    editing_group_id: Option<&str>,
) -> Vec<String> {
    let mut group_ids = prev_group_ids.to_vec();
    let position_of_editing_group_id = editing_group_id
        .filter(|g| !g.is_empty())
        .and_then(|e| group_ids.iter().position(|g| g == e));
    let position_to_insert = position_of_editing_group_id.unwrap_or(group_ids.len());
    group_ids.insert(position_to_insert, new_group_id.to_owned());
    group_ids
}

/// `removeFromSelectedGroups(groupIds, selectedGroupIds)`.
pub fn remove_from_selected_groups(
    group_ids: &[String],
    selected_group_ids: &BTreeMap<String, bool>,
) -> Vec<String> {
    group_ids
        .iter()
        .filter(|g| selected_group_ids.get(g.as_str()) != Some(&true))
        .cloned()
        .collect()
}

/// `getMaximumGroups(elements, elementsMap)`: the elements bucketed by their
/// outermost group (an ungrouped element is its own bucket), each element
/// preceded by its bound text, buckets in first-seen order.
pub fn get_maximum_groups<'a>(
    elements: &[&'a Element],
    elements_map: ElementsMap<'a>,
) -> Vec<Vec<&'a Element>> {
    let mut groups: Vec<(String, Vec<&'a Element>)> = Vec::new();
    for &element in elements {
        let group_id = element.group_ids.last().unwrap_or(&element.id).clone();
        let slot = match groups.iter().position(|(g, _)| *g == group_id) {
            Some(i) => i,
            None => {
                groups.push((group_id, Vec::new()));
                groups.len() - 1
            }
        };
        // Include bound text if present when grouping
        if let Some(bound_text) = get_bound_text_element(element, elements_map) {
            groups[slot].1.push(bound_text);
        }
        groups[slot].1.push(element);
    }
    groups.into_iter().map(|(_, members)| members).collect()
}

/// `getNonDeletedGroupIds(elementsMap)`.
pub fn get_non_deleted_group_ids(elements: &[Element]) -> HashSet<String> {
    elements
        .iter()
        .filter(|e| !e.is_deleted)
        .flat_map(|e| e.group_ids.iter().cloned())
        .collect()
}

/// `elementsAreInSameGroup(elements)`: some group contains all of them.
pub fn elements_are_in_same_group(elements: &[&Element]) -> bool {
    let mut group_count: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
    let mut max_group = 0;
    for group in elements.iter().flat_map(|e| e.group_ids.iter()) {
        let count = group_count.entry(group.as_str()).or_default();
        *count += 1;
        max_group = max_group.max(*count);
    }
    max_group == elements.len()
}

/// `isInGroup(element)`.
pub fn is_in_group(element: &Element) -> bool {
    !element.group_ids.is_empty()
}

/// `getNewGroupIdsForDuplication(groupIds, editingGroupId, mapper)`: maps
/// the groups below the edited one (all of them when none is edited); the
/// edited group and its parents are kept, so a duplicate stays in them.
pub fn get_new_group_ids_for_duplication(
    group_ids: &[String],
    editing_group_id: Option<&str>,
    mut mapper: impl FnMut(&str) -> String,
) -> Vec<String> {
    let mut copy = group_ids.to_vec();
    let position_of_editing_group_id = editing_group_id
        .filter(|g| !g.is_empty())
        .and_then(|e| group_ids.iter().position(|g| g == e));
    let end_index = position_of_editing_group_id.unwrap_or(group_ids.len());
    for g in copy.iter_mut().take(end_index) {
        *g = mapper(g);
    }
    copy
}

/// `getSelectedElementsByGroup(selectedElements, elementsMap, appState)`:
/// the selected elements bucketed by their selected group (by its inner
/// groups when a single group is selected), each container followed by its
/// bound text.
pub fn get_selected_elements_by_group<'a>(
    selected_elements: &[&'a Element],
    elements_map: ElementsMap<'a>,
    state: &ElementsState,
) -> Vec<Vec<&'a Element>> {
    let mut buckets: Vec<(String, Vec<&'a Element>)> = Vec::new();
    let selected_group_ids = get_selected_group_ids(state);
    let is_single_selected_group_case = selected_group_ids.len() == 1
        && selected_elements
            .iter()
            .all(|e| is_selected_via_group(state, e));

    for &element in selected_elements {
        // skip dependent boundTextElements, they are appended after their container
        if is_bound_to_container(element) {
            continue;
        }

        let bucket_key = match get_selected_group_id_for_element(element, &state.selected_group_ids)
        {
            None => format!("{}_element", element.id),
            Some(selected_group_id) => {
                let index = element
                    .group_ids
                    .iter()
                    .position(|g| g == selected_group_id)
                    .map_or(-1, |i| i as isize);
                // if only one group is selected, grouping is based on inner hierarchy
                let key_index = if is_single_selected_group_case {
                    index - 1
                } else {
                    index
                };
                // edge case: single selected group where element is non member of inner group
                if key_index < 0 {
                    format!("{}_element", element.id)
                } else {
                    format!("{}_group", element.group_ids[key_index as usize])
                }
            }
        };

        let slot = match buckets.iter().position(|(k, _)| *k == bucket_key) {
            Some(i) => i,
            None => {
                buckets.push((bucket_key, Vec::new()));
                buckets.len() - 1
            }
        };
        // preserve boundtext after container ordering
        buckets[slot].1.push(element);
        if let Some(bound_text) = get_bound_text_element(element, elements_map) {
            buckets[slot].1.push(bound_text);
        }
    }
    buckets.into_iter().map(|(_, members)| members).collect()
}
