//! The drawn shape of each element: `_generateElementShape` and its helpers
//! (`packages/element/src/shape.ts`).
//!
//! Upstream caches the result per element (`ShapeCache`); exports always
//! regenerate. We generate on demand, which matches the export path.

use std::collections::HashMap;

use super::arrowheads::{
    get_arrowhead_points, ArrowheadPosition, CARDINALITY_INNER_BAR_OFFSET,
    CARDINALITY_ONE_OR_MANY_BAR_OFFSET, CARDINALITY_ZERO_CIRCLE_OFFSET,
    CARDINALITY_ZERO_CIRCLE_SCALE,
};
use super::color::apply_dark_mode_filter;
use crate::geometry::bounds::get_diamond_points;
use crate::geometry::freedraw::get_freedraw_outline_points;
use crate::geometry::shape::{generate_elbow_arrow_shape, ELBOW_ARROW_CORNER_RADIUS};
use crate::geometry::type_checks::{is_elbow_arrow, is_iframe_like_element};
use crate::geometry::utils::{get_corner_radius, is_path_a_loop};
use crate::model::{Arrowhead, Element, ElementData, FillStyle};
use crate::rough::jsmath::{self, number_to_string as s};
use crate::rough::points_on_curve::simplify;
use crate::rough::shape::is_transparent;
use crate::rough::{generate_rough_options as rough_options, Drawable, Op, OpSet, OpSetType};
use crate::rough::{Options, RoughGenerator};

/// What `_generateElementShape` takes besides the element.
#[derive(Clone, Debug)]
pub struct ShapeConfig {
    pub is_exporting: bool,
    /// Fills "outline" arrowheads, faking a hole in the arrow's shaft.
    pub canvas_background_color: String,
    /// `embedsValidationStatus`: embeddables known to render (`true`).
    /// `None` is upstream's `null`.
    pub embeds_validation_status: Option<HashMap<String, bool>>,
    /// `theme === "dark"`.
    pub dark: bool,
}

impl Default for ShapeConfig {
    /// What `ShapeCache.generateElementShape(element, null)` uses.
    fn default() -> Self {
        Self {
            is_exporting: false,
            canvas_background_color: "#ffffff".into(),
            embeds_validation_status: None,
            dark: false,
        }
    }
}

/// One part of a freedraw shape, in z-order.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug)]
pub enum FreedrawShape {
    /// The rough fill of a closed stroke (`stroke: "none"`).
    Fill(Drawable),
    /// The stroke: an outline polygon, filled with the stroke color.
    /// `outline` is the points of the SVG path upstream draws
    /// (`getFreeDrawSvgPath`); [`get_svg_path_from_stroke`] builds the path.
    ///
    /// DEVIATION: upstream's shape holds the path string. Building it is
    /// ~90% of a display list's time on a scene with freedraw, and only the
    /// SVG export uses it, so the export builds it from `outline`.
    Stroke { outline: Vec<[f64; 2]> },
}

/// `ElementShape` (`types.ts`).
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug)]
pub enum ElementShape {
    /// Elements painted without roughjs (text, image, frames, sticky notes).
    None,
    /// Rectangles, diamonds, ellipses, iframes and embeddables.
    Single(Drawable),
    /// Lines and arrows: the curve first, then the arrowheads.
    Linear(Vec<Drawable>),
    Freedraw(Vec<FreedrawShape>),
}

/// `generateRoughOptions(element, continuousPath, isDarkMode)` (`shape.ts`).
pub fn generate_rough_options(
    element: &Element,
    continuous_path: bool,
    dark: bool,
) -> Option<Options> {
    let mut options = rough_options(element, continuous_path)?;
    if dark {
        options.stroke = options.stroke.map(|c| apply_dark_mode_filter(&c, true));
        options.fill = options.fill.map(|c| apply_dark_mode_filter(&c, true));
    }
    Some(options)
}

/// `modifyIframeLikeForRoughOptions(element, isExporting,
/// embedsValidationStatus)` (`shape.ts`).
fn modify_iframe_like_for_rough_options(element: &Element, config: &ShapeConfig) -> Element {
    let is_embeddable = matches!(element.data, ElementData::Embeddable);
    let validated = config
        .embeds_validation_status
        .as_ref()
        .and_then(|m| m.get(&element.id))
        .copied()
        == Some(true);
    if is_iframe_like_element(element)
        && (config.is_exporting || (is_embeddable && !validated))
        && is_transparent(&element.background_color)
        && is_transparent(&element.stroke_color)
    {
        let mut e = element.clone();
        e.roughness = 0.0;
        e.background_color = "#d3d3d3".into();
        e.fill_style = FillStyle::Solid;
        e
    } else if matches!(element.data, ElementData::Iframe) {
        let mut e = element.clone();
        if is_transparent(&e.stroke_color) {
            e.stroke_color = "#000000".into();
        }
        if is_transparent(&e.background_color) {
            e.background_color = "#f4f4f6".into();
        }
        e
    } else {
        element.clone()
    }
}

/// `getDashArrayDotted(strokeWidth)` (`shape.ts`).
fn get_dash_array_dotted(stroke_width: f64) -> Vec<f64> {
    vec![1.5, 6.0 + stroke_width]
}

/// `getArrowheadLineOptions(element, options)` (`shape.ts`).
fn get_arrowhead_line_options(element: &Element, options: &Options) -> Options {
    let mut line_options = options.clone();
    if element.stroke_style.as_str() == "dotted" {
        let dash = get_dash_array_dotted(element.stroke_width - 1.0);
        line_options.stroke_line_dash = Some(vec![dash[0], dash[1] - 1.0]);
    } else {
        line_options.stroke_line_dash = None;
    }
    line_options.roughness = Some(jsmath::min(1.0, js_or_zero(line_options.roughness)));
    line_options
}

/// `x || 0` for an optional number.
fn js_or_zero(v: Option<f64>) -> f64 {
    match v {
        Some(v) if v != 0.0 && !v.is_nan() => v,
        _ => 0.0,
    }
}

/// `fillArrowheadOutline(outline, fill)` (`shape.ts`).
fn fill_arrowhead_outline(outline: Drawable, fill: String) -> Drawable {
    let ops: Vec<Op> = outline
        .sets
        .iter()
        .flat_map(|set| set.ops.iter().copied())
        .enumerate()
        .map(|(index, op)| match op {
            Op::Move(d) if index > 0 => Op::LineTo(d),
            op => op,
        })
        .collect();
    let mut options = outline.options;
    options.fill = Some(fill);
    let mut sets = vec![OpSet {
        kind: OpSetType::FillPath,
        ops,
    }];
    sets.extend(outline.sets);
    Drawable {
        shape: outline.shape,
        options,
        sets,
    }
}

/// `generateArrowheadCardinalityOne` (`shape.ts`).
fn cardinality_one(g: &mut RoughGenerator, points: Option<Vec<f64>>, o: &Options) -> Vec<Drawable> {
    match points {
        Some(p) => vec![g.line(p[2], p[3], p[4], p[5], Some(o))],
        None => Vec::new(),
    }
}

/// `generateArrowheadLinesToTip` (`shape.ts`).
fn lines_to_tip(g: &mut RoughGenerator, points: Option<Vec<f64>>, o: &Options) -> Vec<Drawable> {
    match points {
        Some(p) => vec![
            g.line(p[2], p[3], p[0], p[1], Some(o)),
            g.line(p[4], p[5], p[0], p[1], Some(o)),
        ],
        None => Vec::new(),
    }
}

/// `generateArrowheadOutlineCircle` (`shape.ts`).
fn outline_circle(
    g: &mut RoughGenerator,
    options: &Options,
    stroke_color: &str,
    points: Option<Vec<f64>>,
    fill: &str,
    diameter_scale: f64,
) -> Vec<Drawable> {
    let Some(p) = points else {
        return Vec::new();
    };
    let (x, y, diameter) = (p[0], p[1], p[2]);
    let mut circle_options = options.clone();
    circle_options.stroke = Some(stroke_color.to_owned());
    circle_options.roughness = Some(jsmath::min(0.5, js_or_zero(options.roughness)));
    circle_options.disable_multi_stroke = Some(true);
    circle_options.stroke_line_dash = None;
    vec![fill_arrowhead_outline(
        g.circle(x, y, diameter * diameter_scale, Some(&circle_options)),
        fill.to_owned(),
    )]
}

/// `getArrowheadShapes(element, shape, position, arrowhead, generator,
/// options, canvasBackgroundColor, isDarkMode)` (`shape.ts`).
#[allow(clippy::too_many_arguments)]
fn get_arrowhead_shapes(
    element: &Element,
    shape: &[Drawable],
    position: ArrowheadPosition,
    arrowhead: &Arrowhead,
    g: &mut RoughGenerator,
    options: &Options,
    canvas_background_color: &str,
    dark: bool,
) -> Vec<Drawable> {
    use Arrowhead::*;

    let stroke_color = apply_dark_mode_filter(&element.stroke_color, dark);
    let background_fill_color = apply_dark_mode_filter(canvas_background_color, dark);
    let points =
        |a: &Arrowhead, offset: f64| get_arrowhead_points(element, shape, position, a, offset);

    let polygon = |g: &mut RoughGenerator, pts: &[[f64; 2]], fill: String| {
        let mut o = options.clone();
        o.roughness = Some(jsmath::min(1.0, js_or_zero(options.roughness)));
        o.disable_multi_stroke = Some(true);
        o.preserve_vertices = Some(true);
        o.stroke_line_dash = None;
        fill_arrowhead_outline(g.polygon(pts, Some(&o)), fill)
    };

    match arrowhead {
        Circle | CircleOutline => outline_circle(
            g,
            options,
            &stroke_color,
            points(arrowhead, 0.0),
            if *arrowhead == CircleOutline {
                &background_fill_color
            } else {
                &stroke_color
            },
            1.0,
        ),
        Triangle | TriangleOutline => {
            let Some(p) = points(arrowhead, 0.0) else {
                return Vec::new();
            };
            let fill = if *arrowhead == TriangleOutline {
                background_fill_color
            } else {
                stroke_color
            };
            vec![polygon(
                g,
                &[[p[0], p[1]], [p[2], p[3]], [p[4], p[5]]],
                fill,
            )]
        }
        Diamond | DiamondOutline => {
            let Some(p) = points(arrowhead, 0.0) else {
                return Vec::new();
            };
            let fill = if *arrowhead == DiamondOutline {
                background_fill_color
            } else {
                stroke_color
            };
            vec![polygon(
                g,
                &[[p[0], p[1]], [p[2], p[3]], [p[4], p[5]], [p[6], p[7]]],
                fill,
            )]
        }
        CardinalityOne => cardinality_one(
            g,
            points(arrowhead, 0.0),
            &get_arrowhead_line_options(element, options),
        ),
        CardinalityMany => lines_to_tip(
            g,
            points(arrowhead, 0.0),
            &get_arrowhead_line_options(element, options),
        ),
        CardinalityOneOrMany => {
            let lo = get_arrowhead_line_options(element, options);
            let mut out = lines_to_tip(g, points(&CardinalityMany, 0.0), &lo);
            out.extend(cardinality_one(
                g,
                points(&CardinalityOne, CARDINALITY_ONE_OR_MANY_BAR_OFFSET),
                &lo,
            ));
            out
        }
        CardinalityExactlyOne => {
            let lo = get_arrowhead_line_options(element, options);
            let mut out = cardinality_one(
                g,
                points(&CardinalityOne, CARDINALITY_INNER_BAR_OFFSET),
                &lo,
            );
            out.extend(cardinality_one(g, points(&CardinalityOne, 0.0), &lo));
            out
        }
        CardinalityZeroOrOne => {
            let lo = get_arrowhead_line_options(element, options);
            let mut out = outline_circle(
                g,
                options,
                &stroke_color,
                points(&CircleOutline, CARDINALITY_ZERO_CIRCLE_OFFSET),
                &background_fill_color,
                CARDINALITY_ZERO_CIRCLE_SCALE,
            );
            out.extend(cardinality_one(
                g,
                points(&CardinalityOne, CARDINALITY_INNER_BAR_OFFSET),
                &lo,
            ));
            out
        }
        CardinalityZeroOrMany => {
            let lo = get_arrowhead_line_options(element, options);
            let mut out = lines_to_tip(g, points(&CardinalityMany, 0.0), &lo);
            out.extend(outline_circle(
                g,
                options,
                &stroke_color,
                points(&CircleOutline, CARDINALITY_ZERO_CIRCLE_OFFSET),
                &background_fill_color,
                CARDINALITY_ZERO_CIRCLE_SCALE,
            ));
            out
        }
        // "bar", "arrow" and anything else
        _ => lines_to_tip(
            g,
            points(arrowhead, 0.0),
            &get_arrowhead_line_options(element, options),
        ),
    }
}

/// `getFreedrawFillCurvePoints(element)` (`shape.ts`).
fn get_freedraw_fill_curve_points(points: &[[f64; 2]]) -> Vec<[f64; 2]> {
    simplify(points, 0.75)
}

/// `TO_FIXED_PRECISION` replacement in `getSvgPathFromStroke`:
/// `/(\s?[A-Z]?,?-?[0-9]*\.[0-9]{0,2})(([0-9]|e|-)*)/g` → `"$1"`, i.e. every
/// decimal number is truncated to two decimals (and loses its exponent).
fn trim_decimals(input: &str) -> String {
    let b = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    while i < b.len() {
        let mut j = i;
        if j < b.len() && (b[j] as char).is_ascii_whitespace() {
            j += 1;
        }
        if j < b.len() && b[j].is_ascii_uppercase() {
            j += 1;
        }
        if j < b.len() && b[j] == b',' {
            j += 1;
        }
        if j < b.len() && b[j] == b'-' {
            j += 1;
        }
        while j < b.len() && b[j].is_ascii_digit() {
            j += 1;
        }
        if j < b.len() && b[j] == b'.' {
            j += 1;
            let mut k = 0;
            while k < 2 && j < b.len() && b[j].is_ascii_digit() {
                j += 1;
                k += 1;
            }
            out.push_str(&input[i..j]);
            while j < b.len() && (b[j].is_ascii_digit() || b[j] == b'e' || b[j] == b'-') {
                j += 1;
            }
            i = j;
        } else {
            // no match here: keep one character and retry after it
            let c = input[i..].chars().next().expect("in bounds");
            out.push(c);
            i += c.len_utf8();
        }
    }
    out
}

/// `getSvgPathFromStroke(points)` (`shape.ts`).
pub fn get_svg_path_from_stroke(points: &[[f64; 2]]) -> String {
    if points.is_empty() {
        return String::new();
    }
    let p = |q: [f64; 2]| format!("{},{}", s(q[0]), s(q[1]));
    let med = |a: [f64; 2], b: [f64; 2]| [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
    let max = points.len() - 1;
    let mut parts: Vec<String> = vec!["M".into(), p(points[0]), "Q".into()];
    for (i, &point) in points.iter().enumerate() {
        if i == max {
            parts.push(p(point));
            parts.push(p(med(point, points[0])));
            parts.push("L".into());
            parts.push(p(points[0]));
            parts.push("Z".into());
        } else {
            parts.push(p(point));
            parts.push(p(med(point, points[i + 1])));
        }
    }
    trim_decimals(&parts.join(" "))
}

/// The rounded-rectangle path of rectangles, iframes and embeddables.
fn rounded_rect_path(w: f64, h: f64, r: f64) -> String {
    format!(
        "M {} 0 L {} 0 Q {} 0, {} {} L {} {} Q {} {}, {} {} L {} {} Q 0 {}, 0 {} L 0 {} Q 0 0, {} 0",
        s(r),
        s(w - r),
        s(w),
        s(w),
        s(r),
        s(w),
        s(h - r),
        s(w),
        s(h),
        s(w - r),
        s(h),
        s(r),
        s(h),
        s(h),
        s(h - r),
        s(r),
        s(r),
    )
}

/// The rounded-diamond path.
fn rounded_diamond_path(p: [f64; 8], vr: f64, hr: f64) -> String {
    let [top_x, top_y, right_x, right_y, bottom_x, bottom_y, left_x, left_y] = p;
    let nl = "\n            ";
    format!(
        "M {} {} L {} {}{nl}C {} {}, {} {}, {} {}{nl}L {} {}{nl}C {} {}, {} {}, {} {}{nl}L {} {}{nl}C {} {}, {} {}, {} {}{nl}L {} {}{nl}C {} {}, {} {}, {} {}",
        s(top_x + vr),
        s(top_y + hr),
        s(right_x - vr),
        s(right_y - hr),
        s(right_x),
        s(right_y),
        s(right_x),
        s(right_y),
        s(right_x - vr),
        s(right_y + hr),
        s(bottom_x + vr),
        s(bottom_y - hr),
        s(bottom_x),
        s(bottom_y),
        s(bottom_x),
        s(bottom_y),
        s(bottom_x - vr),
        s(bottom_y - hr),
        s(left_x + vr),
        s(left_y + hr),
        s(left_x),
        s(left_y),
        s(left_x),
        s(left_y),
        s(left_x + vr),
        s(left_y - hr),
        s(top_x - vr),
        s(top_y + hr),
        s(top_x),
        s(top_y),
        s(top_x),
        s(top_y),
        s(top_x + vr),
        s(top_y + hr),
    )
}

/// An empty drawable, for paths the generator rejects (never for the paths
/// built here).
fn empty_drawable(options: &Options) -> Drawable {
    Drawable {
        shape: "path",
        options: crate::rough::ResolvedOptions::defaults().merged(options),
        sets: Vec::new(),
    }
}

/// `_generateElementShape(element, generator, config)` (`shape.ts`).
pub fn generate_element_shape(element: &Element, config: &ShapeConfig) -> ElementShape {
    let dark = config.dark;
    let mut g = RoughGenerator::new();
    match &element.data {
        ElementData::Rectangle | ElementData::Iframe | ElementData::Embeddable => {
            let modified = modify_iframe_like_for_rough_options(element, config);
            if element.roundness.is_some() {
                let w = element.width;
                let h = element.height;
                let r = get_corner_radius(jsmath::min(w, h), element);
                let Some(o) = generate_rough_options(&modified, true, dark) else {
                    return ElementShape::None;
                };
                let d = g
                    .path(&rounded_rect_path(w, h, r), Some(&o))
                    .unwrap_or_else(|_| empty_drawable(&o));
                ElementShape::Single(d)
            } else {
                let Some(o) = generate_rough_options(&modified, false, dark) else {
                    return ElementShape::None;
                };
                ElementShape::Single(g.rectangle(0.0, 0.0, element.width, element.height, Some(&o)))
            }
        }
        ElementData::Diamond => {
            let p = get_diamond_points(element);
            let [top_x, top_y, right_x, right_y, bottom_x, bottom_y, left_x, left_y] = p;
            if element.roundness.is_some() {
                let vr = get_corner_radius((top_x - left_x).abs(), element);
                let hr = get_corner_radius((right_y - top_y).abs(), element);
                let Some(o) = generate_rough_options(element, true, dark) else {
                    return ElementShape::None;
                };
                let d = g
                    .path(&rounded_diamond_path(p, vr, hr), Some(&o))
                    .unwrap_or_else(|_| empty_drawable(&o));
                ElementShape::Single(d)
            } else {
                let Some(o) = generate_rough_options(element, false, dark) else {
                    return ElementShape::None;
                };
                ElementShape::Single(g.polygon(
                    &[
                        [top_x, top_y],
                        [right_x, right_y],
                        [bottom_x, bottom_y],
                        [left_x, left_y],
                    ],
                    Some(&o),
                ))
            }
        }
        ElementData::Ellipse => {
            let Some(o) = generate_rough_options(element, false, dark) else {
                return ElementShape::None;
            };
            ElementShape::Single(g.ellipse(
                element.width / 2.0,
                element.height / 2.0,
                element.width,
                element.height,
                Some(&o),
            ))
        }
        ElementData::Line { .. } | ElementData::Arrow(_) => {
            let Some(options) = generate_rough_options(element, false, dark) else {
                return ElementShape::None;
            };
            let points: Vec<[f64; 2]> = match element.points() {
                Some(p) if !p.is_empty() => p.to_vec(),
                _ => vec![[0.0, 0.0]],
            };
            let mut shape: Vec<Drawable> = if is_elbow_arrow(element) {
                if !points
                    .iter()
                    .all(|p| p[0].abs() <= 1e6 && p[1].abs() <= 1e6)
                {
                    // upstream logs "Elbow arrow with extreme point positions
                    // detected. Arrow not rendered."
                    Vec::new()
                } else {
                    let Some(o) = generate_rough_options(element, true, dark) else {
                        return ElementShape::None;
                    };
                    vec![g
                        .path(
                            &generate_elbow_arrow_shape(&points, ELBOW_ARROW_CORNER_RADIUS),
                            Some(&o),
                        )
                        .unwrap_or_else(|_| empty_drawable(&o))]
                }
            } else if element.roundness.is_none() {
                if options.fill.as_deref().is_some_and(|f| !f.is_empty()) {
                    vec![g.polygon(&points, Some(&options))]
                } else {
                    vec![g.linear_path(&points, Some(&options))]
                }
            } else {
                vec![g.curve(&points, Some(&options))]
            };

            if let ElementData::Arrow(a) = &element.data {
                for (position, arrowhead) in [
                    (ArrowheadPosition::Start, &a.linear.start_arrowhead),
                    (ArrowheadPosition::End, &a.linear.end_arrowhead),
                ] {
                    if let Some(arrowhead) = arrowhead {
                        let shapes = get_arrowhead_shapes(
                            element,
                            &shape,
                            position,
                            arrowhead,
                            &mut g,
                            &options,
                            &config.canvas_background_color,
                            dark,
                        );
                        shape.extend(shapes);
                    }
                }
            }
            ElementShape::Linear(shape)
        }
        ElementData::Freedraw(f) => {
            let mut shapes = Vec::new();
            if is_path_a_loop(&f.points, 1.0) {
                if let Some(mut o) = generate_rough_options(element, false, dark) {
                    o.stroke = Some("none".into());
                    shapes.push(FreedrawShape::Fill(
                        g.curve(&get_freedraw_fill_curve_points(&f.points), Some(&o)),
                    ));
                }
            }
            shapes.push(FreedrawShape::Stroke {
                outline: get_freedraw_outline_points(element),
            });
            ElementShape::Freedraw(shapes)
        }
        _ => ElementShape::None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trims_decimals_like_upstream_regex() {
        assert_eq!(
            trim_decimals("M 1.23456,2 Q 1.5,-7.891 3e-7,4.1e-7 L 10,0.005 Z"),
            "M 1.23,2 Q 1.5,-7.89 3e-7,4.1 L 10,0.00 Z"
        );
    }
}
