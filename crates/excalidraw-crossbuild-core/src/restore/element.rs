//! Per-element restore: `restoreElement`, `restoreElementWithProperties` and
//! the type-specific migrations of `packages/excalidraw/data/restore.ts`.
//!
//! Like upstream, this works on the loose input object (raw JSON), applying
//! JS semantics (`||`, `??`, truthiness), and only then decodes the result
//! into an [`Element`]. Junk in known fields that upstream passes through is
//! kept verbatim (see [`crate::model::Shadow`]).

use std::cell::OnceCell;
use std::collections::HashMap;

use serde_json::{json, Value};

use super::js::{
    coalesce, finite_number, get, nullish, num, or, point_coord, to_number, truthy, valid_point,
};
use super::legacy_binding;
use super::link::normalize_link;
use crate::env::Env;
use crate::geometry::binding::normalize_fixed_point;
use crate::geometry::type_checks::ElementsMap;
use crate::model::{roundness_type, Element, ElementData, FontFamily, JsonMap};
use crate::mutate::{bump_version, mutate_element};
use crate::rough::jsmath;
use crate::text::font::{get_line_height, DEFAULT_FONT_FAMILY, DEFAULT_FONT_SIZE, FONT_FAMILY};
use crate::text::measurements::{js_max, split_into_lines};
use crate::text::sticky_note::{
    normalize_sticky_note_font_size, DEFAULT_STICKY_NOTE_SIZE, STICKY_NOTE_MIN_SIZE,
};

/// `MAX_LINEAR_PX` (`restore.ts`).
pub const MAX_LINEAR_PX: f64 = 75_000.0;
/// `DEFAULT_ELEMENT_PROPS.strokeColor` (`COLOR_PALETTE.black`).
pub const DEFAULT_STROKE_COLOR: &str = "#1e1e1e";
/// `DEFAULT_ELEMENT_PROPS.backgroundColor` (`COLOR_PALETTE.transparent`).
pub const DEFAULT_BACKGROUND_COLOR: &str = "transparent";
/// `DEFAULT_STICKY_NOTE_BG` (`packages/common/src/colors.ts`).
pub const DEFAULT_STICKY_NOTE_BG: &str = "#ffdf6b";
/// `DEFAULT_STROKE_STREAMLINE` (`constants.ts`).
pub const DEFAULT_STROKE_STREAMLINE: f64 = 0.5;
/// `DEFAULT_TEXT_ALIGN` (`constants.ts`).
pub const DEFAULT_TEXT_ALIGN: &str = "left";
/// `DEFAULT_VERTICAL_ALIGN` (`constants.ts`).
pub const DEFAULT_VERTICAL_ALIGN: &str = "top";

/// Upstream `restoreElement` catches any exception and drops the element.
/// This marks the places where upstream would throw.
#[derive(Debug)]
pub(crate) struct Thrown;

/// `arrayToMap` of the elements being restored (raw), plus the existing
/// (local) elements: what `repairBinding` reads for legacy bindings.
pub(crate) struct BindingContext<'a> {
    /// The raw elements being restored, by id.
    pub target: &'a HashMap<String, &'a JsonMap>,
    /// The raw elements being restored, decoded on first use (legacy
    /// bindings are measured against the raw input, as upstream does).
    pub target_elements: OnceCell<Vec<Element>>,
    pub target_raw: &'a [Value],
    pub existing: Option<&'a [Element]>,
}

impl BindingContext<'_> {
    fn decoded_targets(&self) -> &[Element] {
        self.target_elements.get_or_init(|| {
            self.target_raw
                .iter()
                .filter(|v| v.is_object())
                .filter_map(|v| Element::from_json(v.clone()).ok())
                .collect()
        })
    }
}

/// Updates passed as `extra` to `restoreElementWithProperties`, in order.
/// `None` is an explicit `undefined`.
type Extra = Vec<(&'static str, Option<Value>)>;

fn extra_get<'a>(extra: &'a Extra, key: &str) -> Option<Option<&'a Value>> {
    extra
        .iter()
        .rev()
        .find(|(k, _)| *k == key)
        .map(|(_, v)| v.as_ref())
}

/// `isUsingAdaptiveRadius` (`typeChecks.ts`).
fn is_using_adaptive_radius(t: Option<&Value>) -> bool {
    matches!(
        t.and_then(Value::as_str),
        Some("rectangle" | "embeddable" | "iframe" | "image")
    )
}

/// `restoreElementWithProperties` (`restore.ts`): fills in the base
/// properties, migrates `strokeSharpness` and `boundElementIds`, normalizes
/// negative dimensions, applies `extra` and strips legacy props.
fn restore_element_with_properties(
    element: &JsonMap,
    extra: Extra,
    env: &mut dyn Env,
) -> Result<JsonMap, Thrown> {
    let g = |k: &str| get(element, k);

    let type_ = match extra_get(&extra, "type").flatten() {
        Some(t) if truthy(Some(t)) => t.clone(),
        _ => g("type").cloned().unwrap_or(Value::Null),
    };
    // `extra.x ?? element.x ?? 0`
    let coord = |k: &str| -> Value {
        match extra_get(&extra, k).flatten() {
            Some(v) if !v.is_null() => v.clone(),
            _ => coalesce(g(k), json!(0)),
        }
    };

    let mut base: Vec<(&'static str, Value)> = Vec::with_capacity(26);
    base.push(("type", type_));
    // all elements must have version > 0 so getSceneVersion() will pick up
    // newly added elements
    base.push(("version", or(g("version"), json!(1))));
    base.push(("versionNonce", coalesce(g("versionNonce"), json!(0))));
    base.push(("index", coalesce(g("index"), Value::Null)));
    base.push(("isDeleted", coalesce(g("isDeleted"), json!(false))));
    let id = if truthy(g("id")) {
        g("id").cloned().unwrap_or(Value::Null)
    } else {
        Value::String(env.random_id())
    };
    base.push(("id", id));
    base.push(("fillStyle", or(g("fillStyle"), json!("solid"))));
    base.push(("strokeWidth", or(g("strokeWidth"), json!(2))));
    base.push(("strokeStyle", coalesce(g("strokeStyle"), json!("solid"))));
    base.push(("roughness", coalesce(g("roughness"), json!(1))));
    base.push(("opacity", coalesce(g("opacity"), json!(100))));
    base.push(("angle", or(g("angle"), json!(0))));
    base.push(("x", coord("x")));
    base.push(("y", coord("y")));
    base.push((
        "strokeColor",
        or(g("strokeColor"), json!(DEFAULT_STROKE_COLOR)),
    ));
    base.push((
        "backgroundColor",
        or(g("backgroundColor"), json!(DEFAULT_BACKGROUND_COLOR)),
    ));
    base.push(("width", or(g("width"), json!(0))));
    base.push(("height", or(g("height"), json!(0))));
    base.push(("seed", coalesce(g("seed"), json!(1))));
    base.push(("groupIds", coalesce(g("groupIds"), json!([]))));
    base.push(("frameId", coalesce(g("frameId"), Value::Null)));
    let roundness = if truthy(g("roundness")) {
        g("roundness").cloned().unwrap_or(Value::Null)
    } else if g("strokeSharpness").and_then(Value::as_str) == Some("round") {
        // for old elements that would now use adaptive radius algo,
        // use legacy algo instead
        let kind = if is_using_adaptive_radius(g("type")) {
            roundness_type::LEGACY
        } else {
            roundness_type::PROPORTIONAL_RADIUS
        };
        json!({ "type": kind })
    } else {
        Value::Null
    };
    base.push(("roundness", roundness));
    let bound_elements = if truthy(g("boundElementIds")) {
        let Some(ids) = g("boundElementIds").and_then(Value::as_array) else {
            return Err(Thrown); // `.map` of a non-array
        };
        Value::Array(
            ids.iter()
                .map(|id| json!({ "type": "arrow", "id": id }))
                .collect(),
        )
    } else {
        coalesce(g("boundElements"), json!([]))
    };
    base.push(("boundElements", bound_elements));
    let updated = match g("updated") {
        Some(v) if !v.is_null() => v.clone(),
        _ => Value::from(env.now_ms()),
    };
    base.push(("updated", updated));
    base.push(("created", coalesce(g("created"), Value::Null)));
    let link = if truthy(g("link")) {
        match g("link") {
            Some(Value::String(s)) => Value::String(normalize_link(s)),
            _ => return Err(Thrown), // `link.trim` of a non-string
        }
    } else {
        Value::Null
    };
    base.push(("link", link));
    base.push(("locked", coalesce(g("locked"), json!(false))));

    let mut ret = element.clone();
    for (k, v) in &base {
        ret.insert((*k).to_owned(), v.clone());
    }

    // getNormalizedDimensions(base)
    let base_get = |k: &str| base.iter().find(|(bk, _)| *bk == k).map(|(_, v)| v);
    let (bw, bh) = (base_get("width"), base_get("height"));
    let (bx, by) = (base_get("x"), base_get("y"));
    if to_number(bw) < 0.0 {
        let next_width = to_number(bw).abs();
        ret.insert("width".into(), num(next_width));
        ret.insert("x".into(), num(to_number(bx) - next_width));
    }
    if to_number(bh) < 0.0 {
        let next_height = to_number(bh).abs();
        ret.insert("height".into(), num(next_height));
        ret.insert("y".into(), num(to_number(by) - next_height));
    }

    for (k, v) in extra {
        match v {
            Some(v) => {
                ret.insert(k.to_owned(), v);
            }
            None => {
                ret.shift_remove(k);
            }
        }
    }

    // strip legacy props (migrated in previous steps)
    ret.shift_remove("strokeSharpness");
    ret.shift_remove("boundElementIds");
    // not an element prop, but used to leak onto linear elements
    ret.shift_remove("moveMidPointsWithElement");
    Ok(ret)
}

fn points_value(points: &[[f64; 2]]) -> Value {
    Value::Array(
        points
            .iter()
            .map(|p| json!([num(p[0]), num(p[1])]))
            .collect(),
    )
}

/// `getSizeFromPoints` (`packages/common/src/points.ts`).
fn size_from_points(points: &[[f64; 2]]) -> (f64, f64) {
    let (mut min_x, mut min_y, mut max_x, mut max_y) = (
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    );
    for p in points {
        min_x = jsmath::min(min_x, p[0]);
        max_x = jsmath::max(max_x, p[0]);
        min_y = jsmath::min(min_y, p[1]);
        max_y = jsmath::max(max_y, p[1]);
    }
    (max_x - min_x, max_y - min_y)
}

/// `restoreLinearElementPoints` (`restore.ts`): the valid points, or
/// `[[0, 0], [width, height]]` if fewer than two are valid.
fn restore_linear_element_points(
    points: Option<&Value>,
    width: Option<&Value>,
    height: Option<&Value>,
) -> Vec<[f64; 2]> {
    let restored: Vec<[f64; 2]> = points
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(valid_point).collect())
        .unwrap_or_default();
    if restored.len() < 2 {
        vec![
            [0.0, 0.0],
            [
                finite_number(width).unwrap_or(0.0),
                finite_number(height).unwrap_or(0.0),
            ],
        ]
    } else {
        restored
    }
}

/// `restoreFreedrawPoints` (`restore.ts`): valid points, with their
/// pressures kept aligned (a non-finite pressure becomes 0.5).
fn restore_freedraw_points(
    points: Option<&Value>,
    pressures: Option<&Value>,
) -> (Vec<[f64; 2]>, Vec<Value>) {
    let Some(points) = points.and_then(Value::as_array) else {
        return (Vec::new(), Vec::new());
    };
    let pressure_values: &[Value] = pressures
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice);
    let mut restored_points = Vec::new();
    let mut restored_pressures = Vec::new();
    for (index, point) in points.iter().enumerate() {
        if let Some(p) = valid_point(point) {
            restored_points.push(p);
            if let Some(pressure) = pressure_values.get(index) {
                restored_pressures.push(num(finite_number(Some(pressure)).unwrap_or(0.5)));
            }
        }
    }
    (restored_points, restored_pressures)
}

/// `restoreFreedrawStrokeOptions` (`restore.ts`).
fn restore_freedraw_stroke_options(stroke_options: Option<&Value>) -> Value {
    let options = stroke_options.and_then(Value::as_object);
    let variability = options
        .and_then(|o| o.get("variability"))
        .and_then(Value::as_str)
        .filter(|v| matches!(*v, "constant" | "variable"))
        .unwrap_or("variable");
    let streamline = finite_number(options.and_then(|o| o.get("streamline")))
        .unwrap_or(DEFAULT_STROKE_STREAMLINE);
    json!({ "variability": variability, "streamline": num(streamline) })
}

/// `getFontFamilyByName` (`restore.ts`), for the legacy `font` property only.
fn get_font_family_by_name(name: Option<&str>) -> i64 {
    name.and_then(|n| FONT_FAMILY.iter().find(|(k, _)| *k == n))
        .map_or(DEFAULT_FONT_FAMILY, |(_, id)| *id)
}

/// A raw `fontFamily` value as `getFontMetadata` would look it up.
pub(crate) fn font_family_for_metadata(v: &Value) -> FontFamily {
    match v {
        Value::String(s) => FontFamily::Name(s.clone()),
        Value::Number(n) => match n.as_f64() {
            Some(f) if f.fract() == 0.0 => FontFamily::Id(f as i64),
            // `FONT_METADATA[1.5]` is undefined: default metrics
            _ => FontFamily::Id(-1),
        },
        _ => FontFamily::Id(-1),
    }
}

/// `normalizeArrowhead` (`element/src/arrowheads.ts`).
fn normalize_arrowhead(arrowhead: Option<&Value>) -> Value {
    match arrowhead {
        None | Some(Value::Null) => Value::Null,
        Some(Value::String(s)) => Value::String(
            match s.as_str() {
                "dot" => "circle",
                "crowfoot_one" => "cardinality_one",
                "crowfoot_many" => "cardinality_many",
                "crowfoot_one_or_many" => "cardinality_one_or_many",
                other => other,
            }
            .to_owned(),
        ),
        Some(other) => other.clone(),
    }
}

/// `pointsEqual` (`@excalidraw/math`) with tolerance.
pub(crate) fn points_equal(a: [f64; 2], b: [f64; 2], tolerance: f64) -> bool {
    (a[0] - b[0]).abs() < tolerance && (a[1] - b[1]).abs() < tolerance
}

/// `isValidPolygon` (`typeChecks.ts`).
fn is_valid_polygon(points: &[[f64; 2]]) -> bool {
    points.len() > 3 && points_equal(points[0], points[points.len() - 1], 1e-4)
}

/// `handleOversizedLinearElements` (`restore.ts`): a line or arrow larger
/// than [`MAX_LINEAR_PX`] would freeze the editor when rendered; it is
/// replaced by a small deleted one.
fn handle_oversized_linear_elements(mut element: JsonMap) -> JsonMap {
    let (w, h) = (
        to_number(element.get("width")),
        to_number(element.get("height")),
    );
    if w <= MAX_LINEAR_PX && h <= MAX_LINEAR_PX {
        return element;
    }
    element.insert("x".into(), json!(0));
    element.insert("y".into(), json!(0));
    element.insert("width".into(), json!(100));
    element.insert("height".into(), json!(100));
    element.insert("points".into(), json!([[0, 0], [100, 100]]));
    element.insert("isDeleted".into(), json!(true));
    element
}

/// `LinearElementEditor.getNormalizeElementPointsAndCoords`: shifts the
/// points so the first is `[0, 0]`, moving `x`/`y` to compensate.
fn normalize_points_and_coords(points: &[[f64; 2]], x: f64, y: f64) -> (Vec<[f64; 2]>, f64, f64) {
    let [offset_x, offset_y] = points[0];
    (
        points
            .iter()
            .map(|p| [p[0] - offset_x, p[1] - offset_y])
            .collect(),
        x + offset_x,
        y + offset_y,
    )
}

/// `normalizeFixedPoint` (`element/src/binding.ts`) on a raw value: clamps
/// to ±10, nudges ratios within 1e-4 of 0.5 to 0.5001, and replaces
/// anything that is not two finite numbers by `[0.5001, 0.5001]`.
pub fn normalize_fixed_point_value(fixed_point: Option<&Value>) -> [f64; 2] {
    let parsed = fixed_point
        .and_then(Value::as_array)
        .filter(|a| a.len() == 2)
        .and_then(|a| Some([finite_number(a.first())?, finite_number(a.get(1))?]));
    match parsed {
        Some(p) => normalize_fixed_point(p),
        None => [0.5001, 0.5001],
    }
}

fn fixed_point_value(p: [f64; 2]) -> Value {
    json!([num(p[0]), num(p[1])])
}

fn is_elbow_arrow(element: &JsonMap) -> bool {
    element.get("type").and_then(Value::as_str) == Some("arrow") && truthy(element.get("elbowed"))
}

/// `repairBinding` (`restore.ts`). `element` is the arrow with its points
/// restored (`elementWithRestoredPoints`).
fn repair_binding(
    element: &JsonMap,
    binding: Option<&Value>,
    ctx: &BindingContext<'_>,
    start: bool,
) -> Value {
    if !truthy(binding) {
        return Value::Null;
    }
    // DEVIATION: spreading a non-object binding (a string, a number) is not
    // reproduced; it is treated as an empty object.
    let empty = JsonMap::new();
    let binding = binding.and_then(Value::as_object).unwrap_or(&empty);

    // elbow arrows
    if is_elbow_arrow(element) {
        let mut b = binding.clone();
        b.insert(
            "fixedPoint".into(),
            fixed_point_value(normalize_fixed_point_value(binding.get("fixedPoint"))),
        );
        b.insert("mode".into(), or(binding.get("mode"), json!("orbit")));
        return Value::Object(b);
    }

    // simple arrows, binding schema v2
    if truthy(binding.get("mode")) {
        // if latest binding schema, don't check if binding.elementId exists
        // (it's done in a separate pass)
        if truthy(binding.get("elementId")) {
            return json!({
                "elementId": binding.get("elementId"),
                "mode": binding.get("mode"),
                "fixedPoint": fixed_point_value(normalize_fixed_point_value(binding.get("fixedPoint"))),
            });
        }
        return Value::Null;
    }

    // binding schema v1 (legacy) -> attempt to migrate to v2
    let element_id = binding.get("elementId");
    let Some(key) = element_id.and_then(Value::as_str) else {
        return Value::Null;
    };
    let elements: &[Element] = if ctx.target.contains_key(key) {
        ctx.decoded_targets()
    } else {
        match ctx.existing {
            Some(existing) => existing,
            None => return Value::Null,
        }
    };
    let elements_map = ElementsMap::new(elements);
    let Some(bound_element) = elements_map.get(key) else {
        return Value::Null;
    };
    let Ok(arrow) = Element::from_json(Value::Object(element.clone())) else {
        return Value::Null;
    };
    // `safeElement`: the other end's binding, if it has an elementId, with
    // its fixedPoint normalized
    let other_raw = element.get(if start { "endBinding" } else { "startBinding" });
    let other = other_raw.and_then(Value::as_object).and_then(|b| {
        if !truthy(b.get("elementId")) {
            return None;
        }
        Some(legacy_binding::OtherBinding {
            element_id: b.get("elementId").and_then(Value::as_str).unwrap_or(""),
            fixed_point: normalize_fixed_point_value(b.get("fixedPoint")),
        })
    });
    let (mode, fixed_point) =
        legacy_binding::migrate(&arrow, other, bound_element, start, elements_map);
    json!({
        "mode": mode,
        "elementId": element_id,
        "fixedPoint": fixed_point_value(fixed_point),
    })
}

/// `restoreElement` (`restore.ts`): migrates one raw element. `None` for
/// unsupported types and for elements upstream fails to restore (it
/// catches the error and drops the element).
pub(crate) fn restore_element(
    element: &Value,
    ctx: &BindingContext<'_>,
    delete_invisible_elements: bool,
    env: &mut dyn Env,
) -> Option<Element> {
    let element = element.as_object()?;
    let restored = restore_element_json(element, ctx, env).ok()??;
    let is_text = restored.text.is_some();
    let mut out = Element::from_json(Value::Object(restored.json)).ok()?;
    if is_text {
        if let Some(text) = restored.text {
            // if empty text, mark as deleted. We keep in array for data
            // integrity purposes (collab etc.)
            if delete_invisible_elements && text.is_empty() && !restored.was_deleted {
                if let Some(t) = out.text_mut() {
                    t.original_text = text;
                }
                out.is_deleted = true;
                bump_version(&mut out, env, None);
            }
        }
    }
    if matches!(out.data, ElementData::StickyNote { .. }) {
        normalize_sticky_note(&mut out, env);
    }
    Some(out)
}

struct RestoredJson {
    json: JsonMap,
    /// For text: the restored `text`.
    text: Option<String>,
    /// For text: the restored `isDeleted` was truthy.
    was_deleted: bool,
}

fn restore_element_json(
    element: &JsonMap,
    ctx: &BindingContext<'_>,
    env: &mut dyn Env,
) -> Result<Option<RestoredJson>, Thrown> {
    let mut element = element.clone();
    let type_ = element
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    let plain = |json| {
        Ok(Some(RestoredJson {
            json,
            text: None,
            was_deleted: false,
        }))
    };

    match type_.as_str() {
        "text" => {
            // temp fix: cleanup legacy obsidian-excalidraw attribute else it'll
            // conflict when porting between the apps
            element.shift_remove("rawText");

            let mut font_size: Option<Value> = element.get("fontSize").cloned();
            // restoreFontFamily: keeps whatever the document holds
            let mut font_family: Value =
                coalesce(element.get("fontFamily"), json!(DEFAULT_FONT_FAMILY));
            if let Some(font) = element.get("font") {
                let Value::String(font) = font else {
                    return Err(Thrown); // `font.split` of a non-string
                };
                let mut parts = font.split(' ');
                let font_px = parts.next().unwrap_or("");
                font_size = Some(num(crate::text::measurements::parse_float_prefix(font_px)));
                font_family = json!(get_font_family_by_name(parts.next()));
            }
            let font_size = finite_number(font_size.as_ref()).unwrap_or(DEFAULT_FONT_SIZE);
            let text = match element.get("text") {
                Some(Value::String(s)) => s.clone(),
                _ => String::new(),
            };

            let line_height = if truthy(element.get("lineHeight")) {
                element.get("lineHeight").cloned().unwrap_or(Value::Null)
            } else {
                num(restore_line_height(
                    element.get("height"),
                    font_size,
                    &font_family,
                    &text,
                ))
            };
            let label_position = match finite_number(element.get("labelPosition")) {
                Some(p) => num(jsmath::min(jsmath::max(p, 0.0), 1.0)),
                None => Value::Null,
            };
            let base_font_size = match finite_number(element.get("baseFontSize")) {
                Some(s) => num(normalize_sticky_note_font_size(s)),
                None => Value::Null,
            };
            let extra: Extra = vec![
                ("fontSize", Some(num(font_size))),
                ("fontFamily", Some(font_family)),
                ("text", Some(Value::String(text.clone()))),
                (
                    "textAlign",
                    Some(or(element.get("textAlign"), json!(DEFAULT_TEXT_ALIGN))),
                ),
                (
                    "verticalAlign",
                    Some(or(
                        element.get("verticalAlign"),
                        json!(DEFAULT_VERTICAL_ALIGN),
                    )),
                ),
                (
                    "containerId",
                    Some(coalesce(element.get("containerId"), Value::Null)),
                ),
                (
                    "originalText",
                    Some(or(element.get("originalText"), Value::String(text.clone()))),
                ),
                (
                    "autoResize",
                    Some(coalesce(element.get("autoResize"), json!(true))),
                ),
                ("lineHeight", Some(line_height)),
                ("labelPosition", Some(label_position)),
                // only meaningful for sticky note labels; reconciled against
                // the container in `restoreStickyNotes` once bindings are
                // repaired
                ("baseFontSize", Some(base_font_size)),
            ];
            let json = restore_element_with_properties(&element, extra, env)?;
            let was_deleted = truthy(json.get("isDeleted"));
            Ok(Some(RestoredJson {
                json,
                text: Some(text),
                was_deleted,
            }))
        }
        "freedraw" => {
            let (points, pressures) =
                restore_freedraw_points(element.get("points"), element.get("pressures"));
            let extra: Extra = vec![
                ("points", Some(points_value(&points))),
                ("simulatePressure", element.get("simulatePressure").cloned()),
                (
                    "strokeOptions",
                    Some(restore_freedraw_stroke_options(
                        element.get("strokeOptions"),
                    )),
                ),
                ("pressures", Some(Value::Array(pressures))),
            ];
            plain(restore_element_with_properties(&element, extra, env)?)
        }
        "image" => {
            let extra: Extra = vec![
                ("status", Some(or(element.get("status"), json!("pending")))),
                ("fileId", element.get("fileId").cloned()),
                ("scale", Some(or(element.get("scale"), json!([1, 1])))),
                ("crop", Some(coalesce(element.get("crop"), Value::Null))),
            ];
            plain(restore_element_with_properties(&element, extra, env)?)
        }
        // "draw" is the legacy type of lines
        "line" | "draw" => {
            let start_arrowhead = normalize_arrowhead(element.get("startArrowhead"));
            let end_arrowhead = normalize_arrowhead(element.get("endArrowhead"));
            let mut x: Option<Value> = element.get("x").cloned();
            let mut y: Option<Value> = element.get("y").cloned();
            let mut points = restore_linear_element_points(
                element.get("points"),
                element.get("width"),
                element.get("height"),
            );
            if points[0][0] != 0.0 || points[0][1] != 0.0 {
                let x0 = to_number(Some(&coalesce(x.as_ref(), json!(0))));
                let y0 = to_number(Some(&coalesce(y.as_ref(), json!(0))));
                let (p, nx, ny) = normalize_points_and_coords(&points, x0, y0);
                points = p;
                x = Some(num(nx));
                y = Some(num(ny));
            }
            let (width, height) = size_from_points(&points);
            let mut extra: Extra = vec![
                ("type", Some(json!("line"))),
                ("startBinding", Some(Value::Null)),
                ("endBinding", Some(Value::Null)),
                ("startArrowhead", Some(start_arrowhead)),
                ("endArrowhead", Some(end_arrowhead)),
                ("points", Some(points_value(&points))),
                // an `undefined` x/y here overrides the default of the base
                ("x", x),
                ("y", y),
            ];
            if type_ == "line" {
                let polygon = if is_valid_polygon(&points) {
                    coalesce(element.get("polygon"), json!(false))
                } else {
                    json!(false)
                };
                extra.push(("polygon", Some(polygon)));
            }
            extra.push(("width", Some(num(width))));
            extra.push(("height", Some(num(height))));
            let restored = restore_element_with_properties(&element, extra, env)?;
            plain(handle_oversized_linear_elements(restored))
        }
        "arrow" => {
            let start_arrowhead = normalize_arrowhead(element.get("startArrowhead"));
            let end_arrowhead = match element.get("endArrowhead") {
                None => json!("arrow"),
                v => normalize_arrowhead(v),
            };
            let x = coalesce(element.get("x"), json!(0));
            let y = coalesce(element.get("y"), json!(0));
            let points = restore_linear_element_points(
                element.get("points"),
                element.get("width"),
                element.get("height"),
            );
            let mut with_restored_points = element.clone();
            with_restored_points.insert("points".into(), points_value(&points));
            with_restored_points.insert("x".into(), x.clone());
            with_restored_points.insert("y".into(), y.clone());

            let start_binding = repair_binding(
                &with_restored_points,
                element.get("startBinding"),
                ctx,
                true,
            );
            let end_binding =
                repair_binding(&with_restored_points, element.get("endBinding"), ctx, false);
            let (width, height) = size_from_points(&points);
            let mut extra: Extra = vec![
                ("type", element.get("type").cloned()),
                ("startBinding", Some(start_binding)),
                ("endBinding", Some(end_binding)),
                ("startArrowhead", Some(start_arrowhead)),
                ("endArrowhead", Some(end_arrowhead)),
                ("points", Some(points_value(&points))),
                ("x", Some(x)),
                ("y", Some(y)),
                ("elbowed", element.get("elbowed").cloned()),
                ("width", Some(num(width))),
                ("height", Some(num(height))),
            ];
            if is_elbow_arrow(&element) {
                extra.push(("elbowed", Some(json!(true))));
                let fixed_segments = element.get("fixedSegments");
                let has_segments =
                    truthy(fixed_segments.and_then(js_length).map(Value::from).as_ref());
                extra.push((
                    "fixedSegments",
                    Some(if has_segments && points.len() >= 4 {
                        fixed_segments.cloned().unwrap_or(Value::Null)
                    } else {
                        Value::Null
                    }),
                ));
                extra.push(("startIsSpecial", element.get("startIsSpecial").cloned()));
                extra.push(("endIsSpecial", element.get("endIsSpecial").cloned()));
            }
            let mut restored = restore_element_with_properties(&element, extra, env)?;

            // getNormalizeElementPointsAndCoords(restoredElement)
            let (p, nx, ny) = normalize_points_and_coords(
                &points,
                to_number(restored.get("x")),
                to_number(restored.get("y")),
            );
            if points[0] != [0.0, 0.0] {
                restored.insert("x".into(), num(nx));
                restored.insert("y".into(), num(ny));
                restored.insert("points".into(), points_value(&p));
            }
            plain(handle_oversized_linear_elements(restored))
        }
        // generic elements
        "ellipse" | "rectangle" | "diamond" | "iframe" | "embeddable" => {
            plain(restore_element_with_properties(&element, Vec::new(), env)?)
        }
        "stickynote" => {
            let base_height = if !nullish(element.get("baseHeight")) {
                element.get("baseHeight").cloned()
            } else if !nullish(element.get("maxHeight")) {
                element.get("maxHeight").cloned()
            } else {
                element.get("height").cloned()
            };
            let extra: Extra = vec![("baseHeight", base_height)];
            plain(restore_element_with_properties(&element, extra, env)?)
        }
        "magicframe" | "frame" => {
            let extra: Extra = vec![("name", Some(coalesce(element.get("name"), Value::Null)))];
            plain(restore_element_with_properties(&element, extra, env)?)
        }
        _ => Ok(None),
    }
}

/// `.length` of a JS value, as `fixedSegments?.length` reads it.
fn js_length(v: &Value) -> Option<f64> {
    match v {
        Value::Array(a) => Some(a.len() as f64),
        Value::String(s) => Some(s.encode_utf16().count() as f64),
        _ => None,
    }
}

/// `restoreLineHeight` (`restore.ts`): the line height detected from a
/// legacy text's height (`detectLineHeight`), or the font's default.
fn restore_line_height(
    height: Option<&Value>,
    font_size: f64,
    font_family: &Value,
    text: &str,
) -> f64 {
    let detected = if truthy(height) {
        let line_count = split_into_lines(text).len() as f64;
        Some(to_number(height) / line_count / font_size)
    } else {
        None
    };
    match detected {
        Some(d) if d.is_finite() && d > 0.0 => d,
        _ => get_line_height(&font_family_for_metadata(font_family)),
    }
}

/// `normalizeStickyNote` (`element/src/newElement.ts`): style invariants
/// (never-transparent colors, solid fill), then finalized geometry
/// (minimum size, `baseHeight <= height`). Each is a `newElementWith`, so
/// each bumps the version when it changes something.
fn normalize_sticky_note(element: &mut Element, env: &mut dyn Env) {
    // normalizeStickyNoteStyle
    mutate_element(element, env, |e| {
        e.background_color = normalize_sticky_note_background_color(&e.background_color);
        e.stroke_color = normalize_sticky_note_stroke_color(Some(&e.stroke_color));
        e.fill_style = crate::model::FillStyle::Solid;
    });
    // normalizeStickyNoteGeometry
    mutate_element(element, env, |e| {
        let stored = match e.data {
            ElementData::StickyNote { base_height } => base_height,
            _ => return,
        };
        let width = js_max(e.width, STICKY_NOTE_MIN_SIZE);
        // `baseHeight || height || DEFAULT_STICKY_NOTE_SIZE`
        let falsy = |v: f64| v == 0.0 || v.is_nan();
        let seed = if !falsy(stored) {
            stored
        } else if !falsy(e.height) {
            e.height
        } else {
            DEFAULT_STICKY_NOTE_SIZE
        };
        let base_height = js_max(seed, STICKY_NOTE_MIN_SIZE);
        e.width = width;
        e.height = js_max(e.height, base_height);
        e.data = ElementData::StickyNote { base_height };
    });
}

/// `normalizeStickyNoteStrokeColor` (`element/src/stickyNote.ts`).
pub(crate) fn normalize_sticky_note_stroke_color(stroke_color: Option<&str>) -> String {
    match stroke_color {
        Some(c) if !c.is_empty() && !crate::rough::shape::is_transparent(c) => c.to_owned(),
        _ => DEFAULT_STROKE_COLOR.to_owned(),
    }
}

/// `normalizeStickyNoteBackgroundColor` (`element/src/stickyNote.ts`).
fn normalize_sticky_note_background_color(background_color: &str) -> String {
    if background_color.is_empty() || crate::rough::shape::is_transparent(background_color) {
        DEFAULT_STICKY_NOTE_BG.to_owned()
    } else {
        background_color.to_owned()
    }
}

/// `isInvisiblySmallElement` (`element/src/sizeHelpers.ts`) on the raw
/// input element, as `restoreElements` calls it.
///
/// DEVIATION: for a line, arrow or freedraw without `points`, upstream throws
/// a TypeError out of `restoreElements` and the whole load fails; we treat
/// the element as not invisibly small.
pub(crate) fn is_invisibly_small_element(element: &Value) -> bool {
    const INVISIBLY_SMALL_ELEMENT_SIZE: f64 = 0.1;
    let Some(element) = element.as_object() else {
        return false;
    };
    let type_ = element.get("type").and_then(Value::as_str);
    if matches!(type_, Some("arrow" | "line" | "freedraw")) {
        let points = element.get("points");
        let len = match points.and_then(js_length) {
            Some(len) => len,
            None => return false,
        };
        return len < 2.0
            || (len == 2.0
                && type_ == Some("arrow")
                && points.and_then(Value::as_array).is_some_and(|p| {
                    let a = [point_coord(&p[0], 0), point_coord(&p[0], 1)];
                    let b = [point_coord(&p[1], 0), point_coord(&p[1], 1)];
                    points_equal(a, b, INVISIBLY_SMALL_ELEMENT_SIZE)
                }));
    }
    let is_zero = |k: &str| element.get(k).and_then(Value::as_f64) == Some(0.0);
    is_zero("width") && is_zero("height")
}
