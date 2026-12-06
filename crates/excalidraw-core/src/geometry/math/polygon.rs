//! Port of the parts of `packages/math/src/polygon.ts` the element geometry
//! uses. A polygon is a closed list of points (first point repeated last).

use super::point::points_equal;
use super::utils::PRECISION;
use super::Point;

/// `polygon(...points)` / `polygonFromPoints(points)` (`polygon.ts`): the
/// points, closed with the first point unless already closed.
pub fn polygon_from_points(points: &[Point]) -> Vec<Point> {
    polygon_close(points)
}

/// `polygonClose` (`polygon.ts`).
fn polygon_close(polygon: &[Point]) -> Vec<Point> {
    let mut out = polygon.to_vec();
    if !polygon_is_closed(polygon, PRECISION) {
        // upstream appends `polygon[0]` (undefined for an empty list)
        if let Some(&first) = polygon.first() {
            out.push(first);
        }
    }
    out
}

/// `polygonIsClosed(polygon, tolerance)` (`polygon.ts`).
pub fn polygon_is_closed(polygon: &[Point], tolerance: f64) -> bool {
    match (polygon.first(), polygon.last()) {
        (Some(&a), Some(&b)) => points_equal(a, b, tolerance),
        _ => false,
    }
}

/// `polygonIncludesPoint(point, polygon)` (`polygon.ts`): even-odd rule.
pub fn polygon_includes_point(point: Point, polygon: &[Point]) -> bool {
    let [x, y] = point;
    let mut inside = false;
    let n = polygon.len();
    if n == 0 {
        return false;
    }
    let mut j = n - 1;
    for i in 0..n {
        let [xi, yi] = polygon[i];
        let [xj, yj] = polygon[j];
        if ((yi > y && yj <= y) || (yi <= y && yj > y))
            && x < ((xj - xi) * (y - yi)) / (yj - yi) + xi
        {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// `polygonIncludesPointNonZero(point, polygon)` (`polygon.ts`): non-zero
/// winding rule.
pub fn polygon_includes_point_non_zero(point: Point, polygon: &[Point]) -> bool {
    let [x, y] = point;
    let mut winding_number = 0i64;
    let n = polygon.len();
    for i in 0..n {
        let j = (i + 1) % n;
        let [xi, yi] = polygon[i];
        let [xj, yj] = polygon[j];
        if yi <= y {
            if yj > y && (xj - xi) * (y - yi) - (x - xi) * (yj - yi) > 0.0 {
                winding_number += 1;
            }
        } else if yj <= y && (xj - xi) * (y - yi) - (x - xi) * (yj - yi) < 0.0 {
            winding_number -= 1;
        }
    }
    winding_number != 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closes_and_includes() {
        let square = polygon_from_points(&[[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]]);
        assert_eq!(square.len(), 5);
        assert!(polygon_includes_point([5.0, 5.0], &square));
        assert!(!polygon_includes_point([15.0, 5.0], &square));
        assert!(polygon_includes_point_non_zero([5.0, 5.0], &square));
        assert!(!polygon_includes_point_non_zero([-1.0, 5.0], &square));
    }
}
