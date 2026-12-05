//! Grouping: the element logic of `actionGroup` and `actionUngroup`
//! (`packages/excalidraw/actions/actionGroup.tsx`).

use std::collections::{BTreeMap, HashSet};

use super::frame::{
    frame_and_children_selected_together, get_elements_in_resizing_frame, get_frame_like_elements,
    get_root_elements, group_by_frame_likes, remove_elements_from_frame,
    replace_all_elements_in_frame,
};
use super::groups::{
    add_to_group, get_selected_group_ids, is_element_in_group, remove_from_selected_groups,
    select_group,
};
use super::insert::replace_all_elements;
use super::selection::{
    get_selected_elements, select_groups_for_selected_elements, SelectedElementsOpts,
};
use super::{mutate_with_object, ElementsState};
use crate::env::Env;
use crate::fractional_index::{sync_moved_indices, OrderKeyError};
use crate::geometry::type_checks::is_bound_to_container;
use crate::model::Element;

/// Result of [`action_group`] / [`action_ungroup`].
#[derive(Clone, Debug, PartialEq)]
pub struct GroupResult {
    /// The group created by [`action_group`].
    pub new_group_id: Option<String>,
    /// Ids of the elements whose version changed.
    pub changed_ids: Vec<String>,
    /// The selection afterwards.
    pub state: ElementsState,
}

/// `allElementsInSameGroup(elements, editingGroupId)`: some group below the
/// edited one already contains them all.
fn all_elements_in_same_group(elements: &[&Element], editing_group_id: Option<&str>) -> bool {
    if elements.len() < 2 {
        return false;
    }
    let first = &elements[0].group_ids;
    let editing_group_index = editing_group_id.and_then(|e| first.iter().position(|g| g == e));
    let group_ids = match editing_group_index {
        Some(i) => &first[..i],
        None => &first[..],
    };
    group_ids
        .iter()
        .any(|group_id| elements.iter().all(|e| is_element_in_group(e, group_id)))
}

/// `enableActionGroup(appState, app)`: at least two elements selected that
/// are not already one group, and not a frame together with its children.
pub fn can_group(elements: &[Element], state: &ElementsState) -> bool {
    let selected: Vec<&Element> = get_selected_elements(
        elements,
        &state.selected_element_ids,
        SelectedElementsOpts::default(),
    )
    .into_iter()
    .map(|i| &elements[i])
    .collect();
    selected.len() >= 2
        && !all_elements_in_same_group(&selected, state.editing_group_id())
        && !frame_and_children_selected_together(&selected)
}

/// `actionGroup.perform` (Ctrl/Cmd+G), then the app's commit: puts the
/// selected elements (with their bound texts) into a new group, inserted
/// below the edited group if any, and moves them together to the z-position
/// of the topmost one (fresh indices for the moved ones). Elements grouped
/// across frames leave their frames first.
///
/// Returns `None` when the action is disabled (fewer than two elements,
/// already one group, or a frame with its children); the elements are then
/// unchanged. Returns the unchanged state with no new group when the
/// selection is exactly an already selected group.
pub fn action_group(
    elements: &mut Vec<Element>,
    state: &ElementsState,
    env: &mut dyn Env,
) -> Result<Option<GroupResult>, OrderKeyError> {
    if !can_group(elements, state) {
        return Ok(None);
    }
    let before = elements.clone();
    let unchanged = || GroupResult {
        new_group_id: None,
        changed_ids: Vec::new(),
        state: state.clone(),
    };

    let selected_with_text = get_selected_elements(
        elements,
        &state.selected_element_ids,
        SelectedElementsOpts {
            include_bound_text_element: true,
            include_elements_in_frames: false,
        },
    );
    let selected_elements = get_root_elements(elements, &selected_with_text);
    if selected_elements.len() < 2 {
        // nothing to group
        return Ok(Some(unchanged()));
    }

    // if everything is already grouped into 1 group, there is nothing to do
    let selected_group_ids = get_selected_group_ids(state);
    if selected_group_ids.len() == 1 {
        let selected_group_id = &selected_group_ids[0];
        let element_ids_in_group: HashSet<&str> = elements
            .iter()
            .filter(|e| is_element_in_group(e, selected_group_id))
            .map(|e| e.id.as_str())
            .collect();
        let mut combined = element_ids_in_group.clone();
        combined.extend(selected_elements.iter().map(|&i| elements[i].id.as_str()));
        if combined.len() == element_ids_in_group.len() {
            // no incremental ids in the selected ids
            return Ok(Some(unchanged()));
        }
    }

    // this includes the case where we are grouping elements inside a frame
    // and elements outside that frame
    let frame_ids: HashSet<Option<&str>> = selected_elements
        .iter()
        .map(|&i| elements[i].frame_id.as_deref())
        .collect();
    if frame_ids.len() > 1 {
        // when it happens, we want to remove elements that are in the frame
        // and are going to be grouped from the frame (mouthful, I know)
        for (_, elements_in_frame) in group_by_frame_likes(elements, &selected_elements) {
            remove_elements_from_frame(elements, &elements_in_frame, true, env);
        }
    }

    let new_group_id = env.random_id();
    let select_element_ids: HashSet<String> = selected_elements
        .iter()
        .map(|&i| elements[i].id.clone())
        .collect();

    let editing = state.editing_group_id().map(str::to_owned);
    for element in elements.iter_mut() {
        if !select_element_ids.contains(&element.id) {
            continue;
        }
        let group_ids = add_to_group(&element.group_ids, &new_group_id, editing.as_deref());
        // newElementWith({groupIds}): an array, always a change
        mutate_with_object(element, env, |e| e.group_ids = group_ids);
    }

    // keep the z order within the group the same, but move them
    // to the z order of the highest element in the layer stack
    let in_group: Vec<usize> = (0..elements.len())
        .filter(|&i| is_element_in_group(&elements[i], &new_group_id))
        .collect();
    let last_group_element_index = *in_group.last().expect("at least two grouped");
    let order: Vec<usize> = (0..last_group_element_index)
        .filter(|&i| !is_element_in_group(&elements[i], &new_group_id))
        .chain(in_group.iter().copied())
        .chain(last_group_element_index + 1..elements.len())
        .collect();
    let mut reordered: Vec<Element> = order.into_iter().map(|i| elements[i].clone()).collect();
    let moved: HashSet<String> = in_group.iter().map(|&i| elements[i].id.clone()).collect();
    sync_moved_indices(&mut reordered, &moved, env)?;

    let next_state = select_group(
        &new_group_id,
        &ElementsState {
            selected_group_ids: BTreeMap::new(),
            ..state.clone()
        },
        &elements
            .iter()
            .filter(|e| !e.is_deleted)
            .cloned()
            .collect::<Vec<_>>(),
    );

    *elements = reordered;
    replace_all_elements(elements, env)?;

    Ok(Some(GroupResult {
        new_group_id: Some(new_group_id),
        changed_ids: super::changed_element_ids(&before, elements),
        state: next_state,
    }))
}

/// `actionUngroup.perform` (Ctrl/Cmd+Shift+G), then the app's commit:
/// removes the selected groups from their members; frames that held
/// selected elements have their membership re-evaluated
/// (`replaceAllElementsInFrame`, which takes the children out of the frame
/// and puts them back, reordering them below the frame).
///
/// DEVIATION: the re-evaluation keeps the current children instead of
/// testing geometry, see [`get_elements_in_resizing_frame`].
pub fn action_ungroup(
    elements: &mut Vec<Element>,
    state: &ElementsState,
    env: &mut dyn Env,
) -> Result<GroupResult, OrderKeyError> {
    let group_ids = get_selected_group_ids(state);
    if group_ids.is_empty() {
        return Ok(GroupResult {
            new_group_id: None,
            changed_ids: Vec::new(),
            state: state.clone(),
        });
    }
    let before = elements.clone();

    let mut bound_text_element_ids: HashSet<String> = HashSet::new();
    for element in elements.iter_mut() {
        if is_bound_to_container(element) {
            bound_text_element_ids.insert(element.id.clone());
        }
        let next_group_ids =
            remove_from_selected_groups(&element.group_ids, &state.selected_group_ids);
        if next_group_ids.len() == element.group_ids.len() {
            continue;
        }
        mutate_with_object(element, env, |e| e.group_ids = next_group_ids);
    }

    let mut update_state = select_groups_for_selected_elements(state, elements);

    // `app.scene.getSelectedElements(appState)`: the scene before the action
    let selected_element_frame_ids: HashSet<String> = get_selected_elements(
        &before,
        &state.selected_element_ids,
        SelectedElementsOpts::default(),
    )
    .into_iter()
    .filter_map(|i| before[i].frame_id.clone().filter(|f| !f.is_empty()))
    .collect();

    let target_frames: Vec<String> = get_frame_like_elements(&before)
        .into_iter()
        .map(|i| before[i].id.clone())
        .filter(|id| selected_element_frame_ids.contains(id))
        .collect();

    for frame_id in target_frames {
        let next_in_frame = get_elements_in_resizing_frame(elements, &frame_id, state);
        replace_all_elements_in_frame(elements, &next_in_frame, &frame_id, env);
    }

    // remove binded text elements from selection
    update_state
        .selected_element_ids
        .retain(|id| !bound_text_element_ids.contains(id));

    replace_all_elements(elements, env)?;

    Ok(GroupResult {
        new_group_id: None,
        changed_ids: super::changed_element_ids(&before, elements),
        state: update_state,
    })
}
