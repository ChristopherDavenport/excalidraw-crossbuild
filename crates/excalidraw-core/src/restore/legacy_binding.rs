//! Migration of v1 arrow bindings (`{elementId, focus, gap}`) to v2
//! (`{elementId, fixedPoint, mode}`): the legacy branch of `repairBinding`
//! (`packages/excalidraw/data/restore.ts`).
//!
//! The endpoint decides the mode: inside the target gives `inside` with the
//! endpoint as the fixed point; outside gives `orbit` with the endpoint
//! projected onto the target's diagonals (`projectFixedPointOntoDiagonal`).
//!
//! The shape and binding math comes from [`crate::geometry`]. The helpers
//! below are private copies of `element/src/utils.ts` functions the geometry
//! port does not expose (yet); they are marked `DUP(geometry)` for later
//! deduplication.

use crate::geometry::binding::{
    calculate_fixed_point_for_non_elbow_arrow_binding, get_global_fixed_point_for_bindable_element,
    max_binding_distance_simple, normalize_fixed_point, StartOrEnd,
};
use crate::geometry::bounds::element_center_point;
use crate::geometry::collision::{hit_element_itself, is_point_in_element, HitTestArgs};
use crate::geometry::linear_element_editor::get_point_at_index_global_coordinates;
use crate::geometry::math::{
    bezier_equation, line_segment, line_segment_intersection_points, point_distance,
    point_from_vector, point_rotate_rads, point_translate, vector_from_point, vector_normalize,
    vector_scale, LineSegment, Point,
};
use crate::geometry::type_checks::{is_rectangular_element, ElementsMap};
use crate::geometry::utils::get_diamond_base_corners;
use crate::model::{Element, ElementData};
use crate::rough::jsmath;

/// `DEFAULT_ZOOM.value`, which `repairBinding` passes.
const DEFAULT_ZOOM: f64 = 1.0;

/// The other end's binding of the arrow being migrated, as `repairBinding`
/// builds it for `safeElement`: its target and normalized fixed point.
pub(crate) struct OtherBinding<'a> {
    pub element_id: &'a str,
    pub fixed_point: [f64; 2],
}

/// The legacy branch of `repairBinding`: `(mode, fixedPoint)` for the
/// binding of `arrow`'s start (or end) to `bound_element`.
///
/// `arrow` is the arrow with its points restored; `other` is the binding
/// at its other end (if it has an `elementId`); `elements` is the map the
/// target was found in.
pub(crate) fn migrate(
    arrow: &Element,
    other: Option<OtherBinding<'_>>,
    bound_element: &Element,
    start: bool,
    elements: ElementsMap<'_>,
) -> (&'static str, [f64; 2]) {
    let points_len = arrow.points().map_or(0, <[_]>::len) as isize;
    let p = get_point_at_index_global_coordinates(
        arrow,
        if start { 0 } else { points_len - 1 },
        elements,
    );
    let inside = is_point_in_element(p, bound_element, elements);
    let mode = if inside { "inside" } else { "orbit" };
    let focus_point = if inside {
        p
    } else {
        project_fixed_point_onto_diagonal(arrow, other.as_ref(), p, bound_element, start, elements)
            .unwrap_or(p)
    };
    let start_or_end = if start {
        StartOrEnd::Start
    } else {
        StartOrEnd::End
    };
    let fixed_point = calculate_fixed_point_for_non_elbow_arrow_binding(
        arrow,
        bound_element,
        start_or_end,
        elements,
        Some(focus_point),
    );
    (mode, fixed_point)
}

/// DUP(geometry): `getAllMidpoints` (`element/src/utils.ts`): the middles of
/// the four sides (right, bottom, left, top), or of a diamond's four
/// (rounded) corners.
fn get_all_midpoints(element: &Element, elements: ElementsMap<'_>) -> Vec<Point> {
    let center = element_center_point(element, elements, 0.0, 0.0);
    if matches!(element.data, ElementData::Diamond) {
        return get_diamond_base_corners(element)
            .iter()
            .map(|curve| point_rotate_rads(bezier_equation(curve, 0.5), center, element.angle))
            .collect();
    }
    [
        [element.width, element.height / 2.0],
        [element.width / 2.0, element.height],
        [0.0, element.height / 2.0],
        [element.width / 2.0, 0.0],
    ]
    .iter()
    .map(|[x, y]| point_rotate_rads([element.x + x, element.y + y], center, element.angle))
    .collect()
}

/// DUP(geometry): `getSnappedMidpointIndexForSimpleArrow` (`element/src/utils.ts`).
fn get_snapped_midpoint_index_for_simple_arrow(
    element: &Element,
    point: Point,
    elements: ElementsMap<'_>,
    threshold: f64,
) -> Option<usize> {
    get_all_midpoints(element, elements).iter().position(|mid| {
        point_distance(*mid, point) <= threshold
            && !hit_element_itself(HitTestArgs {
                point,
                element,
                threshold: 0.0,
                elements_map: elements,
                frame_name_bound: None,
                override_should_test_inside: true,
            })
    })
}

/// DUP(geometry): `getSnapOutlineMidPoint` (`element/src/utils.ts`) for a
/// simple (non-elbow) arrow at the default zoom.
fn get_snap_outline_mid_point(
    point: Point,
    element: &Element,
    elements: ElementsMap<'_>,
) -> Option<Point> {
    let max_distance = max_binding_distance_simple(Some(DEFAULT_ZOOM)) + element.stroke_width / 2.0;
    let idx = get_snapped_midpoint_index_for_simple_arrow(element, point, elements, max_distance)?;
    get_all_midpoints(element, elements).get(idx).copied()
}

/// DUP(geometry): `getDiagonalsForBindableElement` (`element/src/utils.ts`).
fn get_diagonals_for_bindable_element(
    element: &Element,
    elements: ElementsMap<'_>,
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
    let center = element_center_point(element, elements, 0.0, 0.0);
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

/// DUP(geometry): `projectFixedPointOntoDiagonal` (`element/src/utils.ts`)
/// for a simple arrow at the default zoom, with midpoint snapping.
fn project_fixed_point_onto_diagonal(
    arrow: &Element,
    other: Option<&OtherBinding<'_>>,
    point: Point,
    element: &Element,
    start: bool,
    elements: ElementsMap<'_>,
) -> Option<Point> {
    if let Some(side_mid_point) = get_snap_outline_mid_point(point, element, elements) {
        return Some(side_mid_point);
    }

    // Projection needs a meaningful arrow direction
    if arrow.width < 3.0 && arrow.height < 3.0 {
        return None;
    }

    // Do the projection onto the diagonals (or center lines for
    // non-rectangular shapes)
    let [diagonal_one, diagonal_two] = get_diagonals_for_bindable_element(element, elements);

    // use the opposite focus point of the current endpoint
    let points_len = arrow.points().map_or(0, <[_]>::len) as isize;
    let mut a = get_point_at_index_global_coordinates(
        arrow,
        if start { 1 } else { points_len - 2 },
        elements,
    );
    if points_len == 2 {
        let other_focus_point = other.and_then(|o| {
            let other_bindable = elements.get(o.element_id)?;
            Some(get_global_fixed_point_for_bindable_element(
                normalize_fixed_point(o.fixed_point),
                other_bindable,
                elements,
            ))
        });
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

    projection.filter(|p| is_point_in_element(*p, element, elements))
}
