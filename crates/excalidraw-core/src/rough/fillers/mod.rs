//! Pattern fillers: port of `packages/sloppy/src/fillers/`.
//!
//! Ported from roughjs@4.6.4 (src/fillers/): https://github.com/pshihn/rough/blob/7944f1c/src/fillers
//! MIT License, Copyright (c) 2019 Preet Shihn. See LICENSE.
//!
//! Upstream's filler classes reach the renderer through a `RenderHelper`;
//! here they call [`super::renderer`] directly.

mod dashed_filler;
mod dot_filler;
mod hachure_filler;
mod hatch_filler;
mod scan_line_hachure;
mod zigzag_filler;
mod zigzag_line_filler;

pub use scan_line_hachure::polygon_hachure_lines;

use super::core::{OpSet, Point, ResolvedOptions};

/// The filler classes of `fillers/*.ts` (`PatternFiller` implementations).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Filler {
    Hachure,
    ZigZag,
    Hatch,
    Dot,
    Dashed,
    ZigZagLine,
}

impl Filler {
    /// `fillPolygons(polygonList, o)` of the filler.
    pub fn fill_polygons(self, polygon_list: &mut [Vec<Point>], o: &mut ResolvedOptions) -> OpSet {
        match self {
            Filler::Hachure => hachure_filler::fill_polygons(polygon_list, o),
            Filler::ZigZag => zigzag_filler::fill_polygons(polygon_list, o),
            Filler::Hatch => hatch_filler::fill_polygons(polygon_list, o),
            Filler::Dot => dot_filler::fill_polygons(polygon_list, o),
            Filler::Dashed => dashed_filler::fill_polygons(polygon_list, o),
            Filler::ZigZagLine => zigzag_line_filler::fill_polygons(polygon_list, o),
        }
    }
}

/// `getFiller` in `fillers/filler.ts`: unknown names fall back to hachure.
pub fn get_filler(o: &ResolvedOptions) -> Filler {
    match o.fill_style.as_str() {
        "zigzag" => Filler::ZigZag,
        "cross-hatch" => Filler::Hatch,
        "dots" => Filler::Dot,
        "dashed" => Filler::Dashed,
        "zigzag-line" => Filler::ZigZagLine,
        _ => Filler::Hachure,
    }
}
