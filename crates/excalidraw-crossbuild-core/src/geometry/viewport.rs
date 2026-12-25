//! Viewport visibility checks (`packages/element/src/viewport.ts`).

use crate::geometry::bounds::{get_element_bounds, Bounds};
use crate::geometry::type_checks::ElementsMap;
use crate::model::Element;

/// `isElementInViewport` (`viewport.ts`): whether the element's bounds
/// intersect the viewport.
///
/// Upstream converts the viewport's corners to scene coordinates
/// (`viewportCoordsToSceneCoords` of `offsetLeft/Top` and of `offsetLeft +
/// width`, `offsetTop + height`); here the caller passes that scene
/// rectangle, `[x1, y1, x2, y2]`, since hosts keep their own scroll and zoom.
pub fn is_element_in_viewport(
    element: &Element,
    viewport: [f64; 4],
    elements_map: ElementsMap<'_>,
) -> bool {
    bounds_in_viewport(get_element_bounds(element, elements_map, false), viewport)
}

/// The comparison of [`is_element_in_viewport`], for bounds already known.
pub fn bounds_in_viewport(bounds: Bounds, viewport: [f64; 4]) -> bool {
    let [x1, y1, x2, y2] = bounds;
    let [left, top, right, bottom] = viewport;
    left <= x2 && top <= y2 && right >= x1 && bottom >= y1
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn el(v: serde_json::Value) -> Element {
        Element::from_json(v).unwrap()
    }

    #[test]
    fn intersecting_touching_and_outside() {
        let rect = el(
            json!({"id": "r", "type": "rectangle", "x": 100, "y": 100, "width": 50, "height": 50}),
        );
        let all = [rect.clone()];
        let map = ElementsMap::new(&all);
        assert!(is_element_in_viewport(&rect, [0.0, 0.0, 120.0, 120.0], map));
        // touching edges count, as upstream's `<=` / `>=`
        assert!(is_element_in_viewport(
            &rect,
            [150.0, 150.0, 300.0, 300.0],
            map
        ));
        assert!(!is_element_in_viewport(
            &rect,
            [151.0, 0.0, 300.0, 300.0],
            map
        ));
        assert!(!is_element_in_viewport(&rect, [0.0, 0.0, 99.0, 99.0], map));
    }

    #[test]
    fn rotation_widens_the_bounds() {
        let rect = el(
            json!({"id": "r", "type": "rectangle", "x": 0, "y": 0, "width": 100, "height": 10, "angle": std::f64::consts::FRAC_PI_2}),
        );
        let all = [rect.clone()];
        let map = ElementsMap::new(&all);
        // rotated a quarter turn about its centre (50, 5): x 45..55, y -45..55
        assert!(is_element_in_viewport(
            &rect,
            [40.0, -40.0, 60.0, -30.0],
            map
        ));
        assert!(!is_element_in_viewport(
            &rect,
            [80.0, 0.0, 120.0, 10.0],
            map
        ));
    }
}
