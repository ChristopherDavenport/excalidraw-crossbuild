//! Arrow bindings: keeping bound arrows attached to the shapes they are
//! bound to. Port of the non-interactive parts of
//! `packages/element/src/binding.ts`.
//!
//! A binding stores a `fixedPoint`: a ratio of the target's width and
//! height (see [`get_global_fixed_point_for_bindable_element`]). Its `mode`
//! decides where the arrow end goes:
//! - `inside`: exactly on the fixed point;
//! - `orbit` (and `skip`, which only matters while binding interactively):
//!   where the line from the fixed point towards the other end crosses the
//!   target's outline grown by the binding gap ([`update_bound_point`]).
//!
//! Mutating functions take the scene's elements (`&mut [Element]`) and look
//! elements up in them as `scene.getNonDeletedElementsMap()` does. Every
//! change goes through [`mutate_element`] (or [`bump_version`] where
//! upstream passes an object value, which always counts as a change).
//!
//! Not ported: creating bindings interactively (binding strategies,
//! `bindBindingElement`, `bindOrUnbindBindingElements`, `updateBindings`,
//! `reanchorBindingsToOutline`), duplication and deletion fix-ups. Elbow
//! arrows are routed by [`super::elbow_arrow`] as their points are updated.

use std::collections::HashSet;

use super::bounds::{aabb_for_element, element_center_point, get_center_for_bounds, Bounds};
use super::collision::{hit_element_itself, intersect_element_with_line_segment, HitTestArgs};
use super::distance::distance_to_element;
use super::elbow_arrow::fixed_segments_json;
use super::heading::{
    heading_for_point_from_element, heading_is_horizontal, vector_to_heading, Heading,
};
use super::linear_element_editor::{
    create_point_at, get_point_at_index_global_coordinates, move_points,
    point_from_absolute_coords, MovePointsOptions, PointUpdate, PointsPositionUpdates,
};
use super::math::{
    clamp, line_segment, point_distance, point_distance_sq, point_from_vector, point_rotate_rads,
    points_equal_default, vector_from_point, vector_normalize, vector_scale, LineSegment, Point,
    PRECISION,
};
use super::type_checks::{
    get_bound_text_element, is_arrow_element, is_bindable_element, is_elbow_arrow,
    is_rectanguloid_element, ElementsMap,
};
use super::utils::get_elbow_arrow_snap_mid_point;
use crate::env::Env;
use crate::json::number;
use crate::model::{points_json, BindMode, Binding, Element, Field, JsonMap};
use crate::mutate::{bump_version, mutate_element, scene_mutate_element, size_from_points};
use crate::rough::jsmath;
use crate::text::{handle_bind_text_resize, TextMeasurer};
use serde_json::Value;

/// `BASE_BINDING_GAP` (`binding.ts`): gap between a bound arrow end and
/// the target's outline, excluding the target's stroke width.
pub const BASE_BINDING_GAP: f64 = 5.0;
/// `BASE_ARROW_MIN_LENGTH` (`binding.ts`).
pub const BASE_ARROW_MIN_LENGTH: f64 = 10.0;
/// `FOCUS_POINT_SIZE` (`binding.ts`).
pub const FOCUS_POINT_SIZE: f64 = 10.0 / 1.5;
/// `MIN_BINDABLE_SIZE` (`binding.ts`).
const MIN_BINDABLE_SIZE: f64 = 1.0;
/// `FIXED_POINT_BOUND` (`binding.ts`).
const FIXED_POINT_BOUND: f64 = 10.0;

/// Which end of an arrow.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartOrEnd {
    Start,
    End,
}

impl StartOrEnd {
    fn other(self) -> Self {
        match self {
            StartOrEnd::Start => StartOrEnd::End,
            StartOrEnd::End => StartOrEnd::Start,
        }
    }
}

fn binding_of(arrow: &Element, start_or_end: StartOrEnd) -> Option<&Binding> {
    let l = arrow.linear()?;
    match start_or_end {
        StartOrEnd::Start => l.start_binding.as_ref(),
        StartOrEnd::End => l.end_binding.as_ref(),
    }
}

/// `getBindingGap(bindTarget)` (`binding.ts`).
pub fn get_binding_gap(bind_target: &Element) -> f64 {
    BASE_BINDING_GAP + bind_target.stroke_width / 2.0
}

/// `maxBindingDistance_simple(zoom)` (`binding.ts`): how far from a shape
/// an arrow end still binds to it. `zoom` is `zoom.value`.
pub fn max_binding_distance_simple(zoom: Option<f64>) -> f64 {
    let base_binding_distance = jsmath::max(BASE_BINDING_GAP, 15.0);
    let zoom_value = match zoom {
        Some(z) if z != 0.0 && !z.is_nan() && z < 1.0 => z,
        _ => 1.0,
    };
    clamp(
        base_binding_distance / (zoom_value * 1.5),
        base_binding_distance,
        base_binding_distance * 2.0,
    )
}

/// `unbindBindingElement(arrow, startOrEnd, scene)` (`binding.ts`): removes
/// the arrow's binding at that end and, unless its other end is bound to
/// the same element, the arrow from that element's `boundElements`.
/// Returns the id of the element it was bound to.
pub fn unbind_binding_element(
    elements: &mut [Element],
    arrow_id: &str,
    start_or_end: StartOrEnd,
    env: &mut dyn Env,
) -> Option<String> {
    let ai = ElementsMap::non_deleted(elements).index_of(arrow_id)?;
    let arrow = &elements[ai];
    let binding = binding_of(arrow, start_or_end)?.clone();
    let opposite = binding_of(arrow, start_or_end.other());

    if opposite.map_or(true, |o| o.element_id != binding.element_id) {
        // Only remove the record on the bound element if the other end is
        // not bound to the same element
        // DEVIATION: upstream throws if the bound element is missing
        if let Some(bi) = ElementsMap::non_deleted(elements).index_of(&binding.element_id) {
            let bound = &mut elements[bi];
            // `boundElements?.filter(...)`: nothing to update when null
            if bound.bound_elements.is_some() {
                let changed = mutate_element(bound, env, |e| {
                    if let Some(list) = &mut e.bound_elements {
                        list.retain(|b| b.id != arrow_id);
                    }
                });
                // an array value always counts as a change upstream
                if !changed {
                    bump_version(bound, env, None);
                }
            }
        }
    }

    mutate_element(&mut elements[ai], env, |e| {
        if let Some(l) = e.linear_mut() {
            match start_or_end {
                StartOrEnd::Start => l.start_binding = None,
                StartOrEnd::End => l.end_binding = None,
            }
        }
    });

    Some(binding.element_id)
}

/// `updateBoundArrow(arrow, scene, elementsMap, renderEnvironment,
/// boundElementMoved)` (`binding.ts`): puts both bound ends of the arrow at
/// `elements[arrow_index]` where their bindings say, then re-wraps its
/// label. The label's `x`/`y` are left as they are (upstream derives an
/// arrow label's position when rendering; see
/// [`super::linear_element_editor::get_bound_text_element_position`]).
///
/// `bound_element_moved`: an arrow bound to one element at both ends then
/// moves whole with it (its midpoints with its start).
pub fn update_bound_arrow(
    elements: &mut [Element],
    arrow_index: usize,
    bound_element_moved: bool,
    m: &dyn TextMeasurer,
    env: &mut dyn Env,
) {
    let map = ElementsMap::non_deleted(elements);
    let arrow = &elements[arrow_index];
    let start_binding_element =
        binding_of(arrow, StartOrEnd::Start).and_then(|b| map.get(&b.element_id));
    let end_binding_element =
        binding_of(arrow, StartOrEnd::End).and_then(|b| map.get(&b.element_id));
    let move_mid_points_with_element = bound_element_moved
        && start_binding_element.is_some()
        && start_binding_element.map(|e| &e.id) == end_binding_element.map(|e| &e.id);

    let updates = get_bound_point_updates(arrow, map);
    move_points(
        elements,
        arrow_index,
        updates,
        None,
        MovePointsOptions {
            move_mid_points_with_element,
        },
        env,
    );

    let arrow_id = elements[arrow_index].id.clone();
    update_arrow_label(elements, &arrow_id, m, env);
}

/// `getBoundPointUpdates(arrow, elementsMap)` (`binding.ts`): where the
/// arrow's bindings put its bound ends.
pub fn get_bound_point_updates(
    arrow: &Element,
    elements_map: ElementsMap<'_>,
) -> PointsPositionUpdates {
    let mut updates = PointsPositionUpdates::new();
    let n = arrow.points().map_or(0, <[Point]>::len);
    for start_or_end in [StartOrEnd::Start, StartOrEnd::End] {
        let Some(binding) = binding_of(arrow, start_or_end) else {
            continue;
        };
        let Some(bindable_element) = elements_map.get(&binding.element_id) else {
            continue;
        };
        if !is_bindable_element(bindable_element, true) {
            continue;
        }
        if let Some(point) = update_bound_point(
            arrow,
            start_or_end,
            Some(binding),
            bindable_element,
            elements_map,
            false,
        ) {
            let index = match start_or_end {
                StartOrEnd::Start => 0,
                StartOrEnd::End => n.wrapping_sub(1),
            };
            updates.insert(index, PointUpdate::new(point));
        }
    }
    updates
}

/// `updateArrowLabel(arrow, scene, elementsMap, renderEnvironment)`
/// (`binding.ts`): re-wraps the arrow's label along it.
fn update_arrow_label(
    elements: &mut [Element],
    arrow_id: &str,
    m: &dyn TextMeasurer,
    env: &mut dyn Env,
) {
    let map = ElementsMap::non_deleted(elements);
    let Some(arrow) = map.get(arrow_id) else {
        return;
    };
    if get_bound_text_element(arrow, map).is_some_and(|t| !t.is_deleted) {
        handle_bind_text_resize(elements, arrow_id, None, false, false, false, m, env);
    }
}

/// `isBoundToElementNotIn(arrow, elementIds)` (`binding.ts`).
pub fn is_bound_to_element_not_in(arrow: &Element, element_ids: &HashSet<String>) -> bool {
    [StartOrEnd::Start, StartOrEnd::End]
        .into_iter()
        .any(|s| binding_of(arrow, s).is_some_and(|b| !element_ids.contains(&b.element_id)))
}

/// `getSimultaneouslyUpdatedElementIds(simultaneouslyUpdated)` (`binding.ts`).
pub fn get_simultaneously_updated_element_ids<'a>(
    elements: impl IntoIterator<Item = &'a Element>,
) -> HashSet<String> {
    elements.into_iter().map(|e| e.id.clone()).collect()
}

/// `getFrameArrowIdsToReattach(movedElements)` (`binding.ts`): the arrows
/// moving with a frame that are bound to elements that don't move. They are
/// moved last, by [`move_frame_arrows`], instead of being unbound.
pub fn get_frame_arrow_ids_to_reattach<'a>(
    moved_elements: impl IntoIterator<Item = &'a Element> + Clone,
) -> HashSet<String> {
    let moved_element_ids = get_simultaneously_updated_element_ids(moved_elements.clone());
    moved_elements
        .into_iter()
        .filter(|e| {
            is_arrow_element(e)
                && e.frame_id
                    .as_deref()
                    .is_some_and(|f| !f.is_empty() && moved_element_ids.contains(f))
                && is_bound_to_element_not_in(e, &moved_element_ids)
        })
        .map(|e| e.id.clone())
        .collect()
}

/// `moveFrameArrows(arrowIds, offset, scene, opts)` (`binding.ts`): moves
/// the arrows by `offset` from where they were in `original_elements` (from
/// where they are without it), then puts their bound ends on what they are
/// bound to.
///
/// `arrow_ids` are visited in scene order (upstream: the set's insertion
/// order, which is the order of the moved elements).
pub fn move_frame_arrows(
    elements: &mut [Element],
    arrow_ids: &[String],
    offset: Point,
    original_elements: Option<ElementsMap<'_>>,
    m: &dyn TextMeasurer,
    env: &mut dyn Env,
) {
    for id in arrow_ids {
        let Some(ai) = ElementsMap::non_deleted(elements).index_of(id) else {
            continue;
        };
        if !is_arrow_element(&elements[ai]) {
            continue;
        }
        let original = original_elements
            .and_then(|o| o.get(id))
            .unwrap_or(&elements[ai])
            .clone();
        let x = original.x + offset[0];
        let y = original.y + offset[1];
        let points = original.points().map(<[Point]>::to_vec);
        // its points too, as putting its ends on what they're bound to (which
        // moving it from where it was undoes) changes them
        let mut moved = JsonMap::new();
        moved.insert("x".into(), number(x));
        moved.insert("y".into(), number(y));
        if let Some(points) = &points {
            moved.insert("points".into(), points_json(points));
        }
        if is_elbow_arrow(&elements[ai]) {
            if let Some(a) = original.arrow().filter(|a| a.elbowed) {
                if a.fixed_segments.as_option().is_some_and(|s| !s.is_empty()) {
                    // routing it keeps its fixed segments, as placed relative to
                    // its route where it is, so first put its route where it was,
                    // moved (which doesn't route it, its fixed segments being
                    // given)
                    let mut updates = moved.clone();
                    let field = |f: &Field<bool>| match f {
                        Field::Set(v) => Some(Value::Bool(*v)),
                        Field::Null => Some(Value::Null),
                        Field::Absent => None,
                    };
                    if let Some(segs) = a.fixed_segments.as_option() {
                        updates.insert("fixedSegments".into(), fixed_segments_json(segs));
                    }
                    // (`undefined` values are skipped)
                    if let Some(v) = field(&a.start_is_special) {
                        updates.insert("startIsSpecial".into(), v);
                    }
                    if let Some(v) = field(&a.end_is_special) {
                        updates.insert("endIsSpecial".into(), v);
                    }
                    let _ = scene_mutate_element(elements, ai, env, &updates);
                }
            }
            // updating its points routes it, so route it once, with its bound ends
            // already on what they're bound to (where its route heads off)
            let mut points = points.unwrap_or_default();
            let mut moved_arrow = elements[ai].clone();
            moved_arrow.x = x;
            moved_arrow.y = y;
            if let Some(p) = moved_arrow.points_mut() {
                p.clone_from(&points);
            }
            for (index, update) in
                get_bound_point_updates(&moved_arrow, ElementsMap::non_deleted(elements))
            {
                if let Some(p) = points.get_mut(index) {
                    *p = update.point;
                }
            }
            moved.insert("points".into(), points_json(&points));
            let _ = scene_mutate_element(elements, ai, env, &moved);
            update_arrow_label(elements, id, m, env);
        } else {
            mutate_element(&mut elements[ai], env, |e| {
                e.x = x;
                e.y = y;
                if let Some(points) = points {
                    // `getSizeFromPoints` is compared even if the points are equal
                    (e.width, e.height) = size_from_points(&points);
                    if let Some(p) = e.points_mut() {
                        *p = points;
                    }
                }
            });
            update_bound_arrow(elements, ai, false, m, env);
        }
    }
}

/// `updateBoundElements(changedElement, scene, options)` (`binding.ts`):
/// after a bindable element moved, rotated or was resized, puts the ends of
/// the arrows bound to it back on it.
///
/// `simultaneously_updated`: ids of elements being moved together with it;
/// arrows among them are left alone (they move themselves).
///
/// Not ported: the `changedElements` override map.
pub fn update_bound_elements(
    elements: &mut [Element],
    changed_element_id: &str,
    simultaneously_updated: Option<&HashSet<String>>,
    m: &dyn TextMeasurer,
    env: &mut dyn Env,
) {
    let map = ElementsMap::non_deleted(elements);
    let Some(changed) = map.get(changed_element_id) else {
        return;
    };
    if !is_bindable_element(changed, true) {
        return;
    }
    let changed_id = changed.id.clone();
    // a copy, so that mutations don't affect the visiting order
    let bound_ids: Vec<String> = changed
        .bound_elements
        .as_ref()
        .map(|b| b.iter().map(|b| b.id.clone()).collect())
        .unwrap_or_default();

    for id in bound_ids {
        let Some(ai) = ElementsMap::non_deleted(elements).index_of(&id) else {
            continue;
        };
        let arrow = &elements[ai];
        if !is_arrow_element(arrow) {
            continue;
        }
        // In case the boundElements are stale
        if !does_need_update(arrow, &changed_id) {
            continue;
        }
        // the arrow is being moved/scaled already
        if simultaneously_updated.is_some_and(|s| s.contains(&arrow.id)) {
            continue;
        }
        update_bound_arrow(elements, ai, true, m, env);
    }
}

/// `doesNeedUpdate(boundElement, changedElement)` (`binding.ts`).
fn does_need_update(bound_element: &Element, changed_element_id: &str) -> bool {
    [StartOrEnd::Start, StartOrEnd::End]
        .into_iter()
        .any(|s| binding_of(bound_element, s).is_some_and(|b| b.element_id == changed_element_id))
}

/// `avoidRectangularCorner(arrowElement, bindTarget, elementsMap, p)`
/// (`binding.ts`): moves a point near a corner of the target's box to the
/// nearest side, outside by the binding gap.
pub fn avoid_rectangular_corner(
    bind_target: &Element,
    elements_map: ElementsMap<'_>,
    p: Point,
) -> Point {
    let center = element_center_point(bind_target, elements_map, 0.0, 0.0);
    let non_rotated_point = point_rotate_rads(p, center, -bind_target.angle);
    let binding_gap = get_binding_gap(bind_target);
    let (x, y, w, h, a) = (
        bind_target.x,
        bind_target.y,
        bind_target.width,
        bind_target.height,
        bind_target.angle,
    );
    let [nx, ny] = non_rotated_point;

    if nx < x && ny < y {
        // Top left
        if ny - y > -binding_gap {
            return point_rotate_rads([x - binding_gap, y], center, a);
        }
        return point_rotate_rads([x, y - binding_gap], center, a);
    } else if nx < x && ny > y + h {
        // Bottom left
        if nx - x > -binding_gap {
            return point_rotate_rads([x, y + h + binding_gap], center, a);
        }
        return point_rotate_rads([x - binding_gap, y + h], center, a);
    } else if nx > x + w && ny > y + h {
        // Bottom right
        if nx - x < w + binding_gap {
            return point_rotate_rads([x + w, y + h + binding_gap], center, a);
        }
        return point_rotate_rads([x + w + binding_gap, y + h], center, a);
    } else if nx > x + w && ny < y {
        // Top right
        if nx - x < w + binding_gap {
            return point_rotate_rads([x + w, y - binding_gap], center, a);
        }
        return point_rotate_rads([x + w + binding_gap, y], center, a);
    }
    p
}

/// What `extractBinding` (`binding.ts`) returns for a bound end.
struct ExtractedBinding<'a> {
    element: Option<&'a Element>,
    focus_point: Option<Point>,
}

/// `extractBinding(arrow, startOrEnd, elementsMap)` (`binding.ts`).
fn extract_binding<'a>(
    arrow: &Element,
    start_or_end: StartOrEnd,
    elements_map: ElementsMap<'a>,
) -> ExtractedBinding<'a> {
    let Some(binding) = binding_of(arrow, start_or_end) else {
        return ExtractedBinding {
            element: None,
            focus_point: None,
        };
    };
    // DEVIATION: upstream throws when the bound element is missing
    let element = elements_map.get(&binding.element_id);
    ExtractedBinding {
        element,
        focus_point: element.map(|e| {
            get_global_fixed_point_for_bindable_element(
                normalize_fixed_point(binding.fixed_point),
                e,
                elements_map,
            )
        }),
    }
}

/// `elementArea` (`binding.ts`).
fn element_area(element: &Element) -> f64 {
    element.width * element.height
}

/// Stable sort by squared distance to `target`, first (`.sort(...)[0]`).
fn closest_to(mut points: Vec<Point>, target: Point) -> Option<Point> {
    points.sort_by(|a, b| {
        (point_distance_sq(*a, target) - point_distance_sq(*b, target))
            .partial_cmp(&0.0)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    points.first().copied()
}

/// JS `a || b` on numbers.
fn or(a: f64, b: f64) -> f64 {
    if a == 0.0 || a.is_nan() {
        b
    } else {
        a
    }
}

/// `updateBoundPoint(arrow, startOrEnd, binding, bindableElement,
/// elementsMap, dragging)` (`binding.ts`): the new local position of the
/// arrow's bound end, or `None` to leave it.
pub fn update_bound_point(
    arrow: &Element,
    start_or_end: StartOrEnd,
    binding: Option<&Binding>,
    bindable_element: &Element,
    elements_map: ElementsMap<'_>,
    dragging: bool,
) -> Option<Point> {
    let binding = binding?;
    let points = arrow.points().unwrap_or(&[]);
    // We only need to update the other end if this is a 2 point line element
    if binding.element_id != bindable_element.id && points.len() > 2 {
        return None;
    }
    // Initial arrow created on pointer down needs to not update the points
    if points
        .last()
        .is_some_and(|p| points_equal_default(*p, [0.0, 0.0]))
    {
        return None;
    }

    let focus_point = get_global_fixed_point_for_bindable_element(
        normalize_fixed_point(binding.fixed_point),
        bindable_element,
        elements_map,
    );

    // 0. inside bindings go exactly to the focus point
    if binding.mode == BindMode::Inside {
        return Some(create_point_at(
            arrow,
            elements_map,
            focus_point[0],
            focus_point[1],
            None,
        ));
    }

    let ExtractedBinding {
        element: other_bindable,
        focus_point: other_focus_point,
    } = extract_binding(arrow, start_or_end.other(), elements_map);
    let other_arrow_point = get_point_at_index_global_coordinates(
        arrow,
        match start_or_end {
            StartOrEnd::Start => 1,
            StartOrEnd::End => -2,
        },
        elements_map,
    );
    let other_focus_point_or_arrow_point = if points.len() == 2 {
        other_focus_point.unwrap_or(other_arrow_point)
    } else {
        other_arrow_point
    };
    let intersector = line_segment(focus_point, other_focus_point_or_arrow_point);
    let other_outline_point = other_bindable.and_then(|other| {
        closest_to(
            intersect_element_with_line_segment(
                other,
                elements_map,
                intersector,
                get_binding_gap(other),
                false,
            ),
            focus_point,
        )
    });
    let outline_point = closest_to(
        intersect_element_with_line_segment(
            bindable_element,
            elements_map,
            intersector,
            get_binding_gap(bindable_element),
            false,
        ),
        other_focus_point_or_arrow_point,
    );
    let (start_arrowhead, end_arrowhead) = arrow.linear().map_or((false, false), |l| {
        (l.start_arrowhead.is_some(), l.end_arrowhead.is_some())
    });
    let resolved_target = if (!start_arrowhead && !end_arrowhead)
        || (start_or_end == StartOrEnd::Start && start_arrowhead)
        || (start_or_end == StartOrEnd::End && end_arrowhead)
    {
        focus_point
    } else {
        outline_point.unwrap_or(focus_point)
    };

    // 1. the outline point is inside the other shape: go to the focus point,
    // otherwise the arrow would invert
    if let (Some(other), Some(outline)) = (other_bindable, outline_point) {
        if !dragging
            // Arbitrary threshold to handle wireframing use cases
            && element_area(other) < element_area(bindable_element) * 2.0
            && hit_element_itself(HitTestArgs {
                point: outline,
                element: other,
                threshold: get_binding_gap(other),
                elements_map,
                frame_name_bound: None,
                override_should_test_inside: true,
            })
        {
            return Some(create_point_at(
                arrow,
                elements_map,
                resolved_target[0],
                resolved_target[1],
                None,
            ));
        }
    }

    let other_target_point = if other_bindable.is_some() {
        other_outline_point
            .or(other_focus_point)
            .unwrap_or(other_arrow_point)
    } else {
        other_arrow_point
    };
    let arrow_too_short = point_distance(other_target_point, outline_point.unwrap_or(focus_point))
        <= BASE_ARROW_MIN_LENGTH;

    // 2. unconnected at the other end: just avoid inverting a short arrow
    if other_bindable.is_none() {
        let target = if arrow_too_short {
            focus_point
        } else {
            outline_point.unwrap_or(focus_point)
        };
        return Some(create_point_at(
            arrow,
            elements_map,
            target[0],
            target[1],
            None,
        ));
    }

    // 3. too short while connected at both ends
    if arrow_too_short {
        return Some(create_point_at(
            arrow,
            elements_map,
            or(resolved_target[0], focus_point[0]),
            or(resolved_target[1], focus_point[1]),
            None,
        ));
    }

    // 4. in the general case, snap to the outline if possible
    Some(create_point_at(
        arrow,
        elements_map,
        outline_point.map_or(focus_point[0], |o| or(o[0], focus_point[0])),
        outline_point.map_or(focus_point[1], |o| or(o[1], focus_point[1])),
        None,
    ))
}

/// `calculateFixedPointForNonElbowArrowBinding(linearElement,
/// hoveredElement, startOrEnd, elementsMap, focusPoint)` (`binding.ts`):
/// the `fixedPoint` ratio for binding the arrow end (or `focus_point`) to
/// `hovered_element`.
pub fn calculate_fixed_point_for_non_elbow_arrow_binding(
    linear_element: &Element,
    hovered_element: &Element,
    start_or_end: StartOrEnd,
    elements_map: ElementsMap<'_>,
    focus_point: Option<Point>,
) -> Point {
    let edge_point = focus_point.unwrap_or_else(|| {
        get_point_at_index_global_coordinates(
            linear_element,
            match start_or_end {
                StartOrEnd::Start => 0,
                StartOrEnd::End => -1,
            },
            elements_map,
        )
    });
    let element_center = element_center_point(hovered_element, elements_map, 0.0, 0.0);
    let non_rotated_point = point_rotate_rads(edge_point, element_center, -hovered_element.angle);

    // a point-like element has no interior to anchor a proportional point into
    if hovered_element.width < MIN_BINDABLE_SIZE || hovered_element.height < MIN_BINDABLE_SIZE {
        return normalize_fixed_point([0.5, 0.5]);
    }

    let size_floor = get_binding_gap(hovered_element);
    let fixed_point_x =
        (non_rotated_point[0] - hovered_element.x) / jsmath::max(hovered_element.width, size_floor);
    let fixed_point_y = (non_rotated_point[1] - hovered_element.y)
        / jsmath::max(hovered_element.height, size_floor);
    normalize_fixed_point([fixed_point_x, fixed_point_y])
}

/// `getGlobalFixedPointForBindableElement(fixedPointRatio, element,
/// elementsMap)` (`binding.ts`): the scene point a `fixedPoint` ratio
/// stands for on `element` (rotation included).
pub fn get_global_fixed_point_for_bindable_element(
    fixed_point_ratio: Point,
    element: &Element,
    elements_map: ElementsMap<'_>,
) -> Point {
    let [fixed_x, fixed_y] = normalize_fixed_point(fixed_point_ratio);
    point_rotate_rads(
        [
            element.x + element.width * fixed_x,
            element.y + element.height * fixed_y,
        ],
        element_center_point(element, elements_map, 0.0, 0.0),
        element.angle,
    )
}

/// `getGlobalFixedPoints(arrow, elementsMap)` (`binding.ts`): the scene
/// points of the arrow's bindings, or of its end points where unbound.
pub fn get_global_fixed_points(arrow: &Element, elements_map: ElementsMap<'_>) -> [Point; 2] {
    let points = arrow.points().unwrap_or(&[]);
    let end = |s: StartOrEnd, fallback: Option<&Point>| {
        let bound = binding_of(arrow, s).and_then(|b| Some((b, elements_map.get(&b.element_id)?)));
        match bound {
            Some((b, e)) => {
                get_global_fixed_point_for_bindable_element(b.fixed_point, e, elements_map)
            }
            None => {
                let p = fallback.copied().unwrap_or([f64::NAN, f64::NAN]);
                [arrow.x + p[0], arrow.y + p[1]]
            }
        }
    };
    [
        end(StartOrEnd::Start, points.first()),
        end(StartOrEnd::End, points.last()),
    ]
}

/// `getArrowLocalFixedPoints(arrow, elementsMap)` (`binding.ts`).
pub fn get_arrow_local_fixed_points(arrow: &Element, elements_map: ElementsMap<'_>) -> [Point; 2] {
    let [start, end] = get_global_fixed_points(arrow, elements_map);
    [
        point_from_absolute_coords(arrow, start, elements_map),
        point_from_absolute_coords(arrow, end, elements_map),
    ]
}

/// `isFixedPoint(fixedPoint)` (`binding.ts`): both coordinates finite.
pub fn is_fixed_point(fixed_point: Point) -> bool {
    fixed_point.iter().all(|c| c.is_finite())
}

/// `normalizeFixedPoint(fixedPoint)` (`binding.ts`): clamps the ratios to
/// ±10 and avoids an exact 0.5 (which would make the arrow's heading jump
/// on floating point noise). An invalid point becomes `[0.5001, 0.5001]`.
pub fn normalize_fixed_point(fixed_point: Point) -> Point {
    if !is_fixed_point(fixed_point) {
        return [0.5001, 0.5001];
    }
    const EPSILON: f64 = 0.0001;
    let clamped = fixed_point.map(|ratio| clamp(ratio, -FIXED_POINT_BOUND, FIXED_POINT_BOUND));
    if (clamped[0] - 0.5).abs() < EPSILON || (clamped[1] - 0.5).abs() < EPSILON {
        return clamped.map(|ratio| {
            if (ratio - 0.5).abs() < EPSILON {
                0.5001
            } else {
                ratio
            }
        });
    }
    clamped
}

/// `getHeadingForElbowArrowSnap(p, otherPoint, bindableElement, aabb,
/// origPoint, elementsMap, zoom)` (`binding.ts`): the direction an elbow
/// arrow leaves `p` in. `zoom` is `zoom.value`.
pub fn get_heading_for_elbow_arrow_snap(
    p: Point,
    other_point: Point,
    bindable_element: Option<&Element>,
    aabb: Option<Bounds>,
    orig_point: Point,
    elements_map: ElementsMap<'_>,
    zoom: Option<f64>,
) -> Heading {
    let other_point_heading = vector_to_heading(vector_from_point(other_point, p));

    let (Some(bindable_element), Some(aabb)) = (bindable_element, aabb) else {
        return other_point_heading;
    };

    let distance = get_distance_for_binding(orig_point, bindable_element, elements_map, zoom);

    // `!distance`: also when it is 0 (or NaN)
    if distance.map_or(true, |d| d == 0.0 || d.is_nan()) {
        return vector_to_heading(vector_from_point(
            p,
            element_center_point(bindable_element, elements_map, 0.0, 0.0),
        ));
    }

    heading_for_point_from_element(bindable_element, aabb, p)
}

/// `getDistanceForBinding(point, bindableElement, elementsMap, zoom)`
/// (`binding.ts`).
fn get_distance_for_binding(
    point: Point,
    bindable_element: &Element,
    elements_map: ElementsMap<'_>,
    zoom: Option<f64>,
) -> Option<f64> {
    let distance = distance_to_element(bindable_element, elements_map, point);
    let bind_distance = max_binding_distance_simple(zoom);
    if distance > bind_distance {
        None
    } else {
        Some(distance)
    }
}

/// `bindPointToSnapToElementOutline(arrowElement, bindableElement,
/// startOrEnd, elementsMap, zoom, customIntersector,
/// isMidpointSnappingEnabled)` (`binding.ts`): where the arrow's end snaps
/// to on the outline of `bindable_element` (grown by the binding gap).
pub fn bind_point_to_snap_to_element_outline(
    arrow_element: &Element,
    bindable_element: &Element,
    start_or_end: StartOrEnd,
    elements_map: ElementsMap<'_>,
    zoom: Option<f64>,
    custom_intersector: Option<LineSegment>,
    is_midpoint_snapping_enabled: bool,
) -> Point {
    let elbowed = is_elbow_arrow(arrow_element);
    let point = get_point_at_index_global_coordinates(
        arrow_element,
        match start_or_end {
            StartOrEnd::Start => 0,
            StartOrEnd::End => -1,
        },
        elements_map,
    );

    if arrow_element.points().map_or(0, <[Point]>::len) < 2 {
        // New arrow creation, so no snapping
        return point;
    }

    let edge_point = if is_rectanguloid_element(bindable_element) && elbowed {
        avoid_rectangular_corner(bindable_element, elements_map, point)
    } else {
        point
    };
    let adjacent_point = match custom_intersector {
        Some(c) if !elbowed => c[1],
        _ => get_point_at_index_global_coordinates(
            arrow_element,
            match start_or_end {
                StartOrEnd::Start => 1,
                StartOrEnd::End => -2,
            },
            elements_map,
        ),
    };
    let binding_gap = get_binding_gap(bindable_element);
    let aabb = aabb_for_element(bindable_element, elements_map, None);
    let bindable_center = get_center_for_bounds(aabb);
    let reach = jsmath::max(bindable_element.width, bindable_element.height) * 2.0;

    let intersection: Option<Point> = if elbowed {
        let snap = if is_midpoint_snapping_enabled {
            get_elbow_arrow_snap_mid_point(edge_point, bindable_element, elements_map, zoom)
        } else {
            None
        };
        let resolved = snap.map_or(point, |s| s.point);
        // A midpoint on the element's axes fixes the side to bind to. The pointer
        // can report another side, e.g. horizontal when slightly inside a
        // diamond's top vertex, which would bind next to the vertex.
        let is_horizontal = heading_is_horizontal(match snap {
            Some(s) if s.on_axis => vector_to_heading(vector_from_point(s.point, bindable_center)),
            _ => heading_for_point_from_element(bindable_element, aabb, point),
        });
        let other_point = [
            if is_horizontal {
                bindable_center[0]
            } else {
                resolved[0]
            },
            if !is_horizontal {
                bindable_center[1]
            } else {
                resolved[1]
            },
        ];
        let intersector = custom_intersector.unwrap_or_else(|| {
            line_segment(
                other_point,
                point_from_vector(
                    vector_scale(
                        vector_normalize(vector_from_point(resolved, other_point)),
                        reach,
                    ),
                    other_point,
                ),
            )
        });
        // The ray can cross the outline twice (e.g. a thin rotated diamond), so
        // take the crossing nearest to the point we aim at
        closest_to(
            intersect_element_with_line_segment(
                bindable_element,
                elements_map,
                intersector,
                binding_gap,
                false,
            ),
            resolved,
        )
        .or_else(|| {
            let another_point = [
                if !is_horizontal {
                    bindable_center[0]
                } else {
                    resolved[0]
                },
                if is_horizontal {
                    bindable_center[1]
                } else {
                    resolved[1]
                },
            ];
            let another_intersector = line_segment(
                another_point,
                point_from_vector(
                    vector_scale(
                        vector_normalize(vector_from_point(resolved, another_point)),
                        reach,
                    ),
                    another_point,
                ),
            );
            closest_to(
                intersect_element_with_line_segment(
                    bindable_element,
                    elements_map,
                    another_intersector,
                    BASE_BINDING_GAP,
                    false,
                ),
                resolved,
            )
        })
    } else {
        let intersector = custom_intersector.unwrap_or_else(|| {
            let half_vector = vector_scale(
                vector_normalize(vector_from_point(edge_point, adjacent_point)),
                point_distance(edge_point, adjacent_point)
                    + jsmath::max(bindable_element.width, bindable_element.height)
                    + binding_gap * 2.0,
            );
            line_segment(
                point_from_vector(half_vector, adjacent_point),
                point_from_vector(vector_scale(half_vector, -1.0), adjacent_point),
            )
        });
        if point_distance(edge_point, adjacent_point) < 1.0 {
            Some(edge_point)
        } else {
            closest_to(
                intersect_element_with_line_segment(
                    bindable_element,
                    elements_map,
                    intersector,
                    binding_gap,
                    false,
                ),
                adjacent_point,
            )
        }
    };

    match intersection {
        // Too close to determine vector from intersection to edgePoint
        Some(i) if point_distance_sq(edge_point, i) >= PRECISION => i,
        _ => edge_point,
    }
}

/// `calculateFixedPointForElbowArrowBinding(linearElement, hoveredElement,
/// startOrEnd, elementsMap, zoom, shouldSnapToOutline,
/// isMidpointSnappingEnabled)` (`binding.ts`): the `fixedPoint` ratio for
/// binding the elbow arrow's end to `hovered_element`, snapped to its
/// outline.
pub fn calculate_fixed_point_for_elbow_arrow_binding(
    linear_element: &Element,
    hovered_element: &Element,
    start_or_end: StartOrEnd,
    elements_map: ElementsMap<'_>,
    zoom: Option<f64>,
    should_snap_to_outline: bool,
    is_midpoint_snapping_enabled: bool,
) -> Point {
    let bounds = [
        hovered_element.x,
        hovered_element.y,
        hovered_element.x + hovered_element.width,
        hovered_element.y + hovered_element.height,
    ];
    let snapped_point = if should_snap_to_outline {
        bind_point_to_snap_to_element_outline(
            linear_element,
            hovered_element,
            start_or_end,
            elements_map,
            zoom,
            None,
            is_midpoint_snapping_enabled,
        )
    } else {
        get_point_at_index_global_coordinates(
            linear_element,
            match start_or_end {
                StartOrEnd::Start => 0,
                StartOrEnd::End => -1,
            },
            elements_map,
        )
    };
    let global_mid_point = [
        bounds[0] + (bounds[2] - bounds[0]) / 2.0,
        bounds[1] + (bounds[3] - bounds[1]) / 2.0,
    ];
    let non_rotated_snapped_global_point =
        point_rotate_rads(snapped_point, global_mid_point, -hovered_element.angle);

    // A point-like element has no interior to anchor a proportional point into,
    // and outline snapping above can fall back to an unrelated point; bind to
    // the center so the arrow stays put when the element is later resized.
    if hovered_element.width < MIN_BINDABLE_SIZE || hovered_element.height < MIN_BINDABLE_SIZE {
        return normalize_fixed_point([0.5, 0.5]);
    }

    let size_floor = get_binding_gap(hovered_element);
    normalize_fixed_point([
        (non_rotated_snapped_global_point[0] - hovered_element.x)
            / jsmath::max(hovered_element.width, size_floor),
        (non_rotated_snapped_global_point[1] - hovered_element.y)
            / jsmath::max(hovered_element.height, size_floor),
    ])
}

// ---------------------------------------------------------------------------
// Binding repair after history changes (`BoundElement`, `BindableElement`)
// ---------------------------------------------------------------------------

/// `bindingProperties` (`binding.ts`): the properties that bind elements
/// together. A history change touching one of them repairs the bindings.
pub const BINDING_PROPERTIES: [&str; 5] = [
    "boundElements",
    "frameId",
    "containerId",
    "startBinding",
    "endBinding",
];

/// `BindingProp` (`binding.ts`): a property of a bound element that points
/// to a bindable element.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BindingProp {
    FrameId,
    ContainerId,
    StartBinding,
    EndBinding,
}

impl BindingProp {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::FrameId => "frameId",
            Self::ContainerId => "containerId",
            Self::StartBinding => "startBinding",
            Self::EndBinding => "endBinding",
        }
    }
}

/// The elements binding repair reads and changes, and how it changes them.
///
/// Upstream passes element objects around and reads their properties when
/// it needs them, so what it sees depends on whether the object was
/// replaced (a stale copy) or mutated in place since it was looked up.
/// [`BindingRepairScene::reread`] answers that question for the caller.
pub trait BindingRepairScene {
    /// `elements.get(id)`.
    fn get(&self, id: &str) -> Option<Element>;
    /// What a reference to `held`, looked up earlier, shows now.
    fn reread(&self, held: &Element) -> Element;
    /// `updateElementWith(affected, updates)`.
    fn update(&mut self, affected: &Element, updates: crate::transform::update::Updates);
}

/// `boundElementsVisitor(elements, element, visit)` (`binding.ts`): the
/// ids of `boundElements` of a bindable element, copied up front.
fn bound_elements_ids(element: &Element) -> Vec<String> {
    if !is_bindable_element(element, true) {
        return Vec::new();
    }
    element
        .bound_elements
        .as_ref()
        .map(|list| list.iter().map(|b| b.id.clone()).collect())
        .unwrap_or_default()
}

/// `bindableElementsVisitor(elements, element, visit)` (`binding.ts`): the
/// properties of `element` pointing to bindable elements, with their ids.
fn bindable_elements_ids(element: &Element) -> Vec<(BindingProp, String)> {
    let mut result = Vec::new();
    if let Some(frame_id) = element.frame_id.as_ref().filter(|id| !id.is_empty()) {
        result.push((BindingProp::FrameId, frame_id.clone()));
    }
    if let Some(container_id) = element.text().and_then(|t| t.container_id.clone()) {
        result.push((BindingProp::ContainerId, container_id));
    }
    if is_arrow_element(element) {
        for (prop, side) in [
            (BindingProp::StartBinding, StartOrEnd::Start),
            (BindingProp::EndBinding, StartOrEnd::End),
        ] {
            if let Some(binding) = binding_of(element, side) {
                result.push((prop, binding.element_id.clone()));
            }
        }
    }
    result
}

/// `newBoundElements(boundElements, idsToRemove, elementsToAdd)`
/// (`binding.ts`): `null` stays `null`.
fn new_bound_elements(
    element: &Element,
    ids_to_remove: &[&str],
    elements_to_add: &[&Element],
) -> Value {
    let Some(list) = &element.bound_elements else {
        return Value::Null;
    };
    let mut next: Vec<Value> = list
        .iter()
        .filter(|b| !ids_to_remove.contains(&b.id.as_str()))
        .map(|b| serde_json::json!({ "id": b.id, "type": b.kind.as_str() }))
        .collect();
    next.extend(
        elements_to_add
            .iter()
            .map(|x| serde_json::json!({ "id": x.id, "type": x.data.type_name() })),
    );
    Value::Array(next)
}

fn set_null(prop: BindingProp) -> crate::transform::update::Updates {
    crate::transform::update::Updates::new().null(prop.as_str())
}

fn set_bound_elements(value: Value) -> crate::transform::update::Updates {
    crate::transform::update::Updates::new().set("boundElements", value)
}

/// `BoundElement.unbindAffected(elements, boundElement, updateElementWith)`
/// (`binding.ts`): removes `bound_element` from the `boundElements` of the
/// non-deleted bindable elements it points to.
pub fn bound_element_unbind_affected(
    scene: &mut dyn BindingRepairScene,
    bound_element: Option<&Element>,
) {
    let Some(bound_element) = bound_element else {
        return;
    };
    for (_, bindable_id) in bindable_elements_ids(bound_element) {
        let Some(bindable) = scene.get(&bindable_id) else {
            continue;
        };
        if bindable.is_deleted {
            continue;
        }
        for bound_id in bound_elements_ids(&bindable) {
            if bound_id == bound_element.id {
                let held = scene.reread(&bindable);
                let updates = set_bound_elements(new_bound_elements(&held, &[&bound_id], &[]));
                scene.update(&held, updates);
            }
        }
    }
}

/// `BoundElement.rebindAffected(elements, boundElement, updateElementWith)`
/// (`binding.ts`): adds `bound_element` back to the `boundElements` of the
/// bindable elements it points to, or unbinds it from deleted ones (and a
/// text from a container that already has another).
pub fn bound_element_rebind_affected(
    scene: &mut dyn BindingRepairScene,
    bound_element: Option<&Element>,
) {
    let Some(bound_element) = bound_element else {
        return;
    };
    if bound_element.is_deleted {
        return;
    }
    for (prop, bindable_id) in bindable_elements_ids(bound_element) {
        let bindable = scene.get(&bindable_id);
        let Some(bindable) = bindable.filter(|b| !b.is_deleted) else {
            let held = scene.reread(bound_element);
            scene.update(&held, set_null(prop));
            continue;
        };
        if prop == BindingProp::FrameId {
            continue;
        }
        if bindable
            .bound_elements
            .as_ref()
            .is_some_and(|list| list.iter().any(|x| x.id == bound_element.id))
        {
            continue;
        }
        if is_arrow_element(bound_element) {
            let updates = set_bound_elements(new_bound_elements(&bindable, &[], &[bound_element]));
            scene.update(&bindable, updates);
        }
        if bound_element.text().is_some() {
            let bindable = scene.reread(&bindable);
            let has_text = bindable.bound_elements.as_ref().is_some_and(|list| {
                list.iter()
                    .any(|x| x.kind == crate::model::BoundElementType::Text)
            });
            if !has_text {
                let updates =
                    set_bound_elements(new_bound_elements(&bindable, &[], &[bound_element]));
                scene.update(&bindable, updates);
            } else {
                let held = scene.reread(bound_element);
                scene.update(&held, set_null(prop));
            }
        }
    }
}

/// `BindableElement.unbindAffected(elements, bindableElement,
/// updateElementWith)` (`binding.ts`): resets the binding properties of the
/// non-deleted elements bound to `bindable_element`. `only_texts` is the
/// filter `rebindAffected` of history applies (arrows cannot be rebound).
pub fn bindable_element_unbind_affected(
    scene: &mut dyn BindingRepairScene,
    bindable_element: Option<&Element>,
    only_texts: bool,
) {
    let Some(bindable_element) = bindable_element else {
        return;
    };
    for bound_id in bound_elements_ids(bindable_element) {
        let Some(bound) = scene.get(&bound_id) else {
            continue;
        };
        if bound.is_deleted {
            continue;
        }
        for (prop, bindable_id) in bindable_elements_ids(&bound) {
            if bindable_id == bindable_element.id {
                if only_texts && bound.text().is_none() {
                    continue;
                }
                let held = scene.reread(&bound);
                scene.update(&held, set_null(prop));
            }
        }
    }
}

/// `BindableElement.rebindAffected(elements, bindableElement,
/// updateElementWith)` (`binding.ts`): drops deleted elements from
/// `boundElements`, and binds back its (last) text, unbinding other texts.
pub fn bindable_element_rebind_affected(
    scene: &mut dyn BindingRepairScene,
    bindable_element: Option<&Element>,
) {
    let Some(bindable_element) = bindable_element else {
        return;
    };
    if bindable_element.is_deleted {
        return;
    }
    for bound_id in bound_elements_ids(bindable_element) {
        let bound = scene.get(&bound_id).filter(|b| !b.is_deleted);
        let Some(bound) = bound else {
            let held = scene.reread(bindable_element);
            let updates = set_bound_elements(new_bound_elements(&held, &[&bound_id], &[]));
            scene.update(&held, updates);
            continue;
        };
        let Some(text) = bound.text() else {
            continue;
        };
        let held = scene.reread(bindable_element);
        let last_text = held.bound_elements.as_ref().and_then(|list| {
            list.iter()
                .rev()
                .find(|x| x.kind == crate::model::BoundElementType::Text)
                .map(|x| x.id.clone())
        });
        if last_text.as_deref() == Some(bound.id.as_str()) {
            if text.container_id.as_deref() != Some(bindable_element.id.as_str()) {
                let updates = crate::transform::update::Updates::new()
                    .str("containerId", &bindable_element.id);
                scene.update(&bound, updates);
            }
        } else {
            if text.container_id.is_some() {
                scene.update(&bound, set_null(BindingProp::ContainerId));
            }
            let held = scene.reread(bindable_element);
            let updates = set_bound_elements(new_bound_elements(&held, &[&bound.id], &[]));
            scene.update(&held, updates);
        }
    }
}
