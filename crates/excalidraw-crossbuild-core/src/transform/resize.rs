//! Resizing. Port of the resize half of
//! `packages/element/src/resizeElements.ts`.
//!
//! Like upstream, a resize is computed from the elements as they were when
//! the gesture started (`original_elements`, upstream's
//! `pointerDownState.originalElements`) and applied to the live elements,
//! so repeated calls during one gesture don't accumulate error.
//!
//! Elbow arrows are routed again as their points are updated
//! ([`mutate_in_scene`]).

use std::collections::HashSet;

use crate::env::Env;
use crate::geometry::bounds::{
    get_common_bounding_box, get_element_bounds, get_resized_element_absolute_coords,
    rescale_points, BoundingBox,
};
use crate::geometry::linear_element_editor::get_bound_text_element_position;
use crate::geometry::math::{normalize_radians, point_center, point_rotate_rads, Point};
use crate::geometry::type_checks::{
    get_bound_text_element, get_bound_text_element_id, get_container_element, is_arrow_element,
    is_elbow_arrow, is_free_draw_element, is_linear_element, is_text_element, ElementsMap,
};
use crate::geometry::{unbind_binding_element, update_bound_elements, StartOrEnd};
use crate::model::{Binding, Element, ElementData, JsonMap};
use crate::rough::jsmath;
use crate::text::element::get_bound_text_max_width;
use crate::text::measurements::{
    get_approx_min_line_height, get_approx_min_line_width, get_min_text_element_width,
};
use crate::text::sticky_note::{get_sticky_note_min_size, MIN_FONT_SIZE, STICKY_NOTE_MIN_SIZE};
use crate::text::{
    get_font_string, handle_bind_text_resize, measure_text, wrap_text, TextMeasurer,
};
use serde_json::Value;

use super::js::{or, sign};
use super::sticky::{
    get_sticky_note_resize_intent, is_sticky_note, update_sticky_note_layout, StickyBindings,
};
use super::update::{binding_json, mutate, mutate_in_scene, points_json, Updates};
use super::{TransformHandleDirection, TransformOptions};

fn is_bound_to_container(element: &Element) -> bool {
    element.text().is_some_and(|t| t.container_id.is_some())
}

fn is_binding_element(element: &Element) -> bool {
    is_arrow_element(element)
}

fn font_string(element: &Element) -> String {
    let t = element.text().expect("text element");
    get_font_string(t.font_size, &t.font_family)
}

/// `rescalePointsInElement(element, width, height, normalizePoints)`
/// (`resizeElements.ts`): the points of a linear or freedraw element scaled
/// to `width` × `height`.
pub fn rescale_points_in_element(
    element: &Element,
    width: f64,
    height: f64,
    normalize_points: bool,
) -> Option<Vec<Point>> {
    if !(is_linear_element(element) || is_free_draw_element(element)) {
        return None;
    }
    let points = element.points().unwrap_or(&[]);
    Some(rescale_points(
        0,
        width,
        &rescale_points(1, height, points, normalize_points),
        normalize_points,
    ))
}

/// `measureFontSizeFromWidth(element, elementsMap, nextWidth)`
/// (`resizeElements.ts`): the font size that makes the text `next_width`
/// wide (for bound text: its container's text area), or `None` below
/// `MIN_FONT_SIZE`.
pub fn measure_font_size_from_width(
    element: &Element,
    elements_map: ElementsMap<'_>,
    next_width: f64,
) -> Option<f64> {
    let t = element.text()?;
    // We only use width to scale font on resize
    let mut width = element.width;
    if is_bound_to_container(element) {
        if let Some(container) = get_container_element(element, elements_map) {
            width = get_bound_text_max_width(container, Some(element));
        }
    }
    let next_font_size = t.font_size * (next_width / width);
    if next_font_size < MIN_FONT_SIZE {
        return None;
    }
    Some(next_font_size)
}

/// `ResizeAnchor` (`resizeElements.ts`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ResizeAnchor {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
    WestSide,
    NorthSide,
    EastSide,
    SouthSide,
    Center,
}

/// `getResizeAnchor(handleDirection, shouldMaintainAspectRatio,
/// shouldResizeFromCenter)` (`resizeElements.ts`).
fn get_resize_anchor(
    handle_direction: TransformHandleDirection,
    should_maintain_aspect_ratio: bool,
    should_resize_from_center: bool,
) -> ResizeAnchor {
    use TransformHandleDirection as D;
    if should_resize_from_center {
        return ResizeAnchor::Center;
    }
    if should_maintain_aspect_ratio {
        return match handle_direction {
            D::N => ResizeAnchor::SouthSide,
            D::E => ResizeAnchor::WestSide,
            D::S => ResizeAnchor::NorthSide,
            D::W => ResizeAnchor::EastSide,
            D::Ne => ResizeAnchor::BottomLeft,
            D::Nw => ResizeAnchor::BottomRight,
            D::Se => ResizeAnchor::TopLeft,
            D::Sw => ResizeAnchor::TopRight,
        };
    }
    match handle_direction {
        D::E | D::Se | D::S => ResizeAnchor::TopLeft,
        D::N | D::Nw | D::W => ResizeAnchor::BottomRight,
        D::Ne => ResizeAnchor::BottomLeft,
        D::Sw => ResizeAnchor::TopRight,
    }
}

/// `getResizedOrigin(prevOrigin, prevWidth, prevHeight, newWidth,
/// newHeight, angle, handleDirection, shouldMaintainAspectRatio,
/// shouldResizeFromCenter)` (`resizeElements.ts`): the new `x`/`y` that
/// keeps the anchor of the resize in place, rotation included.
#[allow(clippy::too_many_arguments)]
fn get_resized_origin(
    prev_origin: Point,
    prev_width: f64,
    prev_height: f64,
    new_width: f64,
    new_height: f64,
    angle: f64,
    handle_direction: TransformHandleDirection,
    should_maintain_aspect_ratio: bool,
    should_resize_from_center: bool,
) -> Point {
    let anchor = get_resize_anchor(
        handle_direction,
        should_maintain_aspect_ratio,
        should_resize_from_center,
    );
    let [x, y] = prev_origin;
    let cos = jsmath::cos(angle);
    let sin = jsmath::sin(angle);

    match anchor {
        ResizeAnchor::TopLeft => [
            x + (prev_width - new_width) / 2.0
                + ((new_width - prev_width) / 2.0) * cos
                + ((prev_height - new_height) / 2.0) * sin,
            y + (prev_height - new_height) / 2.0
                + ((new_width - prev_width) / 2.0) * sin
                + ((new_height - prev_height) / 2.0) * cos,
        ],
        ResizeAnchor::TopRight => [
            x + ((prev_width - new_width) / 2.0) * (cos + 1.0)
                + ((prev_height - new_height) / 2.0) * sin,
            y + (prev_height - new_height) / 2.0
                + ((prev_width - new_width) / 2.0) * sin
                + ((new_height - prev_height) / 2.0) * cos,
        ],
        ResizeAnchor::BottomLeft => [
            x + ((prev_width - new_width) / 2.0) * (1.0 - cos)
                + ((new_height - prev_height) / 2.0) * sin,
            y + ((prev_height - new_height) / 2.0) * (cos + 1.0)
                + ((new_width - prev_width) / 2.0) * sin,
        ],
        ResizeAnchor::BottomRight => [
            x + ((prev_width - new_width) / 2.0) * (cos + 1.0)
                + ((new_height - prev_height) / 2.0) * sin,
            y + ((prev_height - new_height) / 2.0) * (cos + 1.0)
                + ((prev_width - new_width) / 2.0) * sin,
        ],
        ResizeAnchor::Center => [
            x - (new_width - prev_width) / 2.0,
            y - (new_height - prev_height) / 2.0,
        ],
        ResizeAnchor::EastSide => [
            x + ((prev_width - new_width) / 2.0) * (cos + 1.0),
            y + ((prev_width - new_width) / 2.0) * sin + (prev_height - new_height) / 2.0,
        ],
        ResizeAnchor::WestSide => [
            x + ((prev_width - new_width) / 2.0) * (1.0 - cos),
            y + ((new_width - prev_width) / 2.0) * sin + (prev_height - new_height) / 2.0,
        ],
        ResizeAnchor::NorthSide => [
            x + (prev_width - new_width) / 2.0 + ((prev_height - new_height) / 2.0) * sin,
            y + ((new_height - prev_height) / 2.0) * (cos - 1.0),
        ],
        ResizeAnchor::SouthSide => [
            x + (prev_width - new_width) / 2.0 + ((new_height - prev_height) / 2.0) * sin,
            y + ((prev_height - new_height) / 2.0) * (cos + 1.0),
        ],
    }
}

/// `resizeSingleTextElement(origElement, element, scene,
/// transformHandleType, shouldResizeFromCenter, nextWidth, nextHeight)`
/// (`resizeElements.ts`): corners and the n/s sides scale the font; the e/w
/// sides change the wrap width (and turn `autoResize` off).
#[allow(clippy::too_many_arguments)]
pub fn resize_single_text_element(
    elements: &mut [Element],
    orig_element: &Element,
    element_id: &str,
    handle: TransformHandleDirection,
    should_resize_from_center: bool,
    next_width: f64,
    mut next_height: f64,
    m: &dyn TextMeasurer,
    env: &mut dyn Env,
) {
    let map = ElementsMap::non_deleted(elements);
    let Some(ei) = map.index_of(element_id) else {
        return;
    };
    let element = &elements[ei];
    let Some(t) = element.text() else { return };

    // a corner follows the axis it grows most, as keeping the aspect ratio
    // does (which text always does)
    if handle.is_corner() {
        next_height = jsmath::max(
            next_height,
            (next_width / orig_element.width) * orig_element.height,
        );
    }

    let metrics_width = element.width * (next_height / element.height);
    let Some(size) = measure_font_size_from_width(element, map, metrics_width) else {
        return;
    };

    if handle.has('n') || handle.has('s') {
        let [x, y] = get_resized_origin(
            [orig_element.x, orig_element.y],
            orig_element.width,
            orig_element.height,
            metrics_width,
            next_height,
            orig_element.angle,
            handle,
            false,
            should_resize_from_center,
        );
        let updates = Updates::new()
            .num("fontSize", size)
            .num("width", metrics_width)
            .num("height", next_height)
            .num("x", x)
            .num("y", y);
        mutate(&mut elements[ei], env, &updates);
        return;
    }

    if matches!(
        handle,
        TransformHandleDirection::E | TransformHandleDirection::W
    ) {
        let min_width = get_min_text_element_width(
            &get_font_string(t.font_size, &t.font_family),
            t.line_height,
            m,
        );
        let new_width = jsmath::max(min_width, next_width);
        let font = font_string(element);
        let text = wrap_text(&t.original_text, &font, new_width.abs(), m);
        let metrics = measure_text(&text, &font, t.line_height, m);
        let new_height = metrics.height;
        let [x, y] = get_resized_origin(
            [orig_element.x, orig_element.y],
            orig_element.width,
            orig_element.height,
            new_width,
            new_height,
            element.angle,
            handle,
            false,
            should_resize_from_center,
        );
        let updates = Updates::new()
            .num("width", new_width.abs())
            .num("height", metrics.height.abs())
            .num("x", x)
            .num("y", y)
            .str("text", &text)
            .bool("autoResize", false);
        mutate(&mut elements[ei], env, &updates);
    }
}

/// `getNextSingleWidthAndHeightFromPointer(latestElement, origElement,
/// handleDirection, pointerX, pointerY, {shouldMaintainAspectRatio,
/// shouldResizeFromCenter})` (`resizeElements.ts`): the (signed) size the
/// dragged handle asks for. Negative means the handle crossed the opposite
/// side (a flip).
pub fn get_next_single_width_and_height_from_pointer(
    latest_element: &Element,
    orig_element: &Element,
    handle_direction: TransformHandleDirection,
    pointer: Point,
    should_maintain_aspect_ratio: bool,
    should_resize_from_center: bool,
) -> (f64, f64) {
    // Gets bounds corners
    let [x1, y1, x2, y2] = get_resized_element_absolute_coords(
        orig_element,
        orig_element.width,
        orig_element.height,
        true,
    );
    let start_top_left = [x1, y1];
    let start_bottom_right = [x2, y2];
    let start_center = point_center(start_top_left, start_bottom_right);

    // Calculate new dimensions based on cursor position
    let rotated_pointer = point_rotate_rads(pointer, start_center, -orig_element.angle);

    // Get bounds corners rendered on screen
    let [esx1, esy1, esx2, esy2] = get_resized_element_absolute_coords(
        latest_element,
        latest_element.width,
        latest_element.height,
        true,
    );

    let bounds_current_width = esx2 - esx1;
    let bounds_current_height = esy2 - esy1;

    // It's important we set the initial scale value based on the width and height at resize start,
    // otherwise previous dimensions affected by modifiers will be taken into account.
    let at_start_bounds_width = start_bottom_right[0] - start_top_left[0];
    let at_start_bounds_height = start_bottom_right[1] - start_top_left[1];
    let mut scale_x = at_start_bounds_width / bounds_current_width;
    let mut scale_y = at_start_bounds_height / bounds_current_height;

    if handle_direction.has('e') {
        scale_x = (rotated_pointer[0] - start_top_left[0]) / bounds_current_width;
    }
    if handle_direction.has('s') {
        scale_y = (rotated_pointer[1] - start_top_left[1]) / bounds_current_height;
    }
    if handle_direction.has('w') {
        scale_x = (start_bottom_right[0] - rotated_pointer[0]) / bounds_current_width;
    }
    if handle_direction.has('n') {
        scale_y = (start_bottom_right[1] - rotated_pointer[1]) / bounds_current_height;
    }

    // We have to use dimensions of element on screen, otherwise the scaling of the
    // dimensions won't match the cursor for linear elements.
    let mut next_width = latest_element.width * scale_x;
    let mut next_height = latest_element.height * scale_y;

    if should_resize_from_center {
        next_width = 2.0 * next_width - orig_element.width;
        next_height = 2.0 * next_height - orig_element.height;
    }

    // adjust dimensions to keep sides ratio
    if should_maintain_aspect_ratio {
        let width_ratio = next_width.abs() / orig_element.width;
        let height_ratio = next_height.abs() / orig_element.height;
        if !handle_direction.is_corner() {
            next_height *= width_ratio;
            next_width *= height_ratio;
        } else {
            let ratio = jsmath::max(width_ratio, height_ratio);
            next_width = orig_element.width * ratio * sign(next_width);
            next_height = orig_element.height * ratio * sign(next_height);
        }
    }

    (next_width, next_height)
}

/// `resizeSingleElement(nextWidth, nextHeight, latestElement, origElement,
/// originalElementsMap, scene, handleDirection, {shouldMaintainAspectRatio,
/// shouldResizeFromCenter})` (`resizeElements.ts`): resizes one element to
/// `next_width` × `next_height` (negative flips it), keeping the anchor
/// given by the handle and modifiers in place. Also scales linear and
/// freedraw points, flips images, re-wraps (or, keeping the aspect ratio,
/// scales) bound text, lays out sticky notes, unbinds a resized arrow and
/// keeps arrows bound to the element attached.
///
/// `original_elements` is the pointer-down snapshot (it must contain
/// `element_id`). Text elements are handed to
/// [`resize_single_text_element`].
#[allow(clippy::too_many_arguments)]
pub fn resize_single_element(
    elements: &mut [Element],
    original_elements: &[Element],
    element_id: &str,
    mut next_width: f64,
    mut next_height: f64,
    handle_direction: TransformHandleDirection,
    should_maintain_aspect_ratio: bool,
    should_resize_from_center: bool,
    m: &dyn TextMeasurer,
    env: &mut dyn Env,
) {
    let original_elements_map = ElementsMap::new(original_elements);
    let Some(orig_element) = original_elements_map.get(element_id) else {
        return;
    };
    let Some(li) = ElementsMap::non_deleted(elements).index_of(element_id) else {
        return;
    };

    if is_text_element(&elements[li]) && is_text_element(orig_element) {
        return resize_single_text_element(
            elements,
            orig_element,
            element_id,
            handle_direction,
            should_resize_from_center,
            next_width,
            next_height,
            m,
            env,
        );
    }

    // Constraints and font scaling use magnitudes. Keep the signs for the
    // geometry below, where crossing the opposite edge flips the element.
    let flip_factor_x = if next_width < 0.0 { -1.0 } else { 1.0 };
    let flip_factor_y = if next_height < 0.0 { -1.0 } else { 1.0 };
    next_width = next_width.abs();
    next_height = next_height.abs();

    let elements_map = ElementsMap::non_deleted(elements);
    let latest_element = &elements[li];
    let bound_text_element = get_bound_text_element(latest_element, elements_map).cloned();
    let bound_text_id = bound_text_element.as_ref().map(|t| t.id.clone());
    let is_resizing_sticky_note = is_sticky_note(latest_element);

    let min_size = if is_resizing_sticky_note {
        // A note must fit one line at its label's font ceiling.
        Some(match bound_text_element.as_ref().and_then(|e| e.text()) {
            Some(t) => {
                get_sticky_note_min_size(t.base_font_size.unwrap_or(t.font_size), &t.font_family)
            }
            None => (STICKY_NOTE_MIN_SIZE, STICKY_NOTE_MIN_SIZE),
        })
    } else if let (Some(bt), false) = (&bound_text_element, should_maintain_aspect_ratio) {
        let t = bt.text().expect("bound text");
        Some((
            get_approx_min_line_width(&font_string(bt), t.line_height, m),
            get_approx_min_line_height(t.font_size, t.line_height),
        ))
    } else {
        None
    };

    if let Some((min_width, min_height)) = min_size {
        next_width = jsmath::max(next_width, min_width);
        next_height = jsmath::max(next_height, min_height);
        if should_maintain_aspect_ratio {
            // Both dimensions must use the same scale even at the minimum size.
            let scale = jsmath::max(
                next_width / orig_element.width,
                next_height / orig_element.height,
            );
            next_width = orig_element.width * scale;
            next_height = orig_element.height * scale;
        }
    }

    // `boundTextFont.fontSize`
    let mut bound_text_font_size: Option<f64> = None;
    if let (Some(bt), false) = (&bound_text_element, is_resizing_sticky_note) {
        if let Some(state_at_resize) = original_elements_map.get(&bt.id).and_then(Element::text) {
            bound_text_font_size = Some(state_at_resize.font_size);
        }
        if should_maintain_aspect_ratio {
            let mut updated_element = latest_element.clone();
            updated_element.width = next_width;
            updated_element.height = next_height;
            let Some(next_font) = measure_font_size_from_width(
                bt,
                elements_map,
                get_bound_text_max_width(&updated_element, Some(bt)),
            ) else {
                return;
            };
            bound_text_font_size = Some(next_font);
        }
    }

    next_width *= flip_factor_x;
    next_height *= flip_factor_y;

    let mut rescaled_points =
        rescale_points_in_element(orig_element, next_width, next_height, true);

    let mut previous_origin = [orig_element.x, orig_element.y];
    if is_linear_element(orig_element) {
        let [x1, y1, _, _] = get_element_bounds(orig_element, original_elements_map, false);
        previous_origin = [x1, y1];
    }

    let mut new_origin = get_resized_origin(
        previous_origin,
        orig_element.width,
        orig_element.height,
        next_width,
        next_height,
        orig_element.angle,
        handle_direction,
        should_maintain_aspect_ratio,
        should_resize_from_center,
    );

    if let (true, Some(points)) = (is_linear_element(orig_element), &mut rescaled_points) {
        let offset_x = orig_element.x - previous_origin[0];
        let offset_y = orig_element.y - previous_origin[1];
        new_origin[0] += offset_x;
        new_origin[1] += offset_y;

        let scaled_x = points[0][0];
        let scaled_y = points[0][1];
        new_origin[0] += scaled_x;
        new_origin[1] += scaled_y;

        for p in points.iter_mut() {
            *p = [p[0] - scaled_x, p[1] - scaled_y];
        }
    }

    // flipping
    if next_width < 0.0 {
        new_origin[0] += next_width;
    }
    if next_height < 0.0 {
        new_origin[1] += next_height;
    }

    if let (ElementData::Image(_), ElementData::Image(orig)) =
        (&latest_element.data, &orig_element.data)
    {
        // defaulting because scaleX/Y can be 0/-0
        let scale = [
            or(sign(next_width), orig.scale[0]) * orig.scale[0],
            or(sign(next_height), orig.scale[1]) * orig.scale[1],
        ];
        mutate(&mut elements[li], env, &Updates::new().pair("scale", scale));
    }

    let latest_element = &elements[li];
    if is_arrow_element(latest_element) && should_maintain_aspect_ratio {
        if let Some(bt) = bound_text_element.as_ref().and_then(Element::text) {
            let font_size = (next_width.abs() / latest_element.width) * bt.font_size;
            if font_size < MIN_FONT_SIZE {
                return;
            }
            bound_text_font_size = Some(font_size);
        }
    }

    if next_width != 0.0
        && next_height != 0.0
        && new_origin[0].is_finite()
        && new_origin[1].is_finite()
    {
        let mut updates = Updates::new()
            .num("x", new_origin[0])
            .num("y", new_origin[1])
            .num("width", next_width.abs())
            .num("height", next_height.abs());
        if let Some(points) = &rescaled_points {
            updates = updates.points("points", points);
        }

        if is_binding_element(latest_element) {
            let (has_start, has_end) = latest_element.linear().map_or((false, false), |l| {
                (l.start_binding.is_some(), l.end_binding.is_some())
            });
            if has_start {
                unbind_binding_element(elements, element_id, StartOrEnd::Start, env);
            }
            if has_end {
                // upstream clears the arrow's end binding without removing
                // the arrow from the target's `boundElements`
                updates = updates.null("endBinding");
            }
        }

        mutate_in_scene(elements, li, env, &updates);

        if is_sticky_note(&elements[li]) {
            let opts = get_sticky_note_resize_intent(
                &elements[li],
                original_elements_map,
                handle_direction,
                should_maintain_aspect_ratio,
                should_resize_from_center,
                false,
            );
            // the arrow pass below is this function's — keep it single
            update_sticky_note_layout(elements, element_id, &opts, StickyBindings::Skip, m, env);
        } else {
            if let (Some(bt_id), Some(font_size)) = (&bound_text_id, bound_text_font_size) {
                if let Some(ti) = ElementsMap::non_deleted(elements).index_of(bt_id) {
                    mutate(
                        &mut elements[ti],
                        env,
                        &Updates::new().num("fontSize", font_size),
                    );
                }
            }
            handle_bind_text_resize(
                elements,
                element_id,
                Some(handle_direction.as_str()),
                should_maintain_aspect_ratio,
                should_resize_from_center,
                flip_factor_y < 0.0,
                m,
                env,
            );
        }

        update_bound_elements(elements, element_id, None, m, env);
    }
}

/// What [`get_next_multiple_width_and_height_from_pointer`] returns.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MultipleResize {
    pub original_bounding_box: BoundingBox,
    pub next_width: f64,
    pub next_height: f64,
    pub flip_by_x: bool,
    pub flip_by_y: bool,
}

/// The originals of the selected elements plus the labels of the selected
/// linear elements, placed where they are drawn.
fn original_elements_with_labels(
    selected_ids: &[String],
    original_elements_map: ElementsMap<'_>,
    elements_map: ElementsMap<'_>,
) -> Vec<Element> {
    let originals: Vec<&Element> = selected_ids
        .iter()
        .filter_map(|id| original_elements_map.get(id))
        .collect();
    // getCommonBoundingBox() uses getBoundTextElement() which returns null for
    // original elements from pointerDownState, so we have to find and add these
    // bound text elements manually. Additionally, the coordinates of bound text
    // elements aren't always up to date.
    let mut bound_text_elements = Vec::new();
    for orig in &originals {
        if !is_linear_element(orig) {
            continue;
        }
        let Some(text_id) = get_bound_text_element_id(orig) else {
            continue;
        };
        let Some(text) = original_elements_map.get(text_id) else {
            continue;
        };
        if !is_bound_to_container(text) {
            continue;
        }
        let [x, y] = get_bound_text_element_position(orig, text, elements_map);
        let mut placed = text.clone();
        placed.x = x;
        placed.y = y;
        bound_text_elements.push(placed);
    }
    originals
        .into_iter()
        .cloned()
        .chain(bound_text_elements)
        .collect()
}

fn anchor_for(handle: TransformHandleDirection, bb: &BoundingBox) -> Point {
    use TransformHandleDirection as D;
    let BoundingBox {
        min_x,
        min_y,
        max_x,
        max_y,
        ..
    } = *bb;
    let width = max_x - min_x;
    let height = max_y - min_y;
    match handle {
        D::Ne => [min_x, max_y],
        D::Se => [min_x, min_y],
        D::Sw => [max_x, min_y],
        D::Nw => [max_x, max_y],
        D::E => [min_x, min_y + height / 2.0],
        D::W => [max_x, min_y + height / 2.0],
        D::N => [min_x + width / 2.0, max_y],
        D::S => [min_x + width / 2.0, min_y],
    }
}

/// `getNextMultipleWidthAndHeightFromPointer(selectedElements,
/// originalElementsMap, elementsMap, handleDirection, pointerX, pointerY,
/// {shouldMaintainAspectRatio, shouldResizeFromCenter})`
/// (`resizeElements.ts`).
pub fn get_next_multiple_width_and_height_from_pointer(
    elements: &[Element],
    original_elements: &[Element],
    selected_ids: &[String],
    handle_direction: TransformHandleDirection,
    pointer: Point,
    should_maintain_aspect_ratio: bool,
    should_resize_from_center: bool,
) -> MultipleResize {
    use TransformHandleDirection as D;
    let [pointer_x, pointer_y] = pointer;
    let original_bounding_box = get_common_bounding_box(&original_elements_with_labels(
        selected_ids,
        ElementsMap::new(original_elements),
        ElementsMap::non_deleted(elements),
    ));

    let BoundingBox {
        min_x,
        min_y,
        max_x,
        max_y,
        mid_x,
        mid_y,
        ..
    } = original_bounding_box;
    let width = max_x - min_x;
    let height = max_y - min_y;

    // anchor point must be on the opposite side of the dragged selection handle
    // or be the center of the selection if shouldResizeFromCenter
    let [anchor_x, anchor_y] = if should_resize_from_center {
        [mid_x, mid_y]
    } else {
        anchor_for(handle_direction, &original_bounding_box)
    };

    let resize_from_center_scale = if should_resize_from_center { 2.0 } else { 1.0 };

    let scale = jsmath::max(
        or((pointer_x - anchor_x).abs() / width, 0.0),
        or((pointer_y - anchor_y).abs() / height, 0.0),
    ) * resize_from_center_scale;

    let mut next_width = if handle_direction.has('e') || handle_direction.has('w') {
        (pointer_x - anchor_x).abs() * resize_from_center_scale
    } else {
        width
    };
    let mut next_height = if handle_direction.has('n') || handle_direction.has('s') {
        (pointer_y - anchor_y).abs() * resize_from_center_scale
    } else {
        height
    };

    if should_maintain_aspect_ratio {
        next_width = width * scale * sign(pointer_x - anchor_x);
        next_height = height * scale * sign(pointer_y - anchor_y);
    }

    let (flip_by_x, flip_by_y) = match handle_direction {
        D::Ne => (pointer_x < anchor_x, pointer_y > anchor_y),
        D::Se => (pointer_x < anchor_x, pointer_y < anchor_y),
        D::Sw => (pointer_x > anchor_x, pointer_y < anchor_y),
        D::Nw => (pointer_x > anchor_x, pointer_y > anchor_y),
        // e.g. when resizing from the "e" side, we do not need to consider changes in the `y` direction
        //      and therefore, we do not need to flip in the `y` direction at all
        D::E => (pointer_x < anchor_x, false),
        D::W => (pointer_x > anchor_x, false),
        D::N => (false, pointer_y > anchor_y),
        D::S => (false, pointer_y < anchor_y),
    };

    MultipleResize {
        original_bounding_box,
        next_width,
        next_height,
        flip_by_x,
        flip_by_y,
    }
}

/// Options of [`resize_multiple_elements`] (upstream's options object).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ResizeMultipleOptions {
    pub next_width: Option<f64>,
    pub next_height: Option<f64>,
    pub should_maintain_aspect_ratio: bool,
    pub should_resize_from_center: bool,
    pub flip_by_x: bool,
    pub flip_by_y: bool,
    /// Computed from the originals when `None`.
    pub original_bounding_box: Option<BoundingBox>,
}

/// One element's share of a multi-element resize.
struct ElementUpdate {
    id: String,
    updates: Updates,
    angle: f64,
    bound_text_font_size: Option<f64>,
}

/// `resizeMultipleElements(selectedElements, elementsMap, handleDirection,
/// scene, originalElementsMap, opts)` (`resizeElements.ts`): scales the
/// selection about the anchor of the handle (or its center). Rotated, text
/// and grouped elements force a uniform scale. Labels are re-laid out with
/// their containers; arrows bound to elements outside the selection are
/// unbound at that end.
///
/// `selected_ids` are the selected elements in scene order;
/// `original_elements` is the pointer-down snapshot.
#[allow(clippy::too_many_arguments)]
pub fn resize_multiple_elements(
    elements: &mut [Element],
    original_elements: &[Element],
    selected_ids: &[String],
    handle_direction: TransformHandleDirection,
    opts: ResizeMultipleOptions,
    m: &dyn TextMeasurer,
    env: &mut dyn Env,
) {
    let ResizeMultipleOptions {
        mut next_width,
        mut next_height,
        should_maintain_aspect_ratio,
        should_resize_from_center,
        flip_by_x,
        flip_by_y,
        original_bounding_box,
    } = opts;

    // do not allow next width or height to be 0
    if next_height == Some(0.0) || next_width == Some(0.0) {
        return;
    }

    let original_elements_map = ElementsMap::new(original_elements);

    // [orig, latest] pairs; originalElementsMap holds snapshots of the
    // (non-deleted) selection
    let target_ids: Vec<String> = {
        let map = ElementsMap::non_deleted(elements);
        selected_ids
            .iter()
            .filter(|id| map.get(id).is_some() && original_elements_map.get(id).is_some())
            .cloned()
            .collect()
    };

    let bounding_box = original_bounding_box.unwrap_or_else(|| {
        get_common_bounding_box(&original_elements_with_labels(
            &target_ids,
            original_elements_map,
            ElementsMap::non_deleted(elements),
        ))
    });
    let BoundingBox {
        min_x,
        min_y,
        max_x,
        max_y,
        mid_x,
        mid_y,
        ..
    } = bounding_box;
    let width = max_x - min_x;
    let height = max_y - min_y;

    if next_width.is_none() && next_height.is_none() {
        next_width = Some(width);
        next_height = Some(height);
    }

    if should_maintain_aspect_ratio {
        match (next_width, next_height) {
            (None, Some(h)) => next_width = Some(h * (width / height)),
            (Some(w), None) => next_height = Some(w * (height / width)),
            (Some(w), Some(h)) if (w / h - width / height).abs() > 0.001 => {
                next_width = Some(h * (width / height))
            }
            _ => {}
        }
    }

    let (Some(next_width), Some(next_height)) = (next_width, next_height) else {
        return;
    };
    // `if (nextWidth && nextHeight)`
    if or(next_width, 0.0) == 0.0 || or(next_height, 0.0) == 0.0 {
        return;
    }

    let mut scale_x = if handle_direction.has('e') || handle_direction.has('w') {
        next_width.abs() / width
    } else {
        1.0
    };
    let mut scale_y = if handle_direction.has('n') || handle_direction.has('s') {
        next_height.abs() / height
    } else {
        1.0
    };

    let scale = if !handle_direction.is_corner() {
        if handle_direction.has('e') || handle_direction.has('w') {
            scale_x
        } else {
            scale_y
        }
    } else {
        jsmath::max(
            or(next_width.abs() / width, 0.0),
            or(next_height.abs() / height, 0.0),
        )
    };

    // anchor point must be on the opposite side of the dragged selection handle
    // or be the center of the selection if shouldResizeFromCenter
    let [anchor_x, anchor_y] = if should_resize_from_center {
        [mid_x, mid_y]
    } else {
        anchor_for(handle_direction, &bounding_box)
    };

    let keep_aspect_ratio = should_maintain_aspect_ratio || {
        let map = ElementsMap::non_deleted(elements);
        target_ids
            .iter()
            .filter_map(|id| map.get(id))
            .any(|latest| {
                latest.angle != 0.0 || is_text_element(latest) || !latest.group_ids.is_empty()
            })
    };

    if keep_aspect_ratio {
        scale_x = scale;
        scale_y = scale;
    }

    // to flip an element:
    // 1. determine over which axis is the element being flipped
    //    (could be x, y, or both) indicated by `flipFactorX` & `flipFactorY`
    // 2. shift element's position by the amount of width or height (or both) or
    //    mirror points in the case of linear & freedraw elemenets
    // 3. adjust element angle
    let flip_factor_x = if flip_by_x { -1.0 } else { 1.0 };
    let flip_factor_y = if flip_by_y { -1.0 } else { 1.0 };

    let mut elements_and_updates: Vec<ElementUpdate> = Vec::new();
    {
        let elements_map = ElementsMap::non_deleted(elements);
        for id in &target_ids {
            let orig = original_elements_map.get(id).expect("filtered above");
            // bounded text elements are updated along with their container elements
            if is_text_element(orig) && is_bound_to_container(orig) {
                continue;
            }

            let width = orig.width * scale_x;
            let height = orig.height * scale_y;
            let angle = normalize_radians(orig.angle * flip_factor_x * flip_factor_y);

            let is_linear_or_free_draw = is_linear_element(orig) || is_free_draw_element(orig);
            let offset_x = orig.x - anchor_x;
            let offset_y = orig.y - anchor_y;
            let shift_x = if flip_by_x && !is_linear_or_free_draw {
                width
            } else {
                0.0
            };
            let shift_y = if flip_by_y && !is_linear_or_free_draw {
                height
            } else {
                0.0
            };
            let x = anchor_x + flip_factor_x * (offset_x * scale_x + shift_x);
            let y = anchor_y + flip_factor_y * (offset_y * scale_y + shift_y);

            let rescaled_points = rescale_points_in_element(
                orig,
                width * flip_factor_x,
                height * flip_factor_y,
                false,
            );

            let mut updates = Updates::new()
                .num("x", x)
                .num("y", y)
                .num("width", width)
                .num("height", height)
                .num("angle", angle);
            if let Some(points) = &rescaled_points {
                updates = updates.points("points", points);
            }

            if let Some(a) = orig.arrow().filter(|a| a.elbowed) {
                // Mirror fixed point binding for elbow arrows
                // when resize goes into the negative direction
                let mirrored = |b: &Binding| Binding {
                    fixed_point: [
                        if flip_by_x {
                            -b.fixed_point[0] + 1.0
                        } else {
                            b.fixed_point[0]
                        },
                        if flip_by_y {
                            -b.fixed_point[1] + 1.0
                        } else {
                            b.fixed_point[1]
                        },
                    ],
                    ..b.clone()
                };
                if let Some(b) = &a.linear.start_binding {
                    updates = updates.set("startBinding", binding_json(&mirrored(b)));
                }
                if let Some(b) = &a.linear.end_binding {
                    updates = updates.set("endBinding", binding_json(&mirrored(b)));
                }
                if let (Some(segs), Some(points)) = (a.fixed_segments.as_option(), &rescaled_points)
                {
                    let at = |i: i64| usize::try_from(i).ok().and_then(|i| points.get(i));
                    let segs: Vec<Value> = segs
                        .iter()
                        .map(|s| {
                            // (`undefined` for a missing point)
                            let mut m = JsonMap::new();
                            if let Some(p) = at(s.index - 1) {
                                m.insert("start".into(), points_json(&[*p])[0].clone());
                            }
                            if let Some(p) = at(s.index) {
                                m.insert("end".into(), points_json(&[*p])[0].clone());
                            }
                            m.insert("index".into(), Value::from(s.index));
                            Value::Object(m)
                        })
                        .collect();
                    updates = updates.set("fixedSegments", Value::Array(segs));
                }
            }

            if let ElementData::Image(img) = &orig.data {
                updates = updates.pair(
                    "scale",
                    [img.scale[0] * flip_factor_x, img.scale[1] * flip_factor_y],
                );
            }

            if is_text_element(orig) {
                let Some(size) = measure_font_size_from_width(orig, elements_map, width) else {
                    return;
                };
                updates = updates.num("fontSize", size);
            }

            let bound_text_element =
                original_elements_map.get(get_bound_text_element_id(orig).unwrap_or(""));

            let mut bound_text_font_size = None;
            // sticky notes derive their label's size from the layout below
            if let (Some(bt), false) = (
                bound_text_element.and_then(Element::text),
                is_sticky_note(orig),
            ) {
                if keep_aspect_ratio {
                    let new_font_size = bt.font_size * scale;
                    if new_font_size < MIN_FONT_SIZE {
                        return;
                    }
                    bound_text_font_size = Some(new_font_size);
                } else {
                    bound_text_font_size = Some(bt.font_size);
                }
            }

            elements_and_updates.push(ElementUpdate {
                id: id.clone(),
                updates,
                angle,
                bound_text_font_size,
            });
        }
    }

    let elements_to_update: HashSet<String> =
        elements_and_updates.iter().map(|u| u.id.clone()).collect();

    for ElementUpdate {
        id,
        updates,
        angle,
        bound_text_font_size,
    } in elements_and_updates
    {
        let Some(ei) = ElementsMap::non_deleted(elements).index_of(&id) else {
            continue;
        };
        mutate_in_scene(elements, ei, env, &updates);

        if is_sticky_note(&elements[ei]) {
            // the content correction runs before the (single) arrow pass, which
            // must still skip arrows resized in the same gesture
            let opts = get_sticky_note_resize_intent(
                &elements[ei],
                original_elements_map,
                handle_direction,
                keep_aspect_ratio,
                should_resize_from_center,
                flip_by_x || flip_by_y,
            );
            update_sticky_note_layout(
                elements,
                &id,
                &opts,
                StickyBindings::Update(Some(&elements_to_update)),
                m,
                env,
            );
        } else {
            update_bound_elements(elements, &id, Some(&elements_to_update), m, env);
        }

        let Some(ei) = ElementsMap::non_deleted(elements).index_of(&id) else {
            continue;
        };
        if is_binding_element(&elements[ei]) {
            let start = elements[ei]
                .linear()
                .and_then(|l| l.start_binding.as_ref())
                .map(|b| b.element_id.clone());
            if let Some(target) = start {
                if !elements_to_update.contains(&target) {
                    unbind_binding_element(elements, &id, StartOrEnd::Start, env);
                }
            }
            let end = elements[ei]
                .linear()
                .and_then(|l| l.end_binding.as_ref())
                .map(|b| b.element_id.clone());
            if let Some(target) = end {
                if !elements_to_update.contains(&target) {
                    unbind_binding_element(elements, &id, StartOrEnd::End, env);
                }
            }
        }

        let map = ElementsMap::non_deleted(elements);
        let Some(ei) = map.index_of(&id) else {
            continue;
        };
        let bound_text = get_bound_text_element(&elements[ei], map).map(|t| t.id.clone());
        if let (Some(text_id), Some(font_size)) = (bound_text, bound_text_font_size) {
            // `boundTextFontSize &&`: 0 is falsy (never below MIN_FONT_SIZE here)
            if font_size != 0.0 && !font_size.is_nan() && !is_sticky_note(&elements[ei]) {
                let is_linear = is_linear_element(&elements[ei]);
                if let Some(ti) = map.index_of(&text_id) {
                    let mut text_updates = Updates::new().num("fontSize", font_size);
                    if !is_linear {
                        text_updates = text_updates.num("angle", angle);
                    }
                    mutate(&mut elements[ti], env, &text_updates);
                }
                handle_bind_text_resize(
                    elements,
                    &id,
                    Some(handle_direction.as_str()),
                    true,
                    should_resize_from_center,
                    flip_by_y,
                    m,
                    env,
                );
            }
        }
    }
}

/// `transformElements(originalElements, transformHandleType,
/// selectedElements, scene, shouldRotateWithDiscreteAngle,
/// shouldResizeFromCenter, shouldMaintainAspectRatio, pointerX, pointerY,
/// centerX, centerY)` (`resizeElements.ts`): one pointer move of a resize
/// or rotation gesture. Returns whether something was transformed.
///
/// - `original_elements`: the elements when the gesture started (upstream's
///   `pointerDownState.originalElements`, all non-deleted elements);
/// - `selected_ids`: the selected elements, in scene order;
/// - `pointer`: the scene pointer, already corrected by the handle offset
///   (see [`get_resize_offset_xy`]) and snapped as the app wants;
/// - `center`: the center of the selection's common bounds at pointer down
///   (`pointerDownState.resize.center`), used to rotate several elements.
#[allow(clippy::too_many_arguments)]
pub fn transform_elements(
    elements: &mut [Element],
    original_elements: &[Element],
    transform_handle_type: super::TransformHandleType,
    selected_ids: &[String],
    opts: TransformOptions,
    pointer: Point,
    center: Point,
    m: &dyn TextMeasurer,
    env: &mut dyn Env,
) -> bool {
    use super::TransformHandleType as H;
    let TransformOptions {
        should_rotate_with_discrete_angle,
        should_resize_from_center,
        should_maintain_aspect_ratio,
    } = opts;

    if selected_ids.len() == 1 {
        let id = &selected_ids[0];
        let Some(element) = ElementsMap::non_deleted(elements).get(id) else {
            return false;
        };
        let is_text = is_text_element(element);
        match transform_handle_type {
            H::Rotation => {
                if !is_elbow_arrow(element) {
                    super::rotate::rotate_single_element(
                        elements,
                        id,
                        pointer,
                        should_rotate_with_discrete_angle,
                        env,
                    );
                    update_bound_elements(elements, id, None, m, env);
                }
            }
            H::Resize(handle) => {
                let map = ElementsMap::non_deleted(elements);
                if let (Some(latest), Some(orig)) =
                    (map.get(id), ElementsMap::new(original_elements).get(id))
                {
                    let (next_width, next_height) = get_next_single_width_and_height_from_pointer(
                        latest,
                        orig,
                        handle,
                        pointer,
                        should_maintain_aspect_ratio,
                        should_resize_from_center,
                    );
                    resize_single_element(
                        elements,
                        original_elements,
                        id,
                        next_width,
                        next_height,
                        handle,
                        should_maintain_aspect_ratio,
                        should_resize_from_center,
                        m,
                        env,
                    );
                }
            }
        }
        if is_text {
            update_bound_elements(elements, id, None, m, env);
        }
        return true;
    } else if selected_ids.len() > 1 {
        match transform_handle_type {
            H::Rotation => {
                super::rotate::rotate_multiple_elements(
                    elements,
                    original_elements,
                    selected_ids,
                    pointer,
                    should_rotate_with_discrete_angle,
                    center,
                    m,
                    env,
                );
                return true;
            }
            H::Resize(handle) => {
                let r = get_next_multiple_width_and_height_from_pointer(
                    elements,
                    original_elements,
                    selected_ids,
                    handle,
                    pointer,
                    should_maintain_aspect_ratio,
                    should_resize_from_center,
                );
                resize_multiple_elements(
                    elements,
                    original_elements,
                    selected_ids,
                    handle,
                    ResizeMultipleOptions {
                        next_width: Some(r.next_width),
                        next_height: Some(r.next_height),
                        should_maintain_aspect_ratio,
                        should_resize_from_center,
                        flip_by_x: r.flip_by_x,
                        flip_by_y: r.flip_by_y,
                        original_bounding_box: Some(r.original_bounding_box),
                    },
                    m,
                    env,
                );
                return true;
            }
        }
    }
    false
}

/// `getResizeOffsetXY(transformHandleType, selectedElements, elementsMap,
/// x, y)` (`resizeElements.ts`): at pointer down, how far the pointer is
/// from the corner or side the handle stands for. The app subtracts it
/// from later pointer positions before calling [`transform_elements`].
pub fn get_resize_offset_xy(
    transform_handle_type: Option<super::TransformHandleType>,
    elements: &[Element],
    selected_ids: &[String],
    x: f64,
    y: f64,
) -> Point {
    use super::TransformHandleType as H;
    use TransformHandleDirection as D;
    let map = ElementsMap::non_deleted(elements);
    let selected: Vec<&Element> = selected_ids.iter().filter_map(|id| map.get(id)).collect();
    let [x1, y1, x2, y2] = if selected.len() == 1 {
        let c = crate::geometry::get_element_absolute_coords(selected[0], map, false);
        [c[0], c[1], c[2], c[3]]
    } else {
        crate::geometry::bounds::get_common_bounds_of(selected.iter().copied(), map)
    };
    let cx = (x1 + x2) / 2.0;
    let cy = (y1 + y2) / 2.0;
    let angle = if selected.len() == 1 {
        selected[0].angle
    } else {
        0.0
    };
    let [x, y] = point_rotate_rads([x, y], [cx, cy], -angle);
    let o = [0.0, 0.0];
    match transform_handle_type {
        Some(H::Resize(D::N)) => point_rotate_rads([x - (x1 + x2) / 2.0, y - y1], o, angle),
        Some(H::Resize(D::S)) => point_rotate_rads([x - (x1 + x2) / 2.0, y - y2], o, angle),
        Some(H::Resize(D::W)) => point_rotate_rads([x - x1, y - (y1 + y2) / 2.0], o, angle),
        Some(H::Resize(D::E)) => point_rotate_rads([x - x2, y - (y1 + y2) / 2.0], o, angle),
        Some(H::Resize(D::Nw)) => point_rotate_rads([x - x1, y - y1], o, angle),
        Some(H::Resize(D::Ne)) => point_rotate_rads([x - x2, y - y1], o, angle),
        Some(H::Resize(D::Sw)) => point_rotate_rads([x - x1, y - y2], o, angle),
        Some(H::Resize(D::Se)) => point_rotate_rads([x - x2, y - y2], o, angle),
        _ => [0.0, 0.0],
    }
}

/// `getResizeArrowDirection(transformHandleType, element)`
/// (`resizeElements.ts`): whether a corner handle of a two-point line moves
/// its end (`true`) or its origin.
pub fn get_resize_arrow_direction_is_end(
    transform_handle_type: TransformHandleDirection,
    element: &Element,
) -> bool {
    use TransformHandleDirection as D;
    let Some([px, py]) = element.points().and_then(|p| p.get(1)).copied() else {
        return false;
    };
    (transform_handle_type == D::Nw && (px < 0.0 || py < 0.0))
        || (transform_handle_type == D::Ne && px >= 0.0)
        || (transform_handle_type == D::Sw && px <= 0.0)
        || (transform_handle_type == D::Se && (px > 0.0 || py > 0.0))
}
