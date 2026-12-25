//! The focus points of a bound arrow's ends (`packages/element/src/arrows/focus.ts`).
//!
//! A non-elbow, two-point arrow bound to a shape shows, for each bound end, a
//! handle at the binding's `fixedPoint` (the "focus point"). Dragging it moves
//! the point the arrow aims at, and with it the arrow end that orbits the
//! shape. The line editor calls:
//!
//! - [`handle_focus_point_hover`] on pointer move without a button, storing the
//!   result in [`FocusPointState::hovered_focus_point_binding`];
//! - [`handle_focus_point_pointer_down`] on pointer down, storing the hit in
//!   both `hovered_focus_point_binding` and `dragged_focus_point_binding`;
//! - [`handle_focus_point_drag`] on pointer move while dragging;
//! - [`handle_focus_point_pointer_up`] on pointer up, then clearing
//!   `dragged_focus_point_binding`.
//!
//! [`is_focus_point_visible`] and [`get_focus_point`] give where a handle is
//! drawn (upstream's `renderFocusPoint` in `interactiveScene.ts`).

use super::arrow_stacking::move_arrow_above_bindable;
use super::binding::{
    calculate_fixed_point_for_non_elbow_arrow_binding, get_binding_gap,
    get_global_fixed_point_for_bindable_element, unbind_binding_element_in_scene,
    update_bound_point, StartOrEnd, FOCUS_POINT_SIZE,
};
use super::collision::{get_hovered_element_for_binding, hit_element_itself, HitTestArgs};
use super::linear_element_editor::{
    create_point_at, get_point_at_index_global_coordinates, move_points, BindingUpdates,
    MovePointsOptions, PointUpdate, PointsPositionUpdates,
};
use super::math::point::point_distance;
use super::type_checks::{is_bindable_element, is_elbow_arrow, ElementsMap};
use crate::env::Env;
use crate::model::{
    BindMode, Binding, BoundElement, BoundElementType, Element, ElementData, Point,
};
use crate::mutate::mutate_element;
use crate::transform::arrow_binding::{bind_binding_element_with, BindOptions};

/// The focus-point fields of `LinearElementEditor` (`linearElementEditor.ts`):
/// `hoveredFocusPointBinding`, `draggedFocusPointBinding`, `pointerOffset`
/// (as set by the focus-point pointer down) and
/// `initialState.arrowOtherEndpointInitialBinding`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FocusPointState {
    pub hovered_focus_point_binding: Option<StartOrEnd>,
    pub dragged_focus_point_binding: Option<StartOrEnd>,
    /// The pointer's offset from the focus point at pointer down.
    pub pointer_offset: Point,
    /// The binding of the arrow's other end at pointer down.
    pub arrow_other_endpoint_initial_binding: Option<Binding>,
}

/// The `appState` fields the focus-point functions read.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FocusPointAppState {
    /// `isBindingEnabled(appState)`.
    pub is_binding_enabled: bool,
    /// `zoom.value`.
    pub zoom: f64,
}

/// The result of [`handle_focus_point_pointer_down`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FocusPointPointerDown {
    pub hit_focus_point: Option<StartOrEnd>,
    pub pointer_offset: Point,
    pub arrow_other_endpoint_initial_binding: Option<Binding>,
}

fn is_arrow(element: &Element) -> bool {
    matches!(element.data, ElementData::Arrow(_))
}

fn binding_at(arrow: &Element, start_or_end: StartOrEnd) -> Option<&Binding> {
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

fn last_index(arrow: &Element) -> usize {
    arrow.points().map_or(0, |p| p.len().saturating_sub(1))
}

fn point_index(arrow: &Element, start_or_end: StartOrEnd) -> usize {
    match start_or_end {
        StartOrEnd::Start => 0,
        StartOrEnd::End => last_index(arrow),
    }
}

fn hit_threshold(app_state: FocusPointAppState) -> f64 {
    (FOCUS_POINT_SIZE * 1.5) / app_state.zoom
}

/// `isFocusPointVisible(focusPoint, arrow, bindableElement, elementsMap,
/// appState, startOrEnd, ignoreOverlap)` (`arrows/focus.ts`): whether the
/// focus point handle of the arrow's `start_or_end` is shown: not for elbow
/// arrows or arrows of more than two points, not on top of its arrow point
/// (unless `ignore_overlap`), and only on the bindable element.
pub fn is_focus_point_visible(
    focus_point: Point,
    arrow: &Element,
    bindable_element: &Element,
    elements_map: ElementsMap<'_>,
    app_state: FocusPointAppState,
    start_or_end: StartOrEnd,
    ignore_overlap: bool,
) -> bool {
    // No focus point management for elbow arrows, because elbow arrows
    // always have their focus point at the arrow point itself
    if is_elbow_arrow(arrow)
        || !app_state.is_binding_enabled
        || arrow.points().map_or(0, |p| p.len()) != 2
    {
        return false;
    }

    // Avoid showing the focus point indicator if the focus point is essentially
    // on top of the arrow point it belongs to itself, if not ignoring specifically
    if !ignore_overlap {
        let associated_point_idx = if binding_at(arrow, StartOrEnd::Start)
            .is_some_and(|b| b.element_id == bindable_element.id)
        {
            0
        } else {
            last_index(arrow)
        };
        let associated_arrow_point = get_point_at_index_global_coordinates(
            arrow,
            associated_point_idx as isize,
            elements_map,
        );
        if point_distance(focus_point, associated_arrow_point) < hit_threshold(app_state) {
            return false;
        }
    }

    let arrow_point = get_point_at_index_global_coordinates(
        arrow,
        point_index(arrow, start_or_end) as isize,
        elements_map,
    );

    // Check if the focus point is within the element's shape bounds
    // Endpoint dragging takes precedence
    point_distance(focus_point, arrow_point) >= hit_threshold(app_state)
        && hit_element_itself(HitTestArgs {
            point: focus_point,
            element: bindable_element,
            threshold: get_binding_gap(bindable_element),
            elements_map,
            frame_name_bound: None,
            override_should_test_inside: true,
        })
}

/// The focus point of the arrow's `start_or_end` and its bindable element, if
/// that end is bound to a non-deleted bindable element (the lookup shared by
/// `handleFocusPointHover`, `handleFocusPointPointerDown` and
/// `renderFocusPoint`).
pub fn get_focus_point<'a>(
    arrow: &Element,
    start_or_end: StartOrEnd,
    elements_map: ElementsMap<'a>,
) -> Option<(Point, &'a Element)> {
    let binding = binding_at(arrow, start_or_end)?;
    if binding.element_id.is_empty() {
        return None;
    }
    let bindable_element = elements_map.get(&binding.element_id)?;
    if !is_bindable_element(bindable_element, true) || bindable_element.is_deleted {
        return None;
    }
    let focus_point = get_global_fixed_point_for_bindable_element(
        binding.fixed_point,
        bindable_element,
        elements_map,
    );
    Some((focus_point, bindable_element))
}

/// The visible focus point of `start_or_end` within the hit threshold of
/// `pointer_pos`.
fn hit_focus_point(
    arrow: &Element,
    start_or_end: StartOrEnd,
    pointer_pos: Point,
    elements_map: ElementsMap<'_>,
    app_state: FocusPointAppState,
) -> Option<Point> {
    let (focus_point, bindable_element) = get_focus_point(arrow, start_or_end, elements_map)?;
    (is_focus_point_visible(
        focus_point,
        arrow,
        bindable_element,
        elements_map,
        app_state,
        start_or_end,
        false,
    ) && point_distance(pointer_pos, focus_point) <= hit_threshold(app_state))
    .then_some(focus_point)
}

/// `handleFocusPointHover(arrow, scenePointerX, scenePointerY, scene,
/// appState)` (`arrows/focus.ts`): which focus point handle, if any, is
/// under the pointer. The start's wins.
pub fn handle_focus_point_hover(
    arrow: &Element,
    scene_pointer_x: f64,
    scene_pointer_y: f64,
    elements_map: ElementsMap<'_>,
    app_state: FocusPointAppState,
) -> Option<StartOrEnd> {
    let pointer_pos = [scene_pointer_x, scene_pointer_y];
    [StartOrEnd::Start, StartOrEnd::End]
        .into_iter()
        .find(|&s| hit_focus_point(arrow, s, pointer_pos, elements_map, app_state).is_some())
}

/// `handleFocusPointPointerDown(arrow, pointerDownState, elementsMap,
/// appState)` (`arrows/focus.ts`): the focus point handle hit at pointer
/// down (`origin`), the pointer's offset from it, and the binding of the
/// arrow's other end.
pub fn handle_focus_point_pointer_down(
    arrow: &Element,
    origin: Point,
    elements_map: ElementsMap<'_>,
    app_state: FocusPointAppState,
) -> FocusPointPointerDown {
    for start_or_end in [StartOrEnd::Start, StartOrEnd::End] {
        if let Some(focus_point) =
            hit_focus_point(arrow, start_or_end, origin, elements_map, app_state)
        {
            return FocusPointPointerDown {
                hit_focus_point: Some(start_or_end),
                pointer_offset: [origin[0] - focus_point[0], origin[1] - focus_point[1]],
                arrow_other_endpoint_initial_binding: binding_at(arrow, other(start_or_end))
                    .cloned(),
            };
        }
    }
    FocusPointPointerDown::default()
}

fn index_of(elements: &[Element], id: &str) -> Option<usize> {
    elements.iter().position(|e| e.id == id)
}

/// `focusPointUpdate(arrow, bindableElement, isStartBinding, elementsMap,
/// scene, appState, switchToInsideBinding)` (`arrows/focus.ts`): moves the
/// arrow's ends to where their (updated) bindings put them, in "orbit"
/// configuration.
#[allow(clippy::too_many_arguments)]
fn focus_point_update(
    elements: &mut [Element],
    arrow_index: usize,
    bindable_element_id: Option<&str>,
    start_or_end: StartOrEnd,
    state: &FocusPointState,
    app_state: FocusPointAppState,
    switch_to_inside_binding: bool,
    env: &mut dyn Env,
) {
    let mut point_updates = PointsPositionUpdates::new();
    let arrow = &elements[arrow_index];
    let map = ElementsMap::non_deleted(elements);
    let adjacent = other(start_or_end);

    let original_adjacent_binding = state.arrow_other_endpoint_initial_binding.as_ref();
    let mut current_binding = binding_at(arrow, start_or_end).cloned();
    let mut adjacent_binding = match (original_adjacent_binding, binding_at(arrow, adjacent)) {
        (Some(original), Some(b))
            if original.mode == BindMode::Orbit && b.mode == BindMode::Inside =>
        {
            Some(original.clone())
        }
        (_, b) => b.cloned(),
    };
    let bindable_element = bindable_element_id.and_then(|id| map.get(id));

    // Update the dragged focus point related end
    if let (Some(current), Some(bindable_element)) = (current_binding.as_mut(), bindable_element) {
        // Update the targeted bindings
        let bound_to_same_element = adjacent_binding
            .as_ref()
            .is_some_and(|a| current.element_id == a.element_id);
        current.mode = if switch_to_inside_binding || bound_to_same_element {
            BindMode::Inside
        } else {
            BindMode::Orbit
        };
        if let Some(new_point) = update_bound_point(
            arrow,
            start_or_end,
            Some(current),
            bindable_element,
            map,
            true,
        ) {
            point_updates.insert(
                point_index(arrow, start_or_end),
                PointUpdate::new(new_point),
            );
        }
    }

    // Also update the adjacent end if it has a binding
    if let Some(adjacent_b) = adjacent_binding.as_mut() {
        if adjacent_b.mode == BindMode::Orbit {
            if let Some(adjacent_bindable_element) = map.get(&adjacent_b.element_id) {
                if is_bindable_element(adjacent_bindable_element, true)
                    && app_state.is_binding_enabled
                {
                    // Same shape bound on both ends
                    let bound_to_same_element_after_update =
                        bindable_element.is_some_and(|b| adjacent_b.element_id == b.id);
                    adjacent_b.mode = if bound_to_same_element_after_update {
                        BindMode::Inside
                    } else {
                        BindMode::Orbit
                    };
                    if let Some(adjacent_new_point) = update_bound_point(
                        arrow,
                        adjacent,
                        Some(adjacent_b),
                        adjacent_bindable_element,
                        map,
                        false,
                    ) {
                        point_updates.insert(
                            point_index(arrow, adjacent),
                            PointUpdate::new(adjacent_new_point),
                        );
                    }
                }
            }
        }
    }

    if !point_updates.is_empty() {
        let mut other_updates = BindingUpdates::default();
        let (current_slot, adjacent_slot) = match start_or_end {
            StartOrEnd::Start => (
                &mut other_updates.start_binding,
                &mut other_updates.end_binding,
            ),
            StartOrEnd::End => (
                &mut other_updates.end_binding,
                &mut other_updates.start_binding,
            ),
        };
        *current_slot = Some(current_binding);
        *adjacent_slot = Some(adjacent_binding);
        move_points(
            elements,
            arrow_index,
            point_updates,
            Some(other_updates),
            MovePointsOptions::default(),
            env,
        );
    }
}

/// `handleFocusPointDrag(linearElementEditor, elementsMap, pointerCoords,
/// scene, appState, gridSize, switchToInsideBinding)` (`arrows/focus.ts`):
/// drags the arrow's `dragged_focus_point_binding` focus point to
/// `pointer_coords` (less the pointer offset). Over a bindable element the
/// end binds (or rebinds) to it at that point; elsewhere the end moves
/// there unbound. Then both ends are moved to their bindings.
///
/// `elements` is the scene (treated as its non-deleted elements map);
/// `grid_size` is `app.getEffectiveGridSize()`.
#[allow(clippy::too_many_arguments)]
pub fn handle_focus_point_drag(
    elements: &mut [Element],
    arrow_id: &str,
    state: &FocusPointState,
    pointer_coords: Point,
    app_state: FocusPointAppState,
    grid_size: Option<f64>,
    switch_to_inside_binding: bool,
    env: &mut dyn Env,
) {
    let Some(arrow_index) = index_of(elements, arrow_id) else {
        return;
    };
    // Sanity checks
    let Some(start_or_end) = state.dragged_focus_point_binding else {
        return;
    };
    {
        let arrow = &elements[arrow_index];
        if arrow.is_deleted
            || !is_arrow(arrow)
            || is_elbow_arrow(arrow)
            || state.hovered_focus_point_binding.is_none()
        {
            return;
        }
    }

    let [offset_x, offset_y] = state.pointer_offset;
    let point = [pointer_coords[0] - offset_x, pointer_coords[1] - offset_y];
    let hit_id =
        get_hovered_element_for_binding(point, ElementsMap::non_deleted(elements), app_state.zoom)
            .map(|e| e.id.clone());

    // Hovering a bindable element
    match hit_id.as_deref() {
        Some(hit_id) if app_state.is_binding_enabled => {
            // Break existing binding if bound to another shape or if binding is disabled
            if binding_at(&elements[arrow_index], start_or_end)
                .is_some_and(|b| b.element_id != hit_id)
            {
                unbind_binding_element_in_scene(elements, arrow_id, start_or_end, true, env);
            }

            // Handle binding mode switch
            let mode = binding_at(&elements[arrow_index], start_or_end).map(|b| b.mode.clone());
            let new_mode = match mode {
                Some(BindMode::Orbit) if switch_to_inside_binding => Some(BindMode::Inside),
                Some(BindMode::Inside) if !switch_to_inside_binding => Some(BindMode::Orbit),
                _ => None,
            };

            // If no existing binding, create it
            if mode.is_none() || new_mode.is_some() {
                bind_binding_element_with(
                    elements,
                    arrow_id,
                    hit_id,
                    new_mode.clone().unwrap_or(BindMode::Orbit),
                    start_or_end,
                    BindOptions {
                        zoom: app_state.zoom,
                        focus_point: Some(point),
                        should_snap_to_outline: true,
                        is_midpoint_snapping_enabled: true,
                        inform_mutation: true,
                    },
                    env,
                );
            }

            // Update the binding's fixed point
            let map = ElementsMap::non_deleted(elements);
            let arrow = &elements[arrow_index];
            let fixed_point = map.get(hit_id).map(|hit| {
                calculate_fixed_point_for_non_elbow_arrow_binding(
                    arrow,
                    hit,
                    start_or_end,
                    map,
                    Some(point),
                )
            });
            let current = binding_at(arrow, start_or_end).cloned();
            if let Some(fixed_point) = fixed_point {
                let binding = Binding {
                    element_id: hit_id.to_string(),
                    fixed_point,
                    mode: new_mode
                        .or_else(|| current.as_ref().map(|b| b.mode.clone()))
                        .unwrap_or(BindMode::Orbit),
                    extra: current.map(|b| b.extra).unwrap_or_default(),
                };
                mutate_element(&mut elements[arrow_index], env, |e| {
                    if let Some(l) = e.linear_mut() {
                        match start_or_end {
                            StartOrEnd::Start => l.start_binding = Some(binding),
                            StartOrEnd::End => l.end_binding = Some(binding),
                        }
                    }
                });
            }
        }
        _ => {
            // Not hovering any bindable element, move the arrow endpoint
            let arrow = &elements[arrow_index];
            let index = point_index(arrow, start_or_end);
            let new_point = create_point_at(
                arrow,
                ElementsMap::non_deleted(elements),
                point[0],
                point[1],
                grid_size,
            );
            let mut point_updates = PointsPositionUpdates::new();
            point_updates.insert(index, PointUpdate::new(new_point));
            move_points(
                elements,
                arrow_index,
                point_updates,
                None,
                MovePointsOptions::default(),
                env,
            );
            if binding_at(&elements[arrow_index], start_or_end).is_some() {
                unbind_binding_element_in_scene(elements, arrow_id, start_or_end, true, env);
            }
        }
    }

    // Update the arrow endpoints
    focus_point_update(
        elements,
        arrow_index,
        hit_id.as_deref(),
        start_or_end,
        state,
        app_state,
        switch_to_inside_binding,
        env,
    );

    if let Some(hit_id) = hit_id.as_deref() {
        if app_state.is_binding_enabled {
            move_arrow_above_bindable(elements, arrow_id, hit_id, env);
        }
    }
}

/// `handleFocusPointPointerUp(linearElementEditor, scene)`
/// (`arrows/focus.ts`): after a focus point drag, removes the arrow from
/// the `boundElements` of a shape it was dragged off, and records it on the
/// shape it is now bound to. The caller then clears
/// `dragged_focus_point_binding` and `arrow_other_endpoint_initial_binding`.
///
/// DEVIATION: upstream asserts (`invariant`) a dragged focus point and the
/// arrow; we return without change.
pub fn handle_focus_point_pointer_up(
    elements: &mut [Element],
    arrow_id: &str,
    state: &FocusPointState,
    env: &mut dyn Env,
) {
    let Some(start_or_end) = state.dragged_focus_point_binding else {
        return;
    };
    let Some(arrow) = elements.iter().find(|e| e.id == arrow_id && !e.is_deleted) else {
        return;
    };

    // Clean up
    let bound_element_id = binding_at(arrow, start_or_end).map(|b| b.element_id.clone());
    let other_bound_element_id =
        binding_at(arrow, other(start_or_end)).map(|b| b.element_id.clone());
    let lists_arrow = |e: &Element| {
        e.bound_elements
            .as_ref()
            .is_some_and(|b| b.iter().any(|b| b.id == arrow_id))
    };
    if let Some(bound_element_id) = bound_element_id.as_deref() {
        let old_bound_element = elements.iter().position(|element| {
            !element.is_deleted
                && element.id != bound_element_id
                && other_bound_element_id.as_deref() != Some(element.id.as_str())
                && is_bindable_element(element, true)
                && lists_arrow(element)
        });
        if let Some(i) = old_bound_element {
            mutate_element(&mut elements[i], env, |e| {
                if let Some(b) = e.bound_elements.as_mut() {
                    b.retain(|b| b.id != arrow_id);
                }
            });
        }
    }

    // Record the new bound element
    let bound_element = bound_element_id
        .as_deref()
        .and_then(|id| elements.iter().position(|e| e.id == id && !e.is_deleted));
    if let Some(i) = bound_element {
        mutate_element(&mut elements[i], env, |e| {
            let mut list = e.bound_elements.take().unwrap_or_default();
            list.retain(|b| b.id != arrow_id);
            list.push(BoundElement {
                id: arrow_id.to_string(),
                kind: BoundElementType::Arrow,
            });
            e.bound_elements = Some(list);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::env::DeterministicEnv;
    use serde_json::json;

    const APP: FocusPointAppState = FocusPointAppState {
        is_binding_enabled: true,
        zoom: 1.0,
    };

    fn rect(id: &str, x: f64) -> Element {
        Element::from_json(json!({
            "id": id, "type": "rectangle", "x": x, "y": 0, "width": 100, "height": 100,
            "backgroundColor": "#ffffff", "fillStyle": "solid", "strokeWidth": 2,
            "boundElements": [{"id": "arrow", "type": "arrow"}],
        }))
        .unwrap()
    }

    /// An arrow from the right edge of `a` (0..100) to the left edge of `b`
    /// (300..400), both ends aimed at the centers.
    fn scene() -> Vec<Element> {
        let arrow = Element::from_json(json!({
            "id": "arrow", "type": "arrow", "x": 105, "y": 50, "width": 190, "height": 0,
            "points": [[0, 0], [190, 0]], "strokeWidth": 2,
            "startBinding": {"elementId": "a", "fixedPoint": [0.4, 0.5], "mode": "orbit"},
            "endBinding": {"elementId": "b", "fixedPoint": [0.4, 0.5], "mode": "orbit"},
        }))
        .unwrap();
        vec![rect("a", 0.0), rect("b", 300.0), arrow]
    }

    #[test]
    fn hover_and_pointer_down_find_the_focus_points() {
        let elements = scene();
        let map = ElementsMap::non_deleted(&elements);
        let arrow = &elements[2];
        assert_eq!(
            handle_focus_point_hover(arrow, 42.0, 51.0, map, APP),
            Some(StartOrEnd::Start)
        );
        assert_eq!(
            handle_focus_point_hover(arrow, 340.0, 50.0, map, APP),
            Some(StartOrEnd::End)
        );
        assert_eq!(handle_focus_point_hover(arrow, 200.0, 50.0, map, APP), None);

        let down = handle_focus_point_pointer_down(arrow, [338.0, 53.0], map, APP);
        assert_eq!(down.hit_focus_point, Some(StartOrEnd::End));
        assert_eq!(down.pointer_offset[0], -2.0);
        assert_eq!(
            down.arrow_other_endpoint_initial_binding
                .map(|b| b.element_id),
            Some("a".to_string())
        );
        assert_eq!(
            handle_focus_point_pointer_down(arrow, [200.0, 50.0], map, APP),
            FocusPointPointerDown::default()
        );
    }

    #[test]
    fn not_visible_with_binding_disabled_or_on_its_arrow_point() {
        let elements = scene();
        let map = ElementsMap::non_deleted(&elements);
        let arrow = &elements[2];
        let (focus, b) = get_focus_point(arrow, StartOrEnd::End, map).unwrap();
        assert_eq!(focus[0], 340.0);
        assert!(is_focus_point_visible(
            focus,
            arrow,
            b,
            map,
            APP,
            StartOrEnd::End,
            false
        ));
        let disabled = FocusPointAppState {
            is_binding_enabled: false,
            ..APP
        };
        assert!(!is_focus_point_visible(
            focus,
            arrow,
            b,
            map,
            disabled,
            StartOrEnd::End,
            false
        ));
        // a focus point on its arrow point is hidden
        assert!(!is_focus_point_visible(
            [295.0, 50.0],
            arrow,
            b,
            map,
            APP,
            StartOrEnd::End,
            false
        ));
    }

    #[test]
    fn dragging_moves_the_focus_point_within_the_shape() {
        let mut elements = scene();
        let mut env = DeterministicEnv::new(1);
        let state = FocusPointState {
            hovered_focus_point_binding: Some(StartOrEnd::End),
            dragged_focus_point_binding: Some(StartOrEnd::End),
            pointer_offset: [0.0, 0.0],
            arrow_other_endpoint_initial_binding: binding_at(&elements[2], StartOrEnd::Start)
                .cloned(),
        };
        handle_focus_point_drag(
            &mut elements,
            "arrow",
            &state,
            [340.0, 25.0],
            APP,
            None,
            false,
            &mut env,
        );
        let end = binding_at(&elements[2], StartOrEnd::End).unwrap();
        assert_eq!(end.element_id, "b");
        assert_eq!(end.mode, BindMode::Orbit);
        assert_eq!(end.fixed_point, [0.4, 0.25]);
        handle_focus_point_pointer_up(&mut elements, "arrow", &state, &mut env);
        assert!(elements[1]
            .bound_elements
            .as_ref()
            .unwrap()
            .iter()
            .any(|b| b.id == "arrow"));
    }

    #[test]
    fn dragging_off_the_shapes_unbinds_the_end() {
        let mut elements = scene();
        let mut env = DeterministicEnv::new(1);
        let state = FocusPointState {
            hovered_focus_point_binding: Some(StartOrEnd::End),
            dragged_focus_point_binding: Some(StartOrEnd::End),
            ..Default::default()
        };
        handle_focus_point_drag(
            &mut elements,
            "arrow",
            &state,
            [200.0, 300.0],
            APP,
            None,
            false,
            &mut env,
        );
        let arrow = &elements[2];
        assert!(binding_at(arrow, StartOrEnd::End).is_none());
        let end = get_point_at_index_global_coordinates(arrow, -1, ElementsMap::new(&elements));
        assert_eq!(end, [200.0, 300.0]);
        assert!(!elements[1]
            .bound_elements
            .as_ref()
            .is_some_and(|b| b.iter().any(|b| b.id == "arrow")));
    }
}
