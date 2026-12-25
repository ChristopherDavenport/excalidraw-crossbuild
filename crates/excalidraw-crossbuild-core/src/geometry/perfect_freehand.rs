//! Port of `perfect-freehand` 1.2.0 (`getStroke`, `getStrokePoints`,
//! `getStrokeOutlinePoints`, `getStrokeRadius`), the outline upstream draws
//! (and hit-tests) variable-width freedraw elements with. All options are
//! ported (tapers, caps, easings), not only the ones Excalidraw passes.
//!
//! The output is persisted in SVG exports (rounded to two decimals), so the
//! arithmetic follows the JS source operation by operation, with V8's
//! `Math` functions from [`crate::rough::jsmath`]. tests/freehand.rs checks
//! it bit for bit against the JS package.
//!
//! # License
//!
//! perfect-freehand 1.2.0, Copyright (c) 2021 Stephen Ruiz Ltd, MIT License
//! (<https://github.com/steveruizok/perfect-freehand>).
//!
//! ```text
//! MIT License
//!
//! Copyright (c) 2021 Stephen Ruiz Ltd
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

use crate::rough::jsmath;

type Vec2 = [f64; 2];

/// An input point: `[x, y, pressure]`. A missing pressure is `NaN` (JS
/// `undefined`: both fail `pressure >= 0`).
pub type InputPoint = [f64; 3];

/// `StrokePoint` (`types.ts`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StrokePoint {
    pub point: Vec2,
    pub pressure: f64,
    pub distance: f64,
    pub vector: Vec2,
    pub running_length: f64,
}

/// `options.start` / `options.end` (`StrokeOptions`).
#[derive(Clone, Copy, Debug)]
pub struct CapOptions {
    /// `cap`, default `true`.
    pub cap: bool,
    /// `taper`: `None` is `undefined` (no taper). `Some(f64::INFINITY)`
    /// stands for `true` (`max(size, totalLength)`).
    pub taper: Option<f64>,
    /// `easing`; `None` for the default (`t * (2 - t)` at the start,
    /// `--t * t * t + 1` at the end).
    pub easing: Option<fn(f64) -> f64>,
}

impl Default for CapOptions {
    fn default() -> Self {
        Self {
            cap: true,
            taper: None,
            easing: None,
        }
    }
}

/// `StrokeOptions` (`types.ts`), with upstream's defaults.
#[derive(Clone, Copy, Debug)]
pub struct StrokeOptions {
    pub size: f64,
    pub thinning: f64,
    pub smoothing: f64,
    pub streamline: f64,
    /// `easing`; `None` is the identity.
    pub easing: Option<fn(f64) -> f64>,
    pub simulate_pressure: bool,
    pub start: CapOptions,
    pub end: CapOptions,
    /// `last`: whether the stroke is complete.
    pub last: bool,
}

impl Default for StrokeOptions {
    fn default() -> Self {
        Self {
            size: 16.0,
            thinning: 0.5,
            smoothing: 0.5,
            streamline: 0.5,
            easing: None,
            simulate_pressure: true,
            start: CapOptions::default(),
            end: CapOptions::default(),
            last: false,
        }
    }
}

// -- vec.ts ------------------------------------------------------------------

fn neg(a: Vec2) -> Vec2 {
    [-a[0], -a[1]]
}
fn add(a: Vec2, b: Vec2) -> Vec2 {
    [a[0] + b[0], a[1] + b[1]]
}
fn sub(a: Vec2, b: Vec2) -> Vec2 {
    [a[0] - b[0], a[1] - b[1]]
}
fn mul(a: Vec2, n: f64) -> Vec2 {
    [a[0] * n, a[1] * n]
}
fn div(a: Vec2, n: f64) -> Vec2 {
    [a[0] / n, a[1] / n]
}
/// `per`: perpendicular rotation.
fn per(a: Vec2) -> Vec2 {
    [a[1], -a[0]]
}
/// `dpr`: dot product.
fn dpr(a: Vec2, b: Vec2) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}
fn is_equal(a: Vec2, b: Vec2) -> bool {
    a[0] == b[0] && a[1] == b[1]
}
fn len(a: Vec2) -> f64 {
    jsmath::hypot(a[0], a[1])
}
fn len2(a: Vec2) -> f64 {
    a[0] * a[0] + a[1] * a[1]
}
fn dist2(a: Vec2, b: Vec2) -> f64 {
    len2(sub(a, b))
}
/// `uni`: unit vector.
fn uni(a: Vec2) -> Vec2 {
    div(a, len(a))
}
fn dist(a: Vec2, b: Vec2) -> f64 {
    jsmath::hypot(a[1] - b[1], a[0] - b[0])
}
/// `rotAround(A, C, r)`.
fn rot_around(a: Vec2, c: Vec2, r: f64) -> Vec2 {
    let s = jsmath::sin(r);
    let co = jsmath::cos(r);
    let px = a[0] - c[0];
    let py = a[1] - c[1];
    let nx = px * co - py * s;
    let ny = px * s + py * co;
    [nx + c[0], ny + c[1]]
}
/// `lrp(A, B, t)`.
fn lrp(a: Vec2, b: Vec2, t: f64) -> Vec2 {
    add(a, mul(sub(b, a), t))
}
/// `prj(A, B, c)`.
fn prj(a: Vec2, b: Vec2, c: f64) -> Vec2 {
    add(a, mul(b, c))
}

// -- getStrokeRadius.ts / constants ------------------------------------------

/// `RATE_OF_PRESSURE_CHANGE`.
const RATE_OF_PRESSURE_CHANGE: f64 = 0.275;
/// `FIXED_PI`.
const FIXED_PI: f64 = std::f64::consts::PI + 0.0001;

/// `getStrokeRadius(size, thinning, pressure, easing)`.
pub fn get_stroke_radius(size: f64, thinning: f64, pressure: f64, easing: fn(f64) -> f64) -> f64 {
    size * easing(0.5 - thinning * (0.5 - pressure))
}

fn identity(t: f64) -> f64 {
    t
}

fn default_taper_start_ease(t: f64) -> f64 {
    t * (2.0 - t)
}

fn default_taper_end_ease(t: f64) -> f64 {
    let t = t - 1.0;
    t * t * t + 1.0
}

/// JS truthiness of a number that may be `undefined`.
fn truthy(v: Option<f64>) -> bool {
    v.is_some_and(|v| v != 0.0 && !v.is_nan())
}

/// `pressure >= 0 ? pressure : fallback`.
fn pressure_or(p: f64, fallback: f64) -> f64 {
    if p >= 0.0 {
        p
    } else {
        fallback
    }
}

/// `getStrokePoints(points, options)`: the streamlined points of the
/// stroke, with their direction and running length.
pub fn get_stroke_points(points: &[InputPoint], options: &StrokeOptions) -> Vec<StrokePoint> {
    let streamline = options.streamline;
    let size = options.size;
    let is_complete = options.last;

    if points.is_empty() {
        return Vec::new();
    }

    let t = 0.15 + (1.0 - streamline) * 0.85;

    let mut pts: Vec<InputPoint> = points.to_vec();

    if pts.len() == 2 {
        let last = pts[1];
        pts.truncate(1);
        for i in 1..5 {
            let p = lrp([pts[0][0], pts[0][1]], [last[0], last[1]], i as f64 / 4.0);
            // `lrp` keeps only x and y: the pressure is undefined
            pts.push([p[0], p[1], f64::NAN]);
        }
    }

    if pts.len() == 1 {
        let p = add([pts[0][0], pts[0][1]], [1.0, 1.0]);
        pts.push([p[0], p[1], pts[0][2]]);
    }

    let mut stroke_points = vec![StrokePoint {
        point: [pts[0][0], pts[0][1]],
        pressure: pressure_or(pts[0][2], 0.25),
        vector: [1.0, 1.0],
        distance: 0.0,
        running_length: 0.0,
    }];

    let mut has_reached_minimum_length = false;
    let mut running_length = 0.0;
    let mut prev = stroke_points[0];
    let max = pts.len() - 1;

    for (i, pt) in pts.iter().enumerate().skip(1) {
        let point = if is_complete && i == max {
            [pt[0], pt[1]]
        } else {
            lrp(prev.point, [pt[0], pt[1]], t)
        };

        if is_equal(prev.point, point) {
            continue;
        }

        let distance = dist(point, prev.point);
        running_length += distance;

        if i < max && !has_reached_minimum_length {
            if running_length < size {
                continue;
            }
            has_reached_minimum_length = true;
        }

        prev = StrokePoint {
            point,
            pressure: pressure_or(pt[2], 0.5),
            vector: uni(sub(prev.point, point)),
            distance,
            running_length,
        };
        stroke_points.push(prev);
    }

    // `strokePoints[1]?.vector || [0, 0]` (an array is always truthy)
    stroke_points[0].vector = stroke_points.get(1).map_or([0.0, 0.0], |p| p.vector);

    stroke_points
}

/// `getStrokeOutlinePoints(points, options)`: the polygon around the
/// stroke points.
pub fn get_stroke_outline_points(points: &[StrokePoint], options: &StrokeOptions) -> Vec<Vec2> {
    let size = options.size;
    let smoothing = options.smoothing;
    let thinning = options.thinning;
    let simulate_pressure = options.simulate_pressure;
    let easing = options.easing.unwrap_or(identity);
    let cap_start = options.start.cap;
    let taper_start_ease = options.start.easing.unwrap_or(default_taper_start_ease);
    let cap_end = options.end.cap;
    let taper_end_ease = options.end.easing.unwrap_or(default_taper_end_ease);
    let is_complete = options.last;

    if points.is_empty() || size <= 0.0 {
        return Vec::new();
    }

    let n = points.len();
    let total_length = points[n - 1].running_length;

    let resolve_taper = |taper: Option<f64>| {
        taper.map(|t| {
            if t == f64::INFINITY {
                jsmath::max(size, total_length)
            } else {
                t
            }
        })
    };
    let taper_start = resolve_taper(options.start.taper);
    let taper_end = resolve_taper(options.end.taper);

    let min_distance = jsmath::pow(size * smoothing, 2.0);

    let mut left_pts: Vec<Vec2> = Vec::new();
    let mut right_pts: Vec<Vec2> = Vec::new();

    let mut prev_pressure = points
        .iter()
        .take(10)
        .fold(points[0].pressure, |acc, curr| {
            let mut pressure = curr.pressure;
            if simulate_pressure {
                let sp = jsmath::min(1.0, curr.distance / size);
                let rp = jsmath::min(1.0, 1.0 - sp);
                pressure = jsmath::min(1.0, acc + (rp - acc) * (sp * RATE_OF_PRESSURE_CHANGE));
            }
            (acc + pressure) / 2.0
        });

    let mut radius = get_stroke_radius(size, thinning, points[n - 1].pressure, easing);
    let mut first_radius: Option<f64> = None;
    let mut prev_vector = points[0].vector;
    let mut pl = points[0].point;
    let mut pr = pl;
    let mut tl = pl;
    let mut tr = pr;
    let mut is_prev_point_sharp_corner = false;

    for i in 0..n {
        let mut pressure = points[i].pressure;
        let StrokePoint {
            point,
            vector,
            distance,
            running_length,
            ..
        } = points[i];

        if i < n - 1 && total_length - running_length < 3.0 {
            continue;
        }

        if thinning != 0.0 && !thinning.is_nan() {
            if simulate_pressure {
                let sp = jsmath::min(1.0, distance / size);
                let rp = jsmath::min(1.0, 1.0 - sp);
                pressure = jsmath::min(
                    1.0,
                    prev_pressure + (rp - prev_pressure) * (sp * RATE_OF_PRESSURE_CHANGE),
                );
            }
            radius = get_stroke_radius(size, thinning, pressure, easing);
        } else {
            radius = size / 2.0;
        }

        if first_radius.is_none() {
            first_radius = Some(radius);
        }

        let ts = match taper_start {
            Some(taper) if running_length < taper => taper_start_ease(running_length / taper),
            _ => 1.0,
        };
        let te = match taper_end {
            Some(taper) if total_length - running_length < taper => {
                taper_end_ease((total_length - running_length) / taper)
            }
            _ => 1.0,
        };

        radius = jsmath::max(0.01, radius * jsmath::min(ts, te));

        let next_vector = if i < n - 1 {
            points[i + 1].vector
        } else {
            points[i].vector
        };
        let next_dpr = if i < n - 1 {
            dpr(vector, next_vector)
        } else {
            1.0
        };
        let prev_dpr = dpr(vector, prev_vector);

        let is_point_sharp_corner = prev_dpr < 0.0 && !is_prev_point_sharp_corner;
        let is_next_point_sharp_corner = next_dpr < 0.0;

        if is_point_sharp_corner || is_next_point_sharp_corner {
            let offset = mul(per(prev_vector), radius);
            let step = 1.0 / 13.0;
            let mut t = 0.0;
            while t <= 1.0 {
                tl = rot_around(sub(point, offset), point, FIXED_PI * t);
                left_pts.push(tl);
                tr = rot_around(add(point, offset), point, FIXED_PI * -t);
                right_pts.push(tr);
                t += step;
            }
            pl = tl;
            pr = tr;
            if is_next_point_sharp_corner {
                is_prev_point_sharp_corner = true;
            }
            continue;
        }

        is_prev_point_sharp_corner = false;

        if i == n - 1 {
            let offset = mul(per(vector), radius);
            left_pts.push(sub(point, offset));
            right_pts.push(add(point, offset));
            continue;
        }

        let offset = mul(per(lrp(next_vector, vector, next_dpr)), radius);

        tl = sub(point, offset);
        if i <= 1 || dist2(pl, tl) > min_distance {
            left_pts.push(tl);
            pl = tl;
        }

        tr = add(point, offset);
        if i <= 1 || dist2(pr, tr) > min_distance {
            right_pts.push(tr);
            pr = tr;
        }

        prev_pressure = pressure;
        prev_vector = vector;
    }

    let first_point = points[0].point;
    let last_point = if n > 1 {
        points[n - 1].point
    } else {
        add(points[0].point, [1.0, 1.0])
    };

    let mut start_cap: Vec<Vec2> = Vec::new();
    let mut end_cap: Vec<Vec2> = Vec::new();

    if n == 1 {
        if !(truthy(taper_start) || truthy(taper_end)) || is_complete {
            // `firstRadius || radius`
            let r = match first_radius {
                Some(r) if r != 0.0 && !r.is_nan() => r,
                _ => radius,
            };
            let start = prj(first_point, uni(per(sub(first_point, last_point))), -r);
            let mut dot_pts = Vec::new();
            let step = 1.0 / 13.0;
            let mut t = step;
            while t <= 1.0 {
                dot_pts.push(rot_around(start, first_point, FIXED_PI * 2.0 * t));
                t += step;
            }
            return dot_pts;
        }
    } else {
        if truthy(taper_start) || (truthy(taper_end) && n == 1) {
            // the start tapers: no cap
        } else if cap_start {
            let step = 1.0 / 13.0;
            let mut t = step;
            while t <= 1.0 {
                start_cap.push(rot_around(right_pts[0], first_point, FIXED_PI * t));
                t += step;
            }
        } else {
            let corners_vector = sub(left_pts[0], right_pts[0]);
            let offset_a = mul(corners_vector, 0.5);
            let offset_b = mul(corners_vector, 0.51);
            start_cap.push(sub(first_point, offset_a));
            start_cap.push(sub(first_point, offset_b));
            start_cap.push(add(first_point, offset_b));
            start_cap.push(add(first_point, offset_a));
        }

        let direction = per(neg(points[n - 1].vector));

        if truthy(taper_end) || (truthy(taper_start) && n == 1) {
            end_cap.push(last_point);
        } else if cap_end {
            let start = prj(last_point, direction, radius);
            let step = 1.0 / 29.0;
            let mut t = step;
            while t < 1.0 {
                end_cap.push(rot_around(start, last_point, FIXED_PI * 3.0 * t));
                t += step;
            }
        } else {
            end_cap.push(add(last_point, mul(direction, radius)));
            end_cap.push(add(last_point, mul(direction, radius * 0.99)));
            end_cap.push(sub(last_point, mul(direction, radius * 0.99)));
            end_cap.push(sub(last_point, mul(direction, radius)));
        }
    }

    let mut out = left_pts;
    out.extend(end_cap);
    right_pts.reverse();
    out.extend(right_pts);
    out.extend(start_cap);
    out
}

/// `getStroke(points, options)`: the outline polygon of a stroke through
/// `points`.
pub fn get_stroke(points: &[InputPoint], options: &StrokeOptions) -> Vec<Vec2> {
    get_stroke_outline_points(&get_stroke_points(points, options), options)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_point_is_a_dot() {
        let outline = get_stroke(
            &[[0.0, 0.0, 0.5]],
            &StrokeOptions {
                last: true,
                ..StrokeOptions::default()
            },
        );
        // one point is padded with a neighbour, so this is a two-point stroke
        assert!(!outline.is_empty());
        assert!(outline.iter().all(|p| p[0].is_finite() && p[1].is_finite()));
    }
}
