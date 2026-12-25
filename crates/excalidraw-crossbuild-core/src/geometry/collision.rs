//! Hit testing and outline intersection, and the element an arrow end binds
//! to (`getHoveredElementForBinding`). Port of the parts of
//! `packages/element/src/collision.ts` binding and frames need.
//!
//! Upstream memoizes the last `hitElementItself` result; we don't (the
//! result is the same).

use super::binding::max_binding_distance_simple;
use super::bounds::{
    do_bounds_intersect, element_center_point, get_center_for_bounds, get_diamond_points,
    get_element_bounds, point_inside_bounds, Bounds,
};
use super::distance::distance_to_element;
use super::freedraw::{get_freedraw_fill_polygon, get_freedraw_max_stroke_radius};
use super::linear_element_editor as lee;
use super::math::{
    curve_intersect_line_segment, ellipse, ellipse_segment_intercept_points,
    is_point_within_bounds, line_segment, line_segment_intersection_points, point_from_vector,
    point_rotate_rads, points_equal_default, polygon_includes_point, vector_from_point_with,
    vector_normalize, vector_scale, Curve, LineSegment, Point,
};
use super::type_checks::{
    get_bound_text_element, get_container_element, has_background, has_bound_text_element,
    is_arrow_element, is_bindable_element, is_frame_like_element, is_free_draw_element,
    is_iframe_like_element, is_image_element, is_linear_element, is_text_element, ElementsMap,
};
use super::utils::{
    deconstruct_diamond_element, deconstruct_linear_or_free_draw_element,
    deconstruct_rectanguloid_element, is_path_a_loop,
};
use crate::model::{BindMode, Binding, Element, ElementData};
use crate::rough::jsmath;
use crate::rough::shape::{get_cubic_bezier_curve_bound, is_transparent};

/// `shouldTestInside(element)` (`collision.ts`): whether a point inside the
/// element (not just on its outline) hits it.
pub fn should_test_inside(element: &Element) -> bool {
    if is_arrow_element(element) {
        return false;
    }
    let is_draggable_from_inside = (has_background(element.type_name())
        && !is_transparent(&element.background_color))
        || has_bound_text_element(element)
        || is_iframe_like_element(element)
        || is_text_element(element);

    if matches!(
        element.data,
        ElementData::Line { .. } | ElementData::Freedraw(_)
    ) {
        return is_draggable_from_inside && is_path_a_loop(element.points().unwrap_or(&[]), 1.0);
    }
    is_draggable_from_inside || is_image_element(element)
}

/// `FrameNameBounds` (`types.ts`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameNameBounds {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub angle: f64,
}

/// Arguments of [`hit_element_itself`] (`HitTestArgs` in `collision.ts`).
#[derive(Clone, Copy, Debug)]
pub struct HitTestArgs<'a> {
    pub point: Point,
    pub element: &'a Element,
    pub threshold: f64,
    pub elements_map: ElementsMap<'a>,
    pub frame_name_bound: Option<FrameNameBounds>,
    pub override_should_test_inside: bool,
}

/// `hitElementItself(args)` (`collision.ts`): whether `point` hits the
/// element: its outline within `threshold`, or its inside if it is
/// filled (or `override_should_test_inside`), or the frame's name.
pub fn hit_element_itself(args: HitTestArgs<'_>) -> bool {
    let HitTestArgs {
        point,
        element,
        threshold,
        elements_map,
        frame_name_bound,
        override_should_test_inside,
    } = args;

    let hit_frame_name = frame_name_bound.is_some_and(|f| {
        is_point_within_bounds(
            [f.x - threshold, f.y - threshold],
            point,
            [f.x + f.width + threshold, f.y + f.height + threshold],
        )
    });

    // Hit test against the extended, rotated bounding box of the element first
    let bounds = get_element_bounds(element, elements_map, true);
    let hit_bounds = is_point_in_rotated_bounds(
        point,
        bounds,
        element.angle,
        // Freedraw bounds follow the centerline points, but the ink extends past them
        if is_free_draw_element(element) {
            threshold + get_freedraw_max_stroke_radius(element)
        } else {
            threshold
        },
    );
    if !hit_bounds && !hit_frame_name {
        return false;
    }

    // an arrow label's stored coords can be stale
    let accurate;
    let element = if is_text_element(element) {
        accurate = get_text_element_with_accurate_position(element, elements_map);
        &accurate
    } else {
        element
    };

    let hit_element = if override_should_test_inside || should_test_inside(element) {
        is_point_in_element(point, element, elements_map)
            || is_point_on_element_outline(point, element, elements_map, threshold)
    } else {
        is_point_on_element_outline(point, element, elements_map, threshold)
    };

    hit_element || hit_frame_name
}

/// `getTextElementWithAccuratePosition` (`textElement.ts`): an arrow
/// label with the position derived from its arrow.
fn get_text_element_with_accurate_position(
    element: &Element,
    elements_map: ElementsMap<'_>,
) -> Element {
    let mut out = element.clone();
    if let Some(container) = get_container_element(element, elements_map) {
        if is_arrow_element(container) {
            [out.x, out.y] = lee::get_bound_text_element_position(container, element, elements_map);
        }
    }
    out
}

/// `isPointInRotatedBounds` (`collision.ts`).
fn is_point_in_rotated_bounds(point: Point, bounds: Bounds, angle: f64, tolerance: f64) -> bool {
    let adjusted_point = if angle == 0.0 {
        point
    } else {
        point_rotate_rads(point, get_center_for_bounds(bounds), -angle)
    };
    is_point_within_bounds(
        [bounds[0] - tolerance, bounds[1] - tolerance],
        adjusted_point,
        [bounds[2] + tolerance, bounds[3] + tolerance],
    )
}

/// `hitElementBoundingBox(point, element, elementsMap, tolerance)` (`collision.ts`).
pub fn hit_element_bounding_box(
    point: Point,
    element: &Element,
    elements_map: ElementsMap<'_>,
    tolerance: f64,
) -> bool {
    let bounds = get_element_bounds(element, elements_map, true);
    is_point_in_rotated_bounds(point, bounds, element.angle, tolerance)
}

/// `hitElementBoundingBoxOnly(hitArgs, elementsMap)` (`collision.ts`):
/// whether `point` is in the element's bounding box but hits neither the
/// element itself nor its bound text.
pub fn hit_element_bounding_box_only(args: HitTestArgs<'_>, elements_map: ElementsMap<'_>) -> bool {
    !hit_element_itself(args)
        // bound text is considered part of the element (even if it's outside the bounding box)
        && !hit_element_bound_text(args.point, args.element, elements_map)
        && hit_element_bounding_box(args.point, args.element, elements_map, 0.0)
}

/// `hitElementBoundText(point, element, elementsMap)` (`collision.ts`):
/// whether `point` is inside the element's bound text.
pub fn hit_element_bound_text(
    point: Point,
    element: &Element,
    elements_map: ElementsMap<'_>,
) -> bool {
    let Some(candidate) = get_bound_text_element(element, elements_map) else {
        return false;
    };
    let bound_text_element = get_text_element_with_accurate_position(candidate, elements_map);
    is_point_in_element(point, &bound_text_element, elements_map)
}

/// `intersectElementWithLineSegment(element, elementsMap, line, offset,
/// onlyFirst)` (`collision.ts`): where `line` crosses the element's outline
/// grown by `offset`.
pub fn intersect_element_with_line_segment(
    element: &Element,
    elements_map: ElementsMap<'_>,
    line: LineSegment,
    offset: f64,
    only_first: bool,
) -> Vec<Point> {
    // cheap check against the axis-aligned bounding box first
    let intersector_bounds = [
        jsmath::min(line[0][0] - offset, line[1][0] - offset),
        jsmath::min(line[0][1] - offset, line[1][1] - offset),
        jsmath::max(line[0][0] + offset, line[1][0] + offset),
        jsmath::max(line[0][1] + offset, line[1][1] + offset),
    ];
    let element_bounds = get_element_bounds(element, elements_map, false);
    if !do_bounds_intersect(intersector_bounds, element_bounds) {
        return Vec::new();
    }

    match &element.data {
        ElementData::Rectangle
        | ElementData::StickyNote { .. }
        | ElementData::Image(_)
        | ElementData::Text(_)
        | ElementData::Iframe
        | ElementData::Embeddable
        | ElementData::Frame { .. }
        | ElementData::Selection
        | ElementData::MagicFrame { .. } => intersect_rectanguloid_with_line_segment(
            element,
            elements_map,
            line,
            offset,
            only_first,
        ),
        ElementData::Diamond => {
            intersect_diamond_with_line_segment(element, elements_map, line, offset, only_first)
        }
        ElementData::Ellipse => {
            intersect_ellipse_with_line_segment(element, elements_map, line, offset)
        }
        ElementData::Line { .. } | ElementData::Freedraw(_) | ElementData::Arrow(_) => {
            intersect_linear_or_free_draw_with_line_segment(element, line, elements_map, only_first)
        }
        ElementData::Unknown(_) => Vec::new(),
    }
}

/// `CURVE_BOUNDS_EPSILON` (`collision.ts`).
const CURVE_BOUNDS_EPSILON: f64 = 1e-6;

/// `curveIntersections` (`collision.ts`).
fn curve_intersections(
    curves: &[Curve],
    segment: LineSegment,
    intersections: &mut Vec<Point>,
    center: Point,
    angle: f64,
    only_first: bool,
) {
    // pad so a segment through the joint of two curves still overlaps them
    let b2 = [
        jsmath::min(segment[0][0], segment[1][0]) - CURVE_BOUNDS_EPSILON,
        jsmath::min(segment[0][1], segment[1][1]) - CURVE_BOUNDS_EPSILON,
        jsmath::max(segment[0][0], segment[1][0]) + CURVE_BOUNDS_EPSILON,
        jsmath::max(segment[0][1], segment[1][1]) + CURVE_BOUNDS_EPSILON,
    ];
    for c in curves {
        let b1 = get_cubic_bezier_curve_bound(c[0], c[1], c[2], c[3]);
        if !do_bounds_intersect(b1, b2) {
            continue;
        }
        let hits = curve_intersect_line_segment(c, &segment, None, None);
        if !hits.is_empty() {
            for j in hits {
                intersections.push(point_rotate_rads(j, center, angle));
            }
            if only_first {
                return;
            }
        }
    }
}

/// `lineIntersections` (`collision.ts`).
fn line_intersections(
    lines: &[LineSegment],
    segment: LineSegment,
    intersections: &mut Vec<Point>,
    center: Point,
    angle: f64,
    only_first: bool,
) {
    for l in lines {
        if let Some(intersection) = line_segment_intersection_points(*l, segment, None) {
            intersections.push(point_rotate_rads(intersection, center, angle));
            if only_first {
                return;
            }
        }
    }
}

/// `intersectLinearOrFreeDrawWithLineSegment` (`collision.ts`). The
/// decomposition is already rotated.
fn intersect_linear_or_free_draw_with_line_segment(
    element: &Element,
    segment: LineSegment,
    elements_map: ElementsMap<'_>,
    only_first: bool,
) -> Vec<Point> {
    let (lines, curves) = deconstruct_linear_or_free_draw_element(element, elements_map);
    let mut intersections = Vec::new();

    for l in &lines {
        if let Some(intersection) = line_segment_intersection_points(*l, segment, None) {
            intersections.push(intersection);
            if only_first {
                return intersections;
            }
        }
    }

    for c in &curves {
        let b1 = get_cubic_bezier_curve_bound(c[0], c[1], c[2], c[3]);
        let b2 = [
            jsmath::min(segment[0][0], segment[1][0]),
            jsmath::min(segment[0][1], segment[1][1]),
            jsmath::max(segment[0][0], segment[1][0]),
            jsmath::max(segment[0][1], segment[1][1]),
        ];
        if !do_bounds_intersect(b1, b2) {
            continue;
        }
        let hits = curve_intersect_line_segment(c, &segment, None, Some(10));
        if !hits.is_empty() {
            intersections.extend(hits);
            if only_first {
                return intersections;
            }
        }
    }
    intersections
}

/// `intersectRectanguloidWithLineSegment` (`collision.ts`).
fn intersect_rectanguloid_with_line_segment(
    element: &Element,
    elements_map: ElementsMap<'_>,
    segment: LineSegment,
    offset: f64,
    only_first: bool,
) -> Vec<Point> {
    let center = element_center_point(element, elements_map, 0.0, 0.0);
    // rotate the segment the other way instead of rotating the rectangle
    let rotated_a = point_rotate_rads(segment[0], center, -element.angle);
    let rotated_b = point_rotate_rads(segment[1], center, -element.angle);
    let rotated_intersector = line_segment(rotated_a, rotated_b);

    let (sides, corners) = deconstruct_rectanguloid_element(element, offset);
    let mut intersections = Vec::new();
    line_intersections(
        &sides,
        rotated_intersector,
        &mut intersections,
        center,
        element.angle,
        only_first,
    );
    if only_first && !intersections.is_empty() {
        return intersections;
    }
    curve_intersections(
        &corners,
        rotated_intersector,
        &mut intersections,
        center,
        element.angle,
        only_first,
    );
    intersections
}

/// `intersectDiamondWithLineSegment` (`collision.ts`).
fn intersect_diamond_with_line_segment(
    element: &Element,
    elements_map: ElementsMap<'_>,
    l: LineSegment,
    offset: f64,
    only_first: bool,
) -> Vec<Point> {
    let center = element_center_point(element, elements_map, 0.0, 0.0);
    let rotated_a = point_rotate_rads(l[0], center, -element.angle);
    let rotated_b = point_rotate_rads(l[1], center, -element.angle);
    let rotated_intersector = line_segment(rotated_a, rotated_b);

    let (sides, corners) = deconstruct_diamond_element(element, offset);
    let mut intersections = Vec::new();
    line_intersections(
        &sides,
        rotated_intersector,
        &mut intersections,
        center,
        element.angle,
        only_first,
    );
    if only_first && !intersections.is_empty() {
        return intersections;
    }
    curve_intersections(
        &corners,
        rotated_intersector,
        &mut intersections,
        center,
        element.angle,
        only_first,
    );
    intersections
}

/// `intersectEllipseWithLineSegment` (`collision.ts`).
fn intersect_ellipse_with_line_segment(
    element: &Element,
    elements_map: ElementsMap<'_>,
    l: LineSegment,
    offset: f64,
) -> Vec<Point> {
    let center = element_center_point(element, elements_map, 0.0, 0.0);
    let rotated_a = point_rotate_rads(l[0], center, -element.angle);
    let rotated_b = point_rotate_rads(l[1], center, -element.angle);
    ellipse_segment_intercept_points(
        &ellipse(
            center,
            element.width / 2.0 + offset,
            element.height / 2.0 + offset,
        ),
        &line_segment(rotated_a, rotated_b),
    )
    .into_iter()
    .map(|p| point_rotate_rads(p, center, element.angle))
    .collect()
}

/// `isPointOnElementOutline(point, element, elementsMap, tolerance)` (`collision.ts`).
fn is_point_on_element_outline(
    point: Point,
    element: &Element,
    elements_map: ElementsMap<'_>,
    tolerance: f64,
) -> bool {
    distance_to_element(element, elements_map, point) <= tolerance
}

/// `isPointInElement(point, element, elementsMap)` (`collision.ts`):
/// strictly inside the element's outline (odd number of crossings); for a
/// closed freedraw stroke, inside its fill.
pub fn is_point_in_element(point: Point, element: &Element, elements_map: ElementsMap<'_>) -> bool {
    if (is_linear_element(element) || is_free_draw_element(element))
        && !is_path_a_loop(element.points().unwrap_or(&[]), 1.0)
    {
        // There isn't any "inside" for a non-looping path
        return false;
    }
    if is_free_draw_element(element) {
        // Test before the rotated-bounds check below: the smoothed fill can
        // bulge past the recorded points, and how much of it those bounds
        // would clip depends on the angle. An asymmetric loop's rotated
        // bounds center is also not its rotation pivot.
        let [x1, y1, x2, y2] = get_element_bounds(element, elements_map, true);
        let [px, py] = point_rotate_rads(point, [(x1 + x2) / 2.0, (y1 + y2) / 2.0], -element.angle);
        // The fill follows the centerline rather than the stroke outline, and
        // uses the same even-odd rule as RoughJS's filled curves.
        return polygon_includes_point(
            [px - element.x, py - element.y],
            &get_freedraw_fill_polygon(element),
        );
    }

    let [x1, y1, x2, y2] = get_element_bounds(element, elements_map, false);
    if !is_point_within_bounds([x1, y1], point, [x2, y2]) {
        return false;
    }

    let center = [(x1 + x2) / 2.0, (y1 + y2) / 2.0];
    let other_point = point_from_vector(
        vector_scale(
            vector_normalize(vector_from_point_with(point, center, Some(0.1), [0.0, 1.0])),
            jsmath::max(element.width, element.height) * 2.0,
        ),
        center,
    );
    let intersector = line_segment(point, other_point);
    let all = intersect_element_with_line_segment(element, elements_map, intersector, 0.0, false);
    // dedupe (`findIndex(pointsEqual) === pos`)
    let unique = all
        .iter()
        .enumerate()
        .filter(|(pos, p)| all.iter().position(|q| points_equal_default(*q, **p)) == Some(*pos))
        .count();
    unique % 2 == 1
}

/// `isPointClippedByEnclosingFrame(element, point, elementsMap)`
/// (`collision.ts`): frame children are clipped to their enclosing frame, so
/// a point outside the frame cannot hit them.
fn is_point_clipped_by_enclosing_frame(
    element: &Element,
    point: Point,
    elements_map: ElementsMap<'_>,
) -> bool {
    let Some(frame_id) = element.frame_id.as_deref() else {
        return false;
    };
    elements_map.get(frame_id).is_some_and(|frame| {
        is_frame_like_element(frame)
            && !point_inside_bounds(point, get_element_bounds(frame, elements_map, false))
    })
}

/// `bindableElementBorderDistanceIfClose(element, point, elementsMap,
/// tolerance)` (`collision.ts`): the distance from the point to the
/// element's outline, positive inside and negative outside, or `-∞` when
/// it's farther out than `tolerance` (or inside a frame).
fn bindable_element_border_distance_if_close(
    element: &Element,
    point: Point,
    elements_map: ElementsMap<'_>,
    tolerance: f64,
) -> f64 {
    // PERF: Run a cheap test to see if the binding element
    // is even close to the element
    let [x, y] = point;
    let t = jsmath::max(1.0, tolerance);
    let bounds = [x - t, y - t, x + t, y + t];
    let element_bounds = get_element_bounds(element, elements_map, false);
    if !do_bounds_intersect(bounds, element_bounds) {
        return f64::NEG_INFINITY;
    }

    let is_inside = is_point_in_element(point, element, elements_map);
    // frames are only bindable from the outside, so arrows ending inside
    // a frame can bind to its children (or stay unbound)
    if is_inside && is_frame_like_element(element) {
        return f64::NEG_INFINITY;
    }

    let distance = distance_to_element(element, elements_map, point);
    if is_inside {
        return distance;
    }
    if distance > tolerance {
        f64::NEG_INFINITY
    } else {
        -distance
    }
}

/// `isPointInBindingArea(point, element, elementsMap, zoom)`
/// (`collision.ts`): whether an arrow endpoint at the point could bind to the
/// element: inside it, or within binding distance of its outline. Unlike
/// the binding hit test, it ignores frame clipping. `zoom` is `zoom.value`.
pub fn is_point_in_binding_area(
    point: Point,
    element: &Element,
    elements_map: ElementsMap<'_>,
    zoom: f64,
) -> bool {
    let max_distance = max_binding_distance_simple(Some(zoom));
    bindable_element_border_distance_if_close(element, point, elements_map, max_distance)
        > -max_distance
}

/// `isOpaqueForBinding(element)` (`collision.ts`): whether the element hides
/// what is behind it from binding: images, and filled shapes.
pub fn is_opaque_for_binding(element: &Element) -> bool {
    is_image_element(element)
        || (has_background(element.type_name()) && !is_transparent(&element.background_color))
}

/// `getBindingCandidates(point, elements, elementsMap, zoom)`
/// (`collision.ts`): the bindable elements within binding distance of the
/// point, front to back, with their distance to the outline (positive
/// inside, negative outside). Stops at the first opaque element containing
/// the point, since it hides everything behind it. Locked elements can't be
/// bound to, but still hide what is behind them.
///
/// The elements are `elements_map`'s, in order (`scene.getNonDeletedElements()`).
fn get_binding_candidates<'a>(
    point: Point,
    elements_map: ElementsMap<'a>,
    zoom: f64,
) -> Vec<(&'a Element, f64)> {
    let max_distance = max_binding_distance_simple(Some(zoom));
    let mut candidates = Vec::new();
    // A frame's children sit just below it in z-order, so a frame's background
    // can't end the search: it only hides the non-children behind it
    let mut occluding_frame_id: Option<&str> = None;
    let elements: Vec<&'a Element> = elements_map.values().collect();
    // front (end of the array) to back
    for &element in elements.iter().rev() {
        if let Some(frame_id) = occluding_frame_id {
            if element.frame_id.as_deref() != Some(frame_id) {
                continue;
            }
        }
        if !is_bindable_element(element, true) {
            continue;
        }
        if is_frame_like_element(element)
            && is_opaque_for_binding(element)
            && is_point_in_element(point, element, elements_map)
        {
            occluding_frame_id = Some(&element.id);
        }
        if is_point_clipped_by_enclosing_frame(element, point, elements_map) {
            continue;
        }
        let distance =
            bindable_element_border_distance_if_close(element, point, elements_map, max_distance);
        if distance > -max_distance {
            if !element.locked {
                candidates.push((element, distance));
            }
            if distance >= 0.0 && is_opaque_for_binding(element) {
                break;
            }
        }
    }
    candidates
}

/// `isPointInsideBindable(point, element, elementsMap)` (`collision.ts`):
/// inside the element and not clipped away by the frame enclosing it.
pub fn is_point_inside_bindable(
    point: Point,
    element: &Element,
    elements_map: ElementsMap<'_>,
) -> bool {
    !is_point_clipped_by_enclosing_frame(element, point, elements_map)
        && is_point_in_element(point, element, elements_map)
}

/// `getEnclosingBindableElements(point, elements, elementsMap)`
/// (`collision.ts`): the bindable non-frame elements containing the point,
/// front to back, including those behind an opaque one.
fn get_enclosing_bindable_elements<'a>(
    point: Point,
    elements_map: ElementsMap<'a>,
) -> Vec<&'a Element> {
    let mut enclosing = Vec::new();
    let mut occluding_frame_id: Option<&str> = None;
    let elements: Vec<&'a Element> = elements_map.values().collect();
    for &element in elements.iter().rev() {
        if let Some(frame_id) = occluding_frame_id {
            if element.frame_id.as_deref() != Some(frame_id) {
                continue;
            }
        }
        if !is_bindable_element(element, true) {
            continue;
        }
        if is_frame_like_element(element) {
            if is_opaque_for_binding(element) && is_point_in_element(point, element, elements_map) {
                occluding_frame_id = Some(&element.id);
            }
            continue;
        }
        if !element.locked && is_point_inside_bindable(point, element, elements_map) {
            enclosing.push(element);
        }
    }
    enclosing
}

/// `getElbowDragEnclosingIds(point, draggedBinding, elements, elementsMap,
/// zoom)` (`collision.ts`): the shapes enclosing an elbow arrow endpoint at
/// the start of a creation or endpoint drag gesture, which stay eligible for
/// inside-binding until the gesture finishes; `None` when no shape encloses
/// it.
///
/// Only the shape the gesture starts in and the shapes enclosing it count:
/// the endpoint's bound shape, or for an unbound endpoint the shape the
/// binding hit test picks there. An orbiting end sits in its shape's binding
/// gap, outside the shape, so that shape itself doesn't count.
pub fn get_elbow_drag_enclosing_ids(
    point: Point,
    dragged_binding: Option<&Binding>,
    elements_map: ElementsMap<'_>,
    zoom: f64,
) -> Option<Vec<String>> {
    let candidates = get_enclosing_bindable_elements(point, elements_map);
    // PERF: Skip the hit test below when nothing encloses the point
    if candidates.is_empty() {
        return None;
    }
    let start_element = match dragged_binding {
        Some(b) => elements_map.get(&b.element_id),
        None => get_hovered_element_for_binding(point, elements_map, zoom),
    }
    .filter(|e| is_bindable_element(e, true))?;
    let enclosing: Vec<String> = candidates
        .into_iter()
        .filter(|element| {
            if element.id == start_element.id {
                !dragged_binding.is_some_and(|b| b.mode == BindMode::Orbit)
            } else {
                is_bindable_element_inside_other_bindable(start_element, element, elements_map)
            }
        })
        .map(|e| e.id.clone())
        .collect();
    (!enclosing.is_empty()).then_some(enclosing)
}

/// `getAllHoveredElementAtPoint(point, elements, elementsMap, zoom)`
/// (`collision.ts`): every element an arrow endpoint at the point could bind
/// to, front to back. Always includes [`get_hovered_element_for_binding`]'s.
pub fn get_all_hovered_element_at_point<'a>(
    point: Point,
    elements_map: ElementsMap<'a>,
    zoom: f64,
) -> Vec<&'a Element> {
    get_binding_candidates(point, elements_map, zoom)
        .into_iter()
        .map(|(e, _)| e)
        .collect()
}

/// `getHoveredElementForBinding(point, elements, elementsMap, zoom)`
/// (`collision.ts`): the element an arrow endpoint at the point binds to:
/// the one whose outline is closest, unless the point is inside a smaller
/// element overlapping it. The elements are `elements_map`'s, in order;
/// `zoom` is `zoom.value`.
pub fn get_hovered_element_for_binding<'a>(
    point: Point,
    elements_map: ElementsMap<'a>,
    zoom: f64,
) -> Option<&'a Element> {
    let mut candidates = get_binding_candidates(point, elements_map, zoom);
    match candidates.len() {
        0 => return None,
        1 => return Some(candidates[0].0),
        _ => {}
    }
    // (a stable sort, as `Array.prototype.sort`)
    candidates.sort_by(|a, b| {
        (a.1.abs() - b.1.abs())
            .partial_cmp(&0.0)
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    let (candidate, candidate_distance) = candidates[0];
    let [cx1, cy1, cx2, cy2] = get_element_bounds(candidate, elements_map, false);
    let candidate_area = jsmath::max(0.00001, (cx2 - cx1).abs() * (cy2 - cy1).abs());
    // A smaller element overlapping the closest one takes precedence, but only
    // when the point is inside it: otherwise the closest outline wins
    let overlap = candidates.iter().find(|(element, distance)| {
        if std::ptr::eq(*element, candidate) || *distance < 0.0 {
            return false;
        }
        let [x1, y1, x2, y2] = get_element_bounds(element, elements_map, false);
        let overlap_width = jsmath::max(0.0, jsmath::min(x2, cx2) - jsmath::max(x1, cx1));
        let overlap_height = jsmath::max(0.0, jsmath::min(y2, cy2) - jsmath::max(y1, cy1));
        let area = jsmath::max(0.00001, (x2 - x1).abs() * (y2 - y1).abs());
        let overlap_percent = (overlap_height * overlap_width) / area;
        let relative_area = area / candidate_area;
        overlap_percent > 0.25 && relative_area < 0.75
    });

    match overlap {
        Some((element, _)) if candidate_distance >= 0.0 => Some(element),
        _ => Some(candidate),
    }
}

/// `isBindableElementInsideOtherBindable(innerElement, outerElement,
/// elementsMap)` (`collision.ts`): whether the inner element's corners (its
/// extremes for diamonds and ellipses), pulled in by 5% of its size, are all
/// inside the outer element.
pub fn is_bindable_element_inside_other_bindable(
    inner_element: &Element,
    outer_element: &Element,
    elements_map: ElementsMap<'_>,
) -> bool {
    let corner_points = |element: &Element, offset: f64| -> Vec<Point> {
        let (x, y, width, height, angle) = (
            element.x,
            element.y,
            element.width,
            element.height,
            element.angle,
        );
        let center = element_center_point(element, elements_map, 0.0, 0.0);
        let corners: Vec<Point> = match element.data {
            ElementData::Diamond => {
                // Diamond has 4 corner points at the middle of each side
                let [top_x, top_y, right_x, right_y, bottom_x, bottom_y, left_x, left_y] =
                    get_diamond_points(element);
                vec![
                    [x + top_x, y + top_y - offset],
                    [x + right_x + offset, y + right_y],
                    [x + bottom_x, y + bottom_y + offset],
                    [x + left_x - offset, y + left_y],
                ]
            }
            ElementData::Ellipse => {
                // the extremes (top, right, bottom, left)
                let cx = x + width / 2.0;
                let cy = y + height / 2.0;
                let rx = width / 2.0;
                let ry = height / 2.0;
                vec![
                    [cx, cy - ry - offset],
                    [cx + rx + offset, cy],
                    [cx, cy + ry + offset],
                    [cx - rx - offset, cy],
                ]
            }
            _ => vec![
                [x - offset, y - offset],
                [x + width + offset, y - offset],
                [x + width + offset, y + height + offset],
                [x - offset, y + height + offset],
            ],
        };
        corners
            .into_iter()
            .map(|corner| point_rotate_rads(corner, center, angle))
            .collect()
    };

    // 5% offset
    let offset = -jsmath::max(inner_element.width, inner_element.height) / 20.0;
    corner_points(inner_element, offset)
        .into_iter()
        .all(|corner| is_point_in_element(corner, outer_element, elements_map))
}
