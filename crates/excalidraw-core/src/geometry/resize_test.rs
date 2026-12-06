//! Which transform handle is under a point: port of
//! `packages/element/src/resizeTest.ts`, and the editor's
//! `AppSelectionTool.getTransformHandleAt`
//! (`packages/excalidraw/components/App.selectionTool.ts`).
//!
//! `getResizeOffsetXY` and `getResizeArrowDirection` live in
//! `resizeElements.ts` upstream and are ported in [`crate::transform`]; they
//! are re-exported here.

use std::collections::BTreeSet;

use super::bounds::{get_common_bounds, get_element_absolute_coords, Bounds};
use super::math::{point_on_line_segment, point_rotate_rads, LineSegment, Point};
use super::transform_handles::{
    can_resize_from_sides, get_omit_sides_for_editor_interface, get_transform_handles,
    get_transform_handles_from_coords, EditorInterface, PointerType, SelectedLinearElement,
    TransformHandle, DEFAULT_TRANSFORM_HANDLE_SPACING, SIDE_RESIZING_THRESHOLD,
};
use super::type_checks::{is_elbow_arrow, is_image_element, is_linear_element, ElementsMap};
use crate::model::Element;
use crate::transform::{TransformHandleDirection, TransformHandleType};

pub use crate::transform::{
    get_resize_offset_xy, resize::get_resize_arrow_direction_is_end as get_resize_arrow_direction,
};

/// `isInsideTransformHandle(transformHandle, x, y)` (`resizeTest.ts`).
fn is_inside_transform_handle(transform_handle: &TransformHandle, x: f64, y: f64) -> bool {
    x >= transform_handle[0]
        && x <= transform_handle[0] + transform_handle[2]
        && y >= transform_handle[1]
        && y <= transform_handle[1] + transform_handle[3]
}

/// The appState fields `resizeTest` reads (`Pick<ElementsState,
/// "selectedElementIds" | "croppingElementId">`).
#[derive(Clone, Copy, Debug)]
pub struct ResizeTestState<'a> {
    pub selected_element_ids: &'a BTreeSet<String>,
    pub cropping_element_id: Option<&'a str>,
}

/// `getSelectionBorders([x1, y1], [x2, y2], center, angle)`
/// (`resizeTest.ts`): the four sides of the rotated box, in upstream's
/// order `n`, `e`, `s`, `w`.
fn get_selection_borders(
    [x1, y1]: Point,
    [x2, y2]: Point,
    center: Point,
    angle: f64,
) -> [(TransformHandleDirection, LineSegment); 4] {
    use TransformHandleDirection as D;
    let top_left = point_rotate_rads([x1, y1], center, angle);
    let top_right = point_rotate_rads([x2, y1], center, angle);
    let bottom_left = point_rotate_rads([x1, y2], center, angle);
    let bottom_right = point_rotate_rads([x2, y2], center, angle);
    [
        (D::N, [top_left, top_right]),
        (D::E, [top_right, bottom_right]),
        (D::S, [bottom_right, bottom_left]),
        (D::W, [bottom_left, top_left]),
    ]
}

/// `resizeTest(element, elementsMap, appState, x, y, zoom, pointerType,
/// editorInterface)` (`resizeTest.ts`): the handle of a selected element at
/// the scene point `(x, y)`, or the side of its box within
/// [`SIDE_RESIZING_THRESHOLD`] screen pixels where sides can be grabbed.
/// `None` for an element that is not selected.
#[allow(clippy::too_many_arguments)]
pub fn resize_test(
    element: &Element,
    elements_map: ElementsMap<'_>,
    app_state: &ResizeTestState<'_>,
    x: f64,
    y: f64,
    zoom: f64,
    pointer_type: PointerType,
    editor_interface: &EditorInterface,
) -> Option<TransformHandleType> {
    if !app_state.selected_element_ids.contains(&element.id) {
        return None;
    }

    let transform_handles = get_transform_handles(
        element,
        zoom,
        elements_map,
        pointer_type,
        &get_omit_sides_for_editor_interface(editor_interface),
    );

    if let Some(rotation_transform_handle) = transform_handles.rotation {
        // (the crop editor has none, nor draws it)
        if app_state.cropping_element_id.is_none()
            && is_inside_transform_handle(&rotation_transform_handle, x, y)
        {
            return Some(TransformHandleType::Rotation);
        }
    }

    if let Some((handle_type, _)) = transform_handles
        .iter()
        .find(|(t, h)| *t != TransformHandleType::Rotation && is_inside_transform_handle(h, x, y))
    {
        return Some(handle_type);
    }

    if can_resize_from_sides(editor_interface) {
        let [x1, y1, x2, y2, cx, cy] = get_element_absolute_coords(element, elements_map, false);

        // do not resize from the sides for linear elements with only two points
        if !(is_linear_element(element) && element.points().map_or(0, <[_]>::len) <= 2) {
            let spacing = if is_image_element(element) {
                0.0
            } else {
                SIDE_RESIZING_THRESHOLD / zoom
            };
            let zoomed_side_resizing_threshold = SIDE_RESIZING_THRESHOLD / zoom;
            let sides = get_selection_borders(
                [x1 - spacing, y1 - spacing],
                [x2 + spacing, y2 + spacing],
                [cx, cy],
                element.angle,
            );

            for (dir, side) in sides {
                // test to see if x, y are on the line segment
                if point_on_line_segment([x, y], side, Some(zoomed_side_resizing_threshold)) {
                    return Some(TransformHandleType::Resize(dir));
                }
            }
        }
    }

    None
}

/// `getElementWithTransformHandleType(elements, appState, scenePointerX,
/// scenePointerY, zoom, pointerType, elementsMap, editorInterface)`
/// (`resizeTest.ts`): the first of `elements` with a handle (by
/// [`resize_test`]) at the point, and that handle.
#[allow(clippy::too_many_arguments)]
pub fn get_element_with_transform_handle_type<'a>(
    elements: impl IntoIterator<Item = &'a Element>,
    app_state: &ResizeTestState<'_>,
    scene_pointer_x: f64,
    scene_pointer_y: f64,
    zoom: f64,
    pointer_type: PointerType,
    elements_map: ElementsMap<'_>,
    editor_interface: &EditorInterface,
) -> Option<(&'a Element, TransformHandleType)> {
    elements.into_iter().find_map(|element| {
        resize_test(
            element,
            elements_map,
            app_state,
            scene_pointer_x,
            scene_pointer_y,
            zoom,
            pointer_type,
            editor_interface,
        )
        .map(|t| (element, t))
    })
}

/// `getTransformHandleTypeFromCoords([x1, y1, x2, y2], scenePointerX,
/// scenePointerY, zoom, pointerType, editorInterface)` (`resizeTest.ts`):
/// the handle of a multi-element selection with bounds `[x1, y1, x2, y2]`
/// at the point, or the side within [`SIDE_RESIZING_THRESHOLD`] screen
/// pixels where sides can be grabbed.
pub fn get_transform_handle_type_from_coords(
    [x1, y1, x2, y2]: Bounds,
    scene_pointer_x: f64,
    scene_pointer_y: f64,
    zoom: f64,
    pointer_type: PointerType,
    editor_interface: &EditorInterface,
) -> Option<TransformHandleType> {
    let transform_handles = get_transform_handles_from_coords(
        [x1, y1, x2, y2, (x1 + x2) / 2.0, (y1 + y2) / 2.0],
        0.0,
        zoom,
        pointer_type,
        &get_omit_sides_for_editor_interface(editor_interface),
        4.0,
        DEFAULT_TRANSFORM_HANDLE_SPACING,
    );

    if let Some((found, _)) = transform_handles
        .iter()
        .find(|(_, h)| is_inside_transform_handle(h, scene_pointer_x, scene_pointer_y))
    {
        return Some(found);
    }

    if can_resize_from_sides(editor_interface) {
        let cx = (x1 + x2) / 2.0;
        let cy = (y1 + y2) / 2.0;

        let spacing = SIDE_RESIZING_THRESHOLD / zoom;

        let sides = get_selection_borders(
            [x1 - spacing, y1 - spacing],
            [x2 + spacing, y2 + spacing],
            [cx, cy],
            0.0,
        );

        for (dir, side) in sides {
            // test to see if x, y are on the line segment
            if point_on_line_segment([scene_pointer_x, scene_pointer_y], side, Some(spacing)) {
                return Some(TransformHandleType::Resize(dir));
            }
        }
    }

    None
}

/// The editor state `getTransformHandleAt` reads, for a caller that keeps
/// it natively.
#[derive(Clone, Copy, Debug)]
pub struct TransformHandleAtState<'a> {
    /// `appState.selectedElementIds`.
    pub selected_element_ids: &'a BTreeSet<String>,
    /// `appState.zoom.value`.
    pub zoom: f64,
    /// `appState.openDialog?.name === "elementLinkSelector"`.
    pub element_link_selector_open: bool,
    /// `appState.selectedLinearElement`.
    pub selected_linear_element: Option<SelectedLinearElement>,
    /// `appState.editingTextElement?.id`.
    pub editing_text_element_id: Option<&'a str>,
    /// `appState.croppingElementId`.
    pub cropping_element_id: Option<&'a str>,
}

/// `AppSelectionTool.getTransformHandleAt(selectedElements, sceneX, sceneY,
/// pointerType)` (`App.selectionTool.ts`): the selection's transform handle
/// at the scene point, if any, with the id of its element for a lone
/// selected element.
///
/// `scene_elements` is the scene (its non-deleted elements are searched,
/// as upstream's `scene.getNonDeletedElements()`); `selected_elements` is
/// `scene.getSelectedElements(appState)`, or `[image]` in the crop editor.
///
/// A lone selected element has none while the line editor is open or one of
/// its line points is hovered, nor does an elbow arrow, a two-point line or
/// arrow, (on mobile devices) any line or arrow, or the text being edited.
/// The selection has none in the element link selector.
pub fn get_transform_handle_at<'a>(
    selected_elements: &[&Element],
    scene_elements: &'a [Element],
    scene_x: f64,
    scene_y: f64,
    pointer_type: PointerType,
    editor_interface: &EditorInterface,
    state: &TransformHandleAtState<'_>,
) -> Option<(Option<&'a str>, TransformHandleType)> {
    if state.element_link_selector_open {
        return None;
    }

    if let [element] = selected_elements {
        let selected_linear_element = state.selected_linear_element.as_ref();
        if selected_linear_element.is_some_and(|l| l.is_editing)
            || selected_linear_element.is_some_and(|l| l.hover_point_index != -1)
            || is_elbow_arrow(element)
            || state.editing_text_element_id == Some(element.id.as_str())
            // HACK: Disable transform handles for linear elements on mobile until a
            // better way of showing them is found
            || (is_linear_element(element)
                && (editor_interface.is_mobile_device
                    || element.points().map_or(0, <[_]>::len) == 2))
        {
            return None;
        }
        let elements_map = ElementsMap::non_deleted(scene_elements);
        return get_element_with_transform_handle_type(
            scene_elements.iter().filter(|e| !e.is_deleted),
            &ResizeTestState {
                selected_element_ids: state.selected_element_ids,
                cropping_element_id: state.cropping_element_id,
            },
            scene_x,
            scene_y,
            state.zoom,
            pointer_type,
            elements_map,
            editor_interface,
        )
        .map(|(element, t)| (Some(element.id.as_str()), t));
    }

    if selected_elements.len() > 1 {
        // `getCommonBounds(selectedElements)`: measured against a map of the
        // selected elements only
        let selected: Vec<Element> = selected_elements.iter().map(|&e| e.clone()).collect();
        return get_transform_handle_type_from_coords(
            get_common_bounds(&selected, None),
            scene_x,
            scene_y,
            state.zoom,
            pointer_type,
            editor_interface,
        )
        .map(|t| (None, t));
    }

    None
}
