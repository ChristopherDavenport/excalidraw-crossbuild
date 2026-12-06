//! Element bounds. Port of `packages/element/src/bounds.ts` (the bounds
//! part; arrowhead geometry is not ported), plus `getCenterForBounds`
//! (`common/src/bounds.ts`) and `getGridPoint` / `rescalePoints`
//! (`common/src/points.ts`).
//!
//! Upstream caches bounds per element object and version
//! (`ElementBounds`); we compute on demand.

use super::linear_element_editor as lee;
use super::math::{js_max_n, js_min_n, point_rotate_rads, Point};
use super::shape::generate_linear_element_curve;
use super::type_checks::{
    get_bound_text_element, get_container_element, is_arrow_element, is_free_draw_element,
    is_linear_element, ElementsMap,
};
use crate::model::{Arrowhead, Element, ElementData};
use crate::rough::{
    get_curve_path_ops, get_min_max_xy_from_curve_path_ops, jsmath, RoughGenerator,
};

/// `Bounds` (`common`): `[minX, minY, maxX, maxY]`.
pub type Bounds = [f64; 4];

/// `getCenterForBounds` (`common/src/bounds.ts`).
pub fn get_center_for_bounds(bounds: Bounds) -> Point {
    [
        bounds[0] + (bounds[2] - bounds[0]) / 2.0,
        bounds[1] + (bounds[3] - bounds[1]) / 2.0,
    ]
}

/// `getGridPoint(x, y, gridSize)` (`common/src/points.ts`): snaps to the
/// grid when `grid_size` is truthy.
pub fn get_grid_point(x: f64, y: f64, grid_size: Option<f64>) -> Point {
    match grid_size {
        Some(g) if g != 0.0 && !g.is_nan() => [jsmath::round(x / g) * g, jsmath::round(y / g) * g],
        _ => [x, y],
    }
}

/// `rescalePoints(dimension, newSize, points, normalize)`
/// (`common/src/points.ts`): scales one axis (0 = x, 1 = y) of `points` to
/// `new_size`.
pub fn rescale_points(
    dimension: usize,
    new_size: f64,
    points: &[Point],
    normalize: bool,
) -> Vec<Point> {
    let coordinates: Vec<f64> = points.iter().map(|p| p[dimension]).collect();
    let max_coordinate = js_max_n(&coordinates);
    let min_coordinate = js_min_n(&coordinates);
    let size = max_coordinate - min_coordinate;
    let scale = if size == 0.0 { 1.0 } else { new_size / size };

    let mut next_min_coordinate = f64::INFINITY;
    let scaled_points: Vec<Point> = points
        .iter()
        .map(|point| {
            let new_coordinate = point[dimension] * scale;
            let mut new_point = *point;
            new_point[dimension] = new_coordinate;
            if new_coordinate < next_min_coordinate {
                next_min_coordinate = new_coordinate;
            }
            new_point
        })
        .collect();

    if !normalize || scaled_points.len() == 2 {
        // we don't translate two-point lines
        return scaled_points;
    }

    let translation = min_coordinate - next_min_coordinate;
    scaled_points
        .into_iter()
        .map(|mut p| {
            p[dimension] += translation;
            p
        })
        .collect()
}

/// `getElementAbsoluteCoords(element, elementsMap, includeBoundText)`
/// (`bounds.ts`): `[x1, y1, x2, y2, cx, cy]` of the element, unrotated.
/// Lines and arrows are measured on their rough curve; an arrow's label
/// is placed along its arrow.
pub fn get_element_absolute_coords(
    element: &Element,
    elements_map: ElementsMap<'_>,
    include_bound_text: bool,
) -> [f64; 6] {
    if is_free_draw_element(element) {
        return get_free_draw_element_absolute_coords(element);
    } else if is_linear_element(element) {
        return lee::get_element_absolute_coords(element, elements_map, include_bound_text);
    } else if element.text().is_some() {
        if let Some(container) = get_container_element(element, elements_map) {
            if is_arrow_element(container) {
                let [x, y] = lee::get_bound_text_element_position(container, element, elements_map);
                return [
                    x,
                    y,
                    x + element.width,
                    y + element.height,
                    x + element.width / 2.0,
                    y + element.height / 2.0,
                ];
            }
        }
    }
    [
        element.x,
        element.y,
        element.x + element.width,
        element.y + element.height,
        element.x + element.width / 2.0,
        element.y + element.height / 2.0,
    ]
}

/// `getDiamondPoints(element)` (`bounds.ts`): `[topX, topY, rightX, rightY,
/// bottomX, bottomY, leftX, leftY]`, relative to the element.
pub fn get_diamond_points(element: &Element) -> [f64; 8] {
    // +1 to avoid these numbers being 0 (rough.js would throw)
    let top_x = (element.width / 2.0).floor() + 1.0;
    let top_y = 0.0;
    let right_x = element.width;
    let right_y = (element.height / 2.0).floor() + 1.0;
    let bottom_x = top_x;
    let bottom_y = element.height;
    let left_x = 0.0;
    let left_y = right_y;
    [
        top_x, top_y, right_x, right_y, bottom_x, bottom_y, left_x, left_y,
    ]
}

/// `getBoundsFromPoints(points, padding)` (`bounds.ts`).
pub fn get_bounds_from_points(points: &[Point], padding: f64) -> Bounds {
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for &[x, y] in points {
        min_x = jsmath::min(min_x, x);
        min_y = jsmath::min(min_y, y);
        max_x = jsmath::max(max_x, x);
        max_y = jsmath::max(max_y, y);
    }
    [
        min_x - padding,
        min_y - padding,
        max_x + padding,
        max_y + padding,
    ]
}

/// `getFreeDrawElementAbsoluteCoords` (`bounds.ts`).
fn get_free_draw_element_absolute_coords(element: &Element) -> [f64; 6] {
    let [min_x, min_y, max_x, max_y] = get_bounds_from_points(element.points().unwrap_or(&[]), 0.0);
    let x1 = min_x + element.x;
    let y1 = min_y + element.y;
    let x2 = max_x + element.x;
    let y2 = max_y + element.y;
    [x1, y1, x2, y2, (x1 + x2) / 2.0, (y1 + y2) / 2.0]
}

/// `getLinearElementRotatedBounds` (`bounds.ts`).
fn get_linear_element_rotated_bounds(
    element: &Element,
    cx: f64,
    cy: f64,
    elements_map: ElementsMap<'_>,
) -> Bounds {
    let bound_text_element = get_bound_text_element(element, elements_map);
    let points = element.points().unwrap_or(&[]);

    let with_text = |coords: Bounds| -> Bounds {
        match bound_text_element {
            Some(text) => {
                let c = lee::get_min_max_xy_with_bound_text(element, elements_map, coords, text);
                [c[0], c[1], c[2], c[3]]
            }
            None => coords,
        }
    };

    if points.len() < 2 {
        // DEVIATION: upstream reads `points[0]` and throws on an empty array
        let [point_x, point_y] = points.first().copied().unwrap_or([0.0, 0.0]);
        let [x, y] = point_rotate_rads(
            [element.x + point_x, element.y + point_y],
            [cx, cy],
            element.angle,
        );
        return with_text([x, y, x, y]);
    }

    // first element is always the curve
    let Some(shape) = generate_linear_element_curve(element) else {
        return with_text([
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ]);
    };
    let ops = get_curve_path_ops(&shape);
    let (x, y, angle) = (element.x, element.y, element.angle);
    let transform_xy = move |[px, py]: Point| point_rotate_rads([x + px, y + py], [cx, cy], angle);
    let res = get_min_max_xy_from_curve_path_ops(ops, Some(&transform_xy));
    with_text([res[0], res[1], res[2], res[3]])
}

/// `ElementBounds.calculateBounds` (`bounds.ts`).
fn calculate_bounds(element: &Element, elements_map: ElementsMap<'_>) -> Bounds {
    let [x1, y1, x2, y2, cx, cy] = get_element_absolute_coords(element, elements_map, false);
    let angle = element.angle;
    if is_free_draw_element(element) {
        let points: Vec<Point> = element
            .points()
            .unwrap_or(&[])
            .iter()
            .map(|&[x, y]| point_rotate_rads([x, y], [cx - element.x, cy - element.y], angle))
            .collect();
        let [min_x, min_y, max_x, max_y] = get_bounds_from_points(&points, 0.0);
        return [
            min_x + element.x,
            min_y + element.y,
            max_x + element.x,
            max_y + element.y,
        ];
    } else if is_linear_element(element) {
        return get_linear_element_rotated_bounds(element, cx, cy, elements_map);
    }
    let c = [cx, cy];
    let corners: [Point; 4] = match element.data {
        ElementData::Diamond => [
            point_rotate_rads([cx, y1], c, angle),
            point_rotate_rads([cx, y2], c, angle),
            point_rotate_rads([x1, cy], c, angle),
            point_rotate_rads([x2, cy], c, angle),
        ],
        ElementData::Ellipse => {
            let w = (x2 - x1) / 2.0;
            let h = (y2 - y1) / 2.0;
            let cos = jsmath::cos(angle);
            let sin = jsmath::sin(angle);
            let ww = jsmath::hypot(w * cos, h * sin);
            let hh = jsmath::hypot(h * cos, w * sin);
            return [cx - ww, cy - hh, cx + ww, cy + hh];
        }
        _ => [
            point_rotate_rads([x1, y1], c, angle),
            point_rotate_rads([x1, y2], c, angle),
            point_rotate_rads([x2, y2], c, angle),
            point_rotate_rads([x2, y1], c, angle),
        ],
    };
    // upstream's order: (x11, x12, x22, x21)
    let xs = [corners[0][0], corners[1][0], corners[2][0], corners[3][0]];
    let ys = [corners[0][1], corners[1][1], corners[2][1], corners[3][1]];
    [js_min_n(&xs), js_min_n(&ys), js_max_n(&xs), js_max_n(&ys)]
}

/// `getElementBounds(element, elementsMap, nonRotated)` (`bounds.ts`): the
/// axis-aligned bounds of the (rotated) element; with `non_rotated`, of the
/// element as if its angle were 0.
pub fn get_element_bounds(
    element: &Element,
    elements_map: ElementsMap<'_>,
    non_rotated: bool,
) -> Bounds {
    if non_rotated && element.angle != 0.0 {
        let mut unrotated = element.clone();
        unrotated.angle = 0.0;
        return calculate_bounds(&unrotated, elements_map);
    }
    calculate_bounds(element, elements_map)
}

/// `getCommonBounds(elements, elementsMap)` (`bounds.ts`): the bounds of
/// all `elements`. `elements_map` defaults to the elements themselves
/// (`arrayToMap(elements)`).
pub fn get_common_bounds(elements: &[Element], elements_map: Option<ElementsMap<'_>>) -> Bounds {
    let map = elements_map.unwrap_or(ElementsMap::new(elements));
    get_common_bounds_of(elements.iter(), map)
}

/// [`get_common_bounds`] over element references.
pub fn get_common_bounds_of<'a>(
    elements: impl IntoIterator<Item = &'a Element>,
    elements_map: ElementsMap<'_>,
) -> Bounds {
    let mut any = false;
    let mut min_x = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for element in elements {
        any = true;
        let [x1, y1, x2, y2] = get_element_bounds(element, elements_map, false);
        min_x = jsmath::min(min_x, x1);
        min_y = jsmath::min(min_y, y1);
        max_x = jsmath::max(max_x, x2);
        max_y = jsmath::max(max_y, y2);
    }
    if !any {
        return [0.0, 0.0, 0.0, 0.0];
    }
    [min_x, min_y, max_x, max_y]
}

/// `getDraggedElementsBounds(elements, dragOffset)` (`bounds.ts`).
pub fn get_dragged_elements_bounds(elements: &[Element], drag_offset: Point) -> Bounds {
    let [min_x, min_y, max_x, max_y] = get_common_bounds(elements, None);
    [
        min_x + drag_offset[0],
        min_y + drag_offset[1],
        max_x + drag_offset[0],
        max_y + drag_offset[1],
    ]
}

/// `getResizedElementAbsoluteCoords(element, nextWidth, nextHeight,
/// normalizePoints)` (`bounds.ts`).
pub fn get_resized_element_absolute_coords(
    element: &Element,
    next_width: f64,
    next_height: f64,
    normalize_points: bool,
) -> Bounds {
    let is_freedraw = is_free_draw_element(element);
    if !(is_linear_element(element) || is_freedraw) {
        return [
            element.x,
            element.y,
            element.x + next_width,
            element.y + next_height,
        ];
    }
    let points = rescale_points(
        0,
        next_width,
        &rescale_points(
            1,
            next_height,
            element.points().unwrap_or(&[]),
            normalize_points,
        ),
        normalize_points,
    );

    let [min_x, min_y, max_x, max_y] = if is_freedraw {
        get_bounds_from_points(&points, 0.0)
    } else {
        get_points_curve_bounds(element, &points)
    };
    [
        min_x + element.x,
        min_y + element.y,
        max_x + element.x,
        max_y + element.y,
    ]
}

/// The curve bounds of `points` drawn with `element`'s rough options
/// (`linearPath`, or `curve` when the element is rounded), relative to the
/// element, as `getElementPointsCoords` and
/// `getResizedElementAbsoluteCoords` compute them.
fn get_points_curve_bounds(element: &Element, points: &[Point]) -> Bounds {
    let Some(options) = crate::rough::generate_rough_options(element, false) else {
        return [
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ];
    };
    let mut generator = RoughGenerator::new();
    let curve = if element.roundness.is_none() {
        generator.linear_path(points, Some(&options))
    } else {
        generator.curve(points, Some(&options))
    };
    get_min_max_xy_from_curve_path_ops(get_curve_path_ops(&curve), None)
}

/// `getElementPointsCoords(element, points)` (`bounds.ts`): the bounds of
/// `element` if its points were `points`.
pub fn get_element_points_coords(element: &Element, points: &[Point]) -> Bounds {
    let [min_x, min_y, max_x, max_y] = get_points_curve_bounds(element, points);
    [
        min_x + element.x,
        min_y + element.y,
        max_x + element.x,
        max_y + element.y,
    ]
}

/// `BoundingBox` (`bounds.ts`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BoundingBox {
    pub min_x: f64,
    pub min_y: f64,
    pub max_x: f64,
    pub max_y: f64,
    pub mid_x: f64,
    pub mid_y: f64,
    pub width: f64,
    pub height: f64,
}

/// `getCommonBoundingBox(elements)` (`bounds.ts`).
pub fn get_common_bounding_box(elements: &[Element]) -> BoundingBox {
    let [min_x, min_y, max_x, max_y] = get_common_bounds(elements, None);
    BoundingBox {
        min_x,
        min_y,
        max_x,
        max_y,
        width: max_x - min_x,
        height: max_y - min_y,
        mid_x: (min_x + max_x) / 2.0,
        mid_y: (min_y + max_y) / 2.0,
    }
}

/// `CARDINALITY_MARKER_SIZE` (`bounds.ts`).
const CARDINALITY_MARKER_SIZE: f64 = 20.0;
/// `CROWFOOT_ARROWHEAD_SIZE` (`bounds.ts`).
const CROWFOOT_ARROWHEAD_SIZE: f64 = 15.0;

/// `getArrowheadSize(arrowhead)` (`bounds.ts`).
pub fn get_arrowhead_size(arrowhead: &Arrowhead) -> f64 {
    match arrowhead {
        Arrowhead::Arrow => 25.0,
        Arrowhead::Diamond | Arrowhead::DiamondOutline => 12.0,
        Arrowhead::CardinalityMany
        | Arrowhead::CardinalityOneOrMany
        | Arrowhead::CardinalityZeroOrMany => CROWFOOT_ARROWHEAD_SIZE,
        Arrowhead::CardinalityOne
        | Arrowhead::CardinalityExactlyOne
        | Arrowhead::CardinalityZeroOrOne => CARDINALITY_MARKER_SIZE,
        _ => 15.0,
    }
}

/// `aabbForElement(element, elementsMap, offset)` (`bounds.ts`): the
/// axis-aligned box around the element's rotated `x/y/width/height` box.
/// `offset` is `[top, right, down, left]`.
pub fn aabb_for_element(
    element: &Element,
    elements_map: ElementsMap<'_>,
    offset: Option<[f64; 4]>,
) -> Bounds {
    let min_x = element.x;
    let min_y = element.y;
    let max_x = element.x + element.width;
    let max_y = element.y + element.height;

    let center = element_center_point(element, elements_map, 0.0, 0.0);
    let a = element.angle;
    let [top_left_x, top_left_y] = point_rotate_rads([min_x, min_y], center, a);
    let [top_right_x, top_right_y] = point_rotate_rads([max_x, min_y], center, a);
    let [bottom_right_x, bottom_right_y] = point_rotate_rads([max_x, max_y], center, a);
    let [bottom_left_x, bottom_left_y] = point_rotate_rads([min_x, max_y], center, a);

    let bounds = [
        js_min_n(&[top_left_x, top_right_x, bottom_right_x, bottom_left_x]),
        js_min_n(&[top_left_y, top_right_y, bottom_right_y, bottom_left_y]),
        js_max_n(&[top_left_x, top_right_x, bottom_right_x, bottom_left_x]),
        js_max_n(&[top_left_y, top_right_y, bottom_right_y, bottom_left_y]),
    ];

    if let Some([top_offset, right_offset, down_offset, left_offset]) = offset {
        return [
            bounds[0] - left_offset,
            bounds[1] - top_offset,
            bounds[2] + right_offset,
            bounds[3] + down_offset,
        ];
    }
    bounds
}

/// `pointInsideBounds(p, bounds)` (`bounds.ts`): strictly inside.
pub fn point_inside_bounds(p: Point, bounds: Bounds) -> bool {
    p[0] > bounds[0] && p[0] < bounds[2] && p[1] > bounds[1] && p[1] < bounds[3]
}

/// `pointInsideBoundsInclusive(p, bounds)` (`bounds.ts`).
pub fn point_inside_bounds_inclusive(p: Point, bounds: Bounds) -> bool {
    p[0] >= bounds[0] && p[0] <= bounds[2] && p[1] >= bounds[1] && p[1] <= bounds[3]
}

/// `doBoundsIntersect(bounds1, bounds2)` (`bounds.ts`): overlapping, not
/// merely touching.
pub fn do_bounds_intersect(bounds1: Bounds, bounds2: Bounds) -> bool {
    let [min_x1, min_y1, max_x1, max_y1] = bounds1;
    let [min_x2, min_y2, max_x2, max_y2] = bounds2;
    min_x1 < max_x2 && max_x1 > min_x2 && min_y1 < max_y2 && max_y1 > min_y2
}

/// `boundsContainBounds(outerBounds, innerBounds)` (`bounds.ts`).
pub fn bounds_contain_bounds(outer: Bounds, inner: Bounds) -> bool {
    [
        [inner[0], inner[1]],
        [inner[0], inner[3]],
        [inner[2], inner[1]],
        [inner[2], inner[3]],
    ]
    .into_iter()
    .all(|p| point_inside_bounds_inclusive(p, outer))
}

/// `elementCenterPoint(element, elementsMap, xOffset, yOffset)`
/// (`bounds.ts`): the center the element rotates about, plus the offset.
pub fn element_center_point(
    element: &Element,
    elements_map: ElementsMap<'_>,
    x_offset: f64,
    y_offset: f64,
) -> Point {
    if is_linear_element(element) || is_free_draw_element(element) {
        let [x1, y1, x2, y2, _, _] = get_element_absolute_coords(element, elements_map, false);
        let [x, y] = [(x1 + x2) / 2.0, (y1 + y2) / 2.0];
        return [x + x_offset, y + y_offset];
    }
    let [x, y] = get_center_for_bounds(get_element_bounds(element, elements_map, false));
    [x + x_offset, y + y_offset]
}
