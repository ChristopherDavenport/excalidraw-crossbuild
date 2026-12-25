//! Moving selected elements. Port of `dragSelectedElements` and its helpers
//! from `packages/element/src/dragElements.ts`.

use std::collections::HashSet;

use super::binding::{
    get_frame_arrow_ids_to_reattach, get_simultaneously_updated_element_ids, move_frame_arrows,
    unbind_binding_element_in_scene, update_bound_elements_in_scene, StartOrEnd,
};
use super::bounds::{get_common_bounds, get_grid_point, Bounds};
use super::math::Point;
use super::type_checks::{
    get_bound_text_element_id, is_arrow_element, is_elbow_arrow, is_frame_like_element, ElementsMap,
};
use crate::env::Env;
use crate::model::Element;
use crate::mutate::mutate_element;
use crate::rough::jsmath;
use crate::scene::trigger_update;
use crate::text::TextMeasurer;

/// `DRAGGING_THRESHOLD` (`common/src/constants.ts`), in px.
pub const DRAGGING_THRESHOLD: f64 = 10.0;

/// `scene.getSelectedElements({ selectedElementIds })` (`selection.ts`):
/// the ids of the non-deleted elements in `ids`, in scene order.
pub fn get_selected_element_ids(elements: &[Element], ids: &[&str]) -> Vec<String> {
    let wanted: HashSet<&str> = ids.iter().copied().collect();
    let mut seen = HashSet::new();
    elements
        .iter()
        .filter(|e| !e.is_deleted && wanted.contains(e.id.as_str()))
        .filter(|e| seen.insert(e.id.clone()))
        .map(|e| e.id.clone())
        .collect()
}

/// `dragSelectedElements(pointerDownState, selectedElements, offset, scene,
/// snapOffset, gridSize)` (`dragElements.ts`): moves the selected elements
/// (and the children of selected frames, and the labels of moved
/// containers) by `offset` from where they were in `original_elements`,
/// then:
/// - puts the ends of arrows bound to the moved shapes back on them;
/// - unbinds the ends of moved arrows whose targets don't move with them
///   (only once the drag exceeds [`DRAGGING_THRESHOLD`] when the arrow is
///   moved on its own);
/// - moves arrows inside moved frames that are bound to elements outside
///   the move last, keeping their bindings.
///
/// `selected_ids` are the selected elements in scene order (see
/// [`get_selected_element_ids`]); `original_elements` are copies of the
/// elements as they were when the drag started (the pointer-down state).
#[allow(clippy::too_many_arguments)]
pub fn drag_selected_elements(
    elements: &mut [Element],
    original_elements: &[Element],
    selected_ids: &[String],
    offset: Point,
    snap_offset: Point,
    grid_size: Option<f64>,
    m: &dyn TextMeasurer,
    env: &mut dyn Env,
) {
    drag_selected_elements_in_scene(
        elements,
        original_elements,
        selected_ids,
        offset,
        snap_offset,
        grid_size,
        false,
        m,
        env,
    );
}

/// [`drag_selected_elements`] on the editor's scene: with
/// `inform_mutation`, each element changed updates the scene
/// ([`trigger_update`]), as `scene.mutateElement` does (the editor's
/// `updateElementCoords`, `dragElements.ts`, and the bound arrows'
/// `updateBoundArrow`, `binding.ts`).
#[allow(clippy::too_many_arguments)]
pub fn drag_selected_elements_in_scene(
    elements: &mut [Element],
    original_elements: &[Element],
    selected_ids: &[String],
    offset: Point,
    snap_offset: Point,
    grid_size: Option<f64>,
    inform_mutation: bool,
    m: &dyn TextMeasurer,
    env: &mut dyn Env,
) {
    let original_map = ElementsMap::new(original_elements);
    let selected: Vec<&Element> = {
        let map = ElementsMap::non_deleted(elements);
        selected_ids.iter().filter_map(|id| map.get(id)).collect()
    };

    if selected.len() == 1 && is_elbow_arrow(selected[0]) {
        let l = selected[0].linear();
        if l.is_some_and(|l| l.start_binding.is_some() || l.end_binding.is_some()) {
            return;
        }
    }

    let selected_elements: Vec<&Element> = selected
        .iter()
        .copied()
        .filter(|element| {
            if is_elbow_arrow(element) {
                if let Some(l) = element.linear() {
                    if let (Some(s), Some(e)) = (&l.start_binding, &l.end_binding) {
                        let has = |id: &str| selected.iter().any(|el| el.id == id);
                        return has(&s.element_id) && has(&e.element_id);
                    }
                }
            }
            true
        })
        .collect();

    // a frame and its children selected at the same time (shouldn't
    // happen) still move once
    let mut elements_to_update: Vec<String> = Vec::new();
    let mut in_update = HashSet::new();
    for e in &selected_elements {
        if in_update.insert(e.id.clone()) {
            elements_to_update.push(e.id.clone());
        }
    }
    let frames: Vec<&str> = selected_elements
        .iter()
        .filter(|e| is_frame_like_element(e))
        .map(|f| f.id.as_str())
        .collect();
    if !frames.is_empty() {
        for element in elements.iter().filter(|e| !e.is_deleted) {
            if element
                .frame_id
                .as_deref()
                .is_some_and(|f| frames.contains(&f))
                && in_update.insert(element.id.clone())
            {
                elements_to_update.push(element.id.clone());
            }
        }
    }

    let mut orig_elements: Vec<Element> = Vec::with_capacity(elements_to_update.len());
    for id in &elements_to_update {
        // if the original element is missing (e.g. duplicated during the
        // drag), do nothing
        let Some(orig) = original_map.get(id) else {
            return;
        };
        orig_elements.push(orig.clone());
    }

    let adjusted_offset = calculate_offset(
        get_common_bounds(&orig_elements, None),
        offset,
        snap_offset,
        grid_size,
    );

    let (elements_to_update_ids, frame_arrow_ids) = {
        let map = ElementsMap::non_deleted(elements);
        let current: Vec<&Element> = elements_to_update
            .iter()
            .filter_map(|id| map.get(id))
            .collect();
        let ids = get_simultaneously_updated_element_ids(current.iter().copied());
        let frame_arrows = get_frame_arrow_ids_to_reattach(current.iter().copied());
        // in the order of the moved elements
        let ordered: Vec<String> = elements_to_update
            .iter()
            .filter(|id| frame_arrows.contains(*id))
            .cloned()
            .collect();
        (ids, ordered)
    };
    let update_count = elements_to_update.len();

    for id in &elements_to_update {
        if frame_arrow_ids.contains(id) {
            // moved with their frame once the rest has (below)
            continue;
        }
        let Some(index) = ElementsMap::non_deleted(elements).index_of(id) else {
            continue;
        };
        if !is_arrow_element(&elements[index]) {
            update_element_coords(
                elements,
                original_map,
                index,
                adjusted_offset,
                inform_mutation,
                env,
            );

            // arrow labels are positioned when rendering
            let text_index = {
                let map = ElementsMap::non_deleted(elements);
                get_bound_text_element_id(&elements[index]).and_then(|t| map.index_of(t))
            };
            if let Some(ti) = text_index {
                update_element_coords(
                    elements,
                    original_map,
                    ti,
                    adjusted_offset,
                    inform_mutation,
                    env,
                );
            }
            update_bound_elements_in_scene(
                elements,
                id,
                Some(&elements_to_update_ids),
                inform_mutation,
                m,
                env,
            );
        } else {
            let (has_start, has_end) = elements[index].linear().map_or((false, false), |l| {
                (l.start_binding.is_some(), l.end_binding.is_some())
            });
            // a little initial drag before a lone bound arrow moves, so that
            // selecting it doesn't unbind it
            if update_count > 1
                || jsmath::max(adjusted_offset[0].abs(), adjusted_offset[1].abs())
                    > DRAGGING_THRESHOLD
                || (!has_start && !has_end)
            {
                update_element_coords(
                    elements,
                    original_map,
                    index,
                    adjusted_offset,
                    inform_mutation,
                    env,
                );

                let (should_unbind_start, should_unbind_end) = {
                    let l = elements[index].linear();
                    let start = l.and_then(|l| l.start_binding.as_ref());
                    let end = l.and_then(|l| l.end_binding.as_ref());
                    (
                        start.map_or(true, |b| !elements_to_update_ids.contains(&b.element_id)),
                        end.map_or(true, |b| !elements_to_update_ids.contains(&b.element_id)),
                    )
                };
                // moving a bound arrow unbinds it, otherwise its ends would
                // jump back onto the shapes
                if should_unbind_start {
                    unbind_binding_element_in_scene(
                        elements,
                        id,
                        StartOrEnd::Start,
                        inform_mutation,
                        env,
                    );
                }
                if should_unbind_end {
                    unbind_binding_element_in_scene(
                        elements,
                        id,
                        StartOrEnd::End,
                        inform_mutation,
                        env,
                    );
                }
            }
        }
    }

    move_frame_arrows(
        elements,
        &frame_arrow_ids,
        adjusted_offset,
        Some(original_map),
        m,
        env,
    );
}

/// `calculateOffset(commonBounds, dragOffset, snapOffset, gridSize)`
/// (`dragElements.ts`): the offset that puts the bounds' top-left corner on
/// the grid (on axes without a snap offset). Computed as
/// `(x + dx) - x`, as upstream, so it can differ from `dx` in the last bit.
fn calculate_offset(
    common_bounds: Bounds,
    drag_offset: Point,
    snap_offset: Point,
    grid_size: Option<f64>,
) -> Point {
    let [x, y, _, _] = common_bounds;
    let mut next_x = x + drag_offset[0] + snap_offset[0];
    let mut next_y = y + drag_offset[1] + snap_offset[1];

    if snap_offset[0] == 0.0 || snap_offset[1] == 0.0 {
        let [next_grid_x, next_grid_y] =
            get_grid_point(x + drag_offset[0], y + drag_offset[1], grid_size);
        if snap_offset[0] == 0.0 {
            next_x = next_grid_x;
        }
        if snap_offset[1] == 0.0 {
            next_y = next_grid_y;
        }
    }
    [next_x - x, next_y - y]
}

/// `updateElementCoords(pointerDownState, element, scene, dragOffset)`
/// (`dragElements.ts`): `x`/`y` = original position + offset.
fn update_element_coords(
    elements: &mut [Element],
    original_elements: ElementsMap<'_>,
    index: usize,
    drag_offset: Point,
    inform_mutation: bool,
    env: &mut dyn Env,
) {
    let element = &elements[index];
    let original = original_elements.get(&element.id).unwrap_or(element);
    let next_x = original.x + drag_offset[0];
    let next_y = original.y + drag_offset[1];
    let changed = mutate_element(&mut elements[index], env, |e| {
        e.x = next_x;
        e.y = next_y;
    });
    // `scene.mutateElement` (dragElements.ts `updateElementCoords`) updates
    // the scene when the element changed: `Scene.triggerUpdate`'s draw
    if changed && inform_mutation {
        trigger_update(env);
    }
}

/// `getDragOffsetXY(selectedElements, x, y)` (`dragElements.ts`).
pub fn get_drag_offset_xy(selected_elements: &[Element], x: f64, y: f64) -> Point {
    let [x1, y1, _, _] = get_common_bounds(selected_elements, None);
    [x - x1, y - y1]
}
