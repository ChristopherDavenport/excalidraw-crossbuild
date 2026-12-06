//! What the interactive canvas draws for the local selection: the selection
//! borders of elements and groups and the transform handles. Port of the
//! "Paint selected elements" part of `renderInteractiveScene`
//! (`packages/excalidraw/renderer/interactiveScene.ts`) with
//! `renderSelectionBorder` and `renderTransformHandles`, as data a native
//! renderer draws on top of the display list.
//!
//! Not ported: remote collaborators' selections, the line editor's point
//! handles, crop handles, the active-embeddable border, binding and frame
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
use crate::geometry::transform_handles::{
    get_omit_sides_for_editor_interface, get_transform_handles, get_transform_handles_from_coords,
    has_bounding_box, EditorInterface, PointerType, TransformHandle, TransformHandles,
    DEFAULT_TRANSFORM_HANDLE_SPACING,
};
use crate::geometry::type_checks::{
    is_elbow_arrow, is_frame_like_element, is_image_element, is_linear_element, ElementsMap,
};
use crate::model::Element;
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

    // DEVIATION: the line editor isn't modeled, so `multiElement`,
    // `newElement` and `selectedLinearElement.isEditing` are never set
    let show_bounding_box = has_bounding_box(&selected, None, &config.editor_interface);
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
