//! Port of `fillers/dotFiller.ts`.
//!
//! Ported from roughjs@4.6.4 (src/fillers/dot-filler.ts): https://github.com/pshihn/rough/blob/7944f1c/src/fillers/dot-filler.ts
//! MIT License, Copyright (c) 2019 Preet Shihn. See LICENSE.

use super::polygon_hachure_lines;
use crate::rough::core::{OpSet, OpSetType, Point, ResolvedOptions};
use crate::rough::geometry::{line_length, Line};
use crate::rough::jsmath;
use crate::rough::renderer::ellipse;

/// `DotFiller.fillPolygons`. The dot positions come from `Math.random()`
/// upstream, i.e. from `o.math_random` here.
pub fn fill_polygons(polygon_list: &mut [Vec<Point>], o: &ResolvedOptions) -> OpSet {
    let mut o = o.clone();
    o.hachure_angle = 0.0;
    let lines = polygon_hachure_lines(polygon_list, &o);
    dots_on_lines(&lines, &mut o)
}

/// `DotFiller.dotsOnLines`.
fn dots_on_lines(lines: &[Line], o: &mut ResolvedOptions) -> OpSet {
    let mut ops = Vec::new();
    let mut gap = o.hachure_gap;
    if gap < 0.0 {
        gap = o.stroke_width * 4.0;
    }
    gap = jsmath::max(gap, 0.1);
    let mut fweight = o.fill_weight;
    if fweight < 0.0 {
        fweight = o.stroke_width / 2.0;
    }
    let ro = gap / 4.0;
    for line in lines {
        let length = line_length(line);
        let dl = length / gap;
        let count = dl.ceil() - 1.0;
        let offset = length - count * gap;
        let x = (line[0][0] + line[1][0]) / 2.0 - gap / 4.0;
        let min_y = jsmath::min(line[0][1], line[1][1]);
        let mut i = 0.0;
        while i < count {
            let y = min_y + offset + i * gap;
            let cx = x - ro + o.math_random.next() * 2.0 * ro;
            let cy = y - ro + o.math_random.next() * 2.0 * ro;
            let el = ellipse(cx, cy, fweight, fweight, o);
            ops.extend(el.ops);
            i += 1.0;
        }
    }
    OpSet {
        kind: OpSetType::FillSketch,
        ops,
    }
}
