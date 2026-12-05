//! Port of `packages/sloppy/src/pointsOnPath.ts` (the `points-on-path`
//! package): an SVG path flattened to point lists, one per subpath.
//!
//! Ported from points-on-path@0.2.1 (src/index.ts): https://github.com/pshihn/points-on-path
//! MIT License, Copyright (c) 2020 Preet Shihn. See LICENSE.

use super::core::Point;
use super::path_data::{absolutize, normalize, parse_path, PathError};
use super::points_on_curve::{points_on_bezier_curves, simplify};

/// `pointsOnPath` in `pointsOnPath.ts`. `tolerance` is passed to
/// `pointsOnBezierCurves` (whose default, 0.15, applies when `None`);
/// a falsy `distance` skips simplification.
pub fn points_on_path(
    path: &str,
    tolerance: Option<f64>,
    distance: Option<f64>,
) -> Result<Vec<Vec<Point>>, PathError> {
    let segments = parse_path(path)?;
    let normalized = normalize(&absolutize(&segments));
    let tolerance = tolerance.unwrap_or(0.15);

    let mut sets: Vec<Vec<Point>> = Vec::new();
    let mut current_points: Vec<Point> = Vec::new();
    let mut start: Point = [0.0, 0.0];
    let mut pending_curve: Vec<Point> = Vec::new();

    fn append_pending_curve(current: &mut Vec<Point>, pending: &mut Vec<Point>, tolerance: f64) {
        if pending.len() >= 4 {
            current.extend(points_on_bezier_curves(pending, tolerance, None));
        }
        pending.clear();
    }

    fn append_pending_points(
        sets: &mut Vec<Vec<Point>>,
        current: &mut Vec<Point>,
        pending: &mut Vec<Point>,
        tolerance: f64,
    ) {
        append_pending_curve(current, pending, tolerance);
        if !current.is_empty() {
            sets.push(std::mem::take(current));
        }
    }

    for seg in &normalized {
        let data = &seg.data;
        match seg.key {
            'M' => {
                append_pending_points(
                    &mut sets,
                    &mut current_points,
                    &mut pending_curve,
                    tolerance,
                );
                start = [data[0], data[1]];
                current_points.push(start);
            }
            'L' => {
                append_pending_curve(&mut current_points, &mut pending_curve, tolerance);
                current_points.push([data[0], data[1]]);
            }
            'C' => {
                if pending_curve.is_empty() {
                    let last = current_points.last().copied().unwrap_or(start);
                    pending_curve.push(last);
                }
                pending_curve.push([data[0], data[1]]);
                pending_curve.push([data[2], data[3]]);
                pending_curve.push([data[4], data[5]]);
            }
            'Z' => {
                append_pending_curve(&mut current_points, &mut pending_curve, tolerance);
                current_points.push(start);
            }
            _ => {}
        }
    }
    append_pending_points(
        &mut sets,
        &mut current_points,
        &mut pending_curve,
        tolerance,
    );

    let distance = match distance {
        Some(d) if d != 0.0 && !d.is_nan() => d,
        _ => return Ok(sets),
    };

    let mut out = Vec::new();
    for set in &sets {
        let simplified = simplify(set, distance);
        if !simplified.is_empty() {
            out.push(simplified);
        }
    }
    Ok(out)
}
