//! Port of `pathData/normalize.ts`: reduce a path to M, L, C and Z.
//!
//! Ported from path-data-parser@0.1.0 (src/normalize.ts): https://github.com/pshihn/path-data-parser
//! MIT License, Copyright (c) 2020 Preet Shihn. See LICENSE.

use std::f64::consts::PI;

use super::Segment;
use crate::rough::jsmath;

/// `normalize` in `normalize.ts`. Takes absolute segments.
pub fn normalize(segments: &[Segment]) -> Vec<Segment> {
    let mut out = Vec::with_capacity(segments.len());
    let mut last_type = ' ';
    let mut cx = 0.0;
    let mut cy = 0.0;
    let mut subx = 0.0;
    let mut suby = 0.0;
    let mut lcx = 0.0;
    let mut lcy = 0.0;

    for Segment { key, data } in segments {
        match key {
            'M' => {
                out.push(Segment {
                    key: 'M',
                    data: data.clone(),
                });
                cx = data[0];
                cy = data[1];
                subx = data[0];
                suby = data[1];
            }
            'C' => {
                out.push(Segment {
                    key: 'C',
                    data: data.clone(),
                });
                cx = data[4];
                cy = data[5];
                lcx = data[2];
                lcy = data[3];
            }
            'L' => {
                out.push(Segment {
                    key: 'L',
                    data: data.clone(),
                });
                cx = data[0];
                cy = data[1];
            }
            'H' => {
                cx = data[0];
                out.push(Segment {
                    key: 'L',
                    data: vec![cx, cy],
                });
            }
            'V' => {
                cy = data[0];
                out.push(Segment {
                    key: 'L',
                    data: vec![cx, cy],
                });
            }
            'S' => {
                let (cx1, cy1) = if last_type == 'C' || last_type == 'S' {
                    (cx + (cx - lcx), cy + (cy - lcy))
                } else {
                    (cx, cy)
                };
                let mut d = vec![cx1, cy1];
                d.extend_from_slice(data);
                out.push(Segment { key: 'C', data: d });
                lcx = data[0];
                lcy = data[1];
                cx = data[2];
                cy = data[3];
            }
            'T' => {
                let (x, y) = (data[0], data[1]);
                let (x1, y1) = if last_type == 'Q' || last_type == 'T' {
                    (cx + (cx - lcx), cy + (cy - lcy))
                } else {
                    (cx, cy)
                };
                let cx1 = cx + (2.0 * (x1 - cx)) / 3.0;
                let cy1 = cy + (2.0 * (y1 - cy)) / 3.0;
                let cx2 = x + (2.0 * (x1 - x)) / 3.0;
                let cy2 = y + (2.0 * (y1 - y)) / 3.0;
                out.push(Segment {
                    key: 'C',
                    data: vec![cx1, cy1, cx2, cy2, x, y],
                });
                lcx = x1;
                lcy = y1;
                cx = x;
                cy = y;
            }
            'Q' => {
                let (x1, y1, x, y) = (data[0], data[1], data[2], data[3]);
                let cx1 = cx + (2.0 * (x1 - cx)) / 3.0;
                let cy1 = cy + (2.0 * (y1 - cy)) / 3.0;
                let cx2 = x + (2.0 * (x1 - x)) / 3.0;
                let cy2 = y + (2.0 * (y1 - y)) / 3.0;
                out.push(Segment {
                    key: 'C',
                    data: vec![cx1, cy1, cx2, cy2, x, y],
                });
                lcx = x1;
                lcy = y1;
                cx = x;
                cy = y;
            }
            'A' => {
                let r1 = data[0].abs();
                let r2 = data[1].abs();
                let angle = data[2];
                let large_arc_flag = data[3];
                let sweep_flag = data[4];
                let x = data[5];
                let y = data[6];
                if r1 == 0.0 || r2 == 0.0 {
                    out.push(Segment {
                        key: 'C',
                        data: vec![cx, cy, x, y, x, y],
                    });
                    cx = x;
                    cy = y;
                } else if cx != x || cy != y {
                    let curves = arc_to_cubic_curves(
                        cx,
                        cy,
                        x,
                        y,
                        r1,
                        r2,
                        angle,
                        large_arc_flag,
                        sweep_flag,
                        None,
                    );
                    for curve in curves {
                        out.push(Segment {
                            key: 'C',
                            data: curve,
                        });
                    }
                    cx = x;
                    cy = y;
                }
            }
            'Z' => {
                out.push(Segment {
                    key: 'Z',
                    data: Vec::new(),
                });
                cx = subx;
                cy = suby;
            }
            _ => {}
        }
        last_type = *key;
    }
    out
}

fn deg_to_rad(degrees: f64) -> f64 {
    (PI * degrees) / 180.0
}

fn rotate(x: f64, y: f64, angle_rad: f64) -> (f64, f64) {
    let xx = x * jsmath::cos(angle_rad) - y * jsmath::sin(angle_rad);
    let yy = x * jsmath::sin(angle_rad) + y * jsmath::cos(angle_rad);
    (xx, yy)
}

fn truthy(x: f64) -> bool {
    x != 0.0 && !x.is_nan()
}

/// `arcToCubicCurves` in `normalize.ts`. With `recursive` it returns the
/// flat list of control points (`[m2, m3, m4, ...]`, two numbers each);
/// otherwise rotated curves of six numbers.
#[allow(clippy::too_many_arguments)]
fn arc_to_cubic_curves(
    mut x1: f64,
    mut y1: f64,
    mut x2: f64,
    mut y2: f64,
    mut r1: f64,
    mut r2: f64,
    angle: f64,
    large_arc_flag: f64,
    sweep_flag: f64,
    recursive: Option<[f64; 4]>,
) -> Vec<Vec<f64>> {
    let angle_rad = deg_to_rad(angle);
    let mut params: Vec<Vec<f64>> = Vec::new();

    let (mut f1, mut f2, cx, cy);
    if let Some([rf1, rf2, rcx, rcy]) = recursive {
        f1 = rf1;
        f2 = rf2;
        cx = rcx;
        cy = rcy;
    } else {
        (x1, y1) = rotate(x1, y1, -angle_rad);
        (x2, y2) = rotate(x2, y2, -angle_rad);

        let x = (x1 - x2) / 2.0;
        let y = (y1 - y2) / 2.0;
        let mut h = (x * x) / (r1 * r1) + (y * y) / (r2 * r2);
        if h > 1.0 {
            h = h.sqrt();
            r1 *= h;
            r2 *= h;
        }

        let sign = if large_arc_flag == sweep_flag {
            -1.0
        } else {
            1.0
        };

        let r1_pow = r1 * r1;
        let r2_pow = r2 * r2;

        let left = r1_pow * r2_pow - r1_pow * y * y - r2_pow * x * x;
        let right = r1_pow * y * y + r2_pow * x * x;

        let k = sign * (left / right).abs().sqrt();

        cx = (k * r1 * y) / r2 + (x1 + x2) / 2.0;
        cy = (k * -r2 * x) / r1 + (y1 + y2) / 2.0;

        f1 = jsmath::asin(jsmath::to_fixed_number((y1 - cy) / r2, 9));
        f2 = jsmath::asin(jsmath::to_fixed_number((y2 - cy) / r2, 9));

        if x1 < cx {
            f1 = PI - f1;
        }
        if x2 < cx {
            f2 = PI - f2;
        }

        // `Math.PI * 2 + f1` (float addition commutes exactly)
        if f1 < 0.0 {
            f1 += PI * 2.0;
        }
        if f2 < 0.0 {
            f2 += PI * 2.0;
        }

        if truthy(sweep_flag) && f1 > f2 {
            f1 -= PI * 2.0;
        }
        if !truthy(sweep_flag) && f2 > f1 {
            f2 -= PI * 2.0;
        }
    }

    let mut df = f2 - f1;

    if df.abs() > (PI * 120.0) / 180.0 {
        let f2old = f2;
        let x2old = x2;
        let y2old = y2;

        if truthy(sweep_flag) && f2 > f1 {
            f2 = f1 + ((PI * 120.0) / 180.0) * 1.0;
        } else {
            // `* -1` upstream: an exact negation
            f2 = f1 + -((PI * 120.0) / 180.0);
        }

        x2 = cx + r1 * jsmath::cos(f2);
        y2 = cy + r2 * jsmath::sin(f2);
        params = arc_to_cubic_curves(
            x2,
            y2,
            x2old,
            y2old,
            r1,
            r2,
            angle,
            0.0,
            sweep_flag,
            Some([f2, f2old, cx, cy]),
        );
    }

    df = f2 - f1;

    let c1 = jsmath::cos(f1);
    let s1 = jsmath::sin(f1);
    let c2 = jsmath::cos(f2);
    let s2 = jsmath::sin(f2);
    let t = jsmath::tan(df / 4.0);
    let hx = (4.0 / 3.0) * r1 * t;
    let hy = (4.0 / 3.0) * r2 * t;

    let m1 = [x1, y1];
    let mut m2 = [x1 + hx * s1, y1 - hy * c1];
    let m3 = [x2 + hx * s2, y2 - hy * c2];
    let m4 = [x2, y2];

    m2[0] = 2.0 * m1[0] - m2[0];
    m2[1] = 2.0 * m1[1] - m2[1];

    let mut all = vec![m2.to_vec(), m3.to_vec(), m4.to_vec()];
    all.extend(params);
    if recursive.is_some() {
        return all;
    }
    let mut curves = Vec::new();
    let mut i = 0;
    while i + 2 < all.len() {
        let r1 = rotate(all[i][0], all[i][1], angle_rad);
        let r2 = rotate(all[i + 1][0], all[i + 1][1], angle_rad);
        let r3 = rotate(all[i + 2][0], all[i + 2][1], angle_rad);
        curves.push(vec![r1.0, r1.1, r2.0, r2.1, r3.0, r3.1]);
        i += 3;
    }
    curves
}
