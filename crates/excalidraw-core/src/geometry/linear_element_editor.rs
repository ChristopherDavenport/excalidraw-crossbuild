//! The static geometry helpers of `LinearElementEditor`
//! (`packages/element/src/linearElementEditor.ts`): point coordinates,
//! label placement along the path, `movePoints`, and the point drag with
//! arrow binding (`pointDraggingUpdates`), and the editor's state
//! ([`LinearElementEditor`]) with the hit tests on its handles. The editor's
//! pointer handling and the operations that change points live in
//! `actions::line_editor`.
//!
//! Upstream memoizes label positions and path metrics per element version;
//! we compute on demand.

use std::collections::BTreeMap;

use super::binding::{
    calculate_fixed_point_for_non_elbow_arrow_binding,
    get_binding_strategy_for_dragging_binding_element_endpoints, update_bound_point,
    BindingInitialState, BindingState, BindingStrategy, BindingStrategyOpts, StartOrEnd,
};
use super::bounds::{get_element_points_coords, get_grid_point, Bounds};
use super::elbow_arrow::ElbowArrowOptions;
use super::math::{
    bezier_equation, clamp, curve_closest_parameter, curve_length, curve_length_at_parameter,
    curve_point_at_length, line_segment_closest_parameter, line_segment_point_at, point_center,
    point_distance, point_rotate_rads, points_equal, Point, PRECISION,
};
use super::type_checks::{
    get_bound_text_element, is_arrow_element, is_elbow_arrow, is_line_element, ElementsMap,
};
use super::utils::{
    deconstruct_linear_or_free_draw_element, get_linear_element_path_segments,
    get_snap_outline_mid_point, LinearPathSegment,
};
use crate::env::Env;
use crate::model::{binding_json, points_json, BindMode, Binding, Element, ElementData, JsonMap};
use crate::mutate::{
    bump_version, mutate_element, scene_mutate_element_with_options, size_from_points,
};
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

/// The `options` of `movePoints`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MovePointsOptions {
    /// keep the points between the first and last where they are (in
    /// scene coordinates) when the first point moves
    pub move_mid_points_with_element: bool,
    /// For elbow arrows (see [`ElbowArrowOptions`]): `None` is `undefined`.
    pub is_binding_enabled: Option<bool>,
    /// For elbow arrows: `None` is `undefined`.
    pub is_midpoint_snapping_enabled: Option<bool>,
    /// For elbow arrows: whether the start binds inside the element it's
    /// dragged into.
    pub start_inside: Option<bool>,
    /// For elbow arrows: the same for the end.
    pub end_inside: Option<bool>,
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

    let elbow_options = ElbowArrowOptions {
        is_dragging: point_updates.values().any(|u| u.is_dragging),
        is_binding_enabled: options.is_binding_enabled,
        is_midpoint_snapping_enabled: options.is_midpoint_snapping_enabled,
        start_inside: options.start_inside,
        end_inside: options.end_inside,
    };
    update_points(
        elements,
        index,
        next_points,
        offset_x,
        offset_y,
        other_updates,
        &elbow_options,
        env,
    );
}

/// `points` with the size upstream's `mutateElement` derives from them
/// (`getSizeFromPoints`, compared even when the points are unchanged).
pub(crate) fn set_points(e: &mut Element, next_points: Vec<Point>) {
    let (width, height) = size_from_points(&next_points);
    e.width = width;
    e.height = height;
    if let Some(p) = e.points_mut() {
        *p = next_points;
    }
}

/// `getNormalizedPoints({ points })` then `LinearElementEditor._updatePoints`,
/// as `deletePoints` and `addPoints` move the element by the first point's
/// offset. Doesn't update the scene (the caller does).
pub(crate) fn update_normalized_points(
    elements: &mut [Element],
    index: usize,
    next_points: Vec<Point>,
    env: &mut dyn Env,
) {
    let Some(&[offset_x, offset_y]) = next_points.first() else {
        return;
    };
    let normalized = next_points
        .iter()
        .map(|p| [p[0] - offset_x, p[1] - offset_y])
        .collect();
    update_points(
        elements,
        index,
        normalized,
        offset_x,
        offset_y,
        None,
        &ElbowArrowOptions::default(),
        env,
    );
}

/// `LinearElementEditor._updatePoints`.
#[allow(clippy::too_many_arguments)]
fn update_points(
    elements: &mut [Element],
    index: usize,
    next_points: Vec<Point>,
    offset_x: f64,
    offset_y: f64,
    other_updates: Option<BindingUpdates>,
    elbow_options: &ElbowArrowOptions,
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
        let _ = scene_mutate_element_with_options(elements, index, env, &updates, elbow_options);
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

/// `appState.suggestedBinding`: the element an arrow end being drawn or
/// dragged would bind to, for the editor to highlight.
#[derive(Clone, Debug, PartialEq)]
pub struct SuggestedBinding {
    pub element_id: String,
    /// The side midpoint the end snaps to, if any.
    pub mid_point: Option<Point>,
    /// The end binds inside the element (an elbow arrow), where there are no
    /// midpoints to snap to.
    pub inside: bool,
}

/// `PointMoveOtherUpdates` (`linearElementEditor.ts`): the bindings a point
/// drag sets, and the suggested binding.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PointMoveOtherUpdates {
    /// `None` leaves the binding, `Some(None)` breaks it.
    pub start_binding: Option<Option<Binding>>,
    pub end_binding: Option<Option<Binding>>,
    pub suggested_binding: Option<SuggestedBinding>,
}

/// What `point_dragging_updates` returns.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PointDraggingUpdates {
    pub positions: PointsPositionUpdates,
    pub updates: Option<PointMoveOtherUpdates>,
    /// For elbow arrows (`inside`): whether the dragged end binds inside,
    /// and whether a new arrow's start reverted to orbiting.
    pub start_inside: Option<bool>,
    pub end_inside: Option<bool>,
    /// The element the dragged end is over (`hit`).
    pub hit: Option<String>,
}

/// The editor state `point_dragging_updates` reads (upstream's `app`).
#[derive(Clone, Copy, Debug)]
pub struct PointDraggingContext<'a> {
    /// `app.state`'s binding parts, with the line editor's `initialState`.
    pub binding: BindingState<'a>,
    /// `!!app.state.newElement`.
    pub new_arrow: bool,
    /// `app.getEffectiveGridSize()`.
    pub grid_size: Option<f64>,
    /// `app.state.suggestedBinding`.
    pub suggested_binding: Option<&'a SuggestedBinding>,
    /// `linearElementEditor.pointerOffset`.
    pub pointer_offset: Point,
}

/// `pointDraggingUpdates(selectedPointsIndices, deltaX, deltaY,
/// scenePointerX, scenePointerY, elementsMap, element, elements, app,
/// angleLocked, altKey, linearElementEditor)` (`linearElementEditor.ts`):
/// the selected points moved by the delta and, for an arrow, how its
/// dragged end binds: the new bindings, the suggested binding, and the
/// bound ends moved where their bindings put them. The elements are
/// `elements_map`'s, in order.
#[allow(clippy::too_many_arguments)]
pub fn point_dragging_updates(
    selected_points_indices: &[usize],
    delta_x: f64,
    delta_y: f64,
    scene_pointer_x: f64,
    scene_pointer_y: f64,
    elements_map: ElementsMap<'_>,
    element: &Element,
    app: &PointDraggingContext<'_>,
    angle_locked: bool,
    alt_key: bool,
) -> PointDraggingUpdates {
    let points = element.points().unwrap_or(&[]);
    let naive_dragging_points: PointsPositionUpdates = selected_points_indices
        .iter()
        .filter_map(|&i| {
            // NOTE: Avoid stale point index issue potentially caused by elbow
            // arrows unpredictably changing the number of points during dragging
            let p = points.get(i).or(points.last())?;
            Some((
                i,
                PointUpdate {
                    point: [p[0] + delta_x, p[1] + delta_y],
                    is_dragging: true,
                },
            ))
        })
        .collect();

    // Linear elements have no special logic
    if !is_arrow_element(element) || points.is_empty() {
        return PointDraggingUpdates {
            positions: naive_dragging_points,
            ..Default::default()
        };
    }

    let last = points.len() - 1;
    let start_is_dragged = selected_points_indices.contains(&0);
    let end_is_dragged = selected_points_indices.contains(&last);

    let (start, end) = get_binding_strategy_for_dragging_binding_element_endpoints(
        element,
        &naive_dragging_points,
        scene_pointer_x,
        scene_pointer_y,
        elements_map,
        &app.binding,
        &BindingStrategyOpts {
            new_arrow: app.new_arrow,
            angle_locked,
            alt_key,
            grid_size: app.grid_size,
            ..Default::default()
        },
    );
    let pointer = [
        scene_pointer_x - app.pointer_offset[0],
        scene_pointer_y - app.pointer_offset[1],
    ];
    let zoom = app.binding.zoom;

    if is_elbow_arrow(element) {
        let dragged_strategy = if start_is_dragged {
            Some(&start)
        } else if end_is_dragged {
            Some(&end)
        } else {
            None
        };
        let suggested_binding_element = dragged_strategy
            .and_then(BindingStrategy::element_id)
            .and_then(|id| elements_map.get(id));
        let is_inside = dragged_strategy.is_some_and(|s| s.mode() == Some(&BindMode::Inside));
        // Elbow arrows are only bound on drop, so the routing is told whether
        // the dragged end binds inside (and whether a temporarily inside-bound
        // start has reverted to orbiting once the cursor leaves its shape)
        let (start_inside, end_inside) = if start_is_dragged {
            (Some(is_inside), None)
        } else if end_is_dragged {
            (
                (start.mode() == Some(&BindMode::Orbit)).then_some(false),
                Some(is_inside),
            )
        } else {
            (None, None)
        };
        return PointDraggingUpdates {
            positions: naive_dragging_points,
            updates: Some(PointMoveOtherUpdates {
                suggested_binding: suggested_binding_element.map(|e| SuggestedBinding {
                    element_id: e.id.clone(),
                    inside: is_inside,
                    mid_point: if app.binding.is_midpoint_snapping_enabled && !is_inside {
                        get_snap_outline_mid_point(pointer, e, elements_map, zoom, true)
                    } else {
                        None
                    },
                }),
                ..Default::default()
            }),
            start_inside,
            end_inside,
            hit: suggested_binding_element.map(|e| e.id.clone()),
        };
    }

    // Handle the case where neither endpoint is being dragged but we need to
    // update bound endpoints
    if !start_is_dragged && !end_is_dragged {
        let mut next_arrow = element.clone();
        if let Some(p) = next_arrow.points_mut() {
            for (idx, point) in p.iter_mut().enumerate() {
                if let Some(u) = naive_dragging_points.get(&idx) {
                    *point = u.point;
                }
            }
        }
        let mut positions = naive_dragging_points.clone();
        for (start_or_end, index) in [(StartOrEnd::Start, 0), (StartOrEnd::End, last)] {
            let binding = match start_or_end {
                StartOrEnd::Start => element.linear().and_then(|l| l.start_binding.as_ref()),
                StartOrEnd::End => element.linear().and_then(|l| l.end_binding.as_ref()),
            };
            let Some(binding) = binding else { continue };
            let Some(bindable) = elements_map.get(&binding.element_id) else {
                continue;
            };
            if let Some(point) = update_bound_point(
                &next_arrow,
                start_or_end,
                Some(binding),
                bindable,
                elements_map,
                false,
            ) {
                positions.insert(
                    index,
                    PointUpdate {
                        point,
                        is_dragging: true,
                    },
                );
            }
        }
        return PointDraggingUpdates {
            positions,
            ..Default::default()
        };
    }

    if start_is_dragged == end_is_dragged {
        return PointDraggingUpdates {
            positions: naive_dragging_points,
            ..Default::default()
        };
    }

    // Generate the next bindings for the arrow
    let mut updates = PointMoveOtherUpdates::default();
    let suggested = |strategy: &BindingStrategy| {
        let element = elements_map.get(strategy.element_id()?)?;
        Some(SuggestedBinding {
            element_id: element.id.clone(),
            mid_point: get_snap_outline_mid_point(pointer, element, elements_map, zoom, false),
            inside: false,
        })
    };
    for (strategy, start_or_end, dragged) in [
        (&start, StartOrEnd::Start, start_is_dragged),
        (&end, StartOrEnd::End, end_is_dragged),
    ] {
        let binding = match strategy {
            BindingStrategy::Unbind => Some(None),
            BindingStrategy::Bind {
                mode,
                element_id,
                focus_point,
            } => {
                let target = elements_map.get(element_id);
                let fixed_point = target.map_or([0.5001, 0.5001], |target| {
                    calculate_fixed_point_for_non_elbow_arrow_binding(
                        element,
                        target,
                        start_or_end,
                        elements_map,
                        Some(*focus_point),
                    )
                });
                // the default (`_simple`) strategy suggests any binding of the
                // dragged end
                if dragged {
                    updates.suggested_binding = suggested(strategy);
                }
                Some(Some(Binding {
                    element_id: element_id.clone(),
                    mode: mode.clone(),
                    fixed_point,
                    extra: Default::default(),
                }))
            }
            BindingStrategy::Keep => {
                if dragged {
                    updates.suggested_binding = app.suggested_binding.cloned();
                }
                None
            }
        };
        match start_or_end {
            StartOrEnd::Start => updates.start_binding = binding,
            StartOrEnd::End => updates.end_binding = binding,
        }
    }

    // Simulate the updated arrow for the bind point calculation
    let offset = |p: Point| [p[0] + delta_x, p[1] + delta_y];
    let mut next_arrow = element.clone();
    if let Some(p) = next_arrow.points_mut() {
        if start_is_dragged {
            p[0] = offset(points[0]);
        }
        if end_is_dragged {
            p[last] = offset(points[last]);
        }
    }
    if let Some(l) = next_arrow.linear_mut() {
        if let Some(b) = &updates.start_binding {
            l.start_binding = b.clone();
        }
        if let Some(b) = &updates.end_binding {
            l.end_binding = b.clone();
        }
    }
    let next_binding = |arrow: &Element, start_or_end: StartOrEnd| -> Option<Binding> {
        let l = arrow.linear()?;
        match start_or_end {
            StartOrEnd::Start => l.start_binding.clone(),
            StartOrEnd::End => l.end_binding.clone(),
        }
    };

    // We need to update the non-dragged point too if bound, so we look up the
    // old binding to trigger updateBoundPoint
    let next_end_binding = next_binding(&next_arrow, StartOrEnd::End);
    let end_bindable = next_end_binding
        .as_ref()
        .and_then(|b| elements_map.get(end.element_id().unwrap_or(&b.element_id)));
    let next_points = next_arrow.points().unwrap_or(&[]).to_vec();
    let end_local_point = match end_bindable {
        Some(bindable) => update_bound_point(
            &next_arrow,
            StartOrEnd::End,
            next_end_binding.as_ref(),
            bindable,
            elements_map,
            end_is_dragged,
        )
        .unwrap_or(next_points[last]),
        None => next_points[last],
    };
    // We need to keep the simulated next arrow up-to-date, because
    // updateBoundPoint looks at the opposite point
    if let Some(p) = next_arrow.points_mut() {
        p[last] = end_local_point;
    }

    let next_start_binding = next_binding(&next_arrow, StartOrEnd::Start);
    let start_bindable = next_start_binding
        .as_ref()
        .and_then(|b| elements_map.get(start.element_id().unwrap_or(&b.element_id)));
    let next_start = next_points[0];
    let start_local_point = match start_bindable {
        Some(bindable) => update_bound_point(
            &next_arrow,
            StartOrEnd::Start,
            next_start_binding.as_ref(),
            bindable,
            elements_map,
            start_is_dragged,
        )
        .unwrap_or(next_start),
        None => next_start,
    };

    let end_changed = end_bindable.is_some();
    let start_changed = point_distance(start_local_point, next_start) != 0.0;

    let mut indices: Vec<usize> = selected_points_indices.to_vec();
    if start_bindable.is_some() && start_changed && !indices.contains(&0) {
        indices.push(0);
    }
    if end_bindable.is_some() && end_changed && !indices.contains(&last) {
        indices.push(last);
    }

    let positions = indices
        .into_iter()
        .filter_map(|idx| {
            let update = if idx == 0 {
                PointUpdate {
                    point: start_local_point,
                    is_dragging: true,
                }
            } else if idx == last {
                PointUpdate {
                    point: end_local_point,
                    is_dragging: true,
                }
            } else {
                *naive_dragging_points.get(&idx)?
            };
            Some((idx, update))
        })
        .collect();

    let hit = if start_is_dragged { &start } else { &end }
        .element_id()
        .map(str::to_owned);
    PointDraggingUpdates {
        positions,
        updates: Some(updates),
        start_inside: None,
        end_inside: None,
        hit,
    }
}

// ---------------------------------------------------------------------------
// The editor's state (`appState.selectedLinearElement`) and the hit tests on
// its point handles and segment midpoints.
// ---------------------------------------------------------------------------

/// `LinearElementEditor.POINT_HANDLE_SIZE`: the point handles' size in
/// screen pixels.
pub const POINT_HANDLE_SIZE: f64 = 10.0;

/// `initialState.segmentMidpoint`: the segment midpoint the pointer went
/// down on.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SegmentMidpoint {
    pub value: Option<Point>,
    /// The index the point it adds takes (the segment's end); upstream
    /// keeps `-1` when the midpoint isn't found.
    pub index: Option<isize>,
    /// The point was added (the drag past the midpoint started).
    pub added: bool,
}

/// `LinearElementEditor.initialState`: what the editor's pointer down
/// recorded, for the drag and pointer up that follow.
#[derive(Clone, Debug, PartialEq)]
pub struct LinearEditorInitialState {
    /// `prevSelectedPointsIndices`.
    pub prev_selected_points_indices: Option<Vec<usize>>,
    /// `lastClickedPoint`: the point pressed, `-1` when none.
    pub last_clicked_point: isize,
    pub segment_midpoint: SegmentMidpoint,
    /// `origin`, `arrowStartIsInside`, `altFocusPoint`,
    /// `arrowOtherEndpointInitialBinding` and `elbowDragEnclosingIds`.
    pub binding: BindingInitialState,
}

impl Default for LinearEditorInitialState {
    fn default() -> Self {
        Self {
            prev_selected_points_indices: None,
            last_clicked_point: -1,
            segment_midpoint: SegmentMidpoint::default(),
            binding: BindingInitialState::default(),
        }
    }
}

/// `LinearElementEditor` (`linearElementEditor.ts`): the line editor's
/// state, upstream's `appState.selectedLinearElement`. A lone selected
/// line or arrow has one that isn't editing (its ends can be dragged); the
/// editor proper (`is_editing`) shows and edits every point.
///
/// Upstream's object is replaced on every change; here it is a value.
#[derive(Clone, Debug, PartialEq)]
pub struct LinearElementEditor {
    pub element_id: String,
    /// `selectedPointsIndices`: sorted, `None` when no point is selected.
    pub selected_points_indices: Option<Vec<usize>>,
    pub initial_state: LinearEditorInitialState,
    /// `isDragging`: a point is being dragged.
    pub is_dragging: bool,
    /// `lastUncommittedPoint`: the point an Alt hover adds in the editor.
    pub last_uncommitted_point: Option<Point>,
    /// `lastCommittedPoint`: while a line is placed point by point, its
    /// last placed point.
    pub last_committed_point: Option<Point>,
    /// Whether the line's last point is the object `lastCommittedPoint`
    /// refers to: upstream compares points by reference, and every point
    /// move replaces them all.
    pub(crate) last_point_is_committed: bool,
    /// `pointerOffset`: from the pressed point to the pointer.
    pub pointer_offset: Point,
    /// `hoverPointIndex`: the point handle under the pointer, `-1` when none.
    pub hover_point_index: isize,
    /// `segmentMidPointHoveredCoords`.
    pub segment_mid_point_hovered_coords: Option<Point>,
    pub elbowed: bool,
    /// `customLineAngle`: the angle Shift locks the dragged segment to.
    pub custom_line_angle: Option<f64>,
    /// `isEditing`: the editor proper is open.
    pub is_editing: bool,
    /// The focus point handles of a bound arrow:
    /// `hoveredFocusPointBinding`, `draggedFocusPointBinding`, and the
    /// `pointerOffset` and `initialState.arrowOtherEndpointInitialBinding`
    /// a focus point's pointer down sets.
    pub focus: super::focus::FocusPointState,
}

impl LinearElementEditor {
    /// `new LinearElementEditor(element, elementsMap, isEditing)`.
    ///
    /// DEVIATION: upstream normalizes the element's points if the first
    /// isn't `[0, 0]` (logging an error); elements here are normalized on
    /// load.
    pub fn new(element: &Element, is_editing: bool) -> Self {
        Self {
            element_id: element.id.clone(),
            selected_points_indices: None,
            initial_state: LinearEditorInitialState::default(),
            is_dragging: false,
            last_uncommitted_point: None,
            last_committed_point: None,
            last_point_is_committed: false,
            pointer_offset: [0.0, 0.0],
            hover_point_index: -1,
            segment_mid_point_hovered_coords: None,
            elbowed: is_elbow_arrow(element),
            custom_line_angle: None,
            is_editing,
            focus: super::focus::FocusPointState::default(),
        }
    }

    /// The editor of a line being drawn, with its end point selected, as a
    /// linear tool's pointer down makes it.
    pub(crate) fn new_end_selected(element: &Element) -> Self {
        let end = element.points().map_or(0, <[Point]>::len).saturating_sub(1);
        let mut editor = Self::new(element, false);
        editor.selected_points_indices = Some(vec![end]);
        editor.initial_state.last_clicked_point = end as isize;
        editor
    }
}

/// `LinearElementEditor.isPointHandle(element, index)`: whether the point
/// has a handle (an elbow arrow's only at its ends).
pub fn is_point_handle(element: &Element, index: isize) -> bool {
    let n = element.points().map_or(0, <[Point]>::len) as isize;
    index >= 0 && (!is_elbow_arrow(element) || index == 0 || index == n - 1)
}

/// `LinearElementEditor.getPointIndexUnderCursor(element, elementsMap,
/// zoom, x, y)`: the point whose handle is at the scene position (the last
/// one where they overlap), `-1` when none.
pub fn get_point_index_under_cursor(
    element: &Element,
    elements_map: ElementsMap<'_>,
    zoom: f64,
    x: f64,
    y: f64,
) -> isize {
    let point_handles = get_points_global_coordinates(element, elements_map);
    // loop from right to left because points on the right are rendered over
    // points on the left, thus should take precedence when clicking, if they
    // overlap
    for (idx, p) in point_handles.iter().enumerate().rev() {
        // +1px to account for outline stroke
        if point_distance([x, y], *p) * zoom < POINT_HANDLE_SIZE + 1.0 {
            return idx as isize;
        }
    }
    -1
}

/// `LinearElementEditor.arePointsEqual(point1, point2)`.
pub fn are_points_equal(point1: Option<Point>, point2: Option<Point>) -> bool {
    match (point1, point2) {
        (None, None) => true,
        (Some(a), Some(b)) => points_equal(a, b, PRECISION),
        _ => false,
    }
}

/// `normalizeSelectedPoints(points)`: sorted and deduplicated, without
/// `-1`; `None` when empty.
pub fn normalize_selected_points(points: &[isize]) -> Option<Vec<usize>> {
    let mut next: Vec<usize> = Vec::new();
    for &p in points {
        if let Ok(p) = usize::try_from(p) {
            if !next.contains(&p) {
                next.push(p);
            }
        }
    }
    next.sort_unstable();
    (!next.is_empty()).then_some(next)
}

/// `LinearElementEditor.isSegmentTooShort(element, startPoint, endPoint,
/// index, zoom, elementsMap)`: whether the segment is too short for a
/// midpoint handle.
pub fn is_segment_too_short(
    element: &Element,
    start_point: Point,
    end_point: Point,
    index: usize,
    zoom: f64,
    elements_map: ElementsMap<'_>,
) -> bool {
    let points = element.points().unwrap_or(&[]);
    if is_elbow_arrow(element) {
        if index < points.len() {
            return point_distance(start_point, end_point) * zoom < POINT_HANDLE_SIZE / 2.0;
        }
        return false;
    }

    let mut distance = point_distance(start_point, end_point);
    if points.len() > 2 && element.roundness.is_some() {
        let (_, curves) = deconstruct_linear_or_free_draw_element(element, elements_map);
        // DEVIATION: upstream throws (invariant) where there is no such
        // curve; the straight distance is kept
        if let Some(c) = curves.get(index) {
            distance = curve_length(c);
        }
    }
    distance * zoom < POINT_HANDLE_SIZE * 4.0
}

/// `LinearElementEditor.getEditorMidPoints(element, elementsMap,
/// appState)`: the segments' midpoints, `None` for a segment too short
/// for one. Outside the editor (`is_editing` is
/// `appState.selectedLinearElement?.isEditing`) only elbow arrows, lines
/// of two points and labeled lines have them.
pub fn get_editor_mid_points(
    element: &Element,
    elements_map: ElementsMap<'_>,
    is_editing: bool,
    zoom: f64,
) -> Vec<Option<Point>> {
    let points = element.points().unwrap_or(&[]);
    let bound_text = get_bound_text_element(element, elements_map);

    // Since its not needed outside editor unless 2 pointer lines or bound text
    if !is_elbow_arrow(element) && !is_editing && points.len() > 2 && bound_text.is_none() {
        return Vec::new();
    }

    let global = get_points_global_coordinates(element, elements_map);
    let mut midpoints = Vec::new();
    for index in 0..global.len().saturating_sub(1) {
        if is_segment_too_short(
            element,
            points[index],
            points[index + 1],
            index,
            zoom,
            elements_map,
        ) {
            midpoints.push(None);
            continue;
        }
        midpoints.push(get_segment_mid_point(element, index + 1, elements_map));
    }
    midpoints
}

/// `LinearElementEditor.getSegmentMidpointHitCoords(linearElementEditor,
/// scenePointer, appState, elementsMap)`: the segment midpoint handle at
/// the scene position, if any (the one hovered first).
pub fn get_segment_midpoint_hit_coords(
    editor: &LinearElementEditor,
    scene_pointer: Point,
    is_editing: bool,
    zoom: f64,
    elements_map: ElementsMap<'_>,
) -> Option<Point> {
    let element = elements_map.get(&editor.element_id)?;
    let clicked_point_index = get_point_index_under_cursor(
        element,
        elements_map,
        zoom,
        scene_pointer[0],
        scene_pointer[1],
    );
    if !is_elbow_arrow(element) && clicked_point_index >= 0 {
        return None;
    }
    let points = element.points().unwrap_or(&[]);
    if points.len() >= 3 && !is_editing && !is_elbow_arrow(element) {
        return None;
    }

    let threshold = (POINT_HANDLE_SIZE + 1.0) / zoom;

    if let Some(existing) = editor.segment_mid_point_hovered_coords {
        if point_distance(existing, scene_pointer) <= threshold {
            return Some(existing);
        }
    }
    get_editor_mid_points(element, elements_map, is_editing, zoom)
        .into_iter()
        .flatten()
        .find(|m| point_distance(*m, scene_pointer) <= threshold)
}

/// `LinearElementEditor.getSegmentMidPointIndex(linearElementEditor,
/// appState, midPoint, elementsMap)`: the index of the segment's end, `-1`
/// when `mid_point` is no midpoint.
pub fn get_segment_mid_point_index(
    editor: &LinearElementEditor,
    is_editing: bool,
    zoom: f64,
    mid_point: Point,
    elements_map: ElementsMap<'_>,
) -> isize {
    let Some(element) = elements_map.get(&editor.element_id) else {
        return -1;
    };
    get_editor_mid_points(element, elements_map, is_editing, zoom)
        .into_iter()
        .position(|m| are_points_equal(Some(mid_point), m))
        .map_or(-1, |i| i as isize + 1)
}

/// `LinearElementEditor.handleBoxSelection(event, appState, setState,
/// elementsMap)`: in the editor, the points within the selection box
/// (`[x1, y1, x2, y2]`) become selected, with Shift added to the
/// selection. An elbow arrow's inner points are never selected.
pub fn handle_box_selection(
    editor: &mut LinearElementEditor,
    selection_box: Bounds,
    shift: bool,
    elements_map: ElementsMap<'_>,
) -> bool {
    if !editor.is_editing {
        return false;
    }
    let Some(element) = elements_map.get(&editor.element_id) else {
        return false;
    };
    let [x1, y1, x2, y2] = selection_box;
    let n = element.points().map_or(0, <[Point]>::len);
    let next: Vec<usize> = get_points_global_coordinates(element, elements_map)
        .iter()
        .enumerate()
        .filter(|(index, p)| {
            (p[0] >= x1 && p[0] <= x2 && p[1] >= y1 && p[1] <= y2)
                || (shift
                    && editor
                        .selected_points_indices
                        .as_ref()
                        .is_some_and(|s| s.contains(index)))
        })
        .map(|(index, _)| index)
        .filter(|&index| !is_elbow_arrow(element) || index == 0 || index + 1 == n)
        .collect();
    editor.selected_points_indices = (!next.is_empty()).then_some(next);
    true
}
