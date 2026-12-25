//! Outline decomposition of elements into line segments and cubic curves.
//! Port of the shape helpers of `packages/element/src/utils.ts`, plus
//! `getStickyNoteCornerRadius` (`stickyNote.ts`).
//!
//! Upstream caches the decomposition per element object and version; we
//! compute on demand.

use super::binding::{
    get_binding_gap, get_global_fixed_point_for_bindable_element, max_binding_distance_simple,
    normalize_fixed_point, StartOrEnd,
};
use super::bounds::{element_center_point, get_diamond_points};
use super::collision::{hit_element_itself, is_point_in_element, HitTestArgs};
use super::linear_element_editor::get_point_at_index_global_coordinates;
use super::math::{
    bezier_equation, clamp, curve, curve_catmull_rom_cubic_approx_points, curve_offset_points,
    line_segment, line_segment_intersection_points, point_distance, point_from_vector,
    point_rotate_rads, point_translate, vector_from_point, vector_normalize, vector_scale, Curve,
    LineSegment, Point,
};
use super::shape::generate_linear_collision_shape;
use super::type_checks::{is_elbow_arrow, is_rectangular_element, ElementsMap};
use crate::model::{roundness_type, Element, ElementData};
use crate::rough::{jsmath, Op};

/// `DEFAULT_PROPORTIONAL_RADIUS` (`common/src/constants.ts`).
pub const DEFAULT_PROPORTIONAL_RADIUS: f64 = 0.25;
/// `DEFAULT_ADAPTIVE_RADIUS` (`common/src/constants.ts`).
pub const DEFAULT_ADAPTIVE_RADIUS: f64 = 32.0;
/// `LINE_CONFIRM_THRESHOLD` (`common/src/constants.ts`).
pub const LINE_CONFIRM_THRESHOLD: f64 = 8.0;
/// `STICKY_NOTE_CORNER_RADIUS_RATIO` (`stickyNote.ts`).
const STICKY_NOTE_CORNER_RADIUS_RATIO: f64 = 0.04;
/// `STICKY_NOTE_MAX_CORNER_RADIUS` (`stickyNote.ts`).
const STICKY_NOTE_MAX_CORNER_RADIUS: f64 = 16.0;

/// `ElementShape` (`utils.ts`): line segments and curves.
pub type ElementShape = (Vec<LineSegment>, Vec<Curve>);

/// `LinearPathSegment` (`utils.ts`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LinearPathSegment {
    Line(LineSegment),
    Curve(Curve),
}

/// `deconstructLinearOrFreeDrawElement(element, elementsMap)` (`utils.ts`):
/// the **rotated** segments and curves of a line, arrow or freedraw
/// outline, in scene coordinates.
pub fn deconstruct_linear_or_free_draw_element(
    element: &Element,
    elements_map: ElementsMap<'_>,
) -> ElementShape {
    let ops = generate_linear_collision_shape(element, elements_map);
    let mut lines = Vec::new();
    let mut curves = Vec::new();
    let (x, y) = (element.x, element.y);

    for idx in 0..ops.len() {
        let prev_point = if idx == 0 {
            None
        } else {
            // `pointFromArray(ops[idx - 1].data.slice(-2))`
            let d = ops[idx - 1].data();
            Some([d[d.len() - 2], d[d.len() - 1]])
        };
        match ops[idx] {
            Op::Move(_) => continue,
            Op::LineTo(d) => {
                // upstream throws when there is no previous point
                let Some(prev) = prev_point else { continue };
                lines.push(line_segment(
                    [x + prev[0], y + prev[1]],
                    [x + d[0], y + d[1]],
                ));
            }
            Op::BCurveTo(d) => {
                let Some(prev) = prev_point else { continue };
                curves.push(curve(
                    [x + prev[0], y + prev[1]],
                    [x + d[0], y + d[1]],
                    [x + d[2], y + d[3]],
                    [x + d[4], y + d[5]],
                ));
            }
        }
    }
    (lines, curves)
}

/// `getLinearElementPathSegments(element, elementsMap)` (`utils.ts`): the
/// segments a label is placed along.
pub fn get_linear_element_path_segments(
    element: &Element,
    elements_map: ElementsMap<'_>,
) -> Vec<LinearPathSegment> {
    let points = element.points().unwrap_or(&[]);
    if is_elbow_arrow(element) {
        // the unrounded logical path
        return points
            .windows(2)
            .map(|w| {
                LinearPathSegment::Line(line_segment(
                    [element.x + w[0][0], element.y + w[0][1]],
                    [element.x + w[1][0], element.y + w[1][1]],
                ))
            })
            .collect();
    }
    let (lines, curves) = deconstruct_linear_or_free_draw_element(element, elements_map);
    if !curves.is_empty() {
        curves.into_iter().map(LinearPathSegment::Curve).collect()
    } else {
        lines.into_iter().map(LinearPathSegment::Line).collect()
    }
}

/// `getStickyNoteCornerRadius(element)` (`stickyNote.ts`).
pub fn get_sticky_note_corner_radius(element: &Element) -> f64 {
    if element.roundness.is_none() {
        return 0.0;
    }
    jsmath::min(
        jsmath::min(element.width, element.height) * STICKY_NOTE_CORNER_RADIUS_RATIO,
        STICKY_NOTE_MAX_CORNER_RADIUS,
    )
}

/// The corners (each a list of curves) and the sides joining them, as
/// `deconstructRectanguloidElement` / `deconstructDiamondElement` build them.
fn assemble_shape(base_corners: [Curve; 4], offset: f64) -> ElementShape {
    let corners: Vec<Vec<Curve>> = if offset > 0.0 {
        base_corners
            .iter()
            .map(|corner| {
                curve_catmull_rom_cubic_approx_points(&curve_offset_points(corner, offset, 50), 0.5)
                    .expect("curveOffsetPoints gives 51 points")
            })
            .collect()
    } else {
        base_corners.iter().map(|c| vec![*c]).collect()
    };
    let last = |i: usize| corners[i][corners[i].len() - 1][3];
    let sides = vec![
        line_segment(last(0), corners[1][0][0]),
        line_segment(last(1), corners[2][0][0]),
        line_segment(last(2), corners[3][0][0]),
        line_segment(last(3), corners[0][0][0]),
    ];
    (sides, corners.into_iter().flatten().collect())
}

/// `deconstructRectanguloidElement(element, offset)` (`utils.ts`): the
/// **unrotated** sides and (rounded) corners of a rectangle-like element,
/// grown by `offset`.
pub fn deconstruct_rectanguloid_element(element: &Element, offset: f64) -> ElementShape {
    let mut radius = if matches!(element.data, ElementData::StickyNote { .. }) {
        get_sticky_note_corner_radius(element)
    } else {
        get_corner_radius(jsmath::min(element.width, element.height), element)
    };
    if radius == 0.0 {
        radius = 0.01;
    }

    let r = [
        [element.x, element.y],
        [element.x + element.width, element.y + element.height],
    ];

    let top = line_segment([r[0][0] + radius, r[0][1]], [r[1][0] - radius, r[0][1]]);
    let right = line_segment([r[1][0], r[0][1] + radius], [r[1][0], r[1][1] - radius]);
    let bottom = line_segment([r[0][0] + radius, r[1][1]], [r[1][0] - radius, r[1][1]]);
    let left = line_segment([r[0][0], r[1][1] - radius], [r[0][0], r[0][1] + radius]);

    let k = 2.0 / 3.0;
    let base_corners = [
        curve(
            left[1],
            [
                left[1][0] + k * (r[0][0] - left[1][0]),
                left[1][1] + k * (r[0][1] - left[1][1]),
            ],
            [
                top[0][0] + k * (r[0][0] - top[0][0]),
                top[0][1] + k * (r[0][1] - top[0][1]),
            ],
            top[0],
        ), // TOP LEFT
        curve(
            top[1],
            [
                top[1][0] + k * (r[1][0] - top[1][0]),
                top[1][1] + k * (r[0][1] - top[1][1]),
            ],
            [
                right[0][0] + k * (r[1][0] - right[0][0]),
                right[0][1] + k * (r[0][1] - right[0][1]),
            ],
            right[0],
        ), // TOP RIGHT
        curve(
            right[1],
            [
                right[1][0] + k * (r[1][0] - right[1][0]),
                right[1][1] + k * (r[1][1] - right[1][1]),
            ],
            [
                bottom[1][0] + k * (r[1][0] - bottom[1][0]),
                bottom[1][1] + k * (r[1][1] - bottom[1][1]),
            ],
            bottom[1],
        ), // BOTTOM RIGHT
        curve(
            bottom[0],
            [
                bottom[0][0] + k * (r[0][0] - bottom[0][0]),
                bottom[0][1] + k * (r[1][1] - bottom[0][1]),
            ],
            [
                left[0][0] + k * (r[0][0] - left[0][0]),
                left[0][1] + k * (r[1][1] - left[0][1]),
            ],
            left[0],
        ), // BOTTOM LEFT
    ];
    assemble_shape(base_corners, offset)
}

/// `getDiamondBaseCorners(element, offset)` (`utils.ts`): the four
/// (rounded) corner curves of a diamond, unrotated.
pub fn get_diamond_base_corners(element: &Element) -> [Curve; 4] {
    let [top_x, top_y, right_x, right_y, bottom_x, bottom_y, left_x, left_y] =
        get_diamond_points(element);
    let vertical_radius = if element.roundness.is_some() {
        get_corner_radius((top_x - left_x).abs(), element)
    } else {
        (top_x - left_x) * 0.01
    };
    let horizontal_radius = if element.roundness.is_some() {
        get_corner_radius((right_y - top_y).abs(), element)
    } else {
        (right_y - top_y) * 0.01
    };

    let top = [element.x + top_x, element.y + top_y];
    let right = [element.x + right_x, element.y + right_y];
    let bottom = [element.x + bottom_x, element.y + bottom_y];
    let left = [element.x + left_x, element.y + left_y];

    [
        curve(
            [right[0] - vertical_radius, right[1] - horizontal_radius],
            right,
            right,
            [right[0] - vertical_radius, right[1] + horizontal_radius],
        ), // RIGHT
        curve(
            [bottom[0] + vertical_radius, bottom[1] - horizontal_radius],
            bottom,
            bottom,
            [bottom[0] - vertical_radius, bottom[1] - horizontal_radius],
        ), // BOTTOM
        curve(
            [left[0] + vertical_radius, left[1] + horizontal_radius],
            left,
            left,
            [left[0] + vertical_radius, left[1] - horizontal_radius],
        ), // LEFT
        curve(
            [top[0] - vertical_radius, top[1] + horizontal_radius],
            top,
            top,
            [top[0] + vertical_radius, top[1] + horizontal_radius],
        ), // TOP
    ]
}

/// `deconstructDiamondElement(element, offset)` (`utils.ts`): the
/// **unrotated** sides and corners of a diamond, grown by `offset`.
pub fn deconstruct_diamond_element(element: &Element, offset: f64) -> ElementShape {
    assemble_shape(get_diamond_base_corners(element), offset)
}

/// `isPathALoop(points, zoomValue)` (`utils.ts`): first and last of three
/// or more points close enough to count as a closed path.
pub fn is_path_a_loop(points: &[Point], zoom_value: f64) -> bool {
    if points.len() >= 3 {
        let distance = point_distance(points[0], points[points.len() - 1]);
        return distance <= LINE_CONFIRM_THRESHOLD / zoom_value;
    }
    false
}

/// `getCornerRadius(x, element)` (`utils.ts`): the corner radius of a
/// rounded element of size `x`.
pub fn get_corner_radius(x: f64, element: &Element) -> f64 {
    let Some(roundness) = &element.roundness else {
        return 0.0;
    };
    if roundness.kind == roundness_type::PROPORTIONAL_RADIUS
        || roundness.kind == roundness_type::LEGACY
    {
        return x * DEFAULT_PROPORTIONAL_RADIUS;
    }
    if roundness.kind == roundness_type::ADAPTIVE_RADIUS {
        let fixed_radius_size = roundness.value.unwrap_or(DEFAULT_ADAPTIVE_RADIUS);
        let cutoff_size = fixed_radius_size / DEFAULT_PROPORTIONAL_RADIUS;
        if x <= cutoff_size {
            return x * DEFAULT_PROPORTIONAL_RADIUS;
        }
        return fixed_radius_size;
    }
    0.0
}

/// `getAllMidpoints(element, elementsMap)` (`utils.ts`): the midpoints of
/// the element's sides (a diamond's corners), rotated, as
/// `[right, bottom, left, top]`.
pub fn get_all_midpoints(element: &Element, elements_map: ElementsMap<'_>) -> [Point; 4] {
    let center = element_center_point(element, elements_map, 0.0, 0.0);

    if matches!(element.data, ElementData::Diamond) {
        return get_diamond_base_corners(element)
            .map(|c| point_rotate_rads(bezier_equation(&c, 0.5), center, element.angle));
    }

    [
        [element.width, element.height / 2.0],
        [element.width / 2.0, element.height],
        [0.0, element.height / 2.0],
        [element.width / 2.0, 0.0],
    ]
    .map(|[x, y]| point_rotate_rads([element.x + x, element.y + y], center, element.angle))
}

/// The midpoint an elbow arrow end snaps to, and whether it lies on the
/// element's axes (see [`get_elbow_arrow_snap_mid_point`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ElbowArrowSnap {
    pub point: Point,
    pub on_axis: bool,
}

/// `getSnappedMidpointForElbowArrow(element, point, elementsMap, center,
/// horizontalThreshold, verticalThreshold)` (`utils.ts`).
fn get_snapped_midpoint_for_elbow_arrow(
    element: &Element,
    point: Point,
    elements_map: ElementsMap<'_>,
    center: Point,
    horizontal_threshold: f64,
    vertical_threshold: f64,
) -> Option<ElbowArrowSnap> {
    let (x, y, width, height, angle) = (
        element.x,
        element.y,
        element.width,
        element.height,
        element.angle,
    );
    let non_rotated = point_rotate_rads(point, center, -angle);

    let binding_gap = get_binding_gap(element);

    if point_distance(center, non_rotated) < binding_gap {
        return None;
    }

    let [right, bottom, left, top] = get_all_midpoints(element, elements_map);
    let on_axis = |point| {
        Some(ElbowArrowSnap {
            point,
            on_axis: true,
        })
    };

    if non_rotated[0] <= x + width / 2.0
        && non_rotated[1] > center[1] - vertical_threshold
        && non_rotated[1] < center[1] + vertical_threshold
    {
        return on_axis(left);
    } else if non_rotated[1] <= y + height / 2.0
        && non_rotated[0] > center[0] - horizontal_threshold
        && non_rotated[0] < center[0] + horizontal_threshold
    {
        return on_axis(top);
    } else if non_rotated[0] >= x + width / 2.0
        && non_rotated[1] > center[1] - vertical_threshold
        && non_rotated[1] < center[1] + vertical_threshold
    {
        return on_axis(right);
    } else if non_rotated[1] >= y + height / 2.0
        && non_rotated[0] > center[0] - horizontal_threshold
        && non_rotated[0] < center[0] + horizontal_threshold
    {
        return on_axis(bottom);
    } else if matches!(element.data, ElementData::Diamond) {
        // Elbow arrows can also snap to the midpoints of a diamond's edges
        let threshold = jsmath::max(horizontal_threshold, vertical_threshold);
        let edge_midpoints = [
            // top-left, top-right, bottom-left, bottom-right
            [x + width / 4.0, y + height / 4.0, -1.0, -1.0],
            [x + (3.0 * width) / 4.0, y + height / 4.0, 1.0, -1.0],
            [x + width / 4.0, y + (3.0 * height) / 4.0, -1.0, 1.0],
            [x + (3.0 * width) / 4.0, y + (3.0 * height) / 4.0, 1.0, 1.0],
        ];
        for [edge_x, edge_y, dir_x, dir_y] in edge_midpoints {
            // the snap zone sits a binding gap outside the edge
            let zone_center = [edge_x + dir_x * binding_gap, edge_y + dir_y * binding_gap];
            if point_distance(zone_center, non_rotated) < threshold {
                return Some(ElbowArrowSnap {
                    point: point_rotate_rads([edge_x, edge_y], center, angle),
                    on_axis: false,
                });
            }
        }
    }

    None
}

/// `getElbowArrowSnapMidPoint(point, element, elementsMap, zoom)`
/// (`utils.ts`): the side midpoint an elbow arrow end at `point` snaps to.
/// `zoom` is `zoom.value`.
pub fn get_elbow_arrow_snap_mid_point(
    point: Point,
    element: &Element,
    elements_map: ElementsMap<'_>,
    zoom: Option<f64>,
) -> Option<ElbowArrowSnap> {
    const TOLERANCE: f64 = 0.05;
    let max_distance = max_binding_distance_simple(zoom) + element.stroke_width / 2.0;

    get_snapped_midpoint_for_elbow_arrow(
        element,
        point,
        elements_map,
        element_center_point(element, elements_map, 0.0, 0.0),
        clamp(TOLERANCE * element.width, 5.0, max_distance),
        clamp(TOLERANCE * element.height, 5.0, max_distance),
    )
}

/// `getSnappedMidpointIndexForSimpleArrow(element, point, elementsMap,
/// threshold)` (`utils.ts`): the side midpoint (of [`get_all_midpoints`])
/// within `threshold` of a point outside the element.
fn get_snapped_midpoint_index_for_simple_arrow(
    element: &Element,
    point: Point,
    elements_map: ElementsMap<'_>,
    threshold: f64,
) -> Option<usize> {
    get_all_midpoints(element, elements_map)
        .iter()
        .position(|mid| {
            point_distance(*mid, point) <= threshold
                && !hit_element_itself(HitTestArgs {
                    point,
                    element,
                    threshold: 0.0,
                    elements_map,
                    frame_name_bound: None,
                    override_should_test_inside: true,
                })
        })
}

/// `getSnapOutlineMidPoint(point, element, elementsMap, zoom, arrow)`
/// (`utils.ts`): the side midpoint of `element` an arrow end at `point`
/// snaps to. `zoom` is `zoom.value`; `elbowed` is `arrow.elbowed`.
pub fn get_snap_outline_mid_point(
    point: Point,
    element: &Element,
    elements_map: ElementsMap<'_>,
    zoom: f64,
    elbowed: bool,
) -> Option<Point> {
    if elbowed {
        return get_elbow_arrow_snap_mid_point(point, element, elements_map, Some(zoom))
            .map(|s| s.point);
    }
    let max_distance = max_binding_distance_simple(Some(zoom)) + element.stroke_width / 2.0;
    let idx =
        get_snapped_midpoint_index_for_simple_arrow(element, point, elements_map, max_distance)?;
    Some(get_all_midpoints(element, elements_map)[idx])
}

/// `getDiagonalsForBindableElement(element, elementsMap)` (`utils.ts`): the
/// diagonals of a rectangular element (shrunk by 15px for rectangles), or
/// the center lines of other shapes.
pub fn get_diagonals_for_bindable_element(
    element: &Element,
    elements_map: ElementsMap<'_>,
) -> [LineSegment; 2] {
    // for rectangles, shrink the diagonals a bit because there's something
    // going on with the focus points around the corners
    let offset_px = if matches!(element.data, ElementData::Rectangle) {
        15.0
    } else {
        0.0
    };
    let shrink_segment = |seg: LineSegment| -> LineSegment {
        let v = vector_normalize(vector_from_point(seg[1], seg[0]));
        let offset = vector_scale(v, offset_px);
        line_segment(
            point_translate(seg[0], offset),
            point_translate(seg[1], vector_scale(offset, -1.0)),
        )
    };
    let center = element_center_point(element, elements_map, 0.0, 0.0);
    let rot = |p: Point| point_rotate_rads(p, center, element.angle);
    let (x, y, w, h) = (element.x, element.y, element.width, element.height);
    if is_rectangular_element(element) {
        [
            shrink_segment(line_segment(rot([x, y]), rot([x + w, y + h]))),
            shrink_segment(line_segment(rot([x + w, y]), rot([x, y + h]))),
        ]
    } else {
        [
            shrink_segment(line_segment(
                rot([x + w / 2.0, y]),
                rot([x + w / 2.0, y + h]),
            )),
            shrink_segment(line_segment(
                rot([x, y + h / 2.0]),
                rot([x + w, y + h / 2.0]),
            )),
        ]
    }
}

/// `projectFixedPointOntoDiagonal(arrow, point, element, startOrEnd,
/// elementsMap, zoom, isMidpointSnappingEnabled)` (`utils.ts`): where an
/// arrow end at `point` binds on `element`: the side midpoint it snaps to,
/// or where the arrow's direction crosses the element's diagonals (`None`
/// if outside the element, or the arrow is too short to have a direction).
pub fn project_fixed_point_onto_diagonal(
    arrow: &Element,
    point: Point,
    element: &Element,
    start_or_end: StartOrEnd,
    elements_map: ElementsMap<'_>,
    zoom: f64,
    is_midpoint_snapping_enabled: bool,
) -> Option<Point> {
    let other_binding = arrow.linear().and_then(|l| match start_or_end {
        StartOrEnd::Start => l.end_binding.as_ref(),
        StartOrEnd::End => l.start_binding.as_ref(),
    });
    let other_focus_point = other_binding.and_then(|b| {
        let other_bindable = elements_map.get(&b.element_id)?;
        Some(get_global_fixed_point_for_bindable_element(
            normalize_fixed_point(b.fixed_point),
            other_bindable,
            elements_map,
        ))
    });
    project_fixed_point_onto_diagonal_from(
        arrow,
        other_focus_point,
        point,
        element,
        start_or_end,
        elements_map,
        zoom,
        is_midpoint_snapping_enabled,
    )
}

/// [`project_fixed_point_onto_diagonal`] with the focus point of the
/// arrow's other end given (for restore, whose arrow doesn't carry it yet).
#[allow(clippy::too_many_arguments)]
pub(crate) fn project_fixed_point_onto_diagonal_from(
    arrow: &Element,
    other_focus_point: Option<Point>,
    point: Point,
    element: &Element,
    start_or_end: StartOrEnd,
    elements_map: ElementsMap<'_>,
    zoom: f64,
    is_midpoint_snapping_enabled: bool,
) -> Option<Point> {
    if is_midpoint_snapping_enabled {
        if let Some(side_mid_point) =
            get_snap_outline_mid_point(point, element, elements_map, zoom, is_elbow_arrow(arrow))
        {
            return Some(side_mid_point);
        }
    }

    // Projection needs a meaningful arrow direction
    if arrow.width < 3.0 && arrow.height < 3.0 {
        return None;
    }

    // Do the projection onto the diagonals (or center lines for
    // non-rectangular shapes)
    let [diagonal_one, diagonal_two] = get_diagonals_for_bindable_element(element, elements_map);

    // To avoid working with stale arrow state, we use the opposite focus point
    // of the current endpoint, which will always be unchanged during moving of
    // the endpoint. This is only needed when the arrow has only two points.
    let points_len = arrow.points().map_or(0, <[_]>::len) as isize;
    let mut a = get_point_at_index_global_coordinates(
        arrow,
        match start_or_end {
            StartOrEnd::Start => 1,
            StartOrEnd::End => points_len - 2,
        },
        elements_map,
    );
    if points_len == 2 {
        if let Some(p) = other_focus_point {
            a = p;
        }
    }

    let b = point_from_vector(
        vector_scale(
            vector_from_point(point, a),
            2.0 * point_distance(a, point)
                + jsmath::max(
                    point_distance(diagonal_one[0], diagonal_one[1]),
                    point_distance(diagonal_two[0], diagonal_two[1]),
                ),
        ),
        a,
    );
    let intersector = line_segment(b, a);
    let p1 = line_segment_intersection_points(diagonal_one, intersector, None);
    let p2 = line_segment_intersection_points(diagonal_two, intersector, None);
    let projection = match (p1, p2) {
        (Some(p1), Some(p2)) => {
            if point_distance(a, p1) < point_distance(a, p2) {
                Some(p1)
            } else {
                Some(p2)
            }
        }
        (p1, p2) => p1.or(p2),
    };

    projection.filter(|p| is_point_in_element(*p, element, elements_map))
}
