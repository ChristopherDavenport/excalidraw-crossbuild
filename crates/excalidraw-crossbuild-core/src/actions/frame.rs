//! Frame membership of `packages/element/src/frame.ts` and
//! `frameChildren.ts`: adding and removing children, re-deriving membership
//! from geometry (with [`crate::geometry::frame`]), and the editor's updates
//! after a paste, drag, resize or new frame (`App.tsx`,
//! `App.selectionTool.ts`).
//!
//! Element sets are passed as positions in the scene's element array (as
//! upstream passes element objects); functions that reorder the array take
//! ids instead, since positions move.

use std::collections::{HashMap, HashSet};

use super::groups::{
    get_element_indices_in_group, get_elements_in_group, select_groups_from_given_elements,
};
use super::insert::replace_all_elements;
use super::selection::{get_selected_elements, get_selected_elements_for, SelectedElementsOpts};
use super::{index_map, mutate_with_object, ElementsState};
use crate::env::Env;
use crate::fractional_index::{sync_moved_indices, OrderKeyError};
use crate::geometry::bounds::get_element_absolute_coords;
use crate::geometry::frame::{
    elements_are_in_frame_bounds, get_elements_completely_in_frame, get_elements_in_new_frame,
    get_top_layer_frame_at_scene_coords, is_element_containing_frame, is_element_in_frame,
    is_element_intersecting_frame, FrameMembershipState, HitTestContext, TopLayerFrameOptions,
};
use crate::geometry::linear_element_editor::get_point_at_index_global_coordinates;
use crate::geometry::math::point::is_point_within_bounds;
use crate::geometry::math::Point;
use crate::geometry::type_checks::{
    get_bound_text_element_id, is_arrow_element, is_frame_like_element, ElementsMap,
};
use crate::model::{BoundElementType, Element};
use crate::mutate::mutate_element;

/// `getFrameChildren(allElements, frameId)` (`frameChildren.ts`): positions
/// of the elements whose `frameId` is `frame_id` (deleted ones included).
pub fn get_frame_children(elements: &[Element], frame_id: &str) -> Vec<usize> {
    elements
        .iter()
        .enumerate()
        .filter(|(_, e)| e.frame_id.as_deref() == Some(frame_id))
        .map(|(i, _)| i)
        .collect()
}

/// `getFrameLikeElements(allElements)`: positions of the frames and magic frames.
pub fn get_frame_like_elements(elements: &[Element]) -> Vec<usize> {
    elements
        .iter()
        .enumerate()
        .filter(|(_, e)| is_frame_like_element(e))
        .map(|(i, _)| i)
        .collect()
}

/// `getRootElements(elements)` over the elements at `subset`: the frames
/// and the elements whose frame is not among them.
pub fn get_root_elements(elements: &[Element], subset: &[usize]) -> Vec<usize> {
    let frame_ids: HashSet<&str> = subset
        .iter()
        .map(|&i| &elements[i])
        .filter(|e| is_frame_like_element(e))
        .map(|e| e.id.as_str())
        .collect();
    subset
        .iter()
        .copied()
        .filter(|&i| {
            let e = &elements[i];
            frame_ids.contains(e.id.as_str())
                || e.frame_id.as_deref().map_or(true, str::is_empty)
                || !frame_ids.contains(e.frame_id.as_deref().unwrap_or(""))
        })
        .collect()
}

/// `groupByFrameLikes(elements)` over the elements at `subset`: frame id ->
/// the elements of `subset` in that frame, in first-seen order. Includes
/// frames of `subset` that have no children in it.
pub fn group_by_frame_likes(elements: &[Element], subset: &[usize]) -> Vec<(String, Vec<usize>)> {
    let mut frame_elements: Vec<(String, Vec<usize>)> = Vec::new();
    for &i in subset {
        let element = &elements[i];
        let frame_id = if is_frame_like_element(element) {
            Some(element.id.as_str())
        } else {
            element.frame_id.as_deref().filter(|f| !f.is_empty())
        };
        if let Some(frame_id) = frame_id {
            if !frame_elements.iter().any(|(f, _)| f == frame_id) {
                let children = subset
                    .iter()
                    .copied()
                    .filter(|&j| elements[j].frame_id.as_deref() == Some(frame_id))
                    .collect();
                frame_elements.push((frame_id.to_owned(), children));
            }
        }
    }
    frame_elements
}

/// `getCommonFrameId(elements)`: the frame all elements are children of,
/// if any (a frame among them means none).
pub fn get_common_frame_id(elements: &[&Element]) -> Option<String> {
    let mut common_frame_id: Option<&str> = None;
    for element in elements {
        let frame_id = element.frame_id.as_deref().filter(|f| !f.is_empty());
        let frame_id = frame_id.filter(|_| !is_frame_like_element(element))?;
        match common_frame_id {
            None => common_frame_id = Some(frame_id),
            Some(c) if c != frame_id => return None,
            _ => {}
        }
    }
    common_frame_id.map(str::to_owned)
}

/// `getFrameChildrenInsertionIndex(elements, frameId)`: where elements
/// joining the frame go: just above its highest non-deleted child, or just
/// below the frame (`None` if neither exists).
pub fn get_frame_children_insertion_index(elements: &[Element], frame_id: &str) -> Option<usize> {
    let refs: Vec<&Element> = elements.iter().collect();
    insertion_index_of(&refs, frame_id)
}

fn insertion_index_of(elements: &[&Element], frame_id: &str) -> Option<usize> {
    for (index, element) in elements.iter().enumerate().rev() {
        if element.id == frame_id {
            return Some(index);
        } else if element.frame_id.as_deref() == Some(frame_id) && !element.is_deleted {
            // deleted children keep their frameId (and index), but don't count:
            // they'd place the new ones as high as they were
            return Some(index + 1);
        }
    }
    None
}

/// `omitGroupsContainingFrameLikes(allElements, selectedElements)`: the
/// elements of `subset` (all of `elements` if `None`) whose outermost group
/// contains no frame.
pub fn omit_groups_containing_frame_likes(
    elements: &[Element],
    subset: Option<&[usize]>,
) -> Vec<usize> {
    let all: Vec<usize> = (0..elements.len()).collect();
    let subset = subset.unwrap_or(&all);

    let mut unique_group_ids: Vec<&str> = Vec::new();
    for &i in subset {
        if let Some(top) = elements[i].group_ids.last() {
            if !unique_group_ids.contains(&top.as_str()) {
                unique_group_ids.push(top);
            }
        }
    }

    let rejected_group_ids: HashSet<&str> = unique_group_ids
        .into_iter()
        .filter(|g| {
            get_elements_in_group(elements, g)
                .iter()
                .any(|e| is_frame_like_element(e))
        })
        .collect();

    subset
        .iter()
        .copied()
        .filter(|&i| match elements[i].group_ids.last() {
            Some(top) => !rejected_group_ids.contains(top.as_str()),
            None => true,
        })
        .collect()
}

/// `frameAndChildrenSelectedTogether(selectedElements)`.
pub fn frame_and_children_selected_together(selected_elements: &[&Element]) -> bool {
    let ids: HashSet<&str> = selected_elements.iter().map(|e| e.id.as_str()).collect();
    selected_elements.len() > 1
        && selected_elements.iter().any(|e| {
            e.frame_id
                .as_deref()
                .is_some_and(|f| !f.is_empty() && ids.contains(f))
        })
}

/// `removeElementsFromFrame(elementsToRemove, elementsMap)`: clears the
/// `frameId` of the elements at `to_remove` that have one, and of their
/// bound texts (looked up among the non-deleted elements if
/// `non_deleted_map`, as `scene.getNonDeletedElementsMap()`, otherwise
/// among all).
pub fn remove_elements_from_frame(
    elements: &mut [Element],
    to_remove: &[usize],
    non_deleted_map: bool,
    env: &mut dyn Env,
) {
    // id -> position, in insertion order (a JS Map keyed by id)
    let mut elements_to_remove: Vec<(String, usize)> = Vec::new();
    let set = |id: &str, i: usize, list: &mut Vec<(String, usize)>| match list
        .iter_mut()
        .find(|(k, _)| k == id)
    {
        Some(entry) => entry.1 = i,
        None => list.push((id.to_owned(), i)),
    };
    {
        let map = if non_deleted_map {
            ElementsMap::non_deleted(elements)
        } else {
            ElementsMap::new(elements)
        };
        for &i in to_remove {
            let element = &elements[i];
            if element.frame_id.as_deref().is_some_and(|f| !f.is_empty()) {
                set(&element.id, i, &mut elements_to_remove);
                if let Some(text_index) =
                    get_bound_text_element_id(element).and_then(|id| map.index_of(id))
                {
                    let text_id = elements[text_index].id.clone();
                    set(&text_id, text_index, &mut elements_to_remove);
                }
            }
        }
    }

    for (_, i) in elements_to_remove {
        mutate_element(&mut elements[i], env, |e| e.frame_id = None);
    }
}

/// `removeAllElementsFromFrame(allElements, frame)`.
pub fn remove_all_elements_from_frame(elements: &mut [Element], frame_id: &str, env: &mut dyn Env) {
    let children = get_frame_children(elements, frame_id);
    remove_elements_from_frame(elements, &children, false, env);
}

/// `addElementsToFrame(allElements, elementsToAdd, frame)`: puts the
/// elements with `ids_to_add` (and their bound texts) into the frame, then
/// moves them just below the frame or just above its highest child,
/// whichever is higher, and syncs their indices. Frames, children of other
/// added frames and groups containing frames are left out. If all of them
/// already were in the frame, nothing is reordered.
pub fn add_elements_to_frame(
    elements: &mut Vec<Element>,
    ids_to_add: &[String],
    frame_id: &str,
    env: &mut dyn Env,
) {
    let positions: HashMap<String, usize> = index_map(elements)
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v))
        .collect();
    let to_add: Vec<usize> = ids_to_add
        .iter()
        .filter_map(|id| positions.get(id).copied())
        .collect();
    let refs: Vec<&Element> = to_add.iter().map(|&i| &elements[i]).collect();
    let common_frame_id = get_common_frame_id(&refs);

    let other_frames: HashSet<&str> = refs
        .iter()
        .filter(|e| is_frame_like_element(e) && e.id != frame_id)
        .map(|e| e.id.as_str())
        .collect();

    // - add bound text elements if not already in the array
    // - keep elements already in the frame so mixed selections can be reordered together
    let mut final_elements_to_add: Vec<usize> = Vec::new();
    let mut in_final: HashSet<usize> = HashSet::new();
    for i in omit_groups_containing_frame_likes(elements, Some(&to_add)) {
        let element = &elements[i];
        // don't add frames or their children
        if is_frame_like_element(element)
            || element
                .frame_id
                .as_deref()
                .is_some_and(|f| !f.is_empty() && other_frames.contains(f))
        {
            continue;
        }
        if in_final.insert(i) {
            final_elements_to_add.push(i);
        }
        let bound_text =
            get_bound_text_element_id(element).and_then(|id| positions.get(id).copied());
        if let Some(t) = bound_text {
            if in_final.insert(t) {
                final_elements_to_add.push(t);
            }
        }
    }

    for &i in &final_elements_to_add {
        // we don't always need to update the element if it's already in the frame,
        // but we still need to accumulate in finalElementsToAdd so we potentially
        // reorder them if added together
        if elements[i].frame_id.as_deref() != Some(frame_id) {
            mutate_element(&mut elements[i], env, |e| {
                e.frame_id = Some(frame_id.to_owned())
            });
        }
    }

    if final_elements_to_add.is_empty() || common_frame_id.as_deref() == Some(frame_id) {
        return;
    }

    let other_positions: Vec<usize> = (0..elements.len())
        .filter(|i| !in_final.contains(i))
        .collect();
    let insertion_index = {
        let others: Vec<&Element> = other_positions.iter().map(|&i| &elements[i]).collect();
        insertion_index_of(&others, frame_id)
    };
    let Some(insertion_index) = insertion_index else {
        return;
    };

    let moved_ids: HashSet<String> = final_elements_to_add
        .iter()
        .map(|&i| elements[i].id.clone())
        .collect();
    let order: Vec<usize> = other_positions[..insertion_index]
        .iter()
        .chain(&final_elements_to_add)
        .chain(&other_positions[insertion_index..])
        .copied()
        .collect();
    let mut slots: Vec<Option<Element>> = std::mem::take(elements).into_iter().map(Some).collect();
    let mut reordered: Vec<Element> = order
        .into_iter()
        .map(|i| slots[i].take().expect("each position once"))
        .collect();
    let _ = sync_moved_indices(&mut reordered, &moved_ids, env);
    *elements = reordered;
}

/// `isArrowEndInFrame(arrow, frame, elementsMap)`: one of the arrow's ends
/// is bound to an element in the frame or, unbound, lies inside it.
pub fn is_arrow_end_in_frame(
    arrow: &Element,
    frame: &Element,
    elements_map: ElementsMap<'_>,
) -> bool {
    let [x1, y1, x2, y2, _, _] = get_element_absolute_coords(frame, elements_map, false);
    let Some(linear) = arrow.linear() else {
        return false;
    };
    [&linear.start_binding, &linear.end_binding]
        .iter()
        .enumerate()
        .any(|(index, binding)| match binding {
            Some(b) => elements_map
                .get(&b.element_id)
                .is_some_and(|e| e.frame_id.as_deref() == Some(frame.id.as_str())),
            None => is_point_within_bounds(
                [x1, y1],
                get_point_at_index_global_coordinates(
                    arrow,
                    if index == 1 { -1 } else { 0 },
                    elements_map,
                ),
                [x2, y2],
            ),
        })
}

/// `removeArrowsWithoutEndInFrame(elements, elementsMap)`: takes the arrows
/// among the elements with `ids` (and the arrows bound to them) that have no
/// end in their frame out of it. Arrows in groups are left to their group.
pub fn remove_arrows_without_end_in_frame(
    elements: &mut [Element],
    ids: &[String],
    env: &mut dyn Env,
) {
    let arrows_to_remove: Vec<usize> = {
        let map = ElementsMap::new(elements);
        let mut arrows: Vec<usize> = Vec::new();
        let push = |i: usize, arrows: &mut Vec<usize>| {
            if !arrows.contains(&i) {
                arrows.push(i);
            }
        };
        for id in ids {
            let Some(i) = map.index_of(id) else { continue };
            let element = &elements[i];
            if is_arrow_element(element) {
                push(i, &mut arrows);
            }
            for b in element.bound_elements.iter().flatten() {
                if b.kind == BoundElementType::Arrow {
                    if let Some(a) = map
                        .index_of(&b.id)
                        .filter(|&a| is_arrow_element(&elements[a]))
                    {
                        push(a, &mut arrows);
                    }
                }
            }
        }

        arrows
            .into_iter()
            .filter(|&a| {
                let arrow = &elements[a];
                let frame = arrow
                    .frame_id
                    .as_deref()
                    .filter(|f| !f.is_empty())
                    .and_then(|f| map.get(f));
                !arrow.is_deleted
                    && arrow.group_ids.is_empty()
                    && frame.is_some_and(|frame| {
                        is_frame_like_element(frame) && !is_arrow_end_in_frame(arrow, frame, map)
                    })
            })
            .collect()
    };
    remove_elements_from_frame(elements, &arrows_to_remove, false, env);
}

/// `replaceAllElementsInFrame(allElements, nextElementsInFrame, frame)`:
/// takes every child out of the frame, puts the elements with
/// `next_ids_in_frame` into it ([`add_elements_to_frame`]), then takes out
/// the arrows that ended up without an end in it.
pub fn replace_all_elements_in_frame(
    elements: &mut Vec<Element>,
    next_ids_in_frame: &[String],
    frame_id: &str,
    env: &mut dyn Env,
) {
    remove_all_elements_from_frame(elements, frame_id, env);
    add_elements_to_frame(elements, next_ids_in_frame, frame_id, env);
    remove_arrows_without_end_in_frame(elements, next_ids_in_frame, env);
}

/// An insertion-ordered set of positions (a JS `Set` of elements).
#[derive(Default)]
struct OrderedSet {
    items: Vec<usize>,
}

impl OrderedSet {
    fn add(&mut self, i: usize) {
        if !self.items.contains(&i) {
            self.items.push(i);
        }
    }
    fn delete(&mut self, i: usize) {
        self.items.retain(|&j| j != i);
    }
    fn has(&self, i: usize) -> bool {
        self.items.contains(&i)
    }
}

/// `getElementsInResizingFrame(allElements, frame, appState, elementsMap)`
/// (`frame.ts`): ids of the elements that belong to the frame after it (or
/// its children) changed, with `elements_map` as `arrayToMap(allElements)`.
/// See [`get_elements_in_resizing_frame_with_map`].
pub fn get_elements_in_resizing_frame(
    elements: &[Element],
    frame_id: &str,
    state: &ElementsState,
) -> Vec<String> {
    get_elements_in_resizing_frame_with_map(elements, frame_id, state, ElementsMap::new(elements))
}

/// `getElementsInResizingFrame(allElements, frame, appState, elementsMap)`
/// (`frame.ts`): ids of the elements that belong to the frame with id
/// `frame_id` (looked up in `elements_map`) after it or its children
/// changed:
/// - elements completely inside it (by their outlines) that are in no other
///   frame, and children that contain it;
/// - children still crossing its outline;
/// - groups with a member in either of those, kept whole;
/// - groups newly inside it, if all of their members are.
///
/// Bound texts are left out (they follow their containers).
pub fn get_elements_in_resizing_frame_with_map(
    elements: &[Element],
    frame_id: &str,
    state: &ElementsState,
    elements_map: ElementsMap<'_>,
) -> Vec<String> {
    let Some(frame) = elements_map.get(frame_id) else {
        return Vec::new();
    };
    let prev_elements_in_frame = get_frame_children(elements, &frame.id);
    let mut next_elements_in_frame = OrderedSet::default();
    for &i in &prev_elements_in_frame {
        next_elements_in_frame.add(i);
    }

    let mut elements_completely_in_frame = OrderedSet::default();
    for i in get_elements_completely_in_frame(elements, frame, elements_map) {
        elements_completely_in_frame.add(i);
    }
    for &i in &prev_elements_in_frame {
        if is_element_containing_frame(&elements[i], frame, elements_map) {
            elements_completely_in_frame.add(i);
        }
    }

    let elements_not_completely_in_frame: Vec<usize> = prev_elements_in_frame
        .iter()
        .copied()
        .filter(|&i| !elements_completely_in_frame.has(i))
        .collect();

    // for elements that are completely in the frame
    // if they are part of some groups, then those groups are still
    // considered to belong to the frame
    let mut groups_to_keep: HashSet<&str> = elements_completely_in_frame
        .items
        .iter()
        .flat_map(|&i| elements[i].group_ids.iter().map(String::as_str))
        .collect();

    for &i in &elements_not_completely_in_frame {
        let element = &elements[i];
        if !is_element_intersecting_frame(element, frame, elements_map) {
            if element.group_ids.is_empty() {
                next_elements_in_frame.delete(i);
            }
        } else if !element.group_ids.is_empty() {
            // group element intersects with the frame, we should keep the groups
            // that this element is part of
            groups_to_keep.extend(element.group_ids.iter().map(String::as_str));
        }
    }

    for &i in &elements_not_completely_in_frame {
        let element = &elements[i];
        if !element.group_ids.is_empty()
            && !element
                .group_ids
                .iter()
                .any(|id| groups_to_keep.contains(id.as_str()))
        {
            next_elements_in_frame.delete(i);
        }
    }

    for &i in &elements_completely_in_frame.items {
        if elements[i].group_ids.is_empty() {
            next_elements_in_frame.add(i);
        }
    }

    let non_deleted_new_group_elements_completely_in_frame: Vec<usize> =
        elements_completely_in_frame
            .items
            .iter()
            .copied()
            .filter(|&i| !elements[i].group_ids.is_empty() && !elements[i].is_deleted)
            .collect();

    // `selectGroupsFromGivenElements(...)`, its entries in insertion order:
    // each element's outermost group below the edited one, first seen first
    let given: Vec<Element> = non_deleted_new_group_elements_completely_in_frame
        .iter()
        .map(|&i| elements[i].clone())
        .collect();
    let group_ids = select_groups_from_given_elements(&given, state);
    let mut group_order: Vec<&str> = Vec::new();
    for element in &given {
        let mut ids: &[String] = &element.group_ids;
        if let Some(editing) = state.editing_group_id() {
            if let Some(index) = ids.iter().position(|g| g == editing) {
                ids = &ids[..index];
            }
        }
        if let Some(last) = ids.last() {
            if !group_order.contains(&last.as_str()) {
                group_order.push(last);
            }
        }
    }

    // new group elements
    for id in group_order {
        if group_ids.get(id).copied().unwrap_or(false) {
            let elements_in_group = get_element_indices_in_group(elements, id);
            let refs: Vec<&Element> = elements_in_group.iter().map(|&i| &elements[i]).collect();
            if elements_are_in_frame_bounds(&refs, frame, elements_map) {
                for i in elements_in_group {
                    next_elements_in_frame.add(i);
                }
            }
        }
    }

    next_elements_in_frame
        .items
        .into_iter()
        .map(|i| &elements[i])
        .filter(|e| {
            !e.text()
                .is_some_and(|t| t.container_id.as_deref().is_some_and(|c| !c.is_empty()))
        })
        .map(|e| e.id.clone())
        .collect()
}

/// `updateFrameMembershipOfSelectedElements(allElements, appState, app)`
/// (`frame.ts`): takes the selected elements (with their whole groups while
/// a group is edited) that are no longer in their target frame out of their
/// frame (see [`is_element_in_frame`]: only matters while they're dragged).
pub fn update_frame_membership_of_selected_elements(
    elements: &mut [Element],
    state: &FrameMembershipState,
    env: &mut dyn Env,
) {
    let selected = get_selected_elements(
        elements,
        &state.selected_element_ids,
        SelectedElementsOpts::default(),
    );
    let mut elements_to_filter = OrderedSet::default();
    for &i in &selected {
        elements_to_filter.add(i);
    }

    if state
        .editing_group_id
        .as_deref()
        .is_some_and(|g| !g.is_empty())
    {
        for &i in &selected {
            let element = &elements[i];
            if element.group_ids.is_empty() {
                elements_to_filter.add(i);
            } else {
                for gid in &element.group_ids {
                    for j in get_element_indices_in_group(elements, gid) {
                        elements_to_filter.add(j);
                    }
                }
            }
        }
    }

    let elements_to_remove: Vec<usize> = {
        let elements_map = ElementsMap::new(elements);
        elements_to_filter
            .items
            .iter()
            .copied()
            .filter(|&i| {
                let element = &elements[i];
                element.frame_id.as_deref().is_some_and(|f| !f.is_empty())
                    && !is_frame_like_element(element)
                    && !is_element_in_frame(element, elements_map, state, None, None)
            })
            .collect()
    };

    if !elements_to_remove.is_empty() {
        remove_elements_from_frame(elements, &elements_to_remove, false, env);
    }
}

/// What [`update_frame_membership_after_drag`] did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DropResult {
    /// The frame under the drop position the dragged elements may join.
    pub target_frame_id: Option<String>,
    /// The dragged elements left the edited group (`editingGroupId` becomes
    /// `null`).
    pub exited_editing_group: bool,
}

/// The frame membership update at the end of a selection drag
/// (`App.selectionTool.ts` `handleSelectionDragOnPointerUp`, after
/// [`crate::geometry::drag_selected_elements`]): the dragged elements join
/// the frame they're dropped in at `pointer` (scene coords), or leave theirs
/// once they no longer overlap it; while a group is edited, members dragged
/// into another frame, or out of theirs, leave the group. Then arrows
/// without an end in their frame leave it, and the scene is committed
/// (`scene.replaceAllElements`).
///
/// `state` is the selection the drag moved (as
/// [`super::select_groups_for_selected_elements`] gives it). The frame the
/// drag highlighted (`frameToHighlight`) is the one under `pointer` as of
/// the drop, unless a frame was dragged.
pub fn update_frame_membership_after_drag(
    elements: &mut Vec<Element>,
    state: &ElementsState,
    pointer: Point,
    ctx: &HitTestContext,
    env: &mut dyn Env,
) -> Result<DropResult, OrderKeyError> {
    let selected = get_selected_elements_for(elements, state, SelectedElementsOpts::default());
    let selected_ids: Vec<String> = selected.iter().map(|&i| elements[i].id.clone()).collect();
    let selected_refs: Vec<&Element> = selected.iter().map(|&i| &elements[i]).collect();
    let common_frame_id = get_common_frame_id(&selected_refs);
    let opts = TopLayerFrameOptions {
        exclude_element_ids: Some(&state.selected_element_ids),
        current_frame_id: common_frame_id.as_deref(),
    };

    // the last pointermove's `frameToHighlight`
    let selected_elements_has_a_frame = selected_refs.iter().any(|e| is_frame_like_element(e));
    let frame_to_highlight = if selected_elements_has_a_frame {
        None
    } else {
        get_top_layer_frame_at_scene_coords(elements, pointer, opts, ctx)
            .map(|i| elements[i].id.clone())
    };
    let top_layer_frame = get_top_layer_frame_at_scene_coords(elements, pointer, opts, ctx)
        .map(|i| elements[i].id.clone());

    let membership_state = FrameMembershipState {
        selected_element_ids: state.selected_element_ids.clone(),
        selected_elements_are_being_dragged: true,
        frame_to_highlight,
        editing_group_id: state.editing_group_id.clone(),
    };
    let editing_group_id = state.editing_group_id().map(str::to_owned);
    let mut result = DropResult {
        target_frame_id: top_layer_frame.clone(),
        exited_editing_group: false,
    };

    match &top_layer_frame {
        Some(frame_id) if !state.is_selected(frame_id) => {
            let elements_to_add: Vec<String> = {
                let map = ElementsMap::new(elements);
                selected_ids
                    .iter()
                    .filter(|id| {
                        map.get(id).is_some_and(|e| {
                            is_element_in_frame(e, map, &membership_state, None, None)
                        })
                    })
                    .cloned()
                    .collect()
            };
            if let Some(editing) = &editing_group_id {
                let leaving: Vec<String> = elements_to_add
                    .iter()
                    .filter(|id| {
                        ElementsMap::new(elements)
                            .get(id)
                            .is_some_and(|e| e.frame_id.as_deref() != Some(frame_id.as_str()))
                    })
                    .cloned()
                    .collect();
                result.exited_editing_group |=
                    update_group_ids_after_editing_group(elements, &leaving, editing, env);
            }
            add_elements_to_frame(elements, &elements_to_add, frame_id, env);
        }
        Some(_) => {}
        None => {
            if let Some(editing) = &editing_group_id {
                let elements_to_remove: Vec<String> = {
                    let map = ElementsMap::new(elements);
                    selected_ids
                        .iter()
                        .filter(|id| {
                            map.get(id).is_some_and(|e| {
                                e.frame_id.as_deref().is_some_and(|f| !f.is_empty())
                                    && !is_element_in_frame(e, map, &membership_state, None, None)
                            })
                        })
                        .cloned()
                        .collect()
                };
                result.exited_editing_group |= update_group_ids_after_editing_group(
                    elements,
                    &elements_to_remove,
                    editing,
                    env,
                );
            }
        }
    }

    update_frame_membership_of_selected_elements(elements, &membership_state, env);
    // the dragged arrows, and those bound to the dragged elements
    remove_arrows_without_end_in_frame(elements, &selected_ids, env);

    replace_all_elements(elements, env)?;
    Ok(result)
}

/// `updateGroupIdsAfterEditingGroup(elements)` in
/// `handleSelectionDragOnPointerUp`: the elements leave the edited group
/// (and the groups inside it), and groups left with fewer than two members
/// dissolve. Returns whether it ran (the editor then stops editing the
/// group).
fn update_group_ids_after_editing_group(
    elements: &mut [Element],
    ids: &[String],
    editing_group_id: &str,
    env: &mut dyn Env,
) -> bool {
    if ids.is_empty() {
        return false;
    }
    for id in ids {
        let Some(i) = ElementsMap::new(elements).index_of(id) else {
            continue;
        };
        let group_ids = &elements[i].group_ids;
        // `groupIds.slice(0, indexOf(editingGroupId))`; -1 drops the last
        let end = match group_ids.iter().position(|g| g == editing_group_id) {
            Some(index) => index,
            None => group_ids.len().saturating_sub(1),
        };
        let next: Vec<String> = group_ids[..end].to_vec();
        mutate_with_object(&mut elements[i], env, |e| e.group_ids = next);
    }
    for i in 0..elements.len() {
        let Some(outermost) = elements[i].group_ids.last().cloned() else {
            continue;
        };
        if get_element_indices_in_group(elements, &outermost).len() < 2 {
            mutate_with_object(&mut elements[i], env, |e| e.group_ids = Vec::new());
        }
    }
    true
}

/// The frame membership update at the end of a resize (`App.tsx`
/// `handleCanvasPointerUp`, `pointerDownState.resize.isResizing`, after
/// [`crate::transform::transform_elements`]): each selected frame's
/// membership is re-derived from geometry
/// ([`get_elements_in_resizing_frame_with_map`],
/// [`replace_all_elements_in_frame`]), then the scene is committed.
pub fn update_frame_membership_after_resize(
    elements: &mut Vec<Element>,
    state: &ElementsState,
    env: &mut dyn Env,
) -> Result<(), OrderKeyError> {
    // a resize isn't a drag: `isElementInFrame` keeps every element
    let membership_state = FrameMembershipState {
        selected_element_ids: state.selected_element_ids.clone(),
        selected_elements_are_being_dragged: false,
        frame_to_highlight: None,
        editing_group_id: state.editing_group_id.clone(),
    };
    update_frame_membership_of_selected_elements(elements, &membership_state, env);

    // `scene.getSelectedElements(state)` and `getElementsIncludingDeleted()`
    // are taken before the loop: the scene keeps its order while the
    // frames' memberships are replaced
    let selected_frames: Vec<String> =
        get_selected_elements_for(elements, state, SelectedElementsOpts::default())
            .into_iter()
            .filter(|&i| is_frame_like_element(&elements[i]))
            .map(|i| elements[i].id.clone())
            .collect();
    let scene_order: Vec<String> = elements.iter().map(|e| e.id.clone()).collect();

    for frame_id in selected_frames {
        let scene_view: Vec<Element> = {
            let mut by_id: HashMap<&str, &Element> = HashMap::new();
            for e in elements.iter() {
                by_id.entry(e.id.as_str()).or_insert(e);
            }
            scene_order
                .iter()
                .filter_map(|id| by_id.get(id.as_str()).map(|e| (*e).clone()))
                .collect()
        };
        let next_in_frame = get_elements_in_resizing_frame_with_map(
            &scene_view,
            &frame_id,
            state,
            ElementsMap::non_deleted(&scene_view),
        );
        replace_all_elements_in_frame(elements, &next_in_frame, &frame_id, env);
    }

    replace_all_elements(elements, env)
}

/// The frame membership update after drawing a frame (`App.tsx`
/// `handleCanvasPointerUp` for a new frame-like element): the elements
/// wholly inside it join it ([`get_elements_in_new_frame`],
/// [`add_elements_to_frame`]), then the scene is committed. Returns the ids
/// that joined.
pub fn add_elements_in_new_frame(
    elements: &mut Vec<Element>,
    frame_id: &str,
    env: &mut dyn Env,
) -> Result<Vec<String>, OrderKeyError> {
    let ids: Vec<String> = {
        let map = ElementsMap::non_deleted(elements);
        match map.get(frame_id) {
            Some(frame) => get_elements_in_new_frame(elements, frame, map)
                .into_iter()
                .map(|i| elements[i].id.clone())
                .collect(),
            None => Vec::new(),
        }
    };
    add_elements_to_frame(elements, &ids, frame_id, env);
    replace_all_elements(elements, env)?;
    Ok(ids)
}

/// `bindElementsToFramesAfterDuplication(nextElements, origElements,
/// origIdToDuplicateId)` (`frame.ts`): each duplicate of an element in a
/// frame joins the duplicate of that frame, or leaves frames if the frame
/// was not duplicated (`mutateElement`, so a change bumps the version).
pub fn bind_elements_to_frames_after_duplication(
    next_elements: &mut [Element],
    orig_elements: &[Element],
    orig_id_to_duplicate_id: &HashMap<String, String>,
    env: &mut dyn Env,
) {
    let positions: HashMap<String, usize> = index_map(next_elements)
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v))
        .collect();
    for element in orig_elements {
        let Some(frame_id) = element.frame_id.as_deref().filter(|f| !f.is_empty()) else {
            continue;
        };
        let next_frame_id = orig_id_to_duplicate_id.get(frame_id).cloned();
        let next_element = orig_id_to_duplicate_id
            .get(&element.id)
            .and_then(|id| positions.get(id));
        if let Some(&i) = next_element {
            mutate_element(&mut next_elements[i], env, |e| e.frame_id = next_frame_id);
        }
    }
}
