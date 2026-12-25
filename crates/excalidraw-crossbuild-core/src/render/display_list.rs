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
use std::sync::Arc;

use super::color::apply_dark_mode_filter;
use super::shape::{generate_element_shape, ElementShape, FreedrawShape, ShapeConfig};
use super::static_svg::{create_placeholder_embeddable_label, frame_style, is_rtl, FrameRendering};
use super::sticky_note::{
    footer, get_sticky_note_footer, get_sticky_note_path_commands, StickyNotePathCommand,
    STICKY_NOTE_EDGE_SHADOW_OPACITY, STICKY_NOTE_EDGE_SHADOW_WIDTH, STICKY_NOTE_SHADOW_OPACITY,
};
use crate::env::Env;
use crate::geometry::bounds::{get_element_absolute_coords, get_element_bounds, Bounds};
use crate::geometry::frame::{get_containing_frame, is_frame_clippable};
use crate::geometry::linear_element_editor::get_bound_text_element_position;
use crate::geometry::type_checks::{
    get_bound_text_element, get_container_element, is_arrow_element, is_frame_like_element,
    is_iframe_like_element, ElementIndex, ElementsMap,
};
use crate::geometry::utils::{get_corner_radius, is_path_a_loop};
use crate::geometry::viewport::bounds_in_viewport;
use crate::model::{Element, ElementData, ImageCrop, TextAlign};
use crate::rough::jsmath::{self, number_to_string as s};
use crate::rough::{Drawable, Op, OpSetType};
use crate::text::font::{
    custom_font_metadata_generation, get_font_family_string, get_vertical_offset,
};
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
    /// A frame's name label, which upstream puts over the canvas as a DOM
    /// element (`App.renderFrameNames`). It keeps a constant size on screen,
    /// so unlike every other primitive only its anchor and width are in
    /// local (scene) units; its font size and offsets are in screen units
    /// (CSS px, Android dp: the units upstream's `zoom` maps scene units to).
    /// See [`frame_name_item`] for how to draw it.
    FrameName {
        /// `getFrameLikeTitle(frame)`, white space collapsed as the label's
        /// `white-space: nowrap` does. May be empty.
        text: String,
        /// The anchor: the frame's top-left corner (local units).
        x: f64,
        y: f64,
        /// The frame's width (local units): the label is cut to `max_width ×
        /// zoom` screen units, with an ellipsis (`maxWidth`, `text-overflow:
        /// ellipsis`, `overflow: hidden`).
        max_width: f64,
        /// CSS `font-family` list (Assistant, upstream's UI font).
        font_family: String,
        /// Screen units.
        font_size: f64,
        /// The label box's height in screen units (`font_size ×
        /// nameLineHeight`).
        line_height: f64,
        /// Screen units between the box's bottom edge and the anchor, the
        /// box being above it (`nameOffsetY`).
        offset_y: f64,
        /// Screen units from the box's top edge down to the text's
        /// alphabetic baseline, as CSS lays out one line of Assistant.
        baseline: f64,
        /// CSS color (not dark-mode filtered: upstream's label isn't).
        color: String,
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
    /// Shared with [`DisplayListCache`]: a cached build hands out the
    /// cached fragment without copying it.
    pub primitives: Arc<[Primitive]>,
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
    /// The part of the scene on screen, `[x1, y1, x2, y2]` in scene
    /// coordinates: only elements whose bounds intersect it are drawn
    /// (`Renderer.getVisibleCanvasElements`, `isElementInViewport`); bound
    /// text goes with its container. `None` draws every element, as an
    /// export does.
    pub viewport: Option<[f64; 4]>,
    /// Add each drawn frame's name label (a [`Primitive::FrameName`] item)
    /// after all elements, as the editor shows them over its canvas, when
    /// `frame_rendering` has `enabled` and `name`. An export leaves them out:
    /// it draws the names as text elements instead
    /// (`addFrameLabelsAsTextElements`, [`super::export`]).
    pub frame_names: bool,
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
            viewport: None,
            frame_names: true,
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

/// The metrics of the bundled `Assistant-Regular` (its `head` and `hhea`
/// tables), which a browser lays the frame-name label out with. Upstream's
/// `FONT_METADATA` for Assistant gives 2048 units per em, which its canvas
/// text uses; the DOM label uses the font file.
mod assistant_hhea {
    pub const UNITS_PER_EM: f64 = 1000.0;
    pub const ASCENDER: f64 = 1021.0;
    pub const DESCENDER: f64 = -287.0;
}

/// CSS `white-space: nowrap`: runs of white space become one space, and
/// white space at the start and end of the line goes.
fn collapse_white_space(text: &str) -> String {
    text.split([' ', '\t', '\n', '\r', '\u{c}'])
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// The name label of `frame`: what `App.renderFrameNames`
/// (`packages/excalidraw/components/App.tsx`) renders as a `<div>` over the
/// canvas, as a display item.
///
/// The `<div>`'s style, which [`Primitive::FrameName`] carries:
/// - `left`: the frame's `x` on screen; `bottom`: `nameOffsetY` screen px
///   above the frame's `y` on screen. The frame's `angle` is ignored.
/// - `fontSize: nameFontSize`, `lineHeight: nameLineHeight`, `color`:
///   `nameColorDarkTheme` / `nameColorLightTheme`, the font: the editor's UI
///   font (`--ui-font`: Assistant first).
/// - `maxWidth: frame.width × zoom`, `white-space: nowrap`, `overflow:
///   hidden`, `text-overflow: ellipsis`.
/// - `opacity: renderState.opacity` (`resolveElementRenderState`): the
///   frame's own opacity.
///
/// To draw it, with `zoom` the view's screen units per scene unit: put the
/// anchor `(x, y)` through the item's transform and the view, then work in
/// screen units from there (scale by `1 / zoom` in local units). The box
/// spans `[0, max_width × zoom]` across and `[-offset_y - line_height,
/// -offset_y]` down; clip to it. Draw `text` at
/// `(0, -offset_y - line_height + baseline)`, left-aligned, in `font_family`
/// at `font_size`; if it is
/// wider than the box, draw the longest prefix (whole graphemes) that fits
/// with "…" appended, or only "…" (clipped) when none does. The text has to
/// be measured at the current zoom, so the renderer does it with its
/// platform's text measurement.
///
/// DEVIATION: the label's font falls back to the canvas fallbacks of
/// Assistant ([`get_font_family_string`]), not to the UI font's
/// `system-ui` list. The editor's frame-name input (`editingFrame`) and a
/// focused search match (no `maxWidth`) have no counterpart here: an app
/// edits names its own way.
fn frame_name_item(frame: &Element, opacity: f64, dark: bool) -> DisplayItem {
    use crate::model::{font_family::ASSISTANT, FontFamily};
    let family = FontFamily::Id(ASSISTANT);
    let font_size = frame_style::NAME_FONT_SIZE;
    let line_height = font_size * frame_style::NAME_LINE_HEIGHT;
    // CSS's half-leading model, which `getVerticalOffset` also follows
    let em = font_size / assistant_hhea::UNITS_PER_EM;
    let half_leading =
        (line_height - em * assistant_hhea::ASCENDER + em * assistant_hhea::DESCENDER) / 2.0;
    let baseline = em * assistant_hhea::ASCENDER + half_leading;
    let text = super::export::get_frame_like_title(frame);
    DisplayItem {
        element_id: frame.id.clone(),
        opacity,
        transform: ItemTransform {
            x: frame.x,
            y: frame.y,
            angle: 0.0,
            cx: 0.0,
            cy: 0.0,
        },
        frame_clip: None,
        clip_out: None,
        link: None,
        primitives: Arc::from([Primitive::FrameName {
            text: collapse_white_space(&text),
            x: 0.0,
            y: 0.0,
            max_width: frame.width,
            font_family: get_font_family_string(&family),
            font_size,
            line_height,
            offset_y: frame_style::NAME_OFFSET_Y,
            baseline,
            color: if dark {
                frame_style::NAME_COLOR_DARK_THEME
            } else {
                frame_style::NAME_COLOR_LIGHT_THEME
            }
            .to_owned(),
        }]),
    }
}

/// The config fields a fragment's primitives depend on, plus the custom font
/// metadata generation (a custom family's vertical offset reads it). A cache
/// built under one key is cleared when the key changes.
#[derive(Clone, Debug, PartialEq)]
struct ConfigKey {
    dark: bool,
    canvas_background_color: String,
    is_exporting: bool,
    frame_rendering: FrameRendering,
    embeds_validation_status: Option<HashMap<String, bool>>,
    font_metadata_generation: u64,
}

impl ConfigKey {
    fn of(config: &DisplayListConfig) -> Self {
        Self {
            dark: config.dark,
            canvas_background_color: config.canvas_background_color.clone(),
            is_exporting: config.is_exporting,
            frame_rendering: config.frame_rendering,
            embeds_validation_status: config.embeds_validation_status.clone(),
            font_metadata_generation: custom_font_metadata_generation(),
        }
    }
}

/// What the cache keeps for one element: the element it was computed from,
/// its bounds once a viewport needed them, and its fragment once drawn.
#[derive(Clone, Debug)]
struct CacheEntry {
    element: Element,
    /// `getElementBounds` (upstream caches them per element too:
    /// `ElementBounds.boundsCache`). Only taken for elements that aren't
    /// bound text, whose bounds don't depend on other elements.
    bounds: Option<Bounds>,
    fragment: Option<Fragment>,
}

/// A drawn element's primitives and its absolute coords
/// (`getElementAbsoluteCoords`; a linear element's come from its generated
/// curve, which upstream's `ShapeCache` also keeps). The coords are only used
/// for elements other than text, whose coords depend on an arrow container.
#[derive(Clone, Debug)]
struct Fragment {
    primitives: Arc<[Primitive]>,
    coords: [f64; 6],
}

/// Cache of each element's primitives for [`build_display_list_cached`].
///
/// Ports the idea of upstream's `ShapeCache` (`packages/element/src/shape.ts`:
/// generated shapes kept per element, by theme) and of `renderElement.ts`'s
/// `elementWithCanvasCache`. Only the primitives are cached, since they
/// depend on the element alone; the transform, frame clip, opacity and clip
/// rect depend on other elements and are computed on every build. With a
/// viewport, each element's bounds are cached too, so elements off screen
/// cost a lookup.
///
/// DEVIATION: upstream keys its cache by the element object (a `WeakMap`).
/// Elements are values here, so an entry is keyed by element id and hits only
/// when `version` and `version_nonce` match and the whole element equals the
/// one the fragment was built from. Any edit, reconcile, undo or replaced
/// scene therefore misses.
///
/// DEVIATION: zoom is not a key. Upstream's canvas cache is a bitmap per zoom
/// level; a display list is in scene coordinates, so one fragment serves every
/// zoom.
///
/// Not cached: iframe-like elements and their placeholder labels (the label's
/// id and seed come from `env` on every build), and a sticky note's footer
/// (it shows the time).
#[derive(Debug, Default)]
pub struct DisplayListCache {
    key: Option<ConfigKey>,
    entries: HashMap<String, CacheEntry>,
    /// Fragments generated (not hit), for the tests.
    #[cfg(test)]
    misses: usize,
}

impl DisplayListCache {
    pub fn new() -> Self {
        Self::default()
    }

    /// Drops every fragment.
    pub fn clear(&mut self) {
        self.entries.clear();
        self.key = None;
    }

    /// The number of cached fragments.
    pub fn len(&self) -> usize {
        self.entries
            .values()
            .filter(|e| e.fragment.is_some())
            .count()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Clears the cache unless it was built under `key`.
    fn prepare(&mut self, key: ConfigKey) {
        if self.key.as_ref() != Some(&key) {
            self.entries.clear();
            self.key = Some(key);
        }
    }

    fn get(&self, element: &Element) -> Option<&CacheEntry> {
        let entry = self.entries.get(&element.id)?;
        (entry.element.version == element.version
            && entry.element.version_nonce == element.version_nonce
            && entry.element == *element)
            .then_some(entry)
    }

    /// The entry for `element`, replaced by an empty one unless it was
    /// computed from this very element.
    fn entry(&mut self, element: &Element) -> &mut CacheEntry {
        if self.get(element).is_none() {
            self.entries.insert(
                element.id.clone(),
                CacheEntry {
                    element: element.clone(),
                    bounds: None,
                    fragment: None,
                },
            );
        }
        self.entries.get_mut(&element.id).expect("inserted above")
    }

    fn insert(&mut self, element: &Element, primitives: &Arc<[Primitive]>, coords: [f64; 6]) {
        #[cfg(test)]
        {
            self.misses += 1;
        }
        self.entry(element).fragment = Some(Fragment {
            primitives: Arc::clone(primitives),
            coords,
        });
    }

    /// Drops the entries of elements no longer in the scene (deleted or
    /// removed). Elements outside the viewport keep theirs, so panning
    /// doesn't regenerate them.
    fn retain_scene(&mut self, map: ElementsMap<'_>) {
        self.entries.retain(|id, _| map.get(id).is_some());
    }
}

struct Builder<'a> {
    config: &'a DisplayListConfig,
    measurer: &'a dyn TextMeasurer,
    env: &'a mut dyn Env,
    items: Vec<DisplayItem>,
    cache: Option<&'a mut DisplayListCache>,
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

    /// The element's own primitives, without a sticky note's footer. Depends on
    /// the element and the config only.
    fn primitives_of(&self, element: &Element) -> Vec<Primitive> {
        let dark = self.config.dark;
        let fr = self.config.frame_rendering;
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
            }
            ElementData::Freedraw(_) => {
                if let ElementShape::Freedraw(shapes) =
                    generate_element_shape(element, &self.shape_config())
                {
                    for shape in shapes {
                        match shape {
                            FreedrawShape::Fill(d) => primitives.extend(drawable_primitives(&d)),
                            FreedrawShape::Stroke { outline } => {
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
        primitives
    }

    /// [`Self::primitives_of`] and the element's absolute coords, from the
    /// cache when it holds a fragment for `element`, and stored in it when
    /// not. A text element's coords are always computed: they depend on its
    /// container.
    fn cached_fragment(
        &mut self,
        element: &Element,
        map: ElementsMap<'_>,
    ) -> (Arc<[Primitive]>, [f64; 6]) {
        if let Some(found) = self
            .cache
            .as_deref()
            .and_then(|c| c.get(element))
            .and_then(|e| e.fragment.as_ref())
        {
            let coords = if element.text().is_none() {
                found.coords
            } else {
                get_element_absolute_coords(element, map, false)
            };
            return (Arc::clone(&found.primitives), coords);
        }
        let primitives: Arc<[Primitive]> = self.primitives_of(element).into();
        let coords = get_element_absolute_coords(element, map, false);
        if let Some(cache) = self.cache.as_deref_mut() {
            cache.insert(element, &primitives, coords);
        }
        (primitives, coords)
    }

    /// Whether `element` (not bound text) is drawn: always without a
    /// viewport, else when `isElementInViewport`. Its bounds come from the
    /// cache when it has them.
    fn in_viewport(&mut self, element: &Element, map: ElementsMap<'_>) -> bool {
        let Some(viewport) = self.config.viewport else {
            return true;
        };
        let bounds = match self.cache.as_deref_mut() {
            Some(cache) => *cache
                .entry(element)
                .bounds
                .get_or_insert_with(|| get_element_bounds(element, map, false)),
            None => get_element_bounds(element, map, false),
        };
        bounds_in_viewport(bounds, viewport)
    }

    /// Adds `element`'s item, then its placeholder label if it is an
    /// embeddable. `cacheable` is false for placeholder labels, whose ids come
    /// from `env`.
    fn element(&mut self, element: &Element, map: ElementsMap<'_>, cacheable: bool) {
        let dark = self.config.dark;
        let iframe_like = is_iframe_like_element(element);
        let (mut primitives, [x1, y1, x2, y2, _, _]) = if cacheable && !iframe_like {
            self.cached_fragment(element, map)
        } else {
            (
                self.primitives_of(element).into(),
                get_element_absolute_coords(element, map, false),
            )
        };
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
        if iframe_like {
            opacity = element.opacity / 100.0;
        }
        // Depends on the bound text, another element: never cached.
        let clip_out = match &element.data {
            ElementData::Line { .. } | ElementData::Arrow(_) => {
                get_bound_text_element(element, map).map(|text| {
                    let [bx, by] = get_bound_text_element_position(element, text, map);
                    [
                        bx - element.x - BOUND_TEXT_PADDING,
                        by - element.y - BOUND_TEXT_PADDING,
                        text.width + BOUND_TEXT_PADDING * 2.0,
                        text.height + BOUND_TEXT_PADDING * 2.0,
                    ]
                })
            }
            _ => None,
        };
        if let ElementData::StickyNote { .. } = &element.data {
            if let Some(f) =
                get_sticky_note_footer(element, self.config.now_ms, self.config.utc_offset_minutes)
            {
                let mut with_footer = primitives.to_vec();
                with_footer.push(Primitive::Text {
                    text: f.text,
                    x: f.x,
                    y: f.y,
                    font_family: footer::FONT_FAMILY.into(),
                    font_size: footer::FONT_SIZE,
                    color: apply_dark_mode_filter(&element.stroke_color, dark),
                    anchor: TextAnchor::End,
                    rtl: false,
                });
                primitives = with_footer.into();
            }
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

        if iframe_like {
            let label = create_placeholder_embeddable_label(element, self.measurer, self.env);
            let label_map_elements = [label];
            self.element(
                &label_map_elements[0],
                ElementsMap::new(&label_map_elements),
                false,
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
    build(elements, view_background_color, config, m, env, None)
}

/// [`build_display_list`], reusing the primitives `cache` holds for each
/// element. The result is the same as [`build_display_list`]'s; the cache
/// follows the scene: fragments of elements not drawn this time are dropped.
/// See [`DisplayListCache`].
pub fn build_display_list_cached(
    elements: &[Element],
    view_background_color: &str,
    config: &DisplayListConfig,
    m: &dyn TextMeasurer,
    env: &mut dyn Env,
    cache: &mut DisplayListCache,
) -> DisplayList {
    build(elements, view_background_color, config, m, env, Some(cache))
}

fn build(
    elements: &[Element],
    view_background_color: &str,
    config: &DisplayListConfig,
    m: &dyn TextMeasurer,
    env: &mut dyn Env,
    mut cache: Option<&mut DisplayListCache>,
) -> DisplayList {
    if let Some(c) = cache.as_deref_mut() {
        c.prepare(ConfigKey::of(config));
    }
    // every element is looked up several times (frame, container, bound text)
    let index = ElementIndex::non_deleted(elements);
    let map = index.map();
    let items = {
        let mut b = Builder {
            config,
            measurer: m,
            env,
            items: Vec::new(),
            cache: cache.as_deref_mut(),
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
            if contained || !b.in_viewport(element, map) {
                continue;
            }
            b.element(element, map, true);
            if let Some(bound) = get_bound_text_element(element, map) {
                b.element(bound, map, true);
            }
        }
        for element in elements.iter().filter(|e| is_iframe_like_element(e)) {
            if !element.is_deleted && b.in_viewport(element, map) {
                b.element(element, map, true);
            }
        }
        // `App.renderFrameNames`: every non-deleted frame-like element in
        // view, in scene order, over all elements
        let fr = config.frame_rendering;
        if config.frame_names && fr.enabled && fr.name {
            for frame in elements.iter().filter(|e| is_frame_like_element(e)) {
                if frame.is_deleted || !b.in_viewport(frame, map) {
                    continue;
                }
                // `resolveElementRenderState`'s opacity, as for the frame's
                // own item
                let containing = get_containing_frame(frame, map);
                let opacity = (containing.map_or(100.0, |f| f.opacity) * frame.opacity) / 10000.0;
                b.items.push(frame_name_item(frame, opacity, config.dark));
            }
        }
        b.items
    };
    if let Some(c) = cache {
        c.retain_scene(map);
    }
    DisplayList {
        background_color: apply_dark_mode_filter(view_background_color, config.dark),
        items,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::env::DeterministicEnv;
    use crate::mutate;
    use crate::text::font::{set_custom_font_metadata, FontMetadata, FontMetrics};
    use crate::text::measurements::TestMeasurer;
    use serde_json::json;

    fn el(v: serde_json::Value) -> Element {
        Element::from_json(v).unwrap()
    }

    #[test]
    fn items_follow_svg_paint_order() {
        let _registry = registry_lock();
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

    /// The font registry is process-global. Every test in this module holds
    /// this lock, so a registration in one test cannot change another's build.
    fn registry_lock() -> std::sync::MutexGuard<'static, ()> {
        static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
        LOCK.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn shape(extra: serde_json::Value) -> Element {
        let mut v = json!({"angle": 0, "strokeColor": "#1e1e1e", "backgroundColor": "transparent",
            "fillStyle": "solid", "strokeWidth": 2, "strokeStyle": "solid", "roughness": 1,
            "opacity": 100, "groupIds": [], "frameId": null, "roundness": null, "seed": 1,
            "version": 1, "versionNonce": 0, "isDeleted": false, "updated": 1, "link": null,
            "locked": false});
        v.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        el(v)
    }

    /// A rectangle with a bound label, an ellipse, a text with a custom font,
    /// a sticky note, an arrow and an embeddable.
    fn cache_scene() -> Vec<Element> {
        vec![
            shape(
                json!({"id": "r", "type": "rectangle", "x": 0, "y": 0, "width": 100, "height": 50,
                "backgroundColor": "#ffc9c9", "fillStyle": "hachure",
                "boundElements": [{"id": "t", "type": "text"}]}),
            ),
            shape(
                json!({"id": "t", "type": "text", "x": 10, "y": 12.5, "width": 80, "height": 25,
                "boundElements": null, "text": "hi", "originalText": "hi", "fontSize": 20,
                "fontFamily": 5, "textAlign": "center", "verticalAlign": "middle",
                "containerId": "r", "lineHeight": 1.25, "autoResize": true}),
            ),
            shape(
                json!({"id": "e", "type": "ellipse", "x": 200, "y": 0, "width": 80, "height": 80,
                "backgroundColor": "#a5d8ff", "fillStyle": "solid", "boundElements": null}),
            ),
            shape(
                json!({"id": "c", "type": "text", "x": 0, "y": 200, "width": 120, "height": 25,
                "boundElements": null, "text": "custom", "originalText": "custom", "fontSize": 20,
                "fontFamily": "google:Cache Test Font", "textAlign": "left", "verticalAlign": "top",
                "containerId": null, "lineHeight": 1.25, "autoResize": true}),
            ),
            shape(
                json!({"id": "s", "type": "stickynote", "baseHeight": 120, "x": 300, "y": 0, "width": 120,
                "height": 120, "backgroundColor": "#fff3bf", "boundElements": null}),
            ),
            shape(
                json!({"id": "a", "type": "arrow", "x": 0, "y": 100, "width": 100, "height": 0,
                "points": [[0, 0], [100, 0]], "startBinding": null, "endBinding": null,
                "startArrowhead": null, "endArrowhead": "arrow", "boundElements": null,
                "lastCommittedPoint": null}),
            ),
            shape(
                json!({"id": "m", "type": "embeddable", "x": 0, "y": 300, "width": 100,
                "height": 50, "boundElements": null}),
            ),
        ]
    }

    fn uncached(elements: &[Element], config: &DisplayListConfig) -> DisplayList {
        build_display_list(
            elements,
            "#ffffff",
            config,
            &TestMeasurer::new(),
            &mut DeterministicEnv::new(1),
        )
    }

    fn cached(
        elements: &[Element],
        config: &DisplayListConfig,
        cache: &mut DisplayListCache,
    ) -> DisplayList {
        build_display_list_cached(
            elements,
            "#ffffff",
            config,
            &TestMeasurer::new(),
            &mut DeterministicEnv::new(1),
            cache,
        )
    }

    fn index_of(elements: &[Element], id: &str) -> usize {
        elements.iter().position(|e| e.id == id).unwrap()
    }

    fn text_y(list: &DisplayList, id: &str) -> f64 {
        let item = list.items.iter().find(|i| i.element_id == id).unwrap();
        match &item.primitives[0] {
            Primitive::Text { y, .. } => *y,
            other => panic!("expected text, got {other:?}"),
        }
    }

    #[test]
    fn cold_and_warm_builds_match_uncached() {
        let _registry = registry_lock();
        let elements = cache_scene();
        let config = DisplayListConfig::default();
        let want = uncached(&elements, &config);
        let mut cache = DisplayListCache::new();
        assert_eq!(cached(&elements, &config, &mut cache), want);
        // every element but the iframe-like one is cached
        assert_eq!(cache.len(), elements.len() - 1);
        let misses = cache.misses;
        assert_eq!(cached(&elements, &config, &mut cache), want);
        assert_eq!(cache.misses, misses, "a warm build generates nothing");
        cache.clear();
        assert!(cache.is_empty());
        assert_eq!(cached(&elements, &config, &mut cache), want);
    }

    #[test]
    fn moved_element_is_regenerated() {
        let _registry = registry_lock();
        let mut elements = cache_scene();
        let config = DisplayListConfig::default();
        let mut cache = DisplayListCache::new();
        cached(&elements, &config, &mut cache);
        let misses = cache.misses;
        let r = index_of(&elements, "r");
        mutate::mutate_element(&mut elements[r], &mut DeterministicEnv::new(2), |e| {
            e.x += 25.0;
        });
        assert_eq!(
            cached(&elements, &config, &mut cache),
            uncached(&elements, &config)
        );
        assert_eq!(
            cache.misses,
            misses + 1,
            "only the moved rectangle is regenerated"
        );
    }

    #[test]
    fn deleted_element_is_pruned() {
        let _registry = registry_lock();
        let mut elements = cache_scene();
        let config = DisplayListConfig::default();
        let mut cache = DisplayListCache::new();
        cached(&elements, &config, &mut cache);
        let e = index_of(&elements, "e");
        mutate::mutate_element(&mut elements[e], &mut DeterministicEnv::new(2), |el| {
            el.is_deleted = true;
        });
        assert_eq!(
            cached(&elements, &config, &mut cache),
            uncached(&elements, &config)
        );
        assert_eq!(cache.len(), elements.len() - 2, "ellipse and embeddable");
        assert!(!cache.entries.contains_key("e"));
    }

    #[test]
    fn same_version_different_content_is_not_stale() {
        let _registry = registry_lock();
        let elements = cache_scene();
        let config = DisplayListConfig::default();
        let mut cache = DisplayListCache::new();
        cached(&elements, &config, &mut cache);
        let misses = cache.misses;
        let mut replaced = elements.clone();
        let e = index_of(&replaced, "e");
        replaced[e].background_color = "#ffc9c9".into();
        assert_eq!(replaced[e].version, elements[e].version);
        assert_eq!(replaced[e].version_nonce, elements[e].version_nonce);
        assert_eq!(
            cached(&replaced, &config, &mut cache),
            uncached(&replaced, &config)
        );
        assert_eq!(cache.misses, misses + 1);
    }

    #[test]
    fn theme_flip_rebuilds_and_matches_uncached() {
        let _registry = registry_lock();
        let elements = cache_scene();
        let mut config = DisplayListConfig::default();
        let mut cache = DisplayListCache::new();
        let light = cached(&elements, &config, &mut cache);
        assert_eq!(light, uncached(&elements, &config));
        config.dark = true;
        let misses = cache.misses;
        let dark = cached(&elements, &config, &mut cache);
        assert_eq!(dark, uncached(&elements, &config));
        assert_ne!(dark, light);
        assert_eq!(cache.misses, misses + 6, "every fragment is regenerated");
        config.dark = false;
        assert_eq!(cached(&elements, &config, &mut cache), light);
    }

    #[test]
    fn custom_font_metadata_change_rebuilds_text() {
        let _registry = registry_lock();
        let elements = cache_scene();
        let config = DisplayListConfig::default();
        let mut cache = DisplayListCache::new();
        let before = cached(&elements, &config, &mut cache);
        let y_before = text_y(&before, "c");
        set_custom_font_metadata(
            "google:Cache Test Font",
            FontMetadata {
                metrics: FontMetrics {
                    units_per_em: 1000.0,
                    ascender: 800.0,
                    descender: -200.0,
                    line_height: 1.2,
                },
                deprecated: false,
                private: false,
                local: false,
                fallback: false,
            },
        );
        let after = cached(&elements, &config, &mut cache);
        assert_eq!(after, uncached(&elements, &config));
        assert_ne!(text_y(&after, "c"), y_before);
    }

    #[test]
    fn iframe_like_elements_and_labels_are_not_cached() {
        let _registry = registry_lock();
        let elements = cache_scene();
        let config = DisplayListConfig::default();
        let mut cache = DisplayListCache::new();
        let want = uncached(&elements, &config);
        assert_eq!(cached(&elements, &config, &mut cache), want);
        assert!(!cache.entries.contains_key("m"));
        assert!(!cache.entries.contains_key("id0"));
        assert_eq!(cached(&elements, &config, &mut cache), want);
        assert!(want.items.iter().any(|i| i.element_id == "id0"));
    }

    fn drawn_ids(list: &DisplayList) -> Vec<&str> {
        list.items.iter().map(|i| i.element_id.as_str()).collect()
    }

    #[test]
    fn viewport_culls_elements_and_keeps_their_fragments() {
        let _registry = registry_lock();
        let elements = cache_scene();
        let small = DisplayListConfig {
            viewport: Some([0.0, 0.0, 150.0, 150.0]),
            ..DisplayListConfig::default()
        };
        let all = DisplayListConfig {
            viewport: Some([-1000.0, -1000.0, 2000.0, 2000.0]),
            ..DisplayListConfig::default()
        };
        // the rectangle (with its label) and the arrow are in view
        let want_small = uncached(&elements, &small);
        assert_eq!(drawn_ids(&want_small), ["r", "t", "a"]);
        // a viewport holding everything draws what no viewport draws
        let want_all = uncached(&elements, &DisplayListConfig::default());
        assert_eq!(uncached(&elements, &all), want_all);

        let mut cache = DisplayListCache::new();
        assert_eq!(cached(&elements, &small, &mut cache), want_small);
        assert_eq!(cache.len(), 3);
        assert_eq!(cached(&elements, &all, &mut cache), want_all);
        let misses = cache.misses;
        // panning away and back generates nothing: fragments off screen stay
        assert_eq!(cached(&elements, &small, &mut cache), want_small);
        assert_eq!(cached(&elements, &all, &mut cache), want_all);
        assert_eq!(cache.misses, misses);
        assert_eq!(cache.len(), elements.len() - 1);
    }

    #[test]
    fn a_moved_element_enters_the_viewport() {
        let _registry = registry_lock();
        let mut elements = cache_scene();
        let small = DisplayListConfig {
            viewport: Some([0.0, 0.0, 150.0, 150.0]),
            ..DisplayListConfig::default()
        };
        let mut cache = DisplayListCache::new();
        cached(&elements, &small, &mut cache);
        // the cached bounds of the ellipse must not keep it out once it moves
        let i = index_of(&elements, "e");
        mutate::mutate_element(&mut elements[i], &mut DeterministicEnv::new(3), |e| {
            e.x = 40.0;
        });
        let list = cached(&elements, &small, &mut cache);
        assert_eq!(list, uncached(&elements, &small));
        assert!(drawn_ids(&list).contains(&"e"));
    }

    /// A named frame holding a rectangle, an unnamed frame, and a deleted
    /// frame.
    fn frame_scene(name: &str) -> Vec<Element> {
        vec![
            shape(
                json!({"id": "f", "type": "frame", "x": 10, "y": 20, "width": 200, "height": 100,
                "name": name, "opacity": 50, "boundElements": null}),
            ),
            shape(
                json!({"id": "r", "type": "rectangle", "x": 20, "y": 30, "width": 50, "height": 40,
                "frameId": "f", "boundElements": null}),
            ),
            shape(
                json!({"id": "g", "type": "frame", "x": 500, "y": 0, "width": 80, "height": 80,
                "name": null, "boundElements": null}),
            ),
            shape(
                json!({"id": "d", "type": "frame", "x": 0, "y": 500, "width": 80, "height": 80,
                "name": "gone", "isDeleted": true, "boundElements": null}),
            ),
        ]
    }

    fn frame_names(list: &DisplayList) -> Vec<(&str, &Primitive)> {
        list.items
            .iter()
            .filter(|i| matches!(&i.primitives[..], [Primitive::FrameName { .. }]))
            .map(|i| (i.element_id.as_str(), &i.primitives[0]))
            .collect()
    }

    #[test]
    fn frames_get_name_labels_after_all_elements() {
        let _registry = registry_lock();
        let elements = frame_scene("  My \n  frame ");
        for dark in [false, true] {
            let config = DisplayListConfig {
                dark,
                ..DisplayListConfig::default()
            };
            let list = uncached(&elements, &config);
            assert_eq!(drawn_ids(&list), ["f", "r", "g", "f", "g"]);
            let mut cache = DisplayListCache::new();
            assert_eq!(cached(&elements, &config, &mut cache), list);
            let item = &list.items[3];
            assert_eq!(item.opacity, 0.5);
            assert_eq!((item.transform.x, item.transform.y), (10.0, 20.0));
            assert_eq!(item.transform.angle, 0.0);
            assert_eq!(item.frame_clip, None);
            let names = frame_names(&list);
            let Primitive::FrameName {
                text,
                x,
                y,
                max_width,
                font_family,
                font_size,
                line_height,
                offset_y,
                baseline,
                color,
            } = names[0].1
            else {
                unreachable!()
            };
            assert_eq!(text, "My frame");
            assert_eq!((*x, *y, *max_width), (0.0, 0.0, 200.0));
            assert!(font_family.starts_with("Assistant"), "{font_family}");
            assert_eq!((*font_size, *line_height, *offset_y), (14.0, 17.5, 3.0));
            // ascent 14 × 1.021 plus the half-leading (17.5 - 14 × 1.308) / 2
            assert!((baseline - 13.888).abs() < 1e-9, "{baseline}");
            assert_eq!(color, if dark { "#7a7a7a" } else { "#999999" });
            assert!(
                matches!(names[1].1, Primitive::FrameName { text, max_width, .. }
                    if text == "Frame" && *max_width == 80.0)
            );
        }
    }

    #[test]
    fn frame_names_follow_frame_rendering_and_the_viewport() {
        let _registry = registry_lock();
        let elements = frame_scene("A");
        let off = |enabled, name| DisplayListConfig {
            frame_rendering: FrameRendering {
                enabled,
                name,
                ..FrameRendering::default()
            },
            ..DisplayListConfig::default()
        };
        for config in [
            off(true, false),
            off(false, true),
            DisplayListConfig {
                frame_names: false,
                ..DisplayListConfig::default()
            },
        ] {
            assert!(frame_names(&uncached(&elements, &config)).is_empty());
        }
        // a frame out of view has no label
        let small = DisplayListConfig {
            viewport: Some([0.0, 0.0, 300.0, 300.0]),
            ..DisplayListConfig::default()
        };
        let list = uncached(&elements, &small);
        assert_eq!(drawn_ids(&list), ["f", "r", "f"]);
        let mut cache = DisplayListCache::new();
        assert_eq!(cached(&elements, &small, &mut cache), list);
    }

    #[test]
    fn a_long_frame_name_is_kept_whole() {
        let _registry = registry_lock();
        let long = "a very long frame name that is much wider than its frame ".repeat(5);
        let list = uncached(&frame_scene(&long), &DisplayListConfig::default());
        assert!(
            matches!(frame_names(&list)[0].1, Primitive::FrameName { text, .. }
                if *text == collapse_white_space(&long) && text.len() > 200)
        );
    }
}
