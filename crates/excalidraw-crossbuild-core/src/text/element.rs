//! Bound text layout. Ports `packages/element/src/textElement.ts`, the
//! lookups of `boundText.ts`, and `refreshTextDimensions` /
//! `getAdjustedDimensions` of `newElement.ts`.
//!
//! Upstream mutates through a `Scene`; here the mutating functions take the
//! scene's elements (`&mut [Element]`) and element ids, and every change goes
//! through [`mutate_element`], one call per upstream `scene.mutateElement`.

use super::arrow_label;
use super::font::{get_font_string, DEFAULT_FONT_SIZE};
use super::measurements::{js_max, js_min, measure_text, TextMeasurer, BOUND_TEXT_PADDING};
use super::sticky_note::{
    update_sticky_note_layout, StickyBindings, StickyNoteLayoutOpts, STICKY_NOTE_BODY_INSET_Y,
    STICKY_NOTE_PADDING,
};
use super::wrapping::wrap_text;
use crate::env::Env;
use crate::model::{Element, ElementData, TextAlign, TextData, VerticalAlign};
use crate::mutate::mutate_element;

/// `ARROW_LABEL_WIDTH_FRACTION` (`constants.ts`).
pub const ARROW_LABEL_WIDTH_FRACTION: f64 = 0.7;
/// `ARROW_LABEL_FONT_SIZE_TO_MIN_WIDTH_RATIO` (`constants.ts`).
pub const ARROW_LABEL_FONT_SIZE_TO_MIN_WIDTH_RATIO: f64 = 11.0;
/// `DEFAULT_BOUND_TEXT_LABEL_POSITION` (`textElement.ts`).
pub const DEFAULT_BOUND_TEXT_LABEL_POSITION: f64 = 0.5;

// ---------------------------------------------------------------------------
// small JS helpers
// ---------------------------------------------------------------------------

/// `Math.round`: halves round towards +∞.
pub(crate) fn js_round(x: f64) -> f64 {
    if !x.is_finite() {
        return x;
    }
    let f = x.floor();
    let r = if x - f >= 0.5 { f + 1.0 } else { f };
    if r == 0.0 && x.is_sign_negative() {
        -0.0
    } else {
        r
    }
}

/// `pointRotateRads` (`math/src/point.ts`).
pub(crate) fn point_rotate_rads(point: (f64, f64), center: (f64, f64), angle: f64) -> (f64, f64) {
    // V8-exact trig via geometry (std sin/cos differ from V8 in the last bit).
    let [x, y] = crate::geometry::math::point::point_rotate_rads(
        [point.0, point.1],
        [center.0, center.1],
        angle,
    );
    (x, y)
}

fn is_arrow(el: &Element) -> bool {
    matches!(el.data, ElementData::Arrow(_))
}

fn is_sticky_note(el: &Element) -> bool {
    matches!(el.data, ElementData::StickyNote { .. })
}

/// Truthiness of `containerId`.
fn container_id(t: &TextData) -> Option<&str> {
    t.container_id.as_deref().filter(|id| !id.is_empty())
}

/// `getFontString(textElement)`.
pub fn text_font_string(t: &TextData) -> String {
    get_font_string(t.font_size, &t.font_family)
}

// ---------------------------------------------------------------------------
// sizeHelpers.ts
// ---------------------------------------------------------------------------

/// `VerticalResizeAnchor` (`sizeHelpers.ts`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum VerticalResizeAnchor {
    #[default]
    Top,
    Bottom,
    Center,
}

/// `getPositionAfterHeightChange` (`sizeHelpers.ts`): the `(x, y)` that keeps
/// the chosen edge (or the center) fixed when the height changes.
pub fn get_position_after_height_change(
    element: &Element,
    next_height: f64,
    anchor: VerticalResizeAnchor,
) -> (f64, f64) {
    let delta = (element.height - next_height) / 2.0;
    if anchor == VerticalResizeAnchor::Center {
        return (element.x, element.y + delta);
    }
    let sin = crate::rough::jsmath::sin(element.angle);
    let cos = crate::rough::jsmath::cos(element.angle);
    if anchor == VerticalResizeAnchor::Bottom {
        return (element.x - delta * sin, element.y + delta * (1.0 + cos));
    }
    (element.x + delta * sin, element.y + delta * (1.0 - cos))
}

// ---------------------------------------------------------------------------
// boundText.ts
// ---------------------------------------------------------------------------

/// `getBoundTextElementId` (`boundText.ts`).
pub fn get_bound_text_element_id(container: &Element) -> Option<&str> {
    container.bound_text_id().filter(|id| !id.is_empty())
}

/// `getBoundTextElement` (`boundText.ts`): the text bound inside
/// `container`, looked up in `elements`.
pub fn get_bound_text_element<'a>(
    container: &Element,
    elements: &'a [Element],
) -> Option<&'a Element> {
    let id = get_bound_text_element_id(container)?;
    elements.iter().find(|e| e.id == id)
}

/// `getContainerElement` (`boundText.ts`): the container a text is bound to.
pub fn get_container_element<'a>(
    text_element: &Element,
    elements: &'a [Element],
) -> Option<&'a Element> {
    let id = container_id(text_element.text()?)?;
    elements.iter().find(|e| e.id == id)
}

/// `isBoundToContainer` (`typeChecks.ts`).
pub fn is_bound_to_container(element: &Element) -> bool {
    element.text().is_some_and(|t| t.container_id.is_some())
}

fn find_index(elements: &[Element], id: &str) -> Option<usize> {
    elements.iter().position(|e| e.id == id)
}

// ---------------------------------------------------------------------------
// textElement.ts
// ---------------------------------------------------------------------------

/// `redrawTextBoundingBox` (`textElement.ts`): re-wraps and re-measures a
/// text element, grows its container if the text no longer fits, and
/// positions the text inside it.
///
/// Upstream also accepts an uncommitted clone of the text element; here
/// the text must be in `elements` (update it first).
pub fn redraw_text_bounding_box(
    elements: &mut [Element],
    text_id: &str,
    container_id: Option<&str>,
    m: &dyn TextMeasurer,
    env: &mut dyn Env,
) {
    let Some(ti) = find_index(elements, text_id) else {
        return;
    };
    let ci = container_id.and_then(|id| find_index(elements, id));

    if let Some(ci) = ci {
        if is_sticky_note(&elements[ci]) {
            // the sticky fit owns both the label and the note's geometry
            let container_id = elements[ci].id.clone();
            update_sticky_note_layout(
                elements,
                &container_id,
                Some(text_id),
                &StickyNoteLayoutOpts::default(),
                StickyBindings::Update(None),
                m,
                env,
            );
            return;
        }
    }

    let text_element = elements[ti].clone();
    let Some(t) = text_element.text() else { return };
    let container = ci.map(|i| elements[i].clone());
    let font = text_font_string(t);

    // Upstream asserts (outside production) that a label bound to an arrow
    // has angle 0; we don't panic on data.

    let mut x = text_element.x;
    let mut y = text_element.y;
    let mut text = t.text.clone();
    let mut width = text_element.width;
    let angle = match &container {
        Some(c) if is_arrow(c) => 0.0,
        Some(c) => c.angle,
        None => text_element.angle,
    };

    if container.is_some() || !t.auto_resize {
        let max_width = match &container {
            Some(c) => get_bound_text_max_width(c, Some(&text_element)),
            None => text_element.width,
        };
        text = wrap_text(&t.original_text, &font, max_width, m);
    }

    let metrics = measure_text(&text, &font, t.line_height, m);

    // only unwrapped and bound text (always autoResize) take the measured width
    if t.auto_resize {
        width = metrics.width;
    }
    let height = metrics.height;

    if let (Some(ci), Some(container)) = (ci, &container) {
        let max_container_height = get_bound_text_max_height(container, &text_element);
        let max_container_width = get_bound_text_max_width(container, Some(&text_element));

        if !is_arrow(container) && metrics.height > max_container_height {
            let next_height =
                compute_container_dimension_for_bound_text(metrics.height, container.type_name());
            mutate_element(&mut elements[ci], env, |c| c.height = next_height);
            // DEVIATION: upstream also records the height in
            // `originalContainerCache` (editor UI state for the wysiwyg).
        }

        if metrics.width > max_container_width {
            let next_width =
                compute_container_dimension_for_bound_text(metrics.width, container.type_name());
            mutate_element(&mut elements[ci], env, |c| c.width = next_width);
        }

        // upstream mutates the container object in place, so the position is
        // computed against its new size
        let mut updated_text = text_element.clone();
        updated_text.x = x;
        updated_text.y = y;
        updated_text.width = width;
        updated_text.height = height;
        updated_text.angle = angle;
        if let Some(ut) = updated_text.text_mut() {
            ut.text = text.clone();
        }
        (x, y) = compute_bound_text_position(&elements[ci], &updated_text, elements);
    }

    mutate_element(&mut elements[ti], env, |e| {
        e.x = x;
        e.y = y;
        e.width = width;
        e.height = height;
        e.angle = angle;
        if let Some(t) = e.text_mut() {
            t.text = text;
        }
    });
}

/// `handleBindTextResize` (`textElement.ts`): after `container` was resized,
/// re-wraps its bound text and grows the container if needed.
///
/// `transform_handle_type` is upstream's `MaybeTransformHandleType`
/// (`"n"`, `"se"`, `"rotation"`, … or `None`).
#[allow(clippy::too_many_arguments)]
pub fn handle_bind_text_resize(
    elements: &mut [Element],
    container_id: &str,
    transform_handle_type: Option<&str>,
    should_maintain_aspect_ratio: bool,
    should_resize_from_center: bool,
    flip_by_y: bool,
    m: &dyn TextMeasurer,
    env: &mut dyn Env,
) {
    let Some(ci) = find_index(elements, container_id) else {
        return;
    };
    if is_sticky_note(&elements[ci]) {
        // resize callers drive the sticky layout themselves; this is the
        // fallback for generic callers (upstream: `bindings: false`)
        update_sticky_note_layout(
            elements,
            container_id,
            None,
            &StickyNoteLayoutOpts::default(),
            StickyBindings::Skip,
            m,
            env,
        );
        return;
    }
    let Some(text_id) = get_bound_text_element_id(&elements[ci]).map(str::to_owned) else {
        return;
    };
    // DEVIATION: upstream resets `originalContainerCache` here (editor UI state).

    // the non-deleted elements map
    let Some(ti) = elements
        .iter()
        .position(|e| e.id == text_id && !e.is_deleted)
    else {
        return;
    };
    let text_element = elements[ti].clone();
    let Some(t) = text_element.text() else { return };
    if t.text.is_empty() {
        return;
    }
    let container = elements[ci].clone();
    let font = text_font_string(t);

    let mut text = t.text.clone();
    let mut next_height = text_element.height;
    let mut next_width = text_element.width;
    let max_width = get_bound_text_max_width(&container, Some(&text_element));
    let max_height = get_bound_text_max_height(&container, &text_element);

    if should_maintain_aspect_ratio
        || (transform_handle_type != Some("n") && transform_handle_type != Some("s"))
    {
        if !text.is_empty() {
            text = wrap_text(&t.original_text, &font, max_width, m);
        }
        let metrics = measure_text(&text, &font, t.line_height, m);
        next_height = metrics.height;
        next_width = metrics.width;
    }

    // grow the container if the text is taller (not an arrow: its points
    // determine its size and its label doesn't grow it)
    if !is_arrow(&container) && next_height > max_height {
        let container_height =
            compute_container_dimension_for_bound_text(next_height, container.type_name());

        // crossing the opposite edge swaps the anchor for text-driven growth
        let should_resize_from_top =
            matches!(transform_handle_type, Some("n" | "ne" | "nw")) != flip_by_y;
        let anchor = if should_resize_from_center {
            VerticalResizeAnchor::Center
        } else if should_resize_from_top {
            VerticalResizeAnchor::Bottom
        } else {
            VerticalResizeAnchor::Top
        };
        let (x, y) = get_position_after_height_change(&container, container_height, anchor);
        mutate_element(&mut elements[ci], env, |c| {
            c.height = container_height;
            c.x = x;
            c.y = y;
        });
    }

    mutate_element(&mut elements[ti], env, |e| {
        e.width = next_width;
        e.height = next_height;
        if let Some(t) = e.text_mut() {
            t.text = text;
        }
    });

    if !is_arrow(&elements[ci]) {
        let (x, y) = compute_bound_text_position(&elements[ci], &elements[ti], elements);
        mutate_element(&mut elements[ti], env, |e| {
            e.x = x;
            e.y = y;
        });
    }
}

/// `computeBoundTextPosition` (`textElement.ts`): where a bound text goes
/// inside its container, honouring alignment and the container's rotation.
pub fn compute_bound_text_position(
    container: &Element,
    bound_text: &Element,
    elements: &[Element],
) -> (f64, f64) {
    if is_arrow(container) {
        return arrow_label::get_bound_text_element_position(container, bound_text, elements);
    }
    let (cx, cy) = get_container_coords(container);
    let max_container_height = get_bound_text_max_height(container, bound_text);
    let max_container_width = get_bound_text_max_width(container, Some(bound_text));
    let (text_align, vertical_align) = match bound_text.text() {
        Some(t) => (t.text_align.clone(), t.vertical_align.clone()),
        None => (TextAlign::Center, VerticalAlign::Middle),
    };

    let y = if vertical_align == VerticalAlign::Top {
        cy
    } else if vertical_align == VerticalAlign::Bottom {
        cy + (max_container_height - bound_text.height)
    } else if is_sticky_note(container) {
        // center in the whole padded note while the label stays clear of the
        // footer, and push it up against the body's bottom once it'd overlap
        let padded_height = container.height - STICKY_NOTE_PADDING * 2.0;
        cy + js_min(
            (padded_height - bound_text.height) / 2.0,
            max_container_height - bound_text.height,
        )
    } else {
        cy + (max_container_height / 2.0 - bound_text.height / 2.0)
    };
    let x = if text_align == TextAlign::Left {
        cx
    } else if text_align == TextAlign::Right {
        cx + (max_container_width - bound_text.width)
    } else {
        cx + (max_container_width / 2.0 - bound_text.width / 2.0)
    };
    let angle = container.angle;

    if angle != 0.0 {
        // a sticky's body rotates about the note's center, not its own
        let content_center = if is_sticky_note(container) {
            (
                container.x + container.width / 2.0,
                container.y + container.height / 2.0,
            )
        } else {
            (
                cx + max_container_width / 2.0,
                cy + max_container_height / 2.0,
            )
        };
        let text_center = (x + bound_text.width / 2.0, y + bound_text.height / 2.0);
        let (rx, ry) = point_rotate_rads(text_center, content_center, angle);
        return (rx - bound_text.width / 2.0, ry - bound_text.height / 2.0);
    }

    (x, y)
}

/// `getContainerCenter` (`textElement.ts`): the point bound text centers on.
pub fn get_container_center(container: &Element, elements: &[Element]) -> (f64, f64) {
    if !is_arrow(container) {
        return (
            container.x + container.width / 2.0,
            container.y + container.height / 2.0,
        );
    }
    arrow_label::get_bound_text_element_center(container, elements)
}

/// `getContainerCoords` (`textElement.ts`): top-left of the area bound text
/// is laid out in.
pub fn get_container_coords(container: &Element) -> (f64, f64) {
    let padding = if is_sticky_note(container) {
        STICKY_NOTE_PADDING
    } else {
        BOUND_TEXT_PADDING
    };
    let mut offset_x = padding;
    let mut offset_y = padding;

    match container.type_name() {
        // see https://github.com/excalidraw/excalidraw/pull/6172
        "ellipse" => {
            offset_x += (container.width / 2.0) * (1.0 - 2f64.sqrt() / 2.0);
            offset_y += (container.height / 2.0) * (1.0 - 2f64.sqrt() / 2.0);
        }
        // see https://github.com/excalidraw/excalidraw/pull/6265
        "diamond" => {
            offset_x += container.width / 4.0;
            offset_y += container.height / 4.0;
        }
        _ => {}
    }
    (container.x + offset_x, container.y + offset_y)
}

/// `getTextElementAngle` (`textElement.ts`).
pub fn get_text_element_angle(text_element: &Element, container: Option<&Element>) -> f64 {
    match container {
        Some(c) if is_arrow(c) => 0.0,
        Some(c) => c.angle,
        None => text_element.angle,
    }
}

/// `getBoundTextElementPosition` (`textElement.ts`): the derived position of
/// an arrow label; `None` for other containers.
pub fn get_bound_text_element_position(
    container: &Element,
    bound_text: &Element,
    elements: &[Element],
) -> Option<(f64, f64)> {
    is_arrow(container)
        .then(|| arrow_label::get_bound_text_element_position(container, bound_text, elements))
}

/// `getTextElementWithAccuratePosition` (`textElement.ts`): arrow labels
/// are positioned at render time; this returns the text with those coords.
pub fn get_text_element_with_accurate_position(
    text_element: &Element,
    elements: &[Element],
) -> Element {
    let mut out = text_element.clone();
    if let Some(container) = get_container_element(text_element, elements) {
        if is_arrow(container) {
            (out.x, out.y) =
                arrow_label::get_bound_text_element_position(container, text_element, elements);
        }
    }
    out
}

/// `shouldAllowVerticalAlign` (`textElement.ts`).
pub fn should_allow_vertical_align(selected: &[&Element], elements: &[Element]) -> bool {
    selected.iter().any(|el| {
        is_bound_to_container(el) && !get_container_element(el, elements).is_some_and(is_arrow)
    })
}

/// `suppportsHorizontalAlign` (sic, `textElement.ts`).
pub fn supports_horizontal_align(selected: &[&Element], elements: &[Element]) -> bool {
    selected.iter().any(|el| {
        if is_bound_to_container(el) {
            return !get_container_element(el, elements).is_some_and(is_arrow);
        }
        el.text().is_some()
    })
}

/// `VALID_CONTAINER_TYPES` (`textElement.ts`).
pub const VALID_CONTAINER_TYPES: &[&str] =
    &["rectangle", "stickynote", "ellipse", "diamond", "arrow"];

/// `isValidTextContainer` (`textElement.ts`).
pub fn is_valid_text_container(element: &Element) -> bool {
    VALID_CONTAINER_TYPES.contains(&element.type_name())
}

/// `computeContainerDimensionForBoundText` (`textElement.ts`): the container
/// width/height that fits a bound text dimension.
pub fn compute_container_dimension_for_bound_text(dimension: f64, container_type: &str) -> f64 {
    let dimension = dimension.ceil();
    let padding = BOUND_TEXT_PADDING * 2.0;
    match container_type {
        "ellipse" => js_round(((dimension + padding) / 2f64.sqrt()) * 2.0),
        "arrow" => dimension + padding * 8.0,
        "diamond" => 2.0 * (dimension + padding),
        _ => dimension + padding,
    }
}

/// `getBoundTextMaxWidth` (`textElement.ts`): the width bound text wraps at.
pub fn get_bound_text_max_width(container: &Element, bound_text: Option<&Element>) -> f64 {
    let width = container.width;
    if is_arrow(container) {
        let font_size = bound_text
            .and_then(Element::text)
            .map_or(DEFAULT_FONT_SIZE, |t| t.font_size);
        let min_width = font_size * ARROW_LABEL_FONT_SIZE_TO_MIN_WIDTH_RATIO;
        return js_max(ARROW_LABEL_WIDTH_FRACTION * width, min_width);
    }
    match container.type_name() {
        // largest rectangle inscribed in an ellipse (PR #6172)
        "ellipse" => js_round((width / 2.0) * 2f64.sqrt()) - BOUND_TEXT_PADDING * 2.0,
        // largest rectangle inscribed in a rhombus (PR #6265)
        "diamond" => js_round(width / 2.0) - BOUND_TEXT_PADDING * 2.0,
        _ => {
            let padding = if is_sticky_note(container) {
                STICKY_NOTE_PADDING
            } else {
                BOUND_TEXT_PADDING
            };
            width - padding * 2.0
        }
    }
}

/// `getBoundTextMaxHeight` (`textElement.ts`).
pub fn get_bound_text_max_height(container: &Element, bound_text: &Element) -> f64 {
    let height = container.height;
    if is_sticky_note(container) {
        // the label body ends above the creation-date footer
        return js_max(0.0, height - STICKY_NOTE_BODY_INSET_Y);
    }
    if is_arrow(container) {
        let container_height = height - BOUND_TEXT_PADDING * 8.0 * 2.0;
        if container_height <= 0.0 {
            return bound_text.height;
        }
        return height;
    }
    match container.type_name() {
        "ellipse" => js_round((height / 2.0) * 2f64.sqrt()) - BOUND_TEXT_PADDING * 2.0,
        "diamond" => js_round(height / 2.0) - BOUND_TEXT_PADDING * 2.0,
        _ => height - BOUND_TEXT_PADDING * 2.0,
    }
}

/// `getTextFromElements` (`textElement.ts`): the texts of the text elements,
/// joined.
pub fn get_text_from_elements(elements: &[Element], separator: &str) -> String {
    elements
        .iter()
        .filter_map(|e| e.text().map(|t| t.text.as_str()))
        .collect::<Vec<_>>()
        .join(separator)
}

// ---------------------------------------------------------------------------
// newElement.ts
// ---------------------------------------------------------------------------

/// What [`refresh_text_dimensions`] returns: the updates to apply to the
/// text element.
#[derive(Clone, Debug, PartialEq)]
pub struct TextDimensionsUpdate {
    pub text: String,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    /// `Some(false)` when a growing free text hit `max_width` and now wraps.
    pub auto_resize: Option<bool>,
}

/// `adjustXYWithRotation` (`newElement.ts`).
#[allow(clippy::too_many_arguments)]
fn adjust_xy_with_rotation(
    (n, e, s, w): (bool, bool, bool, bool),
    mut x: f64,
    mut y: f64,
    angle: f64,
    delta_x1: f64,
    delta_y1: f64,
    delta_x2: f64,
    delta_y2: f64,
) -> (f64, f64) {
    let cos = crate::rough::jsmath::cos(angle);
    let sin = crate::rough::jsmath::sin(angle);
    if e && w {
        x += delta_x1 + delta_x2;
    } else if e {
        x += delta_x1 * (1.0 + cos);
        y += delta_x1 * sin;
        x += delta_x2 * (1.0 - cos);
        y += delta_x2 * -sin;
    } else if w {
        x += delta_x1 * (1.0 - cos);
        y += delta_x1 * -sin;
        x += delta_x2 * (1.0 + cos);
        y += delta_x2 * sin;
    }

    if n && s {
        y += delta_y1 + delta_y2;
    } else if n {
        x += delta_y1 * sin;
        y += delta_y1 * (1.0 - cos);
        x += delta_y2 * -sin;
        y += delta_y2 * (1.0 + cos);
    } else if s {
        x += delta_y1 * -sin;
        y += delta_y1 * (1.0 + cos);
        x += delta_y2 * sin;
        y += delta_y2 * (1.0 - cos);
    }
    (x, y)
}

/// `getElementAbsoluteCoords` (`bounds.ts`) for a text element: its own box,
/// or for an arrow label the derived position.
fn text_absolute_coords(element: &Element, elements: &[Element]) -> (f64, f64, f64, f64) {
    let (x, y) = match get_container_element(element, elements) {
        Some(c) if is_arrow(c) => {
            arrow_label::get_bound_text_element_position(c, element, elements)
        }
        _ => (element.x, element.y),
    };
    (x, y, x + element.width, y + element.height)
}

/// `getAdjustedDimensions` (`newElement.ts`): size and position of a text
/// element after its text changes, keeping the side its alignment anchors.
fn get_adjusted_dimensions(
    element: &Element,
    t: &TextData,
    elements: &[Element],
    next_text: &str,
    next_fixed_width: Option<f64>,
    m: &dyn TextMeasurer,
) -> (f64, f64, f64, f64) {
    let font = text_font_string(t);
    let metrics = measure_text(next_text, &font, t.line_height, m);
    let mut next_width = metrics.width;
    let next_height = metrics.height;

    if let Some(w) = next_fixed_width {
        next_width = w;
    } else if !t.auto_resize {
        next_width = element.width;
    }

    let (x, y);
    if t.text_align == TextAlign::Center
        && t.vertical_align == VerticalAlign::Middle
        && container_id(t).is_none()
        && t.auto_resize
    {
        let prev = measure_text(&t.text, &font, t.line_height, m);
        // getTextElementPositionOffsets with ratios (0.5, 0.5)
        x = element.x - (next_width - prev.width) * 0.5;
        y = element.y - (next_height - prev.height) * 0.5;
    } else {
        let (x1, y1, x2, y2) = text_absolute_coords(element, elements);
        // getResizedElementAbsoluteCoords
        let (nx1, ny1, nx2, ny2) = (
            element.x,
            element.y,
            element.x + next_width,
            element.y + next_height,
        );
        let delta_x1 = (x1 - nx1) / 2.0;
        let delta_y1 = (y1 - ny1) / 2.0;
        let delta_x2 = (x2 - nx2) / 2.0;
        let delta_y2 = (y2 - ny2) / 2.0;

        // grow away from the edge(s) the alignment anchors the text to
        let va = &t.vertical_align;
        let ta = &t.text_align;
        let sides = (
            *va == VerticalAlign::Middle || *va == VerticalAlign::Bottom,
            *ta == TextAlign::Center || *ta == TextAlign::Left,
            *va == VerticalAlign::Middle || *va == VerticalAlign::Top,
            *ta == TextAlign::Center || *ta == TextAlign::Right,
        );
        (x, y) = adjust_xy_with_rotation(
            sides,
            element.x,
            element.y,
            element.angle,
            delta_x1,
            delta_y1,
            delta_x2,
            delta_y2,
        );
    }

    (
        if x.is_finite() { x } else { element.x },
        if y.is_finite() { y } else { element.y },
        next_width,
        next_height,
    )
}

/// `refreshTextDimensions` (`newElement.ts`): the text, size and position a
/// text element should have for `text` (default: its current text). `None`
/// for deleted (or non-text) elements.
///
/// `max_width`: for a free text that grows with its content, the widest it
/// may grow to; past it the text wraps from then on (`autoResize: false`).
pub fn refresh_text_dimensions(
    text_element: &Element,
    container: Option<&Element>,
    elements: &[Element],
    text: Option<&str>,
    max_width: Option<f64>,
    m: &dyn TextMeasurer,
) -> Option<TextDimensionsUpdate> {
    if text_element.is_deleted {
        return None;
    }
    let t = text_element.text()?;
    let mut text = text.unwrap_or(&t.text).to_owned();
    let font = text_font_string(t);

    if let Some(max_width) = max_width {
        if container.is_none()
            && t.auto_resize
            && text_element.width <= max_width
            && measure_text(&text, &font, t.line_height, m).width > max_width
        {
            let wrapped = wrap_text(&text, &font, max_width, m);
            let (x, y, width, height) =
                get_adjusted_dimensions(text_element, t, elements, &wrapped, Some(max_width), m);
            return Some(TextDimensionsUpdate {
                text: wrapped,
                x,
                y,
                width,
                height,
                auto_resize: Some(false),
            });
        }
    }
    if container.is_some() || !t.auto_resize {
        let width = match container {
            Some(c) => get_bound_text_max_width(c, Some(text_element)),
            None => text_element.width,
        };
        text = wrap_text(&text, &font, width, m);
    }
    let (x, y, width, height) = get_adjusted_dimensions(text_element, t, elements, &text, None, m);
    Some(TextDimensionsUpdate {
        text,
        x,
        y,
        width,
        height,
        auto_resize: None,
    })
}
