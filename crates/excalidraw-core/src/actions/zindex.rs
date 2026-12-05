//! Z-order: port of `packages/element/src/zindex.ts` and the four actions of
//! `packages/excalidraw/actions/actionZindex.tsx` (send backward, bring
//! forward, send to back, bring to front).
//!
//! Moves keep groups together (moving past a whole sibling group at a time,
//! or within the edited group), keep frame children within their frame's
//! range and move a whole frame with its children, and treat a container and
//! its bound text as one unit. Moved elements get fresh indices
//! (`syncMovedIndices`).

use std::collections::{HashMap, HashSet};

use super::insert::replace_all_elements;
use super::selection::{get_selected_elements, SelectedElementsOpts};
use super::ElementsState;
use crate::env::Env;
use crate::fractional_index::{sync_moved_indices, OrderKeyError};
use crate::geometry::type_checks::is_frame_like_element;
use crate::model::{BoundElementType, Element};

/// Direction of a move: `Left` is towards the back (lower in z-order).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Left,
    Right,
}

fn is_of_target_frame(element: &Element, frame_id: &str) -> bool {
    element.frame_id.as_deref() == Some(frame_id) || element.id == frame_id
}

fn selected_for_move(elements: &[Element], state: &ElementsState) -> Vec<usize> {
    get_selected_elements(
        elements,
        &state.selected_element_ids,
        SelectedElementsOpts {
            include_bound_text_element: true,
            include_elements_in_frames: true,
        },
    )
}

/// `getIndicesToMove(elements, appState, elementsToBeMoved)`: positions of
/// the elements to move (those with `ids_to_move` if given, else the
/// selection with bound texts and frame children), plus runs of deleted
/// elements lying between two of them.
fn get_indices_to_move(
    elements: &[Element],
    state: &ElementsState,
    ids_to_move: Option<&HashSet<String>>,
) -> Vec<usize> {
    let selected_ids: HashSet<String> = match ids_to_move {
        Some(ids) => ids.clone(),
        None => selected_for_move(elements, state)
            .into_iter()
            .map(|i| elements[i].id.clone())
            .collect(),
    };
    let mut selected_indices: Vec<usize> = Vec::new();
    let mut deleted_indices: Vec<usize> = Vec::new();
    let mut include_deleted_index: Option<usize> = None;
    for (index, element) in elements.iter().enumerate() {
        if selected_ids.contains(&element.id) {
            if !deleted_indices.is_empty() {
                selected_indices.append(&mut deleted_indices);
            }
            selected_indices.push(index);
            include_deleted_index = Some(index + 1);
        } else if element.is_deleted && include_deleted_index == Some(index) {
            include_deleted_index = Some(index + 1);
            deleted_indices.push(index);
        } else {
            deleted_indices.clear();
        }
    }
    selected_indices
}

/// `toContiguousGroups(array)`.
fn to_contiguous_groups(array: &[usize]) -> Vec<Vec<usize>> {
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for (i, &value) in array.iter().enumerate() {
        if i == 0 || array[i - 1] + 1 != value {
            groups.push(Vec::new());
        }
        groups.last_mut().expect("pushed").push(value);
    }
    groups
}

/// `scene.getElement(id)` then `elements.indexOf(...)`: the position of
/// that element in the current array.
fn scene_index_of(elements: &[Element], id: &str) -> Option<usize> {
    elements.iter().rposition(|e| e.id == id)
}

/// `getTargetIndexAccountingForBinding(nextElement, elements, direction,
/// scene)`: a container and its bound text move past as one unit.
fn get_target_index_accounting_for_binding(
    next_element: usize,
    elements: &[Element],
    direction: Direction,
) -> Option<isize> {
    let next = &elements[next_element];
    let pick = |other: Option<usize>| -> isize {
        let other = other.map_or(-1, |o| o as isize);
        match direction {
            Direction::Left => other.min(next_element as isize),
            Direction::Right => other.max(next_element as isize),
        }
    };
    if let Some(container_id) = next
        .text()
        .and_then(|t| t.container_id.as_deref())
        .filter(|c| !c.is_empty())
    {
        // TODO (upstream): why not to get the container from the nextElements?
        let container = scene_index_of(elements, container_id)?;
        return Some(pick(Some(container)));
    }
    let bound_element_id = next
        .bound_elements
        .iter()
        .flatten()
        .find(|b| b.kind != BoundElementType::Arrow)
        .map(|b| b.id.as_str())
        .filter(|id| !id.is_empty())?;
    let bound_text = scene_index_of(elements, bound_element_id)?;
    Some(pick(Some(bound_text)))
}

/// `getContiguousFrameRangeElements(allElements, frameId)` as a range of
/// positions.
fn get_contiguous_frame_range(elements: &[Element], frame_id: &str) -> Option<(usize, usize)> {
    let start = elements
        .iter()
        .position(|e| is_of_target_frame(e, frame_id))?;
    let end = elements
        .iter()
        .rposition(|e| is_of_target_frame(e, frame_id))?;
    Some((start, end))
}

/// `findIndex(array, cb, fromIndex)` / `findLastIndex(array, cb, fromIndex)`
/// (`common/src/utils.ts`).
fn find_index_from(elements: &[Element], from: isize, pred: impl Fn(&Element) -> bool) -> isize {
    let len = elements.len() as isize;
    let from = if from < 0 { len + from } else { from };
    let from = from.max(0).min(len);
    (from..len)
        .find(|&i| pred(&elements[i as usize]))
        .unwrap_or(-1)
}

fn find_last_index_from(
    elements: &[Element],
    from: isize,
    pred: impl Fn(&Element) -> bool,
) -> isize {
    let len = elements.len() as isize;
    let from = if from < 0 { len + from } else { from };
    let from = from.max(0).min(len - 1);
    (0..=from)
        .rev()
        .find(|&i| pred(&elements[i as usize]))
        .unwrap_or(-1)
}

/// `getTargetIndex(appState, elements, boundaryIndex, direction,
/// containingFrame, scene)`: the next position the run at `boundary_index`
/// can move to: the nearest non-deleted element (within the frame when
/// moving frame children, within the edited group), extended over that
/// element's whole frame, sibling group or container/text unit. `-1` if
/// there is none.
fn get_target_index(
    state: &ElementsState,
    elements: &[Element],
    boundary_index: usize,
    direction: Direction,
    containing_frame: Option<&str>,
) -> isize {
    let source_element = elements.get(boundary_index);
    let editing = state.editing_group_id();

    let index_filter = |element: &Element| -> bool {
        if element.is_deleted {
            return false;
        }
        if let Some(frame) = containing_frame {
            return element.frame_id.as_deref() == Some(frame);
        }
        // if we're editing group, find closest sibling irrespective of whether
        // there's a different-group element between them (for legacy reasons)
        if let Some(editing) = editing {
            return element.group_ids.iter().any(|g| g == editing);
        }
        true
    };

    let candidate_index = match direction {
        Direction::Left => {
            find_last_index_from(elements, (boundary_index as isize - 1).max(0), index_filter)
        }
        Direction::Right => find_index_from(elements, boundary_index as isize + 1, index_filter),
    };
    if candidate_index < 0 {
        return -1;
    }
    let next_index = candidate_index as usize;
    let next_element = &elements[next_index];

    if let Some(editing) = editing {
        let source_groups = source_element.map(|s| s.group_ids.concat());
        if source_groups.as_deref() == Some(next_element.group_ids.concat().as_str()) {
            // candidate element is a sibling in current editing group → return
            return get_target_index_accounting_for_binding(next_index, elements, direction)
                .unwrap_or(candidate_index);
        } else if !next_element.group_ids.iter().any(|g| g == editing) {
            // candidate element is outside current editing group → prevent
            return -1;
        }
    }

    let next_frame_id = next_element.frame_id.as_deref().filter(|f| !f.is_empty());
    if containing_frame.is_none()
        && (next_frame_id.is_some() || is_frame_like_element(next_element))
    {
        let frame_id = next_frame_id.unwrap_or(&next_element.id);
        return match get_contiguous_frame_range(elements, frame_id) {
            Some((start, end)) => match direction {
                Direction::Left => start as isize,
                Direction::Right => end as isize,
            },
            None => -1,
        };
    }

    if next_element.group_ids.is_empty() {
        return get_target_index_accounting_for_binding(next_index, elements, direction)
            .unwrap_or(candidate_index);
    }

    let sibling_group_id = match editing {
        Some(editing) => {
            let i = next_element
                .group_ids
                .iter()
                .position(|g| g == editing)
                .map_or(-1, |i| i as isize);
            usize::try_from(i - 1)
                .ok()
                .and_then(|i| next_element.group_ids.get(i))
        }
        None => next_element.group_ids.last(),
    };

    let elements_in_sibling_group: Vec<usize> = match sibling_group_id {
        Some(g) => elements
            .iter()
            .enumerate()
            .filter(|(_, e)| e.group_ids.iter().any(|x| x == g))
            .map(|(i, _)| i)
            .collect(),
        None => Vec::new(),
    };

    if let (Some(&first), Some(&last)) = (
        elements_in_sibling_group.first(),
        elements_in_sibling_group.last(),
    ) {
        // assumes getElementsInGroup() returned elements are sorted
        // by zIndex (ascending)
        return match direction {
            Direction::Left => first as isize,
            Direction::Right => last as isize,
        };
    }

    candidate_index
}

/// `hasSameElementIds(prevElements, nextElements)`.
fn has_same_element_ids(prev: &[Element], next: &[Element]) -> bool {
    if prev.len() != next.len() {
        return false;
    }
    let mut counts: HashMap<&str, usize> = HashMap::new();
    for e in prev {
        *counts.entry(&e.id).or_default() += 1;
    }
    for e in next {
        match counts.get_mut(e.id.as_str()) {
            Some(c) if *c > 0 => *c -= 1,
            _ => return false,
        }
    }
    true
}

fn reorder(elements: &[Element], order: impl IntoIterator<Item = usize>) -> Vec<Element> {
    order.into_iter().map(|i| elements[i].clone()).collect()
}

/// `shiftElementsByOne(elements, appState, direction, scene)`.
fn shift_elements_by_one(
    elements: &mut Vec<Element>,
    state: &ElementsState,
    direction: Direction,
    env: &mut dyn Env,
) -> Result<(), OrderKeyError> {
    let original = elements.clone();
    let indices_to_move = get_indices_to_move(elements, state, None);
    let target_ids: HashSet<String> = indices_to_move
        .iter()
        .map(|&i| elements[i].id.clone())
        .collect();

    let mut grouped_indices = to_contiguous_groups(&indices_to_move);
    if direction == Direction::Right {
        grouped_indices.reverse();
    }

    let selected_frames: HashSet<String> = indices_to_move
        .iter()
        .filter(|&&i| is_frame_like_element(&elements[i]))
        .map(|&i| elements[i].id.clone())
        .collect();

    let mut current: Vec<Element> = original.clone();
    for indices in grouped_indices {
        let leading_index = indices[0];
        let trailing_index = indices[indices.len() - 1];
        let boundary_index = match direction {
            Direction::Left => leading_index,
            Direction::Right => trailing_index,
        };

        // (upstream reads the reassigned array with the original positions)
        let contains_child_of_selected_frame = indices.iter().any(|&idx| {
            current
                .get(idx)
                .and_then(|el| el.frame_id.as_deref())
                .is_some_and(|f| !f.is_empty() && selected_frames.contains(f))
        });
        let containing_frame: Option<String> = if contains_child_of_selected_frame {
            None
        } else {
            current
                .get(boundary_index)
                .and_then(|e| e.frame_id.clone())
                .filter(|f| !f.is_empty())
        };

        let target_index = get_target_index(
            state,
            &current,
            boundary_index,
            direction,
            containing_frame.as_deref(),
        );
        if target_index == -1 || boundary_index as isize == target_index {
            continue;
        }
        let target_index = target_index as usize;

        let order: Vec<usize> = match direction {
            Direction::Left => (0..target_index)
                .chain(leading_index..=trailing_index)
                .chain(target_index..leading_index)
                .chain(trailing_index + 1..current.len())
                .collect(),
            Direction::Right => (0..leading_index)
                .chain(trailing_index + 1..=target_index)
                .chain(leading_index..=trailing_index)
                .chain(target_index + 1..current.len())
                .collect(),
        };
        current = reorder(&current, order);
    }

    if !has_same_element_ids(&original, &current) {
        return Ok(());
    }

    sync_moved_indices(&mut current, &target_ids, env)?;
    *elements = current;
    Ok(())
}

/// `shiftElementsToEnd(elements, appState, direction, containingFrame,
/// elementsToBeMoved)`.
fn shift_elements_to_end(
    elements: &mut Vec<Element>,
    state: &ElementsState,
    direction: Direction,
    containing_frame: Option<&str>,
    ids_to_move: &HashSet<String>,
    env: &mut dyn Env,
) -> Result<(), OrderKeyError> {
    let indices_to_move = get_indices_to_move(elements, state, Some(ids_to_move));

    // Nothing to move (e.g. `elementsToBeMoved` is empty because all selected
    // elements were frame children handled in a prior pass).
    if indices_to_move.is_empty() {
        return Ok(());
    }

    // `targetElementsMap`: keyed by id, first-seen order
    let mut target_indices: Vec<usize> = Vec::new();
    let mut seen: HashMap<&str, usize> = HashMap::new();
    for &i in &indices_to_move {
        match seen.get(elements[i].id.as_str()) {
            // a later element with the same id replaces the value in place
            Some(&slot) => target_indices[slot] = i,
            None => {
                seen.insert(&elements[i].id, target_indices.len());
                target_indices.push(i);
            }
        }
    }
    let target_ids: HashSet<String> = target_indices
        .iter()
        .map(|&i| elements[i].id.clone())
        .collect();

    let editing = state.editing_group_id();
    let last = elements.len() as isize - 1;
    let (mut leading_index, trailing_index): (isize, isize) = match direction {
        Direction::Left => {
            let leading = if let Some(frame) = containing_frame {
                find_index_from(elements, 0, |el| is_of_target_frame(el, frame))
            } else if let Some(editing) = editing {
                // `elements.indexOf(getElementsInGroup(elements, editingGroupId)[0])`
                let Some(first) = elements
                    .iter()
                    .position(|e| e.group_ids.iter().any(|g| g == editing))
                else {
                    return Ok(());
                };
                first as isize
            } else {
                0
            };
            (
                leading,
                *indices_to_move.last().expect("non-empty") as isize,
            )
        }
        Direction::Right => {
            let trailing = if let Some(frame) = containing_frame {
                find_last_index_from(elements, last, |el| is_of_target_frame(el, frame))
            } else if let Some(editing) = editing {
                let positions: Vec<usize> = elements
                    .iter()
                    .enumerate()
                    .filter(|(_, e)| e.group_ids.iter().any(|g| g == editing))
                    .map(|(i, _)| i)
                    .collect();
                let Some(&last_in_group) = positions.last() else {
                    return Ok(());
                };
                last_in_group as isize
            } else {
                last
            };
            (indices_to_move[0] as isize, trailing)
        }
    };

    if leading_index == -1 {
        leading_index = 0;
    }

    if leading_index < 0
        || trailing_index < 0
        || leading_index > trailing_index
        || indices_to_move
            .iter()
            .any(|&i| (i as isize) < leading_index || (i as isize) > trailing_index)
    {
        return Ok(());
    }
    let (leading_index, trailing_index) = (leading_index as usize, trailing_index as usize);

    let displaced: Vec<usize> = (leading_index..=trailing_index)
        .filter(|i| !indices_to_move.contains(i))
        .collect();

    let order: Vec<usize> = match direction {
        Direction::Left => (0..leading_index)
            .chain(target_indices.iter().copied())
            .chain(displaced)
            .chain(trailing_index + 1..elements.len())
            .collect(),
        Direction::Right => (0..leading_index)
            .chain(displaced)
            .chain(target_indices.iter().copied())
            .chain(trailing_index + 1..elements.len())
            .collect(),
    };
    let mut next = reorder(elements, order);

    if !has_same_element_ids(elements, &next) {
        return Ok(());
    }

    sync_moved_indices(&mut next, &target_ids, env)?;
    *elements = next;
    Ok(())
}

/// `shiftElementsAccountingForFrames(allElements, appState, direction,
/// shiftElementsToEnd)`: children of frames that are not selected
/// themselves move within their frame's range first, frame by frame; the
/// rest moves last.
fn shift_elements_accounting_for_frames(
    elements: &mut Vec<Element>,
    state: &ElementsState,
    direction: Direction,
    env: &mut dyn Env,
) -> Result<(), OrderKeyError> {
    let elements_to_move: HashSet<String> = selected_for_move(elements, state)
        .into_iter()
        .map(|i| elements[i].id.clone())
        .collect();

    let fully_selected_frames: HashSet<&str> = elements
        .iter()
        .filter(|e| elements_to_move.contains(&e.id) && is_frame_like_element(e))
        .map(|e| e.id.as_str())
        .collect();

    let mut regular_elements: HashSet<String> = HashSet::new();
    let mut frame_children: Vec<(String, HashSet<String>)> = Vec::new();
    for element in elements.iter().filter(|e| elements_to_move.contains(&e.id)) {
        let frame_id = element.frame_id.as_deref().filter(|f| !f.is_empty());
        if is_frame_like_element(element)
            || frame_id.is_some_and(|f| fully_selected_frames.contains(f))
        {
            regular_elements.insert(element.id.clone());
        } else if let Some(frame_id) = frame_id {
            match frame_children.iter_mut().find(|(f, _)| f == frame_id) {
                Some((_, children)) => {
                    children.insert(element.id.clone());
                }
                None => frame_children.push((
                    frame_id.to_owned(),
                    [element.id.clone()].into_iter().collect(),
                )),
            }
        } else {
            regular_elements.insert(element.id.clone());
        }
    }

    for (frame_id, children) in frame_children {
        shift_elements_to_end(elements, state, direction, Some(&frame_id), &children, env)?;
    }
    shift_elements_to_end(elements, state, direction, None, &regular_elements, env)
}

/// `moveOneLeft(allElements, appState, scene)`: one step towards the back.
pub fn move_one_left(
    elements: &mut Vec<Element>,
    state: &ElementsState,
    env: &mut dyn Env,
) -> Result<(), OrderKeyError> {
    shift_elements_by_one(elements, state, Direction::Left, env)
}

/// `moveOneRight(allElements, appState, scene)`: one step towards the front.
pub fn move_one_right(
    elements: &mut Vec<Element>,
    state: &ElementsState,
    env: &mut dyn Env,
) -> Result<(), OrderKeyError> {
    shift_elements_by_one(elements, state, Direction::Right, env)
}

/// `moveAllLeft(allElements, appState)`: to the back (of the frame or the
/// edited group).
pub fn move_all_left(
    elements: &mut Vec<Element>,
    state: &ElementsState,
    env: &mut dyn Env,
) -> Result<(), OrderKeyError> {
    shift_elements_accounting_for_frames(elements, state, Direction::Left, env)
}

/// `moveAllRight(allElements, appState)`: to the front (of the frame or the
/// edited group).
pub fn move_all_right(
    elements: &mut Vec<Element>,
    state: &ElementsState,
    env: &mut dyn Env,
) -> Result<(), OrderKeyError> {
    shift_elements_accounting_for_frames(elements, state, Direction::Right, env)
}

fn run_action(
    elements: &mut Vec<Element>,
    env: &mut dyn Env,
    f: impl FnOnce(&mut Vec<Element>, &mut dyn Env) -> Result<(), OrderKeyError>,
) -> Result<Vec<String>, OrderKeyError> {
    let before = elements.clone();
    f(elements, env)?;
    replace_all_elements(elements, env)?;
    Ok(super::changed_element_ids(&before, elements))
}

/// `actionSendBackward` ([`move_one_left`], then the app's commit).
/// Returns the ids of the elements whose version changed.
pub fn action_send_backward(
    elements: &mut Vec<Element>,
    state: &ElementsState,
    env: &mut dyn Env,
) -> Result<Vec<String>, OrderKeyError> {
    run_action(elements, env, |els, env| move_one_left(els, state, env))
}

/// `actionBringForward` ([`move_one_right`], then the app's commit).
pub fn action_bring_forward(
    elements: &mut Vec<Element>,
    state: &ElementsState,
    env: &mut dyn Env,
) -> Result<Vec<String>, OrderKeyError> {
    run_action(elements, env, |els, env| move_one_right(els, state, env))
}

/// `actionSendToBack` ([`move_all_left`], then the app's commit).
pub fn action_send_to_back(
    elements: &mut Vec<Element>,
    state: &ElementsState,
    env: &mut dyn Env,
) -> Result<Vec<String>, OrderKeyError> {
    run_action(elements, env, |els, env| move_all_left(els, state, env))
}

/// `actionBringToFront` ([`move_all_right`], then the app's commit).
pub fn action_bring_to_front(
    elements: &mut Vec<Element>,
    state: &ElementsState,
    env: &mut dyn Env,
) -> Result<Vec<String>, OrderKeyError> {
    run_action(elements, env, |els, env| move_all_right(els, state, env))
}
