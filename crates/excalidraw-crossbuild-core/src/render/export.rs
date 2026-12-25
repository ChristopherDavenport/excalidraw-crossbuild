//! Image export (`packages/excalidraw/scene/export.ts`): the shared
//! `configExportDimension`, SVG (`exportScene({ type: "svg" })` →
//! `exportToSvg`), and PNG (`exportToCanvas`, and the scene `exportToBlob`
//! embeds), with the pixels painted and encoded by the host.

use std::collections::HashMap;

use serde_json::Value;

use super::color::{apply_dark_mode_filter, remove_dark_mode_filter};
use super::display_list::{build_display_list, DisplayList, DisplayListConfig};
use super::static_svg::{frame_style, FrameRendering, SvgRenderConfig, SvgRenderContext};
use super::svg::SvgDocument;
use crate::actions::frame::{get_frame_like_elements, get_root_elements};
use crate::actions::new_element::{new_text_element, ElementOpts, TextOpts};
use crate::embed::encode_svg_base64_payload;
use crate::env::Env;
use crate::geometry::bounds::{get_common_bounds, get_element_absolute_coords};
use crate::geometry::frame::get_elements_overlapping_frame;
use crate::geometry::type_checks::{is_frame_like_element, ElementsMap};
use crate::model::JsonMap;
use crate::model::{font_family, Element, ElementData, FontFamily};
use crate::mutate::mutate_element;
use crate::restore::{restore_app_state, restore_elements, RestoreOptions};
use crate::rough::jsmath::{self, number_to_string as s};
use crate::scene::Scene;
use crate::text::font::get_font_string;
use crate::text::measurements::{get_line_width, TextMeasurer};

/// `DEFAULT_EXPORT_PADDING` (`constants.ts`).
pub const DEFAULT_EXPORT_PADDING: f64 = 10.0;
/// `DEFAULT_SMALLEST_EXPORT_SIZE` (`export.ts`).
const DEFAULT_SMALLEST_EXPORT_SIZE: f64 = 20.0;
/// `COLOR_WHITE` (`colors.ts`).
const COLOR_WHITE: &str = "#ffffff";
/// `SVG_NS`.
pub const SVG_NS: &str = "http://www.w3.org/2000/svg";

/// `config.canvasBackgroundColor`.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum CanvasBackground {
    /// `undefined`: the scene's `viewBackgroundColor`.
    #[default]
    Scene,
    /// `false`: no background.
    Transparent,
    /// A CSS color (an empty one counts as `Scene`).
    Color(String),
}

/// `config.fit`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fit {
    None,
    Contain,
}

/// `config.origin`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    Canvas,
    Content,
}

/// `config.position`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Position {
    Center,
    TopLeft,
}

/// `config.frames`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FramesConfig {
    pub name: Option<bool>,
    pub outline: Option<bool>,
    pub clip: Option<bool>,
}

/// `ExportToSvgConfig` (`export.ts`), plus what upstream reads from the
/// environment (`isTestEnv()`, `Date.now()`, `window.location.origin`).
#[derive(Clone, Debug)]
pub struct ExportConfig {
    /// `theme === "dark"`.
    pub dark: bool,
    pub canvas_background_color: CanvasBackground,
    pub padding: Option<f64>,
    /// DEVIATION: upstream also takes a function of the unscaled size.
    pub scale: Option<f64>,
    pub x: Option<f64>,
    pub y: Option<f64>,
    pub width: Option<f64>,
    pub height: Option<f64>,
    pub max_width_or_height: Option<f64>,
    pub width_or_height: Option<f64>,
    pub fit: Option<Fit>,
    pub origin: Option<Origin>,
    pub position: Option<Position>,
    pub frames: Option<FramesConfig>,
    /// Export only this frame (and what is visible in it), clipped to it.
    pub exporting_frame: Option<Element>,
    /// Embed the scene in `<metadata>` (`embedScene`).
    pub embed_scene: bool,
    /// `skipInliningFonts`: leave out the `@font-face` rules of an SVG
    /// export (see [`export_to_svg_with_font_faces`]).
    pub skip_inlining_fonts: bool,
    pub reuse_images: bool,
    pub render_embeddables: bool,
    /// `isTestEnv()`: tag each element's node with `data-id`.
    pub test_data_ids: bool,
    /// `Date.now()`, for sticky-note date labels.
    pub now_ms: f64,
    /// The local time zone's offset from UTC in minutes, for sticky-note
    /// date labels.
    pub utc_offset_minutes: f64,
    /// The embedded scene's `source` (`window.location.origin` upstream).
    pub source: Option<String>,
}

impl Default for ExportConfig {
    fn default() -> Self {
        Self {
            dark: false,
            canvas_background_color: CanvasBackground::Scene,
            padding: None,
            scale: None,
            x: None,
            y: None,
            width: None,
            height: None,
            max_width_or_height: None,
            width_or_height: None,
            fit: None,
            origin: None,
            position: None,
            frames: None,
            exporting_frame: None,
            embed_scene: false,
            skip_inlining_fonts: false,
            reuse_images: true,
            render_embeddables: false,
            test_data_ids: false,
            now_ms: 0.0,
            utc_offset_minutes: 0.0,
            source: None,
        }
    }
}

impl ExportConfig {
    /// Reads upstream's JSON config (`theme`, `canvasBackgroundColor`,
    /// `padding`, `scale`, `x`, `y`, `width`, `height`, `maxWidthOrHeight`,
    /// `widthOrHeight`, `fit`, `origin`, `position`, `frames`, `embedScene`,
    /// `skipInliningFonts`, `reuseImages`, `renderEmbeddables`) onto
    /// `self`. Unknown keys and values of the wrong type are ignored.
    pub fn apply_json(&mut self, config: &JsonMap) {
        let num = |k: &str| config.get(k).and_then(Value::as_f64);
        let boolean = |k: &str| config.get(k).and_then(Value::as_bool);
        let string = |k: &str| config.get(k).and_then(Value::as_str);
        if let Some(t) = string("theme") {
            self.dark = t == "dark";
        }
        match config.get("canvasBackgroundColor") {
            Some(Value::Bool(false)) => {
                self.canvas_background_color = CanvasBackground::Transparent
            }
            Some(Value::String(c)) => {
                self.canvas_background_color = CanvasBackground::Color(c.clone());
            }
            _ => {}
        }
        self.padding = num("padding").or(self.padding);
        self.scale = num("scale").or(self.scale);
        self.x = num("x").or(self.x);
        self.y = num("y").or(self.y);
        self.width = num("width").or(self.width);
        self.height = num("height").or(self.height);
        self.max_width_or_height = num("maxWidthOrHeight").or(self.max_width_or_height);
        self.width_or_height = num("widthOrHeight").or(self.width_or_height);
        match string("fit") {
            Some("none") => self.fit = Some(Fit::None),
            Some("contain") => self.fit = Some(Fit::Contain),
            _ => {}
        }
        match string("origin") {
            Some("canvas") => self.origin = Some(Origin::Canvas),
            Some("content") => self.origin = Some(Origin::Content),
            _ => {}
        }
        match string("position") {
            Some("center") => self.position = Some(Position::Center),
            Some("topLeft") => self.position = Some(Position::TopLeft),
            _ => {}
        }
        if let Some(f) = config.get("frames").and_then(Value::as_object) {
            self.frames = Some(FramesConfig {
                name: f.get("name").and_then(Value::as_bool),
                outline: f.get("outline").and_then(Value::as_bool),
                clip: f.get("clip").and_then(Value::as_bool),
            });
        }
        self.embed_scene = boolean("embedScene").unwrap_or(self.embed_scene);
        self.skip_inlining_fonts = boolean("skipInliningFonts").unwrap_or(self.skip_inlining_fonts);
        self.reuse_images = boolean("reuseImages").unwrap_or(self.reuse_images);
        self.render_embeddables = boolean("renderEmbeddables").unwrap_or(self.render_embeddables);
    }
}

/// `clampPadding(padding, targets)` (`export.ts`).
fn clamp_padding(padding: f64, targets: &[f64]) -> f64 {
    let mut m = padding;
    for t in targets {
        m = jsmath::min(m, (t - DEFAULT_SMALLEST_EXPORT_SIZE) / 2.0);
    }
    jsmath::max(0.0, m)
}

/// `getFrameRenderingConfig(exportingFrame, frames)` (`export.ts`).
fn get_frame_rendering_config(
    exporting_frame: bool,
    frames: Option<FramesConfig>,
) -> FrameRendering {
    let f = frames.unwrap_or_default();
    FrameRendering {
        enabled: true,
        outline: if exporting_frame {
            false
        } else {
            f.outline.unwrap_or(true)
        },
        name: if exporting_frame {
            false
        } else {
            f.name.unwrap_or(true)
        },
        clip: if exporting_frame {
            true
        } else {
            f.clip.unwrap_or(true)
        },
    }
}

/// `getFrameLikeTitle(element)` (`frame.ts`).
pub fn get_frame_like_title(element: &Element) -> String {
    match &element.data {
        ElementData::Frame { name: Some(n) } | ElementData::MagicFrame { name: Some(n) } => {
            n.clone()
        }
        ElementData::Frame { .. } => "Frame".into(),
        _ => "AI Frame".into(),
    }
}

/// `truncateText(element, maxWidth)` (`export.ts`).
fn truncate_text(
    mut element: Element,
    max_width: f64,
    m: &dyn TextMeasurer,
    env: &mut dyn Env,
) -> Element {
    if element.width <= max_width {
        return element;
    }
    let Some(t) = element.text() else {
        return element;
    };
    let font = get_font_string(t.font_size, &t.font_family);
    let mut text = t.text.clone();
    if get_line_width(&text, &font, m) > max_width {
        let units: Vec<u16> = text.encode_utf16().collect();
        let mut truncated = String::new();
        for i in (0..=units.len()).rev() {
            // DEVIATION: a cut inside a surrogate pair leaves a lone
            // surrogate upstream; we write U+FFFD
            let new_text = format!("{}...", String::from_utf16_lossy(&units[..i]));
            if get_line_width(&new_text, &font, m) <= max_width {
                truncated = new_text;
                break;
            }
        }
        text = truncated;
    }
    // newElementWith(element, { text, width: maxWidth })
    mutate_element(&mut element, env, |e| {
        if let Some(t) = e.text_mut() {
            t.text = text;
        }
        e.width = max_width;
    });
    element
}

/// `addFrameLabelsAsTextElements(elements, opts)` (`export.ts`).
fn add_frame_labels_as_text_elements(
    elements: &[Element],
    dark: bool,
    m: &dyn TextMeasurer,
    env: &mut dyn Env,
) -> Vec<Element> {
    let mut next = Vec::with_capacity(elements.len());
    for element in elements {
        if is_frame_like_element(element) {
            let stroke_color = if dark {
                // the renderer applies the dark mode filter to element
                // colors, so revert it upfront
                remove_dark_mode_filter(frame_style::NAME_COLOR_DARK_THEME)
            } else {
                frame_style::NAME_COLOR_LIGHT_THEME.to_owned()
            };
            let mut text_element = new_text_element(
                &ElementOpts {
                    x: element.x,
                    y: element.y - frame_style::NAME_OFFSET_Y,
                    stroke_color,
                    ..ElementOpts::default()
                },
                &TextOpts {
                    font_family: Some(FontFamily::Id(font_family::HELVETICA)),
                    font_size: Some(frame_style::NAME_FONT_SIZE),
                    line_height: Some(frame_style::NAME_LINE_HEIGHT),
                    ..TextOpts::new(get_frame_like_title(element))
                },
                m,
                env,
            );
            text_element.y -= text_element.height;
            next.push(truncate_text(text_element, element.width, m, env));
        }
        next.push(element.clone());
    }
    next
}

/// `getCanvasSize(elements)` (`export.ts`): `[x, y, width, height]`.
fn get_canvas_size(elements: &[Element]) -> [f64; 4] {
    let [min_x, min_y, max_x, max_y] = get_common_bounds(elements, None);
    [min_x, min_y, (min_x - max_x).abs(), (min_y - max_y).abs()]
}

/// What `exportToSvg` produces.
#[derive(Clone, Debug)]
pub struct SvgExport {
    pub document: SvgDocument,
    pub root: super::svg::NodeId,
    pub width: f64,
    pub height: f64,
}

impl SvgExport {
    /// `serializeSvg(svg)`.
    pub fn to_svg_string(&self) -> String {
        self.document.serialize(self.root)
    }
}

/// What `configExportDimension` returns (`export.ts`): the restored
/// elements, what is drawn, and the export's geometry.
#[derive(Clone, Debug)]
pub struct ExportDimensions {
    /// The restored, non-deleted elements (what `embedScene` embeds).
    pub elements: Vec<Element>,
    /// `elementsForRender`: `elements` with frame labels added, or the
    /// elements overlapping the exported frame.
    pub elements_for_render: Vec<Element>,
    /// `restoreAppState(cleanAppStateForExport(data.appState))`, reduced to
    /// the exported keys.
    pub app_state: JsonMap,
    /// `normalizedPadding`: the padding in scene units.
    pub normalized_padding: f64,
    /// `contentWidth`, `contentHeight`.
    pub content_width: f64,
    pub content_height: f64,
    /// `exportWidth`, `exportHeight`: the output size in pixels (unrounded).
    pub export_width: f64,
    pub export_height: f64,
    /// `exportScale`: pixels per scene unit.
    pub export_scale: f64,
    /// The scene point at the content's top-left corner, before padding.
    pub x: f64,
    pub y: f64,
    pub frame_rendering: FrameRendering,
    /// `backgroundColor`: the color the scene is rendered against (also
    /// when it isn't painted).
    pub background_color: String,
    /// `paintedBackgroundColor`: `"transparent"` when none is painted.
    pub painted_background_color: String,
    /// `theme === "dark"`.
    pub dark: bool,
}

/// `configExportDimension({ data, config })` (`export.ts`).
///
/// `elements` are restored first (upstream's `restoreElements(elements, null,
/// { deleteInvisibleElements: true })`); deleted ones are skipped.
pub fn config_export_dimension(
    elements: &[Value],
    app_state: &JsonMap,
    config: &ExportConfig,
    m: &dyn TextMeasurer,
    env: &mut dyn Env,
) -> ExportDimensions {
    let restored = restore_elements(
        elements,
        None,
        RestoreOptions {
            refresh_dimensions: false,
            repair_bindings: false,
            delete_invisible_elements: true,
        },
        m,
        env,
    );
    let elements: Vec<Element> = restored.into_iter().filter(|e| !e.is_deleted).collect();
    let app_state = restore_app_state(app_state);
    let dark = config.dark;

    let view_background = app_state
        .get("viewBackgroundColor")
        .and_then(Value::as_str)
        .filter(|c| !c.is_empty());
    let background_color: String = match &config.canvas_background_color {
        CanvasBackground::Color(c) if !c.is_empty() => c.clone(),
        _ => view_background.unwrap_or(COLOR_WHITE).to_owned(),
    };
    let painted_background_color =
        if config.canvas_background_color == CanvasBackground::Transparent {
            "transparent".to_owned()
        } else {
            background_color.clone()
        };

    let exporting_frame = config.exporting_frame.as_ref();
    let mut frame_rendering = get_frame_rendering_config(exporting_frame.is_some(), config.frames);
    if exporting_frame.is_some() {
        frame_rendering.clip = false;
    }

    // prepareElementsForRender
    let elements_for_render: Vec<Element> = if let Some(frame) = exporting_frame {
        get_elements_overlapping_frame(&elements, frame, ElementsMap::new(&elements))
            .into_iter()
            .map(|i| elements[i].clone())
            .collect()
    } else if frame_rendering.enabled && frame_rendering.name {
        add_frame_labels_as_text_elements(&elements, dark, m, env)
    } else {
        elements.clone()
    };

    let mut padding = if exporting_frame.is_some() {
        Some(0.0)
    } else {
        config.padding
    };
    let mut max_width_or_height = config.max_width_or_height.filter(|v| *v > 0.0);
    let mut width_or_height = config.width_or_height.filter(|v| *v > 0.0);
    let (mut cfg_x, mut cfg_y) = (config.x, config.y);
    let fit = config.fit.unwrap_or(
        if cfg_x.is_none()
            && cfg_y.is_none()
            && (config.width.is_some()
                || config.height.is_some()
                || max_width_or_height.is_some()
                || width_or_height.is_some())
        {
            Fit::Contain
        } else {
            Fit::None
        },
    );
    let mut cfg_padding = padding.take().unwrap_or(DEFAULT_EXPORT_PADDING);
    let origin = config.origin.unwrap_or(Origin::Canvas);
    let position = config.position.unwrap_or(Position::Center);
    if max_width_or_height.is_some() && width_or_height.is_some() {
        max_width_or_height = None;
    }
    if (cfg_x.is_some() || cfg_y.is_some())
        && (fit == Fit::Contain || max_width_or_height.is_some() || width_or_height.is_some())
    {
        cfg_x = None;
        cfg_y = None;
    }

    let mut export_scale = 1.0;
    let orig_canvas_size = match exporting_frame {
        Some(frame) => get_canvas_size(std::slice::from_ref(frame)),
        None => {
            let roots: Vec<Element> = get_root_elements(
                &elements_for_render,
                &(0..elements_for_render.len()).collect::<Vec<_>>(),
            )
            .into_iter()
            .map(|i| elements_for_render[i].clone())
            .collect();
            get_canvas_size(&roots)
        }
    };
    let [orig_x, orig_y, orig_width, orig_height] = orig_canvas_size;
    let [_, _, mut width, mut height] = orig_canvas_size;
    width = config.width.unwrap_or(width);
    height = config.height.unwrap_or(height);

    if let Some(woh) = width_or_height {
        cfg_padding = clamp_padding(cfg_padding, &[woh]);
    } else if let Some(mwoh) = max_width_or_height {
        cfg_padding = clamp_padding(cfg_padding, &[mwoh]);
    } else if fit == Fit::Contain {
        let targets: Vec<f64> = if config.width.is_some() || config.height.is_some() {
            [config.width, config.height]
                .into_iter()
                .flatten()
                .collect()
        } else {
            vec![width, height]
        };
        cfg_padding = clamp_padding(cfg_padding, &targets);
    }

    if fit == Fit::Contain {
        if let (Some(w), None) = (config.width, config.height) {
            if orig_width > 0.0 {
                height = ((w - cfg_padding * 2.0) * orig_height) / orig_width + cfg_padding * 2.0;
            }
        } else if let (Some(h), None) = (config.height, config.width) {
            if orig_height > 0.0 {
                width = ((h - cfg_padding * 2.0) * orig_width) / orig_height + cfg_padding * 2.0;
            }
        }
    }

    if max_width_or_height.is_some() || width_or_height.is_some() {
        if cfg_padding != 0.0 && !cfg_padding.is_nan() {
            if let Some(v) = max_width_or_height.as_mut() {
                *v -= cfg_padding * 2.0;
            } else if let Some(v) = width_or_height.as_mut() {
                *v -= cfg_padding * 2.0;
            }
        }
        let max = jsmath::max(width, height);
        if let Some(woh) = width_or_height {
            export_scale = woh / max;
        } else if let Some(mwoh) = max_width_or_height {
            export_scale = if mwoh < max { mwoh / max } else { 1.0 };
        }
        width *= export_scale;
        height *= export_scale;
    } else if fit == Fit::Contain {
        width -= cfg_padding * 2.0;
        height -= cfg_padding * 2.0;
        export_scale = jsmath::min(
            if orig_width > 0.0 {
                width / orig_width
            } else {
                f64::INFINITY
            },
            if orig_height > 0.0 {
                height / orig_height
            } else {
                f64::INFINITY
            },
        );
        if !export_scale.is_finite() {
            export_scale = 1.0;
        }
    }

    let mut x = cfg_x.unwrap_or(orig_x);
    let mut y = cfg_y.unwrap_or(orig_y);
    if origin == Origin::Content {
        if cfg_x.is_some() {
            x += orig_x;
        }
        if cfg_y.is_some() {
            y += orig_y;
        }
    }
    if position == Position::Center {
        if cfg_x.is_none() {
            x -= width / export_scale / 2.0 - orig_width / 2.0;
        }
        if cfg_y.is_none() {
            y -= height / export_scale / 2.0 - orig_height / 2.0;
        }
    }
    let normalized_padding = cfg_padding / export_scale;
    let scale = config.scale.unwrap_or(1.0);
    export_scale *= scale;
    width *= scale;
    height *= scale;
    let export_width = width + cfg_padding * 2.0 * scale;
    let export_height = height + cfg_padding * 2.0 * scale;

    ExportDimensions {
        elements,
        elements_for_render,
        app_state,
        normalized_padding,
        content_width: width,
        content_height: height,
        export_width,
        export_height,
        export_scale,
        x,
        y,
        frame_rendering,
        background_color,
        painted_background_color,
        dark,
    }
}

/// `exportScene({ type: "svg", data: { elements, appState, files }, config })`
/// (`exportToSvg` in `export.ts`).
///
/// `elements` are restored first (see [`config_export_dimension`]).
///
/// Fonts are not inlined (upstream's `skipInliningFonts: true` output): the
/// `<style class="style-fonts">` element has no `@font-face` rules. See
/// [`export_to_svg_with_font_faces`] to inline them. Embedded scenes are
/// compressed with zlib rather than pako, so the base64 differs while the
/// decoded scene is the same.
pub fn export_to_svg(
    elements: &[Value],
    app_state: &JsonMap,
    files: &JsonMap,
    config: &ExportConfig,
    m: &dyn TextMeasurer,
    env: &mut dyn Env,
) -> SvgExport {
    export_to_svg_with_font_faces(elements, app_state, files, config, m, env, &|_| Vec::new())
}

/// [`export_to_svg`], inlining fonts as upstream does unless
/// `config.skipInliningFonts` (`Fonts.generateFontFaceDeclarations` in
/// `fonts/Fonts.ts`): `font_faces` gets the exported elements and returns
/// the `@font-face` declarations for the `<style class="style-fonts">`
/// element, in order. It is not called when
/// [`ExportConfig::skip_inlining_fonts`] is set.
///
/// The core has no font files; the caller (the FFI, from
/// `excalidraw-crossbuild-fonts`) supplies the declarations.
pub fn export_to_svg_with_font_faces(
    elements: &[Value],
    app_state: &JsonMap,
    files: &JsonMap,
    config: &ExportConfig,
    m: &dyn TextMeasurer,
    env: &mut dyn Env,
    font_faces: &dyn Fn(&[Element]) -> Vec<String>,
) -> SvgExport {
    let ExportDimensions {
        elements,
        elements_for_render,
        app_state,
        normalized_padding,
        export_width,
        export_height,
        export_scale,
        x,
        y,
        frame_rendering,
        background_color,
        painted_background_color,
        dark,
        ..
    } = config_export_dimension(elements, app_state, config, m, env);
    let exporting_frame = config.exporting_frame.as_ref();

    // ----------------------------------------------------------- exportToSvg
    let offset_x = -(x - normalized_padding);
    let offset_y = -(y - normalized_padding);

    let mut doc = SvgDocument::new();
    let svg_root = doc.create_element("svg");
    doc.set_attr(svg_root, "version", "1.1");
    doc.set_attr(svg_root, "xmlns", SVG_NS);
    doc.set_attr(
        svg_root,
        "viewBox",
        format!(
            "0 0 {} {}",
            s(export_width / export_scale),
            s(export_height / export_scale)
        ),
    );
    doc.set_attr(svg_root, "width", s(export_width));
    doc.set_attr(svg_root, "height", s(export_height));

    let defs = doc.create_element("defs");
    let metadata = doc.create_element("metadata");
    let comment = doc.create_comment(" svg-source:excalidraw ");
    doc.append(svg_root, comment);
    doc.append(svg_root, metadata);
    doc.append(svg_root, defs);

    if config.embed_scene {
        let scene = Scene {
            elements: elements.clone(),
            app_state: app_state.clone(),
            files: files.clone(),
            source: config.source.clone(),
        };
        let payload = encode_svg_base64_payload(&scene.to_json_string(false));
        append_metadata_payload(&mut doc, metadata, &payload);
    }

    // frame clip paths
    let mut frame_elements: Vec<&Element> = get_frame_like_elements(&elements)
        .into_iter()
        .map(|i| &elements[i])
        .collect();
    if let Some(frame) = exporting_frame {
        if !frame_elements.iter().any(|f| f.id == frame.id) {
            frame_elements.push(frame);
        }
    }
    if !frame_elements.is_empty() {
        let elements_map = ElementsMap::new(&elements);
        for frame in frame_elements {
            let clip_path = doc.create_element("clipPath");
            doc.set_attr(clip_path, "id", frame.id.clone());
            let [x1, y1, x2, y2, _, _] = get_element_absolute_coords(frame, elements_map, false);
            let cx = (x2 - x1) / 2.0 - (frame.x - x1);
            let cy = (y2 - y1) / 2.0 - (frame.y - y1);
            let rect = doc.create_element("rect");
            doc.set_attr(
                rect,
                "transform",
                format!(
                    "translate({} {}) rotate({} {} {})",
                    s(frame.x + offset_x),
                    s(frame.y + offset_y),
                    s(frame.angle),
                    s(cx),
                    s(cy)
                ),
            );
            doc.set_attr(rect, "width", s(frame.width));
            doc.set_attr(rect, "height", s(frame.height));
            if exporting_frame.is_none() {
                doc.set_attr(rect, "rx", s(frame_style::RADIUS));
                doc.set_attr(rect, "ry", s(frame_style::RADIUS));
            }
            doc.append(clip_path, rect);
            doc.append(defs, clip_path);
        }
    }

    // inline font faces
    let font_faces = if config.skip_inlining_fonts {
        Vec::new()
    } else {
        font_faces(&elements)
    };
    let delimiter = "\n      "; // 6 spaces
    let style = doc.create_element("style");
    doc.set_attr(style, "class", "style-fonts");
    let style_text = doc.create_text(&format!("{delimiter}{}", font_faces.join(delimiter)));
    doc.append(style, style_text);
    doc.append(defs, style);

    if painted_background_color != "transparent" {
        let rect = doc.create_element("rect");
        doc.set_attr(rect, "x", "0");
        doc.set_attr(rect, "y", "0");
        doc.set_attr(rect, "width", s(export_width / export_scale));
        doc.set_attr(rect, "height", s(export_height / export_scale));
        doc.set_attr(
            rect,
            "fill",
            apply_dark_mode_filter(&painted_background_color, dark),
        );
        doc.append(svg_root, rect);
    }

    let mut elements_root = svg_root;
    if let Some(frame) = exporting_frame {
        elements_root = doc.create_element("g");
        doc.set_attr(elements_root, "clip-path", format!("url(#{})", frame.id));
        doc.append(svg_root, elements_root);
    }

    let render_embeddables = config.render_embeddables;
    let embeds_validation_status: HashMap<String, bool> = if render_embeddables {
        elements_for_render
            .iter()
            .filter(|e| is_frame_like_element(e))
            .map(|e| (e.id.clone(), true))
            .collect()
    } else {
        HashMap::new()
    };
    let render_config = SvgRenderConfig {
        offset_x,
        offset_y,
        is_exporting: true,
        render_embeddables,
        frame_rendering,
        canvas_background_color: background_color,
        embeds_validation_status,
        reuse_images: config.reuse_images,
        dark,
        test_data_ids: config.test_data_ids,
        now_ms: config.now_ms,
        utc_offset_minutes: config.utc_offset_minutes,
    };
    let mut ctx = SvgRenderContext {
        doc: &mut doc,
        files,
        measurer: m,
        env,
        config: &render_config,
    };
    ctx.render_scene_to_svg(&elements_for_render, elements_root);

    SvgExport {
        document: doc,
        root: svg_root,
        width: export_width,
        height: export_height,
    }
}

/// `encodeSvgBase64Payload({ payload, metadataElement })`: the comments and
/// base64 text [`encode_svg_base64_payload`] serializes, as nodes.
fn append_metadata_payload(doc: &mut SvgDocument, metadata: super::svg::NodeId, serialized: &str) {
    // serialized: <!-- a --><!-- b --><!-- payload-start -->BASE64<!-- payload-end -->
    let mut rest = serialized;
    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix("<!--") {
            let end = after.find("-->").unwrap_or(after.len());
            let c = doc.create_comment(&after[..end]);
            doc.append(metadata, c);
            rest = after.get(end + 3..).unwrap_or("");
        } else {
            let end = rest.find("<!--").unwrap_or(rest.len());
            let t = doc.create_text(&rest[..end]);
            doc.append(metadata, t);
            rest = &rest[end..];
        }
    }
}

// -----------------------------------------------------------------------------
// exportToCanvas, exportToBlob
// -----------------------------------------------------------------------------

/// What `exportToCanvas` draws, for the host to paint into a bitmap of
/// `width` × `height` pixels.
///
/// DEVIATION: upstream draws into an HTML canvas and encodes it; here the
/// host paints the display list (as for the editor's canvas) and encodes the
/// PNG, then may embed the scene with [`embed_scene_in_exported_png`].
///
/// To paint, as upstream's `renderStaticScene` (`renderer/staticScene.ts`)
/// does with `isExporting`:
/// 1. scale the bitmap's context by `scale` (`bootstrapCanvas`);
/// 2. fill `(0, 0, width / scale, height / scale)` with `background`, if
///    any (otherwise leave the bitmap transparent);
/// 3. translate by `(scroll_x, scroll_y)`, so that a scene point `p` lands
///    on pixel `(p + scroll) * scale` (upstream adds the scroll to each
///    element's position);
/// 4. clip to `clip` (scene coordinates, axis-aligned even when the frame is
///    rotated, as upstream's `context.rect`), if any;
/// 5. draw `display_list.items`.
#[derive(Clone, Debug)]
pub struct CanvasExport {
    /// `canvas.width`: `max(1, round(exportWidth))`.
    pub width: u32,
    /// `canvas.height`: `max(1, round(exportHeight))`.
    pub height: u32,
    /// `exportScale`: pixels per scene unit.
    pub scale: f64,
    /// `appState.scrollX` of the export: `-x + normalizedPadding`.
    pub scroll_x: f64,
    /// `appState.scrollY` of the export: `-y + normalizedPadding`.
    pub scroll_y: f64,
    /// The painted background (dark-mode filtered), `None` for a transparent
    /// export (`canvasBackgroundColor: false`, or a scene background of
    /// `"transparent"`).
    pub background: Option<String>,
    /// `renderConfig.clipToFrame` when exporting a frame: `[x, y, width,
    /// height]` of the frame in scene coordinates.
    pub clip: Option<[f64; 4]>,
    /// `elementsForRender` as drawing commands in scene coordinates. Its
    /// `background_color` is the color the scene is rendered against, which
    /// is not painted when `background` is `None`.
    pub display_list: DisplayList,
}

/// `exportScene({ type: "canvas", data: { elements, appState, files },
/// config })` (`exportToCanvas` in `export.ts`).
///
/// `elements` are restored first (see [`config_export_dimension`]). Images
/// are drawn from the scene's files by the host, so no files are taken.
pub fn export_to_canvas(
    elements: &[Value],
    app_state: &JsonMap,
    config: &ExportConfig,
    m: &dyn TextMeasurer,
    env: &mut dyn Env,
) -> CanvasExport {
    let ExportDimensions {
        elements_for_render,
        normalized_padding,
        export_width,
        export_height,
        export_scale,
        x,
        y,
        frame_rendering,
        background_color,
        painted_background_color,
        dark,
        ..
    } = config_export_dimension(elements, app_state, config, m, env);

    // round rather than letting the canvas truncate
    let pixels = |v: f64| jsmath::max(1.0, jsmath::round(v)) as u32;
    let width = pixels(export_width);
    let height = pixels(export_height);

    let display_config = DisplayListConfig {
        dark,
        canvas_background_color: background_color.clone(),
        frame_rendering,
        is_exporting: true,
        // empty disables embeddable rendering
        embeds_validation_status: Some(HashMap::new()),
        now_ms: config.now_ms,
        utc_offset_minutes: config.utc_offset_minutes,
        // drawn as text elements instead (`addFrameLabelsAsTextElements`)
        frame_names: false,
        // an export draws everything
        viewport: None,
    };
    let display_list = build_display_list(
        &elements_for_render,
        &background_color,
        &display_config,
        m,
        env,
    );
    // `bootstrapCanvas` paints `viewBackgroundColor: paintedBackgroundColor`
    // unless it is "transparent"
    let background = (painted_background_color != "transparent")
        .then(|| apply_dark_mode_filter(&painted_background_color, dark));
    let clip = config
        .exporting_frame
        .as_ref()
        .map(|f| [f.x, f.y, f.width, f.height]);

    CanvasExport {
        width,
        height,
        scale: export_scale,
        scroll_x: -x + normalized_padding,
        scroll_y: -y + normalized_padding,
        background,
        clip,
        display_list,
    }
}

/// The scene JSON `exportToBlob` (`export.ts`) embeds in a PNG with
/// `embedScene`: `serializeAsJSON(restoreElements(data.elements, null),
/// data.appState ?? {}, data.files || {}, "local")`. `source` is the
/// `source` field (`window.location.origin` upstream).
///
/// Unlike the SVG export, the app state is not restored: only the exported
/// keys present in `app_state` are kept (`cleanAppStateForExport`), and
/// deleted elements passed in are kept.
pub fn png_embedded_scene_json(
    elements: &[Value],
    app_state: &JsonMap,
    files: &JsonMap,
    source: Option<String>,
    m: &dyn TextMeasurer,
    env: &mut dyn Env,
) -> String {
    let elements = restore_elements(
        elements,
        None,
        RestoreOptions {
            refresh_dimensions: false,
            repair_bindings: false,
            delete_invisible_elements: false,
        },
        m,
        env,
    );
    let scene = Scene {
        elements,
        app_state: app_state.clone(),
        files: files.clone(),
        source,
    };
    // `serializeAsJSON` keeps the elements it is given, deleted or not
    scene.to_json_string(true)
}

/// The `embedScene` step of `exportToBlob({ type: "png" })` (`export.ts`):
/// `encodePngMetadata` (`data/image.ts`) of [`png_embedded_scene_json`]
/// into `png`, the host's encoding of a [`CanvasExport`].
pub fn embed_scene_in_exported_png(
    png: &[u8],
    elements: &[Value],
    app_state: &JsonMap,
    files: &JsonMap,
    source: Option<String>,
    m: &dyn TextMeasurer,
    env: &mut dyn Env,
) -> crate::embed::Result<Vec<u8>> {
    let json = png_embedded_scene_json(elements, app_state, files, source, m, env);
    crate::embed::encode_png_metadata(png, &json)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::embed::{
        decode_png_metadata, decode_svg_base64_payload, encode_png_chunks, PngChunk,
    };
    use crate::env::DeterministicEnv;
    use crate::text::measurements::TestMeasurer;

    fn golden(dir: &str, name: &str) -> Value {
        let path = format!(
            "{}/../../golden/{dir}/{name}.json",
            env!("CARGO_MANIFEST_DIR")
        );
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
    }

    fn attr(svg: &str, name: &str) -> f64 {
        let open = &svg[..svg.find('>').unwrap()];
        let key = format!(" {name}=\"");
        let start = open.find(&key).unwrap() + key.len();
        let end = start + open[start..].find('"').unwrap();
        open[start..end].parse().unwrap()
    }

    /// The canvas is upstream's SVG export size, rounded, for every
    /// `exportToSvg` step of the golden render cases with export options.
    #[test]
    fn canvas_size_is_the_rounded_svg_size() {
        let mut checked = 0;
        for case in ["render-export-options", "render-frames", "render-basic"] {
            let input = golden("cases", case);
            let ops = input["ops"].as_array().unwrap();
            let steps = golden("expected", case)["steps"]
                .as_array()
                .unwrap()
                .clone();
            let elements = input["input"]["elements"].as_array().unwrap();
            let app_state = input["input"]["appState"]
                .as_object()
                .cloned()
                .unwrap_or_default();
            for (op, step) in ops.iter().zip(&steps) {
                if op["op"] != "exportToSvg" || op.get("exportingFrameId").is_some() {
                    continue;
                }
                let Some(svg) = step["svg"].as_str() else {
                    continue;
                };
                let mut config = ExportConfig::default();
                if let Some(c) = op["config"].as_object() {
                    config.apply_json(c);
                }
                let canvas = export_to_canvas(
                    elements,
                    &app_state,
                    &config,
                    &TestMeasurer::new(),
                    &mut DeterministicEnv::new(1),
                );
                let (w, h) = (attr(svg, "width"), attr(svg, "height"));
                assert_eq!(
                    (canvas.width, canvas.height),
                    (w.round().max(1.0) as u32, h.round().max(1.0) as u32),
                    "{case}: {op}"
                );
                checked += 1;
            }
        }
        assert!(checked >= 10, "only {checked} steps checked");
    }

    fn minimal_png() -> Vec<u8> {
        // a 1×1 PNG's IHDR and IEND; the pixels don't matter here
        let ihdr = [0, 0, 0, 1, 0, 0, 0, 1, 8, 6, 0, 0, 0];
        encode_png_chunks(&[
            PngChunk {
                name: *b"IHDR",
                data: ihdr.to_vec(),
            },
            PngChunk {
                name: *b"IEND",
                data: Vec::new(),
            },
        ])
    }

    /// For a restored scene, the PNG embeds what the SVG export embeds.
    #[test]
    fn png_embeds_the_scene_the_svg_embeds() {
        let input = golden("cases", "render-export-options");
        let elements = input["input"]["elements"].as_array().unwrap();
        let app_state = crate::restore::restore_app_state(
            &input["input"]["appState"]
                .as_object()
                .cloned()
                .unwrap_or_default(),
        );
        let files = JsonMap::new();
        let config = ExportConfig {
            embed_scene: true,
            source: Some("https://example.com".into()),
            ..ExportConfig::default()
        };
        let svg = export_to_svg(
            elements,
            &app_state,
            &files,
            &config,
            &TestMeasurer::new(),
            &mut DeterministicEnv::new(1),
        )
        .to_svg_string();
        let png = embed_scene_in_exported_png(
            &minimal_png(),
            elements,
            &app_state,
            &files,
            config.source.clone(),
            &TestMeasurer::new(),
            &mut DeterministicEnv::new(1),
        )
        .unwrap();
        let from_svg: Value =
            serde_json::from_str(&decode_svg_base64_payload(&svg).unwrap()).unwrap();
        let from_png: Value = serde_json::from_str(&decode_png_metadata(&png).unwrap()).unwrap();
        assert_eq!(from_png, from_svg);
        assert_eq!(from_png["source"], "https://example.com");
        assert!(!from_png["elements"].as_array().unwrap().is_empty());
    }
}
