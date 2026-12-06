//! Migration of v1 arrow bindings (`{elementId, focus, gap}`) to v2
//! (`{elementId, fixedPoint, mode}`): the legacy branch of `repairBinding`
//! (`packages/excalidraw/data/restore.ts`).
//!
//! The endpoint decides the mode: inside the target gives `inside` with the
//! endpoint as the fixed point; outside gives `orbit` with the endpoint
//! projected onto the target's diagonals (`projectFixedPointOntoDiagonal`).
//!
//! The shape and binding math comes from [`crate::geometry`].

use crate::geometry::binding::{
    calculate_fixed_point_for_non_elbow_arrow_binding, get_global_fixed_point_for_bindable_element,
    normalize_fixed_point, StartOrEnd,
};
use crate::geometry::collision::is_point_in_element;
use crate::geometry::linear_element_editor::get_point_at_index_global_coordinates;
use crate::geometry::type_checks::ElementsMap;
use crate::geometry::utils::project_fixed_point_onto_diagonal_from;
use crate::model::Element;

/// `DEFAULT_ZOOM.value`, which `repairBinding` passes.
const DEFAULT_ZOOM: f64 = 1.0;

/// The other end's binding of the arrow being migrated, as `repairBinding`
/// builds it for `safeElement`: its target and normalized fixed point.
pub(crate) struct OtherBinding<'a> {
    pub element_id: &'a str,
    pub fixed_point: [f64; 2],
}

/// The legacy branch of `repairBinding`: `(mode, fixedPoint)` for the
/// binding of `arrow`'s start (or end) to `bound_element`.
///
/// `arrow` is the arrow with its points restored; `other` is the binding
/// at its other end (if it has an `elementId`); `elements` is the map the
/// target was found in.
pub(crate) fn migrate(
    arrow: &Element,
    other: Option<OtherBinding<'_>>,
    bound_element: &Element,
    start: bool,
    elements: ElementsMap<'_>,
) -> (&'static str, [f64; 2]) {
    let points_len = arrow.points().map_or(0, <[_]>::len) as isize;
    let p = get_point_at_index_global_coordinates(
        arrow,
        if start { 0 } else { points_len - 1 },
        elements,
    );
    let start_or_end = if start {
        StartOrEnd::Start
    } else {
        StartOrEnd::End
    };
    let inside = is_point_in_element(p, bound_element, elements);
    let mode = if inside { "inside" } else { "orbit" };
    let focus_point = if inside {
        p
    } else {
        // the focus point of the other end, from the binding being migrated
        let other_focus_point = other.as_ref().and_then(|o| {
            let other_bindable = elements.get(o.element_id)?;
            Some(get_global_fixed_point_for_bindable_element(
                normalize_fixed_point(o.fixed_point),
                other_bindable,
                elements,
            ))
        });
        project_fixed_point_onto_diagonal_from(
            arrow,
            other_focus_point,
            p,
            bound_element,
            start_or_end,
            elements,
            DEFAULT_ZOOM,
            true,
        )
        .unwrap_or(p)
    };
    let fixed_point = calculate_fixed_point_for_non_elbow_arrow_binding(
        arrow,
        bound_element,
        start_or_end,
        elements,
        Some(focus_point),
    );
    (mode, fixed_point)
}
