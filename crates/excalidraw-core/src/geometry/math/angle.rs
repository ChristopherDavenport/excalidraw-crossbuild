//! Port of `packages/math/src/angle.ts` (the parts used).

use std::f64::consts::PI;

/// `normalizeRadians` (`angle.ts`): the angle in `[0, 2π)`.
pub fn normalize_radians(angle: f64) -> f64 {
    if angle < 0.0 {
        (angle % (2.0 * PI)) + 2.0 * PI
    } else {
        angle % (2.0 * PI)
    }
}

/// `degreesToRadians` (`angle.ts`).
pub fn degrees_to_radians(degrees: f64) -> f64 {
    (degrees * PI) / 180.0
}

/// `radiansToDegrees` (`angle.ts`).
pub fn radians_to_degrees(radians: f64) -> f64 {
    (radians * 180.0) / PI
}
