//! Style property changes. Port of the element-level effects of the
//! `perform`s in `packages/excalidraw/actions/actionProperties.tsx`.
//!
//! Upstream builds the next elements array with `changeProperty`, which
//! calls the property's callback on every selected element (and, for some
//! properties, on the text bound to selected containers, and on the text
//! being edited), typically returning `newElementWith(element, update)`: a
//! copy with a bumped version. We change the elements in place; the
//! version draws come out in the same order.
//!
//! Only the element changes are ported; the `appState` side
//! (`currentItem*` defaults, color-picker targets) is the app's business.

use std::collections::HashSet;

use serde_json::json;

use crate::env::Env;
use crate::geometry::linear_element_editor::{
    get_point_at_index_global_coordinates, point_from_absolute_coords,
};
use crate::geometry::type_checks::{get_bound_text_element, ElementsMap};
use crate::geometry::update_bound_elements;
use crate::model::{
    roundness_type, Arrowhead, BindMode, Binding, Element, ElementData, Field, FillStyle,
    FontFamily, StrokeStyle, TextAlign, VerticalAlign,
};
use crate::rough::jsmath;
use crate::rough::shape::is_transparent;
use crate::text::font::{get_line_height, is_font_metadata_available};
use crate::text::sticky_note::{
    normalize_sticky_note_font_size, DEFAULT_STICKY_NOTE_SIZE, STICKY_NOTE_MIN_SIZE,
};
use crate::text::{redraw_text_bounding_box, TextMeasurer};

use crate::geometry::binding::calculate_fixed_point_for_elbow_arrow_binding;
use crate::geometry::elbow_arrow::{
    update_elbow_arrow_points, update_elbow_arrow_route, ElbowArrowPointsUpdates,
};
use crate::geometry::StartOrEnd;

use super::arrow_binding::bind_binding_element;
use super::sticky::is_sticky_note;
use super::update::{mutate, new_element_with, Updates};

/// `DEFAULT_ELEMENT_PROPS.strokeColor` (`common/src/constants.ts`).
const DEFAULT_STROKE_COLOR: &str = "#1e1e1e";
/// `DEFAULT_STICKY_NOTE_BG` (`common/src/colors.ts`).
const DEFAULT_STICKY_NOTE_BG: &str = "#ffdf6b";
/// `FONT_SIZE_RELATIVE_INCREASE_STEP` (`actionProperties.tsx`).
const FONT_SIZE_RELATIVE_INCREASE_STEP: f64 = 0.1;
/// `LINE_POLYGON_POINT_MERGE_DISTANCE` (`common/src/constants.ts`).
const LINE_POLYGON_POINT_MERGE_DISTANCE: f64 = 20.0;

/// `StrokeWidthKey` (`common/src/constants.ts`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StrokeWidthKey {
    Thin,
    Medium,
    Bold,
}

/// `getStrokeWidthByKey(elementType, strokeWidthKey)` (`constants.ts`):
/// freedraw strokes are half as wide.
pub fn get_stroke_width_by_key(element_type: &str, key: StrokeWidthKey) -> f64 {
    let (normal, freedraw) = match key {
        StrokeWidthKey::Thin => (1.0, 0.5),
        StrokeWidthKey::Medium => (2.0, 1.0),
        StrokeWidthKey::Bold => (4.0, 2.0),
    };
    if element_type == "freedraw" {
        freedraw
    } else {
        normal
    }
}

/// The edge roundness choices of `actionChangeRoundness`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edges {
    Sharp,
    Round,
}

/// `ARROW_TYPE` (`common/src/constants.ts`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArrowType {
    Sharp,
    Round,
    Elbow,
}

/// Which end of a linear element an arrowhead is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArrowheadPosition {
    Start,
    End,
}

/// A property change, with the action it ports.
#[derive(Clone, Debug, PartialEq)]
pub enum Property {
    /// `actionChangeStrokeColor`
    StrokeColor(String),
    /// `actionChangeBackgroundColor`
    BackgroundColor(String),
    /// `actionChangeFillStyle`
    FillStyle(FillStyle),
    /// `actionChangeStrokeWidth`
    StrokeWidth(StrokeWidthKey),
    /// `actionChangeSloppiness` (`roughness`: 0 architect, 1 artist, 2 cartoonist)
    Sloppiness(f64),
    /// `actionChangeStrokeStyle`
    StrokeStyle(StrokeStyle),
    /// `actionChangeOpacity`
    Opacity(f64),
    /// `actionChangeFontSize`
    FontSize(f64),
    /// `actionIncreaseFontSize`
    IncreaseFontSize,
    /// `actionDecreaseFontSize`
    DecreaseFontSize,
    /// `actionChangeFontFamily`, committing a family (`currentItemFontFamily`;
    /// the hover preview is not ported)
    FontFamily(FontFamily),
    /// `actionChangeTextAlign`
    TextAlign(TextAlign),
    /// `actionChangeVerticalAlign`
    VerticalAlign(VerticalAlign),
    /// `actionChangeRoundness`
    Roundness(Edges),
    /// `actionChangeArrowhead`
    Arrowhead(ArrowheadPosition, Option<Arrowhead>),
    /// `actionChangeArrowType`
    ArrowType(ArrowType),
}

/// `hasFillStyle(type)` (`comparisons.ts`).
fn has_fill_style(type_name: &str) -> bool {
    matches!(
        type_name,
        "rectangle" | "iframe" | "embeddable" | "ellipse" | "diamond" | "line" | "freedraw"
    )
}

/// `hasStrokeColor(type)` (`comparisons.ts`).
fn has_stroke_color(type_name: &str) -> bool {
    matches!(
        type_name,
        "rectangle"
            | "stickynote"
            | "ellipse"
            | "diamond"
            | "freedraw"
            | "arrow"
            | "line"
            | "text"
            | "embeddable"
    )
}

/// `isUsingAdaptiveRadius(type)` (`typeChecks.ts`).
fn is_using_adaptive_radius(type_name: &str) -> bool {
    matches!(type_name, "rectangle" | "embeddable" | "iframe" | "image")
}

/// `normalizeStickyNoteStrokeColor` (`stickyNote.ts`).
fn normalize_sticky_note_stroke_color(color: &str) -> String {
    if color.is_empty() || is_transparent(color) {
        DEFAULT_STROKE_COLOR.to_owned()
    } else {
        color.to_owned()
    }
}

/// `normalizeStickyNoteBackgroundColor` (`stickyNote.ts`).
fn normalize_sticky_note_background_color(color: &str) -> String {
    if color.is_empty() || is_transparent(color) {
        DEFAULT_STICKY_NOTE_BG.to_owned()
    } else {
        color.to_owned()
    }
}

/// `isStickyNoteBoundText(textElement, elementsMap)` (`stickyNote.ts`).
fn is_sticky_note_bound_text(text: &Element, elements_map: ElementsMap<'_>) -> bool {
    text.text()
        .and_then(|t| t.container_id.as_deref())
        .filter(|id| !id.is_empty())
        .and_then(|id| elements_map.get(id))
        .is_some_and(is_sticky_note)
}

/// `getColorUpdate(element, property, color, elementsMap)` (`stickyNote.ts`):
/// a note never goes transparent, nor does its label's ink.
fn get_color_update(
    element: &Element,
    background: bool,
    color: &str,
    elements_map: ElementsMap<'_>,
) -> Updates {
    if is_sticky_note(element) {
        return if background {
            Updates::new().str(
                "backgroundColor",
                &normalize_sticky_note_background_color(color),
            )
        } else {
            Updates::new().str("strokeColor", &normalize_sticky_note_stroke_color(color))
        };
    }
    if !background && element.text().is_some() && is_sticky_note_bound_text(element, elements_map) {
        let container = element
            .text()
            .and_then(|t| t.container_id.as_deref())
            .and_then(|id| elements_map.get(id));
        let stroke = if is_transparent(color) {
            normalize_sticky_note_stroke_color(container.map_or("", |c| c.stroke_color.as_str()))
        } else {
            color.to_owned()
        };
        return Updates::new().str("strokeColor", &stroke);
    }
    if background {
        Updates::new().str("backgroundColor", color)
    } else {
        Updates::new().str("strokeColor", color)
    }
}

/// `getColorTargetElement(element, "backgroundColor", elementsMap)`
/// (`stickyNote.ts`): a background pick on a note's label goes to the note.
/// Returns the id of the target.
fn get_background_color_target(element: &Element, elements_map: ElementsMap<'_>) -> String {
    if element.text().is_some() && is_sticky_note_bound_text(element, elements_map) {
        if let Some(c) = element
            .text()
            .and_then(|t| t.container_id.as_deref())
            .and_then(|id| elements_map.get(id))
        {
            return c.id.clone();
        }
    }
    element.id.clone()
}

/// `normalizeStickyNote(element)` (`newElement.ts`): style
/// (`normalizeStickyNoteStyle`), then finalized geometry
/// (`normalizeStickyNoteGeometry`).
fn normalize_sticky_note(element: &mut Element, env: &mut dyn Env) {
    let style = Updates::new()
        .str(
            "backgroundColor",
            &normalize_sticky_note_background_color(&element.background_color),
        )
        .str(
            "strokeColor",
            &normalize_sticky_note_stroke_color(&element.stroke_color),
        )
        .str("fillStyle", "solid");
    new_element_with(element, env, &style, false);

    let ElementData::StickyNote { base_height } = element.data else {
        return;
    };
    let width = jsmath::max(element.width, STICKY_NOTE_MIN_SIZE);
    // `element.baseHeight || element.height || DEFAULT_STICKY_NOTE_SIZE`
    let base_height = super::js::or(
        super::js::or(base_height, element.height),
        DEFAULT_STICKY_NOTE_SIZE,
    );
    let base_height = jsmath::max(base_height, STICKY_NOTE_MIN_SIZE);
    let geometry = Updates::new()
        .num("width", width)
        .num("height", jsmath::max(element.height, base_height))
        .num("baseHeight", base_height);
    new_element_with(element, env, &geometry, false);
}

/// The ids `changeProperty` applies its callback to:
/// `getSelectedElements(elements, appState, {includeBoundTextElement})`
/// plus the text being edited.
fn get_targets(
    elements: &[Element],
    selected_ids: &HashSet<&str>,
    editing_text_id: Option<&str>,
    include_bound_text: bool,
) -> HashSet<String> {
    let mut targets: HashSet<String> = get_selected(elements, selected_ids, include_bound_text)
        .into_iter()
        .map(|i| elements[i].id.clone())
        .collect();
    if let Some(id) = editing_text_id {
        targets.insert(id.to_owned());
    }
    targets
}

/// `getSelectedElements(elements, appState, {includeBoundTextElement})`
/// (`selection.ts`): indices of the selected non-deleted elements (and the
/// text bound to selected containers), in scene order.
fn get_selected(
    elements: &[Element],
    selected_ids: &HashSet<&str>,
    include_bound_text: bool,
) -> Vec<usize> {
    elements
        .iter()
        .enumerate()
        .filter(|(_, e)| {
            if selected_ids.contains(e.id.as_str()) {
                return !e.is_deleted;
            }
            include_bound_text
                && !e.is_deleted
                && e.text()
                    .and_then(|t| t.container_id.as_deref())
                    .is_some_and(|c| selected_ids.contains(c))
        })
        .map(|(i, _)| i)
        .collect()
}

/// `changeProperty(elements, appState, callback, includeBoundText)`
/// (`actionProperties.tsx`): calls `callback` on the targets in scene
/// order, then keeps sticky notes' invariants.
fn change_property_with(
    elements: &mut [Element],
    targets: &HashSet<String>,
    env: &mut dyn Env,
    mut callback: impl FnMut(&mut [Element], usize, &mut dyn Env),
) {
    for i in 0..elements.len() {
        if !targets.contains(&elements[i].id) {
            continue;
        }
        callback(elements, i, env);
        // sticky notes keep their data invariants (never-transparent colors,
        // solid fill, minimum size) whatever property was written
        if is_sticky_note(&elements[i]) {
            normalize_sticky_note(&mut elements[i], env);
        }
    }
}

/// `syncStickyNoteInk(elements, prevElementsMap)` (`stickyNote.ts`): a note
/// and its label share one ink; copies the side that changed onto the
/// other (the label wins a tie).
fn sync_sticky_note_ink(elements: &mut [Element], prev: &[Element], env: &mut dyn Env) {
    let prev_map = ElementsMap::new(prev);
    let mut ink: Vec<(String, String)> = Vec::new();
    {
        let map = ElementsMap::new(elements);
        for container in elements.iter() {
            if !is_sticky_note(container) || container.is_deleted {
                continue;
            }
            let Some(label) = get_bound_text_element(container, map) else {
                continue;
            };
            if label.stroke_color == container.stroke_color {
                continue;
            }
            let container_changed = prev_map.get(&container.id).map(|p| &p.stroke_color)
                != Some(&container.stroke_color);
            let label_changed =
                prev_map.get(&label.id).map(|p| &p.stroke_color) != Some(&label.stroke_color);
            let entry =
                if is_transparent(&label.stroke_color) || (container_changed && !label_changed) {
                    (
                        label.id.clone(),
                        normalize_sticky_note_stroke_color(&container.stroke_color),
                    )
                } else {
                    (
                        container.id.clone(),
                        normalize_sticky_note_stroke_color(&label.stroke_color),
                    )
                };
            // a Map: a later set for the same id wins, at the first position
            match ink.iter_mut().find(|(id, _)| *id == entry.0) {
                Some(existing) => existing.1 = entry.1,
                None => ink.push(entry),
            }
        }
    }
    if ink.is_empty() {
        return;
    }
    for element in elements.iter_mut() {
        if let Some((_, color)) = ink.iter().find(|(id, _)| *id == element.id) {
            let color = color.clone();
            new_element_with(
                element,
                env,
                &Updates::new().str("strokeColor", &color),
                false,
            );
        }
    }
}

/// `canBecomePolygon(points)` (`typeChecks.ts`).
fn can_become_polygon(points: &[[f64; 2]]) -> bool {
    points.len() > 3
        || (points.len() == 3
            && !crate::geometry::math::points_equal_default(points[0], points[points.len() - 1]))
}

/// `toggleLinePolygonState(element, true)` (`shape.ts`): closes the line.
fn close_line_polygon(element: &Element) -> Option<Updates> {
    let points = element.points()?;
    if !can_become_polygon(points) {
        return None;
    }
    let mut updated = points.to_vec();
    let first = updated[0];
    let last = updated[updated.len() - 1];
    let distance = jsmath::hypot(first[0] - last[0], first[1] - last[1]);
    if distance > LINE_POLYGON_POINT_MERGE_DISTANCE || updated.len() < 4 {
        updated.push(first);
    } else {
        let n = updated.len();
        updated[n - 1] = first;
    }
    Some(
        Updates::new()
            .bool("polygon", true)
            .points("points", &updated),
    )
}

/// What [`change_property`] needs to know about the editor state.
#[derive(Clone, Copy, Debug, Default)]
pub struct PropertyTarget<'a> {
    /// `appState.selectedElementIds`.
    pub selected_ids: &'a [String],
    /// `appState.editingTextElement?.id`.
    pub editing_text_id: Option<&'a str>,
}

/// Applies a property change to the selected elements as the action's
/// `perform` does (see [`Property`] for which action). Returns the ids of
/// the elements whose version changed, in scene order.
///
/// Text-affecting changes (font size, family, alignment) re-lay out the
/// text and grow its container as `redrawTextBoundingBox` does; arrows
/// bound to changed text follow it.
pub fn change_property(
    elements: &mut [Element],
    target: PropertyTarget<'_>,
    property: &Property,
    m: &dyn TextMeasurer,
    env: &mut dyn Env,
) -> Vec<String> {
    let before: Vec<(String, i64, i64)> = elements
        .iter()
        .map(|e| (e.id.clone(), e.version, e.version_nonce))
        .collect();
    apply_property(elements, target, property, m, env);
    elements
        .iter()
        .zip(&before)
        .filter(|(e, (_, v, n))| e.version != *v || e.version_nonce != *n)
        .map(|(e, _)| e.id.clone())
        .collect()
}

fn apply_property(
    elements: &mut [Element],
    target: PropertyTarget<'_>,
    property: &Property,
    m: &dyn TextMeasurer,
    env: &mut dyn Env,
) {
    let selected_ids: HashSet<&str> = target.selected_ids.iter().map(String::as_str).collect();
    let editing = target.editing_text_id;
    let targets = |elements: &[Element], include_bound_text: bool| {
        get_targets(elements, &selected_ids, editing, include_bound_text)
    };

    match property {
        Property::StrokeColor(color) => {
            let prev = elements.to_vec();
            let prev_map = ElementsMap::new(&prev);
            let t = targets(elements, true);
            change_property_with(elements, &t, env, |els, i, env| {
                if has_stroke_color(els[i].type_name()) {
                    let update = get_color_update(&els[i], false, color, prev_map);
                    new_element_with(&mut els[i], env, &update, false);
                }
            });
            sync_sticky_note_ink(elements, &prev, env);
        }
        Property::BackgroundColor(color) => {
            let prev = elements.to_vec();
            let prev_map = ElementsMap::new(&prev);
            let selected = get_selected(elements, &selected_ids, false);
            let should_enable_polygon = !is_transparent(color)
                // `every` is vacuously true with nothing selected (editing text)
                && !selected.is_empty()
                && selected.iter().all(|&i| {
                    matches!(elements[i].data, ElementData::Line { .. })
                        && can_become_polygon(elements[i].points().unwrap_or(&[]))
                });
            if should_enable_polygon {
                let ids: HashSet<String> =
                    selected.iter().map(|&i| elements[i].id.clone()).collect();
                for e in elements.iter_mut() {
                    if ids.contains(&e.id) && matches!(e.data, ElementData::Line { .. }) {
                        let mut update = Updates::new().str("backgroundColor", color);
                        if let Some(polygon) = close_line_polygon(e) {
                            update = update.merge(polygon);
                        }
                        new_element_with(e, env, &update, false);
                    }
                }
            } else {
                let t = targets(elements, false);
                change_property_with(elements, &t, env, |els, i, env| {
                    // a note's label passes the pick on to the note (below)
                    if get_background_color_target(&prev[i], prev_map) == els[i].id {
                        let update = get_color_update(&els[i], true, color, prev_map);
                        new_element_with(&mut els[i], env, &update, false);
                    }
                });
                // editing a note's label (no selection): the pick colors the note
                if let Some(editing_text) = editing.and_then(|id| prev_map.get(id)) {
                    let editing_target = get_background_color_target(editing_text, prev_map);
                    if editing_target != editing_text.id {
                        for e in elements.iter_mut() {
                            if e.id == editing_target {
                                let update = get_color_update(e, true, color, prev_map);
                                new_element_with(e, env, &update, false);
                            }
                        }
                    }
                }
            }
        }
        Property::FillStyle(fill_style) => {
            let t = targets(elements, false);
            change_property_with(elements, &t, env, |els, i, env| {
                if has_fill_style(els[i].type_name()) {
                    new_element_with(
                        &mut els[i],
                        env,
                        &Updates::new().str("fillStyle", fill_style.as_str()),
                        false,
                    );
                }
            });
        }
        Property::StrokeWidth(key) => {
            let t = targets(elements, false);
            change_property_with(elements, &t, env, |els, i, env| {
                let width = get_stroke_width_by_key(els[i].type_name(), *key);
                new_element_with(
                    &mut els[i],
                    env,
                    &Updates::new().num("strokeWidth", width),
                    false,
                );
            });
        }
        Property::Sloppiness(roughness) => {
            let t = targets(elements, false);
            change_property_with(elements, &t, env, |els, i, env| {
                // `seed: randomInteger()` is drawn before `newElementWith` runs
                let seed = env.random_integer();
                let update = Updates::new()
                    .set("seed", json!(seed))
                    .num("roughness", *roughness);
                new_element_with(&mut els[i], env, &update, false);
            });
        }
        Property::StrokeStyle(style) => {
            let t = targets(elements, false);
            change_property_with(elements, &t, env, |els, i, env| {
                new_element_with(
                    &mut els[i],
                    env,
                    &Updates::new().str("strokeStyle", style.as_str()),
                    false,
                );
            });
        }
        Property::Opacity(opacity) => {
            let t = targets(elements, true);
            change_property_with(elements, &t, env, |els, i, env| {
                new_element_with(
                    &mut els[i],
                    env,
                    &Updates::new().num("opacity", *opacity),
                    false,
                );
            });
        }
        Property::FontSize(size) => {
            change_font_size(elements, &selected_ids, editing, |_, _| *size, m, env)
        }
        Property::IncreaseFontSize => change_font_size(
            elements,
            &selected_ids,
            editing,
            |e, map| {
                jsmath::round(get_base_font_size(e, map) * (1.0 + FONT_SIZE_RELATIVE_INCREASE_STEP))
            },
            m,
            env,
        ),
        Property::DecreaseFontSize => change_font_size(
            elements,
            &selected_ids,
            editing,
            // get previous value before relative increase (doesn't work fully
            // due to rounding and float precision issues)
            |e, map| {
                jsmath::round(
                    (1.0 / (1.0 + FONT_SIZE_RELATIVE_INCREASE_STEP)) * get_base_font_size(e, map),
                )
            },
            m,
            env,
        ),
        Property::FontFamily(family) => {
            let has_font_metrics = is_font_metadata_available(family);
            let family_json = match family {
                FontFamily::Id(id) => json!(id),
                FontFamily::Name(n) => json!(n),
            };
            let t = targets(elements, true);
            // (text, container) in the order they were changed
            let mut mapping: Vec<(String, Option<String>)> = Vec::new();
            change_property_with(elements, &t, env, |els, i, env| {
                // committing forces the update even if the family is unchanged
                let Some(old) = els[i].text() else { return };
                let container = get_scene_container_id(els, old.container_id.as_deref());
                let mut update = Updates::new().set("fontFamily", family_json.clone());
                if has_font_metrics {
                    update = update.num("lineHeight", get_line_height(family));
                }
                new_element_with(&mut els[i], env, &update, false);
                mapping.push((els[i].id.clone(), container));
            });
            // all of the family's faces are loaded (a font loader is the
            // app's business): redraw synchronously
            for (text_id, container_id) in mapping {
                redraw_text_bounding_box(elements, &text_id, container_id.as_deref(), m, env);
            }
        }
        Property::TextAlign(align) => {
            let t = targets(elements, true);
            change_property_with(elements, &t, env, |els, i, env| {
                let Some(old) = els[i].text() else { return };
                let container = get_scene_container_id(els, old.container_id.as_deref());
                new_element_with(
                    &mut els[i],
                    env,
                    &Updates::new().str("textAlign", align.as_str()),
                    false,
                );
                let id = els[i].id.clone();
                redraw_text_bounding_box(els, &id, container.as_deref(), m, env);
            });
        }
        Property::VerticalAlign(align) => {
            let t = targets(elements, true);
            change_property_with(elements, &t, env, |els, i, env| {
                let Some(old) = els[i].text() else { return };
                let container = get_scene_container_id(els, old.container_id.as_deref());
                new_element_with(
                    &mut els[i],
                    env,
                    &Updates::new().str("verticalAlign", align.as_str()),
                    false,
                );
                let id = els[i].id.clone();
                redraw_text_bounding_box(els, &id, container.as_deref(), m, env);
            });
        }
        Property::Roundness(edges) => {
            let t = targets(elements, false);
            change_property_with(elements, &t, env, |els, i, env| {
                if els[i].is_elbow_arrow() {
                    return;
                }
                let roundness = match edges {
                    Edges::Round => json!({
                        "type": if is_using_adaptive_radius(els[i].type_name()) {
                            roundness_type::ADAPTIVE_RADIUS
                        } else {
                            roundness_type::PROPORTIONAL_RADIUS
                        }
                    }),
                    Edges::Sharp => serde_json::Value::Null,
                };
                new_element_with(
                    &mut els[i],
                    env,
                    &Updates::new().set("roundness", roundness),
                    false,
                );
            });
        }
        Property::Arrowhead(position, arrowhead) => {
            let t = targets(elements, false);
            change_property_with(elements, &t, env, |els, i, env| {
                if !els[i].is_linear() {
                    return;
                }
                let key = match position {
                    ArrowheadPosition::Start => "startArrowhead",
                    ArrowheadPosition::End => "endArrowhead",
                };
                let value = arrowhead
                    .as_ref()
                    .map_or(serde_json::Value::Null, |a| json!(a.as_str()));
                new_element_with(&mut els[i], env, &Updates::new().set(key, value), false);
                if els[i].is_elbow_arrow() {
                    // its route makes room for the arrowheads
                    let route = update_elbow_arrow_route(&els[i], ElementsMap::non_deleted(els));
                    let mut updates = Updates::new();
                    route.write_json(&mut updates.0);
                    new_element_with(&mut els[i], env, &updates, false);
                }
            });
        }
        Property::ArrowType(arrow_type) => {
            let t = targets(elements, false);
            change_property_with(elements, &t, env, |els, i, env| {
                change_arrow_type(els, i, *arrow_type, env)
            });
        }
    }
}

/// `app.scene.getContainerElement(text)`: the container by id, deleted
/// elements included.
fn get_scene_container_id(elements: &[Element], container_id: Option<&str>) -> Option<String> {
    let id = container_id.filter(|id| !id.is_empty())?;
    ElementsMap::new(elements).get(id).map(|c| c.id.clone())
}

/// `getBaseFontSize(textElement, elementsMap)` (`stickyNote.ts`).
fn get_base_font_size(element: &Element, elements_map: ElementsMap<'_>) -> f64 {
    let Some(t) = element.text() else {
        return f64::NAN;
    };
    if is_sticky_note_bound_text(element, elements_map) {
        t.base_font_size.unwrap_or(t.font_size)
    } else {
        t.font_size
    }
}

/// `changeFontSize(elements, appState, app, getNewFontSize)`
/// (`actionProperties.tsx`).
fn change_font_size(
    elements: &mut [Element],
    selected_ids: &HashSet<&str>,
    editing_text_id: Option<&str>,
    get_new_font_size: impl Fn(&Element, ElementsMap<'_>) -> f64,
    m: &dyn TextMeasurer,
    env: &mut dyn Env,
) {
    // the scene (the elements before the change): `app.scene` keeps the
    // original objects, `newElementWith` makes copies that aren't in it
    let prev = elements.to_vec();
    let targets = get_targets(elements, selected_ids, editing_text_id, true);
    // the texts `newElementWith` copied (the others were changed in place)
    let mut copied: Vec<usize> = Vec::new();

    for i in 0..elements.len() {
        if !targets.contains(&elements[i].id) {
            continue;
        }
        if elements[i].text().is_some() {
            let old = elements[i].clone();
            let scene_map = ElementsMap::non_deleted(elements);
            let new_font_size = get_new_font_size(&old, scene_map);
            let container = get_scene_container_id(
                elements,
                old.text().and_then(|t| t.container_id.as_deref()),
            );
            let update = if is_sticky_note_bound_text(&old, scene_map) {
                Updates::new().num(
                    "baseFontSize",
                    normalize_sticky_note_font_size(new_font_size),
                )
            } else {
                Updates::new().num("fontSize", new_font_size)
            };
            let is_copy = new_element_with(&mut elements[i], env, &update, false);
            if is_copy {
                copied.push(i);
            }
            let id = old.id.clone();
            redraw_text_bounding_box(elements, &id, container.as_deref(), m, env);
            if is_copy {
                offset_element_after_font_resize(&old, &mut elements[i], env);
            } else {
                // `newElementWith` returned the scene's object, which the
                // redraw changed: `prevElement` is `nextElement`
                let prev = elements[i].clone();
                offset_element_after_font_resize(&prev, &mut elements[i], env);
            }
        }
        if is_sticky_note(&elements[i]) {
            normalize_sticky_note(&mut elements[i], env);
        }
    }

    // Update arrow elements after text elements have been updated. Upstream
    // passes the elements from before the change, and the scene still holds
    // them for the texts that were copied: arrows follow the texts'
    // previous boxes, and changes to those stale texts are dropped.
    let selected_texts: Vec<String> = get_selected(&prev, selected_ids, true)
        .into_iter()
        .filter(|&i| prev[i].text().is_some())
        .map(|i| prev[i].id.clone())
        .collect();
    if selected_texts.is_empty() {
        return;
    }
    let mut scene: Vec<Element> = elements.to_vec();
    for &i in &copied {
        scene[i] = prev[i].clone();
    }
    for id in &selected_texts {
        update_bound_elements(&mut scene, id, None, m, env);
    }
    for (i, e) in scene.into_iter().enumerate() {
        if !copied.contains(&i) {
            elements[i] = e;
        }
    }
}

/// `offsetElementAfterFontResize(prevElement, nextElement, scene)`
/// (`actionProperties.tsx`): keeps a free, auto-sized text anchored by its
/// alignment (and vertically centered).
fn offset_element_after_font_resize(prev: &Element, next: &mut Element, env: &mut dyn Env) {
    let Some(t) = next.text() else { return };
    if t.container_id.is_some() || !t.auto_resize {
        return;
    }
    let Some(pt) = prev.text() else { return };
    let x = match pt.text_align {
        TextAlign::Left => prev.x,
        TextAlign::Center => prev.x + (prev.width - next.width) / 2.0,
        _ => prev.x + (prev.width - next.width) / 1.0,
    };
    // centering vertically is non-standard, but for Excalidraw I think
    // it makes sense
    let y = prev.y + (prev.height - next.height) / 2.0;
    mutate(next, env, &Updates::new().num("x", x).num("y", y));
}

/// The callback of `actionChangeArrowType` (`actionProperties.tsx`).
fn change_arrow_type(elements: &mut [Element], i: usize, arrow_type: ArrowType, env: &mut dyn Env) {
    if !matches!(elements[i].data, ElementData::Arrow(_)) {
        return;
    }
    let to_elbow = arrow_type == ArrowType::Elbow;
    let map = ElementsMap::non_deleted(elements);
    let el = &elements[i];
    let start_point = get_point_at_index_global_coordinates(el, 0, map);
    let end_point = get_point_at_index_global_coordinates(el, -1, map);
    let mut update = Updates::new()
        .num("x", if to_elbow { start_point[0] } else { el.x })
        .num("y", if to_elbow { start_point[1] } else { el.y })
        .set(
            "roundness",
            match arrow_type {
                ArrowType::Round => json!({ "type": roundness_type::PROPORTIONAL_RADIUS }),
                ArrowType::Sharp | ArrowType::Elbow => serde_json::Value::Null,
            },
        )
        .bool("elbowed", to_elbow)
        .num("angle", if to_elbow { 0.0 } else { el.angle });
    let points: Vec<[f64; 2]> = if to_elbow || el.is_elbow_arrow() {
        let mut moved = el.clone();
        moved.x = start_point[0];
        moved.y = start_point[1];
        moved.angle = 0.0;
        vec![
            point_from_absolute_coords(&moved, start_point, map),
            point_from_absolute_coords(&moved, end_point, map),
        ]
    } else {
        el.points().unwrap_or(&[]).to_vec()
    };
    update = update.points("points", &points);
    new_element_with(&mut elements[i], env, &update, false);

    if elements[i].is_elbow_arrow() {
        // `newElement.fixedSegments = null` (no version bump)
        if let ElementData::Arrow(a) = &mut elements[i].data {
            a.fixed_segments = Field::Null;
        }
        let map = ElementsMap::non_deleted(elements);
        let new_element = elements[i].clone();
        let start_global_point = get_point_at_index_global_coordinates(&new_element, 0, map);
        let end_global_point = get_point_at_index_global_coordinates(&new_element, -1, map);
        let linear = new_element.linear().expect("arrows are linear");

        // Inside bound ends keep their anchor within the element, only
        // orbiting ends are snapped to the outline. Returns the binding and
        // whether it is the arrow's own (unchanged) binding object.
        let to_elbow_binding = |binding: Option<&Binding>, start_or_end: StartOrEnd| {
            let binding = binding?;
            let bindable = map.get(&binding.element_id)?;
            Some(if binding.mode == BindMode::Inside {
                (binding.clone(), true)
            } else {
                (
                    Binding {
                        fixed_point: calculate_fixed_point_for_elbow_arrow_binding(
                            &new_element,
                            bindable,
                            start_or_end,
                            map,
                            Some(1.0),
                            // `appState.isBindingEnabled`
                            true,
                            true,
                        ),
                        ..binding.clone()
                    },
                    false,
                )
            })
        };
        let start = to_elbow_binding(linear.start_binding.as_ref(), StartOrEnd::Start);
        let end = to_elbow_binding(linear.end_binding.as_ref(), StartOrEnd::End);

        let route = update_elbow_arrow_points(
            &new_element,
            map,
            &ElbowArrowPointsUpdates {
                points: Some(
                    [start_global_point, end_global_point]
                        .iter()
                        .map(|p| [p[0] - new_element.x, p[1] - new_element.y])
                        .collect(),
                ),
                start_binding: Some(start.as_ref().map(|(b, _)| b.clone())),
                end_binding: Some(end.as_ref().map(|(b, _)| b.clone())),
                start_binding_is_arrows: start.as_ref().is_some_and(|(_, same)| *same),
                end_binding_is_arrows: end.as_ref().is_some_and(|(_, same)| *same),
                fixed_segments: Some(None),
                has_other_keys: false,
            },
        );

        // `{...newElement, startBinding, endBinding, ...route}` (no version bump)
        let e = &mut elements[i];
        if let Some(l) = e.linear_mut() {
            l.start_binding = start.map(|(b, _)| b);
            l.end_binding = end.map(|(b, _)| b);
        }
        route.assign_to(e);
        return;
    }

    let id = elements[i].id.clone();
    for start_or_end in [StartOrEnd::Start, StartOrEnd::End] {
        let binding = elements[i].linear().and_then(|l| match start_or_end {
            StartOrEnd::Start => l.start_binding.clone(),
            StartOrEnd::End => l.end_binding.clone(),
        });
        let Some(binding) = binding else { continue };
        if ElementsMap::non_deleted(elements)
            .get(&binding.element_id)
            .is_some()
        {
            bind_binding_element(
                elements,
                &id,
                &binding.element_id,
                binding.mode,
                start_or_end,
                None,
                env,
            );
        }
    }
}

impl Property {
    /// Parse an upstream action name (`"changeStrokeColor"`, `"changeFontSize"`,
    /// `"increaseFontSize"`, ...) and the value its `perform` receives
    /// (`{"color": "#e03131"}` for colours, `{"currentItemFontFamily": 5}` for
    /// fonts, `{"position": "start", "type": "arrow"}` for arrowheads, a bare
    /// string or number otherwise) into a [`Property`].
    pub fn from_action(action: &str, value: &serde_json::Value) -> Result<Property, String> {
        use serde_json::Value;
        let s = || {
            value
                .as_str()
                .ok_or_else(|| format!("{action}: string value"))
        };
        let n = || {
            value
                .as_f64()
                .ok_or_else(|| format!("{action}: number value"))
        };
        let color = || value["color"].as_str().map(str::to_owned).ok_or("color");
        Ok(match action {
            "changeStrokeColor" => Property::StrokeColor(color()?),
            "changeBackgroundColor" => Property::BackgroundColor(color()?),
            "changeFillStyle" => Property::FillStyle(FillStyle::parse(s()?)),
            "changeStrokeWidth" => Property::StrokeWidth(match s()? {
                "thin" => StrokeWidthKey::Thin,
                "medium" => StrokeWidthKey::Medium,
                "bold" => StrokeWidthKey::Bold,
                other => return Err(format!("stroke width {other}")),
            }),
            "changeSloppiness" => Property::Sloppiness(n()?),
            "changeStrokeStyle" => Property::StrokeStyle(StrokeStyle::parse(s()?)),
            "changeOpacity" => Property::Opacity(n()?),
            "changeFontSize" => Property::FontSize(n()?),
            "increaseFontSize" => Property::IncreaseFontSize,
            "decreaseFontSize" => Property::DecreaseFontSize,
            "changeFontFamily" => Property::FontFamily(match &value["currentItemFontFamily"] {
                Value::Number(n) => FontFamily::Id(n.as_i64().ok_or("font id")?),
                Value::String(s) => FontFamily::Name(s.clone()),
                _ => return Err("currentItemFontFamily".into()),
            }),
            "changeTextAlign" => Property::TextAlign(TextAlign::parse(s()?)),
            "changeVerticalAlign" => Property::VerticalAlign(VerticalAlign::parse(s()?)),
            "changeRoundness" => Property::Roundness(if s()? == "round" {
                Edges::Round
            } else {
                Edges::Sharp
            }),
            "changeArrowhead" => Property::Arrowhead(
                if value["position"] == "start" {
                    ArrowheadPosition::Start
                } else {
                    ArrowheadPosition::End
                },
                value["type"].as_str().map(Arrowhead::parse),
            ),
            "changeArrowType" => Property::ArrowType(match s()? {
                "sharp" => ArrowType::Sharp,
                "round" => ArrowType::Round,
                "elbow" => ArrowType::Elbow,
                other => return Err(format!("arrow type {other}")),
            }),
            other => return Err(format!("unknown action {other}")),
        })
    }
}
