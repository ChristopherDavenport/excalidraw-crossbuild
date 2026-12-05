//! Port of `packages/math/src/curve.ts` (cubic bezier curves).

use super::point::{point_distance, point_from_vector};
use super::vector::{vector, vector_normal, vector_normalize, vector_scale};
use super::{Curve, LineSegment, Point, Vector};
use crate::rough::jsmath;

/// `curve(a, b, c, d)` (`curve.ts`).
pub fn curve(a: Point, b: Point, c: Point, d: Point) -> Curve {
    [a, b, c, d]
}

/// `solveWithAnalyticalJacobian` (`curve.ts`): Newton iteration for the
/// parameters `[t, s]` where the curve meets the segment.
fn solve_with_analytical_jacobian(
    curve: &Curve,
    line_segment: &LineSegment,
    mut t0: f64,
    mut s0: f64,
    tolerance: f64,
    iter_limit: u32,
) -> Option<[f64; 2]> {
    let mut error = f64::INFINITY;
    let mut iter = 0;

    while error >= tolerance {
        if iter >= iter_limit {
            return None;
        }

        // Compute bezier point at parameter t0
        let bt = 1.0 - t0;
        let bt2 = bt * bt;
        let bt3 = bt2 * bt;
        let t0_2 = t0 * t0;
        let t0_3 = t0_2 * t0;

        let bezier_x = bt3 * curve[0][0]
            + 3.0 * bt2 * t0 * curve[1][0]
            + 3.0 * bt * t0_2 * curve[2][0]
            + t0_3 * curve[3][0];
        let bezier_y = bt3 * curve[0][1]
            + 3.0 * bt2 * t0 * curve[1][1]
            + 3.0 * bt * t0_2 * curve[2][1]
            + t0_3 * curve[3][1];

        // Compute line point at parameter s0
        let line_x = line_segment[0][0] + s0 * (line_segment[1][0] - line_segment[0][0]);
        let line_y = line_segment[0][1] + s0 * (line_segment[1][1] - line_segment[0][1]);

        // Function values
        let fx = bezier_x - line_x;
        let fy = bezier_y - line_y;

        error = fx.abs() + fy.abs();

        if error < tolerance {
            break;
        }

        // Analytical derivatives
        let dfx_dt = -3.0 * bt2 * curve[0][0] + 3.0 * bt2 * curve[1][0]
            - 6.0 * bt * t0 * curve[1][0]
            - 3.0 * t0_2 * curve[2][0]
            + 6.0 * bt * t0 * curve[2][0]
            + 3.0 * t0_2 * curve[3][0];

        let dfy_dt = -3.0 * bt2 * curve[0][1] + 3.0 * bt2 * curve[1][1]
            - 6.0 * bt * t0 * curve[1][1]
            - 3.0 * t0_2 * curve[2][1]
            + 6.0 * bt * t0 * curve[2][1]
            + 3.0 * t0_2 * curve[3][1];

        // Line derivatives
        let dfx_ds = -(line_segment[1][0] - line_segment[0][0]);
        let dfy_ds = -(line_segment[1][1] - line_segment[0][1]);

        // Jacobian determinant
        let det = dfx_dt * dfy_ds - dfx_ds * dfy_dt;

        if det.abs() < 1e-12 {
            return None;
        }

        // Newton step
        let inv_det = 1.0 / det;
        let dt = inv_det * (dfy_ds * -fx - dfx_ds * -fy);
        let ds = inv_det * (-dfy_dt * -fx + dfx_dt * -fy);

        t0 += dt;
        s0 += ds;
        iter += 1;
    }

    Some([t0, s0])
}

/// `bezierEquation` (`curve.ts`): the point at parameter `t`.
pub fn bezier_equation(c: &Curve, t: f64) -> Point {
    let p = jsmath::pow;
    [
        p(1.0 - t, 3.0) * c[0][0]
            + 3.0 * p(1.0 - t, 2.0) * t * c[1][0]
            + 3.0 * (1.0 - t) * p(t, 2.0) * c[2][0]
            + p(t, 3.0) * c[3][0],
        p(1.0 - t, 3.0) * c[0][1]
            + 3.0 * p(1.0 - t, 2.0) * t * c[1][1]
            + 3.0 * (1.0 - t) * p(t, 2.0) * c[2][1]
            + p(t, 3.0) * c[3][1],
    ]
}

const INITIAL_GUESSES: [[f64; 2]; 3] = [[0.5, 0.0], [0.2, 0.0], [0.8, 0.0]];

/// `calculate` (`curve.ts`).
fn calculate(
    guess: [f64; 2],
    l: &LineSegment,
    c: &Curve,
    tolerance: f64,
    iter_limit: u32,
) -> Option<Point> {
    let [t, s] = solve_with_analytical_jacobian(c, l, guess[0], guess[1], tolerance, iter_limit)?;
    // written as upstream: a NaN solution passes (`!contains` would reject it)
    #[allow(clippy::manual_range_contains)]
    if t < 0.0 || t > 1.0 || s < 0.0 || s > 1.0 {
        return None;
    }
    Some(bezier_equation(c, t))
}

/// `curveIntersectLineSegment` (`curve.ts`): at most one intersection of
/// a cubic curve and a segment. `tolerance` defaults to `1e-2` and
/// `iter_limit` to 4, as upstream.
pub fn curve_intersect_line_segment(
    c: &Curve,
    l: &LineSegment,
    tolerance: Option<f64>,
    iter_limit: Option<u32>,
) -> Vec<Point> {
    let tolerance = tolerance.unwrap_or(1e-2);
    let iter_limit = iter_limit.unwrap_or(4);
    for guess in INITIAL_GUESSES {
        if let Some(solution) = calculate(guess, l, c, tolerance, iter_limit) {
            return vec![solution];
        }
    }
    Vec::new()
}

/// `curveClosestParameter` (`curve.ts`): the parameter of the curve's point
/// closest to `p` (`tolerance` defaults to `1e-3`).
pub fn curve_closest_parameter(c: &Curve, p: Point, tolerance: f64) -> f64 {
    let f = |t: f64| point_distance(p, bezier_equation(c, t));
    // `localMinimum`: returns `undefined` when the window is already small
    let local_minimum = |min: f64, max: f64, e: f64| -> Option<f64> {
        let mut m = min;
        let mut n = max;
        let mut k = None;
        while n - m > e {
            let kk = (n + m) / 2.0;
            k = Some(kk);
            if f(kk - e) < f(kk + e) {
                n = kk;
            } else {
                m = kk;
            }
        }
        k
    };

    let max_steps = 30.0;
    let mut closest_step = 0.0;
    let mut min = f64::INFINITY;
    let mut step = 0.0;
    while step <= max_steps {
        let d = point_distance(p, bezier_equation(c, step / max_steps));
        if d < min {
            min = d;
            closest_step = step;
        }
        step += 1.0;
    }

    let t0 = jsmath::max((closest_step - 1.0) / max_steps, 0.0);
    let t1 = jsmath::min((closest_step + 1.0) / max_steps, 1.0);
    local_minimum(t0, t1, tolerance).unwrap_or(closest_step / max_steps)
}

/// `curveClosestPoint` (`curve.ts`).
pub fn curve_closest_point(c: &Curve, p: Point, tolerance: f64) -> Point {
    bezier_equation(c, curve_closest_parameter(c, p, tolerance))
}

/// `curvePointDistance` (`curve.ts`): distance from `p` to the curve
/// (`tolerance` defaults to `1e-3`).
pub fn curve_point_distance(c: &Curve, p: Point, tolerance: f64) -> f64 {
    point_distance(p, curve_closest_point(c, p, tolerance))
}

/// `curveTangent` (`curve.ts`): the derivative at `t`.
pub fn curve_tangent(c: &Curve, t: f64) -> Vector {
    let [p0, p1, p2, p3] = *c;
    vector(
        -3.0 * (1.0 - t) * (1.0 - t) * p0[0] + 3.0 * (1.0 - t) * (1.0 - t) * p1[0]
            - 6.0 * t * (1.0 - t) * p1[0]
            - 3.0 * t * t * p2[0]
            + 6.0 * t * (1.0 - t) * p2[0]
            + 3.0 * t * t * p3[0],
        -3.0 * (1.0 - t) * (1.0 - t) * p0[1] + 3.0 * (1.0 - t) * (1.0 - t) * p1[1]
            - 6.0 * t * (1.0 - t) * p1[1]
            - 3.0 * t * t * p2[1]
            + 6.0 * t * (1.0 - t) * p2[1]
            + 3.0 * t * t * p3[1],
        0.0,
        0.0,
    )
}

/// `curveCatmullRomCubicApproxPoints` (`curve.ts`): cubic curves through
/// `points`; `None` for fewer than two points. `tension` defaults to 0.5.
pub fn curve_catmull_rom_cubic_approx_points(points: &[Point], tension: f64) -> Option<Vec<Curve>> {
    if points.len() < 2 {
        return None;
    }
    let n = points.len();
    let mut point_sets = Vec::with_capacity(n - 1);
    for i in 0..n - 1 {
        let p0 = points[i.saturating_sub(1)];
        let p1 = points[i];
        let p2 = points[if i + 1 >= n { n - 1 } else { i + 1 }];
        let p3 = points[if i + 2 >= n { n - 1 } else { i + 2 }];
        let tangent1 = [(p2[0] - p0[0]) * tension, (p2[1] - p0[1]) * tension];
        let tangent2 = [(p3[0] - p1[0]) * tension, (p3[1] - p1[1]) * tension];
        let cp1x = p1[0] + tangent1[0] / 3.0;
        let cp1y = p1[1] + tangent1[1] / 3.0;
        let cp2x = p2[0] - tangent2[0] / 3.0;
        let cp2y = p2[1] - tangent2[1] / 3.0;
        point_sets.push(curve(
            [p1[0], p1[1]],
            [cp1x, cp1y],
            [cp2x, cp2y],
            [p2[0], p2[1]],
        ));
    }
    Some(point_sets)
}

/// `curveOffsetPoints` (`curve.ts`): `steps + 1` points offset from the
/// curve along its normal (`steps` defaults to 50).
pub fn curve_offset_points(c: &Curve, offset: f64, steps: u32) -> Vec<Point> {
    let mut offset_points = Vec::with_capacity(steps as usize + 1);
    for i in 0..=steps {
        let t = i as f64 / steps as f64;
        let point = bezier_equation(c, t);
        let tangent = vector_normalize(curve_tangent(c, t));
        let normal = vector_normal(tangent);
        offset_points.push(point_from_vector(vector_scale(normal, offset), point));
    }
    offset_points
}

/// `LegendreGaussN24TValues` (`math/src/constants.ts`).
#[allow(clippy::excessive_precision)]
const LEGENDRE_GAUSS_N24_T_VALUES: [f64; 24] = [
    -0.0640568928626056260850430826247450385909,
    0.0640568928626056260850430826247450385909,
    -0.1911188674736163091586398207570696318404,
    0.1911188674736163091586398207570696318404,
    -0.3150426796961633743867932913198102407864,
    0.3150426796961633743867932913198102407864,
    -0.4337935076260451384870842319133497124524,
    0.4337935076260451384870842319133497124524,
    -0.5454214713888395356583756172183723700107,
    0.5454214713888395356583756172183723700107,
    -0.6480936519369755692524957869107476266696,
    0.6480936519369755692524957869107476266696,
    -0.7401241915785543642438281030999784255232,
    0.7401241915785543642438281030999784255232,
    -0.8200019859739029219539498726697452080761,
    0.8200019859739029219539498726697452080761,
    -0.8864155270044010342131543419821967550873,
    0.8864155270044010342131543419821967550873,
    -0.9382745520027327585236490017087214496548,
    0.9382745520027327585236490017087214496548,
    -0.9747285559713094981983919930081690617411,
    0.9747285559713094981983919930081690617411,
    -0.9951872199970213601799974097007368118745,
    0.9951872199970213601799974097007368118745,
];

/// `LegendreGaussN24CValues` (`math/src/constants.ts`).
#[allow(clippy::excessive_precision)]
const LEGENDRE_GAUSS_N24_C_VALUES: [f64; 24] = [
    0.1279381953467521569740561652246953718517,
    0.1279381953467521569740561652246953718517,
    0.1258374563468282961213753825111836887264,
    0.1258374563468282961213753825111836887264,
    0.121670472927803391204463153476262425607,
    0.121670472927803391204463153476262425607,
    0.1155056680537256013533444839067835598622,
    0.1155056680537256013533444839067835598622,
    0.1074442701159656347825773424466062227946,
    0.1074442701159656347825773424466062227946,
    0.0976186521041138882698806644642471544279,
    0.0976186521041138882698806644642471544279,
    0.086190161531953275917185202983742667185,
    0.086190161531953275917185202983742667185,
    0.0733464814110803057340336152531165181193,
    0.0733464814110803057340336152531165181193,
    0.0592985849154367807463677585001085845412,
    0.0592985849154367807463677585001085845412,
    0.0442774388174198061686027482113382288593,
    0.0442774388174198061686027482113382288593,
    0.0285313886289336631813078159518782864491,
    0.0285313886289336631813078159518782864491,
    0.0123412297999871995468056670700372915759,
    0.0123412297999871995468056670700372915759,
];

/// `curveLength` (`curve.ts`): arc length by Legendre-Gauss quadrature.
pub fn curve_length(c: &Curve) -> f64 {
    let z2 = 0.5;
    let mut sum = 0.0;
    for i in 0..24 {
        let t = z2 * LEGENDRE_GAUSS_N24_T_VALUES[i] + z2;
        let d = curve_tangent(c, t);
        let magnitude = (d[0] * d[0] + d[1] * d[1]).sqrt();
        sum += LEGENDRE_GAUSS_N24_C_VALUES[i] * magnitude;
    }
    z2 * sum
}

/// `curveLengthAtParameter` (`curve.ts`): arc length from 0 to `t`.
pub fn curve_length_at_parameter(c: &Curve, t: f64) -> f64 {
    if t <= 0.0 {
        return 0.0;
    }
    if t >= 1.0 {
        return curve_length(c);
    }
    let z1 = t / 2.0;
    let z2 = t / 2.0;
    let mut sum = 0.0;
    for i in 0..24 {
        let parameter = z1 * LEGENDRE_GAUSS_N24_T_VALUES[i] + z2;
        let d = curve_tangent(c, parameter);
        let magnitude = (d[0] * d[0] + d[1] * d[1]).sqrt();
        sum += LEGENDRE_GAUSS_N24_C_VALUES[i] * magnitude;
    }
    z1 * sum
}

/// `curvePointAtLength` (`curve.ts`): the point at `percent` of the arc
/// length; `total_length` defaults to [`curve_length`].
pub fn curve_point_at_length(c: &Curve, percent: f64, total_length: Option<f64>) -> Point {
    let total_length = total_length.unwrap_or_else(|| curve_length(c));
    if percent <= 0.0 {
        return bezier_equation(c, 0.0);
    }
    if percent >= 1.0 {
        return bezier_equation(c, 1.0);
    }

    let target_length = total_length * percent;
    let mut t_min = 0.0;
    let mut t_max = 1.0;
    let mut t = percent;
    let tolerance = total_length * 0.0001;
    let max_iterations = 20;

    for _ in 0..max_iterations {
        let current_length = curve_length_at_parameter(c, t);
        let error = (current_length - target_length).abs();
        if error < tolerance {
            break;
        }
        if current_length < target_length {
            t_min = t;
        } else {
            t_max = t;
        }
        t = (t_min + t_max) / 2.0;
    }

    bezier_equation(c, t)
}
