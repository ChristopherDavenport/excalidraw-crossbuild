//! Rotation. Port of `rotateSingleElement` and `rotateMultipleElements`
//! (`packages/element/src/resizeElements.ts`).

use std::collections::HashSet;
use std::f64::consts::PI;

use crate::env::Env;
use crate::geometry::binding::get_arrow_local_fixed_points;
use crate::geometry::math::{normalize_radians, point_rotate_rads, Point};
use crate::geometry::type_checks::{
    get_bound_text_element, get_bound_text_element_id, is_arrow_element, is_elbow_arrow,
    is_frame_like_element, ElementsMap,
};
use crate::geometry::{
    get_element_absolute_coords, unbind_binding_element, update_bound_elements, StartOrEnd,
};
use crate::model::Element;
use crate::mutate::mutate_element;
use crate::text::{compute_bound_text_position, TextMeasurer};

use super::js::atan2;
use super::update::{mutate_in_scene, Updates};

/// `SHIFT_LOCKING_ANGLE` (`common/src/constants.ts`): the step of a
/// rotation with Shift held.
pub const SHIFT_LOCKING_ANGLE: f64 = PI / 12.0;

fn binding_target(element: &Element, start_or_end: StartOrEnd) -> Option<String> {
    let l = element.linear()?;
    match start_or_end {
        StartOrEnd::Start => l.start_binding.as_ref(),
        StartOrEnd::End => l.end_binding.as_ref(),
    }
    .map(|b| b.element_id.clone())
}

/// `rotateSingleElement(element, scene, pointerX, pointerY,
/// shouldRotateWithDiscreteAngle)` (`resizeElements.ts`): turns the element
/// so that its top points at the pointer (frames don't rotate). A rotated
/// arrow is unbound at both ends; a bound label turns with its container.
///
/// Callers then run `updateBoundElements` (see
/// [`super::resize::transform_elements`]).
pub fn rotate_single_element(
    elements: &mut [Element],
    element_id: &str,
    pointer: Point,
    should_rotate_with_discrete_angle: bool,
    env: &mut dyn Env,
) {
    let map = ElementsMap::non_deleted(elements);
    let Some(ei) = map.index_of(element_id) else {
        return;
    };
    let element = &elements[ei];
    let [x1, y1, x2, y2, _, _] = get_element_absolute_coords(element, map, false);
    let cx = (x1 + x2) / 2.0;
    let cy = (y1 + y2) / 2.0;
    let angle = if is_frame_like_element(element) {
        0.0
    } else {
        let mut angle = (5.0 * PI) / 2.0 + atan2(pointer[1] - cy, pointer[0] - cx);
        if should_rotate_with_discrete_angle {
            angle += SHIFT_LOCKING_ANGLE / 2.0;
            angle -= angle % SHIFT_LOCKING_ANGLE;
        }
        normalize_radians(angle)
    };
    let bound_text_element_id = get_bound_text_element_id(element).map(str::to_owned);
    let is_arrow = is_arrow_element(element);

    if is_arrow {
        if binding_target(&elements[ei], StartOrEnd::Start).is_some() {
            unbind_binding_element(elements, element_id, StartOrEnd::Start, env);
        }
        if binding_target(&elements[ei], StartOrEnd::End).is_some() {
            unbind_binding_element(elements, element_id, StartOrEnd::End, env);
        }
    }

    mutate_element(&mut elements[ei], env, |e| e.angle = angle);

    if let Some(text_id) = bound_text_element_id {
        // `scene.getElement`: deleted elements included
        let Some(ti) = ElementsMap::new(elements).index_of(&text_id) else {
            return;
        };
        if !is_arrow {
            let (x, y) = compute_bound_text_position(&elements[ei], &elements[ti], elements);
            mutate_element(&mut elements[ti], env, |t| {
                t.angle = angle;
                t.x = x;
                t.y = y;
            });
        }
    }
}

/// `rotateMultipleElements(originalElements, elements, scene, pointerX,
/// pointerY, shouldRotateWithDiscreteAngle, centerX, centerY)`
/// (`resizeElements.ts`): turns the selection about `center` (the center of
/// its bounds at pointer down). Arrows bound to elements outside the
/// selection are unbound at that end. Elbow arrows are not turned but routed
/// again between their (turned) bound ends.
#[allow(clippy::too_many_arguments)]
pub fn rotate_multiple_elements(
    elements: &mut [Element],
    original_elements: &[Element],
    selected_ids: &[String],
    pointer: Point,
    should_rotate_with_discrete_angle: bool,
    center: Point,
    m: &dyn TextMeasurer,
    env: &mut dyn Env,
) {
    let [center_x, center_y] = center;
    let mut center_angle = (5.0 * PI) / 2.0 + atan2(pointer[1] - center_y, pointer[0] - center_x);
    if should_rotate_with_discrete_angle {
        center_angle += SHIFT_LOCKING_ANGLE / 2.0;
        center_angle -= center_angle % SHIFT_LOCKING_ANGLE;
    }

    let rotated: HashSet<String> = selected_ids.iter().cloned().collect();
    let original_elements_map = ElementsMap::new(original_elements);

    for id in selected_ids {
        let map = ElementsMap::non_deleted(elements);
        let Some(ei) = map.index_of(id) else { continue };
        let element = &elements[ei];
        if is_frame_like_element(element) {
            continue;
        }
        let [x1, y1, x2, y2, _, _] = get_element_absolute_coords(element, map, false);
        let cx = (x1 + x2) / 2.0;
        let cy = (y1 + y2) / 2.0;
        let orig_angle = original_elements_map
            .get(id)
            .map_or(element.angle, |o| o.angle);
        let [rotated_cx, rotated_cy] = point_rotate_rads(
            [cx, cy],
            [center_x, center_y],
            center_angle + orig_angle - element.angle,
        );

        let x = element.x + (rotated_cx - cx);
        let y = element.y + (rotated_cy - cy);
        let angle = normalize_radians(center_angle + orig_angle);
        if is_elbow_arrow(element) {
            // Needed to re-route the arrow
            let points = get_arrow_local_fixed_points(element, map);
            mutate_in_scene(elements, ei, env, &Updates::new().points("points", &points));
        } else {
            mutate_element(&mut elements[ei], env, |e| {
                e.x = x;
                e.y = y;
                e.angle = angle;
            });
        }

        update_bound_elements(elements, id, Some(&rotated), m, env);

        let Some(ei) = ElementsMap::non_deleted(elements).index_of(id) else {
            continue;
        };
        if is_arrow_element(&elements[ei]) {
            if let Some(target) = binding_target(&elements[ei], StartOrEnd::Start) {
                if !rotated.contains(&target) {
                    unbind_binding_element(elements, id, StartOrEnd::Start, env);
                }
            }
            if let Some(target) = binding_target(&elements[ei], StartOrEnd::End) {
                if !rotated.contains(&target) {
                    unbind_binding_element(elements, id, StartOrEnd::End, env);
                }
            }
        }

        let map = ElementsMap::non_deleted(elements);
        let Some(ei) = map.index_of(id) else { continue };
        let bound_text =
            get_bound_text_element(&elements[ei], map).and_then(|t| map.index_of(&t.id));
        if let Some(ti) = bound_text {
            if !is_arrow_element(&elements[ei]) {
                let (x, y) = compute_bound_text_position(&elements[ei], &elements[ti], elements);
                mutate_element(&mut elements[ti], env, |t| {
                    t.x = x;
                    t.y = y;
                    t.angle = angle;
                });
            }
        }
    }
}
