//! Attaching and detaching arrow ends. Port of `bindBindingElement` /
//! `applyBinding` and the focus-point branch of `bindOrUnbindBindingElement`
//! (`packages/element/src/binding.ts`).
//!
//! Not ported: the binding strategies that decide, from the pointer and
//! the shapes under it, *whether* and *where* a dragged end binds
//! (`getBindingStrategyForDraggingBindingElementEndpoints`); an app decides
//! that itself and calls [`bind_arrow_end`] or [`unbind_arrow_end`].

use crate::env::Env;
use crate::geometry::binding::{
    calculate_fixed_point_for_elbow_arrow_binding,
    calculate_fixed_point_for_non_elbow_arrow_binding, update_bound_point,
};
use crate::geometry::linear_element_editor::{
    move_points, MovePointsOptions, PointUpdate, PointsPositionUpdates,
};
use crate::geometry::math::Point;
use crate::geometry::type_checks::{is_arrow_element, is_bindable_element, ElementsMap};
use crate::geometry::{unbind_binding_element, StartOrEnd};
use crate::model::{BindMode, Binding, BoundElement, BoundElementType, Element};

use super::update::{binding_json, mutate, set_bound_elements, Updates};

fn field(start_or_end: StartOrEnd) -> &'static str {
    match start_or_end {
        StartOrEnd::Start => "startBinding",
        StartOrEnd::End => "endBinding",
    }
}

fn binding_of(arrow: &Element, start_or_end: StartOrEnd) -> Option<&Binding> {
    let l = arrow.linear()?;
    match start_or_end {
        StartOrEnd::Start => l.start_binding.as_ref(),
        StartOrEnd::End => l.end_binding.as_ref(),
    }
}

fn other(start_or_end: StartOrEnd) -> StartOrEnd {
    match start_or_end {
        StartOrEnd::Start => StartOrEnd::End,
        StartOrEnd::End => StartOrEnd::Start,
    }
}

/// `applyBinding(arrow, bindableElement, binding, startOrEnd, scene)`
/// (`binding.ts`): writes the binding onto the arrow and records the arrow
/// on the target; the element the end was bound to before stops listing
/// the arrow, unless the other end is bound to it.
fn apply_binding(
    elements: &mut [Element],
    arrow_index: usize,
    target_id: &str,
    binding: Binding,
    start_or_end: StartOrEnd,
    env: &mut dyn Env,
) {
    let arrow = &elements[arrow_index];
    let arrow_id = arrow.id.clone();
    let previous_id = binding_of(arrow, start_or_end).map(|b| b.element_id.clone());
    let other_id = binding_of(arrow, other(start_or_end)).map(|b| b.element_id.clone());
    let previous = previous_id
        .filter(|p| p != target_id && Some(p) != other_id.as_ref())
        .and_then(|p| ElementsMap::non_deleted(elements).index_of(&p));

    mutate(
        &mut elements[arrow_index],
        env,
        &Updates::new().set(field(start_or_end), binding_json(&binding)),
    );

    if let Some(pi) = previous {
        if is_bindable_element(&elements[pi], true) {
            let list = elements[pi]
                .bound_elements
                .as_ref()
                .map(|l| l.iter().filter(|b| b.id != arrow_id).cloned().collect());
            set_bound_elements(&mut elements[pi], env, list);
        }
    }

    let Some(ti) = ElementsMap::non_deleted(elements).index_of(target_id) else {
        return;
    };
    let current = elements[ti].bound_elements.clone().unwrap_or_default();
    if !current.iter().any(|b| b.id == arrow_id) {
        let mut list = current;
        list.push(BoundElement {
            id: arrow_id,
            kind: BoundElementType::Arrow,
        });
        set_bound_elements(&mut elements[ti], env, Some(list));
    }
}

/// `bindBindingElement(arrow, hoveredElement, mode, startOrEnd, scene, zoom,
/// focusPoint)` (`binding.ts`): binds the arrow's end to `target_id` in
/// `mode`, at the point of the target under the end (or under
/// `focus_point`), and records the arrow on the target. The end itself is
/// not moved (see [`bind_arrow_end`]).
///
/// Elbow arrows bound outside the target (any `mode` but `inside`) are bound
/// in `orbit` mode at their end snapped to the target's outline
/// (`calculateFixedPointForElbowArrowBinding`, at zoom 1).
///
/// Returns `false` if nothing was bound: the arrow or target is missing or
/// not of a bindable kind.
pub fn bind_binding_element(
    elements: &mut [Element],
    arrow_id: &str,
    target_id: &str,
    mode: BindMode,
    start_or_end: StartOrEnd,
    focus_point: Option<Point>,
    env: &mut dyn Env,
) -> bool {
    let map = ElementsMap::non_deleted(elements);
    let (Some(ai), Some(target)) = (map.index_of(arrow_id), map.get(target_id)) else {
        return false;
    };
    let arrow = &elements[ai];
    if !is_arrow_element(arrow) || !is_bindable_element(target, true) {
        return false;
    }
    // Inside bound elbow arrow ends stay where they are within the element, with
    // no outline snapping, the same as other arrows
    let binding = if arrow.is_elbow_arrow() && mode != BindMode::Inside {
        Binding {
            element_id: target_id.to_owned(),
            mode: BindMode::Orbit,
            fixed_point: calculate_fixed_point_for_elbow_arrow_binding(
                arrow,
                target,
                start_or_end,
                map,
                Some(1.0),
                true,
                true,
            ),
            extra: Default::default(),
        }
    } else {
        Binding {
            element_id: target_id.to_owned(),
            fixed_point: calculate_fixed_point_for_non_elbow_arrow_binding(
                arrow,
                target,
                start_or_end,
                map,
                focus_point,
            ),
            mode,
            extra: Default::default(),
        }
    };
    apply_binding(elements, ai, target_id, binding, start_or_end, env);
    true
}

/// `unbindBindingElement(arrow, startOrEnd, scene)` (`binding.ts`): detaches
/// the arrow's end. Returns the id of the element it was bound to.
pub fn unbind_arrow_end(
    elements: &mut [Element],
    arrow_id: &str,
    start_or_end: StartOrEnd,
    env: &mut dyn Env,
) -> Option<String> {
    unbind_binding_element(elements, arrow_id, start_or_end, env)
}

/// Binds the arrow's end and moves it where the binding puts it: the
/// `bindOrUnbindBindingElementEdge` + focus-point branch of
/// `bindOrUnbindBindingElement` (`binding.ts`), for a strategy the caller
/// chose (`mode`, target, focus point).
///
/// The end goes to `updateBoundPoint(...) || arrow.points[i]`, through
/// `LinearElementEditor.movePoints`.
pub fn bind_arrow_end(
    elements: &mut [Element],
    arrow_id: &str,
    target_id: &str,
    mode: BindMode,
    start_or_end: StartOrEnd,
    focus_point: Point,
    env: &mut dyn Env,
) -> bool {
    if !bind_binding_element(
        elements,
        arrow_id,
        target_id,
        mode,
        start_or_end,
        Some(focus_point),
        env,
    ) {
        return false;
    }
    let map = ElementsMap::non_deleted(elements);
    let (Some(ai), Some(target)) = (map.index_of(arrow_id), map.get(target_id)) else {
        return true;
    };
    let arrow = &elements[ai];
    let points = arrow.points().unwrap_or(&[]);
    let index = match start_or_end {
        StartOrEnd::Start => 0,
        StartOrEnd::End => points.len().saturating_sub(1),
    };
    let Some(&current) = points.get(index) else {
        return true;
    };
    let point = update_bound_point(
        arrow,
        start_or_end,
        binding_of(arrow, start_or_end),
        target,
        map,
        false,
    )
    .unwrap_or(current);
    let mut updates = PointsPositionUpdates::new();
    updates.insert(index, PointUpdate::new(point));
    move_points(
        elements,
        ai,
        updates,
        None,
        MovePointsOptions::default(),
        env,
    );
    true
}
