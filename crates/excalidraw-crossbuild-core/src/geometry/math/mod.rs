//! Port of the parts of `packages/math` (`@excalidraw/math`) the element
//! geometry uses.
//!
//! Points, vectors, segments and curves are plain arrays, as upstream:
//! [`Point`] is `[x, y]` for both `GlobalPoint` and `LocalPoint`.
//!
//! Upstream's `Math.*` calls go through [`crate::rough::jsmath`] so results
//! match V8 bit for bit (`Math.sin`/`cos` are fdlibm in V8, `Math.hypot` is
//! scaled and Kahan-summed, `Math.min`/`max` propagate `NaN` and order
//! `-0 < +0`).

pub mod angle;
pub mod curve;
pub mod ellipse;
pub mod line;
pub mod point;
pub mod polygon;
pub mod segment;
pub mod utils;
pub mod vector;

pub use crate::model::Point;

/// `Vector` in `math/src/types.ts`.
pub type Vector = [f64; 2];
/// `LineSegment` in `math/src/types.ts`.
pub type LineSegment = [Point; 2];
/// `Line` in `math/src/types.ts`: an infinite line through two points.
pub type Line = [Point; 2];
/// `Curve` in `math/src/types.ts`: a cubic bezier `[start, control1, control2, end]`.
pub type Curve = [Point; 4];

pub use angle::*;
pub use curve::*;
pub use ellipse::*;
pub use line::*;
pub use point::*;
pub use polygon::*;
pub use segment::*;
pub use utils::*;
pub use vector::*;

/// `Math.min(...values)`: `Infinity` for none, `NaN` if any is `NaN`.
pub fn js_min_n(values: &[f64]) -> f64 {
    values
        .iter()
        .fold(f64::INFINITY, |acc, &v| crate::rough::jsmath::min(acc, v))
}

/// `Math.max(...values)`: `-Infinity` for none, `NaN` if any is `NaN`.
pub fn js_max_n(values: &[f64]) -> f64 {
    values.iter().fold(f64::NEG_INFINITY, |acc, &v| {
        crate::rough::jsmath::max(acc, v)
    })
}
