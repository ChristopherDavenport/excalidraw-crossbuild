//! Port of `packages/math/src/segment.ts`.

use super::line::{line, lines_intersect_at};
use super::point::{point_distance, point_from_vector};
use super::utils::PRECISION;
use super::vector::{vector_add, vector_cross, vector_from_point, vector_scale, vector_subtract};
use super::{LineSegment, Point};
use crate::rough::jsmath;

/// `lineSegment(a, b)` (`segment.ts`).
pub fn line_segment(a: Point, b: Point) -> LineSegment {
    [a, b]
}

/// `segmentsIntersectAt` (`segment.ts`).
pub fn segments_intersect_at(a: LineSegment, b: LineSegment) -> Option<Point> {
    let origin = [0.0, 0.0];
    let a0 = vector_from_point(a[0], origin);
    let a1 = vector_from_point(a[1], origin);
    let b0 = vector_from_point(b[0], origin);
    let b1 = vector_from_point(b[1], origin);
    let r = vector_subtract(a1, a0);
    let s = vector_subtract(b1, b0);
    let denominator = vector_cross(r, s);
    if denominator == 0.0 {
        return None;
    }
    let i = vector_subtract(
        vector_from_point(b[0], origin),
        vector_from_point(a[0], origin),
    );
    let u = vector_cross(i, r) / denominator;
    let t = vector_cross(i, s) / denominator;
    if u == 0.0 {
        return None;
    }
    let p = vector_add(a0, vector_scale(r, t));
    if (0.0..1.0).contains(&t) && (0.0..1.0).contains(&u) {
        return Some(point_from_vector(p, origin));
    }
    None
}

/// `pointOnLineSegment` (`segment.ts`); `threshold` defaults to [`PRECISION`].
pub fn point_on_line_segment(point: Point, line: LineSegment, threshold: Option<f64>) -> bool {
    let distance = distance_to_line_segment(point, line);
    if distance == 0.0 {
        return true;
    }
    distance < threshold.unwrap_or(PRECISION)
}

/// `distanceToLineSegment` (`segment.ts`).
pub fn distance_to_line_segment(point: Point, line: LineSegment) -> f64 {
    point_distance(
        point,
        line_segment_point_at(line, line_segment_closest_parameter(point, line)),
    )
}

/// `lineSegmentPointAt` (`segment.ts`): the point at parameter `t`.
pub fn line_segment_point_at(line: LineSegment, t: f64) -> Point {
    let [[x1, y1], [x2, y2]] = line;
    [x1 + t * (x2 - x1), y1 + t * (y2 - y1)]
}

/// `lineSegmentIntersectionPoints` (`segment.ts`): where two segments cross.
pub fn line_segment_intersection_points(
    l: LineSegment,
    s: LineSegment,
    threshold: Option<f64>,
) -> Option<Point> {
    let candidate = lines_intersect_at(line(l[0], l[1]), line(s[0], s[1]))?;
    if !point_on_line_segment(candidate, s, threshold)
        || !point_on_line_segment(candidate, l, threshold)
    {
        return None;
    }
    Some(candidate)
}

/// `lineSegmentsDistance` (`segment.ts`).
pub fn line_segments_distance(s1: LineSegment, s2: LineSegment) -> f64 {
    if line_segment_intersection_points(s1, s2, None).is_some() {
        return 0.0;
    }
    super::js_min_n(&[
        distance_to_line_segment(s1[0], s2),
        distance_to_line_segment(s1[1], s2),
        distance_to_line_segment(s2[0], s1),
        distance_to_line_segment(s2[1], s1),
    ])
}

/// `lineSegmentClosestParameter` (`segment.ts`): the parameter in `[0, 1]`
/// of the point of the segment closest to `point`.
pub fn line_segment_closest_parameter(point: Point, line: LineSegment) -> f64 {
    let [x, y] = point;
    let [[x1, y1], [x2, y2]] = line;

    let a = x - x1;
    let b = y - y1;
    let c = x2 - x1;
    let d = y2 - y1;

    let dot = a * c + b * d;
    let len_sq = c * c + d * d;
    let mut param = 0.0;
    if len_sq != 0.0 {
        param = dot / len_sq;
    }
    jsmath::max(0.0, jsmath::min(1.0, param))
}
