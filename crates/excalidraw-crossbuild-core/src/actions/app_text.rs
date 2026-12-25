//! What a text edit is about: the text to edit, or the container to label,
//! or where a new text goes.
//!
//! Port of the queries of `AppText` (`packages/excalidraw/components/App.text.ts`):
//! `getTextBindableContainerAtPosition`, `getTextWysiwygSnappedToCenterPosition`,
//! `getSelectedTextElement`, `getTextElementAtPosition`,
//! `getTextCreationGridPoint`, and the target resolution of
//! `startTextEditing` ([`start_text_editing`]).
//!
//! The editor itself (`handleTextWysiwyg`) is the app's: these functions
//! only decide what it opens on.

use super::selection::{get_selected_elements, SelectedElementsOpts};
use super::ElementsState;
use crate::geometry::bounds::get_element_absolute_coords;
use crate::geometry::collision::{hit_element_itself, is_opaque_for_binding, HitTestArgs};
use crate::geometry::frame::{
    get_element_at_position, get_element_hit_threshold, is_clipped_by_frame_at,
    ElementAtPositionOptions, HitTestContext,
};
use crate::geometry::type_checks::{
    get_bound_text_element, is_arrow_element, is_frame_like_element, is_text_bindable_container,
    is_text_element, ElementsMap,
};
use crate::model::{Element, FontFamily};
use crate::rough::jsmath;
use crate::text::element::get_container_center;
use crate::text::font::get_line_height;
use crate::text::measurements::get_line_height_in_px;

/// `TEXT_TO_CENTER_SNAP_THRESHOLD` (`common/src/constants.ts`): a text
/// started this close to a container's center is its label.
pub const TEXT_TO_CENTER_SNAP_THRESHOLD: f64 = 30.0;

/// The hit test context as upstream's `this.state` gives it: the
/// selection of `state`.
// DUP(selection_tool::hit_test_context)
fn hit_test_context(ctx: &HitTestContext, state: &ElementsState) -> HitTestContext {
    HitTestContext {
        selected_element_ids: state.selected_element_ids.clone(),
        ..ctx.clone()
    }
}

/// `AppText.getTextWysiwygSnappedToCenterPosition(x, y, appState,
/// container)`: the container's center (`getContainerCenter`) if (x, y)
/// is within [`TEXT_TO_CENTER_SNAP_THRESHOLD`] of it, else `None`.
///
/// Upstream also returns the center in viewport coordinates, for the
/// editor; the scene point is all the callers here use.
pub fn get_text_wysiwyg_snapped_to_center_position(
    x: f64,
    y: f64,
    container: Option<&Element>,
    elements: &[Element],
) -> Option<(f64, f64)> {
    let container = container?;
    // (upstream starts from the box's center, for a `getContainerCenter`
    // that finds none; ours always does)
    let (element_center_x, element_center_y) = get_container_center(container, elements);
    let distance_to_center = jsmath::hypot(x - element_center_x, y - element_center_y);
    let is_snapped_to_center = distance_to_center < TEXT_TO_CENTER_SNAP_THRESHOLD;
    is_snapped_to_center.then_some((element_center_x, element_center_y))
}

/// `AppText.getTextBindableContainerAtPosition(x, y)`: position in
/// `elements` of the text container at a position: an arrow hit on its
/// path, any other container hit anywhere in its (unrotated) bounds.
/// Frames are skipped so a container inside one can be hit, and a frame's
/// children are only hit inside it, where they are drawn. Purely
/// positional: the selection plays no part.
///
/// Only what hides the rest ends the search (a filled element or an image,
/// or an arrow), so containers below a transparent one stay in reach. Of
/// the containers found, the innermost one centered on the position wins
/// (an arrow counting as innermost); failing that, the top-most.
pub fn get_text_bindable_container_at_position(
    elements: &[Element],
    x: f64,
    y: f64,
    ctx: &HitTestContext,
) -> Option<usize> {
    let elements_map = ElementsMap::non_deleted(elements);
    // top-most first, each with the area it is ranked by
    let mut hits: Vec<(usize, f64)> = Vec::new();
    // We need to do hit testing from front (end of the array) to back (beginning of the array)
    for (index, element) in elements.iter().enumerate().rev() {
        if element.is_deleted {
            continue;
        }
        // to allow binding to containers within frames,
        // ignore frames in hit testing
        if is_frame_like_element(element)
            || is_clipped_by_frame_at(x, y, element, elements_map, ctx)
        {
            continue;
        }
        let [x1, y1, x2, y2, ..] = get_element_absolute_coords(element, elements_map, false);
        let is_arrow = is_arrow_element(element);
        let hit = if is_arrow {
            // an arrow has no inside to hit
            hit_element_itself(HitTestArgs {
                point: [x, y],
                element,
                threshold: get_element_hit_threshold(element, ctx.zoom),
                elements_map,
                frame_name_bound: None,
                override_should_test_inside: false,
            })
        } else {
            x1 < x && x < x2 && y1 < y && y < y2
        };
        if !hit {
            continue;
        }
        if is_text_bindable_container(element, false) {
            let area = if is_arrow { 0.0 } else { (x2 - x1) * (y2 - y1) };
            hits.push((index, area));
        }
        if is_arrow || is_opaque_for_binding(element) {
            break;
        }
    }

    let innermost_centered = hits
        .iter()
        .filter(|&&(i, _)| {
            get_text_wysiwyg_snapped_to_center_position(x, y, Some(&elements[i]), elements)
                .is_some()
        })
        .fold(
            None,
            |innermost: Option<(usize, f64)>, &hit| match innermost {
                Some(innermost) if hit.1 >= innermost.1 => Some(innermost),
                _ => Some(hit),
            },
        );

    innermost_centered.or(hits.first().copied()).map(|(i, _)| i)
}

/// `AppText.getSelectedTextElement(container)`: with a single element
/// selected, that element if it is a text; else, given a container, the
/// selected element's bound text.
pub fn get_selected_text_element(
    elements: &[Element],
    state: &ElementsState,
    container: Option<&Element>,
) -> Option<usize> {
    let selected_elements = get_selected_elements(
        elements,
        &state.selected_element_ids,
        SelectedElementsOpts::default(),
    );
    let [selected_element] = selected_elements[..] else {
        return None;
    };
    let selected = &elements[selected_element];
    if is_text_element(selected) {
        return Some(selected_element);
    }
    container?;
    let text = get_bound_text_element(selected, ElementsMap::non_deleted(elements))?;
    elements.iter().position(|e| std::ptr::eq(e, text))
}

/// `AppText.getTextElementAtPosition(x, y)`: position in `elements` of the
/// text (bound texts included, locked ones not) a click at the point is
/// about (`getElementAtPosition`).
pub fn get_text_element_at_position(
    elements: &[Element],
    state: &ElementsState,
    x: f64,
    y: f64,
    ctx: &HitTestContext,
) -> Option<usize> {
    let ctx = hit_test_context(ctx, state);
    let element = get_element_at_position(
        elements,
        x,
        y,
        ElementAtPositionOptions {
            include_bound_text_element: true,
            ..Default::default()
        },
        &ctx,
    )?;
    let e = &elements[element];
    (is_text_element(e) && !e.is_deleted).then_some(element)
}

/// `AppText.getTextCreationGridPoint(x, y)`: the grid point at or above and
/// left of (x, y), when the grid is on (`grid_size`).
pub fn get_text_creation_grid_point(x: f64, y: f64, grid_size: Option<f64>) -> Option<(f64, f64)> {
    let effective_grid_size = grid_size?;
    let get_text_creation_grid_coordinate =
        |coordinate: f64| (coordinate / effective_grid_size).floor() * effective_grid_size;
    Some((
        get_text_creation_grid_coordinate(x),
        get_text_creation_grid_coordinate(y),
    ))
}

/// What [`start_text_editing`] opens the text editor on.
#[derive(Clone, Debug, PartialEq)]
pub struct TextEditingTarget {
    /// Position in `elements` of the existing text to edit
    /// (`existingTextElement`).
    pub text: Option<usize>,
    /// Without `text`: position in `elements` of the container the new
    /// text is its label of (`shouldBindToContainer`).
    pub container: Option<usize>,
    /// Without `text` or `container`: where the new free text goes, the
    /// `x`, `y` upstream gives `newTextElement` (before the text's
    /// alignment offsets them): the container's center when snapped to it,
    /// else the point, snapped down to the grid when the grid is on, or
    /// else moved up by half a line so that the first line centers on it.
    /// For a label, the container's center.
    pub x: f64,
    pub y: f64,
}

/// The editor state [`start_text_editing`] reads besides the scene and the
/// selection.
#[derive(Clone, Debug)]
pub struct TextEditingContext<'a> {
    /// `app.getEffectiveGridSize()`: the grid size when grid mode is on.
    pub grid_size: Option<f64>,
    /// `appState.currentItemFontSize`.
    pub font_size: f64,
    /// `appState.currentItemFontFamily`.
    pub font_family: &'a FontFamily,
    /// The hit-test state (zoom, frame clipping).
    pub hit_test: &'a HitTestContext,
}

/// The target resolution of `AppText.startTextEditing({sceneX, sceneY,
/// insertAtParentCenter, container})`, without `textElement`,
/// `arrowEndpoint` or `initialSelection`: the text to edit
/// (`existingTextElement`: a single selected text, the label of a selected
/// container or of an arrow `container`, else the text at the point), or
/// else the container a new text labels (when the point snaps to its
/// center and it has no label yet), or else where a new text goes.
///
/// DEVIATION: nothing is created or changed here, the app's text editor
/// does that once there is text. Upstream creates the (empty) text and
/// inserts it at once, and grows a new label's container to fit one line
/// (`getApproxMinLineWidth`, which needs a text measurer) before placing
/// the text at its center; here the label's binding grows it when it is
/// created, and the center is the container's as it is.
///
/// DEVIATION: a new free text placed at a container's center (snapped to a
/// container that already has a label, which isn't found at the point) is
/// centered there upstream (`textAlign: "center"`, `verticalAlign:
/// "middle"`); the target here only has its point.
pub fn start_text_editing(
    elements: &[Element],
    state: &ElementsState,
    scene_x: f64,
    scene_y: f64,
    insert_at_parent_center: bool,
    container: Option<usize>,
    ctx: &TextEditingContext<'_>,
) -> TextEditingTarget {
    let container_element = container.map(|c| &elements[c]);
    let mut should_bind_to_container = false;

    let parent_center_position = if insert_at_parent_center {
        get_text_wysiwyg_snapped_to_center_position(scene_x, scene_y, container_element, elements)
    } else {
        None
    };
    if let (Some(container), Some(_)) = (container_element, parent_center_position) {
        let bound_text_element_to_container =
            get_bound_text_element(container, ElementsMap::non_deleted(elements));
        if bound_text_element_to_container.is_none() {
            should_bind_to_container = true;
        }
    }
    let existing_text_element = get_selected_text_element(elements, state, container_element)
        .or_else(|| {
            let container = container_element.filter(|c| is_arrow_element(c))?;
            let text = get_bound_text_element(container, ElementsMap::non_deleted(elements))?;
            elements.iter().position(|e| std::ptr::eq(e, text))
        })
        .or_else(|| get_text_element_at_position(elements, state, scene_x, scene_y, ctx.hit_test));

    if let Some(text) = existing_text_element {
        return TextEditingTarget {
            text: Some(text),
            container: None,
            x: scene_x,
            y: scene_y,
        };
    }

    let (x, y) = if let Some((center_x, center_y)) = parent_center_position {
        (center_x, center_y)
    } else {
        match get_text_creation_grid_point(scene_x, scene_y, ctx.grid_size) {
            Some(point) => point,
            None => {
                let line_height = get_line_height(ctx.font_family);
                // Free text starts from a point cursor, so center the first line box on it.
                (
                    scene_x,
                    scene_y - get_line_height_in_px(ctx.font_size, line_height) / 2.0,
                )
            }
        }
    };
    TextEditingTarget {
        text: None,
        container: container.filter(|_| should_bind_to_container),
        x,
        y,
    }
}
