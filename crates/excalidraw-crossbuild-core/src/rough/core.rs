//! Port of `packages/sloppy/src/core.ts` (roughjs `src/core.ts`): options and
//! the op sets a generator produces.
//!
//! Ported from roughjs@4.6.4 (src/core.ts): https://github.com/pshihn/rough/blob/7944f1c/src/core.ts
//! MIT License, Copyright (c) 2019 Preet Shihn. See LICENSE.

use std::sync::{Arc, Mutex};

use super::random::{MathRandom, Random};

/// `Point` in `geometry.ts`.
pub type Point = [f64; 2];

/// `Options` in `core.ts`: every field optional; unset fields take the
/// generator's defaults (`Object.assign({}, defaultOptions, options)`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Options {
    pub max_randomness_offset: Option<f64>,
    pub roughness: Option<f64>,
    pub bowing: Option<f64>,
    pub stroke: Option<String>,
    pub stroke_width: Option<f64>,
    pub curve_fitting: Option<f64>,
    pub curve_tightness: Option<f64>,
    pub curve_step_count: Option<f64>,
    pub fill: Option<String>,
    pub fill_style: Option<String>,
    pub fill_weight: Option<f64>,
    pub hachure_angle: Option<f64>,
    pub hachure_gap: Option<f64>,
    pub simplification: Option<f64>,
    pub dash_offset: Option<f64>,
    pub dash_gap: Option<f64>,
    pub zigzag_offset: Option<f64>,
    pub seed: Option<f64>,
    pub stroke_line_dash: Option<Vec<f64>>,
    pub stroke_line_dash_offset: Option<f64>,
    pub fill_line_dash: Option<Vec<f64>>,
    pub fill_line_dash_offset: Option<f64>,
    pub disable_multi_stroke: Option<bool>,
    pub disable_multi_stroke_fill: Option<bool>,
    pub preserve_vertices: Option<bool>,
    pub fixed_decimal_place_digits: Option<f64>,
    pub fill_shape_roughness_gain: Option<f64>,
}

/// `ResolvedOptions` in `core.ts`.
///
/// `randomizer` is created lazily on first use, as upstream does on the
/// options object, and cloning shares it the way `{ ...o }` does in JS: the
/// clone and the original then draw from the same sequence. A clone taken
/// before the randomizer exists gets its own.
#[derive(Clone, Debug)]
pub struct ResolvedOptions {
    pub max_randomness_offset: f64,
    pub roughness: f64,
    pub bowing: f64,
    pub stroke: String,
    pub stroke_width: f64,
    pub curve_fitting: f64,
    pub curve_tightness: f64,
    pub curve_step_count: f64,
    pub fill: Option<String>,
    pub fill_style: String,
    pub fill_weight: f64,
    pub hachure_angle: f64,
    pub hachure_gap: f64,
    pub simplification: Option<f64>,
    pub dash_offset: f64,
    pub dash_gap: f64,
    pub zigzag_offset: f64,
    pub seed: f64,
    pub stroke_line_dash: Option<Vec<f64>>,
    pub stroke_line_dash_offset: Option<f64>,
    pub fill_line_dash: Option<Vec<f64>>,
    pub fill_line_dash_offset: Option<f64>,
    pub disable_multi_stroke: bool,
    pub disable_multi_stroke_fill: bool,
    pub preserve_vertices: bool,
    pub fixed_decimal_place_digits: Option<f64>,
    pub fill_shape_roughness_gain: f64,
    pub randomizer: Option<Arc<Mutex<Random>>>,
    /// Stand-in for the global `Math.random`; see [`MathRandom`].
    pub math_random: MathRandom,
}

impl ResolvedOptions {
    /// `defaultOptions` of `RoughGenerator`.
    pub fn defaults() -> Self {
        ResolvedOptions {
            max_randomness_offset: 2.0,
            roughness: 1.0,
            bowing: 1.0,
            stroke: "#000".to_owned(),
            stroke_width: 1.0,
            curve_tightness: 0.0,
            curve_fitting: 0.95,
            curve_step_count: 9.0,
            fill: None,
            fill_style: "hachure".to_owned(),
            fill_weight: -1.0,
            hachure_angle: -41.0,
            hachure_gap: -1.0,
            simplification: None,
            dash_offset: -1.0,
            dash_gap: -1.0,
            zigzag_offset: -1.0,
            seed: 0.0,
            stroke_line_dash: None,
            stroke_line_dash_offset: None,
            fill_line_dash: None,
            fill_line_dash_offset: None,
            disable_multi_stroke: false,
            disable_multi_stroke_fill: false,
            preserve_vertices: false,
            fixed_decimal_place_digits: None,
            fill_shape_roughness_gain: 0.8,
            randomizer: None,
            math_random: MathRandom::default(),
        }
    }

    /// `Object.assign({}, this, options)`.
    pub fn merged(&self, options: &Options) -> Self {
        let mut o = self.clone();
        macro_rules! set {
            ($($f:ident),*) => { $( if let Some(v) = &options.$f { o.$f = v.clone(); } )* };
        }
        macro_rules! set_opt {
            ($($f:ident),*) => { $( if let Some(v) = &options.$f { o.$f = Some(v.clone()); } )* };
        }
        set!(
            max_randomness_offset,
            roughness,
            bowing,
            stroke,
            stroke_width,
            curve_fitting,
            curve_tightness,
            curve_step_count,
            fill_style,
            fill_weight,
            hachure_angle,
            hachure_gap,
            dash_offset,
            dash_gap,
            zigzag_offset,
            seed,
            disable_multi_stroke,
            disable_multi_stroke_fill,
            preserve_vertices,
            fill_shape_roughness_gain
        );
        set_opt!(
            fill,
            simplification,
            stroke_line_dash,
            stroke_line_dash_offset,
            fill_line_dash,
            fill_line_dash_offset,
            fixed_decimal_place_digits
        );
        o
    }
}

impl Default for ResolvedOptions {
    fn default() -> Self {
        Self::defaults()
    }
}

/// `OpType` in `core.ts`, with the op's `data`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Op {
    Move([f64; 2]),
    BCurveTo([f64; 6]),
    LineTo([f64; 2]),
}

impl Op {
    /// The `op` string upstream uses.
    pub fn name(&self) -> &'static str {
        match self {
            Op::Move(_) => "move",
            Op::BCurveTo(_) => "bcurveTo",
            Op::LineTo(_) => "lineTo",
        }
    }

    pub fn data(&self) -> &[f64] {
        match self {
            Op::Move(d) | Op::LineTo(d) => d,
            Op::BCurveTo(d) => d,
        }
    }
}

/// `OpSetType` in `core.ts`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpSetType {
    Path,
    FillPath,
    FillSketch,
}

impl OpSetType {
    pub fn as_str(&self) -> &'static str {
        match self {
            OpSetType::Path => "path",
            OpSetType::FillPath => "fillPath",
            OpSetType::FillSketch => "fillSketch",
        }
    }
}

/// `OpSet` in `core.ts` (without the renderer-only `size` / `path`).
#[derive(Clone, Debug, PartialEq)]
pub struct OpSet {
    pub kind: OpSetType,
    pub ops: Vec<Op>,
}

impl OpSet {
    pub fn path(ops: Vec<Op>) -> Self {
        OpSet {
            kind: OpSetType::Path,
            ops,
        }
    }
}

/// `Drawable` in `core.ts`.
#[derive(Clone, Debug)]
pub struct Drawable {
    pub shape: &'static str,
    pub options: ResolvedOptions,
    pub sets: Vec<OpSet>,
}

/// `PathInfo` in `core.ts`.
#[derive(Clone, Debug, PartialEq)]
pub struct PathInfo {
    pub d: String,
    pub stroke: String,
    pub stroke_width: f64,
    pub fill: Option<String>,
}
