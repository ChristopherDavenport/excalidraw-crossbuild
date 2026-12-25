//! The skeleton API: port of `convertToExcalidrawElements`
//! (`packages/element/src/transform.ts`), which builds full elements from
//! loose descriptions ("skeletons"): shapes with labels, arrows bound to
//! existing elements by id or to new shapes and text, and frames with their
//! children. Not to be confused with [`crate::transform`], which holds the
//! editor's resize and rotate operations.
//!
//! Skeletons are JSON, as upstream takes them (`cloneJSON(elementsSkeleton)`).
//! Elements are created with the editor's constructors
//! ([`crate::actions::new_element::new_element_from_json`]), so a skeleton
//! takes their options (`strokeColor`, `groupIds`, `points`, `fontSize`, ...).
//!
//! Upstream builds the elements in an `ElementStore` (a `Map` by id, in
//! insertion order) and a `Scene` holding the elements as of the first pass.
//! Here both are one vector in store order: the scene only differs from the
//! store in lacking the labels and bound shapes of the second pass, which
//! none of the lookups made through it reach.
//!
//! `renderEnvironment` is not taken: text is measured with the
//! [`TextMeasurer`] passed in.

use std::collections::{BTreeMap, HashMap};

use serde_json::Value;

use crate::actions::new_element::{new_element_from_json, normalize_sticky_note_geometry};
use crate::env::Env;
use crate::fractional_index::{sync_invalid_indices, OrderKeyError};
use crate::geometry::binding::{
    calculate_fixed_point_for_non_elbow_arrow_binding, get_bound_end_extension,
    is_end_bound_beyond_binding_area,
};
use crate::geometry::bounds::{get_arrowhead_size, get_common_bounds};
use crate::geometry::linear_element_editor::{
    get_bound_text_element_position, get_path_length, get_path_parameter_at_point,
    get_point_at_path_parameter, move_points, point_from_absolute_coords, MovePointsOptions,
    PointUpdate, PointsPositionUpdates,
};
use crate::geometry::math::{clamp, vector_from_point, vector_normalize, Point, PRECISION};
use crate::geometry::type_checks::{get_bound_text_element, is_bindable_element, ElementsMap};
use crate::geometry::{unbind_binding_element, update_bound_arrow, StartOrEnd};
use crate::model::{Arrowhead, BindMode, BoundElement, BoundElementType, Element, Field, JsonMap};
use crate::mutate::{mutate_element, size_from_points};
use crate::restore::js;
use crate::rough::jsmath;
use crate::rough::shape::is_transparent;
use crate::text::element::{redraw_text_bounding_box, DEFAULT_BOUND_TEXT_LABEL_POSITION};
use crate::text::measurements::TextMeasurer;
use crate::text::sticky_note::DEFAULT_STICKY_NOTE_SIZE;
use crate::transform::arrow_binding::{bind_binding_element, bind_binding_element_to_fixed_point};

/// `DEFAULT_LINEAR_ELEMENT_PROPS` (`transform.ts`).
const DEFAULT_LINEAR_ELEMENT_WIDTH: f64 = 100.0;
const DEFAULT_LINEAR_ELEMENT_HEIGHT: f64 = 0.0;
/// `DEFAULT_DIMENSION` (`transform.ts`).
const DEFAULT_DIMENSION: f64 = 100.0;
/// `DEFAULT_ZOOM.value`.
const DEFAULT_ZOOM: f64 = 1.0;

/// The options of [`convert_to_excalidraw_elements`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ConvertOptions {
    /// `opts.regenerateIds` (default `true`): give every skeleton a new id;
    /// ids the skeletons refer to (arrow ends, frame children) are mapped.
    pub regenerate_ids: bool,
}

impl Default for ConvertOptions {
    fn default() -> Self {
        Self {
            regenerate_ids: true,
        }
    }
}

/// Why [`convert_to_excalidraw_elements`] failed: upstream throws (or
/// crashes) in these cases.
#[derive(Debug, thiserror::Error, Clone, PartialEq)]
pub enum SkeletonError {
    /// A skeleton isn't an object, or its type isn't one of the element
    /// types. DEVIATION: upstream only logs it (`assertNever(..., true)`) and
    /// keeps the skeleton itself as the element.
    #[error("unhandled element type {0:?}")]
    UnhandledType(String),
    /// The element constructor rejected the skeleton's options (upstream
    /// crashes on some, e.g. a text without `text`).
    #[error("invalid skeleton: {0}")]
    Invalid(String),
    /// An arrow end refers to an element that can't be bound to (upstream
    /// crashes binding to it).
    #[error("unhandled arrow end type {0:?}")]
    UnhandledEndType(String),
    /// A frame's `children` lists an id no skeleton has, or isn't a list.
    #[error("{0}")]
    FrameChildren(String),
    #[error("{0}")]
    OrderKey(#[from] OrderKeyError),
}

/// `ElementStore` (`transform.ts`): elements by id in insertion order.
struct ElementStore {
    elements: Vec<Element>,
}

impl ElementStore {
    fn index_of(&self, id: &str) -> Option<usize> {
        self.elements.iter().position(|e| e.id == id)
    }

    fn get(&self, id: &str) -> Option<&Element> {
        self.index_of(id).map(|i| &self.elements[i])
    }

    /// `add(ele)`: `Map.set`, which keeps the position of an id already
    /// stored.
    fn add(&mut self, element: Element) -> usize {
        match self.index_of(&element.id) {
            Some(i) => {
                self.elements[i] = element;
                i
            }
            None => {
                self.elements.push(element);
                self.elements.len() - 1
            }
        }
    }

    /// `getElements()` / `getElementsMap()`: `syncInvalidIndices` over the
    /// stored elements.
    fn sync(&mut self, env: &mut dyn Env) -> Result<(), OrderKeyError> {
        sync_invalid_indices(&mut self.elements, env)
    }
}

/// A number as JS `||` sees it: `None` if falsy (absent, `null`, `0`,
/// `NaN`, `""`, ...). A non-number truthy value isn't a usable number
/// either.
fn truthy_number(v: Option<&Value>) -> Option<f64> {
    if js::truthy(v) {
        v.and_then(Value::as_f64)
    } else {
        None
    }
}

/// `value ?? fallback` for a number.
fn number_or(v: Option<&Value>, fallback: f64) -> f64 {
    v.and_then(Value::as_f64).unwrap_or(fallback)
}

fn num(v: f64) -> Value {
    crate::json::number(v)
}

/// `{...base, ...over}`.
fn spread(base: &JsonMap, over: &JsonMap) -> JsonMap {
    let mut m = base.clone();
    for (k, v) in over {
        m.insert(k.clone(), v.clone());
    }
    m
}

fn create(
    type_name: &str,
    opts: &JsonMap,
    m: &dyn TextMeasurer,
    env: &mut dyn Env,
) -> Result<Element, SkeletonError> {
    new_element_from_json(type_name, opts, m, env).map_err(SkeletonError::Invalid)
}

fn label_text(element: &JsonMap) -> Option<&JsonMap> {
    let label = element.get("label")?.as_object()?;
    js::truthy(label.get("text")).then_some(label)
}

/// `convertToExcalidrawElements(elementsSkeleton, opts)`
/// (`element/src/transform.ts`): the elements the skeletons describe, in
/// the order they were created (each skeleton, then the labels and arrow
/// end shapes as they were added), with fractional indices.
pub fn convert_to_excalidraw_elements(
    elements_skeleton: &[Value],
    opts: ConvertOptions,
    m: &dyn TextMeasurer,
    env: &mut dyn Env,
) -> Result<Vec<Element>, SkeletonError> {
    let mut store = ElementStore {
        elements: Vec::new(),
    };
    let mut elements_with_ids: Vec<(String, JsonMap)> = Vec::new();
    let mut old_to_new_element_id_map: HashMap<String, String> = HashMap::new();
    // getUpdatedTimestamp()
    let created = env.now_ms();

    for skeleton in elements_skeleton {
        let Some(element) = skeleton.as_object() else {
            return Err(SkeletonError::UnhandledType(skeleton.to_string()));
        };
        let mut element = element.clone();
        let original_id = element
            .get("id")
            .filter(|v| js::truthy(Some(v)))
            .map(|v| match v {
                Value::String(s) => s.clone(),
                other => other.to_string(),
            });
        if opts.regenerate_ids {
            element.insert("id".into(), Value::String(env.random_id()));
            element.insert("created".into(), Value::from(created));
        }
        let type_name = element
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        let excalidraw_element = match type_name.as_str() {
            "rectangle" | "ellipse" | "diamond" => {
                let has_label = label_text(&element).is_some();
                let size = |key: &str| {
                    if has_label && !element.contains_key(key) {
                        0.0
                    } else {
                        truthy_number(element.get(key)).unwrap_or(DEFAULT_DIMENSION)
                    }
                };
                let (width, height) = (size("width"), size("height"));
                let mut o = element.clone();
                o.insert("width".into(), num(width));
                o.insert("height".into(), num(height));
                create(&type_name, &o, m, env)?
            }
            "line" | "arrow" => {
                let width =
                    truthy_number(element.get("width")).unwrap_or(DEFAULT_LINEAR_ELEMENT_WIDTH);
                let height =
                    truthy_number(element.get("height")).unwrap_or(DEFAULT_LINEAR_ELEMENT_HEIGHT);
                let mut base = JsonMap::new();
                base.insert("width".into(), num(width));
                base.insert("height".into(), num(height));
                if type_name == "arrow" {
                    base.insert("endArrowhead".into(), Value::String("arrow".into()));
                }
                base.insert(
                    "points".into(),
                    serde_json::json!([[0, 0], [num(width), num(height)]]),
                );
                let o = spread(&base, &element);
                let mut e = create(&type_name, &o, m, env)?;
                if type_name == "arrow" {
                    // Object.assign(excalidrawElement, getSizeFromPoints(points))
                    let (w, h) = size_from_points(e.points().unwrap_or(&[]));
                    e.width = w;
                    e.height = h;
                }
                e
            }
            "text" => create("text", &element, m, env)?,
            "image" => {
                let mut base = JsonMap::new();
                base.insert(
                    "width".into(),
                    num(truthy_number(element.get("width")).unwrap_or(DEFAULT_DIMENSION)),
                );
                base.insert(
                    "height".into(),
                    num(truthy_number(element.get("height")).unwrap_or(DEFAULT_DIMENSION)),
                );
                create("image", &spread(&base, &element), m, env)?
            }
            "frame" | "magicframe" => {
                let mut base = JsonMap::new();
                base.insert("x".into(), num(0.0));
                base.insert("y".into(), num(0.0));
                create(&type_name, &spread(&base, &element), m, env)?
            }
            "freedraw" | "iframe" | "embeddable" => create(&type_name, &element, m, env)?,
            "stickynote" => {
                let width = truthy_number(element.get("width")).unwrap_or(DEFAULT_STICKY_NOTE_SIZE);
                let height =
                    truthy_number(element.get("height")).unwrap_or(DEFAULT_STICKY_NOTE_SIZE);
                let base_height = number_or(element.get("baseHeight"), height);
                let mut o = element.clone();
                o.insert("width".into(), num(width));
                o.insert("height".into(), num(height));
                o.insert("baseHeight".into(), num(base_height));
                let mut e = create("stickynote", &o, m, env)?;
                normalize_sticky_note_geometry(&mut e, env);
                e
            }
            other => return Err(SkeletonError::UnhandledType(other.to_owned())),
        };

        if store.get(&excalidraw_element.id).is_some() {
            // upstream: console.error(`Duplicate id found for ...`)
            continue;
        }
        let id = excalidraw_element.id.clone();
        store.add(excalidraw_element);
        if let Some(original_id) = original_id {
            old_to_new_element_id_map.insert(original_id, id.clone());
        }
        elements_with_ids.push((id, element));
    }

    // `const elementsMap = elementStore.getElementsMap()`, then
    // `new Scene(elementsMap)`
    store.sync(env)?;

    let mut label_points: HashMap<String, Point> = HashMap::new();
    // insertion-ordered map: text id -> arrow id
    let mut unmeasured_arrow_labels: Vec<(String, String)> = Vec::new();

    for (id, element) in &elements_with_ids {
        let type_name = element.get("type").and_then(Value::as_str).unwrap_or("");
        if !matches!(
            type_name,
            "rectangle" | "ellipse" | "diamond" | "stickynote" | "arrow"
        ) {
            continue;
        }
        let is_arrow = type_name == "arrow";
        let mut start = element.get("start").and_then(Value::as_object).cloned();
        let mut end = element.get("end").and_then(Value::as_object).cloned();
        if let Some(label) = label_text(element) {
            let text_id = bind_text_to_container(&mut store, id, label, m, env)?;
            if is_arrow {
                unmeasured_arrow_labels.push((text_id.clone(), id.clone()));
                let arrow = store.get(id).expect("stored");
                let label_position = store
                    .get(&text_id)
                    .and_then(Element::text)
                    .and_then(|t| t.label_position.as_option().copied());
                if let Some(label_position) = label_position {
                    if let Some(label_point) = get_point_at_path_parameter(
                        arrow,
                        label_position,
                        ElementsMap::new(&store.elements),
                    ) {
                        label_points.insert(text_id.clone(), label_point);
                    }
                }
                for end_opts in [&mut start, &mut end].into_iter().flatten() {
                    if let Some(old) = end_opts.get("id").filter(|v| js::truthy(Some(v))) {
                        let old = old.as_str().unwrap_or_default().to_owned();
                        if let Some(new_id) = old_to_new_element_id_map.get(&old) {
                            end_opts.insert("id".into(), Value::String(new_id.clone()));
                        }
                    }
                }
                bind_linear_element_to_element(
                    &mut store,
                    id,
                    start.as_ref(),
                    end.as_ref(),
                    m,
                    env,
                )?;
            }
        } else if is_arrow {
            for end_opts in [&mut start, &mut end].into_iter().flatten() {
                if let Some(old) = end_opts.get("id").filter(|v| js::truthy(Some(v))) {
                    let old = old.as_str().unwrap_or_default().to_owned();
                    // `Object.assign(start, { id: newStartId })`: an unknown
                    // id becomes undefined
                    match old_to_new_element_id_map.get(&old) {
                        Some(new_id) => {
                            end_opts.insert("id".into(), Value::String(new_id.clone()));
                        }
                        None => {
                            end_opts.shift_remove("id");
                        }
                    }
                }
            }
            bind_linear_element_to_element(&mut store, id, start.as_ref(), end.as_ref(), m, env)?;
        }
    }

    // scene.replaceAllElements(elementStore.getElementsMap())
    store.sync(env)?;

    // arrows whose ends could not be bound, by the element they were bound to
    let mut unbound_arrow_ids: HashMap<String, Vec<String>> = HashMap::new();
    let elements = &mut store.elements;
    for ai in 0..elements.len() {
        if elements[ai].is_deleted || !crate::geometry::type_checks::is_arrow_element(&elements[ai])
        {
            continue;
        }
        let arrow_id = elements[ai].id.clone();
        let mut extended_ends = PointsPositionUpdates::new();
        let mut extended_end_points: BTreeMap<u8, Point> = BTreeMap::new();
        for start_or_end in [StartOrEnd::Start, StartOrEnd::End] {
            let map = ElementsMap::non_deleted(elements);
            let arrow = &elements[ai];
            if !is_end_bound_beyond_binding_area(arrow, start_or_end, map, DEFAULT_ZOOM) {
                continue;
            }
            if let Some(extended_end) = get_bound_end_extension(arrow, start_or_end, map) {
                extended_end_points.insert(key(start_or_end), extended_end);
                let index = match start_or_end {
                    StartOrEnd::Start => 0,
                    StartOrEnd::End => arrow.points().map_or(0, <[_]>::len) - 1,
                };
                extended_ends.insert(
                    index,
                    PointUpdate::new(point_from_absolute_coords(arrow, extended_end, map)),
                );
                continue;
            }
            if let Some(element_id) = unbind_binding_element(elements, &arrow_id, start_or_end, env)
            {
                unbound_arrow_ids
                    .entry(element_id)
                    .or_default()
                    .push(arrow_id.clone());
            }
        }

        if !extended_ends.is_empty() {
            if elements[ai].is_elbow_arrow() {
                for start_or_end in [StartOrEnd::Start, StartOrEnd::End] {
                    let Some((target_id, mode)) = bound_target(elements, ai, start_or_end) else {
                        continue;
                    };
                    match extended_end_points.get(&key(start_or_end)) {
                        Some(&extended_end) => {
                            let map = ElementsMap::non_deleted(elements);
                            let target = map.get(&target_id).expect("bound target");
                            let fixed_point = calculate_fixed_point_for_non_elbow_arrow_binding(
                                &elements[ai],
                                target,
                                start_or_end,
                                map,
                                Some(extended_end),
                            );
                            bind_binding_element_to_fixed_point(
                                elements,
                                &arrow_id,
                                &target_id,
                                start_or_end,
                                fixed_point,
                                env,
                            );
                        }
                        None => {
                            bind_binding_element(
                                elements,
                                &arrow_id,
                                &target_id,
                                mode,
                                start_or_end,
                                None,
                                env,
                            );
                        }
                    }
                }
            }
            move_points(
                elements,
                ai,
                extended_ends,
                None,
                MovePointsOptions::default(),
                env,
            );
        }

        for start_or_end in [StartOrEnd::Start, StartOrEnd::End] {
            if let Some((target_id, mode)) = bound_target(elements, ai, start_or_end) {
                bind_binding_element(
                    elements,
                    &arrow_id,
                    &target_id,
                    mode,
                    start_or_end,
                    None,
                    env,
                );
            }
        }

        {
            let map = ElementsMap::non_deleted(elements);
            let linear = elements[ai].linear().expect("arrow");
            if ![&linear.start_binding, &linear.end_binding]
                .iter()
                .any(|b| b.as_ref().is_some_and(|b| map.get(&b.element_id).is_some()))
            {
                continue;
            }
        }

        update_bound_arrow(elements, ai, false, m, env);

        let Some(label_id) =
            get_bound_text_element(&elements[ai], ElementsMap::non_deleted(elements))
                .map(|l| l.id.clone())
        else {
            continue;
        };
        unmeasured_arrow_labels.retain(|(text_id, _)| *text_id != label_id);
        let li = ElementsMap::non_deleted(elements)
            .index_of(&label_id)
            .expect("label");
        if let Some(&label_point) = label_points.get(&label_id) {
            let map = ElementsMap::non_deleted(elements);
            if let Some(label_position) =
                get_path_parameter_at_point(&elements[ai], label_point, map)
            {
                let label_position = clamp_label_position_off_ends(
                    &elements[ai],
                    &elements[li],
                    label_position,
                    map,
                );
                mutate_element(&mut elements[li], env, |e| {
                    if let Some(t) = e.text_mut() {
                        t.label_position = Field::Set(label_position);
                    }
                });
            }
        }
        let [x, y] = get_bound_text_element_position(
            &elements[ai],
            &elements[li],
            ElementsMap::non_deleted(elements),
        );
        mutate_element(&mut elements[li], env, |e| {
            e.x = x;
            e.y = y;
        });
    }

    for (label_id, arrow_id) in &unmeasured_arrow_labels {
        redraw_text_bounding_box(&mut store.elements, label_id, Some(arrow_id), m, env);
    }

    for (id, element) in &elements_with_ids {
        let type_name = element.get("type").and_then(Value::as_str).unwrap_or("");
        if type_name != "frame" && type_name != "magicframe" {
            continue;
        }
        let Some(frame_index) = store.index_of(id) else {
            return Err(SkeletonError::FrameChildren(format!(
                "Excalidraw element with id {id} doesn't exist"
            )));
        };
        let children = element
            .get("children")
            .and_then(Value::as_array)
            .ok_or_else(|| SkeletonError::FrameChildren(format!("frame {id} has no children")))?;
        let mut children_elements: Vec<Element> = Vec::new();
        for child in children {
            let child_id = child.as_str().unwrap_or_default();
            let new_element_id = old_to_new_element_id_map.get(child_id).ok_or_else(|| {
                SkeletonError::FrameChildren(format!(
                    "Element with {child_id} wasn't mapped correctly"
                ))
            })?;
            let ci = store.index_of(new_element_id).ok_or_else(|| {
                SkeletonError::FrameChildren(format!(
                    "Frame element with id {new_element_id} doesn't exist"
                ))
            })?;
            // Object.assign(elementInFrame, { frameId: frame.id })
            store.elements[ci].frame_id = Some(id.clone());
            let bound_ids: Vec<String> = store.elements[ci]
                .bound_elements
                .iter()
                .flatten()
                .map(|b| b.id.clone())
                .chain(
                    unbound_arrow_ids
                        .get(new_element_id)
                        .into_iter()
                        .flatten()
                        .cloned(),
                )
                .collect();
            for bound_id in bound_ids {
                let bi = store.index_of(&bound_id).ok_or_else(|| {
                    SkeletonError::FrameChildren(format!(
                        "Bound element with id {bound_id} doesn't exist"
                    ))
                })?;
                store.elements[bi].frame_id = Some(id.clone());
                children_elements.push(store.elements[bi].clone());
            }
            children_elements.push(store.elements[ci].clone());
        }

        let [min_x, min_y, max_x, max_y] = get_common_bounds(&children_elements, None);
        const PADDING: f64 = 10.0;
        let (min_x, min_y) = (min_x - PADDING, min_y - PADDING);
        let (max_x, max_y) = (max_x + PADDING, max_y + PADDING);
        // `frame?.x || minX`, ...: assigned, as upstream, without a version bump
        let frame = &mut store.elements[frame_index];
        let or = |v: f64, fallback: f64| if v == 0.0 || v.is_nan() { fallback } else { v };
        frame.x = or(frame.x, min_x);
        frame.y = or(frame.y, min_y);
        frame.width = or(frame.width, max_x - min_x);
        frame.height = or(frame.height, max_y - min_y);
    }

    // elementStore.getElements()
    store.sync(env)?;
    Ok(store.elements)
}

fn key(start_or_end: StartOrEnd) -> u8 {
    match start_or_end {
        StartOrEnd::Start => 0,
        StartOrEnd::End => 1,
    }
}

/// The element the arrow's end is bound to, if it's in the scene and
/// bindable, with the binding's mode.
fn bound_target(
    elements: &[Element],
    ai: usize,
    start_or_end: StartOrEnd,
) -> Option<(String, BindMode)> {
    let linear = elements[ai].linear()?;
    let binding = match start_or_end {
        StartOrEnd::Start => linear.start_binding.as_ref(),
        StartOrEnd::End => linear.end_binding.as_ref(),
    }?;
    let target = ElementsMap::non_deleted(elements).get(&binding.element_id)?;
    is_bindable_element(target, true).then(|| (target.id.clone(), binding.mode.clone()))
}

/// `bindTextToContainer(container, textProps, scene, renderEnvironment)`
/// (`transform.ts`): creates the container's label and records it on the
/// container. Labels of shapes are measured and placed here; an arrow's is
/// measured once, along the arrow as placed. Returns the label's id.
fn bind_text_to_container(
    store: &mut ElementStore,
    container_id: &str,
    text_props: &JsonMap,
    m: &dyn TextMeasurer,
    env: &mut dyn Env,
) -> Result<String, SkeletonError> {
    let container = store.get(container_id).expect("stored container");
    let is_arrow = crate::geometry::type_checks::is_arrow_element(container);
    let is_sticky = matches!(container.data, crate::model::ElementData::StickyNote { .. });
    let props_stroke = text_props
        .get("strokeColor")
        .filter(|v| js::truthy(Some(v)))
        .and_then(Value::as_str);
    // a note and its label share one ink
    let sticky_ink = is_sticky.then(|| {
        crate::actions::new_element::normalize_sticky_note_stroke_color(match props_stroke {
            Some(c) if !is_transparent(c) => c,
            _ => &container.stroke_color,
        })
    });

    let mut o = JsonMap::new();
    o.insert("x".into(), num(0.0));
    o.insert("y".into(), num(0.0));
    o.insert("textAlign".into(), Value::String("center".into()));
    o.insert("verticalAlign".into(), Value::String("middle".into()));
    let mut o = spread(&o, text_props);
    o.insert("containerId".into(), Value::String(container_id.to_owned()));
    let stroke_color = sticky_ink
        .clone()
        .unwrap_or_else(|| props_stroke.unwrap_or(&container.stroke_color).to_owned());
    o.insert("strokeColor".into(), Value::String(stroke_color));
    let label_position = if is_arrow {
        match js::finite_number(text_props.get("labelPosition")) {
            Some(p) => num(clamp(p, 0.0, 1.0)),
            None => num(DEFAULT_BOUND_TEXT_LABEL_POSITION),
        }
    } else {
        Value::Null
    };
    o.insert("labelPosition".into(), label_position);
    if is_arrow {
        o.insert("angle".into(), num(0.0));
    }
    let text_element = create("text", &o, m, env)?;
    let text_id = text_element.id.clone();

    // Object.assign(container, {...}): no version bump
    let ci = store.index_of(container_id).expect("stored container");
    let container = &mut store.elements[ci];
    let mut bound = container.bound_elements.clone().unwrap_or_default();
    bound.push(BoundElement {
        id: text_id.clone(),
        kind: BoundElementType::Text,
    });
    container.bound_elements = Some(bound);
    if let Some(ink) = sticky_ink {
        if ink != container.stroke_color {
            container.stroke_color = ink;
        }
    }
    store.add(text_element);

    if !is_arrow {
        redraw_text_bounding_box(&mut store.elements, &text_id, Some(container_id), m, env);
    }
    Ok(text_id)
}

/// `getArrowEndShapePosition(arrow, startOrEnd, type, width, height)`
/// (`transform.ts`): where to put a `width` × `height` shape for an arrow
/// end, centered on the end segment extended past the end with the end on
/// its outline (left to right if the segment has no length).
fn get_arrow_end_shape_position(
    arrow: &Element,
    start_or_end: StartOrEnd,
    type_name: Option<&str>,
    width: f64,
    height: f64,
) -> Point {
    let points = arrow.points().unwrap_or(&[]);
    let (end_point, next_point) = match start_or_end {
        StartOrEnd::Start => (points.first().copied(), points.get(1).copied()),
        StartOrEnd::End => (
            points.last().copied(),
            points.len().checked_sub(2).map(|i| points[i]),
        ),
    };
    let end_point = end_point.unwrap_or([f64::NAN, f64::NAN]);
    let (mut dx, mut dy) = match next_point {
        Some(n) => (end_point[0] - n[0], end_point[1] - n[1]),
        None => (0.0, 0.0),
    };
    let length = jsmath::hypot(dx, dy);
    if length != 0.0 && !length.is_nan() {
        dx /= length;
        dy /= length;
    } else {
        dx = match start_or_end {
            StartOrEnd::Start => -1.0,
            StartOrEnd::End => 1.0,
        };
    }

    // from the center to the outline, along the segment
    let a = width / 2.0;
    let b = height / 2.0;
    let distance = if matches!(type_name, Some("ellipse" | "diamond")) {
        let denominator = if type_name == Some("ellipse") {
            jsmath::hypot(b * dx, a * dy)
        } else {
            b * dx.abs() + a * dy.abs()
        };
        if denominator != 0.0 && !denominator.is_nan() {
            (a * b) / denominator
        } else {
            0.0
        }
    } else {
        jsmath::min(
            if dx != 0.0 {
                a / dx.abs()
            } else {
                f64::INFINITY
            },
            if dy != 0.0 {
                b / dy.abs()
            } else {
                f64::INFINITY
            },
        )
    };

    [
        arrow.x + end_point[0] + dx * distance - a,
        arrow.y + end_point[1] + dy * distance - b,
    ]
}

/// `bindLinearElementToElement(linearElement, start, end, elementStore,
/// scene, zoom, renderEnvironment)` (`transform.ts`): creates the shapes or
/// text the arrow's `start` and `end` describe (or recreates the existing
/// elements they name, with their options applied), adds them to the store
/// and binds the arrow's ends to them.
fn bind_linear_element_to_element(
    store: &mut ElementStore,
    arrow_id: &str,
    start: Option<&JsonMap>,
    end: Option<&JsonMap>,
    m: &dyn TextMeasurer,
    env: &mut dyn Env,
) -> Result<(), SkeletonError> {
    for (start_or_end, opts) in [(StartOrEnd::Start, start), (StartOrEnd::End, end)] {
        let Some(opts) = opts else { continue };
        let width = number_or(opts.get("width"), DEFAULT_DIMENSION);
        let height = number_or(opts.get("height"), DEFAULT_DIMENSION);

        let existing_element = opts
            .get("id")
            .filter(|v| js::truthy(Some(v)))
            .and_then(Value::as_str)
            .and_then(|id| store.get(id))
            .cloned();
        // upstream: console.error when the id has no element
        let end_type: Option<String> = match &existing_element {
            Some(e) => Some(e.type_name().to_owned()),
            None => opts.get("type").and_then(Value::as_str).map(str::to_owned),
        };
        let arrow = store.get(arrow_id).expect("stored arrow");
        let position =
            get_arrow_end_shape_position(arrow, start_or_end, end_type.as_deref(), width, height);
        let end_x = truthy_number(opts.get("x")).unwrap_or(position[0]);
        let end_y = truthy_number(opts.get("y")).unwrap_or(position[1]);

        let Some(end_type) = end_type.filter(|t| !t.is_empty()) else {
            continue;
        };
        let existing_json = existing_element
            .as_ref()
            .map(|e| e.to_json().as_object().cloned().unwrap_or_default())
            .unwrap_or_default();

        let bound_element = if end_type == "text" {
            let text: Value = match &existing_element {
                Some(e) if e.text().is_some() => {
                    Value::String(e.text().map(|t| t.text.clone()).unwrap_or_default())
                }
                _ if opts.get("type").and_then(Value::as_str) == Some("text") => {
                    opts.get("text").cloned().unwrap_or(Value::Null)
                }
                _ => Value::String(String::new()),
            };
            // upstream: console.error when there is no text
            let mut base = JsonMap::new();
            base.insert("x".into(), num(end_x));
            base.insert("y".into(), num(end_y));
            base.insert("type".into(), Value::String("text".into()));
            let mut o = spread(&spread(&base, &existing_json), opts);
            o.insert("text".into(), text);
            let mut bound = create("text", &o, m, env)?;
            let arrow = store.get(arrow_id).expect("stored arrow");
            let position = get_arrow_end_shape_position(
                arrow,
                start_or_end,
                Some("text"),
                bound.width,
                bound.height,
            );
            // Object.assign(boundElement, {x, y})
            let x = truthy_number(opts.get("x"));
            let y = truthy_number(opts.get("y"));
            bound.x = match start_or_end {
                StartOrEnd::Start => x.unwrap_or(position[0]),
                StartOrEnd::End => x.unwrap_or(if existing_element.is_some() {
                    bound.x
                } else {
                    position[0]
                }),
            };
            bound.y = y.unwrap_or(position[1]);
            bound
        } else if matches!(end_type.as_str(), "rectangle" | "ellipse" | "diamond") {
            let mut base = JsonMap::new();
            base.insert("x".into(), num(end_x));
            base.insert("y".into(), num(end_y));
            base.insert("width".into(), num(width));
            base.insert("height".into(), num(height));
            let mut o = spread(&spread(&base, &existing_json), opts);
            o.insert("type".into(), Value::String(end_type.clone()));
            create(&end_type, &o, m, env)?
        } else {
            return Err(SkeletonError::UnhandledEndType(end_type));
        };

        // upstream binds first and adds the element to the store after; the
        // store is the scene here, so the element must be in it to be bound
        let bound_id = bound_element.id.clone();
        store.add(bound_element);
        bind_binding_element(
            &mut store.elements,
            arrow_id,
            &bound_id,
            BindMode::Orbit,
            start_or_end,
            None,
            env,
        );
    }
    Ok(())
}

/// `clampLabelPositionOffEnds(arrow, label, labelPosition, elementsMap)`
/// (`transform.ts`): a label point that projects onto an end of the arrow
/// as placed moves as close to it as it can while clear of the end and its
/// arrowhead.
fn clamp_label_position_off_ends(
    arrow: &Element,
    label: &Element,
    label_position: f64,
    elements_map: ElementsMap<'_>,
) -> f64 {
    if label_position > PRECISION && label_position < 1.0 - PRECISION {
        return label_position;
    }
    let length = get_path_length(arrow, elements_map);
    let margin = |from: Point, to: Point, arrowhead: Option<&Arrowhead>| {
        let [dx, dy] = vector_normalize(vector_from_point(to, from));
        (dx.abs() * label.width + dy.abs() * label.height) / 2.0
            + arrowhead.map_or(0.0, get_arrowhead_size)
    };
    let linear = arrow.linear().expect("arrow");
    let points = &linear.points;
    let n = points.len();
    let min = margin(points[0], points[1], linear.start_arrowhead.as_ref()) / length;
    let max = 1.0 - margin(points[n - 1], points[n - 2], linear.end_arrowhead.as_ref()) / length;
    if min < max {
        clamp(label_position, min, max)
    } else {
        0.5
    }
}
