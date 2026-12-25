//! Port of `packages/sloppy` (`@excalidraw/sloppy`): upstream's
//! byte-identical port of roughjs 4.6.4, the generator of Excalidraw's
//! hand-drawn shapes, plus the element-side helpers that drive it
//! (`generateRoughOptions`, `getMinMaxXYFromCurvePathOps`).
//!
//! Linear elements' bounds (and so their rotation centre) come from the min
//! and max of the generated curve, so the output has to match upstream bit
//! for bit, random draws included: same LCG ([`random::Random`]), same
//! order of draws, same float operations, and V8's `Math` functions
//! ([`jsmath`]). The canvas and SVG renderers are not ported.
//!
//! ```
//! use excalidraw_crossbuild_core::rough::{Options, RoughGenerator};
//!
//! let mut generator = RoughGenerator::new();
//! let options = Options { seed: Some(1.0), roughness: Some(1.0), ..Options::default() };
//! let drawable = generator.ellipse(50.0, 50.0, 100.0, 60.0, Some(&options));
//! assert_eq!(drawable.sets.len(), 1);
//! ```
//!
//! # License
//!
//! The code in this module is ported from the following projects by Preet
//! Shihn, all released under the MIT License:
//!
//! - roughjs 4.6.4, Copyright (c) 2019 Preet Shihn
//!   <https://github.com/pshihn/rough>
//! - hachure-fill 0.5.2, Copyright (c) 2023 Preet Shihn
//!   <https://github.com/pshihn/hachure-fill>
//! - path-data-parser 0.1.0, Copyright (c) 2020 Preet Shihn
//!   <https://github.com/pshihn/path-data-parser>
//! - points-on-path 0.2.1, Copyright (c) 2020 Preet Shihn
//!   <https://github.com/pshihn/points-on-path>
//! - points-on-curve 0.2.0, Copyright (c) 2020 Preet Shihn
//!   <https://github.com/pshihn/bezier-points>
//!
//! via `@excalidraw/sloppy`, Copyright (c) 2026 Excalidraw (MIT).
//!
//! ```text
//! MIT License
//!
//! Copyright (c) 2019 Preet Shihn
//!
//! Permission is hereby granted, free of charge, to any person obtaining a copy
//! of this software and associated documentation files (the "Software"), to deal
//! in the Software without restriction, including without limitation the rights
//! to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
//! copies of the Software, and to permit persons to whom the Software is
//! furnished to do so, subject to the following conditions:
//!
//! The above copyright notice and this permission notice shall be included in all
//! copies or substantial portions of the Software.
//!
//! THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
//! IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
//! FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
//! AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
//! LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
//! OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
//! SOFTWARE.
//! ```
//!
//! The trigonometric functions in [`jsmath`] are ports of fdlibm (Sun
//! Microsystems, freely redistributable; notice kept in that file).

pub mod core;
pub mod fillers;
pub mod generator;
pub mod geometry;
pub mod hachure;
pub mod jsmath;
pub mod path_data;
pub mod points_on_curve;
pub mod points_on_path;
pub mod random;
pub mod renderer;
pub mod shape;

pub use self::core::{Drawable, Op, OpSet, OpSetType, Options, PathInfo, Point, ResolvedOptions};
pub use generator::RoughGenerator;
pub use path_data::PathError;
pub use random::{MathRandom, Random};
pub use shape::{
    adjust_roughness, generate_linear_element_shape, generate_rough_options, get_curve_path_ops,
    get_min_max_xy_from_curve_path_ops,
};
