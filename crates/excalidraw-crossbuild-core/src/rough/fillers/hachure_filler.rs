//! Port of `fillers/hachureFiller.ts`.
//!
//! Ported from roughjs@4.6.4 (src/fillers/hachure-filler.ts): https://github.com/pshihn/rough/blob/7944f1c/src/fillers/hachure-filler.ts
//! MIT License, Copyright (c) 2019 Preet Shihn. See LICENSE.

use super::polygon_hachure_lines;
use crate::rough::core::{Op, OpSet, OpSetType, Point, ResolvedOptions};
use crate::rough::geometry::Line;
use crate::rough::renderer::double_line_fill_ops;

/// `HachureFiller.fillPolygons`.
pub fn fill_polygons(polygon_list: &mut [Vec<Point>], o: &mut ResolvedOptions) -> OpSet {
    fill_polygons_inner(polygon_list, o)
}

/// `HachureFiller._fillPolygons`.
pub(super) fn fill_polygons_inner(
    polygon_list: &mut [Vec<Point>],
    o: &mut ResolvedOptions,
) -> OpSet {
    let lines = polygon_hachure_lines(polygon_list, o);
    let ops = render_lines(&lines, o);
    OpSet {
        kind: OpSetType::FillSketch,
        ops,
    }
}

/// `HachureFiller.renderLines`.
pub(super) fn render_lines(lines: &[Line], o: &mut ResolvedOptions) -> Vec<Op> {
    let mut ops = Vec::new();
    for line in lines {
        ops.extend(double_line_fill_ops(
            line[0][0], line[0][1], line[1][0], line[1][1], o,
        ));
    }
    ops
}
