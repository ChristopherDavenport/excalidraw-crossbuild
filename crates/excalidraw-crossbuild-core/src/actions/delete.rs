//! Deleting: the element logic of `actionDeleteSelected`
//! (`packages/excalidraw/actions/actionDeleteSelected.tsx`) and
//! `fixBindingsAfterDeletion` with the `BoundElement` / `BindableElement`
//! unbinding it uses (`packages/element/src/binding.ts`).

use std::collections::{BTreeSet, HashMap, HashSet};

use super::frame::get_frame_children;
use super::groups::get_elements_in_group;
use super::insert::replace_all_elements;
use super::selection::{
    get_selected_elements, select_groups_for_selected_elements, SelectedElementsOpts,
};
use super::{mutate_with_object, ElementsState};
use crate::env::Env;
use crate::fractional_index::OrderKeyError;
use crate::geometry::type_checks::{
    get_container_element, is_arrow_element, is_bindable_element, is_bound_to_container,
    is_elbow_arrow, is_frame_like_element, ElementsMap,
};
use crate::model::Element;
use crate::mutate::mutate_element;

/// Result of [`action_delete_selected`].
#[derive(Clone, Debug, PartialEq)]
pub struct DeleteResult {
    /// Ids of the elements this deletion marked `isDeleted`.
    pub deleted_ids: Vec<String>,
    /// Ids of every element whose version changed (deleted ones included).
    pub changed_ids: Vec<String>,
    /// The selection afterwards: children of a deleted frame stay (and
    /// become selected), editing a group selects a remaining member.
    pub state: ElementsState,
}

/// `actionDeleteSelected.perform(elements, appState, {withFrameChildren})`
/// (`deleteSelectedElements`, then `fixBindingsAfterDeletion` and
/// `handleGroupEditingState`), then the app's commit.
///
/// - Selected elements are marked deleted (`newElementWith`, version bump),
///   with the text bound to a selected container.
/// - A deleted frame's children leave the frame and get selected, unless
///   `with_frame_children`, in which case they are deleted too.
/// - Elbow arrows bound to a deleted element are unbound from it first.
/// - Then every reference to a deleted element is removed
///   ([`fix_bindings_after_deletion`]): arrows unbind, containers drop it
///   from `boundElements`.
///
/// Not ported (UI): deleting points of a line being edited.
pub fn action_delete_selected(
    elements: &mut Vec<Element>,
    state: &ElementsState,
    with_frame_children: bool,
    env: &mut dyn Env,
) -> Result<DeleteResult, OrderKeyError> {
    let before: Vec<Element> = elements.clone();
    let (mut next_elements, next_state) =
        delete_selected_elements(elements, state, with_frame_children, env);

    let deleted: Vec<usize> = (0..next_elements.len())
        .filter(|&i| next_elements[i].is_deleted)
        .collect();
    fix_bindings_after_deletion(&mut next_elements, &deleted, env);

    let next_state = handle_group_editing_state(next_state, &next_elements);

    *elements = next_elements;
    replace_all_elements(elements, env)?;

    let prev_deleted: HashSet<&str> = before
        .iter()
        .filter(|e| e.is_deleted)
        .map(|e| e.id.as_str())
        .collect();
    let deleted_ids = elements
        .iter()
        .filter(|e| e.is_deleted && !prev_deleted.contains(e.id.as_str()))
        .map(|e| e.id.clone())
        .collect();
    Ok(DeleteResult {
        deleted_ids,
        changed_ids: super::changed_element_ids(&before, elements),
        state: next_state,
    })
}

/// `deleteSelectedElements(elements, appState, app, withFrameChildren)`.
///
/// `elements` are the scene's elements: like `app.scene.mutateElement`,
/// unbinding elbow arrows changes them in place, while `newElementWith`
/// results go to the returned array (so an elbow arrow that was itself
/// deleted earlier in the pass keeps its bindings there, as upstream).
fn delete_selected_elements(
    elements: &mut [Element],
    state: &ElementsState,
    with_frame_children: bool,
    env: &mut dyn Env,
) -> (Vec<Element>, ElementsState) {
    let frames_to_be_deleted: HashSet<String> = {
        let frames: Vec<Element> = elements
            .iter()
            .filter(|e| is_frame_like_element(e))
            .cloned()
            .collect();
        get_selected_elements(
            &frames,
            &state.selected_element_ids,
            SelectedElementsOpts::default(),
        )
        .into_iter()
        .map(|i| frames[i].id.clone())
        .collect()
    };
    let is_child_of_deleted_frame = |el: &Element| {
        el.frame_id
            .as_deref()
            .is_some_and(|f| !f.is_empty() && frames_to_be_deleted.contains(f))
    };

    let mut selected_element_ids: BTreeSet<String> = BTreeSet::new();

    // `app.scene.getNonDeletedElementsMap()`, as positions in `elements`
    let container_of = |elements: &[Element], el: &Element| -> Option<usize> {
        let map = ElementsMap::non_deleted(elements);
        get_container_element(el, map).and_then(|c| map.index_of(&c.id))
    };

    if !with_frame_children {
        let mut processed: HashSet<String> = HashSet::new();
        // `Set` iteration: insertion order of the selected frames
        let frame_order: Vec<String> = elements
            .iter()
            .filter(|e| frames_to_be_deleted.contains(&e.id))
            .map(|e| e.id.clone())
            .collect();
        let mut seen_frames = HashSet::new();
        for frame_id in frame_order
            .into_iter()
            .filter(|f| seen_frames.insert(f.clone()))
        {
            for child in get_frame_children(elements, &frame_id) {
                let el = &elements[child];
                if processed.contains(&el.id) {
                    continue;
                }
                if is_bound_to_container(el) {
                    if let Some(c) = container_of(elements, el) {
                        selected_element_ids.insert(elements[c].id.clone());
                    }
                } else {
                    selected_element_ids.insert(el.id.clone());
                }
                processed.insert(el.id.clone());
            }
        }
    }

    let mut should_select_editing_group = true;
    let mut replaced: Vec<Option<Element>> = vec![None; elements.len()];

    for i in 0..elements.len() {
        let el = &elements[i];
        if state.is_selected(&el.id) || (with_frame_children && is_child_of_deleted_frame(el)) {
            let bound_element = if is_bound_to_container(el) {
                container_of(elements, el)
            } else {
                None
            };

            if !with_frame_children && is_child_of_deleted_frame(el) {
                should_select_editing_group = false;
                selected_element_ids.insert(el.id.clone());
                continue;
            }

            if !with_frame_children
                && bound_element.is_some_and(|c| is_child_of_deleted_frame(&elements[c]))
            {
                continue;
            }

            if let Some(bound_elements) = el.bound_elements.clone() {
                let el_id = el.id.clone();
                for candidate in bound_elements {
                    let bound = ElementsMap::non_deleted(elements).index_of(&candidate.id);
                    if let Some(b) = bound.filter(|&b| is_elbow_arrow(&elements[b])) {
                        // scene.mutateElement(bound, {startBinding, endBinding}):
                        // a binding object counts as a change even when kept
                        // as is; `null` over `null` does not
                        let has_binding = elements[b]
                            .linear()
                            .is_some_and(|l| l.start_binding.is_some() || l.end_binding.is_some());
                        if has_binding {
                            mutate_with_object(&mut elements[b], env, |arrow| {
                                if let Some(linear) = arrow.linear_mut() {
                                    if linear
                                        .start_binding
                                        .as_ref()
                                        .is_some_and(|s| s.element_id == el_id)
                                    {
                                        linear.start_binding = None;
                                    }
                                    if linear
                                        .end_binding
                                        .as_ref()
                                        .is_some_and(|s| s.element_id == el_id)
                                    {
                                        linear.end_binding = None;
                                    }
                                }
                            });
                        }
                    }
                }
            }
            let mut next = elements[i].clone();
            mutate_element(&mut next, env, |e| e.is_deleted = true);
            replaced[i] = Some(next);
            continue;
        }

        // if deleting a frame, remove the children from it and select them
        if is_child_of_deleted_frame(el) {
            should_select_editing_group = false;
            if !is_bound_to_container(el) {
                selected_element_ids.insert(el.id.clone());
            }
            let mut next = el.clone();
            mutate_element(&mut next, env, |e| e.frame_id = None);
            replaced[i] = Some(next);
            continue;
        }

        if is_bound_to_container(el) {
            let container_id = el
                .text()
                .and_then(|t| t.container_id.as_deref())
                .unwrap_or("");
            if state.is_selected(container_id) {
                let mut next = el.clone();
                mutate_element(&mut next, env, |e| e.is_deleted = true);
                replaced[i] = Some(next);
            }
        }
    }

    let next_elements: Vec<Element> = elements
        .iter()
        .zip(replaced)
        .map(|(el, r)| r.unwrap_or_else(|| el.clone()))
        .collect();

    let mut next_editing_group_id = state.editing_group_id.clone();

    // select next eligible element in currently editing group or supergroup
    if let (true, Some(editing)) = (should_select_editing_group, state.editing_group_id()) {
        let elems: Vec<&Element> = get_elements_in_group(&next_elements, editing)
            .into_iter()
            .filter(|e| !e.is_deleted)
            .collect();
        if elems.len() > 1 {
            selected_element_ids.insert(elems[0].id.clone());
        } else {
            next_editing_group_id = None;
            if let Some(last_element_in_group) = elems.first() {
                selected_element_ids.insert(last_element_in_group.id.clone());
                let editing_group_idx = last_element_in_group
                    .group_ids
                    .iter()
                    .position(|g| g == editing);
                let super_group_id = match editing_group_idx {
                    Some(idx) => last_element_in_group.group_ids.get(idx + 1),
                    None => last_element_in_group.group_ids.first(),
                };
                if let Some(super_group_id) = super_group_id {
                    let elems: Vec<&Element> =
                        get_elements_in_group(&next_elements, super_group_id)
                            .into_iter()
                            .filter(|e| !e.is_deleted)
                            .collect();
                    if elems.len() > 1 {
                        next_editing_group_id = Some(super_group_id.clone());
                        for el in elems {
                            selected_element_ids.insert(el.id.clone());
                        }
                    }
                }
            }
        }
    }

    let next_state = select_groups_for_selected_elements(
        &ElementsState {
            selected_element_ids,
            selected_group_ids: Default::default(),
            editing_group_id: next_editing_group_id,
            // `actionDeleteSelected` drops the line editor
            selected_linear_element: None,
        },
        &next_elements,
    );
    (next_elements, next_state)
}

/// `handleGroupEditingState(appState, elements)`: while editing a group,
/// select its first remaining member.
pub(crate) fn handle_group_editing_state(
    state: ElementsState,
    elements: &[Element],
) -> ElementsState {
    if let Some(editing) = state.editing_group_id() {
        let sibling = elements
            .iter()
            .find(|e| !e.is_deleted && e.group_ids.iter().any(|g| g == editing));
        if let Some(sibling) = sibling {
            return ElementsState {
                selected_element_ids: [sibling.id.clone()].into_iter().collect(),
                ..state
            };
        }
    }
    state
}

/// The binding properties an element may hold (`bindingProperties` minus
/// `boundElements`), in the order `bindableElementsVisitor` visits them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BindingProp {
    FrameId,
    ContainerId,
    StartBinding,
    EndBinding,
}

/// The id `prop` of `element` points at, if set (`bindableElementsVisitor`).
fn binding_target(element: &Element, prop: BindingProp) -> Option<String> {
    match prop {
        BindingProp::FrameId => element.frame_id.clone().filter(|f| !f.is_empty()),
        BindingProp::ContainerId => {
            if is_bound_to_container(element) {
                element.text().and_then(|t| t.container_id.clone())
            } else {
                None
            }
        }
        BindingProp::StartBinding | BindingProp::EndBinding if is_arrow_element(element) => {
            let linear = element.linear()?;
            let b = if prop == BindingProp::StartBinding {
                &linear.start_binding
            } else {
                &linear.end_binding
            };
            b.as_ref().map(|b| b.element_id.clone())
        }
        _ => None,
    }
}

fn clear_binding(element: &mut Element, prop: BindingProp) {
    match prop {
        BindingProp::FrameId => element.frame_id = None,
        BindingProp::ContainerId => {
            if let Some(t) = element.text_mut() {
                t.container_id = None;
            }
        }
        BindingProp::StartBinding => {
            if let Some(l) = element.linear_mut() {
                l.start_binding = None;
            }
        }
        BindingProp::EndBinding => {
            if let Some(l) = element.linear_mut() {
                l.end_binding = None;
            }
        }
    }
}

const BINDING_PROPS: [BindingProp; 4] = [
    BindingProp::FrameId,
    BindingProp::ContainerId,
    BindingProp::StartBinding,
    BindingProp::EndBinding,
];

/// `fixBindingsAfterDeletion(sceneElements, deletedElements)`: for each
/// deleted element (positions in `elements`), in order:
/// - `BoundElement.unbindAffected`: the non-deleted bindable elements it
///   points at (its frame, container, arrow targets) drop it from their
///   `boundElements` (always a version bump: an array update);
/// - `BindableElement.unbindAffected`: the non-deleted elements listed in
///   its `boundElements` stop pointing at it (`frameId`, `containerId`,
///   `startBinding`, `endBinding` set to `null`, one update each).
pub fn fix_bindings_after_deletion(elements: &mut [Element], deleted: &[usize], env: &mut dyn Env) {
    let map: HashMap<String, usize> = super::index_map(elements)
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v))
        .collect();

    for &d in deleted {
        let deleted_element = elements[d].clone();

        // BoundElement.unbindAffected
        for prop in BINDING_PROPS {
            let Some(target_id) = binding_target(&deleted_element, prop) else {
                continue;
            };
            let Some(&b) = map.get(&target_id) else {
                continue;
            };
            // bindable element is deleted, this is fine
            if elements[b].is_deleted {
                continue;
            }
            // boundElementsVisitor: only bindable elements are visited
            if !is_bindable_element(&elements[b], true) {
                continue;
            }
            let bound_ids: Vec<String> = elements[b]
                .bound_elements
                .iter()
                .flatten()
                .map(|x| x.id.clone())
                .collect();
            for bound_id in bound_ids {
                if bound_id == deleted_element.id {
                    mutate_with_object(&mut elements[b], env, |e| {
                        if let Some(list) = e.bound_elements.as_mut() {
                            list.retain(|x| x.id != bound_id);
                        }
                    });
                }
            }
        }

        // BindableElement.unbindAffected
        if !is_bindable_element(&deleted_element, true) {
            continue;
        }
        let bound_ids: Vec<String> = deleted_element
            .bound_elements
            .iter()
            .flatten()
            .map(|x| x.id.clone())
            .collect();
        for bound_id in bound_ids {
            let Some(&b) = map.get(&bound_id) else {
                continue;
            };
            // bound element is deleted, this is fine
            if elements[b].is_deleted {
                continue;
            }
            for prop in BINDING_PROPS {
                // making sure there is an element to be unbound
                if binding_target(&elements[b], prop).as_deref()
                    == Some(deleted_element.id.as_str())
                {
                    // `{[bindingProp]: null}` replaces a non-null value: a change
                    mutate_element(&mut elements[b], env, |e| clear_binding(e, prop));
                }
            }
        }
    }
}
