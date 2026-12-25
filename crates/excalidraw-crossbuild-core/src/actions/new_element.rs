//! Element constructors: port of `packages/element/src/newElement.ts`.
//!
//! Every constructor takes the common [`ElementOpts`] (upstream's
//! `ElementConstructorOpts`, with `DEFAULT_ELEMENT_PROPS` as defaults) plus
//! type-specific options. Randomness comes from [`Env`] in upstream's order:
//! the id (`randomId()`, unless given), then the seed (`randomInteger()`,
//! unless given). New elements have `version: 1`, `versionNonce: 0` and no
//! index; [`super::insert`] gives them one.

use serde_json::Value;

use crate::env::Env;
use crate::model::{
    ArrowData, Arrowhead, BoundElement, Element, ElementData, Field, FillStyle, FixedSegment,
    FontFamily, FreedrawData, ImageCrop, ImageData, ImageStatus, JsonMap, LinearData, Point,
    Roundness, Shadow, StrokeOptions, StrokeStyle, StrokeVariability, TextAlign, TextData,
    VerticalAlign,
};
use crate::mutate::mutate_element;
use crate::rough::shape::is_transparent;
use crate::text::font::{get_font_string, get_line_height, DEFAULT_FONT_FAMILY, DEFAULT_FONT_SIZE};
use crate::text::measurements::{measure_text, normalize_text, TextMeasurer};
use crate::text::sticky_note::{DEFAULT_STICKY_NOTE_SIZE, STICKY_NOTE_MIN_SIZE};

/// `COLOR_PALETTE.black`, `DEFAULT_ELEMENT_PROPS.strokeColor`.
pub const DEFAULT_STROKE_COLOR: &str = "#1e1e1e";
/// `COLOR_PALETTE.transparent`, `DEFAULT_ELEMENT_PROPS.backgroundColor`.
pub const DEFAULT_BACKGROUND_COLOR: &str = "transparent";
/// `STROKE_WIDTH.medium`, `DEFAULT_ELEMENT_PROPS.strokeWidth`.
pub const DEFAULT_STROKE_WIDTH: f64 = 2.0;
/// `ROUGHNESS.artist`, `DEFAULT_ELEMENT_PROPS.roughness`.
pub const DEFAULT_ROUGHNESS: f64 = 1.0;
/// `DEFAULT_ELEMENT_PROPS.opacity`.
pub const DEFAULT_OPACITY: f64 = 100.0;
/// `DEFAULT_STICKY_NOTE_BG` (`common/src/colors.ts`).
pub const DEFAULT_STICKY_NOTE_BG: &str = "#ffdf6b";
/// `DEFAULT_STROKE_STREAMLINE` (`constants.ts`).
pub const DEFAULT_STROKE_STREAMLINE: f64 = 0.5;

/// `ElementConstructorOpts`: the properties every element type takes.
///
/// [`Default`] gives upstream's defaults (`DEFAULT_ELEMENT_PROPS`, zero
/// size, no groups/frame/index/roundness/bindings/link).
#[derive(Clone, Debug, PartialEq)]
pub struct ElementOpts {
    /// Upstream: `rest.id || randomId()`; an empty id counts as none.
    pub id: Option<String>,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub angle: f64,
    pub stroke_color: String,
    pub background_color: String,
    pub fill_style: FillStyle,
    pub stroke_width: f64,
    pub stroke_style: StrokeStyle,
    pub roughness: f64,
    pub opacity: f64,
    pub group_ids: Vec<String>,
    pub frame_id: Option<String>,
    pub index: Option<String>,
    pub roundness: Option<Roundness>,
    pub bound_elements: Option<Vec<BoundElement>>,
    pub link: Option<String>,
    pub locked: bool,
    /// `rest.seed ?? randomInteger()`.
    pub seed: Option<i64>,
    /// `rest.version || 1`.
    pub version: Option<i64>,
    /// `rest.versionNonce ?? 0`.
    pub version_nonce: Option<i64>,
    /// `Absent` means "now" (`getUpdatedTimestamp()`); an explicit `null`
    /// is kept (reconstructing a legacy element).
    pub created: Field<i64>,
    pub custom_data: Field<JsonMap>,
}

impl Default for ElementOpts {
    fn default() -> Self {
        Self {
            id: None,
            x: 0.0,
            y: 0.0,
            width: 0.0,
            height: 0.0,
            angle: 0.0,
            stroke_color: DEFAULT_STROKE_COLOR.into(),
            background_color: DEFAULT_BACKGROUND_COLOR.into(),
            fill_style: FillStyle::Solid,
            stroke_width: DEFAULT_STROKE_WIDTH,
            stroke_style: StrokeStyle::Solid,
            roughness: DEFAULT_ROUGHNESS,
            opacity: DEFAULT_OPACITY,
            group_ids: Vec::new(),
            frame_id: None,
            index: None,
            roundness: None,
            bound_elements: None,
            link: None,
            locked: false,
            seed: None,
            version: None,
            version_nonce: None,
            created: Field::Absent,
            custom_data: Field::Absent,
        }
    }
}

impl ElementOpts {
    /// Options at `(x, y)`, everything else default.
    pub fn at(x: f64, y: f64) -> Self {
        Self {
            x,
            y,
            ..Self::default()
        }
    }

    /// Options at `(x, y)` with a size.
    pub fn rect(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self {
            x,
            y,
            width,
            height,
            ..Self::default()
        }
    }
}

/// `_newElementBase(type, opts)`: the common part of every element.
fn new_element_base(data: ElementData, opts: &ElementOpts, env: &mut dyn Env) -> Element {
    // NOTE (upstream): logs "New element size or position is too large" for
    // coordinates beyond ±1e6; we don't log.
    let timestamp = env.now_ms();
    let id = match opts.id.as_deref() {
        Some(id) if !id.is_empty() => id.to_owned(),
        _ => env.random_id(),
    };
    let seed = match opts.seed {
        Some(seed) => seed,
        None => env.random_integer(),
    };
    Element {
        id,
        x: opts.x,
        y: opts.y,
        width: opts.width,
        height: opts.height,
        angle: opts.angle,
        stroke_color: opts.stroke_color.clone(),
        background_color: opts.background_color.clone(),
        fill_style: opts.fill_style.clone(),
        stroke_width: opts.stroke_width,
        stroke_style: opts.stroke_style.clone(),
        roughness: opts.roughness,
        opacity: opts.opacity,
        group_ids: opts.group_ids.clone(),
        frame_id: opts.frame_id.clone(),
        index: opts.index.clone(),
        roundness: opts.roundness.clone(),
        seed,
        version: opts.version.filter(|&v| v != 0).unwrap_or(1),
        version_nonce: opts.version_nonce.unwrap_or(0),
        is_deleted: false,
        bound_elements: opts.bound_elements.clone(),
        updated: timestamp,
        // Preserve explicit null when reconstructing a legacy element with its id.
        created: match &opts.created {
            Field::Absent => Field::Set(timestamp),
            other => other.clone(),
        },
        link: opts.link.clone(),
        locked: opts.locked,
        custom_data: opts.custom_data.clone(),
        data,
        extra: JsonMap::new(),
        shadow: Shadow::default(),
    }
}

/// The types [`new_element`] creates (upstream's `ExcalidrawGenericElement`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GenericElementType {
    Selection,
    Rectangle,
    Diamond,
    Ellipse,
}

/// `newElement(opts)`: a rectangle, diamond, ellipse or selection.
pub fn new_element(kind: GenericElementType, opts: &ElementOpts, env: &mut dyn Env) -> Element {
    let data = match kind {
        GenericElementType::Selection => ElementData::Selection,
        GenericElementType::Rectangle => ElementData::Rectangle,
        GenericElementType::Diamond => ElementData::Diamond,
        GenericElementType::Ellipse => ElementData::Ellipse,
    };
    new_element_base(data, opts, env)
}

/// `normalizeStickyNoteStrokeColor` (`stickyNote.ts`).
pub fn normalize_sticky_note_stroke_color(stroke_color: &str) -> String {
    if stroke_color.is_empty() || is_transparent(stroke_color) {
        DEFAULT_STROKE_COLOR.to_owned()
    } else {
        stroke_color.to_owned()
    }
}

/// `normalizeStickyNoteBackgroundColor` (`stickyNote.ts`).
pub fn normalize_sticky_note_background_color(background_color: &str) -> String {
    if background_color.is_empty() || is_transparent(background_color) {
        DEFAULT_STICKY_NOTE_BG.to_owned()
    } else {
        background_color.to_owned()
    }
}

/// `normalizeStickyNoteStyle(element)`: never-transparent colors, solid
/// fill (`newElementWith`, so a change bumps the version).
pub fn normalize_sticky_note_style(element: &mut Element, env: &mut dyn Env) {
    mutate_element(element, env, |e| {
        e.background_color = normalize_sticky_note_background_color(&e.background_color);
        e.stroke_color = normalize_sticky_note_stroke_color(&e.stroke_color);
        e.fill_style = FillStyle::Solid;
    });
}

/// `normalizeStickyNoteGeometry(element)`: minimum size and
/// `baseHeight <= height`, for a finalized sticky note.
pub fn normalize_sticky_note_geometry(element: &mut Element, env: &mut dyn Env) {
    let ElementData::StickyNote { base_height } = element.data else {
        return;
    };
    let falsy = |v: f64| v == 0.0 || v.is_nan();
    let width = js_max(element.width, STICKY_NOTE_MIN_SIZE);
    let seed = if !falsy(base_height) {
        base_height
    } else if !falsy(element.height) {
        element.height
    } else {
        DEFAULT_STICKY_NOTE_SIZE
    };
    let base_height = js_max(seed, STICKY_NOTE_MIN_SIZE);
    let height = js_max(element.height, base_height);
    mutate_element(element, env, |e| {
        e.width = width;
        e.height = height;
        e.data = ElementData::StickyNote { base_height };
    });
}

/// `normalizeStickyNote(element)`: style, then geometry.
pub fn normalize_sticky_note(element: &mut Element, env: &mut dyn Env) {
    normalize_sticky_note_style(element, env);
    normalize_sticky_note_geometry(element, env);
}

fn js_max(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else {
        a.max(b)
    }
}

/// `newStickyNoteElement(opts)`: `baseHeight` defaults to the height; the
/// style is normalized (a transparent background becomes
/// `DEFAULT_STICKY_NOTE_BG`, which bumps the version to 2), the geometry is
/// not (see [`normalize_sticky_note_geometry`]).
pub fn new_sticky_note_element(
    opts: &ElementOpts,
    base_height: Option<f64>,
    env: &mut dyn Env,
) -> Element {
    let mut element = new_element_base(ElementData::StickyNote { base_height: 0.0 }, opts, env);
    // no size inflation here (see `normalizeStickyNoteGeometry`)
    element.data = ElementData::StickyNote {
        base_height: base_height.unwrap_or(element.height),
    };
    normalize_sticky_note_style(&mut element, env);
    element
}

/// `newEmbeddableElement(opts)`.
pub fn new_embeddable_element(opts: &ElementOpts, env: &mut dyn Env) -> Element {
    new_element_base(ElementData::Embeddable, opts, env)
}

/// `newIframeElement(opts)`.
pub fn new_iframe_element(opts: &ElementOpts, env: &mut dyn Env) -> Element {
    new_element_base(ElementData::Iframe, opts, env)
}

/// `newFrameElement(opts)`: `name: opts.name || null`.
pub fn new_frame_element(opts: &ElementOpts, name: Option<&str>, env: &mut dyn Env) -> Element {
    let name = name.filter(|n| !n.is_empty()).map(str::to_owned);
    new_element_base(ElementData::Frame { name }, opts, env)
}

/// `newMagicFrameElement(opts)`.
pub fn new_magic_frame_element(
    opts: &ElementOpts,
    name: Option<&str>,
    env: &mut dyn Env,
) -> Element {
    let name = name.filter(|n| !n.is_empty()).map(str::to_owned);
    new_element_base(ElementData::MagicFrame { name }, opts, env)
}

/// `getTextAnchorRatios({textAlign, verticalAlign})`: the point of the text
/// box its alignment pins, as ratios of width/height.
pub fn get_text_anchor_ratios(text_align: &TextAlign, vertical_align: &VerticalAlign) -> Point {
    let x = match text_align {
        TextAlign::Center => 0.5,
        TextAlign::Right => 1.0,
        _ => 0.0,
    };
    let y = match vertical_align {
        VerticalAlign::Middle => 0.5,
        VerticalAlign::Bottom => 1.0,
        _ => 0.0,
    };
    [x, y]
}

/// Options of [`new_text_element`] besides [`ElementOpts`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TextOpts {
    pub text: String,
    /// Defaults to the (normalized) text.
    pub original_text: Option<String>,
    /// `opts.fontSize || DEFAULT_FONT_SIZE`.
    pub font_size: Option<f64>,
    /// `opts.fontFamily || DEFAULT_FONT_FAMILY`.
    pub font_family: Option<FontFamily>,
    /// Defaults to `left`.
    pub text_align: Option<TextAlign>,
    /// Defaults to `top`.
    pub vertical_align: Option<VerticalAlign>,
    pub container_id: Option<String>,
    /// `opts.lineHeight || getLineHeight(fontFamily)`.
    pub line_height: Option<f64>,
    /// Defaults to `true`.
    pub auto_resize: Option<bool>,
    pub label_position: Option<f64>,
    pub base_font_size: Option<f64>,
}

impl TextOpts {
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            ..Self::default()
        }
    }
}

/// `newTextElement(opts)`: measures the text and positions the box so that
/// `(x, y)` is the point its alignment pins (e.g. the center for centered,
/// middle-aligned text).
pub fn new_text_element(
    opts: &ElementOpts,
    text: &TextOpts,
    m: &dyn TextMeasurer,
    env: &mut dyn Env,
) -> Element {
    let font_family = match &text.font_family {
        Some(FontFamily::Id(0)) | None => FontFamily::Id(DEFAULT_FONT_FAMILY),
        Some(FontFamily::Name(n)) if n.is_empty() => FontFamily::Id(DEFAULT_FONT_FAMILY),
        Some(f) => f.clone(),
    };
    let font_size = text
        .font_size
        .filter(|&s| s != 0.0 && !s.is_nan())
        .unwrap_or(DEFAULT_FONT_SIZE);
    let line_height = text
        .line_height
        .filter(|&l| l != 0.0 && !l.is_nan())
        .unwrap_or_else(|| get_line_height(&font_family));
    let normalized = normalize_text(&text.text);
    let metrics = measure_text(
        &normalized,
        &get_font_string(font_size, &font_family),
        line_height,
        m,
    );
    let text_align = text.text_align.clone().unwrap_or(TextAlign::Left);
    let vertical_align = text.vertical_align.clone().unwrap_or(VerticalAlign::Top);
    let ratios = get_text_anchor_ratios(&text_align, &vertical_align);
    let offsets = [metrics.width * ratios[0], metrics.height * ratios[1]];

    let mut element = new_element_base(ElementData::Selection, opts, env);
    element.x = opts.x - offsets[0];
    element.y = opts.y - offsets[1];
    element.width = metrics.width;
    element.height = metrics.height;
    element.data = ElementData::Text(TextData {
        font_size,
        font_family,
        base_font_size: text.base_font_size,
        original_text: text
            .original_text
            .clone()
            .unwrap_or_else(|| normalized.clone()),
        text: normalized,
        text_align,
        vertical_align,
        container_id: text.container_id.clone().filter(|c| !c.is_empty()),
        auto_resize: text.auto_resize.unwrap_or(true),
        line_height,
        label_position: Field::from_option(text.label_position),
    });
    // `newElementWith(textElementProps, {})` changes nothing
    element
}

/// `newFreeDrawElement(opts)`.
pub fn new_free_draw_element(
    opts: &ElementOpts,
    points: Vec<Point>,
    pressures: Vec<f64>,
    simulate_pressure: bool,
    stroke_options: Option<StrokeOptions>,
    env: &mut dyn Env,
) -> Element {
    let stroke_options = stroke_options.unwrap_or(StrokeOptions {
        variability: StrokeVariability::Variable,
        streamline: DEFAULT_STROKE_STREAMLINE,
        extra: JsonMap::new(),
    });
    new_element_base(
        ElementData::Freedraw(FreedrawData {
            points,
            pressures,
            simulate_pressure,
            stroke_options: Field::Set(stroke_options),
        }),
        opts,
        env,
    )
}

/// `newLinearElement({type: "line", ...})`: `polygon` defaults to `false`.
///
/// DEVIATION: upstream's `newLinearElement` also creates arrows (without
/// the `elbowed` property); use [`new_arrow_element`] for those.
pub fn new_line_element(
    opts: &ElementOpts,
    points: Vec<Point>,
    polygon: bool,
    env: &mut dyn Env,
) -> Element {
    new_element_base(
        ElementData::Line {
            linear: LinearData {
                points,
                start_binding: None,
                end_binding: None,
                start_arrowhead: None,
                end_arrowhead: None,
            },
            polygon,
        },
        opts,
        env,
    )
}

/// Options of [`new_arrow_element`] besides [`ElementOpts`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ArrowOpts {
    pub points: Vec<Point>,
    pub start_arrowhead: Option<Arrowhead>,
    pub end_arrowhead: Option<Arrowhead>,
    pub elbowed: bool,
    /// Elbow arrows only; defaults to `[]`.
    pub fixed_segments: Option<Vec<FixedSegment>>,
}

/// `newArrowElement(opts)`. Elbow arrows also get `fixedSegments` and
/// `startIsSpecial`/`endIsSpecial: false`.
pub fn new_arrow_element(opts: &ElementOpts, arrow: &ArrowOpts, env: &mut dyn Env) -> Element {
    let linear = LinearData {
        points: arrow.points.clone(),
        start_binding: None,
        end_binding: None,
        start_arrowhead: arrow.start_arrowhead.clone(),
        end_arrowhead: arrow.end_arrowhead.clone(),
    };
    let data = if arrow.elbowed {
        ArrowData {
            linear,
            elbowed: true,
            fixed_segments: Field::Set(arrow.fixed_segments.clone().unwrap_or_default()),
            start_is_special: Field::Set(false),
            end_is_special: Field::Set(false),
        }
    } else {
        ArrowData {
            linear,
            elbowed: false,
            fixed_segments: Field::Absent,
            start_is_special: Field::Absent,
            end_is_special: Field::Absent,
        }
    };
    new_element_base(ElementData::Arrow(data), opts, env)
}

/// Options of [`new_image_element`] besides [`ElementOpts`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ImageOpts {
    /// Defaults to `pending`.
    pub status: Option<ImageStatus>,
    pub file_id: Option<String>,
    /// Defaults to `[1, 1]`.
    pub scale: Option<Point>,
    pub crop: Option<ImageCrop>,
}

/// `newImageElement(opts)`: the stroke color is always `transparent`.
pub fn new_image_element(opts: &ElementOpts, image: &ImageOpts, env: &mut dyn Env) -> Element {
    let mut element = new_element_base(
        ElementData::Image(ImageData {
            file_id: image.file_id.clone(),
            status: image.status.clone().unwrap_or(ImageStatus::Pending),
            scale: image.scale.unwrap_or([1.0, 1.0]),
            crop: image.crop.clone(),
        }),
        opts,
        env,
    );
    // in the future we'll support changing stroke color for some SVG elements,
    // and `transparent` will likely mean "use original colors of the image"
    element.stroke_color = "transparent".into();
    element
}

// ---------------------------------------------------------------------------
// JSON entry point (upstream-shaped options, e.g. for FFI and golden tests)
// ---------------------------------------------------------------------------

fn num(v: &Value, key: &str) -> Result<f64, String> {
    v.as_f64()
        .ok_or_else(|| format!("`{key}`: expected a number"))
}

fn string(v: &Value, key: &str) -> Result<String, String> {
    v.as_str()
        .map(str::to_owned)
        .ok_or_else(|| format!("`{key}`: expected a string"))
}

/// A value of `opts` that is present and not `undefined`-like (`null` counts
/// as present only where noted).
fn get<'a>(opts: &'a JsonMap, key: &str) -> Option<&'a Value> {
    opts.get(key)
}

/// Decodes one property the way [`Element::from_json`] does, by probing an
/// element of `type_name` that carries only it.
fn probe(type_name: &str, key: &str, value: &Value) -> Result<Element, String> {
    let mut m = JsonMap::new();
    m.insert("type".into(), Value::String(type_name.into()));
    m.insert(key.into(), value.clone());
    let element = Element::from_json(Value::Object(m)).map_err(|e| e.to_string())?;
    if element.shadow.keys().any(|k| k == key) {
        return Err(format!("`{key}`: unexpected value {value}"));
    }
    Ok(element)
}

impl ElementOpts {
    /// Upstream-shaped options (`{x, y, strokeColor, groupIds, ...}`);
    /// missing keys take the defaults.
    pub fn from_json(opts: &JsonMap) -> Result<Self, String> {
        let mut o = ElementOpts::default();
        for (key, value) in opts {
            match key.as_str() {
                "id" => o.id = value.as_str().map(str::to_owned),
                "x" => o.x = num(value, key)?,
                "y" => o.y = num(value, key)?,
                "width" => o.width = num(value, key)?,
                "height" => o.height = num(value, key)?,
                "angle" => o.angle = num(value, key)?,
                "strokeColor" => o.stroke_color = string(value, key)?,
                "backgroundColor" => o.background_color = string(value, key)?,
                "fillStyle" => o.fill_style = FillStyle::parse(&string(value, key)?),
                "strokeWidth" => o.stroke_width = num(value, key)?,
                "strokeStyle" => o.stroke_style = StrokeStyle::parse(&string(value, key)?),
                "roughness" => o.roughness = num(value, key)?,
                "opacity" => o.opacity = num(value, key)?,
                "groupIds" => o.group_ids = probe("rectangle", key, value)?.group_ids,
                "frameId" => o.frame_id = value.as_str().map(str::to_owned),
                "index" => o.index = value.as_str().map(str::to_owned),
                "roundness" => o.roundness = probe("rectangle", key, value)?.roundness,
                "boundElements" => {
                    o.bound_elements = probe("rectangle", key, value)?.bound_elements
                }
                "link" => o.link = value.as_str().map(str::to_owned),
                "locked" => o.locked = value.as_bool().ok_or("`locked`: expected a boolean")?,
                "seed" => o.seed = value.as_i64(),
                "version" => o.version = value.as_i64(),
                "versionNonce" => o.version_nonce = value.as_i64(),
                "created" => o.created = Field::from_option(value.as_i64()),
                "customData" => {
                    o.custom_data = match value {
                        Value::Null => Field::Null,
                        Value::Object(m) => Field::Set(m.clone()),
                        _ => return Err("`customData`: expected an object".into()),
                    }
                }
                _ => {}
            }
        }
        Ok(o)
    }
}

/// Creates an element of `type_name` from upstream-shaped options, calling
/// the constructor the editor uses for that type (`newElement`,
/// `newTextElement`, `newLinearElement`, `newArrowElement`,
/// `newFreeDrawElement`, `newImageElement`, `newFrameElement`,
/// `newMagicFrameElement`, `newEmbeddableElement`, `newIframeElement`,
/// `newStickyNoteElement`).
pub fn new_element_from_json(
    type_name: &str,
    opts: &JsonMap,
    m: &dyn TextMeasurer,
    env: &mut dyn Env,
) -> Result<Element, String> {
    let base = ElementOpts::from_json(opts)?;
    let points = |key: &str| -> Result<Vec<Point>, String> {
        match get(opts, key) {
            Some(v) => Ok(probe("line", "points", v)?.points().unwrap_or(&[]).to_vec()),
            None => Ok(Vec::new()),
        }
    };
    let opt_str = |key: &str| get(opts, key).and_then(Value::as_str).map(str::to_owned);

    Ok(match type_name {
        "rectangle" => new_element(GenericElementType::Rectangle, &base, env),
        "diamond" => new_element(GenericElementType::Diamond, &base, env),
        "ellipse" => new_element(GenericElementType::Ellipse, &base, env),
        "selection" => new_element(GenericElementType::Selection, &base, env),
        "embeddable" => new_embeddable_element(&base, env),
        "iframe" => new_iframe_element(&base, env),
        "frame" => new_frame_element(&base, opt_str("name").as_deref(), env),
        "magicframe" => new_magic_frame_element(&base, opt_str("name").as_deref(), env),
        "stickynote" => {
            let base_height = get(opts, "baseHeight").and_then(Value::as_f64);
            new_sticky_note_element(&base, base_height, env)
        }
        "text" => {
            let font_family = match get(opts, "fontFamily") {
                Some(v) => Some(match probe("text", "fontFamily", v)?.data {
                    ElementData::Text(t) => t.font_family,
                    _ => unreachable!(),
                }),
                None => None,
            };
            let text = TextOpts {
                text: opt_str("text").ok_or("`text`: expected a string")?,
                original_text: opt_str("originalText"),
                font_size: get(opts, "fontSize").and_then(Value::as_f64),
                font_family,
                text_align: opt_str("textAlign").map(|s| TextAlign::parse(&s)),
                vertical_align: opt_str("verticalAlign").map(|s| VerticalAlign::parse(&s)),
                container_id: opt_str("containerId"),
                line_height: get(opts, "lineHeight").and_then(Value::as_f64),
                auto_resize: get(opts, "autoResize").and_then(Value::as_bool),
                label_position: get(opts, "labelPosition").and_then(Value::as_f64),
                base_font_size: get(opts, "baseFontSize").and_then(Value::as_f64),
            };
            new_text_element(&base, &text, m, env)
        }
        "line" => {
            let polygon = get(opts, "polygon")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            new_line_element(&base, points("points")?, polygon, env)
        }
        "arrow" => {
            let arrowhead = |key: &str| {
                opt_str(key)
                    .filter(|s| !s.is_empty())
                    .map(|s| Arrowhead::parse(&s))
            };
            let fixed_segments = match get(opts, "fixedSegments") {
                Some(v) if !v.is_null() => match probe("arrow", "fixedSegments", v)?.data {
                    ElementData::Arrow(a) => a.fixed_segments.as_option().cloned(),
                    _ => unreachable!(),
                },
                _ => None,
            };
            let arrow = ArrowOpts {
                points: points("points")?,
                start_arrowhead: arrowhead("startArrowhead"),
                end_arrowhead: arrowhead("endArrowhead"),
                elbowed: get(opts, "elbowed")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                fixed_segments,
            };
            new_arrow_element(&base, &arrow, env)
        }
        "freedraw" => {
            let pressures = match get(opts, "pressures") {
                Some(v) => match probe("freedraw", "pressures", v)?.data {
                    ElementData::Freedraw(f) => f.pressures,
                    _ => unreachable!(),
                },
                None => Vec::new(),
            };
            let stroke_options = match get(opts, "strokeOptions") {
                Some(v) if !v.is_null() => match probe("freedraw", "strokeOptions", v)?.data {
                    ElementData::Freedraw(f) => f.stroke_options.as_option().cloned(),
                    _ => unreachable!(),
                },
                _ => None,
            };
            let simulate_pressure = get(opts, "simulatePressure")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            new_free_draw_element(
                &base,
                points("points")?,
                pressures,
                simulate_pressure,
                stroke_options,
                env,
            )
        }
        "image" => {
            let image = probe_image(opts)?;
            new_image_element(&base, &image, env)
        }
        other => return Err(format!("cannot create an element of type {other:?}")),
    })
}

fn probe_image(opts: &JsonMap) -> Result<ImageOpts, String> {
    let mut image = ImageOpts::default();
    if let Some(v) = opts.get("status") {
        image.status = v.as_str().map(ImageStatus::parse);
    }
    if let Some(v) = opts.get("fileId") {
        image.file_id = v.as_str().map(str::to_owned);
    }
    if let Some(v) = opts.get("scale") {
        if let ElementData::Image(i) = probe("image", "scale", v)?.data {
            image.scale = Some(i.scale);
        }
    }
    if let Some(v) = opts.get("crop").filter(|v| !v.is_null()) {
        if let ElementData::Image(i) = probe("image", "crop", v)?.data {
            image.crop = i.crop;
        }
    }
    Ok(image)
}
