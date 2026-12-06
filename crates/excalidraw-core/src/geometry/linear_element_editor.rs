//! The static geometry helpers of `LinearElementEditor`
//! (`packages/element/src/linearElementEditor.ts`): point coordinates,
//! label placement along the path, and `movePoints`. The editor's pointer
//! handling (instance state, dragging, adding points) is not ported.
//!
//! Upstream memoizes label positions and path metrics per element version;
//! we compute on demand.

use std::collections::BTreeMap;

use super::bounds::{get_element_points_coords, get_grid_point, Bounds};
use super::math::{
    bezier_equation, clamp, curve_closest_parameter, curve_length, curve_length_at_parameter,
    curve_point_at_length, line_segment_closest_parameter, line_segment_point_at, point_center,
    point_distance, point_rotate_rads, Point,
};
use super::type_checks::{
    get_bound_text_element, is_arrow_element, is_elbow_arrow, is_line_element, ElementsMap,
};
use super::utils::{
    deconstruct_linear_or_free_draw_element, get_linear_element_path_segments, LinearPathSegment,
};
use crate::env::Env;
use crate::model::{binding_json, points_json, Binding, Element, ElementData, JsonMap};
use crate::mutate::{bump_version, mutate_element, scene_mutate_element, size_from_points};
use crate::rough::{get_curve_path_ops, get_min_max_xy_from_curve_path_ops, jsmath};

/// One entry of `PointsPositionUpdates` (`types.ts`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PointUpdate {
    pub point: Point,
    pub is_dragging: bool,
}

impl PointUpdate {
    pub fn new(point: Point) -> Self {
        Self {
            point,
            is_dragging: false,
        }
    }
}

/// `PointsPositionUpdates` (`types.ts`): new local positions by point index.
pub type PointsPositionUpdates = BTreeMap<usize, PointUpdate>;

/// The `otherUpdates` of `movePoints`: `None` leaves a binding as it is,
/// `Some(None)` sets it to `null`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BindingUpdates {
    pub start_binding: Option<Option<Binding>>,
    pub end_binding: Option<Option<Binding>>,
}

/// The `options` of `movePoints` that apply to non-elbow linear elements.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MovePointsOptions {
    /// keep the points between the first and last where they are (in
    /// scene coordinates) when the first point moves
    pub move_mid_points_with_element: bool,
}

/// `LinearElementEditor.getPointGlobalCoordinates(element, p, elementsMap)`:
/// the scene position of the local point `p`.
pub fn get_point_global_coordinates(
    element: &Element,
    p: Point,
    elements_map: ElementsMap<'_>,
) -> Point {
    let [x1, y1, x2, y2, _, _] = get_element_absolute_coords(element, elements_map, false);
    let cx = (x1 + x2) / 2.0;
    let cy = (y1 + y2) / 2.0;
    point_rotate_rads(
        [element.x + p[0], element.y + p[1]],
        [cx, cy],
        element.angle,
    )
}

/// `LinearElementEditor.getPointsGlobalCoordinates(element, elementsMap)`.
pub fn get_points_global_coordinates(
    element: &Element,
    elements_map: ElementsMap<'_>,
) -> Vec<Point> {
    let [x1, y1, x2, y2, _, _] = get_element_absolute_coords(element, elements_map, false);
    let cx = (x1 + x2) / 2.0;
    let cy = (y1 + y2) / 2.0;
    element
        .points()
        .unwrap_or(&[])
        .iter()
        .map(|p| {
            point_rotate_rads(
                [element.x + p[0], element.y + p[1]],
                [cx, cy],
                element.angle,
            )
        })
        .collect()
}

/// `LinearElementEditor.getPointAtIndexGlobalCoordinates(element,
/// indexMaybeFromEnd, elementsMap)`: `-1` is the last point. A missing point
/// gives the element's `x`/`y`.
pub fn get_point_at_index_global_coordinates(
    element: &Element,
    index_maybe_from_end: isize,
    elements_map: ElementsMap<'_>,
) -> Point {
    let points = element.points().unwrap_or(&[]);
    let index = if index_maybe_from_end < 0 {
        points.len() as isize + index_maybe_from_end
    } else {
        index_maybe_from_end
    };
    let [_, _, _, _, cx, cy] = get_element_absolute_coords(element, elements_map, false);
    let center = [cx, cy];
    let p = usize::try_from(index).ok().and_then(|i| points.get(i));
    match p {
        Some(p) => point_rotate_rads([element.x + p[0], element.y + p[1]], center, element.angle),
        None => point_rotate_rads([element.x, element.y], center, element.angle),
    }
}

/// `LinearElementEditor.pointFromAbsoluteCoords(element, absoluteCoords,
/// elementsMap)`: the local point at a scene position.
pub fn point_from_absolute_coords(
    element: &Element,
    absolute_coords: Point,
    elements_map: ElementsMap<'_>,
) -> Point {
    if is_elbow_arrow(element) {
        // No rotation for elbow arrows
        return [
            absolute_coords[0] - element.x,
            absolute_coords[1] - element.y,
        ];
    }
    let [x1, y1, x2, y2, _, _] = get_element_absolute_coords(element, elements_map, false);
    let cx = (x1 + x2) / 2.0;
    let cy = (y1 + y2) / 2.0;
    let [x, y] = point_rotate_rads(absolute_coords, [cx, cy], -element.angle);
    [x - element.x, y - element.y]
}

/// `LinearElementEditor.createPointAt(element, elementsMap, scenePointerX,
/// scenePointerY, gridSize)`: the local point at a scene position, snapped
/// to the grid.
pub fn create_point_at(
    element: &Element,
    elements_map: ElementsMap<'_>,
    scene_x: f64,
    scene_y: f64,
    grid_size: Option<f64>,
) -> Point {
    let pointer_on_grid = get_grid_point(scene_x, scene_y, grid_size);
    let [x1, y1, x2, y2, _, _] = get_element_absolute_coords(element, elements_map, false);
    let cx = (x1 + x2) / 2.0;
    let cy = (y1 + y2) / 2.0;
    let [rotated_x, rotated_y] = point_rotate_rads(pointer_on_grid, [cx, cy], -element.angle);
    [rotated_x - element.x, rotated_y - element.y]
}

/// `LinearElementEditor.getNormalizeElementPointsAndCoords(element)`: the
/// points moved so the first is `[0, 0]`, and the `(x, y)` that keeps them
/// in place.
pub fn get_normalize_element_points_and_coords(element: &Element) -> (Vec<Point>, f64, f64) {
    let points = element.points().unwrap_or(&[]);
    let Some(&[offset_x, offset_y]) = points.first() else {
        return (Vec::new(), element.x, element.y);
    };
    (
        points
            .iter()
            .map(|p| [p[0] - offset_x, p[1] - offset_y])
            .collect(),
        element.x + offset_x,
        element.y + offset_y,
    )
}

/// `LinearElementEditor.getSegmentMidPoint(element, index, elementsMap)`:
/// the middle of segment `index - 1` (by arc length for curves). `None`
/// where upstream's invariants throw.
pub fn get_segment_mid_point(
    element: &Element,
    index: usize,
    elements_map: ElementsMap<'_>,
) -> Option<Point> {
    if is_elbow_arrow(element) {
        let points = element.points()?;
        let p = point_center(*points.get(index.checked_sub(1)?)?, *points.get(index)?);
        return Some([element.x + p[0], element.y + p[1]]);
    }
    let (lines, curves) = deconstruct_linear_or_free_draw_element(element, elements_map);
    if !lines.is_empty() {
        if !curves.is_empty() {
            return None;
        }
        let segment = lines.get(index.checked_sub(1)?)?;
        return Some(point_center(segment[0], segment[1]));
    }
    let segment = curves.get(index.checked_sub(1)?)?;
    Some(curve_point_at_length(segment, 0.5, None))
}

/// `LinearElementEditor.getBoundTextElementCenter(element, elementsMap)`:
/// the point a label centers on: the middle point, or the middle of the
/// middle segment.
pub fn get_bound_text_element_center(element: &Element, elements_map: ElementsMap<'_>) -> Point {
    let points = element.points().unwrap_or(&[]);
    if points.len() % 2 == 1 {
        let index = points.len() / 2;
        return get_point_global_coordinates(element, points[index], elements_map);
    }
    let index = (points.len() / 2).wrapping_sub(1);
    // DEVIATION: upstream throws (invariant) where there is no such segment;
    // we fall back to the element's position
    get_segment_mid_point(element, index.wrapping_add(1), elements_map)
        .unwrap_or([element.x, element.y])
}

/// `LinearPathMetrics` (`linearElementEditor.ts`).
struct LinearElementPathMetrics {
    segments: Vec<LinearPathSegment>,
    lengths: Vec<f64>,
    prefix_sums: Vec<f64>,
    total_length: f64,
}

/// `getLinearElementPathMetrics(element, elementsMap)`.
fn get_linear_element_path_metrics(
    element: &Element,
    elements_map: ElementsMap<'_>,
) -> LinearElementPathMetrics {
    let segments = get_linear_element_path_segments(element, elements_map);
    let lengths: Vec<f64> = segments.iter().map(path_segment_length).collect();
    let mut prefix_sums = vec![0.0; lengths.len() + 1];
    for i in 0..lengths.len() {
        prefix_sums[i + 1] = prefix_sums[i] + lengths[i];
    }
    let total_length = prefix_sums[lengths.len()];
    LinearElementPathMetrics {
        segments,
        lengths,
        prefix_sums,
        total_length,
    }
}

/// `pathSegmentLength`.
fn path_segment_length(segment: &LinearPathSegment) -> f64 {
    match segment {
        LinearPathSegment::Curve(c) => curve_length(c),
        LinearPathSegment::Line(l) => point_distance(l[0], l[1]),
    }
}

/// `pathSegmentClosestParameter`: `(t, distance)`.
fn path_segment_closest_parameter(segment: &LinearPathSegment, point: Point) -> (f64, f64) {
    match segment {
        LinearPathSegment::Curve(c) => {
            let t = curve_closest_parameter(c, point, 1e-3);
            (t, point_distance(point, bezier_equation(c, t)))
        }
        LinearPathSegment::Line(l) => {
            let t = line_segment_closest_parameter(point, *l);
            (t, point_distance(point, line_segment_point_at(*l, t)))
        }
    }
}

/// `pathSegmentLengthAtParameter`.
fn path_segment_length_at_parameter(
    segment: &LinearPathSegment,
    t: f64,
    segment_length: f64,
) -> f64 {
    match segment {
        LinearPathSegment::Curve(c) => curve_length_at_parameter(c, t),
        LinearPathSegment::Line(_) => t * segment_length,
    }
}

/// `pathSegmentPointAtLength`.
fn path_segment_point_at_length(
    segment: &LinearPathSegment,
    fraction: f64,
    segment_length: f64,
) -> Point {
    match segment {
        LinearPathSegment::Curve(c) => curve_point_at_length(c, fraction, Some(segment_length)),
        LinearPathSegment::Line(l) => line_segment_point_at(*l, fraction),
    }
}

/// `LinearElementEditor.getPathLength(element, elementsMap)`.
pub fn get_path_length(element: &Element, elements_map: ElementsMap<'_>) -> f64 {
    get_linear_element_path_metrics(element, elements_map).total_length
}

/// `LinearElementEditor.getPathParameterAtPoint(element, point,
/// elementsMap)`: the path parameter (0–1) of the path point closest to
/// `point`.
pub fn get_path_parameter_at_point(
    element: &Element,
    point: Point,
    elements_map: ElementsMap<'_>,
) -> Option<f64> {
    let m = get_linear_element_path_metrics(element, elements_map);
    if m.segments.is_empty() || m.total_length == 0.0 {
        return None;
    }
    let mut best_distance = f64::INFINITY;
    let mut best_segment_index = 0;
    let mut best_parameter = 0.0;
    for (i, segment) in m.segments.iter().enumerate() {
        let (t, distance) = path_segment_closest_parameter(segment, point);
        if distance < best_distance {
            best_distance = distance;
            best_segment_index = i;
            best_parameter = t;
        }
    }
    let length_within_segment = path_segment_length_at_parameter(
        &m.segments[best_segment_index],
        best_parameter,
        m.lengths[best_segment_index],
    );
    Some(clamp(
        (m.prefix_sums[best_segment_index] + length_within_segment) / m.total_length,
        0.0,
        1.0,
    ))
}

/// `LinearElementEditor.getPointAtPathParameter(container, pathParameter,
/// elementsMap)`: the scene point at a path parameter (0–1).
pub fn get_point_at_path_parameter(
    container: &Element,
    path_parameter: f64,
    elements_map: ElementsMap<'_>,
) -> Option<Point> {
    if !path_parameter.is_finite() {
        return None;
    }
    let m = get_linear_element_path_metrics(container, elements_map);
    if m.segments.is_empty() {
        return None;
    }
    let target_length = clamp(path_parameter, 0.0, 1.0) * m.total_length;
    // the first segment whose end lies at or beyond the target
    let i = (0..m.segments.len())
        .find(|&i| target_length <= m.prefix_sums[i + 1])
        .unwrap_or(m.segments.len() - 1);
    let length_fraction = if m.lengths[i] == 0.0 {
        0.0
    } else {
        clamp((target_length - m.prefix_sums[i]) / m.lengths[i], 0.0, 1.0)
    };
    Some(path_segment_point_at_length(
        &m.segments[i],
        length_fraction,
        m.lengths[i],
    ))
}

/// `LinearElementEditor.getBoundTextElementPosition(element,
/// boundTextElement, elementsMap)`: top-left `[x, y]` of the label of a
/// linear element: at its `labelPosition` along an arrow, else centered on
/// [`get_bound_text_element_center`].
pub fn get_bound_text_element_position(
    element: &Element,
    bound_text_element: &Element,
    elements_map: ElementsMap<'_>,
) -> Point {
    let points = element.points().unwrap_or(&[]);
    if points.len() < 2 {
        return [bound_text_element.x, bound_text_element.y];
    }
    let label_position = bound_text_element
        .text()
        .and_then(|t| t.label_position.as_option().copied());
    if let (true, Some(label_position)) = (is_arrow_element(element), label_position) {
        if let Some(path_point) = get_point_at_path_parameter(element, label_position, elements_map)
        {
            return [
                path_point[0] - bound_text_element.width / 2.0,
                path_point[1] - bound_text_element.height / 2.0,
            ];
        }
    }
    let center = get_bound_text_element_center(element, elements_map);
    [
        center[0] - bound_text_element.width / 2.0,
        center[1] - bound_text_element.height / 2.0,
    ]
}

/// `LinearElementEditor.getMinMaxXYWithBoundText(element, elementsMap,
/// elementBounds, boundTextElement)`: `element_bounds` grown to include the
/// label, as `[x1, y1, x2, y2, cx, cy]` (center of the original bounds).
pub fn get_min_max_xy_with_bound_text(
    element: &Element,
    elements_map: ElementsMap<'_>,
    element_bounds: Bounds,
    bound_text_element: &Element,
) -> [f64; 6] {
    let [mut x1, mut y1, mut x2, mut y2] = element_bounds;
    let cx = (x1 + x2) / 2.0;
    let cy = (y1 + y2) / 2.0;
    let [bound_text_x1, bound_text_y1] =
        get_bound_text_element_position(element, bound_text_element, elements_map);
    let bound_text_x2 = bound_text_x1 + bound_text_element.width;
    let bound_text_y2 = bound_text_y1 + bound_text_element.height;
    let center_point = [cx, cy];
    let a = element.angle;

    let top_left_rotated_point = point_rotate_rads([x1, y1], center_point, a);
    let top_right_rotated_point = point_rotate_rads([x2, y1], center_point, a);

    let counter_top_left = point_rotate_rads([bound_text_x1, bound_text_y1], center_point, -a);
    let counter_top_right = point_rotate_rads([bound_text_x2, bound_text_y1], center_point, -a);
    let counter_bottom_left = point_rotate_rads([bound_text_x1, bound_text_y2], center_point, -a);
    let counter_bottom_right = point_rotate_rads([bound_text_x2, bound_text_y2], center_point, -a);

    let (min, max) = (jsmath::min, jsmath::max);
    if top_left_rotated_point[0] < top_right_rotated_point[0]
        && top_left_rotated_point[1] >= top_right_rotated_point[1]
    {
        x1 = min(x1, counter_bottom_left[0]);
        x2 = max(x2, max(counter_top_right[0], counter_bottom_right[0]));
        y1 = min(y1, counter_top_left[1]);
        y2 = max(y2, counter_bottom_right[1]);
    } else if top_left_rotated_point[0] >= top_right_rotated_point[0]
        && top_left_rotated_point[1] > top_right_rotated_point[1]
    {
        x1 = min(x1, counter_bottom_right[0]);
        x2 = max(x2, max(counter_top_left[0], counter_top_right[0]));
        y1 = min(y1, counter_bottom_left[1]);
        y2 = max(y2, counter_top_right[1]);
    } else if top_left_rotated_point[0] >= top_right_rotated_point[0] {
        x1 = min(x1, counter_top_right[0]);
        x2 = max(x2, counter_bottom_left[0]);
        y1 = min(y1, counter_bottom_right[1]);
        y2 = max(y2, counter_top_left[1]);
    } else if top_left_rotated_point[1] <= top_right_rotated_point[1] {
        x1 = min(x1, min(counter_top_right[0], counter_top_left[0]));
        x2 = max(x2, counter_bottom_right[0]);
        y1 = min(y1, counter_top_right[1]);
        y2 = max(y2, counter_bottom_left[1]);
    }

    [x1, y1, x2, y2, cx, cy]
}

/// `LinearElementEditor.getElementAbsoluteCoords(element, elementsMap,
/// includeBoundText)`: the unrotated bounds of the element's rough curve,
/// as `[x1, y1, x2, y2, cx, cy]`.
pub fn get_element_absolute_coords(
    element: &Element,
    elements_map: ElementsMap<'_>,
    include_bound_text: bool,
) -> [f64; 6] {
    let [min_x, min_y, max_x, max_y] = match super::shape::generate_linear_element_curve(element) {
        // first element is always the curve
        Some(shape) => get_min_max_xy_from_curve_path_ops(get_curve_path_ops(&shape), None),
        // upstream throws on elbow arrows with extreme coordinates (no shape)
        None => [
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ],
    };
    let x1 = min_x + element.x;
    let y1 = min_y + element.y;
    let x2 = max_x + element.x;
    let y2 = max_y + element.y;
    let cx = (x1 + x2) / 2.0;
    let cy = (y1 + y2) / 2.0;

    if include_bound_text {
        if let Some(bound_text_element) = get_bound_text_element(element, elements_map) {
            return get_min_max_xy_with_bound_text(
                element,
                elements_map,
                [x1, y1, x2, y2],
                bound_text_element,
            );
        }
    }
    [x1, y1, x2, y2, cx, cy]
}

/// `LinearElementEditor.movePoints(element, scene, pointUpdates,
/// otherUpdates, options)`: moves points of the linear element at
/// `elements[index]` to new local positions, keeping `points[0]` at
/// `[0, 0]` by shifting `x`/`y` instead.
///
/// Elbow arrows get only their end points updated, and are routed
/// (`updateElbowArrowPoints`) between them.
pub fn move_points(
    elements: &mut [Element],
    index: usize,
    mut point_updates: PointsPositionUpdates,
    other_updates: Option<BindingUpdates>,
    options: MovePointsOptions,
    env: &mut dyn Env,
) {
    let element = &elements[index];
    let points = element.points().unwrap_or(&[]).to_vec();
    let n = points.len();
    let last = n.wrapping_sub(1);

    // if polygon, move start and end points together
    if is_line_element(element) && matches!(element.data, ElementData::Line { polygon: true, .. }) {
        let first_point_update = point_updates.get(&0).copied();
        let last_point_update = point_updates.get(&last).copied();
        if let Some(first) = first_point_update {
            point_updates.insert(last, first);
        } else if let Some(last_update) = last_point_update {
            point_updates.insert(0, last_update);
        }
    }

    // moving the start point moves all the others the opposite way (and
    // x/y along), so that points[0] stays at [0, 0]
    let updated_origin_point = point_updates.get(&0).map_or([0.0, 0.0], |u| u.point);
    let [offset_x, offset_y] = updated_origin_point;

    let next_points: Vec<Point> = if is_elbow_arrow(element) {
        vec![
            point_updates
                .get(&0)
                .map_or(points.first().copied().unwrap_or([0.0, 0.0]), |u| u.point),
            point_updates
                .get(&last)
                .map_or(points.last().copied().unwrap_or([0.0, 0.0]), |u| u.point),
        ]
    } else {
        points
            .iter()
            .enumerate()
            .map(|(idx, p)| {
                let current = point_updates.get(&idx).map_or(*p, |u| u.point);
                if options.move_mid_points_with_element
                    && idx != 0
                    && idx != last
                    && !point_updates.contains_key(&idx)
                {
                    return current;
                }
                [current[0] - offset_x, current[1] - offset_y]
            })
            .collect()
    };

    update_points(
        elements,
        index,
        next_points,
        offset_x,
        offset_y,
        other_updates,
        env,
    );
}

/// `points` with the size upstream's `mutateElement` derives from them
/// (`getSizeFromPoints`, compared even when the points are unchanged).
fn set_points(e: &mut Element, next_points: Vec<Point>) {
    let (width, height) = size_from_points(&next_points);
    e.width = width;
    e.height = height;
    if let Some(p) = e.points_mut() {
        *p = next_points;
    }
}

/// `LinearElementEditor._updatePoints`.
fn update_points(
    elements: &mut [Element],
    index: usize,
    next_points: Vec<Point>,
    offset_x: f64,
    offset_y: f64,
    other_updates: Option<BindingUpdates>,
    env: &mut dyn Env,
) {
    let other_updates = other_updates.unwrap_or_default();
    // a binding object always counts as a change upstream
    let sets_binding_object = matches!(other_updates.start_binding, Some(Some(_)))
        || matches!(other_updates.end_binding, Some(Some(_)));
    let apply_bindings = |e: &mut Element, u: &BindingUpdates| {
        if let Some(l) = e.linear_mut() {
            if let Some(b) = &u.start_binding {
                l.start_binding = b.clone();
            }
            if let Some(b) = &u.end_binding {
                l.end_binding = b.clone();
            }
        }
    };

    if is_elbow_arrow(&elements[index]) {
        // `scene.mutateElement` routes the arrow (`updateElbowArrowPoints`)
        let mut updates = JsonMap::new();
        if let Some(b) = &other_updates.start_binding {
            updates.insert("startBinding".into(), binding_json(b.as_ref()));
        }
        if let Some(b) = &other_updates.end_binding {
            updates.insert("endBinding".into(), binding_json(b.as_ref()));
        }
        updates.insert("points".into(), points_json(&next_points));
        // (cannot fail: the update is well-formed)
        let _ = scene_mutate_element(elements, index, env, &updates);
        return;
    }

    let element = &mut elements[index];

    let next_coords = get_element_points_coords(element, &next_points);
    let prev_coords = get_element_points_coords(element, element.points().unwrap_or(&[]));
    let next_center_x = (next_coords[0] + next_coords[2]) / 2.0;
    let next_center_y = (next_coords[1] + next_coords[3]) / 2.0;
    let prev_center_x = (prev_coords[0] + prev_coords[2]) / 2.0;
    let prev_center_y = (prev_coords[1] + prev_coords[3]) / 2.0;
    let d_x = prev_center_x - next_center_x;
    let d_y = prev_center_y - next_center_y;
    let rotated_offset = point_rotate_rads([offset_x, offset_y], [d_x, d_y], element.angle);
    let x = element.x + rotated_offset[0];
    let y = element.y + rotated_offset[1];
    let changed = mutate_element(element, env, |e| {
        apply_bindings(e, &other_updates);
        set_points(e, next_points);
        e.x = x;
        e.y = y;
    });
    if !changed && sets_binding_object {
        bump_version(element, env, None);
    }
}
