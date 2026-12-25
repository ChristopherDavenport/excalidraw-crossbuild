//! Attaching and detaching arrow ends. Port of `bindBindingElement`,
//! `applyBinding`, `bindOrUnbindBindingElement` and
//! `bindOrUnbindBindingElementEdge` (`packages/element/src/binding.ts`).
//!
//! [`bind_or_unbind_binding_element`] binds the ends of an arrow being
//! drawn or dragged as the binding strategies
//! ([`crate::geometry::binding::get_binding_strategy_for_dragging_binding_element_endpoints`])
//! decide; an app binding ends itself calls [`bind_arrow_end`] or
//! [`unbind_arrow_end`].

use crate::env::Env;
use crate::geometry::binding::{
    calculate_fixed_point_for_elbow_arrow_binding,
    calculate_fixed_point_for_non_elbow_arrow_binding,
    get_binding_strategy_for_dragging_binding_element_endpoints, unbind_binding_element_in_scene,
    update_bound_point, BindingState, BindingStrategy, BindingStrategyOpts,
};
use crate::geometry::linear_element_editor::{
    move_points, MovePointsOptions, PointUpdate, PointsPositionUpdates,
};
use crate::geometry::math::Point;
use crate::geometry::type_checks::{is_arrow_element, is_bindable_element, ElementsMap};
use crate::geometry::{unbind_binding_element, StartOrEnd};
use crate::model::{BindMode, Binding, BoundElement, BoundElementType, Element};
use crate::scene::trigger_update;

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
///
/// With `inform_mutation`, each element changed updates the scene
/// ([`trigger_update`]), as `scene.mutateElement` does.
fn apply_binding(
    elements: &mut [Element],
    arrow_index: usize,
    target_id: &str,
    binding: Binding,
    start_or_end: StartOrEnd,
    inform_mutation: bool,
    env: &mut dyn Env,
) {
    let scene_mutated = |element: &Element, version: i64, env: &mut dyn Env| {
        if inform_mutation && element.version != version {
            trigger_update(env);
        }
    };
    let arrow = &elements[arrow_index];
    let arrow_id = arrow.id.clone();
    let previous_id = binding_of(arrow, start_or_end).map(|b| b.element_id.clone());
    let other_id = binding_of(arrow, other(start_or_end)).map(|b| b.element_id.clone());
    let previous = previous_id
        .filter(|p| p != target_id && Some(p) != other_id.as_ref())
        .and_then(|p| ElementsMap::non_deleted(elements).index_of(&p));

    let version = elements[arrow_index].version;
    mutate(
        &mut elements[arrow_index],
        env,
        &Updates::new().set(field(start_or_end), binding_json(&binding)),
    );
    scene_mutated(&elements[arrow_index], version, env);

    if let Some(pi) = previous {
        if is_bindable_element(&elements[pi], true) {
            let list = elements[pi]
                .bound_elements
                .as_ref()
                .map(|l| l.iter().filter(|b| b.id != arrow_id).cloned().collect());
            let version = elements[pi].version;
            set_bound_elements(&mut elements[pi], env, list);
            scene_mutated(&elements[pi], version, env);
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
        let version = elements[ti].version;
        set_bound_elements(&mut elements[ti], env, Some(list));
        scene_mutated(&elements[ti], version, env);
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
    bind_binding_element_with(
        elements,
        arrow_id,
        target_id,
        mode,
        start_or_end,
        BindOptions {
            zoom: 1.0,
            focus_point,
            should_snap_to_outline: true,
            is_midpoint_snapping_enabled: true,
            inform_mutation: false,
        },
        env,
    )
}

/// The arguments of `bindBindingElement` past the end to bind.
#[derive(Clone, Copy, Debug)]
pub(crate) struct BindOptions {
    /// `zoom.value`.
    pub zoom: f64,
    pub focus_point: Option<Point>,
    pub should_snap_to_outline: bool,
    pub is_midpoint_snapping_enabled: bool,
    /// The scene updates as each element changes ([`trigger_update`]).
    pub inform_mutation: bool,
}

/// [`bind_binding_element`] with all of upstream's arguments.
pub(crate) fn bind_binding_element_with(
    elements: &mut [Element],
    arrow_id: &str,
    target_id: &str,
    mode: BindMode,
    start_or_end: StartOrEnd,
    options: BindOptions,
    env: &mut dyn Env,
) -> bool {
    let BindOptions {
        zoom,
        focus_point,
        should_snap_to_outline,
        is_midpoint_snapping_enabled,
        inform_mutation,
    } = options;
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
                Some(zoom),
                should_snap_to_outline,
                is_midpoint_snapping_enabled,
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
    apply_binding(
        elements,
        ai,
        target_id,
        binding,
        start_or_end,
        inform_mutation,
        env,
    );
    true
}

/// `bindBindingElementToFixedPoint(arrow, bindableElement, startOrEnd,
/// fixedPoint, scene)` (`binding.ts`): binds the arrow's end in `orbit`
/// mode at an explicit fixed point of the target (normalized), rather than
/// at the point under the end. Returns `false` if the arrow or target is
/// missing.
pub fn bind_binding_element_to_fixed_point(
    elements: &mut [Element],
    arrow_id: &str,
    target_id: &str,
    start_or_end: StartOrEnd,
    fixed_point: Point,
    env: &mut dyn Env,
) -> bool {
    let map = ElementsMap::non_deleted(elements);
    let (Some(ai), Some(_)) = (map.index_of(arrow_id), map.get(target_id)) else {
        return false;
    };
    let binding = Binding {
        element_id: target_id.to_owned(),
        fixed_point: crate::geometry::normalize_fixed_point(fixed_point),
        mode: BindMode::Orbit,
        extra: Default::default(),
    };
    apply_binding(elements, ai, target_id, binding, start_or_end, false, env);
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

/// `bindOrUnbindBindingElement(arrow, draggingPoints, scenePointerX,
/// scenePointerY, scene, appState, opts)` (`binding.ts`): binds or unbinds
/// the arrow's ends as the binding strategy decides for the points in
/// `dragging_points` (the dragged ends, at their new local positions), then
/// moves an end bound at a focus point where its binding puts it. Returns
/// the strategies.
///
/// Each element changed updates the scene ([`trigger_update`]), as
/// upstream's `scene.mutateElement` does.
#[allow(clippy::too_many_arguments)]
pub fn bind_or_unbind_binding_element(
    elements: &mut [Element],
    arrow_id: &str,
    dragging_points: &PointsPositionUpdates,
    scene_pointer_x: f64,
    scene_pointer_y: f64,
    state: &BindingState<'_>,
    opts: &BindingStrategyOpts,
    env: &mut dyn Env,
) -> (BindingStrategy, BindingStrategy) {
    let keep = (BindingStrategy::Keep, BindingStrategy::Keep);
    let map = ElementsMap::non_deleted(elements);
    let Some(arrow) = map.get(arrow_id).filter(|a| is_arrow_element(a)) else {
        return keep;
    };
    let (start, end) = get_binding_strategy_for_dragging_binding_element_endpoints(
        arrow,
        dragging_points,
        scene_pointer_x,
        scene_pointer_y,
        map,
        state,
        &BindingStrategyOpts {
            finalize: true,
            ..*opts
        },
    );

    let is_midpoint_snapping_enabled =
        state.is_midpoint_snapping_enabled && !opts.angle_locked && !state.grid_mode_enabled;

    for (strategy, start_or_end) in [(&start, StartOrEnd::Start), (&end, StartOrEnd::End)] {
        bind_or_unbind_binding_element_edge(
            elements,
            arrow_id,
            strategy,
            start_or_end,
            state.zoom,
            is_midpoint_snapping_enabled,
            env,
        );
    }

    if start.focus_point().is_some() || end.focus_point().is_some() {
        // If the strategy dictates a focus point override, then update the
        // arrow points to point to the focus point.
        let map = ElementsMap::non_deleted(elements);
        let Some(ai) = map.index_of(arrow_id) else {
            return (start, end);
        };
        let arrow = &elements[ai];
        let points = arrow.points().unwrap_or(&[]);
        let mut updates = PointsPositionUpdates::new();
        for (strategy, start_or_end, index) in [
            (&start, StartOrEnd::Start, 0),
            (&end, StartOrEnd::End, points.len().saturating_sub(1)),
        ] {
            let (Some(element_id), Some(&current)) = (strategy.element_id(), points.get(index))
            else {
                continue;
            };
            let point = map
                .get(element_id)
                .and_then(|element| {
                    update_bound_point(
                        arrow,
                        start_or_end,
                        binding_of(arrow, start_or_end),
                        element,
                        map,
                        false,
                    )
                })
                .unwrap_or(current);
            updates.insert(index, PointUpdate::new(point));
        }
        let version = elements[ai].version;
        move_points(
            elements,
            ai,
            updates,
            None,
            MovePointsOptions::default(),
            env,
        );
        if elements[ai].version != version {
            trigger_update(env);
        }
    }

    (start, end)
}

/// `bindOrUnbindBindingElementEdge(arrow, strategy, startOrEnd, scene, zoom,
/// isMidpointSnappingEnabled)` (`binding.ts`): one end of
/// [`bind_or_unbind_binding_element`].
fn bind_or_unbind_binding_element_edge(
    elements: &mut [Element],
    arrow_id: &str,
    strategy: &BindingStrategy,
    start_or_end: StartOrEnd,
    zoom: f64,
    is_midpoint_snapping_enabled: bool,
    env: &mut dyn Env,
) {
    // Bound ends always snap to the outline: Ctrl (binding disabled) leaves
    // the dragged end unbound, and only a new elbow arrow's non-dragged start
    // reverting to orbit binds then, which must snap to its outline too
    match strategy {
        BindingStrategy::Keep => {}
        BindingStrategy::Unbind => {
            unbind_binding_element_in_scene(elements, arrow_id, start_or_end, true, env);
        }
        BindingStrategy::Bind {
            mode,
            element_id,
            focus_point,
        } => {
            bind_binding_element_with(
                elements,
                arrow_id,
                element_id,
                mode.clone(),
                start_or_end,
                BindOptions {
                    zoom,
                    focus_point: Some(*focus_point),
                    should_snap_to_outline: true,
                    is_midpoint_snapping_enabled,
                    inform_mutation: true,
                },
                env,
            );
        }
    }
}
