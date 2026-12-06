//! Rendering: the drawn shape of each element, a renderer-agnostic display
//! list, and SVG export, ported from upstream's renderers.
//!
//! - [`shape`]: `_generateElementShape` (`packages/element/src/shape.ts`),
//!   with [`arrowheads`] and [`sticky_note`]; freedraw outlines come from
//!   [`crate::geometry::freedraw`].
//! - [`display_list`]: what the static canvas renderer paints, as data for
//!   native renderers.
//! - [`export`]: `exportToSvg` (`packages/excalidraw/scene/export.ts`) on top
//!   of [`static_svg`] (`renderer/staticSvgScene.ts`) and a minimal DOM
//!   ([`svg`]) serialized like jsdom's `outerHTML`.
//! - [`color`]: dark-mode color filters.
//! - [`selection_overlay`]: the selection borders and transform handles the
//!   interactive canvas draws (`renderInteractiveScene`).

pub mod arrowheads;
pub mod color;
pub mod display_list;
pub mod export;
pub mod selection_overlay;
pub mod shape;
pub mod static_svg;
pub mod sticky_note;
pub mod svg;

pub use display_list::{
    build_display_list, DisplayItem, DisplayList, DisplayListConfig, Primitive,
};
pub use export::{
    config_export_dimension, embed_scene_in_exported_png, export_to_canvas, export_to_svg,
    png_embedded_scene_json, CanvasBackground, CanvasExport, ExportConfig, ExportDimensions,
    SvgExport,
};
