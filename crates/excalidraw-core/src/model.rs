//! Typed element model.
//!
//! Mirrors `packages/element/src/types.ts`. Decoding is lossless: any JSON
//! property the model does not know is kept in [`Element::extra`] and written
//! back unchanged, and enum values we do not recognise are kept as
//! `Unknown(String)`. Decoding is *strict* about the fields it does know:
//! fill-in of defaults and repair of legacy data is the job of
//! [`crate::restore`], which runs on the raw JSON before it gets here.

use serde_json::{Map, Value};

use crate::json::number;

pub type Point = [f64; 2];
pub type JsonMap = Map<String, Value>;

/// A property that may be missing, `null`, or set. Used for the few fields
/// that are optional in the TS types, so that we write back exactly what we
/// read.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Field<T> {
    #[default]
    Absent,
    Null,
    Set(T),
}

impl<T> Field<T> {
    pub fn as_option(&self) -> Option<&T> {
        match self {
            Field::Set(v) => Some(v),
            _ => None,
        }
    }

    pub fn from_option(v: Option<T>) -> Self {
        match v {
            Some(v) => Field::Set(v),
            None => Field::Null,
        }
    }
}

macro_rules! wire_enum {
    ($(#[$meta:meta])* $name:ident { $($variant:ident => $wire:literal),* $(,)? }) => {
        $(#[$meta])*
        #[derive(Clone, Debug, PartialEq, Eq, Hash)]
        pub enum $name { $($variant,)* Unknown(String) }

        impl $name {
            pub fn as_str(&self) -> &str {
                match self { $(Self::$variant => $wire,)* Self::Unknown(v) => v }
            }
            pub fn parse(v: &str) -> Self {
                match v { $($wire => Self::$variant,)* other => Self::Unknown(other.to_owned()) }
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(self.as_str())
            }
        }
    };
}

wire_enum!(FillStyle { Hachure => "hachure", CrossHatch => "cross-hatch", Solid => "solid", Zigzag => "zigzag" });
wire_enum!(StrokeStyle { Solid => "solid", Dashed => "dashed", Dotted => "dotted" });
wire_enum!(TextAlign { Left => "left", Center => "center", Right => "right" });
wire_enum!(VerticalAlign { Top => "top", Middle => "middle", Bottom => "bottom" });
wire_enum!(ImageStatus { Pending => "pending", Saved => "saved", Error => "error" });
wire_enum!(BoundElementType { Arrow => "arrow", Text => "text" });
wire_enum!(BindMode { Inside => "inside", Orbit => "orbit", Skip => "skip" });
wire_enum!(StrokeVariability { Variable => "variable", Constant => "constant" });
wire_enum!(Arrowhead {
    Arrow => "arrow", Bar => "bar", Circle => "circle", CircleOutline => "circle_outline",
    Triangle => "triangle", TriangleOutline => "triangle_outline",
    Diamond => "diamond", DiamondOutline => "diamond_outline",
    CardinalityOne => "cardinality_one", CardinalityMany => "cardinality_many",
    CardinalityOneOrMany => "cardinality_one_or_many", CardinalityExactlyOne => "cardinality_exactly_one",
    CardinalityZeroOrOne => "cardinality_zero_or_one", CardinalityZeroOrMany => "cardinality_zero_or_many",
});

/// `ROUNDNESS` in `packages/common/src/constants.ts`.
pub mod roundness_type {
    pub const LEGACY: i64 = 1;
    pub const PROPORTIONAL_RADIUS: i64 = 2;
    pub const ADAPTIVE_RADIUS: i64 = 3;
}

#[derive(Clone, Debug, PartialEq)]
pub struct Roundness {
    pub kind: i64,
    pub value: Option<f64>,
}

/// `fontFamily`: a numeric id for built-in fonts, or `"provider:Name"`.
#[derive(Clone, Debug, PartialEq)]
pub enum FontFamily {
    Id(i64),
    Name(String),
}

/// `FONT_FAMILY` ids in `packages/common/src/constants.ts`.
pub mod font_family {
    pub const VIRGIL: i64 = 1;
    pub const HELVETICA: i64 = 2;
    pub const CASCADIA: i64 = 3;
    pub const EXCALIFONT: i64 = 5;
    pub const NUNITO: i64 = 6;
    pub const LILITA_ONE: i64 = 7;
    pub const COMIC_SHANNS: i64 = 8;
    pub const LIBERATION_SANS: i64 = 9;
    pub const ASSISTANT: i64 = 10;
}

#[derive(Clone, Debug, PartialEq)]
pub struct BoundElement {
    pub id: String,
    pub kind: BoundElementType,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Binding {
    pub element_id: String,
    /// Ratio of the target's width/height, see `getGlobalFixedPointForBindableElement`.
    pub fixed_point: Point,
    pub mode: BindMode,
    pub extra: JsonMap,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FixedSegment {
    pub start: Point,
    pub end: Point,
    pub index: i64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StrokeOptions {
    pub variability: StrokeVariability,
    pub streamline: f64,
    pub extra: JsonMap,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ImageCrop {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub natural_width: f64,
    pub natural_height: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TextData {
    pub font_size: f64,
    pub font_family: FontFamily,
    pub base_font_size: Option<f64>,
    pub text: String,
    pub text_align: TextAlign,
    pub vertical_align: VerticalAlign,
    pub container_id: Option<String>,
    pub original_text: String,
    pub auto_resize: bool,
    /// Unitless line height (multiple of `font_size`).
    pub line_height: f64,
    pub label_position: Field<f64>,
}

/// Fields shared by `line` and `arrow`.
#[derive(Clone, Debug, PartialEq)]
pub struct LinearData {
    /// Relative to the element's `x`/`y`; `points[0]` is always `[0, 0]`.
    pub points: Vec<Point>,
    pub start_binding: Option<Binding>,
    pub end_binding: Option<Binding>,
    pub start_arrowhead: Option<Arrowhead>,
    pub end_arrowhead: Option<Arrowhead>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ArrowData {
    pub linear: LinearData,
    pub elbowed: bool,
    pub fixed_segments: Field<Vec<FixedSegment>>,
    pub start_is_special: Field<bool>,
    pub end_is_special: Field<bool>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FreedrawData {
    pub points: Vec<Point>,
    pub pressures: Vec<f64>,
    pub simulate_pressure: bool,
    pub stroke_options: Field<StrokeOptions>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ImageData {
    pub file_id: Option<String>,
    pub status: ImageStatus,
    pub scale: Point,
    pub crop: Option<ImageCrop>,
}

/// The type-specific part of an element, selected by `type`.
#[derive(Clone, Debug, PartialEq)]
pub enum ElementData {
    Selection,
    Rectangle,
    Diamond,
    Ellipse,
    Embeddable,
    Iframe,
    StickyNote {
        base_height: f64,
    },
    Frame {
        name: Option<String>,
    },
    MagicFrame {
        name: Option<String>,
    },
    Image(ImageData),
    Text(TextData),
    Line {
        linear: LinearData,
        polygon: bool,
    },
    Arrow(ArrowData),
    Freedraw(FreedrawData),
    /// A `type` this library does not know; its fields stay in `extra`.
    Unknown(String),
}

impl ElementData {
    pub fn type_name(&self) -> &str {
        match self {
            ElementData::Selection => "selection",
            ElementData::Rectangle => "rectangle",
            ElementData::Diamond => "diamond",
            ElementData::Ellipse => "ellipse",
            ElementData::Embeddable => "embeddable",
            ElementData::Iframe => "iframe",
            ElementData::StickyNote { .. } => "stickynote",
            ElementData::Frame { .. } => "frame",
            ElementData::MagicFrame { .. } => "magicframe",
            ElementData::Image(_) => "image",
            ElementData::Text(_) => "text",
            ElementData::Line { .. } => "line",
            ElementData::Arrow(_) => "arrow",
            ElementData::Freedraw(_) => "freedraw",
            ElementData::Unknown(t) => t,
        }
    }
}

/// One Excalidraw element. Field names follow the JSON keys in snake_case.
#[derive(Clone, Debug, PartialEq)]
pub struct Element {
    pub id: String,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    /// Radians, clockwise, about the element's center.
    pub angle: f64,
    pub stroke_color: String,
    pub background_color: String,
    pub fill_style: FillStyle,
    pub stroke_width: f64,
    pub stroke_style: StrokeStyle,
    pub roughness: f64,
    pub opacity: f64,
    /// Innermost group first.
    pub group_ids: Vec<String>,
    pub frame_id: Option<String>,
    /// Fractional index (z-order key); `None` until assigned.
    pub index: Option<String>,
    pub roundness: Option<Roundness>,
    pub seed: i64,
    pub version: i64,
    pub version_nonce: i64,
    pub is_deleted: bool,
    pub bound_elements: Option<Vec<BoundElement>>,
    pub updated: i64,
    pub created: Field<i64>,
    pub link: Option<String>,
    pub locked: bool,
    pub custom_data: Field<JsonMap>,
    pub data: ElementData,
    /// Properties this model does not know, written back in their original order.
    pub extra: JsonMap,
    /// Known properties whose input the typed fields cannot represent exactly
    /// (missing, or of the wrong type: upstream's restore passes such values
    /// through). See [`Shadow`].
    pub shadow: Shadow,
}

/// Original JSON of known properties that were missing or malformed on input.
///
/// Decoding never rejects such input: the typed field gets a fallback (NaN
/// for numbers, as JS arithmetic on `undefined` would give; `false`, `""`,
/// `None`, empty lists otherwise) and the original is remembered here. On
/// encode, the original is written back as long as the typed field still
/// holds the fallback; once the field is edited, the new value wins.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shadow {
    /// key -> (original value, or None if the key was absent; typed encoding of the fallback)
    entries: Vec<(String, Option<Value>, Option<Value>)>,
}

impl Shadow {
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Keys that were missing or malformed on input.
    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.entries.iter().map(|(k, _, _)| k.as_str())
    }
}

impl Element {
    pub fn type_name(&self) -> &str {
        self.data.type_name()
    }

    pub fn is_linear(&self) -> bool {
        matches!(self.data, ElementData::Line { .. } | ElementData::Arrow(_))
    }

    pub fn linear(&self) -> Option<&LinearData> {
        match &self.data {
            ElementData::Line { linear, .. } => Some(linear),
            ElementData::Arrow(a) => Some(&a.linear),
            _ => None,
        }
    }

    pub fn linear_mut(&mut self) -> Option<&mut LinearData> {
        match &mut self.data {
            ElementData::Line { linear, .. } => Some(linear),
            ElementData::Arrow(a) => Some(&mut a.linear),
            _ => None,
        }
    }

    pub fn text(&self) -> Option<&TextData> {
        match &self.data {
            ElementData::Text(t) => Some(t),
            _ => None,
        }
    }

    pub fn text_mut(&mut self) -> Option<&mut TextData> {
        match &mut self.data {
            ElementData::Text(t) => Some(t),
            _ => None,
        }
    }

    pub fn arrow(&self) -> Option<&ArrowData> {
        match &self.data {
            ElementData::Arrow(a) => Some(a),
            _ => None,
        }
    }

    pub fn is_elbow_arrow(&self) -> bool {
        matches!(&self.data, ElementData::Arrow(a) if a.elbowed)
    }

    /// Points of a linear or freedraw element.
    pub fn points(&self) -> Option<&[Point]> {
        match &self.data {
            ElementData::Line { linear, .. } => Some(&linear.points),
            ElementData::Arrow(a) => Some(&a.linear.points),
            ElementData::Freedraw(f) => Some(&f.points),
            _ => None,
        }
    }

    pub fn points_mut(&mut self) -> Option<&mut Vec<Point>> {
        match &mut self.data {
            ElementData::Line { linear, .. } => Some(&mut linear.points),
            ElementData::Arrow(a) => Some(&mut a.linear.points),
            ElementData::Freedraw(f) => Some(&mut f.points),
            _ => None,
        }
    }

    /// Text element bound inside this container, if any (`boundElements` entry of type text).
    pub fn bound_text_id(&self) -> Option<&str> {
        self.bound_elements
            .as_ref()?
            .iter()
            .find(|b| b.kind == BoundElementType::Text)
            .map(|b| b.id.as_str())
    }
}

// ---------------------------------------------------------------------------
// Decoding
// ---------------------------------------------------------------------------

#[derive(Debug, thiserror::Error, PartialEq)]
#[error("element {id:?}: `{field}`: expected {expected}")]
pub struct DecodeError {
    pub id: String,
    pub field: String,
    pub expected: &'static str,
}

/// Pulls known keys out of an element's JSON object; what is left over
/// becomes `extra`. Missing or malformed values are recorded as shadowed and
/// replaced by a fallback.
struct Reader {
    map: JsonMap,
    shadowed: Vec<(String, Option<Value>)>,
}

impl Reader {
    fn take(&mut self, key: &str) -> Option<Value> {
        self.map.shift_remove(key)
    }

    fn shadow<T>(&mut self, key: &str, original: Option<Value>, fallback: T) -> T {
        self.shadowed.push((key.to_owned(), original));
        fallback
    }

    /// Take `key` and convert it; on failure, shadow it and use `fallback`.
    fn get<T>(&mut self, key: &str, fallback: T, f: impl FnOnce(&Value) -> Option<T>) -> T {
        match self.take(key) {
            Some(v) => match f(&v) {
                Some(t) => t,
                None => self.shadow(key, Some(v), fallback),
            },
            None => self.shadow(key, None, fallback),
        }
    }

    /// Like [`Reader::get`] but `null` is a valid value (`None`).
    fn get_nullable<T>(&mut self, key: &str, f: impl FnOnce(&Value) -> Option<T>) -> Option<T> {
        match self.take(key) {
            Some(Value::Null) => None,
            Some(v) => match f(&v) {
                Some(t) => Some(t),
                None => self.shadow(key, Some(v), None),
            },
            None => self.shadow(key, None, None),
        }
    }

    fn f64(&mut self, key: &str) -> f64 {
        self.get(key, f64::NAN, Value::as_f64)
    }

    fn opt_f64(&mut self, key: &str) -> Option<f64> {
        self.get_nullable(key, Value::as_f64)
    }

    fn i64(&mut self, key: &str) -> i64 {
        self.get(key, 0, as_integer)
    }

    fn bool(&mut self, key: &str) -> bool {
        self.get(key, false, Value::as_bool)
    }

    fn string(&mut self, key: &str) -> String {
        self.get(key, String::new(), |v| v.as_str().map(str::to_owned))
    }

    fn opt_string(&mut self, key: &str) -> Option<String> {
        self.get_nullable(key, |v| v.as_str().map(str::to_owned))
    }

    /// Optional property: absence is represented by `Field::Absent`, not shadowed.
    fn field<T>(&mut self, key: &str, f: impl FnOnce(&Value) -> Option<T>) -> Field<T> {
        match self.take(key) {
            None => Field::Absent,
            Some(Value::Null) => Field::Null,
            Some(v) => match f(&v) {
                Some(t) => Field::Set(t),
                None => self.shadow(key, Some(v), Field::Absent),
            },
        }
    }

    fn points(&mut self, key: &str) -> Vec<Point> {
        self.get(key, Vec::new(), |v| {
            v.as_array()?
                .iter()
                .map(parse_point)
                .collect::<Option<Vec<_>>>()
        })
    }

    fn binding(&mut self, key: &str) -> Option<Binding> {
        self.get_nullable(key, |v| parse_binding(v.as_object()?.clone()))
    }

    fn arrowhead(&mut self, key: &str) -> Option<Arrowhead> {
        self.get_nullable(key, |v| v.as_str().map(Arrowhead::parse))
    }

    fn linear(&mut self) -> LinearData {
        LinearData {
            points: self.points("points"),
            start_binding: self.binding("startBinding"),
            end_binding: self.binding("endBinding"),
            start_arrowhead: self.arrowhead("startArrowhead"),
            end_arrowhead: self.arrowhead("endArrowhead"),
        }
    }
}

fn as_integer(v: &Value) -> Option<i64> {
    v.as_i64()
        .or_else(|| v.as_f64().filter(|f| f.fract() == 0.0).map(|f| f as i64))
}

pub(crate) fn parse_point(v: &Value) -> Option<Point> {
    let a = v.as_array()?;
    if a.len() != 2 {
        return None;
    }
    Some([a[0].as_f64()?, a[1].as_f64()?])
}

pub(crate) fn parse_binding(mut m: JsonMap) -> Option<Binding> {
    let element_id = m.shift_remove("elementId")?.as_str()?.to_owned();
    let fixed_point = parse_point(&m.shift_remove("fixedPoint")?)?;
    let mode = BindMode::parse(m.shift_remove("mode")?.as_str()?);
    Some(Binding {
        element_id,
        fixed_point,
        mode,
        extra: m,
    })
}

pub(crate) fn parse_fixed_segments(v: Value) -> Option<Vec<FixedSegment>> {
    v.as_array()?
        .iter()
        .map(|s| {
            Some(FixedSegment {
                start: parse_point(s.get("start")?)?,
                end: parse_point(s.get("end")?)?,
                index: s.get("index")?.as_i64()?,
            })
        })
        .collect()
}

fn parse_stroke_options(v: Value) -> Option<StrokeOptions> {
    let Value::Object(mut m) = v else { return None };
    Some(StrokeOptions {
        variability: StrokeVariability::parse(m.shift_remove("variability")?.as_str()?),
        streamline: m.shift_remove("streamline")?.as_f64()?,
        extra: m,
    })
}

fn parse_crop(v: &Value) -> Option<ImageCrop> {
    Some(ImageCrop {
        x: v.get("x")?.as_f64()?,
        y: v.get("y")?.as_f64()?,
        width: v.get("width")?.as_f64()?,
        height: v.get("height")?.as_f64()?,
        natural_width: v.get("naturalWidth")?.as_f64()?,
        natural_height: v.get("naturalHeight")?.as_f64()?,
    })
}

impl Element {
    /// Decode an element. Never fails on a missing or malformed known
    /// property (see [`Shadow`]); fails only if `value` is not an object.
    /// Legacy data is migrated by [`crate::restore`], not here.
    pub fn from_json(value: Value) -> Result<Element, DecodeError> {
        let Value::Object(map) = value else {
            return Err(DecodeError {
                id: String::new(),
                field: String::new(),
                expected: "object",
            });
        };
        let mut r = Reader {
            map,
            shadowed: Vec::new(),
        };

        let id = r.string("id");
        let type_name = r.string("type");
        let x = r.f64("x");
        let y = r.f64("y");
        let width = r.f64("width");
        let height = r.f64("height");
        let angle = r.f64("angle");
        let stroke_color = r.string("strokeColor");
        let background_color = r.string("backgroundColor");
        let fill_style = r.get("fillStyle", FillStyle::Unknown(String::new()), |v| {
            v.as_str().map(FillStyle::parse)
        });
        let stroke_width = r.f64("strokeWidth");
        let stroke_style = r.get("strokeStyle", StrokeStyle::Unknown(String::new()), |v| {
            v.as_str().map(StrokeStyle::parse)
        });
        let roughness = r.f64("roughness");
        let opacity = r.f64("opacity");
        let group_ids = r.get("groupIds", Vec::new(), |v| {
            v.as_array()?
                .iter()
                .map(|g| g.as_str().map(str::to_owned))
                .collect::<Option<Vec<_>>>()
        });
        let frame_id = r.opt_string("frameId");
        let index = r.opt_string("index");
        let roundness = r.get_nullable("roundness", |v| {
            Some(Roundness {
                kind: v.get("type").and_then(as_integer)?,
                value: v.get("value").and_then(Value::as_f64),
            })
        });
        let seed = r.i64("seed");
        let version = r.i64("version");
        let version_nonce = r.i64("versionNonce");
        let is_deleted = r.bool("isDeleted");
        let bound_elements = r.get_nullable("boundElements", |v| {
            v.as_array()?
                .iter()
                .map(|b| {
                    Some(BoundElement {
                        id: b.get("id")?.as_str()?.to_owned(),
                        kind: BoundElementType::parse(b.get("type")?.as_str()?),
                    })
                })
                .collect::<Option<Vec<_>>>()
        });
        let updated = r.i64("updated");
        let created = r.field("created", as_integer);
        let link = r.opt_string("link");
        let locked = r.bool("locked");
        let custom_data = r.field("customData", |v| v.as_object().cloned());

        let data = match type_name.as_str() {
            "selection" => ElementData::Selection,
            "rectangle" => ElementData::Rectangle,
            "diamond" => ElementData::Diamond,
            "ellipse" => ElementData::Ellipse,
            "embeddable" => ElementData::Embeddable,
            "iframe" => ElementData::Iframe,
            "stickynote" => ElementData::StickyNote {
                base_height: r.f64("baseHeight"),
            },
            "frame" => ElementData::Frame {
                name: r.opt_string("name"),
            },
            "magicframe" => ElementData::MagicFrame {
                name: r.opt_string("name"),
            },
            "image" => ElementData::Image(ImageData {
                file_id: r.opt_string("fileId"),
                status: r.get("status", ImageStatus::Unknown(String::new()), |v| {
                    v.as_str().map(ImageStatus::parse)
                }),
                scale: r.get("scale", [1.0, 1.0], parse_point),
                crop: r.get_nullable("crop", parse_crop),
            }),
            "text" => ElementData::Text(TextData {
                font_size: r.f64("fontSize"),
                font_family: r.get("fontFamily", FontFamily::Id(0), |v| match v {
                    Value::Number(_) => as_integer(v).map(FontFamily::Id),
                    Value::String(s) => Some(FontFamily::Name(s.clone())),
                    _ => None,
                }),
                base_font_size: r.opt_f64("baseFontSize"),
                text: r.string("text"),
                text_align: r.get("textAlign", TextAlign::Unknown(String::new()), |v| {
                    v.as_str().map(TextAlign::parse)
                }),
                vertical_align: r.get(
                    "verticalAlign",
                    VerticalAlign::Unknown(String::new()),
                    |v| v.as_str().map(VerticalAlign::parse),
                ),
                container_id: r.opt_string("containerId"),
                original_text: r.string("originalText"),
                auto_resize: r.bool("autoResize"),
                line_height: r.f64("lineHeight"),
                label_position: r.field("labelPosition", Value::as_f64),
            }),
            "line" => {
                let linear = r.linear();
                ElementData::Line {
                    linear,
                    polygon: r.bool("polygon"),
                }
            }
            "arrow" => {
                let linear = r.linear();
                ElementData::Arrow(ArrowData {
                    linear,
                    elbowed: r.bool("elbowed"),
                    fixed_segments: r.field("fixedSegments", |v| parse_fixed_segments(v.clone())),
                    start_is_special: r.field("startIsSpecial", Value::as_bool),
                    end_is_special: r.field("endIsSpecial", Value::as_bool),
                })
            }
            "freedraw" => ElementData::Freedraw(FreedrawData {
                points: r.points("points"),
                pressures: r.get("pressures", Vec::new(), |v| {
                    v.as_array()?
                        .iter()
                        .map(Value::as_f64)
                        .collect::<Option<Vec<_>>>()
                }),
                simulate_pressure: r.bool("simulatePressure"),
                stroke_options: r.field("strokeOptions", |v| parse_stroke_options(v.clone())),
            }),
            other => ElementData::Unknown(other.to_owned()),
        };

        let Reader {
            map: extra,
            shadowed,
        } = r;
        let mut element = Element {
            id,
            x,
            y,
            width,
            height,
            angle,
            stroke_color,
            background_color,
            fill_style,
            stroke_width,
            stroke_style,
            roughness,
            opacity,
            group_ids,
            frame_id,
            index,
            roundness,
            seed,
            version,
            version_nonce,
            is_deleted,
            bound_elements,
            updated,
            created,
            link,
            locked,
            custom_data,
            data,
            extra,
            shadow: Shadow::default(),
        };
        if !shadowed.is_empty() {
            let typed = element.to_json_typed();
            element.shadow.entries = shadowed
                .into_iter()
                .map(|(k, original)| {
                    let fallback = typed.get(&k).cloned();
                    (k, original, fallback)
                })
                .collect();
        }
        Ok(element)
    }
}

// ---------------------------------------------------------------------------
// Encoding
// ---------------------------------------------------------------------------

fn point(p: &Point) -> Value {
    Value::Array(vec![number(p[0]), number(p[1])])
}

fn points(ps: &[Point]) -> Value {
    Value::Array(ps.iter().map(point).collect())
}

/// JSON of `points`, as an element update carries them.
pub fn points_json(ps: &[Point]) -> Value {
    points(ps)
}

/// JSON of a `startBinding`/`endBinding` value (`null` for `None`).
pub fn binding_json(b: Option<&Binding>) -> Value {
    binding(&b.cloned())
}

fn opt_string(v: &Option<String>) -> Value {
    v.as_ref()
        .map(|s| Value::String(s.clone()))
        .unwrap_or(Value::Null)
}

fn put_field<T>(m: &mut JsonMap, key: &str, f: &Field<T>, enc: impl FnOnce(&T) -> Value) {
    match f {
        Field::Absent => {}
        Field::Null => {
            m.insert(key.to_owned(), Value::Null);
        }
        Field::Set(v) => {
            m.insert(key.to_owned(), enc(v));
        }
    }
}

fn binding(b: &Option<Binding>) -> Value {
    match b {
        None => Value::Null,
        Some(b) => {
            let mut m = JsonMap::new();
            m.insert("elementId".into(), Value::String(b.element_id.clone()));
            m.insert("fixedPoint".into(), point(&b.fixed_point));
            m.insert("mode".into(), Value::String(b.mode.as_str().to_owned()));
            for (k, v) in &b.extra {
                m.insert(k.clone(), v.clone());
            }
            Value::Object(m)
        }
    }
}

fn arrowhead(a: &Option<Arrowhead>) -> Value {
    a.as_ref()
        .map(|a| Value::String(a.as_str().to_owned()))
        .unwrap_or(Value::Null)
}

fn put_linear(m: &mut JsonMap, l: &LinearData) {
    m.insert("points".into(), points(&l.points));
    m.insert("startBinding".into(), binding(&l.start_binding));
    m.insert("endBinding".into(), binding(&l.end_binding));
    m.insert("startArrowhead".into(), arrowhead(&l.start_arrowhead));
    m.insert("endArrowhead".into(), arrowhead(&l.end_arrowhead));
}

impl Element {
    /// Encode to a JSON object. Key order follows upstream's `newElement`,
    /// then type-specific keys, then unknown keys in their original order.
    /// Shadowed properties (see [`Shadow`]) are written as they were read
    /// unless the typed field has been changed since.
    pub fn to_json(&self) -> Value {
        let mut m = self.to_json_typed();
        for (key, original, fallback) in &self.shadow.entries {
            if m.get(key) != fallback.as_ref() {
                continue; // edited since decode: the typed value wins
            }
            match original {
                Some(v) => {
                    m.insert(key.clone(), v.clone());
                }
                None => {
                    m.shift_remove(key);
                }
            }
        }
        Value::Object(m)
    }

    fn to_json_typed(&self) -> JsonMap {
        let mut m = JsonMap::new();
        let s = |v: &str| Value::String(v.to_owned());
        m.insert("id".into(), s(&self.id));
        m.insert("type".into(), s(self.type_name()));
        m.insert("x".into(), number(self.x));
        m.insert("y".into(), number(self.y));
        m.insert("width".into(), number(self.width));
        m.insert("height".into(), number(self.height));
        m.insert("angle".into(), number(self.angle));
        m.insert("strokeColor".into(), s(&self.stroke_color));
        m.insert("backgroundColor".into(), s(&self.background_color));
        m.insert("fillStyle".into(), s(self.fill_style.as_str()));
        m.insert("strokeWidth".into(), number(self.stroke_width));
        m.insert("strokeStyle".into(), s(self.stroke_style.as_str()));
        m.insert("roughness".into(), number(self.roughness));
        m.insert("opacity".into(), number(self.opacity));
        m.insert(
            "groupIds".into(),
            Value::Array(self.group_ids.iter().map(|g| s(g)).collect()),
        );
        m.insert("frameId".into(), opt_string(&self.frame_id));
        m.insert("index".into(), opt_string(&self.index));
        m.insert(
            "roundness".into(),
            match &self.roundness {
                None => Value::Null,
                Some(r) => {
                    let mut rm = JsonMap::new();
                    rm.insert("type".into(), Value::from(r.kind));
                    if let Some(v) = r.value {
                        rm.insert("value".into(), number(v));
                    }
                    Value::Object(rm)
                }
            },
        );
        m.insert("seed".into(), Value::from(self.seed));
        m.insert("version".into(), Value::from(self.version));
        m.insert("versionNonce".into(), Value::from(self.version_nonce));
        m.insert("isDeleted".into(), Value::Bool(self.is_deleted));
        m.insert(
            "boundElements".into(),
            match &self.bound_elements {
                None => Value::Null,
                Some(b) => Value::Array(
                    b.iter()
                        .map(|b| {
                            let mut bm = JsonMap::new();
                            bm.insert("id".into(), s(&b.id));
                            bm.insert("type".into(), s(b.kind.as_str()));
                            Value::Object(bm)
                        })
                        .collect(),
                ),
            },
        );
        m.insert("updated".into(), Value::from(self.updated));
        put_field(&mut m, "created", &self.created, |v| Value::from(*v));
        m.insert("link".into(), opt_string(&self.link));
        m.insert("locked".into(), Value::Bool(self.locked));
        put_field(&mut m, "customData", &self.custom_data, |v| {
            Value::Object(v.clone())
        });

        match &self.data {
            ElementData::Selection
            | ElementData::Rectangle
            | ElementData::Diamond
            | ElementData::Ellipse
            | ElementData::Embeddable
            | ElementData::Iframe
            | ElementData::Unknown(_) => {}
            ElementData::StickyNote { base_height } => {
                m.insert("baseHeight".into(), number(*base_height));
            }
            ElementData::Frame { name } | ElementData::MagicFrame { name } => {
                m.insert("name".into(), opt_string(name));
            }
            ElementData::Image(img) => {
                m.insert("fileId".into(), opt_string(&img.file_id));
                m.insert("status".into(), s(img.status.as_str()));
                m.insert("scale".into(), point(&img.scale));
                m.insert(
                    "crop".into(),
                    match &img.crop {
                        None => Value::Null,
                        Some(c) => {
                            let mut cm = JsonMap::new();
                            cm.insert("x".into(), number(c.x));
                            cm.insert("y".into(), number(c.y));
                            cm.insert("width".into(), number(c.width));
                            cm.insert("height".into(), number(c.height));
                            cm.insert("naturalWidth".into(), number(c.natural_width));
                            cm.insert("naturalHeight".into(), number(c.natural_height));
                            Value::Object(cm)
                        }
                    },
                );
            }
            ElementData::Text(t) => {
                m.insert("fontSize".into(), number(t.font_size));
                m.insert(
                    "fontFamily".into(),
                    match &t.font_family {
                        FontFamily::Id(id) => Value::from(*id),
                        FontFamily::Name(n) => s(n),
                    },
                );
                m.insert(
                    "baseFontSize".into(),
                    t.base_font_size.map(number).unwrap_or(Value::Null),
                );
                m.insert("text".into(), s(&t.text));
                m.insert("textAlign".into(), s(t.text_align.as_str()));
                m.insert("verticalAlign".into(), s(t.vertical_align.as_str()));
                m.insert("containerId".into(), opt_string(&t.container_id));
                m.insert("originalText".into(), s(&t.original_text));
                m.insert("autoResize".into(), Value::Bool(t.auto_resize));
                m.insert("lineHeight".into(), number(t.line_height));
                put_field(&mut m, "labelPosition", &t.label_position, |v| number(*v));
            }
            ElementData::Line { linear, polygon } => {
                put_linear(&mut m, linear);
                m.insert("polygon".into(), Value::Bool(*polygon));
            }
            ElementData::Arrow(a) => {
                put_linear(&mut m, &a.linear);
                m.insert("elbowed".into(), Value::Bool(a.elbowed));
                put_field(&mut m, "fixedSegments", &a.fixed_segments, |segs| {
                    Value::Array(
                        segs.iter()
                            .map(|seg| {
                                let mut sm = JsonMap::new();
                                sm.insert("start".into(), point(&seg.start));
                                sm.insert("end".into(), point(&seg.end));
                                sm.insert("index".into(), Value::from(seg.index));
                                Value::Object(sm)
                            })
                            .collect(),
                    )
                });
                put_field(&mut m, "startIsSpecial", &a.start_is_special, |v| {
                    Value::Bool(*v)
                });
                put_field(&mut m, "endIsSpecial", &a.end_is_special, |v| {
                    Value::Bool(*v)
                });
            }
            ElementData::Freedraw(f) => {
                m.insert("points".into(), points(&f.points));
                m.insert(
                    "pressures".into(),
                    Value::Array(f.pressures.iter().map(|p| number(*p)).collect()),
                );
                m.insert("simulatePressure".into(), Value::Bool(f.simulate_pressure));
                put_field(&mut m, "strokeOptions", &f.stroke_options, |o| {
                    let mut om = JsonMap::new();
                    om.insert("variability".into(), s(o.variability.as_str()));
                    om.insert("streamline".into(), number(o.streamline));
                    for (k, v) in &o.extra {
                        om.insert(k.clone(), v.clone());
                    }
                    Value::Object(om)
                });
            }
        }

        for (k, v) in &self.extra {
            m.insert(k.clone(), v.clone());
        }
        m
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn rect() -> Value {
        json!({
            "id": "r1", "type": "rectangle", "x": 10, "y": 20.5, "width": 100, "height": 50,
            "angle": 0, "strokeColor": "#1e1e1e", "backgroundColor": "transparent",
            "fillStyle": "solid", "strokeWidth": 2, "strokeStyle": "solid", "roughness": 1,
            "opacity": 100, "groupIds": [], "frameId": null, "index": "a0",
            "roundness": {"type": 3}, "seed": 123, "version": 4, "versionNonce": 99,
            "isDeleted": false, "boundElements": [{"id": "a1", "type": "arrow"}],
            "updated": 1700000000000i64, "link": null, "locked": false,
            "someFutureField": {"nested": [1, 2]}
        })
    }

    #[test]
    fn round_trips_known_and_unknown_fields() {
        let input = rect();
        let el = Element::from_json(input.clone()).unwrap();
        assert_eq!(el.x, 10.0);
        assert_eq!(
            el.extra.get("someFutureField"),
            Some(&json!({"nested": [1, 2]}))
        );
        assert_eq!(el.to_json(), input);
    }

    #[test]
    fn round_trips_arrow() {
        let mut v = rect();
        let m = v.as_object_mut().unwrap();
        m.insert("type".into(), json!("arrow"));
        m.insert("points".into(), json!([[0, 0], [50.5, 10]]));
        m.insert(
            "startBinding".into(),
            json!({"elementId": "r2", "fixedPoint": [0.5, 1], "mode": "orbit"}),
        );
        m.insert("endBinding".into(), Value::Null);
        m.insert("startArrowhead".into(), Value::Null);
        m.insert("endArrowhead".into(), json!("arrow"));
        m.insert("elbowed".into(), json!(false));
        let el = Element::from_json(v.clone()).unwrap();
        assert!(el.is_linear());
        assert_eq!(el.linear().unwrap().points[1], [50.5, 10.0]);
        let out = el.to_json();
        for (k, val) in v.as_object().unwrap() {
            assert_eq!(out.get(k), Some(val), "key {k}");
        }
    }

    #[test]
    fn keeps_malformed_and_missing_fields_until_edited() {
        let mut v = rect();
        v["height"] = json!("unknown");
        v.as_object_mut().unwrap().shift_remove("locked");
        let mut el = Element::from_json(v.clone()).unwrap();
        assert!(el.height.is_nan());
        assert!(!el.locked);
        assert_eq!(el.shadow.keys().collect::<Vec<_>>(), ["height", "locked"]);
        assert_eq!(el.to_json(), v);

        el.height = 40.0;
        let out = el.to_json();
        assert_eq!(out["height"], json!(40));
        assert!(out.get("locked").is_none());
    }
}
