//! The geometric (rough) shapes of linear elements, from
//! `packages/element/src/shape.ts`.
//!
//! Upstream caches generated shapes per element object (`ShapeCache`) and
//! drops the cache entry when `width`, `height` or `points` change. We
//! generate on demand; the shape only depends on the element's own
//! properties, so the result is the same as long as upstream's cache isn't
//! stale (it isn't invalidated when e.g. `roughness` or `seed` changes
//! without a size change; we always regenerate).

use super::bounds::element_center_point;
use super::heading::heading_for_point_is_horizontal;
use super::math::{point_distance, point_rotate_rads, Point};
use super::type_checks::{is_elbow_arrow, ElementsMap};
use crate::model::Element;
use crate::rough::jsmath::number_to_string;
use crate::rough::{
    generate_linear_element_shape, generate_rough_options, Drawable, Op, Options, RoughGenerator,
};

/// `ELBOW_ARROW_CORNER_RADIUS` (`shape.ts`).
pub const ELBOW_ARROW_CORNER_RADIUS: f64 = 16.0;

/// The points a linear element is drawn through: upstream substitutes
/// `[[0, 0]]` for an empty `points` array.
fn drawn_points(element: &Element) -> Vec<Point> {
    match element.points() {
        Some(p) if !p.is_empty() => p.to_vec(),
        _ => vec![[0.0, 0.0]],
    }
}

/// `generateElbowArrowShape(routePoints, radius)` (`shape.ts`): the SVG path
/// of an elbow arrow, with rounded corners.
pub fn generate_elbow_arrow_shape(route_points: &[Point], radius: f64) -> String {
    let n = route_points.len();
    // a jog too short to see is drawn straight
    let is_jog = |i: usize| {
        if i < 2 || i + 2 > n {
            return false;
        }
        let [a, b, c, d] = [
            route_points[i - 2],
            route_points[i - 1],
            route_points[i],
            route_points[i + 1],
        ];
        point_distance(b, c) < 1.0
            && point_distance(a, b) >= 1.0
            && point_distance(c, d) >= 1.0
            && (b[0] - a[0]) * (d[0] - c[0]) + (b[1] - a[1]) * (d[1] - c[1]) > 0.0
    };
    let points: Vec<Point> = route_points
        .iter()
        .enumerate()
        .filter(|(i, _)| !is_jog(*i) && !is_jog(i + 1))
        .map(|(_, p)| *p)
        .collect();

    let mut subpoints: Vec<Point> = Vec::new();
    for i in 1..points.len().saturating_sub(1) {
        let prev = points[i - 1];
        let next = points[i + 1];
        let point = points[i];
        let prev_is_horizontal = heading_for_point_is_horizontal(point, prev);
        let next_is_horizontal = heading_for_point_is_horizontal(next, point);
        let corner = super::math::js_min_n(&[
            radius,
            point_distance(points[i], next) / 2.0,
            point_distance(points[i], prev) / 2.0,
        ]);

        if prev_is_horizontal {
            if prev[0] < point[0] {
                subpoints.push([points[i][0] - corner, points[i][1]]);
            } else {
                subpoints.push([points[i][0] + corner, points[i][1]]);
            }
        } else if prev[1] < point[1] {
            subpoints.push([points[i][0], points[i][1] - corner]);
        } else {
            subpoints.push([points[i][0], points[i][1] + corner]);
        }

        subpoints.push(points[i]);

        if next_is_horizontal {
            if next[0] < point[0] {
                subpoints.push([points[i][0] - corner, points[i][1]]);
            } else {
                subpoints.push([points[i][0] + corner, points[i][1]]);
            }
        } else if next[1] < point[1] {
            subpoints.push([points[i][0], points[i][1] - corner]);
        } else {
            subpoints.push([points[i][0], points[i][1] + corner]);
        }
    }

    let s = number_to_string;
    let mut d = vec![format!("M {} {}", s(points[0][0]), s(points[0][1]))];
    for c in subpoints.chunks(3) {
        d.push(format!("L {} {}", s(c[0][0]), s(c[0][1])));
        d.push(format!(
            "Q {} {}, {} {}",
            s(c[1][0]),
            s(c[1][1]),
            s(c[2][0]),
            s(c[2][1])
        ));
    }
    let last = points[points.len() - 1];
    d.push(format!("L {} {}", s(last[0]), s(last[1])));
    d.join(" ")
}

/// The first drawable of `ShapeCache.generateElementShape(element, null)`
/// (`shape.ts`) for a line or arrow: the curve its bounds come from.
/// `None` for other elements, and for elbow arrows with extreme point
/// positions (upstream draws nothing for those).
pub fn generate_linear_element_curve(element: &Element) -> Option<Drawable> {
    if !element.is_linear() {
        return None;
    }
    let points = drawn_points(element);
    let mut generator = RoughGenerator::new();
    if is_elbow_arrow(element) {
        if !points
            .iter()
            .all(|p| p[0].abs() <= 1e6 && p[1].abs() <= 1e6)
        {
            return None;
        }
        let options = generate_rough_options(element, true)?;
        return generator
            .path(
                &generate_elbow_arrow_shape(&points, ELBOW_ARROW_CORNER_RADIUS),
                Some(&options),
            )
            .ok();
    }
    if element.points().is_some_and(|p| !p.is_empty()) {
        return generate_linear_element_shape(element);
    }
    // upstream draws an empty `points` as `[[0, 0]]`
    let options = generate_rough_options(element, false)?;
    Some(
        if element.roundness.is_none() && !options.fill.as_deref().is_some_and(|f| !f.is_empty()) {
            generator.linear_path(&points, Some(&options))
        } else if element.roundness.is_none() {
            generator.polygon(&points, Some(&options))
        } else {
            generator.curve(&points, Some(&options))
        },
    )
}

/// `generateLinearCollisionShape(element, elementsMap)` (`shape.ts`): the
/// smooth (roughness 0) outline of a line or arrow, or the closed stroke
/// outline of a freedraw element
/// ([`super::freedraw::generate_freedraw_collision_shape`]), as ops,
/// **rotated**, relative to the element's `x`/`y`.
pub fn generate_linear_collision_shape(
    element: &Element,
    elements_map: ElementsMap<'_>,
) -> Vec<Op> {
    if !element.is_linear() {
        return super::freedraw::generate_freedraw_collision_shape(element, elements_map);
    }
    let options = Options {
        seed: Some(element.seed as f64),
        disable_multi_stroke: Some(true),
        disable_multi_stroke_fill: Some(true),
        roughness: Some(0.0),
        preserve_vertices: Some(true),
        ..Options::default()
    };
    let center = element_center_point(element, elements_map, 0.0, 0.0);
    let points = drawn_points(element);
    let mut generator = RoughGenerator::new();

    if is_elbow_arrow(element) {
        return generator
            .path(
                &generate_elbow_arrow_shape(&points, ELBOW_ARROW_CORNER_RADIUS),
                Some(&options),
            )
            .ok()
            .and_then(|d| d.sets.into_iter().next())
            .map(|s| s.ops)
            .unwrap_or_default();
    }

    let (x, y, angle) = (element.x, element.y, element.angle);
    let local = |p: Point| {
        let r = point_rotate_rads([x + p[0], y + p[1]], center, angle);
        [r[0] - x, r[1] - y]
    };

    if element.roundness.is_none() {
        return points
            .iter()
            .enumerate()
            .map(|(idx, p)| {
                if idx == 0 {
                    Op::Move(local(*p))
                } else {
                    Op::LineTo(local(*p))
                }
            })
            .collect();
    }

    let n = element.points().map_or(0, <[Point]>::len);
    let drawable = generator.curve(&points, Some(&options));
    let Some(set) = drawable.sets.into_iter().next() else {
        return Vec::new();
    };
    set.ops
        .into_iter()
        .take(n)
        .enumerate()
        .map(|(i, op)| {
            let d = op.data();
            if i == 0 {
                return Op::Move(local([d[0], d[1]]));
            }
            let p1 = local([d[0], d[1]]);
            let p2 = local([d[2], d[3]]);
            let p3 = local([d[4], d[5]]);
            Op::BCurveTo([p1[0], p1[1], p2[0], p2[1], p3[0], p3[1]])
        })
        .collect()
}
