//! SVG path data: port of `packages/sloppy/src/pathData/` (the
//! `path-data-parser` package).
//!
//! Ported from path-data-parser@0.1.0: https://github.com/pshihn/path-data-parser
//! MIT License, Copyright (c) 2020 Preet Shihn. See LICENSE.

mod absolutize;
mod normalize;
mod parser;

pub use absolutize::absolutize;
pub use normalize::normalize;
pub use parser::{parse_path, serialize, PathError, Segment};
