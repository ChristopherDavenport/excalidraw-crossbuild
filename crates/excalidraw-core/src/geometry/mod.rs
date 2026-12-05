//! Shape math, element bounds and arrow bindings.
//!
//! | module | upstream |
//! |---|---|
//! | [`math`] | `packages/math` (point, vector, segment, line, curve, ellipse, angle, utils) |
//! | [`type_checks`] | `packages/element/src/typeChecks.ts`, lookups of `boundText.ts`, `ElementsMap` |
//! | [`bounds`] | `packages/element/src/bounds.ts` (+ `getGridPoint`, `rescalePoints` of `common`) |
//! | [`shape`] | linear-element shapes of `packages/element/src/shape.ts` |
//! | [`utils`] | outline decomposition of `packages/element/src/utils.ts` |
//! | [`distance`] | `packages/element/src/distance.ts` |
//! | [`collision`] | `packages/element/src/collision.ts` (hit tests, outline intersections) |
//! | [`heading`] | `packages/element/src/heading.ts` (axis directions) |
//! | [`linear_element_editor`] | static helpers of `LinearElementEditor` (`linearElementEditor.ts`) |
//! | [`binding`] | `packages/element/src/binding.ts` (keeping bound arrows attached) |
//! | [`drag_elements`] | `dragSelectedElements` (`packages/element/src/dragElements.ts`) |
//!
//! Linear elements are measured on their rough (hand-drawn) curve, so their
//! bounds depend on [`crate::rough`]. Upstream caches shapes and bounds per
//! element version; we compute on demand.
//!
//! Lookups take an [`ElementsMap`] (upstream's `Map<id, element>`) over a
//! slice of elements; mutating functions take the scene's elements as
//! `&mut [Element]` and treat them as `scene.getNonDeletedElementsMap()`.
//!
//! Elbow-arrow routing (`elbowArrow.ts`) is not ported: functions that
//! branch on elbow arrows upstream carry a `TODO(elbow)`.

pub mod binding;
pub mod bounds;
pub mod collision;
pub mod distance;
pub mod drag_elements;
pub mod heading;
pub mod linear_element_editor;
pub mod math;
pub mod shape;
pub mod type_checks;
pub mod utils;

pub use binding::{
    get_binding_gap, get_global_fixed_point_for_bindable_element, normalize_fixed_point,
    unbind_binding_element, update_bound_arrow, update_bound_elements, update_bound_point,
    StartOrEnd,
};
pub use bounds::{
    aabb_for_element, element_center_point, get_common_bounds, get_element_absolute_coords,
    get_element_bounds, get_element_points_coords, get_resized_element_absolute_coords, Bounds,
};
pub use drag_elements::{drag_selected_elements, get_selected_element_ids};
pub use type_checks::ElementsMap;
