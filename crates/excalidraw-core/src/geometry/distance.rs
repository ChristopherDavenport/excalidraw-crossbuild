//! Distance from a point to an element's outline. Port of
//! `packages/element/src/distance.ts`.

use super::bounds::element_center_point;
use super::math::{
    curve_point_distance, distance_to_line_segment, ellipse, ellipse_distance_from_point, js_min_n,
    point_rotate_rads, Point,
};
use super::type_checks::ElementsMap;
use super::utils::{
    deconstruct_diamond_element, deconstruct_linear_or_free_draw_element,
    deconstruct_rectanguloid_element,
};
use crate::model::{Element, ElementData};

/// `distanceToElement(element, elementsMap, p)` (`distance.ts`): the
/// distance from `p` to the element's outline, accounting for roundness and
/// rotation.
///
/// Not ported: freedraw elements (their stroke outline); returns
/// `Infinity` for them, as upstream does for an empty outline.
pub fn distance_to_element(element: &Element, elements_map: ElementsMap<'_>, p: Point) -> f64 {
    match &element.data {
        ElementData::Selection
        | ElementData::Rectangle
        | ElementData::StickyNote { .. }
        | ElementData::Image(_)
        | ElementData::Text(_)
        | ElementData::Iframe
        | ElementData::Embeddable
        | ElementData::Frame { .. }
        | ElementData::MagicFrame { .. } => {
            distance_to_rectanguloid_element(element, elements_map, p)
        }
        ElementData::Diamond => distance_to_diamond_element(element, elements_map, p),
        ElementData::Ellipse => distance_to_ellipse_element(element, elements_map, p),
        ElementData::Line { .. } | ElementData::Arrow(_) => {
            distance_to_linear_element(element, elements_map, p)
        }
        // TODO: freedraw (`distanceToFreeDrawElement`, needs the freedraw outline)
        ElementData::Freedraw(_) | ElementData::Unknown(_) => f64::INFINITY,
    }
}

/// `distanceToRectanguloidElement` (`distance.ts`).
fn distance_to_rectanguloid_element(
    element: &Element,
    elements_map: ElementsMap<'_>,
    p: Point,
) -> f64 {
    let center = element_center_point(element, elements_map, 0.0, 0.0);
    // rotate the point the other way instead of rotating the rectangle
    let rotated_point = point_rotate_rads(p, center, -element.angle);
    let (sides, corners) = deconstruct_rectanguloid_element(element, 0.0);
    let distances: Vec<f64> = sides
        .iter()
        .map(|s| distance_to_line_segment(rotated_point, *s))
        .chain(
            corners
                .iter()
                .map(|c| curve_point_distance(c, rotated_point, 1e-3)),
        )
        .collect();
    js_min_n(&distances)
}

/// `distanceToDiamondElement` (`distance.ts`).
fn distance_to_diamond_element(element: &Element, elements_map: ElementsMap<'_>, p: Point) -> f64 {
    let center = element_center_point(element, elements_map, 0.0, 0.0);
    let rotated_point = point_rotate_rads(p, center, -element.angle);
    let (sides, curves) = deconstruct_diamond_element(element, 0.0);
    let distances: Vec<f64> = sides
        .iter()
        .map(|s| distance_to_line_segment(rotated_point, *s))
        .chain(
            curves
                .iter()
                .map(|c| curve_point_distance(c, rotated_point, 1e-3)),
        )
        .collect();
    js_min_n(&distances)
}

/// `distanceToEllipseElement` (`distance.ts`).
fn distance_to_ellipse_element(element: &Element, elements_map: ElementsMap<'_>, p: Point) -> f64 {
    let center = element_center_point(element, elements_map, 0.0, 0.0);
    ellipse_distance_from_point(
        point_rotate_rads(p, center, -element.angle),
        &ellipse(center, element.width / 2.0, element.height / 2.0),
    )
}

/// `distanceToLinearOrFreeDraElement` (`distance.ts`), for lines and arrows.
fn distance_to_linear_element(element: &Element, elements_map: ElementsMap<'_>, p: Point) -> f64 {
    let (lines, curves) = deconstruct_linear_or_free_draw_element(element, elements_map);
    let distances: Vec<f64> = lines
        .iter()
        .map(|s| distance_to_line_segment(p, *s))
        .chain(curves.iter().map(|c| curve_point_distance(c, p, 1e-3)))
        .collect();
    js_min_n(&distances)
}
