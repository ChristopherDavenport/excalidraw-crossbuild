//! Port of `fillers/hatchFiller.ts` (cross-hatch).
//!
//! Ported from roughjs@4.6.4 (src/fillers/hatch-filler.ts): https://github.com/pshihn/rough/blob/7944f1c/src/fillers/hatch-filler.ts
//! MIT License, Copyright (c) 2019 Preet Shihn. See LICENSE.

use super::hachure_filler::fill_polygons_inner;
use crate::rough::core::{OpSet, Point, ResolvedOptions};

/// `HatchFiller.fillPolygons`: a second hachure pass at +90°, over the
/// points the first pass rotated back (with their drift).
pub fn fill_polygons(polygon_list: &mut [Vec<Point>], o: &mut ResolvedOptions) -> OpSet {
    let mut set = fill_polygons_inner(polygon_list, o);
    let mut o2 = o.clone();
    o2.hachure_angle = o.hachure_angle + 90.0;
    let set2 = fill_polygons_inner(polygon_list, &mut o2);
    set.ops.extend(set2.ops);
    set
}
