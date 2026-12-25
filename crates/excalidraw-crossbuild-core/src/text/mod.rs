//! Text measurement, wrapping and bound-text layout.
//!
//! | module | upstream |
//! |---|---|
//! | [`measurements`] | `packages/element/src/textMeasurements.ts` (+ `TextMetricsProvider`) |
//! | [`wrapping`] | `packages/element/src/textWrapping.ts` |
//! | [`element`] | `packages/element/src/textElement.ts`, `boundText.ts`, `refreshTextDimensions` |
//! | [`sticky_note`] | label layout of `packages/element/src/stickyNote.ts` |
//! | [`font`] | `packages/common/src/font-metadata.ts`, font helpers of `constants.ts` / `utils.ts` |
//! | [`arrow_label`] | hook for `LinearElementEditor`'s arrow-label placement (not yet ported) |
//!
//! Widths come from a [`TextMeasurer`]; [`TestMeasurer`] reproduces
//! upstream's test environment (UTF-16 length × 10px). Lengths and offsets
//! follow JS: UTF-16 code units.

pub mod arrow_label;
pub mod element;
pub mod font;
pub mod measurements;
pub mod sticky_note;
pub mod unicode;
#[rustfmt::skip]
mod unicode_tables;
pub mod wrapping;

pub use element::{
    compute_bound_text_position, compute_container_dimension_for_bound_text,
    get_bound_text_element, get_bound_text_element_id, get_bound_text_max_height,
    get_bound_text_max_width, get_container_center, get_container_coords, get_container_element,
    handle_bind_text_resize, redraw_text_bounding_box, refresh_text_dimensions,
    TextDimensionsUpdate,
};
pub use font::{
    get_custom_font_css_family, get_font_family_string, get_font_string, get_line_height,
};
pub use measurements::{
    get_approx_min_line_height, get_approx_min_line_width, get_line_height_in_px, get_line_width,
    get_text_height, get_text_width, measure_text, normalize_eol, normalize_text, split_into_lines,
    CharWidthCache, TestMeasurer, TextMeasurer, TextMetrics, BOUND_TEXT_PADDING,
};
pub use wrapping::{
    contains_cjk, get_wrapped_text_lines, parse_tokens, wrap_text, WrappedTextLine,
};
