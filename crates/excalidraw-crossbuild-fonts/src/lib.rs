//! Excalidraw's fonts, bundled, and [`FontMeasurer`]: a deterministic
//! [`TextMeasurer`](excalidraw_crossbuild_core::text::TextMeasurer) built on them that
//! reproduces a browser canvas' `measureText`, so that text wraps and sizes
//! the same on every platform as in the web app.
//!
//! - [`Family`] / [`FontFace`]: the font files (TrueType, decoded at build
//!   time from upstream's WOFF2 subsets), their `unicode-range`s, metrics
//!   and licenses.
//! - [`FontMeasurer`]: shaping (rustybuzz, a HarfBuzz port) with CSS
//!   per-character font fallback over the font string's family list.
//! - [`parse_font`]: the CSS font shorthand.

mod css;
mod faces;
mod measurer;

pub use css::{parse_font, FontSpec, DEFAULT_CANVAS_FONT};
pub use faces::{all_faces, Family, FileMetrics, FontFace, License};
pub use measurer::{
    estimate_width, parse_unicode_range, Engine, FallbackMeasurer, FontMeasurer, RegisterError,
};
