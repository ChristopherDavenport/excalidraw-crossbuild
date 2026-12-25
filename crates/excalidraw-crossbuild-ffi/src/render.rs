//! The renderer-agnostic display list of
//! `excalidraw_crossbuild_core::render::display_list`, as UniFFI types: what the web
//! app's static canvas renderer paints, as data an Android `Canvas` or
//! CoreGraphics renderer can replay.
//!
//! Replaying a [`DisplayList`]: fill the canvas with `background_color`, then
//! for each [`DisplayItem`] in order: save, apply `frame_clip` (scene
//! coordinates), apply `transform`, cut out `clip_out` (local coordinates),
//! set the layer opacity to `opacity`, draw the `primitives` in order,
//! restore.
//!
//! Types that would collide with common platform names (Compose's `Stroke`
//! and `Fill`, Android's `Rect`) carry a `Draw` prefix or a specific name.

use excalidraw_crossbuild_core::model::ImageCrop as CoreImageCrop;
use excalidraw_crossbuild_core::render::display_list as core;

/// One path segment, in the coordinates of the primitive that holds it.
#[derive(Debug, Clone, Copy, PartialEq, uniffi::Enum)]
pub enum PathCommand {
    MoveTo {
        x: f64,
        y: f64,
    },
    LineTo {
        x: f64,
        y: f64,
    },
    /// Cubic Bézier: control point 1 `(x1, y1)`, control point 2 `(x2, y2)`,
    /// end point `(x, y)`.
    CubicTo {
        x1: f64,
        y1: f64,
        x2: f64,
        y2: f64,
        x: f64,
        y: f64,
    },
    /// Quadratic Bézier: control point `(x1, y1)`, end point `(x, y)`.
    QuadTo {
        x1: f64,
        y1: f64,
        x: f64,
        y: f64,
    },
    /// Close the current subpath.
    Close,
}

impl From<core::PathCommand> for PathCommand {
    fn from(c: core::PathCommand) -> Self {
        match c {
            core::PathCommand::MoveTo(x, y) => PathCommand::MoveTo { x, y },
            core::PathCommand::LineTo(x, y) => PathCommand::LineTo { x, y },
            core::PathCommand::CubicTo(x1, y1, x2, y2, x, y) => PathCommand::CubicTo {
                x1,
                y1,
                x2,
                y2,
                x,
                y,
            },
            core::PathCommand::QuadTo(x1, y1, x, y) => PathCommand::QuadTo { x1, y1, x, y },
            core::PathCommand::Close => PathCommand::Close,
        }
    }
}

impl From<PathCommand> for core::PathCommand {
    fn from(c: PathCommand) -> Self {
        match c {
            PathCommand::MoveTo { x, y } => core::PathCommand::MoveTo(x, y),
            PathCommand::LineTo { x, y } => core::PathCommand::LineTo(x, y),
            PathCommand::CubicTo {
                x1,
                y1,
                x2,
                y2,
                x,
                y,
            } => core::PathCommand::CubicTo(x1, y1, x2, y2, x, y),
            PathCommand::QuadTo { x1, y1, x, y } => core::PathCommand::QuadTo(x1, y1, x, y),
            PathCommand::Close => core::PathCommand::Close,
        }
    }
}

fn commands(c: &[core::PathCommand]) -> Vec<PathCommand> {
    c.iter().map(|&c| c.into()).collect()
}

/// How a filled path decides what is inside (Android `Path.FillType`
/// `WINDING` / `EVEN_ODD`, CoreGraphics `.winding` / `.evenOdd`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum FillRule {
    NonZero,
    EvenOdd,
}

impl From<core::FillRule> for FillRule {
    fn from(r: core::FillRule) -> Self {
        match r {
            core::FillRule::NonZero => FillRule::NonZero,
            core::FillRule::EvenOdd => FillRule::EvenOdd,
        }
    }
}

/// How to stroke a path. Lines are drawn with round caps.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct DrawStroke {
    /// CSS color (`#rrggbb`, `#rgb`, a named color, `transparent`, ...).
    pub color: String,
    /// Line width in scene units.
    pub width: f64,
    /// Dash pattern, as canvas `setLineDash`: alternating on/off lengths;
    /// empty for a solid line.
    pub dash: Vec<f64>,
    /// Alpha multiplier (0..1) applied on top of the item's opacity.
    pub alpha: f64,
}

impl From<core::Stroke> for DrawStroke {
    fn from(s: core::Stroke) -> Self {
        Self {
            color: s.color,
            width: s.width,
            dash: s.dash,
            alpha: s.alpha,
        }
    }
}

/// How to fill a path.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct DrawFill {
    /// CSS color.
    pub color: String,
    pub rule: FillRule,
    /// Alpha multiplier (0..1) applied on top of the item's opacity.
    pub alpha: f64,
}

impl From<core::Fill> for DrawFill {
    fn from(f: core::Fill) -> Self {
        Self {
            color: f.color,
            rule: f.rule.into(),
            alpha: f.alpha,
        }
    }
}

/// Horizontal anchor of a text run at its `x` (SVG `text-anchor`, canvas
/// `textAlign` start/center/end).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum TextAnchor {
    Start,
    Middle,
    End,
}

impl From<core::TextAnchor> for TextAnchor {
    fn from(a: core::TextAnchor) -> Self {
        match a {
            core::TextAnchor::Start => TextAnchor::Start,
            core::TextAnchor::Middle => TextAnchor::Middle,
            core::TextAnchor::End => TextAnchor::End,
        }
    }
}

/// The region of an image file to draw, in the file's natural pixels
/// (`ExcalidrawImageElement.crop`).
#[derive(Debug, Clone, Copy, PartialEq, uniffi::Record)]
pub struct ImageCrop {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    /// The natural size of the image the crop was made on.
    pub natural_width: f64,
    pub natural_height: f64,
}

impl From<CoreImageCrop> for ImageCrop {
    fn from(c: CoreImageCrop) -> Self {
        Self {
            x: c.x,
            y: c.y,
            width: c.width,
            height: c.height,
            natural_width: c.natural_width,
            natural_height: c.natural_height,
        }
    }
}

/// A drawing primitive, in element-local coordinates (see
/// [`ItemTransform`]).
#[derive(Debug, Clone, PartialEq, uniffi::Enum)]
pub enum DrawPrimitive {
    /// A path, filled and/or stroked: paint the fill first, then the stroke.
    Path {
        commands: Vec<PathCommand>,
        stroke: Option<DrawStroke>,
        fill: Option<DrawFill>,
        /// Clip the painting to this closed path (same coordinates).
        clip: Option<Vec<PathCommand>>,
    },
    /// One line of text. `y` is the alphabetic baseline, `x` the point
    /// `anchor` refers to.
    Text {
        text: String,
        x: f64,
        y: f64,
        /// CSS `font-family` list: the element's font, then its fallbacks.
        font_family: String,
        /// Font size in CSS px (scene units).
        font_size: f64,
        /// CSS color.
        color: String,
        anchor: TextAnchor,
        /// Right-to-left text.
        rtl: bool,
    },
    /// An image from the scene's `files` (by `file_id`), drawn into the
    /// rectangle `(x, y, width, height)`. With `crop`, only that region of
    /// the file is drawn into it. `scale_x` / `scale_y` are `1` or `-1`;
    /// `-1` mirrors the image about the destination's center on that axis.
    Image {
        file_id: String,
        x: f64,
        y: f64,
        width: f64,
        height: f64,
        crop: Option<ImageCrop>,
        scale_x: f64,
        scale_y: f64,
        /// Round the destination rectangle's corners by this radius.
        corner_radius: f64,
    },
    /// A frame's name label (upstream draws it over the canvas as a DOM
    /// element). It keeps a constant size on screen: only the anchor `(x,
    /// y)` (the frame's top-left corner) and `max_width` (the frame's
    /// width) are local units; `font_size`, `line_height`, `offset_y` and
    /// `baseline` are screen units (CSS px, Android dp).
    ///
    /// To draw it, with `zoom` the view's screen units per scene unit: map
    /// the anchor through the item's transform and the view, then work in
    /// screen units from there. The label box spans `[0, max_width × zoom]`
    /// across and `[-offset_y - line_height, -offset_y]` down from the
    /// anchor; clip to it. Draw `text` left-aligned with its baseline at
    /// `-offset_y - line_height + baseline`, in `font_family` at
    /// `font_size`, in `color`. If it is wider than the box, draw the
    /// longest prefix (whole graphemes) that fits with "…" appended, or
    /// only "…" (clipped) when none does. The item's `element_id` is the
    /// frame's id: it follows the frame's own item in the list.
    FrameName {
        /// The frame's title, white space collapsed. May be empty.
        text: String,
        x: f64,
        y: f64,
        /// Local units.
        max_width: f64,
        /// CSS `font-family` list.
        font_family: String,
        /// Screen units.
        font_size: f64,
        /// The label box's height, screen units.
        line_height: f64,
        /// Screen units between the box's bottom edge and the anchor.
        offset_y: f64,
        /// Screen units from the box's top edge to the alphabetic baseline.
        baseline: f64,
        /// CSS color (not dark-mode filtered).
        color: String,
    },
}

/// Core items share their primitives with the display-list cache, so they
/// are converted by reference.
impl From<&core::Primitive> for DrawPrimitive {
    fn from(p: &core::Primitive) -> Self {
        match p {
            core::Primitive::Path {
                commands: c,
                stroke,
                fill,
                clip,
            } => DrawPrimitive::Path {
                commands: commands(c),
                stroke: stroke.clone().map(Into::into),
                fill: fill.clone().map(Into::into),
                clip: clip.as_deref().map(commands),
            },
            other => other.clone().into(),
        }
    }
}

impl From<core::Primitive> for DrawPrimitive {
    fn from(p: core::Primitive) -> Self {
        match p {
            core::Primitive::Path {
                commands: c,
                stroke,
                fill,
                clip,
            } => DrawPrimitive::Path {
                commands: commands(&c),
                stroke: stroke.map(Into::into),
                fill: fill.map(Into::into),
                clip: clip.as_deref().map(commands),
            },
            core::Primitive::Text {
                text,
                x,
                y,
                font_family,
                font_size,
                color,
                anchor,
                rtl,
            } => DrawPrimitive::Text {
                text,
                x,
                y,
                font_family,
                font_size,
                color,
                anchor: anchor.into(),
                rtl,
            },
            core::Primitive::Image {
                file_id,
                x,
                y,
                width,
                height,
                crop,
                scale: [scale_x, scale_y],
                corner_radius,
            } => DrawPrimitive::Image {
                file_id,
                x,
                y,
                width,
                height,
                crop: crop.map(Into::into),
                scale_x,
                scale_y,
                corner_radius,
            },
            core::Primitive::FrameName {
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
            } => DrawPrimitive::FrameName {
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
            },
        }
    }
}

/// Places an item's local coordinates in the scene: SVG
/// `translate(x y) rotate(angle cx cy)`, i.e. local points are first rotated
/// by `angle` (radians, clockwise on screen) about the local point
/// `(cx, cy)`, then moved by `(x, y)`.
///
/// On a canvas: `translate(x, y); translate(cx, cy); rotate(angle);
/// translate(-cx, -cy)`.
#[derive(Debug, Clone, Copy, PartialEq, uniffi::Record)]
pub struct ItemTransform {
    pub x: f64,
    pub y: f64,
    /// Radians, clockwise.
    pub angle: f64,
    pub cx: f64,
    pub cy: f64,
}

impl From<core::ItemTransform> for ItemTransform {
    fn from(t: core::ItemTransform) -> Self {
        Self {
            x: t.x,
            y: t.y,
            angle: t.angle,
            cx: t.cx,
            cy: t.cy,
        }
    }
}

/// Clip region of an element inside a frame, in scene coordinates: the
/// frame's rectangle `(x, y, width, height)` with corners rounded by
/// `radius`, rotated by the frame's `angle` (radians, clockwise) about its
/// center.
#[derive(Debug, Clone, Copy, PartialEq, uniffi::Record)]
pub struct FrameClip {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub angle: f64,
    pub radius: f64,
}

impl From<core::FrameClip> for FrameClip {
    fn from(c: core::FrameClip) -> Self {
        Self {
            x: c.x,
            y: c.y,
            width: c.width,
            height: c.height,
            angle: c.angle,
            radius: c.radius,
        }
    }
}

/// An axis-aligned rectangle in an item's local coordinates.
#[derive(Debug, Clone, Copy, PartialEq, uniffi::Record)]
pub struct ClipRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// One element's drawing.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct DisplayItem {
    /// The element drawn. An embeddable's placeholder label has an id of
    /// its own that is not in the scene.
    pub element_id: String,
    /// Layer opacity, 0..1, the containing frame's opacity included.
    pub opacity: f64,
    /// Places the primitives (local coordinates) in the scene.
    pub transform: ItemTransform,
    /// Clip to the containing frame (scene coordinates, applied before
    /// `transform`).
    pub frame_clip: Option<FrameClip>,
    /// Do not paint inside this rectangle (local coordinates): the area cut
    /// out of an arrow around its label.
    pub clip_out: Option<ClipRect>,
    /// The element's link (normalized), if any.
    pub link: Option<String>,
    /// What to draw, in order.
    pub primitives: Vec<DrawPrimitive>,
}

impl From<core::DisplayItem> for DisplayItem {
    fn from(i: core::DisplayItem) -> Self {
        Self {
            element_id: i.element_id,
            opacity: i.opacity,
            transform: i.transform.into(),
            frame_clip: i.frame_clip.map(Into::into),
            clip_out: i.clip_out.map(clip_rect),
            link: i.link,
            primitives: i.primitives.iter().map(Into::into).collect(),
        }
    }
}

/// For a [`DisplayListSession`](crate::DisplayListSession), which keeps the
/// core item it sent.
impl From<&core::DisplayItem> for DisplayItem {
    fn from(i: &core::DisplayItem) -> Self {
        Self {
            element_id: i.element_id.clone(),
            opacity: i.opacity,
            transform: i.transform.into(),
            frame_clip: i.frame_clip.map(Into::into),
            clip_out: i.clip_out.map(clip_rect),
            link: i.link.clone(),
            primitives: i.primitives.iter().map(Into::into).collect(),
        }
    }
}

fn clip_rect([x, y, width, height]: [f64; 4]) -> ClipRect {
    ClipRect {
        x,
        y,
        width,
        height,
    }
}

/// A scene as data to paint, in scene coordinates. Items come in paint
/// order, as the SVG export orders them: bound text right after its
/// container, iframes and embeddables last. Embeddables get the web app's
/// export placeholder (with its label); their live content is the app's to
/// draw over the item.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct DisplayList {
    /// The scene's `viewBackgroundColor` (dark-mode filtered), to paint
    /// first.
    pub background_color: String,
    pub items: Vec<DisplayItem>,
}

impl From<core::DisplayList> for DisplayList {
    fn from(l: core::DisplayList) -> Self {
        Self {
            background_color: l.background_color,
            items: l.items.into_iter().map(Into::into).collect(),
        }
    }
}

/// SVG path data (`d` attribute) of `commands`, with JavaScript number
/// formatting, e.g. `"M0 0 L10 0 C1 2, 3 4, 5 6 Z"`. Useful for debugging
/// and for drawing through an SVG path parser.
#[uniffi::export]
pub fn path_to_svg(commands: Vec<PathCommand>) -> String {
    let c: Vec<core::PathCommand> = commands.into_iter().map(Into::into).collect();
    core::to_svg_path(&c)
}
