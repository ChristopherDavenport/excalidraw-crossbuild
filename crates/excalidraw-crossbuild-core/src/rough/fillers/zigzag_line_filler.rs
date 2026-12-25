//! Port of `fillers/zigzagLineFiller.ts`.
//!
//! Ported from roughjs@4.6.4 (src/fillers/zigzag-line-filler.ts): https://github.com/pshihn/rough/blob/7944f1c/src/fillers/zigzag-line-filler.ts
//! MIT License, Copyright (c) 2019 Preet Shihn. See LICENSE.

use std::f64::consts::PI;

use super::polygon_hachure_lines;
use crate::rough::core::{Op, OpSet, OpSetType, Point, ResolvedOptions};
use crate::rough::geometry::{line_length, Line};
use crate::rough::jsmath;
use crate::rough::renderer::double_line_fill_ops;

/// `ZigZagLineFiller.fillPolygons`.
pub fn fill_polygons(polygon_list: &mut [Vec<Point>], o: &ResolvedOptions) -> OpSet {
    let gap = if o.hachure_gap < 0.0 {
        o.stroke_width * 4.0
    } else {
        o.hachure_gap
    };
    let zo = if o.zigzag_offset < 0.0 {
        gap
    } else {
        o.zigzag_offset
    };
    let mut o = o.clone();
    o.hachure_gap = gap + zo;
    let lines = polygon_hachure_lines(polygon_list, &o);
    OpSet {
        kind: OpSetType::FillSketch,
        ops: zigzag_lines(&lines, zo, &mut o),
    }
}

/// `ZigZagLineFiller.zigzagLines`.
fn zigzag_lines(lines: &[Line], zo: f64, o: &mut ResolvedOptions) -> Vec<Op> {
    let mut ops = Vec::new();
    for line in lines {
        let length = line_length(line);
        let count = jsmath::round(length / (2.0 * zo));
        let mut p1 = line[0];
        let mut p2 = line[1];
        if p1[0] > p2[0] {
            p1 = line[1];
            p2 = line[0];
        }
        let alpha = jsmath::atan((p2[1] - p1[1]) / (p2[0] - p1[0]));
        let mut i = 0.0;
        while i < count {
            let lstart = i * 2.0 * zo;
            let lend = (i + 1.0) * 2.0 * zo;
            let dz = (2.0 * (zo * zo)).sqrt();
            let start: Point = [
                p1[0] + lstart * jsmath::cos(alpha),
                p1[1] + lstart * jsmath::sin(alpha),
            ];
            let end: Point = [
                p1[0] + lend * jsmath::cos(alpha),
                p1[1] + lend * jsmath::sin(alpha),
            ];
            let middle: Point = [
                start[0] + dz * jsmath::cos(alpha + PI / 4.0),
                start[1] + dz * jsmath::sin(alpha + PI / 4.0),
            ];
            ops.extend(double_line_fill_ops(
                start[0], start[1], middle[0], middle[1], o,
            ));
            ops.extend(double_line_fill_ops(
                middle[0], middle[1], end[0], end[1], o,
            ));
            i += 1.0;
        }
    }
    ops
}
