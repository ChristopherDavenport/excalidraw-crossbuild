//! Port of `packages/element/src/duplicate.ts` (`duplicateElement`,
//! `duplicateElements`) and of the element logic of
//! `actionDuplicateSelection` (`packages/excalidraw/actions/actionDuplicateSelection.tsx`).

use std::collections::{HashMap, HashSet};

use super::app_selection::get_selection_state_for_elements;
use super::frame::bind_elements_to_frames_after_duplication;
use super::groups::{get_new_group_ids_for_duplication, get_selected_group_for_element};
use super::insert::replace_all_elements;
use super::selection::{get_selected_elements, SelectedElementsOpts};
use super::selection_tool::SelectionPointerDown;
use super::sort_elements::normalize_element_order;
use super::ElementsState;
use crate::env::Env;
use crate::fractional_index::{sync_moved_indices, OrderKeyError};
use crate::geometry::binding::update_bound_elements_in_scene;
use crate::geometry::elbow_arrow::{update_elbow_arrow_points, ElbowArrowPointsUpdates};
use crate::geometry::math::Point;
use crate::geometry::type_checks::is_bindable_element;
use crate::geometry::type_checks::{
    get_bound_text_element, get_container_element, has_bound_text_element, is_bound_to_container,
    is_elbow_arrow, is_frame_like_element, ElementsMap,
};
use crate::model::BoundElementType;
use crate::model::{Element, Field};
use crate::mutate::bump_version;
use crate::mutate::mutate_element;
use crate::scene::trigger_update;
use crate::text::TextMeasurer;

/// `DEFAULT_GRID_SIZE` (`constants.ts`); duplicates are offset by half of it.
pub const DEFAULT_GRID_SIZE: f64 = 20.0;

/// `duplicateElement(editingGroupId, groupIdMapForOperation, element,
/// randomizeSeed)`: a copy with a new id (`randomId()`), `created` and
/// `updated` set to now, and its groups below the edited one replaced by new
/// groups (shared through `group_id_map` across one operation). With
/// `randomize_seed`, also a new seed and a version bump (in that order:
/// seed, then `bumpVersion`'s nonce).
pub fn duplicate_element(
    editing_group_id: Option<&str>,
    group_id_map: &mut HashMap<String, String>,
    element: &Element,
    randomize_seed: bool,
    env: &mut dyn Env,
) -> Element {
    let mut copy = element.clone();
    copy.id = env.random_id();
    copy.updated = env.now_ms();
    copy.created = Field::Set(copy.updated);
    if randomize_seed {
        copy.seed = env.random_integer();
        bump_version(&mut copy, env, None);
    }
    copy.group_ids =
        get_new_group_ids_for_duplication(&copy.group_ids, editing_group_id, |group_id| {
            group_id_map
                .entry(group_id.to_owned())
                .or_insert_with(|| env.random_id())
                .clone()
        });
    copy
}

/// Which elements [`duplicate_elements`] copies.
#[derive(Clone, Copy, Debug)]
pub enum DuplicateKind<'a> {
    /// Every element given (programmatic duplication, paste).
    Everything {
        // TODO (upstream) remove/review this once we add frame children order
        // migration and invariant checks
        preserve_frame_children_order: bool,
    },
    /// The elements with these ids (plus the members of selected groups),
    /// each copy placed right above its original, its group or its frame
    /// (alt-drag, the duplicate action).
    InPlace {
        ids_to_duplicate: &'a [String],
        state: &'a ElementsState,
    },
}

/// `overrides({duplicateElement, origElement, origIdToDuplicateId})`,
/// applied to each duplicate without a version bump (`Object.assign`).
pub type Overrides<'a> = &'a dyn Fn(&mut Element, &Element, &HashMap<String, String>);

/// Options of [`duplicate_elements`].
#[derive(Clone, Copy, Default)]
pub struct DuplicateOptions<'a> {
    pub randomize_seed: bool,
    pub overrides: Option<Overrides<'a>>,
}

/// Result of [`duplicate_elements`].
#[derive(Clone, Debug, PartialEq)]
pub struct Duplication {
    /// The (normalized) input elements with the duplicates inserted.
    pub elements_with_duplicates: Vec<Element>,
    /// Ids of the duplicates, in the order they were made.
    pub duplicated_ids: Vec<String>,
    /// Positions of the duplicates in `elements_with_duplicates`, in the
    /// order they were made.
    pub duplicate_positions: Vec<usize>,
    pub orig_id_to_duplicate_id: HashMap<String, String>,
    pub duplicate_id_to_orig_id: HashMap<String, String>,
}

impl Duplication {
    /// `duplicatedElements`.
    pub fn duplicated_elements(&self) -> Vec<&Element> {
        self.duplicate_positions
            .iter()
            .map(|&i| &self.elements_with_duplicates[i])
            .collect()
    }

    /// The duplicates, by value, in the order they were made.
    pub fn into_duplicated_elements(self) -> Vec<Element> {
        let mut slots: Vec<Option<Element>> = self
            .elements_with_duplicates
            .into_iter()
            .map(Some)
            .collect();
        self.duplicate_positions
            .iter()
            .map(|&i| slots[i].take().expect("unique positions"))
            .collect()
    }
}

/// What `duplicateElements` tracks while copying (`processedIds`,
/// `groupIdMap`, `origElements`, the id maps).
struct CopyContext<'a> {
    editing_group_id: Option<&'a str>,
    randomize_seed: bool,
    processed_ids: HashSet<String>,
    group_id_map: HashMap<String, String>,
    duplicated_count: usize,
    orig_elements: Vec<Element>,
    orig_id_to_duplicate_id: HashMap<String, String>,
    duplicate_id_to_orig_id: HashMap<String, String>,
}

impl CopyContext<'_> {
    /// `copyElements(element | elements)`: duplicates those not processed yet.
    fn copy_elements(&mut self, to_copy: &[&Element], env: &mut dyn Env) -> Vec<Slot> {
        let mut new_elements = Vec::new();
        for &element in to_copy {
            if self.processed_ids.contains(&element.id) {
                continue;
            }
            self.processed_ids.insert(element.id.clone());
            let new_element = duplicate_element(
                self.editing_group_id,
                &mut self.group_id_map,
                element,
                self.randomize_seed,
                env,
            );
            self.processed_ids.insert(new_element.id.clone());
            self.orig_id_to_duplicate_id
                .insert(element.id.clone(), new_element.id.clone());
            self.duplicate_id_to_orig_id
                .insert(new_element.id.clone(), element.id.clone());
            self.orig_elements.push(element.clone());
            new_elements.push(Slot {
                element: new_element,
                duplicate: Some(self.duplicated_count),
            });
            self.duplicated_count += 1;
        }
        new_elements
    }
}

/// An element of `elementsWithDuplicates`: an input element, or the
/// duplicate made `n`-th.
struct Slot {
    element: Element,
    duplicate: Option<usize>,
}

/// `duplicateElements(opts)`: copies elements together with what belongs
/// to them (groups, frame children, bound text) and fixes the copies'
/// references: bound elements, `containerId` and arrow bindings point at the
/// copies (or are dropped when their target was not copied), and frame
/// membership follows the frame's copy ([`bind_elements_to_frames_after_duplication`]).
///
/// The input is first normalized (`normalizeElementOrder`: groups made
/// contiguous, bound text after its container), so
/// `elements_with_duplicates` may also reorder existing elements. Indices
/// are not touched; callers sync them.
///
/// Duplicated elbow arrows are routed again among the duplicates once their
/// bindings are remapped.
pub fn duplicate_elements(
    elements: &[Element],
    kind: DuplicateKind<'_>,
    opts: &DuplicateOptions<'_>,
    env: &mut dyn Env,
) -> Duplication {
    let empty_state = ElementsState::default();
    let state = match kind {
        DuplicateKind::InPlace { state, .. } => state,
        DuplicateKind::Everything { .. } => &empty_state,
    };
    let editing_group_id = state.editing_group_id();
    let preserve_frame_children_order = matches!(
        kind,
        DuplicateKind::Everything {
            preserve_frame_children_order: true
        }
    );

    let mut ids_to_duplicate: HashSet<String> = match kind {
        DuplicateKind::InPlace {
            ids_to_duplicate, ..
        } => ids_to_duplicate.iter().cloned().collect(),
        DuplicateKind::Everything { .. } => elements.iter().map(|e| e.id.clone()).collect(),
    };
    // For sanity
    if let DuplicateKind::InPlace { state, .. } = kind {
        // `Object.keys(selectedGroupIds)`: deselected (false) groups included
        for group_id in state.selected_group_ids.keys() {
            for el in elements.iter().filter(|e| e.group_ids.contains(group_id)) {
                ids_to_duplicate.insert(el.id.clone());
            }
        }
    }

    let elements_map = ElementsMap::new(elements);
    let order = normalize_element_order(elements);
    let normalized: Vec<&Element> = order.iter().map(|&i| &elements[i]).collect();

    let mut elements_with_duplicates: Vec<Slot> = normalized
        .iter()
        .map(|e| Slot {
            element: (*e).clone(),
            duplicate: None,
        })
        .collect();

    let mut ctx = CopyContext {
        editing_group_id,
        randomize_seed: opts.randomize_seed,
        processed_ids: HashSet::new(),
        group_id_map: HashMap::new(),
        duplicated_count: 0,
        orig_elements: Vec::new(),
        orig_id_to_duplicate_id: HashMap::new(),
        duplicate_id_to_orig_id: HashMap::new(),
    };

    // Helper to position cloned elements in the Z-order the product needs it
    let insert_before_or_after_index = |list: &mut Vec<Slot>, index: isize, new: Vec<Slot>| {
        if index > list.len() as isize - 1 {
            list.extend(new);
            return;
        }
        let at = (index + 1) as usize;
        let tail = list.split_off(at);
        list.extend(new);
        list.extend(tail);
    };
    let find_last_index = |list: &[Slot], pred: &dyn Fn(&Element) -> bool| -> isize {
        list.iter()
            .rposition(|s| pred(&s.element))
            .map_or(-1, |i| i as isize)
    };

    let frame_ids_to_duplicate: HashSet<&str> = normalized
        .iter()
        .filter(|e| ids_to_duplicate.contains(&e.id) && is_frame_like_element(e))
        .map(|e| e.id.as_str())
        .collect();

    for &element in &normalized {
        if ctx.processed_ids.contains(&element.id) || !ids_to_duplicate.contains(&element.id) {
            continue;
        }

        // groups
        if let Some(group_id) = get_selected_group_for_element(state, element) {
            let group_elements: Vec<&Element> = get_elements_in_group_refs(&normalized, group_id)
                .into_iter()
                .flat_map(|e| {
                    if is_frame_like_element(e) && !preserve_frame_children_order {
                        let mut v = frame_children_refs(&normalized, &e.id);
                        v.push(e);
                        v
                    } else {
                        vec![e]
                    }
                })
                .collect();
            let target_index = find_last_index(&elements_with_duplicates, &|el| {
                el.group_ids.iter().any(|g| g == group_id)
            });
            let copies = ctx.copy_elements(&group_elements, env);
            insert_before_or_after_index(&mut elements_with_duplicates, target_index, copies);
            continue;
        }

        // frame duplication
        if !preserve_frame_children_order
            && element
                .frame_id
                .as_deref()
                .is_some_and(|f| !f.is_empty() && frame_ids_to_duplicate.contains(f))
        {
            continue;
        }

        if is_frame_like_element(element) {
            let frame_id = element.id.as_str();
            if preserve_frame_children_order {
                let target_index =
                    find_last_index(&elements_with_duplicates, &|el| el.id == frame_id);
                let copies = ctx.copy_elements(&[element], env);
                insert_before_or_after_index(&mut elements_with_duplicates, target_index, copies);
                continue;
            }
            let mut to_copy = frame_children_refs(&normalized, frame_id);
            to_copy.push(element);
            let target_index = find_last_index(&elements_with_duplicates, &|el| {
                el.frame_id.as_deref() == Some(frame_id) || el.id == frame_id
            });
            let copies = ctx.copy_elements(&to_copy, env);
            insert_before_or_after_index(&mut elements_with_duplicates, target_index, copies);
            continue;
        }

        // text container
        if has_bound_text_element(element) {
            let bound_text = get_bound_text_element(element, elements_map);
            let target_index = find_last_index(&elements_with_duplicates, &|el| {
                el.id == element.id
                    || el
                        .text()
                        .is_some_and(|t| t.container_id.as_deref() == Some(element.id.as_str()))
            });
            let copies = match bound_text {
                Some(text) => ctx.copy_elements(&[element, text], env),
                None => ctx.copy_elements(&[element], env),
            };
            insert_before_or_after_index(&mut elements_with_duplicates, target_index, copies);
            continue;
        }

        if is_bound_to_container(element) {
            let container = get_container_element(element, elements_map);
            let container_id = container.map(|c| c.id.as_str());
            let target_index = find_last_index(&elements_with_duplicates, &|el| {
                el.id == element.id || Some(el.id.as_str()) == container_id
            });
            let copies = match container {
                Some(container) => ctx.copy_elements(&[container, element], env),
                None => ctx.copy_elements(&[element], env),
            };
            insert_before_or_after_index(&mut elements_with_duplicates, target_index, copies);
            continue;
        }

        // default duplication (regular elements)
        let target_index = find_last_index(&elements_with_duplicates, &|el| el.id == element.id);
        let copies = ctx.copy_elements(&[element], env);
        insert_before_or_after_index(&mut elements_with_duplicates, target_index, copies);
    }
    let CopyContext {
        duplicated_count,
        orig_elements,
        orig_id_to_duplicate_id,
        duplicate_id_to_orig_id,
        ..
    } = ctx;

    // positions of the duplicates, in the order they were made
    let mut duplicate_positions = vec![0usize; duplicated_count];
    for (i, slot) in elements_with_duplicates.iter().enumerate() {
        if let Some(n) = slot.duplicate {
            duplicate_positions[n] = i;
        }
    }
    let mut next: Vec<Element> = elements_with_duplicates
        .into_iter()
        .map(|s| s.element)
        .collect();

    for &i in &duplicate_positions {
        fix_duplicated_bindings_after_duplication(&mut next[i], &orig_id_to_duplicate_id);
        if is_elbow_arrow(&next[i]) {
            // routed among the duplicates (`duplicateElementsMap`), as they are
            // at this point
            let duplicates: Vec<Element> = duplicate_positions
                .iter()
                .map(|&j| next[j].clone())
                .collect();
            let points = next[i].points().unwrap_or(&[]);
            if let (Some(&first), Some(&last)) = (points.first(), points.last()) {
                let update = update_elbow_arrow_points(
                    &next[i],
                    ElementsMap::new(&duplicates),
                    &ElbowArrowPointsUpdates {
                        points: Some(vec![first, last]),
                        ..Default::default()
                    },
                );
                // `Object.assign`: no version bump
                update.assign_to(&mut next[i]);
            }
        }
    }

    bind_elements_to_frames_after_duplication(
        &mut next,
        &orig_elements,
        &orig_id_to_duplicate_id,
        env,
    );

    if let Some(overrides) = opts.overrides {
        let orig_by_id: HashMap<&str, &Element> =
            orig_elements.iter().map(|e| (e.id.as_str(), e)).collect();
        for &i in &duplicate_positions {
            let orig = duplicate_id_to_orig_id
                .get(&next[i].id)
                .and_then(|id| orig_by_id.get(id.as_str()));
            if let Some(orig) = orig {
                overrides(&mut next[i], orig, &orig_id_to_duplicate_id);
            }
        }
    }

    Duplication {
        duplicated_ids: duplicate_positions
            .iter()
            .map(|&i| next[i].id.clone())
            .collect(),
        elements_with_duplicates: next,
        duplicate_positions,
        orig_id_to_duplicate_id,
        duplicate_id_to_orig_id,
    }
}

fn get_elements_in_group_refs<'a>(elements: &[&'a Element], group_id: &str) -> Vec<&'a Element> {
    elements
        .iter()
        .copied()
        .filter(|e| e.group_ids.iter().any(|g| g == group_id))
        .collect()
}

fn frame_children_refs<'a>(elements: &[&'a Element], frame_id: &str) -> Vec<&'a Element> {
    elements
        .iter()
        .copied()
        .filter(|e| e.frame_id.as_deref() == Some(frame_id))
        .collect()
}

/// The per-element part of `fixDuplicatedBindingsAfterDuplication`
/// (`binding.ts`): points `boundElements`, `containerId` and arrow bindings
/// of a duplicate at the other duplicates, dropping references to elements
/// that were not duplicated. No version bump (`Object.assign`).
fn fix_duplicated_bindings_after_duplication(
    duplicate: &mut Element,
    orig_id_to_duplicate_id: &HashMap<String, String>,
) {
    if let Some(bound) = duplicate.bound_elements.as_mut() {
        *bound = bound
            .iter()
            .filter_map(|b| {
                orig_id_to_duplicate_id
                    .get(&b.id)
                    .map(|new_id| crate::model::BoundElement {
                        id: new_id.clone(),
                        kind: b.kind.clone(),
                    })
            })
            .collect();
    }
    if let Some(t) = duplicate.text_mut() {
        if let Some(container_id) = t.container_id.as_deref().filter(|c| !c.is_empty()) {
            t.container_id = orig_id_to_duplicate_id.get(container_id).cloned();
        }
    }
    if let Some(linear) = duplicate.linear_mut() {
        for binding in [&mut linear.end_binding, &mut linear.start_binding] {
            if let Some(b) = binding.as_mut() {
                match orig_id_to_duplicate_id.get(&b.element_id) {
                    Some(new_id) => b.element_id = new_id.clone(),
                    None => *binding = None,
                }
            }
        }
    }
}

/// Result of [`action_duplicate_selection`].
#[derive(Clone, Debug, PartialEq)]
pub struct DuplicateSelectionResult {
    /// Ids of the duplicates, in the order they were made.
    pub duplicated_ids: Vec<String>,
    /// Original id -> id of its duplicate.
    pub orig_id_to_duplicate_id: HashMap<String, String>,
}

/// `actionDuplicateSelection.perform` (Ctrl/Cmd+D): duplicates the selected
/// elements (with their bound text and frame children, and whole selected
/// groups) right above their originals, offset by `DEFAULT_GRID_SIZE / 2`,
/// with new seeds; a duplicate in a frame whose frame is not duplicated stays
/// in that frame. Then syncs the duplicates' indices and commits.
///
/// Not ported (UI): duplicating points of a line being edited, the host's
/// `props.onDuplicate`, font loading.
/// DEVIATION: the app advances list markers of duplicated texts (`1.` ->
/// `2.`) afterwards as a separate undo step (`advanceDuplicatedListMarkers`);
/// that is not ported.
pub fn action_duplicate_selection(
    elements: &mut Vec<Element>,
    state: &ElementsState,
    env: &mut dyn Env,
) -> Result<DuplicateSelectionResult, OrderKeyError> {
    let selected: Vec<String> = get_selected_elements(
        elements,
        &state.selected_element_ids,
        SelectedElementsOpts {
            include_bound_text_element: true,
            include_elements_in_frames: true,
        },
    )
    .into_iter()
    .map(|i| elements[i].id.clone())
    .collect();

    let overrides = |duplicate: &mut Element,
                     orig: &Element,
                     orig_id_to_duplicate_id: &HashMap<String, String>| {
        let duplicate_frame_id = orig
            .frame_id
            .as_deref()
            .filter(|f| !f.is_empty())
            .and_then(|f| orig_id_to_duplicate_id.get(f).cloned());
        duplicate.x = orig.x + DEFAULT_GRID_SIZE / 2.0;
        duplicate.y = orig.y + DEFAULT_GRID_SIZE / 2.0;
        duplicate.frame_id = duplicate_frame_id.or_else(|| orig.frame_id.clone());
    };

    let duplication = duplicate_elements(
        elements,
        DuplicateKind::InPlace {
            ids_to_duplicate: &selected,
            state,
        },
        &DuplicateOptions {
            randomize_seed: true,
            overrides: Some(&overrides),
        },
        env,
    );

    let Duplication {
        mut elements_with_duplicates,
        duplicated_ids,
        orig_id_to_duplicate_id,
        ..
    } = duplication;
    let moved: HashSet<String> = duplicated_ids.iter().cloned().collect();
    sync_moved_indices(&mut elements_with_duplicates, &moved, env)?;
    *elements = elements_with_duplicates;
    replace_all_elements(elements, env)?;

    Ok(DuplicateSelectionResult {
        duplicated_ids,
        orig_id_to_duplicate_id,
    })
}

/// `AppDuplicate.duplicateDraggedSelection(pointerDownState, event)`
/// (`components/App.duplicate.ts`), called by
/// `AppSelectionTool.handleSelectionDragOnPointerMove` on the first drag
/// move with Alt held, right after the selection was dragged: duplicates
/// the dragged selection in place (with bound text, frame children and
/// whole selected groups; arrows between duplicated elements bind to the
/// copies), puts the originals back where the drag started and goes on
/// dragging the copies, which become the selection. The drag origin moves
/// to `pointer`, and `originals` (`pointerDownState.originalElements`)
/// gets the copies as they are now.
///
/// Releasing Alt later doesn't undo the duplication: upstream only checks
/// `hit.hasBeenDuplicated` on later moves.
///
/// Not ported (UI): the host's `props.onDuplicate` (never vetoes here),
/// font loading, the snapping caches.
/// DEVIATION: duplicated list markers are not advanced
/// (`advanceDuplicatedListMarkers`), and the duplicated text being edited
/// (`hit.editedTextId`) is not tracked.
pub fn duplicate_dragged_selection(
    elements: &mut Vec<Element>,
    state: &mut ElementsState,
    pointer_down: &mut SelectionPointerDown,
    originals: &mut Vec<Element>,
    pointer: Point,
    m: &dyn TextMeasurer,
    env: &mut dyn Env,
) -> Result<(), OrderKeyError> {
    pointer_down.has_been_duplicated = true;

    let mut selected: Vec<String> = get_selected_elements(
        elements,
        &state.selected_element_ids,
        SelectedElementsOpts {
            include_bound_text_element: true,
            include_elements_in_frames: true,
        },
    )
    .into_iter()
    .map(|i| elements[i].id.clone())
    .collect();
    if let Some(hit) = &pointer_down.hit_element {
        // hit element may not end up being selected if we're alt-dragging
        // a common bounding box over the hit element
        if pointer_down.was_added_to_selection && !selected.contains(&hit.id) {
            selected.push(hit.id.clone());
        }
    }
    let ids_to_duplicate: HashSet<&str> = selected.iter().map(String::as_str).collect();

    // reset to the original element's frameId (unless we've duplicated
    // alongside a frame in which case we need to keep the duplicate frame's
    // id) so that the element frame membership is refreshed on pointerup
    let overrides = |duplicate: &mut Element, orig: &Element, _: &HashMap<String, String>| {
        if duplicate.frame_id.is_none() {
            duplicate.frame_id = orig.frame_id.clone();
        }
    };
    let duplication = duplicate_elements(
        elements,
        DuplicateKind::InPlace {
            ids_to_duplicate: &selected,
            state,
        },
        &DuplicateOptions {
            randomize_seed: true,
            overrides: Some(&overrides),
        },
        env,
    );
    let Duplication {
        mut elements_with_duplicates,
        duplicated_ids,
        orig_id_to_duplicate_id,
        ..
    } = duplication;
    // the overrides' `seed: randomInteger()`: `duplicateElements` applies
    // overrides last, per duplicate in order, so drawing here keeps
    // upstream's random sequence (`Object.assign`: no version bump)
    for id in &duplicated_ids {
        if let Some(d) = elements_with_duplicates.iter_mut().find(|e| &e.id == id) {
            d.seed = env.random_integer();
        }
    }

    // the originals go back to where the drag started
    {
        let original_map = ElementsMap::new(originals);
        for element in elements_with_duplicates.iter_mut() {
            if !ids_to_duplicate.contains(element.id.as_str()) {
                continue;
            }
            if let Some(orig) = original_map.get(&element.id) {
                let (x, y) = (orig.x, orig.y);
                mutate_element(element, env, |e| {
                    e.x = x;
                    e.y = y;
                });
            }
        }
    }

    let moved: HashSet<String> = duplicated_ids.iter().cloned().collect();
    sync_moved_indices(&mut elements_with_duplicates, &moved, env)?;

    // swap hit element with the duplicated one
    if let Some(hit) = &pointer_down.hit_element {
        pointer_down.hit_element = orig_id_to_duplicate_id
            .get(&hit.id)
            .and_then(|id| elements_with_duplicates.iter().find(|e| &e.id == id))
            .cloned();
    }
    // swap hit elements with the duplicated ones
    pointer_down.all_hit_elements = pointer_down
        .all_hit_elements
        .iter()
        .filter_map(|id| orig_id_to_duplicate_id.get(id).cloned())
        .collect();
    // update drag origin to the position at which we started the
    // duplication so that the drag offset is correct
    pointer_down.origin = pointer;

    // switch selected elements to the duplicated ones
    {
        let duplicates: Vec<&Element> = elements_with_duplicates
            .iter()
            .filter(|e| moved.contains(&e.id))
            .collect();
        let non_deleted: Vec<Element> = elements_with_duplicates
            .iter()
            .filter(|e| !e.is_deleted)
            .cloned()
            .collect();
        *state = get_selection_state_for_elements(&duplicates, &non_deleted, state, false);
    }

    *elements = elements_with_duplicates;
    replace_all_elements(elements, env)?;
    // `scene.replaceAllElements` (App.duplicate.ts, in
    // `duplicateDraggedSelection`) updates the scene: `Scene.triggerUpdate`'s draw
    trigger_update(env);

    originals.extend(elements.iter().filter(|e| moved.contains(&e.id)).cloned());

    for id in &selected {
        let rebind = ElementsMap::non_deleted(elements).get(id).is_some_and(|e| {
            is_bindable_element(e, true)
                && e.bound_elements
                    .iter()
                    .flatten()
                    .any(|b| b.kind == BoundElementType::Arrow)
        });
        if rebind {
            // `scene.mutateElement` in `updateBoundArrow` updates the scene
            update_bound_elements_in_scene(elements, id, None, true, m, env);
        }
    }
    Ok(())
}
