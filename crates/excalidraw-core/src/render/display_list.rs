//! A renderer-agnostic display list: what upstream's static canvas renderer
//! (`renderer/staticScene.ts`, `renderElement.ts`) paints, as data a native
//! renderer (Android `Canvas`, CoreGraphics) can replay.
//!
//! Items come in paint order, as `renderSceneToSvg` orders them (bound text
//! right after its container, iframes and embeddables last). Each item's
//! primitives are in element-local coordinates; [`ItemTransform`] places
//! them in the scene. Shapes are generated exactly as for export
//! ([`generate_element_shape`]), so a replay matches the SVG export.

use std::collections::HashMap;

use super::color::apply_dark_mode_filter;
use super::shape::{generate_element_shape, ElementShape, FreedrawShape, ShapeConfig};
use super::static_svg::{create_placeholder_embeddable_label, frame_style, is_rtl, FrameRendering};
use super::sticky_note::{
    footer, get_sticky_note_footer, get_sticky_note_path_commands, StickyNotePathCommand,
    STICKY_NOTE_EDGE_SHADOW_OPACITY, STICKY_NOTE_EDGE_SHADOW_WIDTH, STICKY_NOTE_SHADOW_OPACITY,
};
use crate::env::Env;
use crate::geometry::bounds::get_element_absolute_coords;
use crate::geometry::frame::{get_containing_frame, is_frame_clippable};
use crate::geometry::linear_element_editor::get_bound_text_element_position;
use crate::geometry::type_checks::{
    get_bound_text_element, get_container_element, is_arrow_element, is_iframe_like_element,
    ElementsMap,
};
use crate::geometry::utils::{get_corner_radius, is_path_a_loop};
use crate::model::{Element, ElementData, ImageCrop, TextAlign};
use crate::rough::jsmath::{self, number_to_string as s};
use crate::rough::{Drawable, Op, OpSetType};
use crate::text::font::{get_font_family_string, get_vertical_offset};
use crate::text::measurements::{get_line_height_in_px, TextMeasurer, BOUND_TEXT_PADDING};

/// One path segment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PathCommand {
    MoveTo(f64, f64),
    LineTo(f64, f64),
    /// Cubic Bézier: control 1, control 2, end.
    CubicTo(f64, f64, f64, f64, f64, f64),
    /// Quadratic Bézier: control, end.
    QuadTo(f64, f64, f64, f64),
    Close,
}

/// The SVG path data of `commands`, with JS number formatting.
pub fn to_svg_path(commands: &[PathCommand]) -> String {
    commands
        .iter()
        .map(|c| match *c {
            PathCommand::MoveTo(x, y) => format!("M{} {}", s(x), s(y)),
            PathCommand::LineTo(x, y) => format!("L{} {}", s(x), s(y)),
            PathCommand::CubicTo(a, b, c, d, e, f) => {
                format!("C{} {}, {} {}, {} {}", s(a), s(b), s(c), s(d), s(e), s(f))
            }
            PathCommand::QuadTo(a, b, c, d) => format!("Q{} {}, {} {}", s(a), s(b), s(c), s(d)),
            PathCommand::Close => "Z".into(),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// The path commands of rough ops.
pub fn ops_to_commands(ops: &[Op]) -> Vec<PathCommand> {
    ops.iter()
        .map(|op| match *op {
            Op::Move([x, y]) => PathCommand::MoveTo(x, y),
            Op::LineTo([x, y]) => PathCommand::LineTo(x, y),
            Op::BCurveTo([a, b, c, d, e, f]) => PathCommand::CubicTo(a, b, c, d, e, f),
        })
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FillRule {
    NonZero,
    EvenOdd,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Stroke {
    /// CSS color.
    pub color: String,
    pub width: f64,
    /// Dash pattern (`setLineDash`); empty for solid.
    pub dash: Vec<f64>,
    /// `alpha` multiplier on top of the item's opacity.
    pub alpha: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Fill {
    /// CSS color.
    pub color: String,
    pub rule: FillRule,
    /// `alpha` multiplier on top of the item's opacity.
    pub alpha: f64,
}

/// Horizontal anchor of a text run, at `x`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextAnchor {
    Start,
    Middle,
    End,
}

/// A drawing primitive, in element-local coordinates.
#[derive(Clone, Debug, PartialEq)]
pub enum Primitive {
    /// A path, stroked and/or filled. Lines are drawn with round caps.
    Path {
        commands: Vec<PathCommand>,
        stroke: Option<Stroke>,
        fill: Option<Fill>,
        /// Clip the painting to this (closed) path.
        clip: Option<Vec<PathCommand>>,
    },
    /// One line of text, `y` being its alphabetic baseline.
    Text {
        text: String,
        x: f64,
        y: f64,
        /// CSS `font-family` list.
        font_family: String,
        /// CSS px.
        font_size: f64,
        color: String,
        anchor: TextAnchor,
        rtl: bool,
    },
    /// An image file, drawn into `[x, y, width, height]`; with `crop`, only
    /// that region (in the file's natural pixels) is drawn into it. `scale`
    /// mirrors (`-1`) about the destination's center.
    Image {
        file_id: String,
        x: f64,
        y: f64,
        width: f64,
        height: f64,
        crop: Option<ImageCrop>,
        scale: [f64; 2],
        /// Round the destination's corners.
        corner_radius: f64,
    },
}

/// `translate(x y) rotate(angle cx cy)`: local coordinates are rotated by
/// `angle` (radians, clockwise) about `(cx, cy)`, then moved by `(x, y)`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ItemTransform {
    pub x: f64,
    pub y: f64,
    pub angle: f64,
    pub cx: f64,
    pub cy: f64,
}

/// A clip region in scene coordinates: a frame's (rotated, rounded) rect.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameClip {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub angle: f64,
    pub radius: f64,
}

/// One element's drawing.
#[derive(Clone, Debug, PartialEq)]
pub struct DisplayItem {
    pub element_id: String,
    /// 0..1, the frame's opacity included.
    pub opacity: f64,
    pub transform: ItemTransform,
    /// Clip to the containing frame (scene coordinates).
    pub frame_clip: Option<FrameClip>,
    /// Exclude this rect (local coordinates) from painting: an arrow's
    /// label area.
    pub clip_out: Option<[f64; 4]>,
    /// The element's link (normalized), if any.
    pub link: Option<String>,
    pub primitives: Vec<Primitive>,
}

/// What [`build_display_list`] takes.
#[derive(Clone, Debug)]
pub struct DisplayListConfig {
    pub dark: bool,
    /// Fills "outline" arrowheads.
    pub canvas_background_color: String,
    pub frame_rendering: FrameRendering,
    /// `false` while editing: the editor's embeddables show a placeholder
    /// until validated.
    pub is_exporting: bool,
    pub embeds_validation_status: Option<HashMap<String, bool>>,
    pub now_ms: f64,
    pub utc_offset_minutes: f64,
}

impl Default for DisplayListConfig {
    fn default() -> Self {
        Self {
            dark: false,
            canvas_background_color: "#ffffff".into(),
            frame_rendering: FrameRendering::default(),
            is_exporting: true,
            embeds_validation_status: None,
            now_ms: 0.0,
            utc_offset_minutes: 0.0,
        }
    }
}

/// The display list of a scene.
#[derive(Clone, Debug, PartialEq)]
pub struct DisplayList {
    /// `viewBackgroundColor` (dark-mode filtered), painted first.
    pub background_color: String,
    pub items: Vec<DisplayItem>,
}

/// The primitives of a rough drawable (`RoughCanvas.draw` / `RoughSVG.draw`).
pub fn drawable_primitives(drawable: &Drawable) -> Vec<Primitive> {
    let o = &drawable.options;
    drawable
        .sets
        .iter()
        .map(|set| {
            let commands = ops_to_commands(&set.ops);
            match set.kind {
                OpSetType::Path => Primitive::Path {
                    commands,
                    stroke: Some(Stroke {
                        color: o.stroke.clone(),
                        width: o.stroke_width,
                        dash: o.stroke_line_dash.clone().unwrap_or_default(),
                        alpha: 1.0,
                    }),
                    fill: None,
                    clip: None,
                },
                OpSetType::FillPath => Primitive::Path {
                    commands,
                    stroke: None,
                    fill: Some(Fill {
                        color: o.fill.clone().unwrap_or_default(),
                        rule: if matches!(drawable.shape, "curve" | "polygon" | "path") {
                            FillRule::EvenOdd
                        } else {
                            FillRule::NonZero
                        },
                        alpha: 1.0,
                    }),
                    clip: None,
                },
                OpSetType::FillSketch => {
                    let mut fweight = o.fill_weight;
                    if fweight < 0.0 {
                        fweight = o.stroke_width / 2.0;
                    }
                    Primitive::Path {
                        commands,
                        stroke: Some(Stroke {
                            color: o.fill.clone().unwrap_or_default(),
                            width: fweight,
                            dash: o.fill_line_dash.clone().unwrap_or_default(),
                            alpha: 1.0,
                        }),
                        fill: None,
                        clip: None,
                    }
                }
            }
        })
        .collect()
}

/// The closed outline `getSvgPathFromStroke` draws, as commands (without its
/// two-decimal truncation).
pub fn stroke_outline_commands(points: &[[f64; 2]]) -> Vec<PathCommand> {
    let Some(&first) = points.first() else {
        return Vec::new();
    };
    let n = points.len();
    let mut out = vec![PathCommand::MoveTo(first[0], first[1])];
    for (i, p) in points.iter().enumerate() {
        let next = points[(i + 1) % n];
        out.push(PathCommand::QuadTo(
            p[0],
            p[1],
            (p[0] + next[0]) / 2.0,
            (p[1] + next[1]) / 2.0,
        ));
    }
    out.push(PathCommand::LineTo(first[0], first[1]));
    out.push(PathCommand::Close);
    out
}

fn sticky_commands(commands: &[StickyNotePathCommand]) -> Vec<PathCommand> {
    let mut out: Vec<PathCommand> = commands
        .iter()
        .map(|c| match *c {
            StickyNotePathCommand::Move(p) => PathCommand::MoveTo(p[0], p[1]),
            StickyNotePathCommand::Line(p) => PathCommand::LineTo(p[0], p[1]),
            StickyNotePathCommand::Quadratic { control, point } => {
                PathCommand::QuadTo(control[0], control[1], point[0], point[1])
            }
        })
        .collect();
    out.push(PathCommand::Close);
    out
}

fn rounded_rect(w: f64, h: f64, r: f64) -> Vec<PathCommand> {
    use PathCommand::*;
    vec![
        MoveTo(r, 0.0),
        LineTo(w - r, 0.0),
        QuadTo(w, 0.0, w, r),
        LineTo(w, h - r),
        QuadTo(w, h, w - r, h),
        LineTo(r, h),
        QuadTo(0.0, h, 0.0, h - r),
        LineTo(0.0, r),
        QuadTo(0.0, 0.0, r, 0.0),
        Close,
    ]
}

/// The primitives of a text element (`renderElementToSvg`'s text case).
fn text_primitives(element: &Element, dark: bool) -> Vec<Primitive> {
    let Some(t) = element.text() else {
        return Vec::new();
    };
    let line_height_px = get_line_height_in_px(t.font_size, t.line_height);
    let x = match t.text_align {
        TextAlign::Center => element.width / 2.0,
        TextAlign::Right => element.width,
        _ => 0.0,
    };
    let vertical_offset = get_vertical_offset(&t.font_family, t.font_size, line_height_px);
    let rtl = is_rtl(&t.text);
    let anchor = match t.text_align {
        TextAlign::Center => TextAnchor::Middle,
        TextAlign::Right => TextAnchor::End,
        _ if rtl => TextAnchor::End,
        _ => TextAnchor::Start,
    };
    let family = get_font_family_string(&t.font_family);
    let color = apply_dark_mode_filter(&element.stroke_color, dark);
    t.text
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .split('\n')
        .enumerate()
        .map(|(i, line)| Primitive::Text {
            text: line.to_owned(),
            x,
            y: i as f64 * line_height_px + vertical_offset,
            font_family: family.clone(),
            font_size: t.font_size,
            color: color.clone(),
            anchor,
            rtl,
        })
        .collect()
}

struct Builder<'a> {
    config: &'a DisplayListConfig,
    measurer: &'a dyn TextMeasurer,
    env: &'a mut dyn Env,
    items: Vec<DisplayItem>,
}

impl Builder<'_> {
    fn shape_config(&self) -> ShapeConfig {
        ShapeConfig {
            is_exporting: self.config.is_exporting,
            canvas_background_color: self.config.canvas_background_color.clone(),
            embeds_validation_status: self.config.embeds_validation_status.clone(),
            dark: self.config.dark,
        }
    }

    fn element(&mut self, element: &Element, map: ElementsMap<'_>) {
        let dark = self.config.dark;
        let [x1, y1, x2, y2, _, _] = get_element_absolute_coords(element, map, false);
        let mut cx = (x2 - x1) / 2.0 - (element.x - x1);
        let mut cy = (y2 - y1) / 2.0 - (element.y - y1);
        let (mut x, mut y) = (element.x, element.y);
        if element.text().is_some() {
            if let Some(container) =
                get_container_element(element, map).filter(|c| is_arrow_element(c))
            {
                let [x1, y1, x2, y2, _, _] = get_element_absolute_coords(container, map, false);
                let [bx, by] = get_bound_text_element_position(container, element, map);
                cx = (x2 - x1) / 2.0 - (bx - x1);
                cy = (y2 - y1) / 2.0 - (by - y1);
                x = bx;
                y = by;
            }
        }
        let frame = get_containing_frame(element, map);
        let mut opacity = (frame.map_or(100.0, |f| f.opacity) * element.opacity) / 10000.0;
        let fr = self.config.frame_rendering;
        let frame_clip = frame
            .filter(|_| fr.enabled && fr.clip && is_frame_clippable(element, map))
            .map(|f| FrameClip {
                x: f.x,
                y: f.y,
                width: f.width,
                height: f.height,
                angle: f.angle,
                radius: frame_style::RADIUS,
            });
        let mut clip_out = None;
        let mut primitives = Vec::new();

        match &element.data {
            ElementData::StickyNote { .. } => {
                let body = sticky_commands(&get_sticky_note_path_commands(element, false));
                primitives.push(Primitive::Path {
                    commands: sticky_commands(&get_sticky_note_path_commands(element, true)),
                    stroke: None,
                    fill: Some(Fill {
                        color: "#000".into(),
                        rule: FillRule::NonZero,
                        alpha: STICKY_NOTE_SHADOW_OPACITY,
                    }),
                    clip: None,
                });
                primitives.push(Primitive::Path {
                    commands: body.clone(),
                    stroke: None,
                    fill: Some(Fill {
                        color: apply_dark_mode_filter(&element.background_color, dark),
                        rule: FillRule::NonZero,
                        alpha: 1.0,
                    }),
                    clip: None,
                });
                primitives.push(Primitive::Path {
                    commands: body.clone(),
                    stroke: Some(Stroke {
                        color: "#000".into(),
                        width: STICKY_NOTE_EDGE_SHADOW_WIDTH * 2.0,
                        dash: Vec::new(),
                        alpha: STICKY_NOTE_EDGE_SHADOW_OPACITY,
                    }),
                    fill: None,
                    clip: Some(body),
                });
                if let Some(f) = get_sticky_note_footer(
                    element,
                    self.config.now_ms,
                    self.config.utc_offset_minutes,
                ) {
                    primitives.push(Primitive::Text {
                        text: f.text,
                        x: f.x,
                        y: f.y,
                        font_family: footer::FONT_FAMILY.into(),
                        font_size: footer::FONT_SIZE,
                        color: apply_dark_mode_filter(&element.stroke_color, dark),
                        anchor: TextAnchor::End,
                        rtl: false,
                    });
                }
            }
            ElementData::Rectangle
            | ElementData::Diamond
            | ElementData::Ellipse
            | ElementData::Iframe
            | ElementData::Embeddable => {
                if let ElementShape::Single(d) =
                    generate_element_shape(element, &self.shape_config())
                {
                    primitives.extend(drawable_primitives(&d));
                }
                if is_iframe_like_element(element) {
                    opacity = element.opacity / 100.0;
                }
            }
            ElementData::Line { .. } | ElementData::Arrow(_) => {
                if let ElementShape::Linear(shapes) =
                    generate_element_shape(element, &self.shape_config())
                {
                    let evenodd = matches!(element.data, ElementData::Line { .. })
                        && is_path_a_loop(element.points().unwrap_or(&[]), 1.0)
                        && element.background_color != "transparent";
                    for d in &shapes {
                        for mut p in drawable_primitives(d) {
                            if let (true, Primitive::Path { fill: Some(f), .. }) = (evenodd, &mut p)
                            {
                                f.rule = FillRule::EvenOdd;
                            }
                            primitives.push(p);
                        }
                    }
                }
                if let Some(text) = get_bound_text_element(element, map) {
                    let [bx, by] = get_bound_text_element_position(element, text, map);
                    clip_out = Some([
                        bx - element.x - BOUND_TEXT_PADDING,
                        by - element.y - BOUND_TEXT_PADDING,
                        text.width + BOUND_TEXT_PADDING * 2.0,
                        text.height + BOUND_TEXT_PADDING * 2.0,
                    ]);
                }
            }
            ElementData::Freedraw(_) => {
                if let ElementShape::Freedraw(shapes) =
                    generate_element_shape(element, &self.shape_config())
                {
                    for shape in shapes {
                        match shape {
                            FreedrawShape::Fill(d) => primitives.extend(drawable_primitives(&d)),
                            FreedrawShape::Stroke { outline, .. } => {
                                primitives.push(Primitive::Path {
                                    commands: stroke_outline_commands(&outline),
                                    stroke: None,
                                    fill: Some(Fill {
                                        color: apply_dark_mode_filter(&element.stroke_color, dark),
                                        rule: FillRule::NonZero,
                                        alpha: 1.0,
                                    }),
                                    clip: None,
                                });
                            }
                        }
                    }
                }
            }
            ElementData::Image(img) => {
                if let Some(file_id) = img.file_id.as_deref().filter(|f| !f.is_empty()) {
                    let (dest_w, dest_h) = (element.width, element.height);
                    primitives.push(Primitive::Image {
                        file_id: file_id.to_owned(),
                        x: 0.0,
                        y: 0.0,
                        width: dest_w,
                        height: dest_h,
                        crop: img.crop.clone(),
                        scale: img.scale,
                        corner_radius: get_corner_radius(jsmath::min(dest_w, dest_h), element),
                    });
                }
            }
            ElementData::Frame { .. } | ElementData::MagicFrame { .. } => {
                if fr.enabled && fr.outline {
                    primitives.push(Primitive::Path {
                        commands: rounded_rect(element.width, element.height, frame_style::RADIUS),
                        stroke: Some(Stroke {
                            color: apply_dark_mode_filter(frame_style::STROKE_COLOR, dark),
                            width: frame_style::STROKE_WIDTH,
                            dash: Vec::new(),
                            alpha: 1.0,
                        }),
                        fill: None,
                        clip: None,
                    });
                }
            }
            ElementData::Text(_) => primitives = text_primitives(element, dark),
            ElementData::Selection | ElementData::Unknown(_) => {}
        }

        self.items.push(DisplayItem {
            element_id: element.id.clone(),
            opacity,
            transform: ItemTransform {
                x,
                y,
                angle: element.angle,
                cx,
                cy,
            },
            frame_clip,
            clip_out,
            link: element
                .link
                .as_deref()
                .filter(|l| !l.is_empty())
                .map(crate::restore::normalize_link),
            primitives,
        });

        if is_iframe_like_element(element) {
            let label = create_placeholder_embeddable_label(element, self.measurer, self.env);
            let label_map_elements = [label];
            self.element(
                &label_map_elements[0],
                ElementsMap::new(&label_map_elements),
            );
        }
    }
}

/// The display list of `elements` (non-deleted elements in z-order, as a
/// scene holds them), in scene coordinates.
///
/// Embeddables get upstream's export placeholder (label included); their
/// live content is the host's to draw over the item.
pub fn build_display_list(
    elements: &[Element],
    view_background_color: &str,
    config: &DisplayListConfig,
    m: &dyn TextMeasurer,
    env: &mut dyn Env,
) -> DisplayList {
    let map = ElementsMap::non_deleted(elements);
    let mut b = Builder {
        config,
        measurer: m,
        env,
        items: Vec::new(),
    };
    for element in elements.iter().filter(|e| !is_iframe_like_element(e)) {
        if element.is_deleted {
            continue;
        }
        let contained = element
            .text()
            .and_then(|t| t.container_id.as_deref())
            .filter(|c| !c.is_empty())
            .is_some_and(|c| map.get(c).is_some());
        if contained {
            continue;
        }
        b.element(element, map);
        if let Some(bound) = get_bound_text_element(element, map) {
            b.element(bound, map);
        }
    }
    for element in elements.iter().filter(|e| is_iframe_like_element(e)) {
        if !element.is_deleted {
            b.element(element, map);
        }
    }
    DisplayList {
        background_color: apply_dark_mode_filter(view_background_color, config.dark),
        items: b.items,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::env::DeterministicEnv;
    use crate::text::measurements::TestMeasurer;
    use serde_json::json;

    fn el(v: serde_json::Value) -> Element {
        Element::from_json(v).unwrap()
    }

    #[test]
    fn items_follow_svg_paint_order() {
        let base = json!({"angle": 0, "strokeColor": "#1e1e1e", "backgroundColor": "transparent",
            "fillStyle": "solid", "strokeWidth": 2, "strokeStyle": "solid", "roughness": 1,
            "opacity": 100, "groupIds": [], "frameId": null, "roundness": null, "seed": 1,
            "version": 1, "versionNonce": 0, "isDeleted": false, "updated": 1, "link": null,
            "locked": false});
        let with = |extra: serde_json::Value| {
            let mut v = base.clone();
            v.as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            el(v)
        };
        let elements = vec![
            with(
                json!({"id": "emb", "type": "embeddable", "x": 0, "y": 0, "width": 100, "height": 50, "boundElements": null}),
            ),
            with(
                json!({"id": "r", "type": "rectangle", "x": 0, "y": 0, "width": 100, "height": 50,
                "backgroundColor": "#ffc9c9", "fillStyle": "hachure", "angle": 0.5,
                "boundElements": [{"id": "t", "type": "text"}]}),
            ),
            with(
                json!({"id": "t", "type": "text", "x": 10, "y": 12.5, "width": 80, "height": 25,
                "boundElements": null, "text": "hi", "originalText": "hi", "fontSize": 20,
                "fontFamily": 5, "textAlign": "center", "verticalAlign": "middle",
                "containerId": "r", "lineHeight": 1.25, "autoResize": true}),
            ),
        ];
        let list = build_display_list(
            &elements,
            "#ffffff",
            &DisplayListConfig::default(),
            &TestMeasurer::new(),
            &mut DeterministicEnv::new(1),
        );
        let ids: Vec<&str> = list.items.iter().map(|i| i.element_id.as_str()).collect();
        // bound text after its container, embeddables (and their label) last
        assert_eq!(ids, ["r", "t", "emb", "id0"]);
        let rect = &list.items[0];
        assert_eq!(rect.transform.angle, 0.5);
        assert_eq!((rect.transform.cx, rect.transform.cy), (50.0, 25.0));
        // hachure fill first, then the stroke
        assert!(
            matches!(&rect.primitives[0], Primitive::Path { stroke: Some(s), .. } if s.color == "#ffc9c9")
        );
        assert!(
            matches!(&list.items[1].primitives[0], Primitive::Text { text, anchor: TextAnchor::Middle, .. } if text == "hi")
        );
        assert!(to_svg_path(&ops_to_commands(&[Op::Move([0.0, 1.5])])) == "M0 1.5");
    }
}
