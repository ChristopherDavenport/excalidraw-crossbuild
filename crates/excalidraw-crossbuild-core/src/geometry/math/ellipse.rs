//! Port of `packages/math/src/ellipse.ts`.

use super::point::{point_distance, point_from_vector, points_equal_default};
use super::utils::PRECISION;
use super::vector::{vector, vector_add, vector_dot, vector_from_point, vector_scale};
use super::{Line, LineSegment, Point};
use crate::rough::jsmath;

/// `Ellipse` (`math/src/types.ts`): axis-aligned.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ellipse {
    pub center: Point,
    pub half_width: f64,
    pub half_height: f64,
}

/// `ellipse(center, halfWidth, halfHeight)` (`ellipse.ts`).
pub fn ellipse(center: Point, half_width: f64, half_height: f64) -> Ellipse {
    Ellipse {
        center,
        half_width,
        half_height,
    }
}

/// `ellipseIncludesPoint` (`ellipse.ts`): inside or on the outline.
pub fn ellipse_includes_point(p: Point, ellipse: &Ellipse) -> bool {
    let normalized_x = (p[0] - ellipse.center[0]) / ellipse.half_width;
    let normalized_y = (p[1] - ellipse.center[1]) / ellipse.half_height;
    normalized_x * normalized_x + normalized_y * normalized_y <= 1.0
}

/// `ellipseTouchesPoint` (`ellipse.ts`); `threshold` defaults to [`PRECISION`].
pub fn ellipse_touches_point(point: Point, ellipse: &Ellipse, threshold: Option<f64>) -> bool {
    ellipse_distance_from_point(point, ellipse) <= threshold.unwrap_or(PRECISION)
}

/// `ellipseDistanceFromPoint` (`ellipse.ts`): distance from `p` to the
/// outline.
pub fn ellipse_distance_from_point(p: Point, ellipse: &Ellipse) -> f64 {
    let a = ellipse.half_width;
    let b = ellipse.half_height;
    let origin = [0.0, 0.0];
    let translated_point = vector_add(
        vector_from_point(p, origin),
        vector_scale(vector_from_point(ellipse.center, origin), -1.0),
    );

    // A circle's outline is equidistant along any ray from the center
    if a == b {
        return (jsmath::hypot(translated_point[0], translated_point[1]) - a).abs();
    }

    let px = translated_point[0].abs();
    let py = translated_point[1].abs();

    let mut tx = 0.707;
    let mut ty = 0.707;

    for _ in 0..3 {
        let x = a * tx;
        let y = b * ty;

        let ex = ((a * a - b * b) * jsmath::pow(tx, 3.0)) / a;
        let ey = ((b * b - a * a) * jsmath::pow(ty, 3.0)) / b;

        let rx = x - ex;
        let ry = y - ey;

        let qx = px - ex;
        let qy = py - ey;

        let r = jsmath::hypot(ry, rx);
        let q = jsmath::hypot(qy, qx);

        if q == 0.0 {
            break;
        }

        tx = jsmath::min(1.0, jsmath::max(0.0, ((qx * r) / q + ex) / a));
        ty = jsmath::min(1.0, jsmath::max(0.0, ((qy * r) / q + ey) / b));
        let t = jsmath::hypot(ty, tx);
        tx /= t;
        ty /= t;
    }

    let min_x = a * tx * if translated_point[0] < 0.0 { -1.0 } else { 1.0 };
    let min_y = b * ty * if translated_point[1] < 0.0 { -1.0 } else { 1.0 };

    point_distance(point_from_vector(translated_point, origin), [min_x, min_y])
}

/// `ellipseSegmentInterceptPoints` (`ellipse.ts`): at most two points where
/// the segment crosses the outline.
pub fn ellipse_segment_intercept_points(e: &Ellipse, s: &LineSegment) -> Vec<Point> {
    let rx = e.half_width;
    let ry = e.half_height;

    let dir = vector_from_point(s[1], s[0]);
    let diff = vector(s[0][0] - e.center[0], s[0][1] - e.center[1], 0.0, 0.0);
    let m_dir = vector(dir[0] / (rx * rx), dir[1] / (ry * ry), 0.0, 0.0);
    let m_diff = vector(diff[0] / (rx * rx), diff[1] / (ry * ry), 0.0, 0.0);

    let a = vector_dot(dir, m_dir);
    let b = vector_dot(dir, m_diff);
    let c = vector_dot(diff, m_diff) - 1.0;
    let d = b * b - a * c;

    let mut intersections = Vec::new();
    let at = |t: f64| {
        [
            s[0][0] + (s[1][0] - s[0][0]) * t,
            s[0][1] + (s[1][1] - s[0][1]) * t,
        ]
    };

    if d > 0.0 {
        let t_a = (-b - d.sqrt()) / a;
        let t_b = (-b + d.sqrt()) / a;
        if (0.0..=1.0).contains(&t_a) {
            intersections.push(at(t_a));
        }
        if (0.0..=1.0).contains(&t_b) {
            intersections.push(at(t_b));
        }
    } else if d == 0.0 {
        let t = -b / a;
        if (0.0..=1.0).contains(&t) {
            intersections.push(at(t));
        }
    }

    intersections
}

/// `ellipseLineIntersectionPoints` (`ellipse.ts`): where an infinite line
/// crosses the outline.
pub fn ellipse_line_intersection_points(e: &Ellipse, l: &Line) -> Vec<Point> {
    let [g, h] = *l;
    let [cx, cy] = e.center;
    let p = jsmath::pow;
    let x1 = g[0] - cx;
    let y1 = g[1] - cy;
    let x2 = h[0] - cx;
    let y2 = h[1] - cy;
    let a = p(x2 - x1, 2.0) / p(e.half_width, 2.0) + p(y2 - y1, 2.0) / p(e.half_height, 2.0);
    let b =
        2.0 * ((x1 * (x2 - x1)) / p(e.half_width, 2.0) + (y1 * (y2 - y1)) / p(e.half_height, 2.0));
    let c = p(x1, 2.0) / p(e.half_width, 2.0) + p(y1, 2.0) / p(e.half_height, 2.0) - 1.0;
    let t1 = (-b + (p(b, 2.0) - 4.0 * a * c).sqrt()) / (2.0 * a);
    let t2 = (-b - (p(b, 2.0) - 4.0 * a * c).sqrt()) / (2.0 * a);
    let candidates: Vec<Point> = [
        [x1 + t1 * (x2 - x1) + cx, y1 + t1 * (y2 - y1) + cy],
        [x1 + t2 * (x2 - x1) + cx, y1 + t2 * (y2 - y1) + cy],
    ]
    .into_iter()
    .filter(|p| !p[0].is_nan() && !p[1].is_nan())
    .collect();

    if candidates.len() == 2 && points_equal_default(candidates[0], candidates[1]) {
        return vec![candidates[0]];
    }
    candidates
}
