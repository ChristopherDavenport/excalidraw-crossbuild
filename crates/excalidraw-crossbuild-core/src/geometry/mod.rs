//! Shape math, element bounds and arrow bindings.
//!
//! | module | upstream |
//! |---|---|
//! | [`math`] | `packages/math` (point, vector, segment, line, curve, ellipse, angle, utils) |
//! | [`type_checks`] | `packages/element/src/typeChecks.ts`, lookups of `boundText.ts`, `ElementsMap` |
//! | [`bounds`] | `packages/element/src/bounds.ts` (+ `getGridPoint`, `rescalePoints` of `common`) |
//! | [`shape`] | linear-element shapes of `packages/element/src/shape.ts` |
//! | [`utils`] | outline decomposition, side midpoints and diagonal projection of `packages/element/src/utils.ts` |
//! | [`distance`] | `packages/element/src/distance.ts` |
//! | [`collision`] | `packages/element/src/collision.ts` (hit tests, outline intersections, the element an arrow end binds to) |
//! | [`heading`] | `packages/element/src/heading.ts` (axis directions) |
//! | [`elbow_arrow`] | `packages/element/src/elbowArrow.ts` (elbow-arrow routing) |
//! | [`linear_element_editor`] | static helpers of `LinearElementEditor` and `pointDraggingUpdates` (`linearElementEditor.ts`) |
//! | [`binding`] | `packages/element/src/binding.ts` (keeping bound arrows attached, binding strategies) |
//! | [`arrow_stacking`] | `packages/element/src/arrowStacking.ts` (arrows stacked above what they bind to) |
//! | [`drag_elements`] | `dragSelectedElements` (`packages/element/src/dragElements.ts`) |
//! | [`frame`] | geometric frame membership of `packages/element/src/frame.ts`, `elementsOverlappingBBox` / `getElementLineSegments` (`bounds.ts`), `App.getTopLayerFrameAtSceneCoords` and its hit tests |
//! | [`freedraw`] | freedraw stroke outline, fill and collision shape (`shape.ts`) |
//! | [`perfect_freehand`] | the `perfect-freehand` package (variable-width stroke outlines) |
//! | [`laser_pointer`] | `@excalidraw/laser-pointer` (constant-width stroke outlines) |
//! | [`transform_handles`] | `packages/element/src/transformHandles.ts` (where selection handles are drawn) |
//! | [`resize_test`] | `packages/element/src/resizeTest.ts` and `AppSelectionTool.getTransformHandleAt` (which handle is under a point) |
//! | [`viewport`] | `packages/element/src/viewport.ts` (whether an element is in the viewport) |
//!
//! Linear elements are measured on their rough (hand-drawn) curve, so their
//! bounds depend on [`crate::rough`]. Upstream caches shapes and bounds per
//! element version; we compute on demand.
//!
//! Lookups take an [`ElementsMap`] (upstream's `Map<id, element>`) over a
//! slice of elements, which scans unless it comes from an
//! [`type_checks::ElementIndex`]; mutating functions take the scene's elements as
//! `&mut [Element]` and treat them as `scene.getNonDeletedElementsMap()`.

pub mod arrow_stacking;
pub mod binding;
pub mod bounds;
pub mod collision;
pub mod crop_element;
pub mod distance;
pub mod drag_elements;
pub mod elbow_arrow;
pub mod focus;
pub mod frame;
pub mod freedraw;
pub mod heading;
pub mod laser_pointer;
pub mod linear_element_editor;
pub mod math;
pub mod perfect_freehand;
pub mod position_elements_on_grid;
pub mod resize_test;
pub mod shape;
pub mod snapping;
pub mod transform_handles;
pub mod type_checks;
pub mod utils;
pub mod viewport;

pub use binding::{
    get_binding_gap, get_global_fixed_point_for_bindable_element, normalize_fixed_point,
    unbind_binding_element, update_bound_arrow, update_bound_elements,
    update_bound_elements_in_scene, update_bound_point, StartOrEnd,
};
pub use bounds::{
    aabb_for_element, element_center_point, get_common_bounds, get_element_absolute_coords,
    get_element_bounds, get_element_points_coords, get_resized_element_absolute_coords, Bounds,
};
pub use drag_elements::{
    drag_selected_elements, drag_selected_elements_in_scene, get_selected_element_ids,
};
pub use type_checks::ElementsMap;
