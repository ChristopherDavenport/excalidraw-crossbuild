//! Port of `@excalidraw/laser-pointer` (`packages/laser-pointer/src`): the
//! constant-width stroke outline upstream draws (and hit-tests) freedraw
//! elements with `strokeOptions.variability === "constant"`.
//!
//! Only what `shape.ts` uses is ported: `simplify: 0` (so
//! `douglasPeucker` never runs) and `keepHead: false`. `Math.*` goes
//! through [`jsmath`].
//!
//! tests/freehand.rs checks it bit for bit against the JS package.

use crate::rough::jsmath;

/// `Point` (`math.ts`): `[x, y, r]`.
pub type LaserPoint = [f64; 3];

use std::f64::consts::PI;

fn add(a: LaserPoint, b: LaserPoint) -> LaserPoint {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn sub(a: LaserPoint, b: LaserPoint) -> LaserPoint {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn smul(a: LaserPoint, s: f64) -> LaserPoint {
    [a[0] * s, a[1] * s, a[2] * s]
}
fn sq(x: f64) -> f64 {
    jsmath::pow(x, 2.0)
}
fn norm(a: LaserPoint) -> LaserPoint {
    let [x, y, r] = a;
    [x / (sq(x) + sq(y)).sqrt(), y / (sq(x) + sq(y)).sqrt(), r]
}
fn rot(a: LaserPoint, rad: f64) -> LaserPoint {
    let [x, y, r] = a;
    [
        jsmath::cos(rad) * x - jsmath::sin(rad) * y,
        jsmath::sin(rad) * x + jsmath::cos(rad) * y,
        r,
    ]
}
fn plerp(a: LaserPoint, b: LaserPoint, t: f64) -> LaserPoint {
    add(a, smul(sub(b, a), t))
}
fn angle(p: LaserPoint, p1: LaserPoint, p2: LaserPoint) -> f64 {
    jsmath::atan2(p2[1] - p[1], p2[0] - p[0]) - jsmath::atan2(p1[1] - p[1], p1[0] - p[0])
}
fn norm_angle(a: f64) -> f64 {
    jsmath::atan2(jsmath::sin(a), jsmath::cos(a))
}
fn mag(a: LaserPoint) -> f64 {
    (sq(a[0]) + sq(a[1])).sqrt()
}
fn dist(a: LaserPoint, b: LaserPoint) -> f64 {
    (sq(b[0] - a[0]) + sq(b[1] - a[1])).sqrt()
}
fn run_length(ps: &[LaserPoint]) -> f64 {
    if ps.len() < 2 {
        return 0.0;
    }
    let mut len = 0.0;
    for i in 1..ps.len() {
        len += dist(ps[i - 1], ps[i]);
    }
    len += dist(ps[ps.len() - 2], ps[ps.len() - 1]);
    len
}

/// `LaserPointer.constants.cornerDetectionMaxAngle`.
const CORNER_DETECTION_MAX_ANGLE: f64 = 75.0;
/// `LaserPointer.constants.maxTailLength`.
const MAX_TAIL_LENGTH: f64 = 50.0;

/// `LaserPointer.constants.cornerDetectionVariance`.
fn corner_detection_variance(s: f64) -> f64 {
    if s > 35.0 {
        0.5
    } else {
        1.0
    }
}

/// `SizeMappingDetails` (`state.ts`).
#[derive(Clone, Copy, Debug)]
pub struct SizeMappingDetails {
    pub pressure: f64,
    pub running_length: f64,
    pub current_index: usize,
    pub total_length: usize,
}

/// `LaserPointer` (`state.ts`) with `simplify: 0` and `keepHead: false`.
pub struct LaserPointer {
    size: f64,
    streamline: f64,
    size_mapping: fn(SizeMappingDetails) -> f64,
    original_points: Vec<LaserPoint>,
    stable_points: Vec<LaserPoint>,
    tail_points: Vec<LaserPoint>,
    is_fresh: bool,
}

impl LaserPointer {
    /// `new LaserPointer({size, streamline, simplify: 0, sizeMapping})`.
    pub fn new(size: f64, streamline: f64, size_mapping: fn(SizeMappingDetails) -> f64) -> Self {
        Self {
            size,
            streamline,
            size_mapping,
            original_points: Vec::new(),
            stable_points: Vec::new(),
            tail_points: Vec::new(),
            is_fresh: true,
        }
    }

    fn last_point(&self) -> LaserPoint {
        *self
            .tail_points
            .last()
            .or(self.stable_points.last())
            .expect("a point was added")
    }

    /// `addPoint(point)`.
    pub fn add_point(&mut self, mut point: LaserPoint) {
        if let Some(last) = self.original_points.last() {
            if last[0] == point[0] && last[1] == point[1] {
                return;
            }
        }
        self.original_points.push(point);
        if self.is_fresh {
            self.is_fresh = false;
            self.stable_points.push(point);
            return;
        }
        if self.streamline > 0.0 {
            point = plerp(self.last_point(), point, 1.0 - self.streamline);
        }
        self.tail_points.push(point);
        if run_length(&self.tail_points) > MAX_TAIL_LENGTH {
            self.stabilize_tail();
        }
    }

    /// `close()`.
    pub fn close(&mut self) {
        self.stabilize_tail();
    }

    /// `stabilizeTail()` (no simplification).
    fn stabilize_tail(&mut self) {
        let tail = std::mem::take(&mut self.tail_points);
        self.stable_points.extend(tail);
    }

    fn get_size(
        &self,
        pressure: f64,
        index: usize,
        total_length: usize,
        running_length: f64,
    ) -> f64 {
        self.size
            * (self.size_mapping)(SizeMappingDetails {
                pressure,
                running_length,
                current_index: index,
                total_length,
            })
    }

    /// `getStrokeOutline()` (no size override).
    pub fn get_stroke_outline(&self) -> Vec<LaserPoint> {
        if self.is_fresh {
            return Vec::new();
        }
        let points: Vec<LaserPoint> = self
            .stable_points
            .iter()
            .chain(&self.tail_points)
            .copied()
            .collect();
        let len = points.len();
        if len == 0 {
            return Vec::new();
        }

        if len == 1 {
            let c = points[0];
            let size = self.get_size(c[2], 0, len, 0.0);
            if size < 0.5 {
                return Vec::new();
            }
            let mut ps = Vec::new();
            let mut theta = 0.0;
            while theta <= PI * 2.0 {
                ps.push(add(c, smul(rot([1.0, 0.0, 0.0], theta), size)));
                theta += PI / 16.0;
            }
            ps.push(add(
                c,
                smul([1.0, 0.0, 0.0], self.get_size(c[2], 0, len, 0.0)),
            ));
            return ps;
        }

        if len == 2 {
            let c = points[0];
            let n = points[1];
            let c_size = self.get_size(c[2], 0, len, 0.0);
            let n_size = self.get_size(n[2], 0, len, 0.0);
            if c_size < 0.5 || n_size < 0.5 {
                return Vec::new();
            }
            let mut ps = Vec::new();
            let p_angle = angle(c, [c[0], c[1] - 100.0, c[2]], n);
            let mut theta = p_angle;
            while theta <= PI + p_angle {
                ps.push(add(c, smul(rot([1.0, 0.0, 0.0], theta), c_size)));
                theta += PI / 16.0;
            }
            let mut theta = PI + p_angle;
            while theta <= PI * 2.0 + p_angle {
                ps.push(add(n, smul(rot([1.0, 0.0, 0.0], theta), n_size)));
                theta += PI / 16.0;
            }
            ps.push(ps[0]);
            return ps;
        }

        let mut forward_points: Vec<LaserPoint> = Vec::new();
        let mut backward_points: Vec<LaserPoint> = Vec::new();
        let mut speed;
        let mut prev_speed = 0.0;
        let mut visible_start_index = 0;
        let mut running_length = 0.0;

        for i in 1..len - 1 {
            let p = points[i - 1];
            let c = points[i];
            let n = points[i + 1];
            let pressure = c[2];

            let d = dist(p, c);
            running_length += d;
            speed = prev_speed + (d - prev_speed) * 0.2;

            let c_size = self.get_size(pressure, i, len, running_length);
            if c_size == 0.0 {
                visible_start_index = i + 1;
                continue;
            }

            let dir_pc = norm(sub(p, c));
            let dir_nc = norm(sub(n, c));
            let p1dir_pc = rot(dir_pc, PI / 2.0);
            let p2dir_pc = rot(dir_pc, -PI / 2.0);
            let p1dir_nc = rot(dir_nc, PI / 2.0);
            let p2dir_nc = rot(dir_nc, -PI / 2.0);

            let p1_pc = add(c, smul(p1dir_pc, c_size));
            let p2_pc = add(c, smul(p2dir_pc, c_size));
            let p1_nc = add(c, smul(p1dir_nc, c_size));
            let p2_nc = add(c, smul(p2dir_nc, c_size));

            let ftdir = add(p1dir_pc, p2dir_nc);
            let btdir = add(p2dir_pc, p1dir_nc);

            let pa_pc = add(
                c,
                smul(
                    if mag(ftdir) == 0.0 {
                        dir_pc
                    } else {
                        norm(ftdir)
                    },
                    c_size,
                ),
            );
            let pa_nc = add(
                c,
                smul(
                    if mag(btdir) == 0.0 {
                        dir_nc
                    } else {
                        norm(btdir)
                    },
                    c_size,
                ),
            );

            let c_angle = norm_angle(angle(c, p, n));
            let d_angle =
                (CORNER_DETECTION_MAX_ANGLE / 180.0) * PI * corner_detection_variance(speed);

            if c_angle.abs() < d_angle {
                let t_angle = norm_angle(PI - c_angle).abs(); // turn angle
                if t_angle == 0.0 {
                    continue;
                }
                if c_angle < 0.0 {
                    backward_points.push(p2_pc);
                    backward_points.push(pa_nc);
                    let mut theta = 0.0;
                    while theta <= t_angle {
                        forward_points.push(add(c, rot(smul(p1dir_pc, c_size), theta)));
                        theta += t_angle / 4.0;
                    }
                    let mut theta = t_angle;
                    while theta >= 0.0 {
                        backward_points.push(add(c, rot(smul(p1dir_pc, c_size), theta)));
                        theta -= t_angle / 4.0;
                    }
                    backward_points.push(pa_nc);
                    backward_points.push(p1_nc);
                } else {
                    forward_points.push(p1_pc);
                    forward_points.push(pa_pc);
                    let mut theta = 0.0;
                    while theta <= t_angle {
                        backward_points.push(add(c, rot(smul(p1dir_pc, -c_size), -theta)));
                        theta += t_angle / 4.0;
                    }
                    let mut theta = t_angle;
                    while theta >= 0.0 {
                        forward_points.push(add(c, rot(smul(p1dir_pc, -c_size), -theta)));
                        theta -= t_angle / 4.0;
                    }
                    forward_points.push(pa_pc);
                    forward_points.push(p2_nc);
                }
            } else {
                forward_points.push(pa_pc);
                backward_points.push(pa_nc);
            }

            prev_speed = speed;
        }

        if visible_start_index >= len - 2 {
            // `keepHead` is false
            return Vec::new();
        }

        let first = points[visible_start_index];
        let second = points[visible_start_index + 1];
        let penultimate = points[len - 2];
        let ultimate = points[len - 1];

        let dir_fs = norm(sub(second, first));
        let dir_pu = norm(sub(penultimate, ultimate));

        let ppdir_fs = rot(dir_fs, -PI / 2.0);
        let ppdir_pu = rot(dir_pu, PI / 2.0);

        let start_cap_size = self.get_size(first[2], 0, len, 0.0);
        let mut start_cap: Vec<LaserPoint> = Vec::new();

        let end_cap_size = self.get_size(penultimate[2], len - 2, len, running_length);
        let mut end_cap: Vec<LaserPoint> = Vec::new();

        if start_cap_size > 0.1 {
            let mut theta = 0.0;
            while theta <= PI {
                start_cap.insert(0, add(first, rot(smul(ppdir_fs, start_cap_size), -theta)));
                theta += PI / 16.0;
            }
            start_cap.insert(0, add(first, smul(ppdir_fs, -start_cap_size)));
        } else {
            start_cap.push(first);
        }

        let mut theta = 0.0;
        while theta <= PI * 3.0 {
            end_cap.push(add(ultimate, rot(smul(ppdir_pu, -end_cap_size), -theta)));
            theta += PI / 16.0;
        }

        end_cap.reverse();
        backward_points.reverse();
        let mut stroke_outline: Vec<LaserPoint> = start_cap.clone();
        stroke_outline.extend(forward_points);
        stroke_outline.extend(end_cap);
        stroke_outline.extend(backward_points);
        if let Some(&first) = start_cap.first() {
            stroke_outline.push(first);
        }
        stroke_outline
    }
}
