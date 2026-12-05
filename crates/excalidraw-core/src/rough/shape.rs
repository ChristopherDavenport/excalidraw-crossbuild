//! The Excalidraw side of the rough generator: element → options
//! (`packages/element/src/shape.ts`) and bounds from the generated curve
//! (`packages/element/src/bounds.ts`, `geometricShapes.ts`).

use super::core::{Drawable, Op, Options, Point};
use super::generator::RoughGenerator;
use super::jsmath;
use crate::model::{Element, ElementData};

/// `ROUGHNESS.cartoonist` in `packages/common/src/constants.ts`.
const ROUGHNESS_CARTOONIST: f64 = 2.0;

/// `LINE_CONFIRM_THRESHOLD` in `packages/common/src/constants.ts`.
const LINE_CONFIRM_THRESHOLD: f64 = 8.0;

/// `getDashArrayDashed` in `shape.ts`.
fn get_dash_array_dashed(stroke_width: f64) -> Vec<f64> {
    vec![8.0, 8.0 + stroke_width]
}

/// `getDashArrayDotted` in `shape.ts`.
fn get_dash_array_dotted(stroke_width: f64) -> Vec<f64> {
    vec![1.5, 6.0 + stroke_width]
}

/// `canChangeRoundness` in `packages/element/src/comparisons.ts`.
fn can_change_roundness(type_name: &str) -> bool {
    matches!(
        type_name,
        "rectangle" | "iframe" | "embeddable" | "line" | "diamond" | "stickynote" | "image"
    )
}

/// `adjustRoughness` in `shape.ts`: small shapes get less roughness.
pub fn adjust_roughness(element: &Element) -> f64 {
    let roughness = element.roughness;

    let max_size = jsmath::max(element.width, element.height);
    let min_size = jsmath::min(element.width, element.height);

    // don't reduce roughness if
    if
    // both sides relatively big
    (min_size >= 20.0 && max_size >= 50.0)
        // is round & both sides above 15px
        || (min_size >= 15.0 && element.roundness.is_some() && can_change_roundness(element.type_name()))
        // relatively long linear element
        || (element.is_linear() && max_size >= 50.0)
    {
        return roughness;
    }

    jsmath::min(roughness / if max_size < 10.0 { 3.0 } else { 2.0 }, 2.5)
}

/// `isPathALoop` in `packages/element/src/utils.ts`.
pub fn is_path_a_loop(points: &[Point], zoom_value: f64) -> bool {
    if points.len() >= 3 {
        let first = points[0];
        let last = points[points.len() - 1];
        // `pointDistance` is `Math.hypot`
        let distance = jsmath::hypot(last[0] - first[0], last[1] - first[1]);
        return distance <= LINE_CONFIRM_THRESHOLD / zoom_value;
    }
    false
}

/// `generateRoughOptions(element, continuousPath)` in `shape.ts`.
///
/// Returns `None` for element types upstream throws on (`Unimplemented
/// type`): text, image, frames, selection, unknown types.
///
/// DEVIATION: light theme only; upstream passes the colors through
/// `applyDarkModeFilter` when `isDarkMode` is set.
pub fn generate_rough_options(element: &Element, continuous_path: bool) -> Option<Options> {
    let solid = element.stroke_style.as_str() == "solid";
    let mut options = Options {
        seed: Some(element.seed as f64),
        stroke_line_dash: match element.stroke_style.as_str() {
            "dashed" => Some(get_dash_array_dashed(element.stroke_width)),
            "dotted" => Some(get_dash_array_dotted(element.stroke_width)),
            _ => None,
        },
        // for non-solid strokes, disable multiStroke because it tends to make
        // dashes/dots overlay each other
        disable_multi_stroke: Some(!solid),
        // for non-solid strokes, increase the width a bit to make it visually
        // similar to solid strokes, because we're also disabling multiStroke
        stroke_width: Some(if !solid {
            element.stroke_width + 0.5
        } else {
            element.stroke_width
        }),
        // when increasing strokeWidth, we must explicitly set fillWeight and
        // hachureGap because if not specified, roughjs uses strokeWidth to
        // calculate them (and we don't want the fills to be modified)
        fill_weight: Some(element.stroke_width / 2.0),
        hachure_gap: Some(element.stroke_width * 4.0),
        roughness: Some(adjust_roughness(element)),
        stroke: Some(element.stroke_color.clone()),
        preserve_vertices: Some(continuous_path || element.roughness < ROUGHNESS_CARTOONIST),
        ..Options::default()
    };

    match &element.data {
        ElementData::Rectangle
        | ElementData::Iframe
        | ElementData::Embeddable
        | ElementData::Diamond
        | ElementData::Ellipse => {
            options.fill_style = Some(element.fill_style.as_str().to_owned());
            options.fill = if is_transparent(&element.background_color) {
                None
            } else {
                Some(element.background_color.clone())
            };
            if matches!(element.data, ElementData::Ellipse) {
                options.curve_fitting = Some(1.0);
            }
            Some(options)
        }
        ElementData::Line { linear, .. } => {
            fill_if_loop(&mut options, element, &linear.points);
            Some(options)
        }
        ElementData::Freedraw(f) => {
            fill_if_loop(&mut options, element, &f.points);
            Some(options)
        }
        ElementData::Arrow(_) => Some(options),
        _ => None,
    }
}

fn fill_if_loop(options: &mut Options, element: &Element, points: &[Point]) {
    if is_path_a_loop(points, 1.0) {
        options.fill_style = Some(element.fill_style.as_str().to_owned());
        options.fill = if element.background_color == "transparent" {
            None
        } else {
            Some(element.background_color.clone())
        };
    }
}

/// `isTransparent` in `packages/common/src/colors.ts`:
/// `tinycolor(color).getAlpha() === 0`.
///
/// Implements tinycolor2 1.6's string parsing as far as it decides the
/// alpha: `transparent`, `#rgba` / `#rrggbbaa` (the `#` optional) and the
/// permissive `rgba(…)` / `hsla(…)` / `hsva(…)` forms. Everything else has
/// alpha 1 (named and invalid colors included).
pub fn is_transparent(color: &str) -> bool {
    tinycolor_alpha(color) == 0.0
}

fn tinycolor_alpha(color: &str) -> f64 {
    let color = color.trim_matches(is_js_whitespace).to_lowercase();
    if color == "transparent" {
        return 0.0;
    }
    // the three-value forms are tried first and carry no alpha
    for (prefix, n) in [
        ("rgb", 3),
        ("rgba", 4),
        ("hsl", 3),
        ("hsla", 4),
        ("hsv", 3),
        ("hsva", 4),
    ] {
        if let Some(units) = match_permissive(&color, prefix, n) {
            return if n == 3 {
                1.0
            } else {
                bound_alpha(parse_float(&units[3]))
            };
        }
    }
    let hex = color.strip_prefix('#').unwrap_or(&color);
    if hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        match hex.len() {
            8 => return u8::from_str_radix(&hex[6..8], 16).map_or(1.0, |a| a as f64 / 255.0),
            4 => {
                return u8::from_str_radix(&hex[3..4], 16).map_or(1.0, |a| (a * 17) as f64 / 255.0)
            }
            _ => {}
        }
    }
    1.0
}

/// tinycolor's `boundAlpha`.
fn bound_alpha(a: f64) -> f64 {
    // NaN is outside the range too
    if !(0.0..=1.0).contains(&a) {
        1.0
    } else {
        a
    }
}

/// `parseFloat` of a CSS unit as tinycolor's regex captures it
/// (`[-+]?\d*\.\d+%?` or `[-+]?\d+%?`).
fn parse_float(s: &str) -> f64 {
    s.trim_end_matches('%').parse().unwrap_or(f64::NAN)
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

/// Length of a tinycolor `CSS_UNIT` at the start of `s`.
fn css_unit_len(s: &[char]) -> Option<usize> {
    let mut i = 0;
    if i < s.len() && (s[i] == '-' || s[i] == '+') {
        i += 1;
    }
    let digits = |from: usize| s[from..].iter().take_while(|c| c.is_ascii_digit()).count();
    let int = digits(i);
    // `\d*\.\d+%?` first, then `\d+%?`
    let mut end = None;
    if i + int < s.len() && s[i + int] == '.' {
        let frac = digits(i + int + 1);
        if frac > 0 {
            end = Some(i + int + 1 + frac);
        }
    }
    if end.is_none() && int > 0 {
        end = Some(i + int);
    }
    let mut e = end?;
    if e < s.len() && s[e] == '%' {
        e += 1;
    }
    Some(e)
}

/// `new RegExp(prefix + PERMISSIVE_MATCH{n}).exec(color)`, returning the
/// captured units.
fn match_permissive(color: &str, prefix: &str, n: usize) -> Option<Vec<String>> {
    let chars: Vec<char> = color.chars().collect();
    let pre: Vec<char> = prefix.chars().collect();
    'start: for start in 0..chars.len() {
        if !chars[start..].starts_with(&pre) {
            continue;
        }
        let mut i = start + pre.len();
        let mut units = Vec::with_capacity(n);
        for k in 0..n {
            let sep_ok = |c: char| {
                if k == 0 {
                    is_js_whitespace(c) || c == '|' || c == '('
                } else {
                    is_js_whitespace(c) || c == '|' || c == ','
                }
            };
            let seps = chars[i..].iter().take_while(|c| sep_ok(**c)).count();
            if seps == 0 {
                continue 'start;
            }
            i += seps;
            let Some(len) = css_unit_len(&chars[i..]) else {
                continue 'start;
            };
            units.push(chars[i..i + len].iter().collect());
            i += len;
        }
        return Some(units);
    }
    None
}

// ---------------------------------------------------------------------------
// Bounds (packages/element/src/bounds.ts)
// ---------------------------------------------------------------------------

/// `getBezierValueForT` in `bounds.ts`.
fn get_bezier_value_for_t(t: f64, p0: f64, p1: f64, p2: f64, p3: f64) -> f64 {
    let one_minus_t = 1.0 - t;
    jsmath::pow(one_minus_t, 3.0) * p0
        + 3.0 * jsmath::pow(one_minus_t, 2.0) * t * p1
        + 3.0 * one_minus_t * jsmath::pow(t, 2.0) * p2
        + jsmath::pow(t, 3.0) * p3
}

/// `solveQuadratic` in `bounds.ts`: `None` for `false`.
fn solve_quadratic(p0: f64, p1: f64, p2: f64, p3: f64) -> Option<[Option<f64>; 2]> {
    let i = p1 - p0;
    let j = p2 - p1;
    let k = p3 - p2;

    let a = 3.0 * i - 6.0 * j + 3.0 * k;
    let b = 6.0 * j - 6.0 * i;
    let c = 3.0 * i;

    let sqrt_part = b * b - 4.0 * a * c;
    let has_solution = sqrt_part >= 0.0;
    if !has_solution {
        return None;
    }

    let (t1, t2) = if a == 0.0 {
        let t = -c / b;
        (t, t)
    } else {
        (
            (-b + sqrt_part.sqrt()) / (2.0 * a),
            (-b - sqrt_part.sqrt()) / (2.0 * a),
        )
    };

    let mut s1 = None;
    let mut s2 = None;
    if (0.0..=1.0).contains(&t1) {
        s1 = Some(get_bezier_value_for_t(t1, p0, p1, p2, p3));
    }
    if (0.0..=1.0).contains(&t2) {
        s2 = Some(get_bezier_value_for_t(t2, p0, p1, p2, p3));
    }
    Some([s1, s2])
}

/// `getCubicBezierCurveBound` in `bounds.ts`: `[minX, minY, maxX, maxY]`.
pub fn get_cubic_bezier_curve_bound(p0: Point, p1: Point, p2: Point, p3: Point) -> [f64; 4] {
    let sol_x = solve_quadratic(p0[0], p1[0], p2[0], p3[0]);
    let sol_y = solve_quadratic(p0[1], p1[1], p2[1], p3[1]);

    let mut min_x = jsmath::min(p0[0], p3[0]);
    let mut max_x = jsmath::max(p0[0], p3[0]);
    if let Some(xs) = sol_x {
        for x in xs.into_iter().flatten() {
            min_x = jsmath::min(min_x, x);
            max_x = jsmath::max(max_x, x);
        }
    }

    let mut min_y = jsmath::min(p0[1], p3[1]);
    let mut max_y = jsmath::max(p0[1], p3[1]);
    if let Some(ys) = sol_y {
        for y in ys.into_iter().flatten() {
            min_y = jsmath::min(min_y, y);
            max_y = jsmath::max(max_y, y);
        }
    }
    [min_x, min_y, max_x, max_y]
}

/// `getMinMaxXYFromCurvePathOps` in `bounds.ts`: `[minX, minY, maxX,
/// maxY]` of the cubic curves in `ops` (`lineTo` is ignored, as upstream),
/// after `transform_xy`. Infinite when there is no curve.
pub fn get_min_max_xy_from_curve_path_ops(
    ops: &[Op],
    transform_xy: Option<&dyn Fn(Point) -> Point>,
) -> [f64; 4] {
    let mut current_p: Point = [0.0, 0.0];
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    let tr = |p: Point| match transform_xy {
        Some(f) => f(p),
        None => p,
    };
    for op in ops {
        match op {
            Op::Move(d) => current_p = *d,
            Op::BCurveTo(d) => {
                let p3_raw = [d[4], d[5]];
                let p1 = tr([d[0], d[1]]);
                let p2 = tr([d[2], d[3]]);
                let p3 = tr(p3_raw);
                let p0 = tr(current_p);
                current_p = p3_raw;

                let [bx0, by0, bx1, by1] = get_cubic_bezier_curve_bound(p0, p1, p2, p3);
                min_x = jsmath::min(min_x, bx0);
                min_y = jsmath::min(min_y, by0);
                max_x = jsmath::max(max_x, bx1);
                max_y = jsmath::max(max_y, by1);
            }
            Op::LineTo(_) => {}
        }
    }
    [min_x, min_y, max_x, max_y]
}

/// `getCurvePathOps` in `packages/element/src/geometricShapes.ts`: the ops
/// of the first `path` set, else of the first set.
pub fn get_curve_path_ops(shape: &Drawable) -> &[Op] {
    for set in &shape.sets {
        if set.kind == super::core::OpSetType::Path {
            return &set.ops;
        }
    }
    shape.sets.first().map_or(&[], |s| &s.ops)
}

/// `generateLinearElementShape` in `bounds.ts`: the curve the bounds of a
/// line or arrow are computed from. `None` for other elements.
pub fn generate_linear_element_shape(element: &Element) -> Option<Drawable> {
    let points = &element.linear()?.points;
    let options = generate_rough_options(element, false)?;
    let mut generator = RoughGenerator::new();
    Some(if element.roundness.is_some() {
        generator.curve(points, Some(&options))
    } else if options.fill.as_deref().is_some_and(|f| !f.is_empty()) {
        generator.polygon(points, Some(&options))
    } else {
        generator.linear_path(points, Some(&options))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transparency() {
        assert!(is_transparent("transparent"));
        assert!(is_transparent(" Transparent "));
        assert!(is_transparent("#00000000"));
        assert!(is_transparent("#fff0"));
        assert!(is_transparent("rgba(255, 0, 0, 0)"));
        assert!(is_transparent("hsla(0 10% 10% 0.0)"));
        assert!(!is_transparent("rgba(255, 0, 0, 0.5)"));
        assert!(!is_transparent("rgb(0,0,0)"));
        assert!(!is_transparent("#000000"));
        assert!(!is_transparent("#ffffff01"));
        assert!(!is_transparent("not a color"));
        assert!(!is_transparent(""));
    }

    #[test]
    fn cubic_bound() {
        let b = get_cubic_bezier_curve_bound([0.0, 0.0], [0.0, 10.0], [10.0, 10.0], [10.0, 0.0]);
        assert_eq!(b, [0.0, 0.0, 10.0, 7.5]);
    }
}
