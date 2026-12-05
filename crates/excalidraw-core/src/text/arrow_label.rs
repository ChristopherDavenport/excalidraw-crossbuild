//! Labels of arrow containers: placed along the arrow's path by
//! `LinearElementEditor.getBoundTextElementPosition` and
//! `getBoundTextElementCenter` (`linearElementEditor.ts`), ported in
//! [`crate::geometry::linear_element_editor`]. Every arrow-container code
//! path in [`super::element`] and [`super::sticky_note`] goes through here.
//!
//! `elements` is treated as the scene's non-deleted elements map.

use crate::geometry::linear_element_editor as lee;
use crate::geometry::ElementsMap;
use crate::model::Element;

/// `LinearElementEditor.getBoundTextElementPosition`: top-left of the label
/// `bound_text` of the arrow `container`: at its `labelPosition` along the
/// path, else centered on [`get_bound_text_element_center`]. Arrows with
/// fewer than two points keep the label's stored position.
pub fn get_bound_text_element_position(
    container: &Element,
    bound_text: &Element,
    elements: &[Element],
) -> (f64, f64) {
    let [x, y] = lee::get_bound_text_element_position(
        container,
        bound_text,
        ElementsMap::non_deleted(elements),
    );
    (x, y)
}

/// `LinearElementEditor.getBoundTextElementCenter`: the point on the arrow
/// a label centers on: its middle point, or the middle of its middle
/// segment.
pub fn get_bound_text_element_center(container: &Element, elements: &[Element]) -> (f64, f64) {
    let [x, y] = lee::get_bound_text_element_center(container, ElementsMap::non_deleted(elements));
    (x, y)
}
