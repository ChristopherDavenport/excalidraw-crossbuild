//! The axis-direction helpers of `packages/element/src/heading.ts` used
//! outside elbow-arrow routing.

use super::math::{vector_from_point, Point, Vector};

/// `Heading` (`heading.ts`): one of the four axis directions.
pub type Heading = [i8; 2];

/// `HEADING_RIGHT` (`heading.ts`).
pub const HEADING_RIGHT: Heading = [1, 0];
/// `HEADING_DOWN` (`heading.ts`).
pub const HEADING_DOWN: Heading = [0, 1];
/// `HEADING_LEFT` (`heading.ts`).
pub const HEADING_LEFT: Heading = [-1, 0];
/// `HEADING_UP` (`heading.ts`).
pub const HEADING_UP: Heading = [0, -1];

/// `vectorToHeading` (`heading.ts`).
pub fn vector_to_heading(vec: Vector) -> Heading {
    let [x, y] = vec;
    let abs_x = x.abs();
    let abs_y = y.abs();
    if x > abs_y {
        HEADING_RIGHT
    } else if x <= -abs_y {
        HEADING_LEFT
    } else if y > abs_x {
        HEADING_DOWN
    } else {
        HEADING_UP
    }
}

/// `headingForPoint(p, o)` (`heading.ts`).
pub fn heading_for_point(p: Point, o: Point) -> Heading {
    vector_to_heading(vector_from_point(p, o))
}

/// `headingForPointIsHorizontal(p, o)` (`heading.ts`).
pub fn heading_for_point_is_horizontal(p: Point, o: Point) -> bool {
    heading_is_horizontal(heading_for_point(p, o))
}

/// `headingIsHorizontal` (`heading.ts`).
pub fn heading_is_horizontal(a: Heading) -> bool {
    a == HEADING_RIGHT || a == HEADING_LEFT
}

/// `headingIsVertical` (`heading.ts`).
pub fn heading_is_vertical(a: Heading) -> bool {
    !heading_is_horizontal(a)
}
