//! Port of `packages/math/src/point.ts`.

use super::utils::PRECISION;
use super::{Point, Vector};
use crate::rough::jsmath;

/// `pointFrom(x, y)` (`point.ts`).
pub fn point_from(x: f64, y: f64) -> Point {
    [x, y]
}

/// `pointFromVector` (`point.ts`): `offset + v`.
pub fn point_from_vector(v: Vector, offset: Point) -> Point {
    [offset[0] + v[0], offset[1] + v[1]]
}

/// `pointsEqual` (`point.ts`): equal within `tolerance` (upstream default
/// [`PRECISION`]) on both axes.
pub fn points_equal(a: Point, b: Point, tolerance: f64) -> bool {
    (a[0] - b[0]).abs() < tolerance && (a[1] - b[1]).abs() < tolerance
}

/// `pointsEqual(a, b)` with the default tolerance.
pub fn points_equal_default(a: Point, b: Point) -> bool {
    points_equal(a, b, PRECISION)
}

/// `pointRotateRads` (`point.ts`): rotates `point` about `center` by
/// `angle` radians (clockwise on screen). `!angle` (0 or `NaN`) returns the
/// point unchanged.
pub fn point_rotate_rads(point: Point, center: Point, angle: f64) -> Point {
    if angle == 0.0 || angle.is_nan() {
        return point;
    }
    let [x, y] = point;
    let [cx, cy] = center;
    [
        (x - cx) * jsmath::cos(angle) - (y - cy) * jsmath::sin(angle) + cx,
        (x - cx) * jsmath::sin(angle) + (y - cy) * jsmath::cos(angle) + cy,
    ]
}

/// `pointTranslate` (`point.ts`).
pub fn point_translate(p: Point, v: Vector) -> Point {
    [p[0] + v[0], p[1] + v[1]]
}

/// `pointScaleFromOrigin(p, mid, multiplier)` (`point.ts`): `p` moved
/// away from `mid` by `multiplier` times its distance.
pub fn point_scale_from_origin(p: Point, mid: Point, multiplier: f64) -> Point {
    point_translate(
        mid,
        super::vector_scale(super::vector_from_point(p, mid), multiplier),
    )
}

/// `pointCenter` (`point.ts`).
pub fn point_center(a: Point, b: Point) -> Point {
    [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0]
}

/// `pointDistance` (`point.ts`): `Math.hypot`.
pub fn point_distance(a: Point, b: Point) -> f64 {
    jsmath::hypot(b[0] - a[0], b[1] - a[1])
}

/// `pointDistanceSq` (`point.ts`).
pub fn point_distance_sq(a: Point, b: Point) -> f64 {
    let x_diff = b[0] - a[0];
    let y_diff = b[1] - a[1];
    x_diff * x_diff + y_diff * y_diff
}

/// `isPointWithinBounds` (`point.ts`): `q` inside the box spanned by `p`
/// and `r`, edges included.
pub fn is_point_within_bounds(p: Point, q: Point, r: Point) -> bool {
    q[0] <= jsmath::max(p[0], r[0])
        && q[0] >= jsmath::min(p[0], r[0])
        && q[1] <= jsmath::max(p[1], r[1])
        && q[1] >= jsmath::min(p[1], r[1])
}
