//! Port of `fillers/scanLineHachure.ts`.
//!
//! Ported from roughjs@4.6.4 (src/fillers/scan-line-hachure.ts): https://github.com/pshihn/rough/blob/7944f1c/src/fillers/scan-line-hachure.ts
//! MIT License, Copyright (c) 2019 Preet Shihn. See LICENSE.

use crate::rough::core::{Point, ResolvedOptions};
use crate::rough::geometry::Line;
use crate::rough::hachure::hachure_lines;
use crate::rough::jsmath;

/// `polygonHachureLines` in `scanLineHachure.ts`.
pub fn polygon_hachure_lines(polygon_list: &mut [Vec<Point>], o: &ResolvedOptions) -> Vec<Line> {
    let angle = o.hachure_angle + 90.0;
    let mut gap = o.hachure_gap;
    if gap < 0.0 {
        gap = o.stroke_width * 4.0;
    }
    gap = jsmath::max(gap, 0.1);
    let mut skip_offset = 1.0;
    if o.roughness >= 1.0 {
        // `o.randomizer?.next() || Math.random()`
        let r = o
            .randomizer
            .as_ref()
            .map(|r| {
                r.lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .next(&o.math_random)
            })
            .filter(|v| *v != 0.0 && !v.is_nan())
            .unwrap_or_else(|| o.math_random.next());
        if r > 0.7 {
            skip_offset = gap;
        }
    }
    let step = if skip_offset != 0.0 && !skip_offset.is_nan() {
        skip_offset
    } else {
        1.0
    };
    hachure_lines(polygon_list, gap, angle, step)
}
