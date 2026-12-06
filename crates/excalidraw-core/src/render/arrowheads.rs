//! Arrowhead geometry: `getArrowheadPoints` and its helpers from
//! `packages/element/src/bounds.ts`.

#![allow(clippy::excessive_precision)]

pub use crate::geometry::bounds::get_arrowhead_size;
use crate::geometry::math::{clamp, degrees_to_radians, point_distance, point_rotate_rads, Point};
use crate::geometry::shape::ELBOW_ARROW_CORNER_RADIUS;
use crate::model::{Arrowhead, Element};
use crate::rough::{get_curve_path_ops, jsmath, Drawable, Op};

/// `"start" | "end"`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArrowheadPosition {
    Start,
    End,
}

/// `CARDINALITY_ONE_OR_MANY_BAR_OFFSET` (`bounds.ts`).
pub const CARDINALITY_ONE_OR_MANY_BAR_OFFSET: f64 = -0.25;
/// `CARDINALITY_INNER_BAR_OFFSET` (`bounds.ts`).
pub const CARDINALITY_INNER_BAR_OFFSET: f64 = -0.5;
/// `CARDINALITY_ZERO_CIRCLE_OFFSET` (`bounds.ts`).
pub const CARDINALITY_ZERO_CIRCLE_OFFSET: f64 = 1.5;
/// `CARDINALITY_ZERO_CIRCLE_SCALE` (`bounds.ts`).
pub const CARDINALITY_ZERO_CIRCLE_SCALE: f64 = 0.8;

const ARROW_ARROWHEAD_ANGLE: f64 = 20.0;
const ARROW_ARROWHEAD_WIDEST_ANGLE: f64 = 30.0;
const ARROW_ARROWHEAD_WIDEST_SIZE: f64 = 10.0;

/// `getArrowheadAngle(arrowhead, size)` (`bounds.ts`), in degrees.
pub fn get_arrowhead_angle(arrowhead: &Arrowhead, size: Option<f64>) -> f64 {
    let size = size.unwrap_or_else(|| get_arrowhead_size(arrowhead));
    match arrowhead {
        Arrowhead::Bar => 90.0,
        Arrowhead::Arrow => {
            let full_size = get_arrowhead_size(arrowhead);
            let shrinkage = clamp(
                (full_size - size) / (full_size - ARROW_ARROWHEAD_WIDEST_SIZE),
                0.0,
                1.0,
            );
            ARROW_ARROWHEAD_ANGLE
                + (ARROW_ARROWHEAD_WIDEST_ANGLE - ARROW_ARROWHEAD_ANGLE) * shrinkage
        }
        _ => 25.0,
    }
}

struct ArrowheadCorner {
    length: f64,
    prev_length: f64,
    turn: f64,
}

/// `getArrowheadCorner(element, position)` (`bounds.ts`).
fn get_arrowhead_corner(
    element: &Element,
    points: &[Point],
    position: ArrowheadPosition,
) -> Option<ArrowheadCorner> {
    let n = points.len();
    let (tip, corner, prev) = match position {
        ArrowheadPosition::End => (
            n.checked_sub(1).map(|i| points[i]),
            n.checked_sub(2).map(|i| points[i]),
            n.checked_sub(3).map(|i| points[i]),
        ),
        ArrowheadPosition::Start => (
            points.first().copied(),
            points.get(1).copied(),
            points.get(2).copied(),
        ),
    };
    let (tip, corner, prev) = (tip?, corner?, prev?);

    let mut length = point_distance(tip, corner);
    let mut prev_length = point_distance(corner, prev);

    if length == 0.0 || prev_length == 0.0 {
        return None;
    }

    if element.is_elbow_arrow() {
        let rounding = jsmath::min(
            jsmath::min(ELBOW_ARROW_CORNER_RADIUS, length / 2.0),
            prev_length / 2.0,
        ) / 2.0;
        length -= rounding;
        prev_length -= rounding;
    }

    // vectorDot(vectorFromPoint(tip, corner), vectorFromPoint(corner, prev))
    let a = [tip[0] - corner[0], tip[1] - corner[1]];
    let b = [corner[0] - prev[0], corner[1] - prev[1]];
    let dot = a[0] * b[0] + a[1] * b[1];
    let turn = jsmath::acos(clamp(dot / (length * prev_length), -1.0, 1.0));

    Some(ArrowheadCorner {
        length,
        prev_length,
        turn,
    })
}

/// `getSidesClearSize(corner, sideAngle, clearance)` (`bounds.ts`).
fn get_sides_clear_size(corner: &ArrowheadCorner, side_angle: f64, clearance: f64) -> f64 {
    let angle = degrees_to_radians(side_angle);
    if corner.turn <= angle {
        return f64::INFINITY;
    }
    (corner.length * jsmath::sin(corner.turn) - clearance) / jsmath::sin(corner.turn - angle)
}

fn is_cardinality_arrowhead(arrowhead: &Arrowhead) -> bool {
    arrowhead.as_str().starts_with("cardinality_")
}

/// `getCardinalityMarkerScale(marker, corner, strokeWidth)` (`bounds.ts`).
fn get_cardinality_marker_scale(
    marker: &Arrowhead,
    corner: &ArrowheadCorner,
    stroke_width: f64,
) -> f64 {
    let length = corner.length;
    let turn = corner.turn;
    let bar = |offset: f64| {
        let angle = degrees_to_radians(get_arrowhead_angle(&Arrowhead::CardinalityOne, None));
        length
            / (get_arrowhead_size(&Arrowhead::CardinalityOne)
                * (offset + jsmath::cos(angle) + jsmath::sin(angle) * jsmath::tan(turn / 2.0)))
    };
    let crows_foot = || length / get_arrowhead_size(&Arrowhead::CardinalityMany);
    let circle = || {
        (length - ((stroke_width - 2.0) * CARDINALITY_ZERO_CIRCLE_SCALE) / 2.0 - stroke_width)
            / (get_arrowhead_size(&Arrowhead::CircleOutline)
                * (CARDINALITY_ZERO_CIRCLE_OFFSET + CARDINALITY_ZERO_CIRCLE_SCALE / 2.0))
    };
    let min = jsmath::min;
    match marker {
        Arrowhead::CardinalityOne => min(1.0, bar(0.0)),
        Arrowhead::CardinalityMany => min(1.0, crows_foot()),
        Arrowhead::CardinalityOneOrMany => min(
            min(1.0, crows_foot()),
            bar(CARDINALITY_ONE_OR_MANY_BAR_OFFSET),
        ),
        Arrowhead::CardinalityExactlyOne => {
            min(min(1.0, bar(CARDINALITY_INNER_BAR_OFFSET)), bar(0.0))
        }
        Arrowhead::CardinalityZeroOrOne => {
            min(min(1.0, circle()), bar(CARDINALITY_INNER_BAR_OFFSET))
        }
        Arrowhead::CardinalityZeroOrMany => min(min(1.0, crows_foot()), circle()),
        // `undefined` in JS; `getArrowheadSize(..) * undefined` is NaN
        _ => f64::NAN,
    }
}

/// `getArrowheadSizeBeyondLastSegment(element, position, arrowhead)`
/// (`bounds.ts`).
fn get_arrowhead_size_beyond_last_segment(
    element: &Element,
    points: &[Point],
    position: ArrowheadPosition,
    arrowhead: &Arrowhead,
) -> f64 {
    let Some(corner) = get_arrowhead_corner(element, points, position) else {
        return 0.0;
    };
    let max_size = (corner.length + corner.prev_length) / 2.0;
    let is_curved = element.roundness.is_some() && !element.is_elbow_arrow();
    let linear = element.linear();
    let marker = match position {
        ArrowheadPosition::Start => linear.and_then(|l| l.start_arrowhead.as_ref()),
        ArrowheadPosition::End => linear.and_then(|l| l.end_arrowhead.as_ref()),
    };

    if let Some(marker) = marker.filter(|m| is_cardinality_arrowhead(m)) {
        return if is_curved {
            0.0
        } else {
            get_arrowhead_size(arrowhead)
                * get_cardinality_marker_scale(marker, &corner, element.stroke_width)
        };
    }

    if matches!(arrowhead, Arrowhead::Circle | Arrowhead::CircleOutline) {
        return max_size;
    }

    if is_curved {
        return 0.0;
    }

    let min = jsmath::min;
    match arrowhead {
        Arrowhead::Bar => min(max_size, corner.length / jsmath::tan(corner.turn / 2.0)),
        Arrowhead::Diamond | Arrowhead::DiamondOutline => corner.length / 2.0,
        Arrowhead::Triangle | Arrowhead::TriangleOutline => min(
            max_size,
            get_sides_clear_size(&corner, get_arrowhead_angle(arrowhead, None), 0.0),
        ),
        Arrowhead::Arrow => {
            let legible_size = get_arrowhead_size(arrowhead) / 2.0;
            min(
                min(
                    min(legible_size, max_size),
                    get_sides_clear_size(
                        &corner,
                        get_arrowhead_angle(arrowhead, Some(legible_size)),
                        element.stroke_width,
                    ),
                ),
                get_sides_clear_size(
                    &corner,
                    get_arrowhead_angle(arrowhead, Some(0.0)),
                    element.stroke_width,
                ),
            )
        }
        _ => 0.0,
    }
}

/// `getArrowheadPoints(element, shape, position, arrowhead,
/// offsetMultiplier)` (`bounds.ts`): `[tx, ty, diameter]` for circles,
/// `[xs, ys, x3, y3, x4, y4]` for crow's feet, `[tx, ty, x3, y3, ox, oy,
/// x4, y4]` for diamonds, `[tx, ty, x3, y3, x4, y4]` otherwise. `None`
/// when the shape has no curve to place the arrowhead on.
pub fn get_arrowhead_points(
    element: &Element,
    shape: &[Drawable],
    position: ArrowheadPosition,
    arrowhead: &Arrowhead,
    offset_multiplier: f64,
) -> Option<Vec<f64>> {
    let first = shape.first()?;
    let ops = get_curve_path_ops(first);
    if ops.is_empty() {
        return None;
    }
    let points: Vec<Point> = element.points().map(<[Point]>::to_vec).unwrap_or_default();

    let index = match position {
        ArrowheadPosition::Start => 1,
        ArrowheadPosition::End => ops.len() - 1,
    };
    // DEVIATION: upstream throws (`invariant`) when the op is not a curve
    // or does not exist; we draw no arrowhead.
    let Op::BCurveTo(data) = ops.get(index)? else {
        return None;
    };

    let p3 = [data[4], data[5]];
    let p2 = [data[2], data[3]];
    let p1 = [data[0], data[1]];

    let p0 = match ops[index - 1] {
        Op::Move(p) => p,
        Op::BCurveTo(d) => [d[4], d[5]],
        Op::LineTo(_) => [0.0, 0.0],
    };

    let pow = jsmath::pow;
    let equation = |t: f64, idx: usize| {
        pow(1.0 - t, 3.0) * p3[idx]
            + 3.0 * t * pow(1.0 - t, 2.0) * p2[idx]
            + 3.0 * pow(t, 2.0) * (1.0 - t) * p1[idx]
            + p0[idx] * pow(t, 3.0)
    };

    let [x2, y2] = match position {
        ArrowheadPosition::Start => p0,
        ArrowheadPosition::End => p3,
    };
    let (x1, y1) = (equation(0.3, 0), equation(0.3, 1));

    let distance = jsmath::hypot(x2 - x1, y2 - y1);
    let nx = (x2 - x1) / distance;
    let ny = (y2 - y1) / distance;

    let size = get_arrowhead_size(arrowhead);

    let n = points.len();
    let length = {
        // DEVIATION: upstream reads `points[0]` of an empty array
        // (undefined) and throws; we use [0, 0]
        let [cx, cy] = match position {
            ArrowheadPosition::End => points.last().copied(),
            ArrowheadPosition::Start => points.first().copied(),
        }
        .unwrap_or([0.0, 0.0]);
        let [px, py] = if n > 1 {
            match position {
                ArrowheadPosition::End => points[n - 2],
                ArrowheadPosition::Start => points[1],
            }
        } else {
            [0.0, 0.0]
        };
        jsmath::hypot(cx - px, cy - py)
    };

    let length_multiplier = if matches!(arrowhead, Arrowhead::Diamond | Arrowhead::DiamondOutline) {
        0.25
    } else {
        0.5
    };
    let mut min_size = jsmath::min(size, length * length_multiplier);
    if min_size < size {
        min_size = jsmath::min(
            size,
            jsmath::max(
                min_size,
                get_arrowhead_size_beyond_last_segment(element, &points, position, arrowhead),
            ),
        );
    }
    let tx = x2 - nx * min_size * offset_multiplier;
    let ty = y2 - ny * min_size * offset_multiplier;
    let xs = tx - nx * min_size;
    let ys = ty - ny * min_size;

    if matches!(arrowhead, Arrowhead::Circle | Arrowhead::CircleOutline) {
        let diameter = jsmath::hypot(ys - ty, xs - tx) + element.stroke_width - 2.0;
        return Some(vec![tx, ty, diameter]);
    }

    let angle = get_arrowhead_angle(arrowhead, Some(min_size));

    if matches!(
        arrowhead,
        Arrowhead::CardinalityMany | Arrowhead::CardinalityOneOrMany
    ) {
        let [x3, y3] = point_rotate_rads([tx, ty], [xs, ys], degrees_to_radians(-angle));
        let [x4, y4] = point_rotate_rads([tx, ty], [xs, ys], degrees_to_radians(angle));
        return Some(vec![xs, ys, x3, y3, x4, y4]);
    }

    let [x3, y3] = point_rotate_rads([xs, ys], [tx, ty], (-angle * std::f64::consts::PI) / 180.0);
    let [x4, y4] = point_rotate_rads([xs, ys], [tx, ty], degrees_to_radians(angle));

    if matches!(arrowhead, Arrowhead::Diamond | Arrowhead::DiamondOutline) {
        let (ox, oy);
        match position {
            ArrowheadPosition::Start => {
                let [px, py] = if n > 1 { points[1] } else { [0.0, 0.0] };
                [ox, oy] = point_rotate_rads(
                    [tx + min_size * 2.0, ty],
                    [tx, ty],
                    jsmath::atan2(py - ty, px - tx),
                );
            }
            ArrowheadPosition::End => {
                let [px, py] = if n > 1 { points[n - 2] } else { [0.0, 0.0] };
                [ox, oy] = point_rotate_rads(
                    [tx - min_size * 2.0, ty],
                    [tx, ty],
                    jsmath::atan2(ty - py, tx - px),
                );
            }
        }
        return Some(vec![tx, ty, x3, y3, ox, oy, x4, y4]);
    }

    Some(vec![tx, ty, x3, y3, x4, y4])
}
