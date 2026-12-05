//! Port of `packages/sloppy/src/generator.ts`: `RoughGenerator`.
//!
//! Ported from roughjs@4.6.4 (src/generator.ts): https://github.com/pshihn/rough/blob/7944f1c/src/generator.ts
//! MIT License, Copyright (c) 2019 Preet Shihn. See LICENSE.

use super::core::{Drawable, Op, OpSet, OpSetType, Options, PathInfo, Point, ResolvedOptions};
use super::jsmath;
use super::path_data::PathError;
use super::points_on_curve::{curve_to_bezier, points_on_bezier_curves};
use super::points_on_path::points_on_path;
use super::renderer::{
    arc, curve, ellipse_with_params, generate_ellipse_params, line, linear_path, pattern_fill_arc,
    pattern_fill_polygons, rectangle, solid_fill_polygon, svg_path, truthy,
};

const NOS: &str = "none";

/// `RoughGenerator` in `generator.ts`.
///
/// Shape methods take `Option<&Options>`. With `None` upstream draws with
/// the generator's own `defaultOptions` object, so a randomizer created
/// during that call stays on it for later calls; that is reproduced here.
#[derive(Clone, Debug, Default)]
pub struct RoughGenerator {
    pub default_options: ResolvedOptions,
}

/// JS truthiness of an optional string.
fn has(s: &Option<String>) -> bool {
    s.as_deref().is_some_and(|s| !s.is_empty())
}

impl RoughGenerator {
    pub fn new() -> Self {
        Self::default()
    }

    /// `new RoughGenerator({ options })`.
    pub fn with_options(options: &Options) -> Self {
        RoughGenerator {
            default_options: ResolvedOptions::defaults().merged(options),
        }
    }

    /// `_o(options)`.
    fn o(&self, options: Option<&Options>) -> ResolvedOptions {
        match options {
            Some(options) => self.default_options.merged(options),
            None => self.default_options.clone(),
        }
    }

    /// `_d(shape, sets, options)`. Also keeps a randomizer created on the
    /// default options (see the type's docs).
    fn d(
        &mut self,
        shape: &'static str,
        sets: Vec<OpSet>,
        o: ResolvedOptions,
        used_defaults: bool,
    ) -> Drawable {
        if used_defaults && self.default_options.randomizer.is_none() {
            self.default_options.randomizer = o.randomizer.clone();
        }
        Drawable {
            shape,
            sets,
            options: o,
        }
    }

    /// `line(x1, y1, x2, y2, options)`.
    pub fn line(
        &mut self,
        x1: f64,
        y1: f64,
        x2: f64,
        y2: f64,
        options: Option<&Options>,
    ) -> Drawable {
        let mut o = self.o(options);
        let set = line(x1, y1, x2, y2, &mut o);
        self.d("line", vec![set], o, options.is_none())
    }

    /// `rectangle(x, y, width, height, options)`.
    pub fn rectangle(
        &mut self,
        x: f64,
        y: f64,
        width: f64,
        height: f64,
        options: Option<&Options>,
    ) -> Drawable {
        let mut o = self.o(options);
        let mut paths = Vec::new();
        let outline = rectangle(x, y, width, height, &mut o);
        if has(&o.fill) {
            let points: Vec<Point> = vec![
                [x, y],
                [x + width, y],
                [x + width, y + height],
                [x, y + height],
            ];
            if o.fill_style == "solid" {
                paths.push(solid_fill_polygon(&[points], &mut o));
            } else {
                paths.push(pattern_fill_polygons(&mut [points], &mut o));
            }
        }
        if o.stroke != NOS {
            paths.push(outline);
        }
        self.d("rectangle", paths, o, options.is_none())
    }

    /// `ellipse(x, y, width, height, options)`.
    pub fn ellipse(
        &mut self,
        x: f64,
        y: f64,
        width: f64,
        height: f64,
        options: Option<&Options>,
    ) -> Drawable {
        let mut o = self.o(options);
        let mut paths = Vec::new();
        let ellipse_params = generate_ellipse_params(width, height, &mut o);
        let ellipse_response = ellipse_with_params(x, y, &mut o, &ellipse_params);
        if has(&o.fill) {
            if o.fill_style == "solid" {
                let mut shape = ellipse_with_params(x, y, &mut o, &ellipse_params).opset;
                shape.kind = OpSetType::FillPath;
                paths.push(shape);
            } else {
                let mut polys = [ellipse_response.estimated_points.clone()];
                paths.push(pattern_fill_polygons(&mut polys, &mut o));
            }
        }
        if o.stroke != NOS {
            paths.push(ellipse_response.opset);
        }
        self.d("ellipse", paths, o, options.is_none())
    }

    /// `circle(x, y, diameter, options)`.
    pub fn circle(&mut self, x: f64, y: f64, diameter: f64, options: Option<&Options>) -> Drawable {
        let mut ret = self.ellipse(x, y, diameter, diameter, options);
        ret.shape = "circle";
        ret
    }

    /// `linearPath(points, options)`.
    pub fn linear_path(&mut self, points: &[Point], options: Option<&Options>) -> Drawable {
        let mut o = self.o(options);
        let set = linear_path(points, false, &mut o);
        self.d("linearPath", vec![set], o, options.is_none())
    }

    /// `arc(x, y, width, height, start, stop, closed, options)`.
    #[allow(clippy::too_many_arguments)]
    pub fn arc(
        &mut self,
        x: f64,
        y: f64,
        width: f64,
        height: f64,
        start: f64,
        stop: f64,
        closed: bool,
        options: Option<&Options>,
    ) -> Drawable {
        let mut o = self.o(options);
        let mut paths = Vec::new();
        let outline = arc(x, y, width, height, start, stop, closed, true, &mut o);
        if closed && has(&o.fill) {
            if o.fill_style == "solid" {
                let mut fill_options = o.clone();
                fill_options.disable_multi_stroke = true;
                let mut shape = arc(
                    x,
                    y,
                    width,
                    height,
                    start,
                    stop,
                    true,
                    false,
                    &mut fill_options,
                );
                shape.kind = OpSetType::FillPath;
                paths.push(shape);
            } else {
                paths.push(pattern_fill_arc(x, y, width, height, start, stop, &mut o));
            }
        }
        if o.stroke != NOS {
            paths.push(outline);
        }
        self.d("arc", paths, o, options.is_none())
    }

    /// `curve(points, options)`.
    pub fn curve(&mut self, points: &[Point], options: Option<&Options>) -> Drawable {
        let mut o = self.o(options);
        let mut paths = Vec::new();
        let outline = curve(points, &mut o);
        if has(&o.fill) && o.fill.as_deref() != Some(NOS) && points.len() >= 3 {
            if o.fill_style == "solid" {
                let mut fill_options = o.clone();
                fill_options.disable_multi_stroke = true;
                fill_options.roughness = if truthy(o.roughness) {
                    o.roughness + o.fill_shape_roughness_gain
                } else {
                    0.0
                };
                let fill_shape = curve(points, &mut fill_options);
                paths.push(OpSet {
                    kind: OpSetType::FillPath,
                    ops: merged_shape(fill_shape.ops),
                });
            } else {
                let bcurve = curve_to_bezier(points, 0.0).expect("at least three points");
                let poly_points =
                    points_on_bezier_curves(&bcurve, 10.0, Some((1.0 + o.roughness) / 2.0));
                paths.push(pattern_fill_polygons(&mut [poly_points], &mut o));
            }
        }
        if o.stroke != NOS {
            paths.push(outline);
        }
        self.d("curve", paths, o, options.is_none())
    }

    /// `polygon(points, options)`. The pattern fillers get a copy of the
    /// points, as upstream (which would otherwise leave float drift in them).
    pub fn polygon(&mut self, points: &[Point], options: Option<&Options>) -> Drawable {
        let mut o = self.o(options);
        let mut paths = Vec::new();
        let outline = linear_path(points, true, &mut o);
        if has(&o.fill) {
            if o.fill_style == "solid" {
                paths.push(solid_fill_polygon(&[points.to_vec()], &mut o));
            } else {
                paths.push(pattern_fill_polygons(&mut [points.to_vec()], &mut o));
            }
        }
        if o.stroke != NOS {
            paths.push(outline);
        }
        self.d("polygon", paths, o, options.is_none())
    }

    /// `path(d, options)`. Errors where upstream throws on bad path data.
    pub fn path(&mut self, d: &str, options: Option<&Options>) -> Result<Drawable, PathError> {
        let mut o = self.o(options);
        let mut paths = Vec::new();
        if d.is_empty() {
            return Ok(self.d("path", paths, o, options.is_none()));
        }
        let d = preprocess_path(d);

        let has_fill = has(&o.fill)
            && o.fill.as_deref() != Some("transparent")
            && o.fill.as_deref() != Some(NOS);
        let has_stroke = o.stroke != NOS;
        let simplification = o.simplification.filter(|s| truthy(*s));
        let simplified = simplification.is_some_and(|s| s < 1.0);
        let distance = if simplified {
            // `4 - 4 * (o.simplification || 1)`
            4.0 - 4.0 * simplification.unwrap_or(1.0)
        } else {
            (1.0 + o.roughness) / 2.0
        };
        let mut sets = points_on_path(&d, Some(1.0), Some(distance))?;
        let shape = svg_path(&d, &mut o)?;

        if has_fill {
            if o.fill_style == "solid" {
                if sets.len() == 1 {
                    let mut fill_options = o.clone();
                    fill_options.disable_multi_stroke = true;
                    fill_options.roughness = if truthy(o.roughness) {
                        o.roughness + o.fill_shape_roughness_gain
                    } else {
                        0.0
                    };
                    let fill_shape = svg_path(&d, &mut fill_options)?;
                    paths.push(OpSet {
                        kind: OpSetType::FillPath,
                        ops: merged_shape(fill_shape.ops),
                    });
                } else {
                    paths.push(solid_fill_polygon(&sets, &mut o));
                }
            } else {
                paths.push(pattern_fill_polygons(&mut sets, &mut o));
            }
        }
        if has_stroke {
            // DEVIATION: for a subpath of a single point (`M x y` followed
            // by another `M` or the end), upstream's `simplify` returns the
            // same point object twice, so the pattern filler rotates it
            // twice each way and its float drift differs from ours, where
            // the two entries are separate values. That drift only shows
            // here, in the stroke drawn from the filled sets, so only with
            // `simplification < 1` (which Excalidraw never sets).
            if simplified {
                for set in &sets {
                    paths.push(linear_path(set, false, &mut o));
                }
            } else {
                paths.push(shape);
            }
        }

        Ok(self.d("path", paths, o, options.is_none()))
    }

    /// `opsToPath(drawing, fixedDecimals)`: SVG path data with JS number
    /// formatting.
    pub fn ops_to_path(&self, drawing: &OpSet, fixed_decimals: Option<u8>) -> String {
        let mut path = String::new();
        for item in &drawing.ops {
            let data: Vec<String> = item
                .data()
                .iter()
                .map(|&d| match fixed_decimals {
                    Some(n) => jsmath::number_to_string(jsmath::to_fixed_number(d, n)),
                    None => jsmath::number_to_string(d),
                })
                .collect();
            match item {
                Op::Move(_) => path.push_str(&format!("M{} {} ", data[0], data[1])),
                Op::BCurveTo(_) => path.push_str(&format!(
                    "C{} {}, {} {}, {} {} ",
                    data[0], data[1], data[2], data[3], data[4], data[5]
                )),
                Op::LineTo(_) => path.push_str(&format!("L{} {} ", data[0], data[1])),
            }
        }
        path.trim().to_owned()
    }

    /// `toPaths(drawable)`.
    pub fn to_paths(&self, drawable: &Drawable) -> Vec<PathInfo> {
        let o = &drawable.options;
        let fill = || {
            Some(
                o.fill
                    .clone()
                    .filter(|f| !f.is_empty())
                    .unwrap_or_else(|| NOS.to_owned()),
            )
        };
        drawable
            .sets
            .iter()
            .map(|drawing| match drawing.kind {
                OpSetType::Path => PathInfo {
                    d: self.ops_to_path(drawing, None),
                    stroke: o.stroke.clone(),
                    stroke_width: o.stroke_width,
                    fill: Some(NOS.to_owned()),
                },
                OpSetType::FillPath => PathInfo {
                    d: self.ops_to_path(drawing, None),
                    stroke: NOS.to_owned(),
                    stroke_width: 0.0,
                    fill: fill(),
                },
                OpSetType::FillSketch => {
                    let mut fweight = o.fill_weight;
                    if fweight < 0.0 {
                        fweight = o.stroke_width / 2.0;
                    }
                    PathInfo {
                        d: self.ops_to_path(drawing, None),
                        stroke: fill().unwrap_or_default(),
                        stroke_width: fweight,
                        fill: Some(NOS.to_owned()),
                    }
                }
            })
            .collect()
    }
}

/// The clean-up `path()` applies to `d`:
/// `.replace(/\n/g, " ").replace(/(-\s)/g, "-").replace("/(ss)/g", " ")`
/// (the last is a plain-string replace of the literal text, so it almost
/// never matches).
fn preprocess_path(d: &str) -> String {
    let d = d.replace('\n', " ");
    let mut out = String::with_capacity(d.len());
    let mut chars = d.chars().peekable();
    while let Some(c) = chars.next() {
        out.push(c);
        if c == '-' && chars.peek().is_some_and(|n| is_js_whitespace(*n)) {
            chars.next();
        }
    }
    out.replacen("/(ss)/g", " ", 1)
}

/// `\s` in a JS regular expression.
fn is_js_whitespace(c: char) -> bool {
    matches!(
        c,
        '\t' | '\n' | '\u{0B}' | '\u{0C}' | '\r' | ' ' | '\u{A0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200A}'
                | '\u{2028}'
                | '\u{2029}'
                | '\u{202F}'
                | '\u{205F}'
                | '\u{3000}'
                | '\u{FEFF}'
    )
}

/// `_mergedShape`: drops every `move` but the first op.
fn merged_shape(input: Vec<Op>) -> Vec<Op> {
    input
        .into_iter()
        .enumerate()
        .filter(|(i, d)| *i == 0 || !matches!(d, Op::Move(_)))
        .map(|(_, d)| d)
        .collect()
}
