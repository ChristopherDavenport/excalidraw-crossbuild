//! Geometric frame membership: which elements a frame contains, overlaps or
//! is under a point. Port of the geometry of `packages/element/src/frame.ts`,
//! with `getElementLineSegments` and `elementsOverlappingBBox`
//! (`bounds.ts`), the element shapes they use (`getElementShape` in
//! `shape.ts`, `geometricShapes.ts`), and the editor's hit tests that find
//! the frame under a point (`App.getTopLayerFrameAtSceneCoords`,
//! `getElementsAtPosition`, `hitElement`, `isClippedByFrameAt` in
//! `excalidraw/components/App.tsx`).
//!
//! Element sets are positions in the slice passed in (upstream's `Set`s of
//! element objects). Functions that change frame membership live in
//! [`crate::actions::frame`].

use std::collections::{BTreeSet, HashMap, HashSet};

use super::bounds::{
    bounds_contain_bounds, do_bounds_intersect, element_center_point, get_common_bounds,
    get_element_absolute_coords, get_element_bounds, point_inside_bounds, Bounds,
};
use super::collision::{
    hit_element_bound_text, hit_element_bounding_box, hit_element_itself,
    intersect_element_with_line_segment, should_test_inside, HitTestArgs,
};
use super::linear_element_editor as lee;
use super::math::{
    curve, is_point_within_bounds, line_segment, point_rotate_rads, polygon_from_points,
    segments_intersect_at, Curve, LineSegment, Point, PRECISION,
};
use super::shape::generate_linear_element_curve;
use super::type_checks::{
    get_bound_text_element, get_container_element, is_arrow_element, is_bound_to_container,
    is_frame_like_element, is_free_draw_element, is_iframe_like_element, is_linear_element,
    is_text_element, ElementsMap,
};
use super::utils::{deconstruct_diamond_element, deconstruct_rectanguloid_element};
use crate::actions::frame::omit_groups_containing_frame_likes;
use crate::model::{Element, ElementData};
use crate::rough::points_on_curve::points_on_bezier_curves;
use crate::rough::{get_curve_path_ops, jsmath, Op};

// ---------------------------------------------------------------------------
// element shapes and outlines
// ---------------------------------------------------------------------------

/// `GeometricShape` (`geometricShapes.ts`), the kinds
/// `getElementLineSegments` distinguishes.
enum GeometricShape {
    Polygon(Vec<Point>),
    Ellipse,
    Polyline(Vec<LineSegment>),
    Polycurve(Vec<Curve>),
    /// upstream's switch has no case (unknown element types)
    None,
}

/// `getPolygonShape(element)` (`geometricShapes.ts`).
fn get_polygon_shape(element: &Element) -> GeometricShape {
    let (x, y, width, height, angle) = (
        element.x,
        element.y,
        element.width,
        element.height,
        element.angle,
    );
    let cx = x + width / 2.0;
    let cy = y + height / 2.0;
    let center = [cx, cy];
    let points = if matches!(element.data, ElementData::Diamond) {
        [
            point_rotate_rads([cx, y], center, angle),
            point_rotate_rads([x + width, cy], center, angle),
            point_rotate_rads([cx, y + height], center, angle),
            point_rotate_rads([x, cy], center, angle),
        ]
    } else {
        [
            point_rotate_rads([x, y], center, angle),
            point_rotate_rads([x + width, y], center, angle),
            point_rotate_rads([x + width, y + height], center, angle),
            point_rotate_rads([x, y + height], center, angle),
        ]
    };
    GeometricShape::Polygon(polygon_from_points(&points))
}

/// `getCurvePathOps(roughShape)` of the element's rough shape (none: `[]`).
fn rough_shape_ops(element: &Element) -> Vec<Op> {
    generate_linear_element_curve(element)
        .map(|shape| get_curve_path_ops(&shape).to_vec())
        .unwrap_or_default()
}

/// `getCurveShape(roughShape, startingPoint, angle, center)` (`geometricShapes.ts`).
fn get_curve_shape(element: &Element, center: Point) -> GeometricShape {
    let (sx, sy, angle) = (element.x, element.y, element.angle);
    let transform = |p: Point| point_rotate_rads([p[0] + sx, p[1] + sy], center, angle);
    let mut polycurve = Vec::new();
    let mut p0 = [0.0, 0.0];
    for op in rough_shape_ops(element) {
        match op {
            Op::Move(d) => p0 = transform(d),
            Op::BCurveTo(d) => {
                let p1 = transform([d[0], d[1]]);
                let p2 = transform([d[2], d[3]]);
                let p3 = transform([d[4], d[5]]);
                polycurve.push(curve(p0, p1, p2, p3));
                p0 = p3;
            }
            Op::LineTo(_) => {}
        }
    }
    GeometricShape::Polycurve(polycurve)
}

/// `getClosedCurveShape(element, roughShape, startingPoint, angle, center)`
/// (`geometricShapes.ts`).
fn get_closed_curve_shape(element: &Element, center: Point) -> GeometricShape {
    let (sx, sy, angle) = (element.x, element.y, element.angle);
    let transform = |p: Point| point_rotate_rads([p[0] + sx, p[1] + sy], center, angle);
    if element.roundness.is_none() {
        let points: Vec<Point> = element
            .points()
            .unwrap_or(&[])
            .iter()
            .map(|&p| transform(p))
            .collect();
        return GeometricShape::Polygon(polygon_from_points(&points));
    }

    let mut points: Vec<Point> = Vec::new();
    let mut odd = false;
    for op in rough_shape_ops(element) {
        match op {
            Op::Move(d) => {
                odd = !odd;
                if odd {
                    points.push(d);
                }
            }
            Op::BCurveTo(d) => {
                if odd {
                    points.push([d[0], d[1]]);
                    points.push([d[2], d[3]]);
                    points.push([d[4], d[5]]);
                }
            }
            Op::LineTo(d) => {
                if odd {
                    points.push(d);
                }
            }
        }
    }
    let polygon_points: Vec<Point> = points_on_bezier_curves(&points, 10.0, Some(5.0))
        .into_iter()
        .map(transform)
        .collect();
    GeometricShape::Polygon(polygon_from_points(&polygon_points))
}

/// `getFreedrawShape(element, center, isClosed)` (`geometricShapes.ts`).
fn get_freedraw_shape(element: &Element, center: Point, is_closed: bool) -> GeometricShape {
    let (x, y, angle) = (element.x, element.y, element.angle);
    let points: Vec<Point> = element
        .points()
        .unwrap_or(&[])
        .iter()
        .map(|&p| point_rotate_rads([p[0] + x, p[1] + y], center, angle))
        .collect();
    // `polylineFromPoints`
    let polyline: Vec<LineSegment> = points
        .windows(2)
        .map(|w| line_segment(w[0], w[1]))
        .collect();
    if is_closed {
        // `polygonFromPoints(polyline.flat())`
        let flat: Vec<Point> = polyline.iter().flat_map(|s| [s[0], s[1]]).collect();
        GeometricShape::Polygon(polygon_from_points(&flat))
    } else {
        GeometricShape::Polyline(polyline)
    }
}

/// `getElementShape(element, elementsMap)` (`shape.ts`): the element's pure
/// geometric shape.
fn get_element_shape(element: &Element, elements_map: ElementsMap<'_>) -> GeometricShape {
    match &element.data {
        ElementData::Rectangle
        | ElementData::StickyNote { .. }
        | ElementData::Diamond
        | ElementData::Frame { .. }
        | ElementData::MagicFrame { .. }
        | ElementData::Embeddable
        | ElementData::Image(_)
        | ElementData::Iframe
        | ElementData::Text(_)
        | ElementData::Selection => get_polygon_shape(element),
        ElementData::Arrow(_) | ElementData::Line { .. } => {
            let [_, _, _, _, cx, cy] = get_element_absolute_coords(element, elements_map, false);
            if should_test_inside(element) {
                get_closed_curve_shape(element, [cx, cy])
            } else {
                get_curve_shape(element, [cx, cy])
            }
        }
        ElementData::Ellipse => GeometricShape::Ellipse,
        ElementData::Freedraw(_) => {
            let [_, _, _, _, cx, cy] = get_element_absolute_coords(element, elements_map, false);
            get_freedraw_shape(element, [cx, cy], should_test_inside(element))
        }
        ElementData::Unknown(_) => GeometricShape::None,
    }
}

/// `_isRectanguloidElement(element)` (`bounds.ts`).
fn is_rectanguloid_for_segments(element: &Element) -> bool {
    match &element.data {
        ElementData::Rectangle
        | ElementData::StickyNote { .. }
        | ElementData::Image(_)
        | ElementData::Iframe
        | ElementData::Embeddable
        | ElementData::Frame { .. }
        | ElementData::MagicFrame { .. } => true,
        ElementData::Text(t) => t.container_id.as_deref().map_or(true, str::is_empty),
        _ => false,
    }
}

/// Consecutive points as segments.
fn segments_through(points: &[Point]) -> Vec<LineSegment> {
    points
        .windows(2)
        .map(|w| line_segment(w[0], w[1]))
        .collect()
}

/// `getRotatedSides(sides, center, angle)` (`bounds.ts`).
fn get_rotated_sides(sides: &[LineSegment], center: Point, angle: f64) -> Vec<LineSegment> {
    sides
        .iter()
        .map(|side| {
            line_segment(
                point_rotate_rads(side[0], center, angle),
                point_rotate_rads(side[1], center, angle),
            )
        })
        .collect()
}

/// `getSegmentsOnCurve(curve, center, angle)` (`bounds.ts`).
fn get_segments_on_curve(c: &Curve, center: Point, angle: f64) -> Vec<LineSegment> {
    let points = points_on_bezier_curves(c, 10.0, None);
    points
        .windows(2)
        .map(|w| {
            line_segment(
                point_rotate_rads(w[0], center, angle),
                point_rotate_rads(w[1], center, angle),
            )
        })
        .collect()
}

/// `getSegmentsOnEllipse(ellipse)` (`bounds.ts`): 90 chords.
fn get_segments_on_ellipse(ellipse: &Element) -> Vec<LineSegment> {
    let center = [
        ellipse.x + ellipse.width / 2.0,
        ellipse.y + ellipse.height / 2.0,
    ];
    let a = ellipse.width / 2.0;
    let b = ellipse.height / 2.0;
    let n = 90;
    let delta_t = (std::f64::consts::PI * 2.0) / n as f64;
    let points: Vec<Point> = (0..n)
        .map(|i| {
            let t = i as f64 * delta_t;
            let x = center[0] + a * jsmath::cos(t);
            let y = center[1] + b * jsmath::sin(t);
            point_rotate_rads([x, y], center, ellipse.angle)
        })
        .collect();
    let mut segments = segments_through(&points);
    segments.push(line_segment(points[points.len() - 1], points[0]));
    segments
}

/// `getElementLineSegments(element, elementsMap)` (`bounds.ts`): the
/// segments approximating the element's outline, for visual (rather than
/// bounding box) collision detection.
pub fn get_element_line_segments(
    element: &Element,
    elements_map: ElementsMap<'_>,
) -> Vec<LineSegment> {
    let shape = get_element_shape(element, elements_map);
    let [x1, y1, x2, y2, cx, cy] = get_element_absolute_coords(element, elements_map, false);
    let center = [cx, cy];

    match shape {
        GeometricShape::Polycurve(curves) => {
            let points_on_curves: Vec<Vec<Point>> = curves
                .iter()
                .map(|c| points_on_bezier_curves(c, 10.0, None))
                .collect();
            let open_path = match &element.data {
                ElementData::Line { polygon, .. } => !polygon,
                ElementData::Arrow(_) => true,
                _ => false,
            };
            if open_path {
                points_on_curves
                    .iter()
                    .flat_map(|points| segments_through(points))
                    .collect()
            } else {
                segments_through(&points_on_curves.concat())
            }
        }
        GeometricShape::Polyline(segments) => segments,
        _ if is_rectanguloid_for_segments(element) => {
            let (sides, corners) = deconstruct_rectanguloid_element(element, 0.0);
            let corner_segments: Vec<LineSegment> = corners
                .iter()
                .flat_map(|c| get_segments_on_curve(c, center, element.angle))
                .collect();
            let mut out = get_rotated_sides(&sides, center, element.angle);
            out.extend(corner_segments);
            out
        }
        _ if matches!(element.data, ElementData::Diamond) => {
            let (sides, corners) = deconstruct_diamond_element(element, 0.0);
            let corner_segments: Vec<LineSegment> = corners
                .iter()
                .flat_map(|c| get_segments_on_curve(c, center, element.angle))
                .collect();
            let mut out = get_rotated_sides(&sides, center, element.angle);
            out.extend(corner_segments);
            out
        }
        GeometricShape::Polygon(points) => {
            if is_text_element(element) {
                if let Some(container) = get_container_element(element, elements_map) {
                    if is_linear_element(container) {
                        return vec![
                            line_segment([x1, y1], [x2, y1]),
                            line_segment([x2, y1], [x2, y2]),
                            line_segment([x2, y2], [x1, y2]),
                            line_segment([x1, y2], [x1, y1]),
                        ];
                    }
                }
            }
            segments_through(&points)
        }
        GeometricShape::Ellipse => get_segments_on_ellipse(element),
        // DEVIATION: upstream throws reading `shape.type` of an unknown
        // element type; we fall through to its bounding-box segments
        GeometricShape::None => {
            let [nw, ne, sw, se, _, _, w, e] = [
                [x1, y1],
                [x2, y1],
                [x1, y2],
                [x2, y2],
                [cx, y1],
                [cx, y2],
                [x1, cy],
                [x2, cy],
            ]
            .map(|p| point_rotate_rads(p, center, element.angle));
            vec![
                line_segment(nw, ne),
                line_segment(sw, se),
                line_segment(nw, sw),
                line_segment(ne, se),
                line_segment(nw, e),
                line_segment(sw, e),
                line_segment(ne, w),
                line_segment(se, w),
            ]
        }
    }
}

// ---------------------------------------------------------------------------
// box selection
// ---------------------------------------------------------------------------

/// `type` of `elementsOverlappingBBox`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BBoxOverlap {
    /// Elements inside the bounds.
    Contain,
    /// Elements overlapping or inside the bounds.
    Overlap,
}

/// Options of [`elements_overlapping_bbox`].
#[derive(Clone, Copy, Debug)]
pub struct OverlapOptions {
    pub kind: BBoxOverlap,
    pub exclude_elements_in_frames: bool,
    /// Skip what [`should_ignore_element_from_selection`] ignores.
    pub ignore_unselectable: bool,
    /// Whether elements extend by their stroke, as they render (default true).
    pub include_stroke: bool,
}

/// `shouldIgnoreElementFromSelection(element)` (`selection.ts`): locked
/// elements and bound texts.
pub fn should_ignore_element_from_selection(element: &Element) -> bool {
    element.locked || is_bound_to_container(element)
}

fn clip_to(b: Bounds, frame: Bounds) -> Bounds {
    [
        jsmath::max(b[0], frame[0]),
        jsmath::max(b[1], frame[1]),
        jsmath::min(b[2], frame[2]),
        jsmath::min(b[3], frame[3]),
    ]
}

/// `elementsOverlappingBBox({elements, elementsMap, bounds, type, ...})`
/// (`bounds.ts`): positions in `elements` of the elements inside (or, for
/// [`BBoxOverlap::Overlap`], also overlapping) `bounds`, in array order.
/// Groups count whole: with `Contain`, a member is dropped unless every
/// (selectable) member of its outermost group is in; with `Overlap`, one
/// member brings in the rest.
pub fn elements_overlapping_bbox(
    elements: &[Element],
    elements_map: ElementsMap<'_>,
    bounds: Bounds,
    opts: OverlapOptions,
) -> Vec<usize> {
    let selection_bounds = bounds;
    let [sx1, sy1, sx2, sy2] = selection_bounds;
    let selection_edges = [
        line_segment([sx1, sy1], [sx2, sy1]),
        line_segment([sx2, sy1], [sx2, sy2]),
        line_segment([sx2, sy2], [sx1, sy2]),
        line_segment([sx1, sy2], [sx1, sy1]),
    ];

    let mut frames_in_selection: Option<HashSet<&str>> =
        opts.exclude_elements_in_frames.then(HashSet::new);
    let mut groups: HashMap<&str, Vec<usize>> = HashMap::new();
    let mut in_selection: BTreeSet<usize> = BTreeSet::new();

    for (index, element) in elements.iter().enumerate() {
        if opts.ignore_unselectable && should_ignore_element_from_selection(element) {
            continue;
        }

        // Track only selectable top-level group members
        if let Some(group_id) = element.group_ids.last() {
            groups.entry(group_id.as_str()).or_default().push(index);
        }

        let stroke_width = if opts.include_stroke {
            element.stroke_width
        } else {
            0.0
        };
        let b = get_element_bounds(element, elements_map, false);
        let mut element_aabb = [
            b[0] - stroke_width / 2.0,
            b[1] - stroke_width / 2.0,
            b[2] + stroke_width / 2.0,
            b[3] + stroke_width / 2.0,
        ];

        // Whether the element bounds should include the bound text element bounds
        let mut label_aabb: Option<Bounds> = None;
        if is_arrow_element(element) {
            if let Some(text) = get_bound_text_element(element, elements_map) {
                let [x, y] = lee::get_bound_text_element_position(element, text, elements_map);
                label_aabb = Some([x, y, x + text.width, y + text.height]);
            }
        }

        // Clip element bounds by its containing frame (if any), since only the
        // visible (frame-clipped) portion of the element is relevant
        if let Some(frame) = get_containing_frame(element, elements_map) {
            if is_frame_clippable(element, elements_map)
                && element_overlaps_with_frame(element, frame, elements_map)
            {
                let frame_aabb = get_element_bounds(frame, elements_map, false);
                element_aabb = clip_to(element_aabb, frame_aabb);
                label_aabb = label_aabb.map(|l| clip_to(l, frame_aabb));
            }
        }

        let common_aabb = match label_aabb {
            Some(l) => [
                jsmath::min(l[0], element_aabb[0]),
                jsmath::min(l[1], element_aabb[1]),
                jsmath::max(l[2], element_aabb[2]),
                jsmath::max(l[3], element_aabb[3]),
            ],
            None => element_aabb,
        };

        // 1. the selection box wraps the element's AABB
        if bounds_contain_bounds(selection_bounds, common_aabb) {
            if let Some(frames) = frames_in_selection.as_mut() {
                if is_frame_like_element(element) {
                    frames.insert(&element.id);
                }
            }
            in_selection.insert(index);
            continue;
        }

        if opts.kind != BBoxOverlap::Overlap {
            continue;
        }

        // 2. the label is overlapped by the selection box
        if label_aabb.is_some_and(|l| do_bounds_intersect(selection_bounds, l)) {
            in_selection.insert(index);
            continue;
        }

        // 3. the selection intersects the element's outline
        if do_bounds_intersect(selection_bounds, element_aabb) {
            let center = element_center_point(element, elements_map, 0.0, 0.0);
            let mut has_intersection =
                if is_linear_element(element) || is_free_draw_element(element) {
                    element.points().unwrap_or(&[]).iter().any(|point| {
                        let rotated = point_rotate_rads(
                            [element.x + point[0], element.y + point[1]],
                            center,
                            element.angle,
                        );
                        point_inside_bounds(rotated, selection_bounds)
                    })
                } else {
                    let nr = get_element_bounds(element, elements_map, true);
                    [
                        [(nr[0] + nr[2]) / 2.0, nr[1]],
                        [nr[2], (nr[1] + nr[3]) / 2.0],
                        [(nr[0] + nr[2]) / 2.0, nr[3]],
                        [nr[0], (nr[1] + nr[3]) / 2.0],
                    ]
                    .into_iter()
                    .map(|p| point_rotate_rads(p, center, element.angle))
                    .any(|point| {
                        point_inside_bounds(
                            point_rotate_rads(point, center, element.angle),
                            selection_bounds,
                        )
                    })
                };

            if !has_intersection {
                has_intersection = selection_edges.iter().any(|edge| {
                    !intersect_element_with_line_segment(
                        element,
                        elements_map,
                        *edge,
                        stroke_width / 2.0,
                        true,
                    )
                    .is_empty()
                });
            }

            if has_intersection {
                if let Some(frames) = frames_in_selection.as_mut() {
                    if is_frame_like_element(element) {
                        frames.insert(&element.id);
                    }
                }
                in_selection.insert(index);
                continue;
            }
        }
    }

    if let Some(frames) = &frames_in_selection {
        in_selection.retain(|&i| {
            !elements[i]
                .frame_id
                .as_deref()
                .is_some_and(|f| !f.is_empty() && frames.contains(f))
        });
    }

    let group_of = |i: usize| -> Option<&Vec<usize>> {
        elements[i]
            .group_ids
            .last()
            .and_then(|g| groups.get(g.as_str()))
    };
    match opts.kind {
        BBoxOverlap::Overlap => {
            let current: Vec<usize> = in_selection.iter().copied().collect();
            for i in current {
                if let Some(group) = group_of(i) {
                    in_selection.extend(group.iter().copied());
                }
            }
        }
        BBoxOverlap::Contain => {
            // iterating a Set while deleting from it visits the remaining
            // entries in insertion (here: array) order
            let current: Vec<usize> = in_selection.iter().copied().collect();
            for i in current {
                if !in_selection.contains(&i) {
                    continue;
                }
                if let Some(group) = group_of(i) {
                    if !group.iter().all(|g| in_selection.contains(g)) {
                        in_selection.remove(&i);
                    }
                }
            }
        }
    }

    in_selection.into_iter().collect()
}

// ---------------------------------------------------------------------------
// frame geometry (frame.ts)
// ---------------------------------------------------------------------------

/// `isElementIntersectingFrame(element, frame, elementsMap)` (`frame.ts`):
/// the outlines cross.
pub fn is_element_intersecting_frame(
    element: &Element,
    frame: &Element,
    elements_map: ElementsMap<'_>,
) -> bool {
    let frame_line_segments = get_element_line_segments(frame, elements_map);
    let element_line_segments = get_element_line_segments(element, elements_map);
    frame_line_segments.iter().any(|f| {
        element_line_segments
            .iter()
            .any(|e| segments_intersect_at(*f, *e).is_some())
    })
}

/// `getFrameInnerBounds(frame, elementsMap)` (`frame.ts`): what's in the
/// frame, to a hair beyond its edges.
fn get_frame_inner_bounds(frame: &Element, elements_map: ElementsMap<'_>) -> Bounds {
    let [x1, y1, x2, y2] = get_element_bounds(frame, elements_map, false);
    [
        x1 - PRECISION,
        y1 - PRECISION,
        x2 + PRECISION,
        y2 + PRECISION,
    ]
}

/// `getElementsCompletelyInFrame(elements, frame, elementsMap)`
/// (`frame.ts`): positions of the elements inside the frame (by their
/// outlines, without stroke) that are in no frame or in this one, leaving
/// out groups containing frames.
pub fn get_elements_completely_in_frame(
    elements: &[Element],
    frame: &Element,
    elements_map: ElementsMap<'_>,
) -> Vec<usize> {
    let inside = elements_overlapping_bbox(
        elements,
        elements_map,
        get_frame_inner_bounds(frame, elements_map),
        OverlapOptions {
            kind: BBoxOverlap::Contain,
            exclude_elements_in_frames: false,
            ignore_unselectable: true,
            include_stroke: false,
        },
    );
    omit_groups_containing_frame_likes(elements, Some(&inside))
        .into_iter()
        .filter(|&i| {
            let element = &elements[i];
            let frame_id = element.frame_id.as_deref().filter(|f| !f.is_empty());
            (!is_frame_like_element(element) && frame_id.is_none())
                || frame_id == Some(frame.id.as_str())
        })
        .collect()
}

/// `isElementContainingFrame(element, frame, elementsMap)` (`frame.ts`).
pub fn is_element_containing_frame(
    element: &Element,
    frame: &Element,
    elements_map: ElementsMap<'_>,
) -> bool {
    bounds_contain_bounds(
        get_element_bounds(element, elements_map, false),
        get_element_bounds(frame, elements_map, false),
    )
}

/// `getElementsIntersectingFrame(elements, frame)` (`frame.ts`).
pub fn get_elements_intersecting_frame(elements: &[Element], frame: &Element) -> Vec<usize> {
    let elements_map = ElementsMap::new(elements);
    elements
        .iter()
        .enumerate()
        .filter(|(_, e)| is_element_intersecting_frame(e, frame, elements_map))
        .map(|(i, _)| i)
        .collect()
}

/// `elementsAreInFrameBounds(elements, frame, elementsMap)` (`frame.ts`):
/// the common bounds of `elements` (measured among themselves, as
/// `getCommonBounds(elements)`) lie within the frame.
pub fn elements_are_in_frame_bounds(
    elements: &[&Element],
    frame: &Element,
    elements_map: ElementsMap<'_>,
) -> bool {
    let [fx1, fy1, fx2, fy2] = get_frame_inner_bounds(frame, elements_map);
    let owned: Vec<Element> = elements.iter().map(|e| (*e).clone()).collect();
    let [ex1, ey1, ex2, ey2] = get_common_bounds(&owned, None);
    fx1 <= ex1 && fy1 <= ey1 && fx2 >= ex2 && fy2 >= ey2
}

/// `elementOverlapsWithFrame(element, frame, elementsMap)` (`frame.ts`):
/// inside the frame, crossing its outline, or containing it.
pub fn element_overlaps_with_frame(
    element: &Element,
    frame: &Element,
    elements_map: ElementsMap<'_>,
) -> bool {
    elements_are_in_frame_bounds(&[element], frame, elements_map)
        || is_element_intersecting_frame(element, frame, elements_map)
        || is_element_containing_frame(element, frame, elements_map)
}

/// `isCursorInFrame(cursorCoords, frame, elementsMap)` (`frame.ts`).
pub fn is_cursor_in_frame(cursor: Point, frame: &Element, elements_map: ElementsMap<'_>) -> bool {
    let [fx1, fy1, fx2, fy2, _, _] = get_element_absolute_coords(frame, elements_map, false);
    is_point_within_bounds([fx1, fy1], cursor, [fx2, fy2])
}

fn elements_in_groups<'a>(elements: &'a [Element], group_ids: &[String]) -> Vec<&'a Element> {
    group_ids
        .iter()
        .flat_map(|g| elements.iter().filter(move |e| e.group_ids.contains(g)))
        .collect()
}

/// `groupsAreAtLeastIntersectingTheFrame(elements, groupIds, frame)` (`frame.ts`).
pub fn groups_are_at_least_intersecting_the_frame(
    elements: &[Element],
    group_ids: &[String],
    frame: &Element,
) -> bool {
    let elements_map = ElementsMap::new(elements);
    let in_group = elements_in_groups(elements, group_ids);
    if in_group.is_empty() {
        return true;
    }
    in_group.iter().any(|e| {
        elements_are_in_frame_bounds(&[e], frame, elements_map)
            || is_element_intersecting_frame(e, frame, elements_map)
    })
}

/// `groupsAreCompletelyOutOfFrame(elements, groupIds, frame)` (`frame.ts`).
pub fn groups_are_completely_out_of_frame(
    elements: &[Element],
    group_ids: &[String],
    frame: &Element,
) -> bool {
    let elements_map = ElementsMap::new(elements);
    let in_group = elements_in_groups(elements, group_ids);
    if in_group.is_empty() {
        return true;
    }
    !in_group.iter().any(|e| {
        elements_are_in_frame_bounds(&[e], frame, elements_map)
            || is_element_intersecting_frame(e, frame, elements_map)
    })
}

/// `getElementsInGroup(elementsMap, groupId)` over a map's values.
fn map_elements_in_group<'a>(elements_map: ElementsMap<'a>, group_id: &str) -> Vec<&'a Element> {
    elements_map
        .values()
        .filter(|e| e.group_ids.iter().any(|g| g == group_id))
        .collect()
}

/// `getElementsInNewFrame(elements, frame, elementsMap)` (`frame.ts`):
/// positions in `elements` of what a newly drawn frame takes in: the
/// elements completely inside it, with groups only if wholly inside.
pub fn get_elements_in_new_frame(
    elements: &[Element],
    frame: &Element,
    elements_map: ElementsMap<'_>,
) -> Vec<usize> {
    let completely_in = get_elements_completely_in_frame(elements, frame, elements_map);
    let candidates = omit_groups_containing_frame_likes(elements, Some(&completely_in));
    omit_partial_groups(elements, &candidates, frame, elements_map)
}

/// `omitPartialGroups(elements, frame, allElementsMap)` (`frame.ts`): drops
/// the elements of `subset` whose groups do not lie wholly in the frame.
pub fn omit_partial_groups(
    elements: &[Element],
    subset: &[usize],
    frame: &Element,
    all_elements_map: ElementsMap<'_>,
) -> Vec<usize> {
    let mut out = Vec::new();
    let mut checked_groups: HashMap<String, bool> = HashMap::new();
    for &i in subset {
        let element = &elements[i];
        let mut should_omit = false;
        if !element.group_ids.is_empty() {
            // if some partial group should be omitted, then all elements in that group should be omitted
            if element
                .group_ids
                .iter()
                .any(|g| checked_groups.get(g).copied().unwrap_or(false))
            {
                should_omit = true;
            } else {
                let mut seen: HashSet<*const Element> = HashSet::new();
                let all_in_group: Vec<&Element> = element
                    .group_ids
                    .iter()
                    .flat_map(|g| map_elements_in_group(all_elements_map, g))
                    .filter(|e| seen.insert(*e as *const Element))
                    .collect();
                should_omit = !elements_are_in_frame_bounds(&all_in_group, frame, all_elements_map);
            }
            for g in &element.group_ids {
                checked_groups.insert(g.clone(), should_omit);
            }
        }
        if !should_omit {
            out.push(i);
        }
    }
    out
}

/// `getContainingFrame(element, elementsMap)` (`frame.ts`).
pub fn get_containing_frame<'a>(
    element: &Element,
    elements_map: ElementsMap<'a>,
) -> Option<&'a Element> {
    let frame_id = element.frame_id.as_deref().filter(|f| !f.is_empty())?;
    elements_map.get(frame_id)
}

/// `isFrameClippable(element, elementsMap)` (`frame.ts`): whether frames
/// clip the element. Arrows (with their labels) aren't, so that they can
/// connect elements across and out of frames.
pub fn is_frame_clippable(element: &Element, elements_map: ElementsMap<'_>) -> bool {
    if is_arrow_element(element) {
        return false;
    }
    if let Some(container_id) = element
        .text()
        .and_then(|t| t.container_id.as_deref())
        .filter(|c| !c.is_empty())
    {
        return !elements_map.get(container_id).is_some_and(is_arrow_element);
    }
    true
}

/// `getElementsOverlappingFrame(elements, frame, elementsMap)` (`frame.ts`):
/// positions of the elements whose bounds overlap the frame's and that are
/// visible in it.
pub fn get_elements_overlapping_frame(
    elements: &[Element],
    frame: &Element,
    elements_map: ElementsMap<'_>,
) -> Vec<usize> {
    let frame_bounds = get_element_bounds(frame, elements_map, false);
    elements
        .iter()
        .enumerate()
        .filter(|(_, el)| {
            let container = el
                .text()
                .and_then(|t| t.container_id.as_deref())
                .filter(|c| !c.is_empty())
                .and_then(|c| elements_map.get(c));
            // an arrow's label is placed, and thus shown, with its arrow
            let target = match container {
                Some(c) if is_arrow_element(c) => c,
                _ => el,
            };
            let target_frame_id = target.frame_id.as_deref().filter(|f| !f.is_empty());
            (target_frame_id.is_none()
                || target_frame_id == Some(frame.id.as_str())
                || !is_frame_clippable(target, elements_map))
                && do_bounds_intersect(
                    get_element_bounds(target, elements_map, false),
                    frame_bounds,
                )
        })
        .map(|(i, _)| i)
        .collect()
}

/// `filterElementsEligibleAsFrameChildren(elements, frame)` (`frame.ts`):
/// positions in `elements` of those that may join the frame: no frames or
/// children of other frames among them, no groups containing frames, and
/// only what overlaps the frame (a group if any member does).
pub fn filter_elements_eligible_as_frame_children(
    elements: &[Element],
    frame: &Element,
) -> Vec<usize> {
    let elements_map = ElementsMap::new(elements);
    let candidates = omit_groups_containing_frame_likes(elements, None);

    let other_frames: HashSet<&str> = candidates
        .iter()
        .map(|&i| &elements[i])
        .filter(|e| is_frame_like_element(e) && e.id != frame.id)
        .map(|e| e.id.as_str())
        .collect();

    let mut processed_groups: HashSet<&str> = HashSet::new();
    let mut eligible: Vec<usize> = Vec::new();

    for &i in &candidates {
        let element = &elements[i];
        // don't add frames or their children
        if is_frame_like_element(element)
            || element
                .frame_id
                .as_deref()
                .is_some_and(|f| !f.is_empty() && other_frames.contains(f))
        {
            continue;
        }
        if let Some(shallowest) = element.group_ids.last() {
            if processed_groups.insert(shallowest) {
                let group_elements: Vec<usize> = candidates
                    .iter()
                    .copied()
                    .filter(|&j| elements[j].group_ids.contains(shallowest))
                    .collect();
                if group_elements
                    .iter()
                    .any(|&j| element_overlaps_with_frame(&elements[j], frame, elements_map))
                {
                    eligible.extend(group_elements);
                }
            }
        } else if element_overlaps_with_frame(element, frame, elements_map) {
            eligible.push(i);
        }
    }
    eligible
}

// ---------------------------------------------------------------------------
// membership while dragging
// ---------------------------------------------------------------------------

/// The part of upstream's `AppState` frame membership reads while elements
/// are dragged (`selectedElementIds`, `selectedElementsAreBeingDragged`,
/// `frameToHighlight`, `editingGroupId`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FrameMembershipState {
    pub selected_element_ids: BTreeSet<String>,
    pub selected_elements_are_being_dragged: bool,
    /// Id of the frame the dragged elements are over.
    pub frame_to_highlight: Option<String>,
    pub editing_group_id: Option<String>,
}

impl FrameMembershipState {
    fn is_selected(&self, id: &str) -> bool {
        self.selected_element_ids.contains(id)
    }

    fn editing_group_id(&self) -> Option<&str> {
        self.editing_group_id.as_deref().filter(|g| !g.is_empty())
    }
}

/// `getTargetFrame(element, elementsMap, appState)` (`frame.ts`): the frame
/// the element is going to be added to or removed from.
pub fn get_target_frame<'a>(
    element: &Element,
    elements_map: ElementsMap<'a>,
    state: &FrameMembershipState,
) -> Option<&'a Element> {
    let element = if is_text_element(element) {
        get_container_element(element, elements_map).unwrap_or(element)
    } else {
        element
    };
    let frame_id = element.frame_id.as_deref().filter(|f| !f.is_empty());

    // if the element and its containing frame are both selected, then
    // the containing frame is the target frame
    if let Some(frame_id) = frame_id {
        if state.is_selected(&element.id) && state.is_selected(frame_id) {
            return get_containing_frame(element, elements_map);
        }
    }

    if state.is_selected(&element.id) && state.selected_elements_are_being_dragged {
        state
            .frame_to_highlight
            .as_deref()
            .and_then(|id| elements_map.get(id))
    } else {
        get_containing_frame(element, elements_map)
    }
}

/// `isElementInFrame(element, allElementsMap, appState, opts)` (`frame.ts`):
/// whether the element is (still) in its target frame (`target_frame`, or
/// [`get_target_frame`]). Only selected elements being dragged are tested;
/// the rest count as in. Groups go as one: they're in if any member
/// overlaps the frame. `checked_groups` caches the verdict per group.
pub fn is_element_in_frame(
    element: &Element,
    all_elements_map: ElementsMap<'_>,
    state: &FrameMembershipState,
    target_frame: Option<&Element>,
    mut checked_groups: Option<&mut HashMap<String, bool>>,
) -> bool {
    let Some(frame) = target_frame.or_else(|| get_target_frame(element, all_elements_map, state))
    else {
        return false;
    };

    let element = if is_text_element(element) {
        get_container_element(element, all_elements_map).unwrap_or(element)
    } else {
        element
    };

    let set_groups_in_frame =
        |is_in_frame: bool, checked: &mut Option<&mut HashMap<String, bool>>| {
            if let Some(checked) = checked.as_deref_mut() {
                for group_id in &element.group_ids {
                    checked.insert(group_id.clone(), is_in_frame);
                }
            }
        };

    // if the element is not selected, or it is selected but not being dragged,
    // frame membership won't update, so return true
    if !state.is_selected(&element.id)
        || !state.selected_elements_are_being_dragged
        // if both frame and element are selected, won't update membership
        || (state.is_selected(&element.id) && state.is_selected(&frame.id))
    {
        return true;
    }

    if element.group_ids.is_empty() {
        return element_overlaps_with_frame(element, frame, all_elements_map);
    }

    if let Some(checked) = checked_groups.as_deref() {
        for gid in &element.group_ids {
            if let Some(&v) = checked.get(gid) {
                return v;
            }
        }
    }

    // a Set of the group members (in first-seen order)
    let mut seen: HashSet<*const Element> = HashSet::new();
    let mut all_elements_in_group: Vec<&Element> = element
        .group_ids
        .iter()
        .filter(|gid| {
            checked_groups
                .as_deref()
                .map_or(true, |c| !c.contains_key(*gid))
        })
        .flat_map(|gid| map_elements_in_group(all_elements_map, gid))
        .filter(|e| seen.insert(*e as *const Element))
        .collect();

    if state.editing_group_id().is_some() && state.selected_elements_are_being_dragged {
        let editing_group_overlaps_frame = state.frame_to_highlight.is_some();
        if editing_group_overlaps_frame {
            return true;
        }
        // `getSelectedElements(allElementsMap, appState)`
        all_elements_in_group.retain(|e| !state.is_selected(&e.id) || e.is_deleted);
    }

    if all_elements_in_group
        .iter()
        .any(|e| is_frame_like_element(e))
    {
        set_groups_in_frame(false, &mut checked_groups);
        return false;
    }

    if all_elements_in_group
        .iter()
        .any(|e| element_overlaps_with_frame(e, frame, all_elements_map))
    {
        set_groups_in_frame(true, &mut checked_groups);
        return true;
    }

    false
}

// ---------------------------------------------------------------------------
// hit testing (App.tsx)
// ---------------------------------------------------------------------------

/// `DEFAULT_COLLISION_THRESHOLD` (`common/src/constants.ts`):
/// `2 * SIDE_RESIZING_THRESHOLD - EPSILON`.
pub const DEFAULT_COLLISION_THRESHOLD: f64 = 2.0 * (2.0 * 2.0) - 0.00001;

/// The parts of the editor's state its hit tests read.
#[derive(Clone, Debug, PartialEq)]
pub struct HitTestContext {
    /// `appState.zoom.value`.
    pub zoom: f64,
    /// `appState.selectedElementIds`: selected elements are hit anywhere in
    /// their bounding box.
    pub selected_element_ids: BTreeSet<String>,
    /// `appState.frameRendering.enabled && appState.frameRendering.clip`.
    pub frame_clip: bool,
    /// `editorInterface.userAgent.isMobileDevice`.
    pub is_mobile_device: bool,
}

impl Default for HitTestContext {
    fn default() -> Self {
        Self {
            zoom: 1.0,
            selected_element_ids: BTreeSet::new(),
            frame_clip: true,
            is_mobile_device: false,
        }
    }
}

/// `App.getElementHitThreshold(element)`.
pub fn get_element_hit_threshold(element: &Element, zoom: f64) -> f64 {
    jsmath::max(
        element.stroke_width / 2.0 + 0.1,
        0.85 * (DEFAULT_COLLISION_THRESHOLD / zoom),
    )
}

/// `hasBoundingBox([element], appState, editorInterface)`
/// (`transformHandles.ts`) for one element outside the line editor.
fn has_bounding_box(element: &Element, is_mobile_device: bool) -> bool {
    super::transform_handles::has_bounding_box(
        &[element],
        None,
        &super::transform_handles::EditorInterface {
            is_mobile_device,
            ..Default::default()
        },
    )
}

/// `App.hitElement(x, y, element)`: the element's bounding box if selected,
/// its bound text, or the element itself.
///
/// DEVIATION: frames' name labels are not hit (`frameNameBoundsCache`
/// depends on the view's zoom and fonts). A name sits above its frame, so
/// this only matters within the hit threshold of the frame's top edge.
pub fn hit_element(
    x: f64,
    y: f64,
    element: &Element,
    elements_map: ElementsMap<'_>,
    ctx: &HitTestContext,
) -> bool {
    let threshold = get_element_hit_threshold(element, ctx.zoom);
    if ctx.selected_element_ids.contains(&element.id)
        && has_bounding_box(element, ctx.is_mobile_device)
        && hit_element_bounding_box([x, y], element, elements_map, threshold)
    {
        return true;
    }
    if hit_element_bound_text([x, y], element, elements_map) {
        return true;
    }
    hit_element_itself(HitTestArgs {
        point: [x, y],
        element,
        threshold,
        elements_map,
        frame_name_bound: None,
        override_should_test_inside: false,
    })
}

/// `App.isClippedByFrameAt(x, y, element)`: the element's frame clips it
/// away at the position.
pub fn is_clipped_by_frame_at(
    x: f64,
    y: f64,
    element: &Element,
    elements_map: ElementsMap<'_>,
    ctx: &HitTestContext,
) -> bool {
    get_containing_frame(element, elements_map).is_some_and(|frame| {
        ctx.frame_clip
            && !is_iframe_like_element(element)
            && is_frame_clippable(element, elements_map)
            && !is_cursor_in_frame([x, y], frame, elements_map)
    })
}

/// `App.getElementsAtPosition(x, y, {includeBoundTextElement,
/// includeLockedElements})`: positions in `elements` of the non-deleted
/// elements hit at the point, bottom to top, iframes last.
pub fn get_elements_at_position(
    elements: &[Element],
    x: f64,
    y: f64,
    include_bound_text_element: bool,
    include_locked_elements: bool,
    ctx: &HitTestContext,
) -> Vec<usize> {
    let elements_map = ElementsMap::non_deleted(elements);
    let mut iframe_likes = Vec::new();
    let mut hits: Vec<usize> = elements
        .iter()
        .enumerate()
        .filter(|(_, e)| !e.is_deleted)
        .filter(|(_, e)| {
            (include_locked_elements || !e.locked)
                && (include_bound_text_element || !is_bound_to_container(e))
        })
        .filter(|(_, e)| hit_element(x, y, e, elements_map, ctx))
        .filter(|(_, e)| !is_clipped_by_frame_at(x, y, e, elements_map, ctx))
        .filter(|&(i, e)| {
            if is_iframe_like_element(e) {
                iframe_likes.push(i);
                return false;
            }
            true
        })
        .map(|(i, _)| i)
        .collect();
    hits.extend(iframe_likes);
    hits
}

/// Options of [`get_element_at_position`] (`App.getElementAtPosition`'s
/// `opts`).
#[derive(Clone, Copy, Debug, Default)]
pub struct ElementAtPositionOptions<'a> {
    /// Hit bound texts too (ignored with `all_hit_elements`).
    pub include_bound_text_element: bool,
    /// Hit locked elements too (ignored with `all_hit_elements`).
    pub include_locked_elements: bool,
    /// `allHitElements`: the hits at the point, already computed by
    /// [`get_elements_at_position`] (positions in `elements`).
    pub all_hit_elements: Option<&'a [usize]>,
    /// `preferSelected`: the topmost selected hit wins.
    pub prefer_selected: bool,
}

/// `App.getElementAtPosition(x, y, opts)`: position in `elements` of the
/// element a click at the point is about: the topmost hit, unless only its
/// bounding box is hit (it is selected) while the one below is hit itself.
///
/// Frames' name labels are not hit (see the `DEVIATION` on [`hit_element`]).
pub fn get_element_at_position(
    elements: &[Element],
    x: f64,
    y: f64,
    opts: ElementAtPositionOptions<'_>,
    ctx: &HitTestContext,
) -> Option<usize> {
    let computed;
    let all_hit_elements: &[usize] = match opts.all_hit_elements {
        Some(hits) => hits,
        None => {
            computed = get_elements_at_position(
                elements,
                x,
                y,
                opts.include_bound_text_element,
                opts.include_locked_elements,
                ctx,
            );
            &computed
        }
    };

    match all_hit_elements {
        [] => None,
        [only] => Some(*only),
        [.., below, top] => {
            if opts.prefer_selected {
                if let Some(&selected) = all_hit_elements
                    .iter()
                    .rev()
                    .find(|&&i| ctx.selected_element_ids.contains(&elements[i].id))
                {
                    return Some(selected);
                }
            }
            let element_with_highest_z_index = &elements[*top];
            // If we're hitting element with highest z-index only on its bounding box
            // while also hitting other element figure, the latter should be considered.
            let hit = hit_element_itself(HitTestArgs {
                point: [x, y],
                element: element_with_highest_z_index,
                // when overlapping, we would like to be more precise
                threshold: get_element_hit_threshold(element_with_highest_z_index, ctx.zoom) / 2.0,
                elements_map: ElementsMap::non_deleted(elements),
                frame_name_bound: None,
                override_should_test_inside: false,
            });
            Some(if hit { *top } else { *below })
        }
    }
}

/// Options of [`get_top_layer_frame_at_scene_coords`].
#[derive(Clone, Copy, Debug, Default)]
pub struct TopLayerFrameOptions<'a> {
    /// Elements to look through (the dragged ones).
    pub exclude_element_ids: Option<&'a BTreeSet<String>>,
    /// The frame the dragged elements are in, if they share one.
    pub current_frame_id: Option<&'a str>,
}

/// `App.getTopLayerFrameAtSceneCoords(sceneCoords, opts)`: position in
/// `elements` of the frame an element dropped at the point joins: the
/// topmost unlocked frame under the point, unless something above it
/// (and not in it) covers the point.
pub fn get_top_layer_frame_at_scene_coords(
    elements: &[Element],
    scene_coords: Point,
    opts: TopLayerFrameOptions<'_>,
    ctx: &HitTestContext,
) -> Option<usize> {
    let elements_map = ElementsMap::non_deleted(elements);
    let frames_under_cursor: Vec<usize> = elements
        .iter()
        .enumerate()
        .filter(|(_, e)| !e.is_deleted && is_frame_like_element(e))
        .filter(|(_, frame)| !frame.locked && is_cursor_in_frame(scene_coords, frame, elements_map))
        .map(|(i, _)| i)
        .collect();

    let &top_layer_frame = frames_under_cursor.last()?;

    let hit_element =
        get_elements_at_position(elements, scene_coords[0], scene_coords[1], false, true, ctx)
            .into_iter()
            .rev()
            .find(|&i| {
                !opts
                    .exclude_element_ids
                    .is_some_and(|ids| ids.contains(&elements[i].id))
            });

    let Some(hit) = hit_element else {
        return Some(top_layer_frame);
    };
    let hit_element = &elements[hit];

    // case: we're hitting a frame itself (its outline)
    if is_frame_like_element(hit_element) && !hit_element.locked {
        return Some(top_layer_frame);
    }

    // `scene.getElementIndex(id)`: the first element with the id
    let index_of = |id: &str| elements.iter().position(|e| e.id == id);
    if let (Some(hit_index), Some(frame_index)) = (
        index_of(&hit_element.id),
        index_of(&elements[top_layer_frame].id),
    ) {
        if hit_index <= frame_index {
            return Some(top_layer_frame);
        }
    }

    // to support a case of dragging a pre-existing frame child underneath
    // a non-frame element covering the cursor
    if let Some(current_frame_id) = opts.current_frame_id.filter(|f| !f.is_empty()) {
        if let Some(&current) = frames_under_cursor
            .iter()
            .find(|&&f| elements[f].id == current_frame_id)
        {
            return Some(current);
        }
    }

    let hit_frame_id = hit_element.frame_id.as_deref().filter(|f| !f.is_empty())?;
    frames_under_cursor
        .iter()
        .copied()
        .find(|&f| elements[f].id == hit_frame_id)
}
