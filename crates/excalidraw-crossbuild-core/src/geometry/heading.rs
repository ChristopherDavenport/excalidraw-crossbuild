//! The axis-direction helpers of `packages/element/src/heading.ts`.

use super::bounds::{get_center_for_bounds, Bounds};
use super::math::{
    point_from_vector, point_rotate_rads, point_scale_from_origin, vector_cross, vector_from_point,
    vector_scale, Point, Vector,
};
use crate::model::{Element, ElementData};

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

/// `compareHeading` (`heading.ts`).
pub fn compare_heading(a: Heading, b: Heading) -> bool {
    a[0] == b[0] && a[1] == b[1]
}

/// `flipHeading` (`heading.ts`).
pub fn flip_heading(h: Heading) -> Heading {
    let flip = |c: i8| match c.cmp(&0) {
        std::cmp::Ordering::Equal => 0,
        std::cmp::Ordering::Greater => -1,
        std::cmp::Ordering::Less => 1,
    };
    [flip(h[0]), flip(h[1])]
}

/// `triangleIncludesPoint([a, b, c], p)` (`math/src/triangle.ts`).
fn triangle_includes_point([a, b, c]: [Point; 3], p: Point) -> bool {
    let triangle_sign = |p1: Point, p2: Point, p3: Point| {
        (p1[0] - p3[0]) * (p2[1] - p3[1]) - (p2[0] - p3[0]) * (p1[1] - p3[1])
    };
    let d1 = triangle_sign(p, a, b);
    let d2 = triangle_sign(p, b, c);
    let d3 = triangle_sign(p, c, a);

    let has_neg = d1 < 0.0 || d2 < 0.0 || d3 < 0.0;
    let has_pos = d1 > 0.0 || d2 > 0.0 || d3 > 0.0;

    !(has_neg && has_pos)
}

/// `headingForPointFromDiamondElement(element, aabb, point)` (`heading.ts`).
///
/// DEVIATION: upstream's dev/test-mode invariants (non-empty diamond, point
/// not at its center) are not checked.
fn heading_for_point_from_diamond_element(
    element: &Element,
    aabb: Bounds,
    point: Point,
) -> Heading {
    let mid_point = get_center_for_bounds(aabb);

    const SHRINK: f64 = 0.95; // Rounded elements tolerance
    let corner = |p: Point| {
        point_from_vector(
            vector_scale(
                vector_from_point(point_rotate_rads(p, mid_point, element.angle), mid_point),
                SHRINK,
            ),
            mid_point,
        )
    };
    let top = corner([element.x + element.width / 2.0, element.y]);
    let right = corner([element.x + element.width, element.y + element.height / 2.0]);
    let bottom = corner([element.x + element.width / 2.0, element.y + element.height]);
    let left = corner([element.x, element.y + element.height / 2.0]);

    let cross = |a: Point, b: Point, c: Point, d: Point| {
        vector_cross(vector_from_point(a, b), vector_from_point(c, d))
    };

    // Corners
    if cross(point, top, top, right) <= 0.0 && cross(point, top, top, left) > 0.0 {
        return heading_for_point(top, mid_point);
    } else if cross(point, right, right, bottom) <= 0.0 && cross(point, right, right, top) > 0.0 {
        return heading_for_point(right, mid_point);
    } else if cross(point, bottom, bottom, left) <= 0.0 && cross(point, bottom, bottom, right) > 0.0
    {
        return heading_for_point(bottom, mid_point);
    } else if cross(point, left, left, top) <= 0.0 && cross(point, left, left, bottom) > 0.0 {
        return heading_for_point(left, mid_point);
    }

    // Sides
    let wide = element.width > element.height;
    if cross(point, mid_point, top, mid_point) <= 0.0
        && cross(point, mid_point, right, mid_point) > 0.0
    {
        let p = if wide { top } else { right };
        return heading_for_point(p, mid_point);
    } else if cross(point, mid_point, right, mid_point) <= 0.0
        && cross(point, mid_point, bottom, mid_point) > 0.0
    {
        let p = if wide { bottom } else { right };
        return heading_for_point(p, mid_point);
    } else if cross(point, mid_point, bottom, mid_point) <= 0.0
        && cross(point, mid_point, left, mid_point) > 0.0
    {
        let p = if wide { bottom } else { left };
        return heading_for_point(p, mid_point);
    }

    let p = if wide { top } else { left };
    heading_for_point(p, mid_point)
}

/// `headingForPointFromElement(element, aabb, p)` (`heading.ts`): the side
/// of the element `p` is on, from 4 search cones around the center of the
/// element's (rotated) bounding box.
pub fn heading_for_point_from_element(element: &Element, aabb: Bounds, p: Point) -> Heading {
    const SEARCH_CONE_MULTIPLIER: f64 = 2.0;

    let mid_point = get_center_for_bounds(aabb);

    if matches!(element.data, ElementData::Diamond) {
        return heading_for_point_from_diamond_element(element, aabb, p);
    }

    let top_left = point_scale_from_origin([aabb[0], aabb[1]], mid_point, SEARCH_CONE_MULTIPLIER);
    let top_right = point_scale_from_origin([aabb[2], aabb[1]], mid_point, SEARCH_CONE_MULTIPLIER);
    let bottom_left =
        point_scale_from_origin([aabb[0], aabb[3]], mid_point, SEARCH_CONE_MULTIPLIER);
    let bottom_right =
        point_scale_from_origin([aabb[2], aabb[3]], mid_point, SEARCH_CONE_MULTIPLIER);

    if triangle_includes_point([top_left, top_right, mid_point], p) {
        HEADING_UP
    } else if triangle_includes_point([top_right, bottom_right, mid_point], p) {
        HEADING_RIGHT
    } else if triangle_includes_point([bottom_right, bottom_left, mid_point], p) {
        HEADING_DOWN
    } else {
        HEADING_LEFT
    }
}
