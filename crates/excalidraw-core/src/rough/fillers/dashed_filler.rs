//! Port of `fillers/dashedFiller.ts`.
//!
//! Ported from roughjs@4.6.4 (src/fillers/dashed-filler.ts): https://github.com/pshihn/rough/blob/7944f1c/src/fillers/dashed-filler.ts
//! MIT License, Copyright (c) 2019 Preet Shihn. See LICENSE.

use super::polygon_hachure_lines;
use crate::rough::core::{Op, OpSet, OpSetType, Point, ResolvedOptions};
use crate::rough::geometry::{line_length, Line};
use crate::rough::jsmath;
use crate::rough::renderer::double_line_fill_ops;

/// `DashedFiller.fillPolygons`.
pub fn fill_polygons(polygon_list: &mut [Vec<Point>], o: &mut ResolvedOptions) -> OpSet {
    let lines = polygon_hachure_lines(polygon_list, o);
    OpSet {
        kind: OpSetType::FillSketch,
        ops: dashed_line(&lines, o),
    }
}

/// `DashedFiller.dashedLine`.
fn dashed_line(lines: &[Line], o: &mut ResolvedOptions) -> Vec<Op> {
    let offset = if o.dash_offset < 0.0 {
        if o.hachure_gap < 0.0 {
            o.stroke_width * 4.0
        } else {
            o.hachure_gap
        }
    } else {
        o.dash_offset
    };
    let gap = if o.dash_gap < 0.0 {
        if o.hachure_gap < 0.0 {
            o.stroke_width * 4.0
        } else {
            o.hachure_gap
        }
    } else {
        o.dash_gap
    };
    let mut ops = Vec::new();
    for line in lines {
        let length = line_length(line);
        let count = (length / (offset + gap)).floor();
        let start_offset = (length + gap - count * (offset + gap)) / 2.0;
        let mut p1 = line[0];
        let mut p2 = line[1];
        if p1[0] > p2[0] {
            p1 = line[1];
            p2 = line[0];
        }
        let alpha = jsmath::atan((p2[1] - p1[1]) / (p2[0] - p1[0]));
        let mut i = 0.0;
        while i < count {
            let lstart = i * (offset + gap);
            let lend = lstart + offset;
            let start: Point = [
                p1[0] + lstart * jsmath::cos(alpha) + start_offset * jsmath::cos(alpha),
                p1[1] + lstart * jsmath::sin(alpha) + start_offset * jsmath::sin(alpha),
            ];
            let end: Point = [
                p1[0] + lend * jsmath::cos(alpha) + start_offset * jsmath::cos(alpha),
                p1[1] + lend * jsmath::sin(alpha) + start_offset * jsmath::sin(alpha),
            ];
            ops.extend(double_line_fill_ops(start[0], start[1], end[0], end[1], o));
            i += 1.0;
        }
    }
    ops
}
