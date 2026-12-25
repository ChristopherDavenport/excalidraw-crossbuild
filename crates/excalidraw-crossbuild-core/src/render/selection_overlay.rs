//! What the interactive canvas draws for the local selection: the selection
//! borders of elements and groups and the transform handles. Port of the
//! "Paint selected elements" part of `renderInteractiveScene`
//! (`packages/excalidraw/renderer/interactiveScene.ts`) with
//! `renderSelectionBorder` and `renderTransformHandles`, as data a native
//! renderer draws on top of the display list.
//!
//! [`get_line_editor_overlay`] ports `renderLinearPointHandles` and the
//! point highlights (`renderLinearElementPointHighlight`,
//! `renderElbowArrowMidPointHighlight`).
//!
//! Not ported: remote collaborators' selections, the focus point
//! indicators of bound arrows, crop handles, the active-embeddable border, binding and frame
//! highlights, snapping guides and the selection box (the app draws the
//! box from the gesture).

use std::collections::BTreeSet;

use crate::actions::groups::{
    get_elements_in_group, get_selected_group_ids, is_selected_via_group,
};
use crate::actions::selection::{get_selected_elements, SelectedElementsOpts};
use crate::actions::ElementsState;
use crate::geometry::bounds::{
    get_common_bounds, get_common_bounds_of, get_element_absolute_coords,
};
use crate::geometry::linear_element_editor::{
    get_editor_mid_points, get_point_at_index_global_coordinates, get_points_global_coordinates,
    is_segment_too_short, POINT_HANDLE_SIZE,
};
use crate::geometry::math::point::points_equal;
use crate::geometry::transform_handles::{
    get_omit_sides_for_editor_interface, get_transform_handles, get_transform_handles_from_coords,
    has_bounding_box, EditorInterface, PointerType, SelectedLinearElement, TransformHandle,
    TransformHandles, DEFAULT_TRANSFORM_HANDLE_SPACING,
};
use crate::geometry::type_checks::{
    is_elbow_arrow, is_frame_like_element, is_image_element, is_line_element, is_linear_element,
    ElementsMap,
};
use crate::model::{Element, ElementData, Point};
use crate::transform::TransformHandleType;

/// The state the overlay depends on beyond the selection.
#[derive(Clone, Copy, Debug)]
pub struct SelectionOverlayConfig {
    /// `appState.zoom.value`.
    pub zoom: f64,
    pub editor_interface: EditorInterface,
    /// The pointer type handles are sized for. Upstream draws them for
    /// `Mouse` (it doesn't know the pointer type when rendering) but hit
    /// tests them with the real one.
    pub pointer_type: PointerType,
    /// `appState.viewModeEnabled`: no handles.
    pub view_mode: bool,
    /// `appState.isRotating`: no handles on a multi-selection.
    pub is_rotating: bool,
}

impl Default for SelectionOverlayConfig {
    fn default() -> Self {
        Self {
            zoom: 1.0,
            editor_interface: EditorInterface::default(),
            pointer_type: PointerType::Mouse,
            view_mode: false,
            is_rotating: false,
        }
    }
}

/// What a selection border outlines.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectionBorderKind {
    /// A selected element (not selected through its group).
    Element,
    /// A selected group, or the group being edited.
    Group,
}

/// `ElementSelectionBorder`: a rectangle `(x1, y1)-(x2, y2)` grown by
/// `padding` on each side, rotated by `angle` about `(cx, cy)`.
#[derive(Clone, Debug, PartialEq)]
pub struct SelectionBorder {
    pub kind: SelectionBorderKind,
    /// The element, or the group, outlined.
    pub id: String,
    pub x1: f64,
    pub y1: f64,
    pub x2: f64,
    pub y2: f64,
    pub cx: f64,
    pub cy: f64,
    pub angle: f64,
    /// Scene units (`padding / zoom` upstream).
    pub padding: f64,
    /// Dashed: groups and locked elements. Upstream's dash is
    /// `[8 / zoom, 4 / zoom]`.
    pub dashed: bool,
    /// Drawn in the locked color (`#ced4da`) rather than the selection
    /// color.
    pub locked: bool,
}

/// The dashed box around a multi-selection: `(x1, y1)-(x2, y2)` grown by
/// `padding`, unrotated. Upstream's dash is `[2 / zoom]`, its line `1 /
/// zoom`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MultiSelectionBox {
    pub x1: f64,
    pub y1: f64,
    pub x2: f64,
    pub y2: f64,
    pub padding: f64,
}

/// The selection as the interactive canvas draws it, in scene coordinates.
/// Upstream strokes borders `1 / zoom` wide.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SelectionOverlay {
    /// In paint order.
    pub borders: Vec<SelectionBorder>,
    pub multi_selection_box: Option<MultiSelectionBox>,
    /// Transform handles in upstream's order, each `[x, y, width, height]`
    /// before rotation: `renderTransformHandles` rotates each handle by
    /// `handles_angle` about its own center, and draws the rotation handle
    /// as a circle and the others as rounded squares.
    pub handles: Vec<(TransformHandleType, TransformHandle)>,
    pub handles_angle: f64,
}

/// The "Paint selected elements" part of `renderInteractiveScene`, for the
/// selected elements of `state` (`scene.getSelectedElements(appState)`).
///
/// `editing_text` is `isTextElement(appState.editingTextElement)` and
/// `cropping` is `!!appState.croppingElementId`: both hide a lone element's
/// handles.
pub fn get_selection_overlay(
    elements: &[Element],
    state: &ElementsState,
    config: &SelectionOverlayConfig,
    editing_text: bool,
    cropping: bool,
) -> SelectionOverlay {
    let mut overlay = SelectionOverlay::default();
    let elements_map = ElementsMap::non_deleted(elements);
    let selected: Vec<&Element> = get_selected_elements(
        elements,
        &state.selected_element_ids,
        SelectedElementsOpts::default(),
    )
    .into_iter()
    .map(|i| &elements[i])
    .collect();
    let zoom = config.zoom;

    // DEVIATION: `multiElement` and `newElement` are not part of the
    // state: the app draws the element being drawn without an overlay
    if state
        .selected_linear_element
        .as_ref()
        .is_some_and(|l| l.is_editing)
    {
        return overlay;
    }
    let linear = state
        .selected_linear_element
        .as_ref()
        .map(|l| SelectedLinearElement {
            is_editing: l.is_editing,
            is_dragging: l.is_dragging,
            hover_point_index: l.hover_point_index as i64,
        });
    let show_bounding_box = has_bounding_box(&selected, linear.as_ref(), &config.editor_interface);
    let is_single_linear_element_selected = selected.len() == 1 && is_linear_element(selected[0]);

    if show_bounding_box {
        let locally_selected: BTreeSet<&str> = selected.iter().map(|e| e.id.as_str()).collect();
        // DEVIATION: the renderer iterates the elements visible in the
        // viewport; here all non-deleted ones, in scene order
        for element in elements_map.values() {
            // Elbow arrow elements cannot be selected when bound on either end
            if is_single_linear_element_selected
                && is_elbow_arrow(element)
                && element
                    .linear()
                    .is_some_and(|l| l.start_binding.is_some() || l.end_binding.is_some())
            {
                continue;
            }
            if !locally_selected.contains(element.id.as_str())
                || is_selected_via_group(state, element)
            {
                continue;
            }
            let [x1, y1, x2, y2, cx, cy] = get_element_absolute_coords(element, elements_map, true);
            let padding = if is_image_element(element) {
                0.0
            } else {
                DEFAULT_TRANSFORM_HANDLE_SPACING * 2.0
            };
            overlay.borders.push(SelectionBorder {
                kind: SelectionBorderKind::Element,
                id: element.id.clone(),
                x1,
                y1,
                x2,
                y2,
                cx,
                cy,
                angle: element.angle,
                padding: padding / zoom,
                dashed: element.locked,
                locked: element.locked,
            });
        }

        let mut add_selection_for_group_id = |group_id: &str| {
            let group_elements: Vec<Element> = get_elements_in_group(elements, group_id)
                .into_iter()
                .filter(|e| !e.is_deleted)
                .cloned()
                .collect();
            let [x1, y1, x2, y2] = get_common_bounds(&group_elements, None);
            overlay.borders.push(SelectionBorder {
                kind: SelectionBorderKind::Group,
                id: group_id.to_owned(),
                x1,
                y1,
                x2,
                y2,
                cx: x1 + (x2 - x1) / 2.0,
                cy: y1 + (y2 - y1) / 2.0,
                angle: 0.0,
                padding: DEFAULT_TRANSFORM_HANDLE_SPACING * 2.0 / zoom,
                dashed: true,
                locked: group_elements.iter().any(|e| e.locked),
            });
        };
        for group_id in get_selected_group_ids(state) {
            add_selection_for_group_id(&group_id);
        }
        if let Some(editing_group_id) = state.editing_group_id() {
            add_selection_for_group_id(editing_group_id);
        }
    }

    let omit_sides = get_omit_sides_for_editor_interface(&config.editor_interface);
    if selected.len() == 1 {
        let element = selected[0];
        if !config.view_mode && show_bounding_box && !editing_text && !cropping {
            let handles = get_transform_handles(
                element,
                zoom,
                elements_map,
                config.pointer_type,
                &omit_sides,
            );
            overlay.handles = collect(&handles);
            overlay.handles_angle = element.angle;
        }
    } else if selected.len() > 1 && !config.is_rotating && !selected.iter().any(|e| e.locked) {
        let padding = DEFAULT_TRANSFORM_HANDLE_SPACING * 2.0 / zoom;
        let [x1, y1, x2, y2] = get_common_bounds_of(selected.iter().copied(), elements_map);
        overlay.multi_selection_box = Some(MultiSelectionBox {
            x1,
            y1,
            x2,
            y2,
            padding,
        });
        let is_frame_selected = selected.iter().any(|e| is_frame_like_element(e));
        let mut omit = omit_sides;
        if is_frame_selected {
            omit.rotation = true;
        }
        let handles = get_transform_handles_from_coords(
            [x1, y1, x2, y2, (x1 + x2) / 2.0, (y1 + y2) / 2.0],
            0.0,
            zoom,
            config.pointer_type,
            &omit,
            4.0,
            DEFAULT_TRANSFORM_HANDLE_SPACING,
        );
        overlay.handles = collect(&handles);
    }
    overlay
}

fn collect(handles: &TransformHandles) -> Vec<(TransformHandleType, TransformHandle)> {
    handles.iter().collect()
}

/// A point handle of the line editor, in scene coordinates
/// (`renderSingleLinearPoint`). Upstream strokes it `1 / zoom` wide in
/// `#5e5ad8` and fills it `rgba(255, 255, 255, 0.9)`, or
/// `rgba(134, 131, 226, 0.9)` when selected, or
/// `rgba(177, 151, 252, 0.7)` (and does not stroke it) for a midpoint.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LinePointHandle {
    pub x: f64,
    pub y: f64,
    /// Already divided by the zoom.
    pub radius: f64,
    pub selected: bool,
    /// A segment's midpoint (`isPhantomPoint`), which a drag turns into a
    /// point (or, on an elbow arrow, moves the segment).
    pub midpoint: bool,
    /// The point lies on the one before it (`isOverlappingPoint`): drawn
    /// larger, and filled only when selected.
    pub overlapping: bool,
}

/// What the interactive canvas draws for the line editor
/// (`appState.selectedLinearElement`), in scene coordinates.
#[derive(Clone, Debug, PartialEq)]
pub struct LineEditorOverlay {
    pub element_id: String,
    /// In paint order; empty when the handles are not drawn (a locked
    /// line, or one selected with other elements).
    pub handles: Vec<LinePointHandle>,
    /// The hovered point or elbow arrow segment, highlighted with a disc
    /// of radius [`POINT_HANDLE_SIZE`]` / zoom` in
    /// `rgba(105, 101, 219, 0.4)` (`highlightPoint`).
    pub highlight: Option<Point>,
}

/// The line editor's part of `renderInteractiveScene`: the point handles
/// (`renderLinearPointHandles`) of the edited line, or of a lone selected
/// line or arrow outside the editor, and the hover highlight.
pub fn get_line_editor_overlay(
    elements: &[Element],
    state: &ElementsState,
    zoom: f64,
) -> Option<LineEditorOverlay> {
    let linear = state.selected_linear_element.as_ref()?;
    let elements_map = ElementsMap::non_deleted(elements);
    let element = elements_map.get(linear.element_id.as_str())?;
    let selected = get_selected_elements(
        elements,
        &state.selected_element_ids,
        SelectedElementsOpts::default(),
    );
    let draws_handles = if linear.is_editing {
        true
    } else {
        // "render selected linear element points"
        matches!(selected[..], [only] if elements[only].id == element.id)
            && is_linear_element(element)
            && !element.locked
    };
    let handles = if draws_handles {
        linear_point_handles(element, linear, elements_map, zoom)
    } else {
        Vec::new()
    };

    // Arrows have a different highlight behavior when they are the only
    // selected element
    let mut highlight = None;
    if !linear.is_dragging {
        if let Some(coords) = linear.segment_mid_point_hovered_coords {
            highlight = Some(coords);
        } else {
            let last = element.points().map_or(0, <[Point]>::len) as isize - 1;
            let hovered = linear.hover_point_index;
            let highlighted = if is_elbow_arrow(element) {
                hovered == 0 || hovered == last
            } else {
                hovered >= 0
            };
            let selected_hovered = linear.is_editing
                && usize::try_from(hovered).is_ok_and(|h| {
                    linear
                        .selected_points_indices
                        .as_ref()
                        .is_some_and(|s| s.contains(&h))
                });
            if highlighted && !selected_hovered {
                highlight = Some(get_point_at_index_global_coordinates(
                    element,
                    hovered,
                    elements_map,
                ));
            }
        }
    }
    Some(LineEditorOverlay {
        element_id: element.id.clone(),
        handles,
        highlight,
    })
}

/// `renderLinearPointHandles(context, appState, element, elementsMap)`.
fn linear_point_handles(
    element: &Element,
    linear: &crate::geometry::linear_element_editor::LinearElementEditor,
    elements_map: ElementsMap<'_>,
    zoom: f64,
) -> Vec<LinePointHandle> {
    let points = get_points_global_coordinates(element, elements_map);
    let radius = if linear.is_editing {
        POINT_HANDLE_SIZE
    } else {
        POINT_HANDLE_SIZE / 2.0
    };
    let elbow = is_elbow_arrow(element);
    let line = is_line_element(element);
    let polygon = matches!(element.data, ElementData::Line { polygon: true, .. });
    let is_selected = |i: usize| {
        linear.is_editing
            && linear
                .selected_points_indices
                .as_ref()
                .is_some_and(|s| s.contains(&i))
    };
    let single = |point: Point, radius: f64, selected: bool, midpoint: bool, overlapping: bool| {
        let scale = if overlapping {
            if linear.is_editing {
                1.5
            } else {
                2.0
            }
        } else {
            1.0
        };
        LinePointHandle {
            x: point[0],
            y: point[1],
            radius: radius * scale / zoom,
            selected,
            midpoint,
            overlapping,
        }
    };

    let mut handles = Vec::new();
    let last = points.len().saturating_sub(1);
    for (idx, &point) in points.iter().enumerate() {
        if elbow && idx != 0 && idx != last {
            continue;
        }
        let overlapping = idx > 0
            && (idx != last || !line || !polygon)
            && points_equal(
                point,
                if idx == last {
                    points[0]
                } else {
                    points[idx - 1]
                },
                2.0 / zoom,
            );
        // a polygon's last point lies on its first: highlight both
        let selected = is_selected(idx) || (line && polygon && idx == last && is_selected(0));
        handles.push(single(point, radius, selected, false, overlapping));
    }

    // segment midpoints
    if elbow {
        let fixed: Vec<i64> = element
            .arrow()
            .and_then(|a| a.fixed_segments.as_option())
            .map(|segs| segs.iter().map(|s| s.index).collect())
            .unwrap_or_default();
        for idx in 0..last {
            if !is_segment_too_short(
                element,
                points[idx + 1],
                points[idx],
                idx,
                zoom,
                elements_map,
            ) {
                let p = points[idx];
                let q = points[idx + 1];
                let midpoint = !fixed.contains(&(idx as i64 + 1));
                handles.push(single(
                    [(p[0] + q[0]) / 2.0, (p[1] + q[1]) / 2.0],
                    POINT_HANDLE_SIZE / 2.0,
                    false,
                    midpoint,
                    false,
                ));
            }
        }
    } else if linear.is_editing || points.len() == 2 {
        for midpoint in get_editor_mid_points(element, elements_map, linear.is_editing, zoom)
            .into_iter()
            .flatten()
        {
            handles.push(single(
                midpoint,
                POINT_HANDLE_SIZE / 2.0,
                false,
                true,
                false,
            ));
        }
    }
    handles
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::actions::ElementsState;
    use serde_json::json;

    fn rect(id: &str, x: f64, groups: &[&str]) -> Element {
        Element::from_json(json!({
            "id": id, "type": "rectangle", "x": x, "y": 0, "width": 100, "height": 50,
            "angle": 0, "strokeWidth": 2, "groupIds": groups, "locked": false,
        }))
        .expect("element")
    }

    #[test]
    fn lone_element_border_and_handles() {
        let elements = vec![rect("A", 0.0, &[])];
        let overlay = get_selection_overlay(
            &elements,
            &ElementsState::with_selected(["A"]),
            &SelectionOverlayConfig::default(),
            false,
            false,
        );
        assert_eq!(overlay.borders.len(), 1);
        let b = &overlay.borders[0];
        assert_eq!(
            (b.x1, b.y1, b.x2, b.y2, b.padding),
            (0.0, 0.0, 100.0, 50.0, 4.0)
        );
        assert!(!b.dashed);
        assert!(overlay.multi_selection_box.is_none());
        // corners, rotation and (desktop) no side handles
        let kinds: Vec<&str> = overlay.handles.iter().map(|(t, _)| t.as_str()).collect();
        assert_eq!(kinds, ["nw", "ne", "sw", "se", "rotation"]);
        assert!(get_selection_overlay(
            &elements,
            &ElementsState::with_selected(["A"]),
            &SelectionOverlayConfig::default(),
            true,
            false,
        )
        .handles
        .is_empty());
    }

    #[test]
    fn group_border_replaces_element_borders() {
        let elements = vec![
            rect("A", 0.0, &["g"]),
            rect("B", 200.0, &["g"]),
            rect("C", 400.0, &[]),
        ];
        let mut state = ElementsState::with_selected(["A", "B", "C"]);
        state.selected_group_ids.insert("g".into(), true);
        let overlay = get_selection_overlay(
            &elements,
            &state,
            &SelectionOverlayConfig {
                zoom: 2.0,
                ..SelectionOverlayConfig::default()
            },
            false,
            false,
        );
        let borders: Vec<(SelectionBorderKind, &str)> = overlay
            .borders
            .iter()
            .map(|b| (b.kind, b.id.as_str()))
            .collect();
        assert_eq!(
            borders,
            [
                (SelectionBorderKind::Element, "C"),
                (SelectionBorderKind::Group, "g")
            ]
        );
        let g = &overlay.borders[1];
        assert_eq!((g.x1, g.x2, g.padding, g.dashed), (0.0, 300.0, 2.0, true));
        let multi = overlay.multi_selection_box.expect("multi-selection box");
        assert_eq!((multi.x1, multi.x2, multi.padding), (0.0, 500.0, 2.0));
        assert!(overlay
            .handles
            .iter()
            .any(|(t, _)| t.as_str() == "rotation"));
    }
}

/// A focus point handle of a bound arrow's end, in scene coordinates
/// (`renderFocusPointIndicator` in `interactiveScene.ts`). Upstream draws a
/// line from the arrow's end (`arrow_x`, `arrow_y`) to the focus point
/// (`x`, `y`), `1 / zoom` wide and dashed `[4 / zoom, 4 / zoom]`, then a
/// circle at the focus point stroked `1 / zoom` wide, both in
/// `rgba(134, 131, 226, 0.6)`, the circle filled
/// `rgba(134, 131, 226, 0.9)` when hovered, `rgba(255, 255, 255, 0.9)`
/// otherwise (themed with `getThemedColor`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FocusPointHandle {
    pub x: f64,
    pub y: f64,
    pub arrow_x: f64,
    pub arrow_y: f64,
    /// `hoveredFocusPointBinding` is this end.
    pub hovered: bool,
    /// Hovered and not being dragged: upstream first highlights the focus
    /// point as a hovered point handle (`highlightPoint`, a disc of radius
    /// [`POINT_HANDLE_SIZE`]` / zoom` in `rgba(105, 101, 219, 0.4)`).
    pub highlighted: bool,
    /// `FOCUS_POINT_SIZE / 1.5 / zoom`.
    pub radius: f64,
}

/// The focus point handles of the line editor's arrow
/// (`renderFocusPointIndicator` for `"start"` then `"end"`): for each end
/// bound to a bindable element whose focus point is visible
/// ([`is_focus_point_visible`]), unless that end's point is selected and
/// being dragged. `is_binding_enabled` is `isBindingEnabled(appState)`.
pub fn get_focus_point_handles(
    elements: &[Element],
    state: &ElementsState,
    zoom: f64,
    is_binding_enabled: bool,
) -> Vec<FocusPointHandle> {
    use crate::geometry::binding::{StartOrEnd, FOCUS_POINT_SIZE};
    use crate::geometry::focus::{get_focus_point, is_focus_point_visible, FocusPointAppState};

    let Some(linear) = state.selected_linear_element.as_ref() else {
        return Vec::new();
    };
    let elements_map = ElementsMap::non_deleted(elements);
    let Some(arrow) = elements_map.get(linear.element_id.as_str()) else {
        return Vec::new();
    };
    if !matches!(arrow.data, ElementData::Arrow(_)) {
        return Vec::new();
    }
    let app_state = FocusPointAppState {
        is_binding_enabled,
        zoom,
    };
    let last = arrow.points().map_or(0, <[Point]>::len).saturating_sub(1);
    let mut handles = Vec::new();
    for start_or_end in [StartOrEnd::Start, StartOrEnd::End] {
        let Some((focus_point, bindable_element)) =
            get_focus_point(arrow, start_or_end, elements_map)
        else {
            continue;
        };
        if !is_focus_point_visible(
            focus_point,
            arrow,
            bindable_element,
            elements_map,
            app_state,
            start_or_end,
            false,
        ) {
            continue;
        }
        let point_index = match start_or_end {
            StartOrEnd::Start => 0,
            StartOrEnd::End => last,
        };
        let point_selected = linear
            .selected_points_indices
            .as_ref()
            .is_some_and(|s| s.contains(&point_index));
        if point_selected && linear.is_dragging {
            continue;
        }
        let hovered = linear.focus.hovered_focus_point_binding == Some(start_or_end);
        let [arrow_x, arrow_y] =
            get_point_at_index_global_coordinates(arrow, point_index as isize, elements_map);
        handles.push(FocusPointHandle {
            x: focus_point[0],
            y: focus_point[1],
            arrow_x,
            arrow_y,
            hovered,
            highlighted: hovered && linear.focus.dragged_focus_point_binding.is_none(),
            radius: FOCUS_POINT_SIZE / 1.5 / zoom,
        });
    }
    handles
}
