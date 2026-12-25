//! Port of `packages/math/src/utils.ts`.

use crate::rough::jsmath;

/// `PRECISION` (`utils.ts`).
pub const PRECISION: f64 = 10e-5;

/// `clamp` (`utils.ts`): `Math.min(Math.max(value, min), max)`.
pub fn clamp(value: f64, min: f64, max: f64) -> f64 {
    jsmath::min(jsmath::max(value, min), max)
}

/// `average` (`utils.ts`).
pub fn average(a: f64, b: f64) -> f64 {
    (a + b) / 2.0
}

/// `isCloseTo` (`utils.ts`).
pub fn is_close_to(a: f64, b: f64, precision: f64) -> bool {
    (a - b).abs() < precision
}
