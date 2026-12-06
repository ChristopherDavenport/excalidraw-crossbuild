//! Stacking arrows above the elements they bind to. Port of
//! `packages/element/src/arrowStacking.ts`.

use super::type_checks::{
    get_bound_text_element, get_container_element, is_text_element, ElementsMap,
};
use crate::env::Env;
use crate::fractional_index::sync_invalid_indices;
use crate::model::Element;
use crate::scene::trigger_update;

/// `moveArrowAboveBindable(point, arrow, elements, elementsMap, scene,
/// hoveredElement)` (`arrowStacking.ts`): an arrow below the element its end
/// hovers (or that element's label or container) moves just above it in
/// the stacking order. Returns whether it moved.
///
/// Like `scene.replaceAllElements`, a move re-indexes the elements whose
/// fractional index became invalid and updates the scene
/// ([`trigger_update`]).
pub fn move_arrow_above_bindable(
    elements: &mut [Element],
    arrow_id: &str,
    hovered_element_id: &str,
    env: &mut dyn Env,
) -> bool {
    let map = ElementsMap::non_deleted(elements);
    let Some(hovered_element) = map.get(hovered_element_id) else {
        return false;
    };
    let bound_text_element = get_bound_text_element(hovered_element, map);
    let container_element = if is_text_element(hovered_element) {
        get_container_element(hovered_element, map)
    } else {
        None
    };
    let bindable_ids: Vec<&str> = [
        Some(hovered_element.id.as_str()),
        bound_text_element.map(|e| e.id.as_str()),
        container_element.map(|e| e.id.as_str()),
    ]
    .into_iter()
    .flatten()
    .collect();
    let bindable_idx = elements
        .iter()
        .position(|e| !e.is_deleted && bindable_ids.contains(&e.id.as_str()));
    let arrow_idx = elements
        .iter()
        .position(|e| !e.is_deleted && e.id == arrow_id);

    match (arrow_idx, bindable_idx) {
        (Some(arrow_idx), Some(bindable_idx)) if arrow_idx < bindable_idx => {
            // the arrow goes right after the bindable element
            elements[arrow_idx..=bindable_idx].rotate_left(1);
            // DEVIATION: upstream replaces the scene's elements with the
            // non-deleted ones only, dropping the deleted; they stay here.
            // DEVIATION: an index that can't be generated leaves the order to
            // the next sync (upstream throws)
            let _ = sync_invalid_indices(elements, env);
            trigger_update(env);
            true
        }
        _ => false,
    }
}
