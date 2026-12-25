//! Port of `packages/sloppy/src/geometry.ts`.
//!
//! Ported from roughjs@4.6.4 (src/geometry.ts): https://github.com/pshihn/rough/blob/7944f1c/src/geometry.ts
//! MIT License, Copyright (c) 2019 Preet Shihn. See LICENSE.

use super::core::Point;

/// `Line` in `geometry.ts`.
pub type Line = [Point; 2];

/// `lineLength` in `geometry.ts`.
pub fn line_length(line: &Line) -> f64 {
    let p1 = line[0];
    let p2 = line[1];
    ((p1[0] - p2[0]) * (p1[0] - p2[0]) + (p1[1] - p2[1]) * (p1[1] - p2[1])).sqrt()
}
