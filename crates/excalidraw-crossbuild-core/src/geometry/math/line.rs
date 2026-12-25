//! Port of `packages/math/src/line.ts`.

use super::{Line, Point};

/// `line(a, b)` (`line.ts`).
pub fn line(a: Point, b: Point) -> Line {
    [a, b]
}

/// `linesIntersectAt` (`line.ts`): where two infinite lines cross, `None`
/// if they are parallel.
pub fn lines_intersect_at(a: Line, b: Line) -> Option<Point> {
    let a1 = a[1][1] - a[0][1];
    let b1 = a[0][0] - a[1][0];
    let a2 = b[1][1] - b[0][1];
    let b2 = b[0][0] - b[1][0];
    let d = a1 * b2 - a2 * b1;
    if d != 0.0 {
        let c1 = a1 * a[0][0] + b1 * a[0][1];
        let c2 = a2 * b[0][0] + b2 * b[0][1];
        return Some([(c1 * b2 - c2 * b1) / d, (a1 * c2 - a2 * c1) / d]);
    }
    None
}
