//! `renderSceneToSvg` and `renderElementToSvg`
//! (`packages/excalidraw/renderer/staticSvgScene.ts`), and the parts of
//! `RoughSVG` (`packages/sloppy/src/svg.ts`) they use.

use std::collections::HashMap;

use serde_json::Value;

use super::color::{apply_dark_mode_filter, DARK_THEME_FILTER};
use super::shape::{
    generate_element_shape, get_svg_path_from_stroke, ElementShape, FreedrawShape, ShapeConfig,
};
use super::sticky_note::{
    footer, get_sticky_note_footer, get_sticky_note_path_commands, StickyNotePathCommand,
    STICKY_NOTE_EDGE_SHADOW_OPACITY, STICKY_NOTE_EDGE_SHADOW_WIDTH, STICKY_NOTE_SHADOW_OPACITY,
};
use super::svg::{NodeId, SvgDocument};
use crate::actions::new_element::{new_text_element, ElementOpts, TextOpts};
use crate::env::Env;
use crate::geometry::bounds::get_element_absolute_coords;
use crate::geometry::frame::{get_containing_frame, is_frame_clippable};
use crate::geometry::linear_element_editor::get_bound_text_element_position;
use crate::geometry::type_checks::{
    get_bound_text_element, get_container_element, is_arrow_element, is_iframe_like_element,
    ElementsMap,
};
use crate::geometry::utils::{get_corner_radius, is_path_a_loop};
use crate::model::JsonMap;
use crate::model::{font_family, Element, ElementData, FontFamily, TextAlign, VerticalAlign};
use crate::restore::normalize_link;
use crate::rough::jsmath::{self, number_to_string as s};
use crate::rough::{Drawable, OpSetType, RoughGenerator};
use crate::text::font::{get_font_family_string, get_font_string, get_vertical_offset};
use crate::text::measurements::{get_line_height_in_px, TextMeasurer, BOUND_TEXT_PADDING};
use crate::text::wrapping::wrap_text;

/// `MAX_DECIMALS_FOR_SVG_EXPORT` (`constants.ts`).
pub const MAX_DECIMALS_FOR_SVG_EXPORT: u8 = 2;

/// `FRAME_STYLE` (`constants.ts`), the parts rendering uses.
pub mod frame_style {
    pub const STROKE_COLOR: &str = "#bbb";
    pub const STROKE_WIDTH: f64 = 2.0;
    pub const RADIUS: f64 = 8.0;
    pub const NAME_OFFSET_Y: f64 = 3.0;
    pub const NAME_COLOR_LIGHT_THEME: &str = "#999999";
    pub const NAME_COLOR_DARK_THEME: &str = "#7a7a7a";
    pub const NAME_FONT_SIZE: f64 = 14.0;
    pub const NAME_LINE_HEIGHT: f64 = 1.25;
}

/// `AppState["frameRendering"]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameRendering {
    pub enabled: bool,
    pub name: bool,
    pub outline: bool,
    pub clip: bool,
}

impl Default for FrameRendering {
    fn default() -> Self {
        Self {
            enabled: true,
            name: true,
            outline: true,
            clip: true,
        }
    }
}

/// `SVGRenderConfig` (`scene/types.ts`), plus what upstream reads from the
/// environment.
#[derive(Clone, Debug)]
pub struct SvgRenderConfig {
    pub offset_x: f64,
    pub offset_y: f64,
    pub is_exporting: bool,
    pub render_embeddables: bool,
    pub frame_rendering: FrameRendering,
    pub canvas_background_color: String,
    pub embeds_validation_status: HashMap<String, bool>,
    pub reuse_images: bool,
    /// `theme === "dark"`.
    pub dark: bool,
    /// `isTestEnv()`: tag each element's node with `data-id`.
    pub test_data_ids: bool,
    /// `Date.now()`, for the sticky-note date label.
    pub now_ms: f64,
    /// The local time zone's offset from UTC, for the sticky-note date label.
    pub utc_offset_minutes: f64,
}

/// `offset || 0`.
fn or0(v: f64) -> f64 {
    if v.is_nan() {
        0.0
    } else {
        v
    }
}

/// `isRTL(text)` (`packages/common/src/utils.ts`): whether the first
/// strongly directional character is right-to-left.
pub fn is_rtl(text: &str) -> bool {
    let ltr = |c: u32| {
        matches!(c,
            0x41..=0x5A | 0x61..=0x7A | 0xC0..=0xD6 | 0xD8..=0xF6 | 0xF8..=0x2B8
            | 0x300..=0x590 | 0x800..=0x1FFF | 0x2C00..=0xFB1C | 0xFDFE..=0xFE6F
            | 0xFEFD..=0xFFFF)
            // astral characters are surrogate pairs (U+D800–U+DFFF): LTR
            || c > 0xFFFF
    };
    let rtl = |c: u32| matches!(c, 0x591..=0x7FF | 0xFB1D..=0xFDFD | 0xFE70..=0xFEFC);
    for c in text.chars() {
        let c = c as u32;
        if rtl(c) {
            return true;
        }
        if ltr(c) {
            return false;
        }
    }
    false
}

/// `hashString(s)` (`packages/element/src/sceneElements.ts`): djb2 over
/// UTF-16 code units.
pub fn hash_string(s: &str) -> u32 {
    let mut hash: f64 = 5381.0;
    for c in s.encode_utf16() {
        let shifted = jsmath::to_int32(hash).wrapping_shl(5) as f64;
        hash = shifted + hash + c as f64;
    }
    jsmath::to_int32(hash) as u32
}

/// `getUncroppedWidthAndHeight(element)` (`cropElement.ts`).
pub fn get_uncropped_width_and_height(element: &Element) -> (f64, f64) {
    if let ElementData::Image(img) = &element.data {
        if let Some(crop) = &img.crop {
            return (
                element.width / (crop.width / crop.natural_width),
                element.height / (crop.height / crop.natural_height),
            );
        }
    }
    (element.width, element.height)
}

/// `createPlaceholderEmbeddableLabel(element)` (`embeddable.ts`).
pub fn create_placeholder_embeddable_label(
    element: &Element,
    m: &dyn TextMeasurer,
    env: &mut dyn Env,
) -> Element {
    let text: String = if matches!(element.data, ElementData::Iframe) {
        "IFrame element".into()
    } else {
        match element.link.as_deref() {
            None | Some("") => "Empty Web-Embed".into(),
            Some(link) => link.to_owned(),
        }
    };
    let len = text.encode_utf16().count() as f64;
    let font_size = jsmath::max(
        jsmath::min(element.width / 2.0, element.width / len),
        element.width / 30.0,
    );
    let family = FontFamily::Id(font_family::HELVETICA);
    let font_string = get_font_string(font_size, &family);
    new_text_element(
        &ElementOpts {
            x: element.x + element.width / 2.0,
            y: element.y + element.height / 2.0,
            stroke_color: if element.stroke_color != "transparent" {
                element.stroke_color.clone()
            } else {
                "black".into()
            },
            background_color: "transparent".into(),
            angle: element.angle,
            ..ElementOpts::default()
        },
        &TextOpts {
            font_family: Some(family),
            font_size: Some(font_size),
            text_align: Some(TextAlign::Center),
            vertical_align: Some(VerticalAlign::Middle),
            ..TextOpts::new(wrap_text(&text, &font_string, element.width - 20.0, m))
        },
        m,
        env,
    )
}

/// What rendering reads besides the config: the document being built, the
/// scene's files and the environment for placeholder labels.
pub struct SvgRenderContext<'a> {
    pub doc: &'a mut SvgDocument,
    pub files: &'a JsonMap,
    pub measurer: &'a dyn TextMeasurer,
    pub env: &'a mut dyn Env,
    pub config: &'a SvgRenderConfig,
}

/// `RoughSVG.draw(drawable)` with `fixedDecimalPlaceDigits: precision`
/// (`roughSVGDrawWithPrecision`).
pub fn rough_svg_draw(doc: &mut SvgDocument, drawable: &Drawable, precision: Option<u8>) -> NodeId {
    let gen = RoughGenerator::new();
    let o = &drawable.options;
    let g = doc.create_element("g");
    for drawing in &drawable.sets {
        let path = doc.create_element("path");
        let d = gen.ops_to_path(drawing, precision);
        match drawing.kind {
            OpSetType::Path => {
                doc.set_attr(path, "d", d);
                doc.set_attr(path, "stroke", o.stroke.clone());
                doc.set_attr(path, "stroke-width", s(o.stroke_width));
                doc.set_attr(path, "fill", "none");
                if let Some(dash) = &o.stroke_line_dash {
                    doc.set_attr(path, "stroke-dasharray", join_dash(dash));
                }
                if let Some(off) = o
                    .stroke_line_dash_offset
                    .filter(|v| *v != 0.0 && !v.is_nan())
                {
                    doc.set_attr(path, "stroke-dashoffset", s(off));
                }
            }
            OpSetType::FillPath => {
                doc.set_attr(path, "d", d);
                doc.set_attr(path, "stroke", "none");
                doc.set_attr(path, "stroke-width", "0");
                doc.set_attr(path, "fill", o.fill.clone().unwrap_or_default());
                if drawable.shape == "curve" || drawable.shape == "polygon" {
                    doc.set_attr(path, "fill-rule", "evenodd");
                }
            }
            OpSetType::FillSketch => {
                let mut fweight = o.fill_weight;
                if fweight < 0.0 {
                    fweight = o.stroke_width / 2.0;
                }
                doc.set_attr(path, "d", d);
                doc.set_attr(path, "stroke", o.fill.clone().unwrap_or_default());
                doc.set_attr(path, "stroke-width", s(fweight));
                doc.set_attr(path, "fill", "none");
                if let Some(dash) = &o.fill_line_dash {
                    doc.set_attr(path, "stroke-dasharray", join_dash(dash));
                }
                if let Some(off) = o.fill_line_dash_offset.filter(|v| *v != 0.0 && !v.is_nan()) {
                    doc.set_attr(path, "stroke-dashoffset", s(off));
                }
            }
        }
        doc.append(g, path);
    }
    g
}

/// `dash.join(" ").trim()`.
fn join_dash(dash: &[f64]) -> String {
    dash.iter()
        .map(|d| s(*d))
        .collect::<Vec<_>>()
        .join(" ")
        .trim()
        .to_owned()
}

impl SvgRenderContext<'_> {
    fn shape_config(&self) -> ShapeConfig {
        ShapeConfig {
            is_exporting: self.config.is_exporting,
            canvas_background_color: self.config.canvas_background_color.clone(),
            embeds_validation_status: Some(self.config.embeds_validation_status.clone()),
            dark: self.config.dark,
        }
    }

    /// `maybeWrapNodesInFrameClipPath(element, root, nodes, frameRendering,
    /// elementsMap)`.
    fn maybe_wrap_nodes_in_frame_clip_path(
        &mut self,
        element: &Element,
        nodes: &[NodeId],
        elements_map: ElementsMap<'_>,
    ) -> Option<NodeId> {
        let fr = self.config.frame_rendering;
        if !fr.enabled || !fr.clip || !is_frame_clippable(element, elements_map) {
            return None;
        }
        let frame = get_containing_frame(element, elements_map)?;
        let g = self.doc.create_element("g");
        self.doc
            .set_attr(g, "clip-path", format!("url(#{})", frame.id));
        for &n in nodes {
            self.doc.append(g, n);
        }
        Some(g)
    }

    fn add_to_root(&mut self, root: NodeId, node: NodeId, element: &Element) {
        if self.config.test_data_ids {
            self.doc.set_attr(node, "data-id", element.id.clone());
        }
        self.doc.append(root, node);
    }

    fn transform(offset_x: f64, offset_y: f64, degree: f64, cx: f64, cy: f64) -> String {
        format!(
            "translate({} {}) rotate({} {} {})",
            s(or0(offset_x)),
            s(or0(offset_y)),
            s(degree),
            s(cx),
            s(cy)
        )
    }

    /// `renderElementToSvg(element, elementsMap, rsvg, svgRoot, files,
    /// offsetX, offsetY, renderConfig)`.
    #[allow(clippy::too_many_lines)]
    pub fn render_element_to_svg(
        &mut self,
        element: &Element,
        elements_map: ElementsMap<'_>,
        svg_root: NodeId,
        mut offset_x: f64,
        mut offset_y: f64,
    ) {
        let offset = (offset_x, offset_y);
        let [x1, y1, x2, y2, _, _] = get_element_absolute_coords(element, elements_map, false);
        let mut cx = (x2 - x1) / 2.0 - (element.x - x1);
        let mut cy = (y2 - y1) / 2.0 - (element.y - y1);
        if element.text().is_some() {
            if let Some(container) =
                get_container_element(element, elements_map).filter(|c| is_arrow_element(c))
            {
                let [x1, y1, x2, y2, _, _] =
                    get_element_absolute_coords(container, elements_map, false);
                let [bx, by] = get_bound_text_element_position(container, element, elements_map);
                cx = (x2 - x1) / 2.0 - (bx - x1);
                cy = (y2 - y1) / 2.0 - (by - y1);
                offset_x = offset_x + bx - element.x;
                offset_y = offset_y + by - element.y;
            }
        }
        let degree = (180.0 * element.angle) / std::f64::consts::PI;
        let dark = self.config.dark;

        let mut root = svg_root;
        if let Some(link) = element.link.as_deref().filter(|l| !l.is_empty()) {
            let anchor = self.doc.create_element("a");
            self.doc.set_attr(anchor, "href", normalize_link(link));
            self.doc.append(root, anchor);
            root = anchor;
        }

        let opacity = (get_containing_frame(element, elements_map).map_or(100.0, |f| f.opacity)
            * element.opacity)
            / 10000.0;
        let transform = Self::transform(offset_x, offset_y, degree, cx, cy);

        match &element.data {
            ElementData::StickyNote { .. } => {
                let group = self.doc.create_element("g");
                self.doc.set_attr(group, "transform", transform);
                if opacity != 1.0 {
                    self.doc.set_attr(group, "opacity", s(opacity));
                }
                let shadow = self.create_path(
                    &get_sticky_note_path_commands(element, true),
                    "#000",
                    Some(STICKY_NOTE_SHADOW_OPACITY),
                );
                let commands = get_sticky_note_path_commands(element, false);
                let rect = self.create_path(
                    &commands,
                    &apply_dark_mode_filter(&element.background_color, dark),
                    None,
                );
                let clip_path = self.doc.create_element("clipPath");
                let clip_id = format!("sticky-note-clipPath-{}", element.id);
                self.doc.set_attr(clip_path, "id", clip_id.clone());
                self.doc
                    .set_attr(clip_path, "clipPathUnits", "userSpaceOnUse");
                let clip_shape = self.create_path(&commands, "#000", None);
                self.doc.append(clip_path, clip_shape);
                self.add_to_root(root, clip_path, element);

                let edge_shadow = self.create_path(&commands, "none", None);
                self.doc.set_attr(edge_shadow, "stroke", "#000");
                self.doc.set_attr(
                    edge_shadow,
                    "stroke-opacity",
                    s(STICKY_NOTE_EDGE_SHADOW_OPACITY),
                );
                self.doc.set_attr(
                    edge_shadow,
                    "stroke-width",
                    s(STICKY_NOTE_EDGE_SHADOW_WIDTH * 2.0),
                );
                self.doc
                    .set_attr(edge_shadow, "clip-path", format!("url(#{clip_id})"));

                self.doc.append(group, shadow);
                self.doc.append(group, rect);
                self.doc.append(group, edge_shadow);

                if let Some(f) = get_sticky_note_footer(
                    element,
                    self.config.now_ms,
                    self.config.utc_offset_minutes,
                ) {
                    let t = self.doc.create_element("text");
                    self.doc.set_attr(t, "x", s(f.x));
                    self.doc.set_attr(t, "y", s(f.y));
                    self.doc.set_attr(t, "font-family", footer::FONT_FAMILY);
                    self.doc
                        .set_attr(t, "font-size", format!("{}px", s(footer::FONT_SIZE)));
                    self.doc.set_attr(t, "text-anchor", "end");
                    self.doc.set_attr(t, "direction", "ltr");
                    self.doc.set_attr(
                        t,
                        "fill",
                        apply_dark_mode_filter(&element.stroke_color, dark),
                    );
                    self.doc.set_attr(t, "fill-opacity", s(footer::OPACITY));
                    self.doc.set_text(t, &f.text);
                    self.doc.append(group, t);
                }

                let g = self.maybe_wrap_nodes_in_frame_clip_path(element, &[group], elements_map);
                self.add_to_root(root, g.unwrap_or(group), element);
            }
            ElementData::Rectangle | ElementData::Diamond | ElementData::Ellipse => {
                let ElementShape::Single(shape) =
                    generate_element_shape(element, &self.shape_config())
                else {
                    return;
                };
                let node = rough_svg_draw(self.doc, &shape, Some(MAX_DECIMALS_FOR_SVG_EXPORT));
                if opacity != 1.0 {
                    self.doc.set_attr(node, "stroke-opacity", s(opacity));
                    self.doc.set_attr(node, "fill-opacity", s(opacity));
                }
                self.doc.set_attr(node, "stroke-linecap", "round");
                self.doc.set_attr(node, "transform", transform);
                let g = self.maybe_wrap_nodes_in_frame_clip_path(element, &[node], elements_map);
                self.add_to_root(root, g.unwrap_or(node), element);
            }
            ElementData::Iframe | ElementData::Embeddable => {
                let ElementShape::Single(shape) =
                    generate_element_shape(element, &self.shape_config())
                else {
                    return;
                };
                let node = rough_svg_draw(self.doc, &shape, Some(MAX_DECIMALS_FOR_SVG_EXPORT));
                let opacity = element.opacity / 100.0;
                if opacity != 1.0 {
                    self.doc.set_attr(node, "stroke-opacity", s(opacity));
                    self.doc.set_attr(node, "fill-opacity", s(opacity));
                }
                self.doc.set_attr(node, "stroke-linecap", "round");
                self.doc.set_attr(node, "transform", transform.clone());
                self.add_to_root(root, node, element);

                let label = create_placeholder_embeddable_label(element, self.measurer, self.env);
                self.render_element_to_svg(
                    &label,
                    elements_map,
                    root,
                    label.x + offset.0 - element.x,
                    label.y + offset.1 - element.y,
                );

                let embeddable_node =
                    rough_svg_draw(self.doc, &shape, Some(MAX_DECIMALS_FOR_SVG_EXPORT));
                self.doc
                    .set_attr(embeddable_node, "stroke-linecap", "round");
                self.doc.set_attr(embeddable_node, "transform", transform);
                self.doc.clear_children(embeddable_node);
                let radius = get_corner_radius(jsmath::min(element.width, element.height), element);

                // DEVIATION: `renderEmbeddables: true` embeds the link in a
                // `<foreignObject>` iframe upstream (`getEmbedLink` is not
                // ported); we always render the link as an anchor, as
                // upstream does by default.
                let anchor = self.doc.create_element("a");
                self.doc.set_attr(
                    anchor,
                    "href",
                    normalize_link(element.link.as_deref().unwrap_or("")),
                );
                self.doc.set_attr(anchor, "target", "_blank");
                self.doc.set_attr(anchor, "rel", "noopener noreferrer");
                self.doc
                    .set_attr(anchor, "style", format!("border-radius: {}px;", s(radius)));
                self.doc.append(embeddable_node, anchor);
                self.add_to_root(root, embeddable_node, element);
            }
            ElementData::Line { .. } | ElementData::Arrow(_) => {
                let bound_text = get_bound_text_element(element, elements_map);
                let mask_path = self.doc.create_element("mask");
                if let Some(bound_text) = bound_text {
                    let mask_id = format!("mask-{}", element.id);
                    self.doc.set_attr(mask_path, "id", mask_id);
                    offset_x = or0(offset_x);
                    offset_y = or0(offset_y);
                    let w = s(element.width + 100.0 + offset_x);
                    let h = s(element.height + 100.0 + offset_y);
                    self.doc.set_attr(mask_path, "maskUnits", "userSpaceOnUse");
                    self.doc.set_attr(mask_path, "x", "0");
                    self.doc.set_attr(mask_path, "y", "0");
                    self.doc.set_attr(mask_path, "width", w.clone());
                    self.doc.set_attr(mask_path, "height", h.clone());
                    let visible = self.doc.create_element("rect");
                    self.doc.set_attr(visible, "x", "0");
                    self.doc.set_attr(visible, "y", "0");
                    self.doc.set_attr(visible, "fill", "#fff");
                    self.doc.set_attr(visible, "width", w);
                    self.doc.set_attr(visible, "height", h);
                    self.doc.append(mask_path, visible);

                    let invisible = self.doc.create_element("rect");
                    let [bx, by] =
                        get_bound_text_element_position(element, bound_text, elements_map);
                    let mask_x = offset_x + bx - element.x - BOUND_TEXT_PADDING;
                    let mask_y = offset_y + by - element.y - BOUND_TEXT_PADDING;
                    self.doc.set_attr(invisible, "x", s(mask_x));
                    self.doc.set_attr(invisible, "y", s(mask_y));
                    self.doc.set_attr(invisible, "fill", "#000");
                    self.doc.set_attr(
                        invisible,
                        "width",
                        s(bound_text.width + BOUND_TEXT_PADDING * 2.0),
                    );
                    self.doc.set_attr(
                        invisible,
                        "height",
                        s(bound_text.height + BOUND_TEXT_PADDING * 2.0),
                    );
                    self.doc.set_attr(invisible, "opacity", "1");
                    self.doc.append(mask_path, invisible);
                }
                let group = self.doc.create_element("g");
                if bound_text.is_some() {
                    self.doc
                        .set_attr(group, "mask", format!("url(#mask-{})", element.id));
                }
                self.doc.set_attr(group, "stroke-linecap", "round");

                let shapes = match generate_element_shape(element, &self.shape_config()) {
                    ElementShape::Linear(shapes) => shapes,
                    _ => Vec::new(),
                };
                let transform = Self::transform(offset_x, offset_y, degree, cx, cy);
                let evenodd = matches!(element.data, ElementData::Line { .. })
                    && is_path_a_loop(element.points().unwrap_or(&[]), 1.0)
                    && element.background_color != "transparent";
                for shape in &shapes {
                    let node = rough_svg_draw(self.doc, shape, Some(MAX_DECIMALS_FOR_SVG_EXPORT));
                    if opacity != 1.0 {
                        self.doc.set_attr(node, "stroke-opacity", s(opacity));
                        self.doc.set_attr(node, "fill-opacity", s(opacity));
                    }
                    self.doc.set_attr(node, "transform", transform.clone());
                    if evenodd {
                        self.doc.set_attr(node, "fill-rule", "evenodd");
                    }
                    self.doc.append(group, node);
                }

                let g = self.maybe_wrap_nodes_in_frame_clip_path(
                    element,
                    &[group, mask_path],
                    elements_map,
                );
                if let Some(g) = g {
                    self.add_to_root(root, g, element);
                    self.doc.append(root, g);
                } else {
                    self.add_to_root(root, group, element);
                    self.doc.append(root, mask_path);
                }
            }
            ElementData::Freedraw(_) => {
                let wrapper = self.doc.create_element("g");
                if let ElementShape::Freedraw(shapes) =
                    generate_element_shape(element, &self.shape_config())
                {
                    for shape in &shapes {
                        match shape {
                            FreedrawShape::Stroke { outline } => {
                                let path = self.doc.create_element("path");
                                self.doc.set_attr(
                                    path,
                                    "fill",
                                    apply_dark_mode_filter(&element.stroke_color, dark),
                                );
                                self.doc
                                    .set_attr(path, "d", get_svg_path_from_stroke(outline));
                                self.doc.append(wrapper, path);
                            }
                            FreedrawShape::Fill(drawable) => {
                                let bg = rough_svg_draw(
                                    self.doc,
                                    drawable,
                                    Some(MAX_DECIMALS_FOR_SVG_EXPORT),
                                );
                                // the drawn node is always a <g>: unwrap it
                                for c in self.doc.children(bg).to_vec() {
                                    self.doc.append(wrapper, c);
                                }
                            }
                        }
                    }
                }
                if opacity != 1.0 {
                    self.doc.set_attr(wrapper, "stroke-opacity", s(opacity));
                    self.doc.set_attr(wrapper, "fill-opacity", s(opacity));
                }
                self.doc.set_attr(wrapper, "transform", transform);
                self.doc.set_attr(wrapper, "stroke", "none");
                let g = self.maybe_wrap_nodes_in_frame_clip_path(element, &[wrapper], elements_map);
                self.add_to_root(root, g.unwrap_or(wrapper), element);
            }
            ElementData::Image(img) => {
                self.render_image(
                    element,
                    img,
                    elements_map,
                    root,
                    svg_root,
                    (offset_x, offset_y),
                    (cx, cy, degree, opacity),
                );
            }
            ElementData::Frame { .. } | ElementData::MagicFrame { .. } => {
                let fr = self.config.frame_rendering;
                if fr.enabled && fr.outline {
                    let rect = self.doc.create_element("rect");
                    self.doc.set_attr(rect, "transform", transform);
                    self.doc
                        .set_attr(rect, "width", format!("{}px", s(element.width)));
                    self.doc
                        .set_attr(rect, "height", format!("{}px", s(element.height)));
                    self.doc.set_attr(rect, "rx", s(frame_style::RADIUS));
                    self.doc.set_attr(rect, "ry", s(frame_style::RADIUS));
                    self.doc.set_attr(rect, "fill", "none");
                    self.doc.set_attr(
                        rect,
                        "stroke",
                        apply_dark_mode_filter(frame_style::STROKE_COLOR, dark),
                    );
                    self.doc
                        .set_attr(rect, "stroke-width", s(frame_style::STROKE_WIDTH));
                    self.add_to_root(root, rect, element);
                }
            }
            ElementData::Text(t) => {
                let node = self.doc.create_element("g");
                if opacity != 1.0 {
                    self.doc.set_attr(node, "stroke-opacity", s(opacity));
                    self.doc.set_attr(node, "fill-opacity", s(opacity));
                }
                self.doc.set_attr(node, "transform", transform);
                let normalized = t.text.replace("\r\n", "\n").replace('\r', "\n");
                let line_height_px = get_line_height_in_px(t.font_size, t.line_height);
                let horizontal_offset = match t.text_align {
                    TextAlign::Center => element.width / 2.0,
                    TextAlign::Right => element.width,
                    _ => 0.0,
                };
                let vertical_offset =
                    get_vertical_offset(&t.font_family, t.font_size, line_height_px);
                let direction = if is_rtl(&t.text) { "rtl" } else { "ltr" };
                let text_anchor = match t.text_align {
                    TextAlign::Center => "middle",
                    TextAlign::Right => "end",
                    _ if direction == "rtl" => "end",
                    _ => "start",
                };
                let family = get_font_family_string(&t.font_family);
                let fill = apply_dark_mode_filter(&element.stroke_color, dark);
                for (i, line) in normalized.split('\n').enumerate() {
                    let text = self.doc.create_element("text");
                    self.doc.set_text(text, line);
                    self.doc.set_attr(text, "x", s(horizontal_offset));
                    self.doc
                        .set_attr(text, "y", s(i as f64 * line_height_px + vertical_offset));
                    self.doc.set_attr(text, "font-family", family.clone());
                    self.doc
                        .set_attr(text, "font-size", format!("{}px", s(t.font_size)));
                    self.doc.set_attr(text, "fill", fill.clone());
                    self.doc.set_attr(text, "text-anchor", text_anchor);
                    self.doc.set_attr(text, "style", "white-space: pre;");
                    self.doc.set_attr(text, "direction", direction);
                    self.doc.set_attr(text, "dominant-baseline", "alphabetic");
                    self.doc.append(node, text);
                }
                let g = self.maybe_wrap_nodes_in_frame_clip_path(element, &[node], elements_map);
                self.add_to_root(root, g.unwrap_or(node), element);
            }
            // DEVIATION: upstream throws ("Unimplemented type"), which
            // `renderSceneToSvg` catches and logs; we skip the element.
            // The anchor created for a link stays, as upstream's does.
            ElementData::Selection | ElementData::Unknown(_) => {}
        }
    }

    /// The sticky note's `createPath(commands, fill, fillOpacity)`.
    fn create_path(
        &mut self,
        commands: &[StickyNotePathCommand],
        fill: &str,
        fill_opacity: Option<f64>,
    ) -> NodeId {
        let path = self.doc.create_element("path");
        let mut d = commands
            .iter()
            .map(|c| match c {
                StickyNotePathCommand::Move(p) => format!("M {} {}", s(p[0]), s(p[1])),
                StickyNotePathCommand::Line(p) => format!("L {} {}", s(p[0]), s(p[1])),
                StickyNotePathCommand::Quadratic { control, point } => format!(
                    "Q {} {} {} {}",
                    s(control[0]),
                    s(control[1]),
                    s(point[0]),
                    s(point[1])
                ),
            })
            .collect::<Vec<_>>()
            .join(" ");
        d.push_str(" Z");
        self.doc.set_attr(path, "d", d);
        self.doc.set_attr(path, "fill", fill);
        if let Some(o) = fill_opacity {
            self.doc.set_attr(path, "fill-opacity", s(o));
        }
        self.doc.set_attr(path, "stroke", "none");
        path
    }

    /// The `"image"` case of `renderElementToSvg`.
    #[allow(clippy::too_many_arguments)]
    fn render_image(
        &mut self,
        element: &Element,
        img: &crate::model::ImageData,
        elements_map: ElementsMap<'_>,
        root: NodeId,
        svg_root: NodeId,
        (offset_x, offset_y): (f64, f64),
        (cx, cy, degree, opacity): (f64, f64, f64, f64),
    ) {
        let width = jsmath::round(element.width);
        let height = jsmath::round(element.height);
        let Some(file_id) = img.file_id.as_deref().filter(|f| !f.is_empty()) else {
            return;
        };
        let Some(file_data) = self.files.get(file_id).filter(|f| is_truthy(f)) else {
            return;
        };
        let js_str = |v: Option<&Value>| match v {
            Some(Value::String(s)) => s.clone(),
            Some(Value::Number(n)) => s(n.as_f64().unwrap_or(f64::NAN)),
            Some(Value::Bool(b)) => b.to_string(),
            Some(Value::Null) => "null".into(),
            None => "undefined".into(),
            Some(v) => v.to_string(),
        };
        let file_data_id = js_str(file_data.get("id"));
        let reuse_images = self.config.reuse_images;

        let mut symbol_id = format!("image-{file_data_id}");
        let (mut uncropped_width, mut uncropped_height) = (element.width, element.height);
        if img.crop.is_some() {
            (uncropped_width, uncropped_height) = get_uncropped_width_and_height(element);
            symbol_id = format!(
                "image-crop-{file_data_id}-{}",
                hash_string(&format!("{}x{}", s(uncropped_width), s(uncropped_height)))
            );
        }
        if !reuse_images {
            symbol_id = format!("image-{}", element.id);
        }

        if self.doc.query_id(svg_root, &symbol_id).is_none() {
            let symbol = self.doc.create_element("symbol");
            self.doc.set_attr(symbol, "id", symbol_id.clone());
            let image = self.doc.create_element("image");
            self.doc
                .set_attr(image, "href", js_str(file_data.get("dataURL")));
            self.doc.set_attr(image, "preserveAspectRatio", "none");
            if img.crop.is_some() || !reuse_images {
                self.doc.set_attr(image, "width", s(uncropped_width));
                self.doc.set_attr(image, "height", s(uncropped_height));
            } else {
                self.doc.set_attr(image, "width", "100%");
                self.doc.set_attr(image, "height", "100%");
            }
            self.doc.append(symbol, image);
            let target = self.doc.query_tag(root, "defs").unwrap_or(root);
            self.doc.prepend(target, symbol);
        }

        let use_ = self.doc.create_element("use");
        self.doc.set_attr(use_, "href", format!("#{symbol_id}"));

        let (mut ncx, mut ncy) = (0.0, 0.0);
        if let Some(crop) = &img.crop {
            let (uw, uh) = get_uncropped_width_and_height(element);
            ncx = crop.x / (crop.natural_width / uw);
            ncy = crop.y / (crop.natural_height / uh);
        }
        let acx = cx + ncx;
        let acy = cy + ncy;

        self.doc.set_attr(use_, "width", s(width + ncx));
        self.doc.set_attr(use_, "height", s(height + ncy));
        self.doc.set_attr(use_, "opacity", s(opacity));

        let [sx, sy] = img.scale;
        if sx != 1.0 || sy != 1.0 {
            self.doc.set_attr(
                use_,
                "transform",
                format!(
                    "translate({} {}) scale({} {}) translate({} {})",
                    s(acx),
                    s(acy),
                    s(sx),
                    s(sy),
                    s(-acx),
                    s(-acy)
                ),
            );
        }

        let g = self.doc.create_element("g");
        if self.config.dark
            && file_data.get("mimeType").and_then(Value::as_str) == Some("image/svg+xml")
        {
            self.doc.set_attr(g, "filter", DARK_THEME_FILTER);
        }

        if img.crop.is_some() {
            let mask = self.doc.create_element("mask");
            let mask_id = format!("mask-image-crop-{}", element.id);
            self.doc.set_attr(mask, "id", mask_id.clone());
            self.doc.set_attr(mask, "fill", "#fff");
            let mask_rect = self.doc.create_element("rect");
            self.doc.set_attr(mask_rect, "x", s(ncx));
            self.doc.set_attr(mask_rect, "y", s(ncy));
            self.doc.set_attr(mask_rect, "width", s(width));
            self.doc.set_attr(mask_rect, "height", s(height));
            self.doc.append(mask, mask_rect);
            self.doc.append(root, mask);
            self.doc.set_attr(g, "mask", format!("url(#{mask_id})"));
        }

        self.doc.append(g, use_);
        self.doc.set_attr(
            g,
            "transform",
            format!(
                "translate({} {}) rotate({} {} {})",
                s(offset_x - ncx),
                s(offset_y - ncy),
                s(degree),
                s(acx),
                s(acy)
            ),
        );

        if element.roundness.is_some() {
            let clip_path = self.doc.create_element("clipPath");
            let clip_id = format!("image-clipPath-{}", element.id);
            self.doc.set_attr(clip_path, "id", clip_id.clone());
            self.doc
                .set_attr(clip_path, "clipPathUnits", "userSpaceOnUse");
            let clip_rect = self.doc.create_element("rect");
            let radius = get_corner_radius(jsmath::min(element.width, element.height), element);
            let (ox, oy) = if img.crop.is_some() {
                (ncx, ncy)
            } else {
                (0.0, 0.0)
            };
            self.doc.set_attr(clip_rect, "x", s(ox));
            self.doc.set_attr(clip_rect, "y", s(oy));
            self.doc.set_attr(clip_rect, "width", s(element.width));
            self.doc.set_attr(clip_rect, "height", s(element.height));
            self.doc.set_attr(clip_rect, "rx", s(radius));
            self.doc.set_attr(clip_rect, "ry", s(radius));
            self.doc.append(clip_path, clip_rect);
            self.add_to_root(root, clip_path, element);
            self.doc
                .set_attr(g, "clip-path", format!("url(#{clip_id})"));
        }

        let clip_g = self.maybe_wrap_nodes_in_frame_clip_path(element, &[g], elements_map);
        self.add_to_root(root, clip_g.unwrap_or(g), element);
    }

    /// `renderSceneToSvg(elements, elementsMap, rsvg, svgRoot, files,
    /// renderConfig)`.
    pub fn render_scene_to_svg(&mut self, elements: &[Element], svg_root: NodeId) {
        let elements_map = ElementsMap::new(elements);
        let (ox, oy) = (self.config.offset_x, self.config.offset_y);
        for element in elements.iter().filter(|e| !is_iframe_like_element(e)) {
            if element.is_deleted {
                continue;
            }
            let contained = element
                .text()
                .and_then(|t| t.container_id.as_deref())
                .filter(|c| !c.is_empty())
                .is_some_and(|c| elements_map.get(c).is_some());
            if contained {
                continue;
            }
            self.render_element_to_svg(
                element,
                elements_map,
                svg_root,
                element.x + ox,
                element.y + oy,
            );
            if let Some(bound) = get_bound_text_element(element, elements_map) {
                if !bound.is_deleted {
                    self.render_element_to_svg(
                        bound,
                        elements_map,
                        svg_root,
                        bound.x + ox,
                        bound.y + oy,
                    );
                }
            }
        }
        for element in elements.iter().filter(|e| is_iframe_like_element(e)) {
            if !element.is_deleted {
                self.render_element_to_svg(
                    element,
                    elements_map,
                    svg_root,
                    element.x + ox,
                    element.y + oy,
                );
            }
        }
    }
}

/// JS truthiness of a JSON value.
fn is_truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0 && !f.is_nan()),
        Value::String(s) => !s.is_empty(),
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hash_string_matches_upstream() {
        // hashString("") === 5381, hashString("100x100") from node
        assert_eq!(hash_string(""), 5381);
        assert_eq!(hash_string("a"), 177_670);
    }

    #[test]
    fn rtl_detection() {
        assert!(!is_rtl("hello"));
        assert!(is_rtl("123 שלום"));
        assert!(!is_rtl("abc שלום"));
    }
}
