//! Port of `packages/math/src/vector.ts`.

use super::{Point, Vector};

/// `vector(x, y, originX, originY)` (`vector.ts`).
pub fn vector(x: f64, y: f64, origin_x: f64, origin_y: f64) -> Vector {
    [x - origin_x, y - origin_y]
}

/// `vectorFromPoint(p, origin, threshold, defaultValue)` (`vector.ts`):
/// `p - origin`; if `threshold` is given (and non-zero) and the vector is
/// shorter, `default_value` (upstream default `[0, 1]`).
pub fn vector_from_point_with(
    p: Point,
    origin: Point,
    threshold: Option<f64>,
    default_value: Vector,
) -> Vector {
    let vec = vector(p[0] - origin[0], p[1] - origin[1], 0.0, 0.0);
    if let Some(t) = threshold {
        if t != 0.0 && !t.is_nan() && vector_magnitude_sq(vec) < t * t {
            return default_value;
        }
    }
    vec
}

/// `vectorFromPoint(p, origin)` (`vector.ts`).
pub fn vector_from_point(p: Point, origin: Point) -> Vector {
    vector_from_point_with(p, origin, None, [0.0, 1.0])
}

/// `vectorCross` (`vector.ts`).
pub fn vector_cross(a: Vector, b: Vector) -> f64 {
    a[0] * b[1] - b[0] * a[1]
}

/// `vectorDot` (`vector.ts`).
pub fn vector_dot(a: Vector, b: Vector) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}

/// `vectorAdd` (`vector.ts`).
pub fn vector_add(a: Vector, b: Vector) -> Vector {
    [a[0] + b[0], a[1] + b[1]]
}

/// `vectorSubtract` (`vector.ts`).
pub fn vector_subtract(start: Vector, end: Vector) -> Vector {
    [start[0] - end[0], start[1] - end[1]]
}

/// `vectorScale` (`vector.ts`).
pub fn vector_scale(v: Vector, scalar: f64) -> Vector {
    vector(v[0] * scalar, v[1] * scalar, 0.0, 0.0)
}

/// `vectorMagnitudeSq` (`vector.ts`).
pub fn vector_magnitude_sq(v: Vector) -> f64 {
    v[0] * v[0] + v[1] * v[1]
}

/// `vectorMagnitude` (`vector.ts`).
pub fn vector_magnitude(v: Vector) -> f64 {
    vector_magnitude_sq(v).sqrt()
}

/// `vectorNormalize` (`vector.ts`): unit vector, `[0, 0]` for the zero vector.
pub fn vector_normalize(v: Vector) -> Vector {
    let m = vector_magnitude(v);
    if m == 0.0 {
        return [0.0, 0.0];
    }
    vector(v[0] / m, v[1] / m, 0.0, 0.0)
}

/// `vectorNormal` (`vector.ts`).
pub fn vector_normal(v: Vector) -> Vector {
    vector(v[1], -v[0], 0.0, 0.0)
}
