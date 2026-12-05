//! Port of `packages/sloppy/src/renderer.ts`: the shape primitives.
//!
//! Ported from roughjs@4.6.4 (src/renderer.ts): https://github.com/pshihn/rough/blob/7944f1c/src/renderer.ts
//! MIT License, Copyright (c) 2019 Preet Shihn. See LICENSE.
//!
//! Every function takes the options mutably because the first random draw
//! creates `o.randomizer`, as upstream does on the options object.

use std::f64::consts::PI;
use std::sync::{Arc, Mutex};

use super::core::{Op, OpSet, OpSetType, Point, ResolvedOptions};
use super::fillers::get_filler;
use super::jsmath;
use super::path_data::{absolutize, normalize, parse_path, PathError};
use super::random::Random;

/// `EllipseParams` in `renderer.ts`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EllipseParams {
    pub rx: f64,
    pub ry: f64,
    pub increment: f64,
}

/// `EllipseResult` in `renderer.ts`.
#[derive(Clone, Debug, PartialEq)]
pub struct EllipseResult {
    pub opset: OpSet,
    pub estimated_points: Vec<Point>,
}

/// JS truthiness of a number.
#[inline]
pub(crate) fn truthy(x: f64) -> bool {
    x != 0.0 && !x.is_nan()
}

/// `x || 0` for a number.
#[inline]
fn or_zero(x: f64) -> f64 {
    if truthy(x) {
        x
    } else {
        0.0
    }
}

/// `line` in `renderer.ts`.
pub fn line(x1: f64, y1: f64, x2: f64, y2: f64, o: &mut ResolvedOptions) -> OpSet {
    OpSet::path(double_line(x1, y1, x2, y2, o, false))
}

/// `linearPath` in `renderer.ts`.
pub fn linear_path(points: &[Point], close: bool, o: &mut ResolvedOptions) -> OpSet {
    let len = points.len();
    if len > 2 {
        let mut ops = Vec::new();
        for i in 0..len - 1 {
            ops.extend(double_line(
                points[i][0],
                points[i][1],
                points[i + 1][0],
                points[i + 1][1],
                o,
                false,
            ));
        }
        if close {
            ops.extend(double_line(
                points[len - 1][0],
                points[len - 1][1],
                points[0][0],
                points[0][1],
                o,
                false,
            ));
        }
        return OpSet::path(ops);
    } else if len == 2 {
        return line(points[0][0], points[0][1], points[1][0], points[1][1], o);
    }
    OpSet::path(Vec::new())
}

/// `polygon` in `renderer.ts`.
pub fn polygon(points: &[Point], o: &mut ResolvedOptions) -> OpSet {
    linear_path(points, true, o)
}

/// `rectangle` in `renderer.ts`.
pub fn rectangle(x: f64, y: f64, width: f64, height: f64, o: &mut ResolvedOptions) -> OpSet {
    let points = [
        [x, y],
        [x + width, y],
        [x + width, y + height],
        [x, y + height],
    ];
    polygon(&points, o)
}

/// `curve` in `renderer.ts`.
pub fn curve(points: &[Point], o: &mut ResolvedOptions) -> OpSet {
    let mut o1 = curve_with_offset(points, 1.0 * (1.0 + o.roughness * 0.2), o);
    if !o.disable_multi_stroke {
        let mut altered = clone_options_alter_seed(o);
        let o2 = curve_with_offset(points, 1.5 * (1.0 + o.roughness * 0.22), &mut altered);
        o1.extend(o2);
    }
    OpSet::path(o1)
}

/// `ellipse` in `renderer.ts`.
pub fn ellipse(x: f64, y: f64, width: f64, height: f64, o: &mut ResolvedOptions) -> OpSet {
    let params = generate_ellipse_params(width, height, o);
    ellipse_with_params(x, y, o, &params).opset
}

/// `generateEllipseParams` in `renderer.ts`.
pub fn generate_ellipse_params(width: f64, height: f64, o: &mut ResolvedOptions) -> EllipseParams {
    let psq = (PI
        * 2.0
        * (((width / 2.0) * (width / 2.0) + (height / 2.0) * (height / 2.0)) / 2.0).sqrt())
    .sqrt();
    let step_count = jsmath::max(
        o.curve_step_count,
        (o.curve_step_count / 200f64.sqrt()) * psq,
    )
    .ceil();
    let increment = (PI * 2.0) / step_count;
    let mut rx = (width / 2.0).abs();
    let mut ry = (height / 2.0).abs();
    let curve_fit_randomness = 1.0 - o.curve_fitting;
    rx += offset_opt(rx * curve_fit_randomness, o, 1.0);
    ry += offset_opt(ry * curve_fit_randomness, o, 1.0);
    EllipseParams { rx, ry, increment }
}

/// `ellipseWithParams` in `renderer.ts`.
pub fn ellipse_with_params(
    x: f64,
    y: f64,
    o: &mut ResolvedOptions,
    params: &EllipseParams,
) -> EllipseResult {
    let inner = offset(0.4, 1.0, o, 1.0);
    let overlap = params.increment * offset(0.1, inner, o, 1.0);
    let (ap1, cp1) = compute_ellipse_points(
        params.increment,
        x,
        y,
        params.rx,
        params.ry,
        1.0,
        overlap,
        o,
    );
    let mut o1 = curve_ops(&ap1, None, o);
    if !o.disable_multi_stroke && o.roughness != 0.0 {
        let (ap2, _) =
            compute_ellipse_points(params.increment, x, y, params.rx, params.ry, 1.5, 0.0, o);
        let o2 = curve_ops(&ap2, None, o);
        o1.extend(o2);
    }
    EllipseResult {
        estimated_points: cp1,
        opset: OpSet::path(o1),
    }
}

/// Upstream's `while (strt < 0)` / full-turn clamp of `arc` and
/// `patternFillArc`.
fn normalize_arc_angles(start: f64, stop: f64) -> (f64, f64) {
    let mut strt = start;
    let mut stp = stop;
    while strt < 0.0 {
        strt += PI * 2.0;
        stp += PI * 2.0;
    }
    if stp - strt > PI * 2.0 {
        strt = 0.0;
        stp = PI * 2.0;
    }
    (strt, stp)
}

/// `arc` in `renderer.ts`.
#[allow(clippy::too_many_arguments)]
pub fn arc(
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    start: f64,
    stop: f64,
    closed: bool,
    rough_closure: bool,
    o: &mut ResolvedOptions,
) -> OpSet {
    let cx = x;
    let cy = y;
    let mut rx = (width / 2.0).abs();
    let mut ry = (height / 2.0).abs();
    rx += offset_opt(rx * 0.01, o, 1.0);
    ry += offset_opt(ry * 0.01, o, 1.0);
    let (strt, stp) = normalize_arc_angles(start, stop);
    let ellipse_inc = (PI * 2.0) / o.curve_step_count;
    let arc_inc = jsmath::min(ellipse_inc / 2.0, (stp - strt) / 2.0);
    let mut ops = arc_ops(arc_inc, cx, cy, rx, ry, strt, stp, 1.0, o);
    if !o.disable_multi_stroke {
        let o2 = arc_ops(arc_inc, cx, cy, rx, ry, strt, stp, 1.5, o);
        ops.extend(o2);
    }
    if closed {
        if rough_closure {
            let a = double_line(
                cx,
                cy,
                cx + rx * jsmath::cos(strt),
                cy + ry * jsmath::sin(strt),
                o,
                false,
            );
            ops.extend(a);
            let b = double_line(
                cx,
                cy,
                cx + rx * jsmath::cos(stp),
                cy + ry * jsmath::sin(stp),
                o,
                false,
            );
            ops.extend(b);
        } else {
            ops.push(Op::LineTo([cx, cy]));
            ops.push(Op::LineTo([
                cx + rx * jsmath::cos(strt),
                cy + ry * jsmath::sin(strt),
            ]));
        }
    }
    OpSet::path(ops)
}

/// `svgPath` in `renderer.ts`.
pub fn svg_path(path: &str, o: &mut ResolvedOptions) -> Result<OpSet, PathError> {
    let segments = normalize(&absolutize(&parse_path(path)?));
    let mut ops = Vec::new();
    let mut first: Point = [0.0, 0.0];
    let mut current: Point = [0.0, 0.0];
    for seg in &segments {
        let data = &seg.data;
        match seg.key {
            'M' => {
                current = [data[0], data[1]];
                first = [data[0], data[1]];
            }
            'L' => {
                ops.extend(double_line(
                    current[0], current[1], data[0], data[1], o, false,
                ));
                current = [data[0], data[1]];
            }
            'C' => {
                let (x1, y1, x2, y2, x, y) = (data[0], data[1], data[2], data[3], data[4], data[5]);
                ops.extend(bezier_to(x1, y1, x2, y2, x, y, current, o));
                current = [x, y];
            }
            'Z' => {
                ops.extend(double_line(
                    current[0], current[1], first[0], first[1], o, false,
                ));
                current = [first[0], first[1]];
            }
            _ => {}
        }
    }
    Ok(OpSet::path(ops))
}

// Fills

/// `solidFillPolygon` in `renderer.ts`.
pub fn solid_fill_polygon(polygon_list: &[Vec<Point>], o: &mut ResolvedOptions) -> OpSet {
    let mut ops = Vec::new();
    for points in polygon_list {
        if !points.is_empty() {
            let offset = or_zero(o.max_randomness_offset);
            let len = points.len();
            if len > 2 {
                let x = points[0][0] + offset_opt(offset, o, 1.0);
                let y = points[0][1] + offset_opt(offset, o, 1.0);
                ops.push(Op::Move([x, y]));
                for p in &points[1..] {
                    let x = p[0] + offset_opt(offset, o, 1.0);
                    let y = p[1] + offset_opt(offset, o, 1.0);
                    ops.push(Op::LineTo([x, y]));
                }
            }
        }
    }
    OpSet {
        kind: OpSetType::FillPath,
        ops,
    }
}

/// `patternFillPolygons` in `renderer.ts`.
///
/// Like upstream, the fillers rotate the polygons' points in place and back,
/// which leaves float drift in them.
pub fn pattern_fill_polygons(polygon_list: &mut [Vec<Point>], o: &mut ResolvedOptions) -> OpSet {
    get_filler(o).fill_polygons(polygon_list, o)
}

/// `patternFillArc` in `renderer.ts`.
#[allow(clippy::too_many_arguments)]
pub fn pattern_fill_arc(
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    start: f64,
    stop: f64,
    o: &mut ResolvedOptions,
) -> OpSet {
    let cx = x;
    let cy = y;
    let mut rx = (width / 2.0).abs();
    let mut ry = (height / 2.0).abs();
    rx += offset_opt(rx * 0.01, o, 1.0);
    ry += offset_opt(ry * 0.01, o, 1.0);
    let (strt, stp) = normalize_arc_angles(start, stop);
    let increment = (stp - strt) / o.curve_step_count;
    let mut points = Vec::new();
    let mut angle = strt;
    while angle <= stp {
        points.push([cx + rx * jsmath::cos(angle), cy + ry * jsmath::sin(angle)]);
        angle += increment;
    }
    points.push([cx + rx * jsmath::cos(stp), cy + ry * jsmath::sin(stp)]);
    points.push([cx, cy]);
    pattern_fill_polygons(&mut [points], o)
}

/// `randOffset` in `renderer.ts`.
pub fn rand_offset(x: f64, o: &mut ResolvedOptions) -> f64 {
    offset_opt(x, o, 1.0)
}

/// `randOffsetWithRange` in `renderer.ts`.
pub fn rand_offset_with_range(min: f64, max: f64, o: &mut ResolvedOptions) -> f64 {
    offset(min, max, o, 1.0)
}

/// `doubleLineFillOps` in `renderer.ts`.
pub fn double_line_fill_ops(
    x1: f64,
    y1: f64,
    x2: f64,
    y2: f64,
    o: &mut ResolvedOptions,
) -> Vec<Op> {
    double_line(x1, y1, x2, y2, o, true)
}

// Private helpers

/// `cloneOptionsAlterSeed` in `renderer.ts`.
fn clone_options_alter_seed(ops: &ResolvedOptions) -> ResolvedOptions {
    let mut result = ops.clone();
    result.randomizer = None;
    if truthy(ops.seed) {
        result.seed = ops.seed + 1.0;
    }
    result
}

/// `random` in `renderer.ts`.
pub(crate) fn random(ops: &mut ResolvedOptions) -> f64 {
    let seed = or_zero(ops.seed);
    let randomizer = ops
        .randomizer
        .get_or_insert_with(|| Arc::new(Mutex::new(Random::new(seed))))
        .clone();
    let mut r = randomizer.lock().unwrap_or_else(|e| e.into_inner());
    r.next(&ops.math_random)
}

/// `_offset` in `renderer.ts`.
fn offset(min: f64, max: f64, ops: &mut ResolvedOptions, roughness_gain: f64) -> f64 {
    let k = ops.roughness * roughness_gain;
    k * (random(ops) * (max - min) + min)
}

/// `_offsetOpt` in `renderer.ts`.
fn offset_opt(x: f64, ops: &mut ResolvedOptions, roughness_gain: f64) -> f64 {
    offset(-x, x, ops, roughness_gain)
}

/// `_doubleLine` in `renderer.ts`.
fn double_line(
    x1: f64,
    y1: f64,
    x2: f64,
    y2: f64,
    o: &mut ResolvedOptions,
    filling: bool,
) -> Vec<Op> {
    let single_stroke = if filling {
        o.disable_multi_stroke_fill
    } else {
        o.disable_multi_stroke
    };
    let mut o1 = line_ops(x1, y1, x2, y2, o, true, false);
    if single_stroke {
        return o1;
    }
    let o2 = line_ops(x1, y1, x2, y2, o, true, true);
    o1.extend(o2);
    o1
}

/// `_line` in `renderer.ts`.
fn line_ops(
    x1: f64,
    y1: f64,
    x2: f64,
    y2: f64,
    o: &mut ResolvedOptions,
    mov: bool,
    overlay: bool,
) -> Vec<Op> {
    let length_sq = (x1 - x2) * (x1 - x2) + (y1 - y2) * (y1 - y2);
    let length = length_sq.sqrt();
    let roughness_gain = if length < 200.0 {
        1.0
    } else if length > 500.0 {
        0.4
    } else {
        -0.0016668 * length + 1.233334
    };

    let mut offset = or_zero(o.max_randomness_offset);
    if offset * offset * 100.0 > length_sq {
        offset = length / 10.0;
    }
    let half_offset = offset / 2.0;
    let diverge_point = 0.2 + random(o) * 0.2;
    let mut mid_disp_x = (o.bowing * o.max_randomness_offset * (y2 - y1)) / 200.0;
    let mut mid_disp_y = (o.bowing * o.max_randomness_offset * (x1 - x2)) / 200.0;
    mid_disp_x = offset_opt(mid_disp_x, o, roughness_gain);
    mid_disp_y = offset_opt(mid_disp_y, o, roughness_gain);
    let mut ops = Vec::with_capacity(2);
    let preserve_vertices = o.preserve_vertices;
    // `preserveVertices ? 0 : …` is still added, which turns -0 into 0
    let vertex = |o: &mut ResolvedOptions, x: f64| -> f64 {
        if preserve_vertices {
            0.0
        } else {
            offset_opt(x, o, roughness_gain)
        }
    };
    if mov {
        let r = if overlay { half_offset } else { offset };
        let x = x1 + vertex(o, r);
        let y = y1 + vertex(o, r);
        ops.push(Op::Move([x, y]));
    }
    let r = if overlay { half_offset } else { offset };
    let a = mid_disp_x + x1 + (x2 - x1) * diverge_point + offset_opt(r, o, roughness_gain);
    let b = mid_disp_y + y1 + (y2 - y1) * diverge_point + offset_opt(r, o, roughness_gain);
    let c = mid_disp_x + x1 + 2.0 * (x2 - x1) * diverge_point + offset_opt(r, o, roughness_gain);
    let d = mid_disp_y + y1 + 2.0 * (y2 - y1) * diverge_point + offset_opt(r, o, roughness_gain);
    let e = x2 + vertex(o, r);
    let f = y2 + vertex(o, r);
    ops.push(Op::BCurveTo([a, b, c, d, e, f]));
    ops
}

/// `_curveWithOffset` in `renderer.ts`.
fn curve_with_offset(points: &[Point], offset: f64, o: &mut ResolvedOptions) -> Vec<Op> {
    // DEVIATION: upstream throws on an empty list (`points[0][0]`)
    if points.is_empty() {
        return Vec::new();
    }
    let mut ps: Vec<Point> = Vec::with_capacity(points.len() + 2);
    let jitter = |o: &mut ResolvedOptions, p: Point| -> Point {
        let x = p[0] + offset_opt(offset, o, 1.0);
        let y = p[1] + offset_opt(offset, o, 1.0);
        [x, y]
    };
    ps.push(jitter(o, points[0]));
    ps.push(jitter(o, points[0]));
    for i in 1..points.len() {
        ps.push(jitter(o, points[i]));
        if i == points.len() - 1 {
            ps.push(jitter(o, points[i]));
        }
    }
    curve_ops(&ps, None, o)
}

/// `_curve` in `renderer.ts`.
fn curve_ops(points: &[Point], close_point: Option<Point>, o: &mut ResolvedOptions) -> Vec<Op> {
    let len = points.len();
    let mut ops = Vec::new();
    if len > 3 {
        let s = 1.0 - o.curve_tightness;
        ops.push(Op::Move([points[1][0], points[1][1]]));
        let mut i = 1;
        while i + 2 < len {
            let c = points[i];
            let b1 = [
                c[0] + (s * points[i + 1][0] - s * points[i - 1][0]) / 6.0,
                c[1] + (s * points[i + 1][1] - s * points[i - 1][1]) / 6.0,
            ];
            let b2 = [
                points[i + 1][0] + (s * points[i][0] - s * points[i + 2][0]) / 6.0,
                points[i + 1][1] + (s * points[i][1] - s * points[i + 2][1]) / 6.0,
            ];
            let b3 = [points[i + 1][0], points[i + 1][1]];
            ops.push(Op::BCurveTo([b1[0], b1[1], b2[0], b2[1], b3[0], b3[1]]));
            i += 1;
        }
        if let Some(cp) = close_point {
            let ro = o.max_randomness_offset;
            let x = cp[0] + offset_opt(ro, o, 1.0);
            let y = cp[1] + offset_opt(ro, o, 1.0);
            ops.push(Op::LineTo([x, y]));
        }
    } else if len == 3 {
        ops.push(Op::Move([points[1][0], points[1][1]]));
        ops.push(Op::BCurveTo([
            points[1][0],
            points[1][1],
            points[2][0],
            points[2][1],
            points[2][0],
            points[2][1],
        ]));
    } else if len == 2 {
        ops.extend(double_line(
            points[0][0],
            points[0][1],
            points[1][0],
            points[1][1],
            o,
            false,
        ));
    }
    ops
}

/// `_computeEllipsePoints` in `renderer.ts`: `[allPoints, corePoints]`.
#[allow(clippy::too_many_arguments)]
fn compute_ellipse_points(
    mut increment: f64,
    cx: f64,
    cy: f64,
    rx: f64,
    ry: f64,
    offset: f64,
    overlap: f64,
    o: &mut ResolvedOptions,
) -> (Vec<Point>, Vec<Point>) {
    let core_only = o.roughness == 0.0;
    let mut core_points = Vec::new();
    let mut all_points = Vec::new();

    if core_only {
        increment /= 4.0;
        all_points.push([
            cx + rx * jsmath::cos(-increment),
            cy + ry * jsmath::sin(-increment),
        ]);
        let mut angle = 0.0;
        while angle <= PI * 2.0 {
            let p = [cx + rx * jsmath::cos(angle), cy + ry * jsmath::sin(angle)];
            core_points.push(p);
            all_points.push(p);
            angle += increment;
        }
        all_points.push([cx + rx * jsmath::cos(0.0), cy + ry * jsmath::sin(0.0)]);
        all_points.push([
            cx + rx * jsmath::cos(increment),
            cy + ry * jsmath::sin(increment),
        ]);
    } else {
        let rad_offset = offset_opt(0.5, o, 1.0) - PI / 2.0;
        let x = offset_opt(offset, o, 1.0) + cx + 0.9 * rx * jsmath::cos(rad_offset - increment);
        let y = offset_opt(offset, o, 1.0) + cy + 0.9 * ry * jsmath::sin(rad_offset - increment);
        all_points.push([x, y]);
        let end_angle = PI * 2.0 + rad_offset - 0.01;
        let mut angle = rad_offset;
        while angle < end_angle {
            let x = offset_opt(offset, o, 1.0) + cx + rx * jsmath::cos(angle);
            let y = offset_opt(offset, o, 1.0) + cy + ry * jsmath::sin(angle);
            core_points.push([x, y]);
            all_points.push([x, y]);
            angle += increment;
        }
        let x = offset_opt(offset, o, 1.0)
            + cx
            + rx * jsmath::cos(rad_offset + PI * 2.0 + overlap * 0.5);
        let y = offset_opt(offset, o, 1.0)
            + cy
            + ry * jsmath::sin(rad_offset + PI * 2.0 + overlap * 0.5);
        all_points.push([x, y]);
        let x = offset_opt(offset, o, 1.0) + cx + 0.98 * rx * jsmath::cos(rad_offset + overlap);
        let y = offset_opt(offset, o, 1.0) + cy + 0.98 * ry * jsmath::sin(rad_offset + overlap);
        all_points.push([x, y]);
        let x =
            offset_opt(offset, o, 1.0) + cx + 0.9 * rx * jsmath::cos(rad_offset + overlap * 0.5);
        let y =
            offset_opt(offset, o, 1.0) + cy + 0.9 * ry * jsmath::sin(rad_offset + overlap * 0.5);
        all_points.push([x, y]);
    }

    (all_points, core_points)
}

/// `_arc` in `renderer.ts`.
#[allow(clippy::too_many_arguments)]
fn arc_ops(
    increment: f64,
    cx: f64,
    cy: f64,
    rx: f64,
    ry: f64,
    strt: f64,
    stp: f64,
    offset: f64,
    o: &mut ResolvedOptions,
) -> Vec<Op> {
    let rad_offset = strt + offset_opt(0.1, o, 1.0);
    let mut points = Vec::new();
    let x = offset_opt(offset, o, 1.0) + cx + 0.9 * rx * jsmath::cos(rad_offset - increment);
    let y = offset_opt(offset, o, 1.0) + cy + 0.9 * ry * jsmath::sin(rad_offset - increment);
    points.push([x, y]);
    let mut angle = rad_offset;
    while angle <= stp {
        let x = offset_opt(offset, o, 1.0) + cx + rx * jsmath::cos(angle);
        let y = offset_opt(offset, o, 1.0) + cy + ry * jsmath::sin(angle);
        points.push([x, y]);
        angle += increment;
    }
    points.push([cx + rx * jsmath::cos(stp), cy + ry * jsmath::sin(stp)]);
    points.push([cx + rx * jsmath::cos(stp), cy + ry * jsmath::sin(stp)]);
    curve_ops(&points, None, o)
}

/// `_bezierTo` in `renderer.ts`.
#[allow(clippy::too_many_arguments)]
fn bezier_to(
    x1: f64,
    y1: f64,
    x2: f64,
    y2: f64,
    x: f64,
    y: f64,
    current: Point,
    o: &mut ResolvedOptions,
) -> Vec<Op> {
    let mut ops = Vec::new();
    let ro = if truthy(o.max_randomness_offset) {
        o.max_randomness_offset
    } else {
        1.0
    };
    let ros = [ro, ro + 0.3];
    let iterations = if o.disable_multi_stroke { 1 } else { 2 };
    let preserve_vertices = o.preserve_vertices;
    for (i, &r) in ros.iter().enumerate().take(iterations) {
        if i == 0 {
            ops.push(Op::Move([current[0], current[1]]));
        } else {
            let mx = current[0]
                + if preserve_vertices {
                    0.0
                } else {
                    offset_opt(ros[0], o, 1.0)
                };
            let my = current[1]
                + if preserve_vertices {
                    0.0
                } else {
                    offset_opt(ros[0], o, 1.0)
                };
            ops.push(Op::Move([mx, my]));
        }
        let f: Point = if preserve_vertices {
            [x, y]
        } else {
            let fx = x + offset_opt(r, o, 1.0);
            let fy = y + offset_opt(r, o, 1.0);
            [fx, fy]
        };
        let a = x1 + offset_opt(r, o, 1.0);
        let b = y1 + offset_opt(r, o, 1.0);
        let c = x2 + offset_opt(r, o, 1.0);
        let d = y2 + offset_opt(r, o, 1.0);
        ops.push(Op::BCurveTo([a, b, c, d, f[0], f[1]]));
    }
    ops
}
