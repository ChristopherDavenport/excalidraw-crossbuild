//! Freedraw stroke geometry of `packages/element/src/shape.ts`: the stroke
//! outline (`getFreedrawOutlinePoints`, drawn with [`perfect_freehand`] or,
//! for constant-width strokes, [`laser_pointer`]), its reach past the
//! centerline (`getFreedrawMaxStrokeRadius`), the fill contour of a closed
//! stroke (`getFreedrawFillPolygon`) and the collision outline (the
//! freedraw branch of `generateLinearCollisionShape`).
//!
//! Upstream caches the fill polygon per element version; we compute on
//! demand.

use super::bounds::element_center_point;
use super::laser_pointer::{LaserPointer, SizeMappingDetails};
use super::math::{point_rotate_rads, polygon_from_points, Point};
use super::perfect_freehand::{get_stroke, InputPoint, StrokeOptions};
use super::type_checks::ElementsMap;
use crate::model::{Element, ElementData, FreedrawData, StrokeVariability};
use crate::rough::points_on_curve::{points_on_bezier_curves, simplify};
use crate::rough::{jsmath, Op, Options, RoughGenerator};

/// `DEFAULT_STROKE_STREAMLINE` (`common/src/constants.ts`).
pub const DEFAULT_STROKE_STREAMLINE: f64 = 0.5;

/// `VARIABLE_WIDTH_FREEDRAW` (`shape.ts`).
mod variable_width {
    /// Stroke size relative to `strokeWidth` for pressure-sensitive strokes.
    pub const SIZE_FACTOR: f64 = 4.25;
    pub const THINNING: f64 = 0.6;
    pub const SMOOTHING: f64 = 0.5;
}

/// `CONSTANT_WIDTH_FREEDRAW` (`shape.ts`).
mod constant_width {
    /// Stroke size relative to `strokeWidth` for uniform (laser) strokes.
    pub const SIZE_FACTOR: f64 = 1.4;
    /// Max deviation (px) when dropping vertices of the dense laser outline
    /// for collision.
    pub const COLLISION_SIMPLIFY_TOLERANCE: f64 = 0.2;
}

fn freedraw(element: &Element) -> Option<&FreedrawData> {
    match &element.data {
        ElementData::Freedraw(f) => Some(f),
        _ => None,
    }
}

/// `element.strokeOptions?.variability === "constant"`.
fn is_constant_width(f: &FreedrawData) -> bool {
    f.stroke_options
        .as_option()
        .is_some_and(|o| o.variability == StrokeVariability::Constant)
}

/// `getFreedrawStreamline(element)` (`shape.ts`).
fn get_freedraw_streamline(f: &FreedrawData) -> f64 {
    f.stroke_options
        .as_option()
        .map_or(DEFAULT_STROKE_STREAMLINE, |o| o.streamline)
}

/// `getVariableWidthFreedrawOutline(element)` (`shape.ts`).
fn get_variable_width_freedraw_outline(element: &Element, f: &FreedrawData) -> Vec<Point> {
    // If input points are empty (should they ever be?) return a dot
    let input_points: Vec<InputPoint> = if f.simulate_pressure {
        // no pressure (`undefined`)
        f.points.iter().map(|&[x, y]| [x, y, f64::NAN]).collect()
    } else if !f.points.is_empty() {
        f.points
            .iter()
            .enumerate()
            .map(|(i, &[x, y])| [x, y, f.pressures.get(i).copied().unwrap_or(f64::NAN)])
            .collect()
    } else {
        vec![[0.0, 0.0, 0.5]]
    };

    get_stroke(
        &input_points,
        &StrokeOptions {
            simulate_pressure: f.simulate_pressure,
            size: element.stroke_width * variable_width::SIZE_FACTOR,
            thinning: variable_width::THINNING,
            smoothing: variable_width::SMOOTHING,
            streamline: get_freedraw_streamline(f),
            // https://easings.net/#easeOutSine
            easing: Some(|t| jsmath::sin((t * std::f64::consts::PI) / 2.0)),
            last: true,
            ..StrokeOptions::default()
        },
    )
}

/// `getConstantWidthFreedrawOutline(element)` (`shape.ts`).
fn get_constant_width_freedraw_outline(element: &Element, f: &FreedrawData) -> Vec<Point> {
    // `createLaserPointer(element)`
    let mut laser_pointer = LaserPointer::new(
        element.stroke_width * constant_width::SIZE_FACTOR,
        get_freedraw_streamline(f),
        |details: SizeMappingDetails| jsmath::max(0.1, details.pressure),
    );
    for &[x, y] in &f.points {
        laser_pointer.add_point([x, y, 1.0]);
    }
    laser_pointer
        .get_stroke_outline()
        .into_iter()
        .map(|[x, y, _]| [x, y])
        .collect()
}

/// `getFreedrawOutlinePoints(element)` (`shape.ts`): the stroke outline in
/// element-local, unrotated coordinates. Empty for non-freedraw elements.
pub fn get_freedraw_outline_points(element: &Element) -> Vec<Point> {
    let Some(f) = freedraw(element) else {
        return Vec::new();
    };
    // Unknown/absent variability falls back to the original variable rendering.
    if is_constant_width(f) {
        get_constant_width_freedraw_outline(element, f)
    } else {
        get_variable_width_freedraw_outline(element, f)
    }
}

/// `getFreedrawMaxStrokeRadius(element)` (`shape.ts`): an upper bound on how
/// far the ink reaches past the centerline points.
pub fn get_freedraw_max_stroke_radius(element: &Element) -> f64 {
    match freedraw(element) {
        Some(f) if is_constant_width(f) => element.stroke_width * constant_width::SIZE_FACTOR,
        _ => element.stroke_width * variable_width::SIZE_FACTOR + 3.0,
    }
}

/// `getFreedrawFillPolygon(element)` (`shape.ts`): the flattened fill
/// contour of a freedraw loop in local, unrotated coordinates, following the
/// rendered fill (the simplified centerline as a smooth curve) rather than
/// the stroke outline.
pub fn get_freedraw_fill_polygon(element: &Element) -> Vec<Point> {
    let points = element.points().unwrap_or(&[]);
    // `getFreedrawFillCurvePoints`
    let fill_curve_points = simplify(points, 0.75);

    // Same curve as the rendered fill, without roughness jitter.
    let drawable = RoughGenerator::new().curve(
        &fill_curve_points,
        Some(&Options {
            roughness: Some(0.0),
            disable_multi_stroke: Some(true),
            ..Options::default()
        }),
    );
    let mut bezier_points: Vec<Point> = Vec::new();
    // A single curve pass consists of a move followed by cubic control points.
    if let Some(set) = drawable.sets.first() {
        for op in &set.ops {
            let data = op.data();
            for pair in data.chunks(2) {
                if let [x, y] = *pair {
                    bezier_points.push([x, y]);
                }
            }
        }
    }

    // Omit the optional distance argument to avoid simplifying the boundary again.
    polygon_from_points(&points_on_bezier_curves(&bezier_points, 0.5, None))
}

/// The freedraw branch of `generateLinearCollisionShape(element,
/// elementsMap)` (`shape.ts`): the closed stroke outline as `move`/`lineTo`
/// ops, **rotated**, relative to the element's `x`/`y`.
pub fn generate_freedraw_collision_shape(
    element: &Element,
    elements_map: ElementsMap<'_>,
) -> Vec<Op> {
    let Some(f) = freedraw(element) else {
        return Vec::new();
    };
    let center = element_center_point(element, elements_map, 0.0, 0.0);
    let outline_points = get_freedraw_outline_points(element);
    if outline_points.len() < 2 {
        return Vec::new();
    }

    let collision_outline = if is_constant_width(f) {
        simplify(
            &outline_points,
            constant_width::COLLISION_SIMPLIFY_TOLERANCE,
        )
    } else {
        outline_points
    };
    if collision_outline.len() < 2 {
        return Vec::new();
    }

    // Close the outline polygon so its boundary never has a gap at the seam.
    let mut closed_outline = collision_outline;
    let [first_x, first_y] = closed_outline[0];
    let [last_x, last_y] = closed_outline[closed_outline.len() - 1];
    if !(first_x == last_x && first_y == last_y) {
        closed_outline.push(closed_outline[0]);
    }

    let (x, y, angle) = (element.x, element.y, element.angle);
    closed_outline
        .into_iter()
        .enumerate()
        .map(|(idx, point)| {
            let p = point_rotate_rads([x + point[0], y + point[1]], center, angle);
            let local = [p[0] - x, p[1] - y];
            if idx == 0 {
                Op::Move(local)
            } else {
                Op::LineTo(local)
            }
        })
        .collect()
}
