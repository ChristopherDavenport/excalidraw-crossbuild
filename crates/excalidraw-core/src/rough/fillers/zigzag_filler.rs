//! Port of `fillers/zigzagFiller.ts`.
//!
//! Ported from roughjs@4.6.4 (src/fillers/zigzag-filler.ts): https://github.com/pshihn/rough/blob/7944f1c/src/fillers/zigzag-filler.ts
//! MIT License, Copyright (c) 2019 Preet Shihn. See LICENSE.

use std::f64::consts::PI;

use super::hachure_filler::render_lines;
use super::polygon_hachure_lines;
use crate::rough::core::{OpSet, OpSetType, Point, ResolvedOptions};
use crate::rough::geometry::{line_length, Line};
use crate::rough::jsmath;

/// `ZigZagFiller.fillPolygons`.
pub fn fill_polygons(polygon_list: &mut [Vec<Point>], o: &mut ResolvedOptions) -> OpSet {
    let mut gap = o.hachure_gap;
    if gap < 0.0 {
        gap = o.stroke_width * 4.0;
    }
    gap = jsmath::max(gap, 0.1);
    let mut o2 = o.clone();
    o2.hachure_gap = gap;
    let lines = polygon_hachure_lines(polygon_list, &o2);
    let zig_zag_angle = (PI / 180.0) * o.hachure_angle;
    let mut zigzag_lines: Vec<Line> = Vec::new();
    let dgx = gap * 0.5 * jsmath::cos(zig_zag_angle);
    let dgy = gap * 0.5 * jsmath::sin(zig_zag_angle);
    for [p1, p2] in lines {
        let len = line_length(&[p1, p2]);
        if len != 0.0 && !len.is_nan() {
            zigzag_lines.push([[p1[0] - dgx, p1[1] + dgy], p2]);
            zigzag_lines.push([[p1[0] + dgx, p1[1] - dgy], p2]);
        }
    }
    let ops = render_lines(&zigzag_lines, o);
    OpSet {
        kind: OpSetType::FillSketch,
        ops,
    }
}
