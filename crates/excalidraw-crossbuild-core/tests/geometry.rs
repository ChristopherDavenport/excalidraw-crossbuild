//! Ports of `packages/math/tests/{curve,segment,line,point,ellipse}.test.ts`
//! and `packages/excalidraw/tests/element/bounds.test.ts`
//! (`getElementAbsoluteCoords`, `getElementBounds`), plus checks of the
//! linear-element helpers.

use std::f64::consts::PI;

use excalidraw_crossbuild_core::geometry::bounds::{
    get_common_bounds, get_element_absolute_coords, get_element_bounds, get_grid_point,
    rescale_points,
};
use excalidraw_crossbuild_core::geometry::linear_element_editor as lee;
use excalidraw_crossbuild_core::geometry::math::*;
use excalidraw_crossbuild_core::geometry::ElementsMap;
use excalidraw_crossbuild_core::Element;
use serde_json::{json, Value};

fn element(kind: &str, extra: Value) -> Element {
    let mut v = json!({
        "id": "e", "type": kind, "x": 0, "y": 0, "width": 100, "height": 100, "angle": 0,
        "strokeColor": "#000", "backgroundColor": "#000", "fillStyle": "solid",
        "strokeWidth": 1, "strokeStyle": "solid", "roughness": 0, "opacity": 1, "groupIds": [],
        "frameId": null, "index": null, "roundness": {"type": 2}, "seed": 1, "version": 1,
        "versionNonce": 0, "isDeleted": false, "boundElements": null, "updated": 1, "link": null,
        "locked": false
    });
    for (k, val) in extra.as_object().unwrap() {
        v[k] = val.clone();
    }
    if kind == "line" || kind == "arrow" {
        for (k, val) in [
            ("startBinding", Value::Null),
            ("endBinding", Value::Null),
            ("startArrowhead", Value::Null),
            ("endArrowhead", Value::Null),
        ] {
            if v.get(k).is_none() {
                v[k] = val;
            }
        }
        if kind == "line" && v.get("polygon").is_none() {
            v["polygon"] = json!(false);
        }
        if kind == "arrow" && v.get("elbowed").is_none() {
            v["elbowed"] = json!(false);
        }
    }
    Element::from_json(v).unwrap()
}

/// `_ce` in `bounds.test.ts`.
fn ce(x: f64, y: f64, w: f64, h: f64, a: f64, t: &str) -> Element {
    element(
        t,
        json!({"x": x, "y": y, "width": w, "height": h, "angle": a}),
    )
}

fn close_points(got: &[Point], expected: &[Point], precision: f64) {
    assert_eq!(got.len(), expected.len(), "{got:?} vs {expected:?}");
    for (g, e) in got.iter().zip(expected) {
        assert!(
            (g[0] - e[0]).abs() < precision && (g[1] - e[1]).abs() < precision,
            "{got:?} vs {expected:?}"
        );
    }
}

// --- math/tests/curve.test.ts ---------------------------------------------

#[test]
fn curve_intersection_when_control_points_are_the_same() {
    let c = curve([100.0, 0.0], [100.0, 100.0], [100.0, 100.0], [0.0, 100.0]);
    let l = line_segment([0.0, 0.0], [200.0, 200.0]);
    close_points(
        &curve_intersect_line_segment(&c, &l, None, None),
        &[[87.5, 87.5]],
        0.01,
    );
}

#[test]
fn curve_intersection_when_control_points_differ() {
    let c = curve([100.0, 0.0], [100.0, 60.0], [60.0, 100.0], [0.0, 100.0]);
    let l = line_segment([0.0, 0.0], [200.0, 200.0]);
    close_points(
        &curve_intersect_line_segment(&c, &l, None, None),
        &[[72.5, 72.5]],
        0.01,
    );
}

#[test]
fn curve_intersection_when_sliced_at_3_points() {
    let c = curve([-50.0, -50.0], [10.0, -50.0], [10.0, 50.0], [50.0, 50.0]);
    let l = line_segment([10.0, -60.0], [10.0, 60.0]);
    close_points(
        &curve_intersect_line_segment(&c, &l, None, None),
        &[[9.99, 5.05]],
        0.01,
    );
}

#[test]
fn curve_intersection_with_overly_precise_determinant() {
    let c = curve(
        [41.028864759926016, 12.226249068355052],
        [41.028864759926016, 33.55958240168839],
        [30.362198093259348, 44.22624906835505],
        [9.028864759926016, 44.22624906835505],
    );
    let l = line_segment(
        [-82.30963544324186, -41.19949363038283],
        [188.2149592542487, 134.75505940984908],
    );
    close_points(
        &curve_intersect_line_segment(&c, &l, None, None),
        &[[34.4, 34.71]],
        0.01,
    );
}

#[test]
fn curve_closest_point() {
    let c = curve([-50.0, -50.0], [10.0, -50.0], [10.0, 50.0], [50.0, 50.0]);
    let p = [0.0, 0.0];
    close_points(
        &[bezier_equation(&c, curve_closest_parameter(&c, p, 1e-3))],
        &[[5.965462100367372, -3.04104878946646]],
        0.01,
    );
}

#[test]
fn curve_point_shortest_distance() {
    let c = curve([-50.0, -50.0], [10.0, -50.0], [10.0, 50.0], [50.0, 50.0]);
    // toBeCloseTo: 2 digits
    assert!((curve_point_distance(&c, [0.0, 0.0], 1e-3) - 6.695873043213627).abs() < 0.005);
}

// --- math/tests/segment.test.ts, line.test.ts, point.test.ts --------------

#[test]
fn segment_intersections() {
    assert_eq!(
        line_segment_intersection_points(
            line_segment([0.0, 0.0], [5.0, 0.0]),
            line_segment([2.0, -2.0], [3.0, 2.0]),
            None
        ),
        Some([2.5, 0.0])
    );
    assert_eq!(
        line_segment_intersection_points(
            line_segment([0.0, 0.0], [5.0, 0.0]),
            line_segment([3.0, 1.0], [4.0, 4.0]),
            None
        ),
        None
    );
}

#[test]
fn line_intersections() {
    assert_eq!(
        lines_intersect_at(
            line([-5.0, -5.0], [5.0, 5.0]),
            line([5.0, -5.0], [-5.0, 5.0])
        ),
        Some([0.0, 0.0])
    );
    assert_eq!(
        lines_intersect_at(
            line([0.0, 0.0], [10.0, 10.0]),
            line([10.0, 0.0], [0.0, 10.0])
        ),
        Some([5.0, 5.0])
    );
    assert_eq!(
        lines_intersect_at(
            line([0.0, 0.0], [0.0, 10.0]),
            line([10.0, 0.0], [10.0, 10.0])
        ),
        None
    );
}

#[test]
fn point_rotate() {
    let (x1, y1, x2, y2) = (10.0, 20.0, 20.0, 30.0);
    let angle = PI / 2.0;
    let [rx, ry] = point_rotate_rads([x1, y1], [x2, y2], angle);
    assert_eq!([rx, ry], [30.0, 20.0]);
    let res2 = point_rotate_rads([rx, ry], [x2, y2], -angle);
    assert_eq!(res2, [x1, x2]);
}

// --- math/tests/ellipse.test.ts -------------------------------------------

#[test]
fn point_on_ellipse() {
    let target = ellipse([1.0, 2.0], 2.0, 1.0);
    for p in [[1.0, 3.0], [1.0, 1.0], [3.0, 2.0], [-1.0, 2.0]] {
        assert!(ellipse_touches_point(p, &target, None));
    }
    assert!(ellipse_touches_point([-0.4, 2.7], &target, Some(0.1)));
    assert!(ellipse_touches_point([-0.4, 2.71], &target, Some(0.01)));
    assert!(ellipse_touches_point([2.4, 2.7], &target, Some(0.1)));
    assert!(ellipse_touches_point([2.4, 2.71], &target, Some(0.01)));
    assert!(ellipse_touches_point([2.0, 1.14], &target, Some(0.1)));
    assert!(ellipse_touches_point([2.0, 1.14], &target, Some(0.01)));
    assert!(ellipse_touches_point([0.0, 1.14], &target, Some(0.1)));
    assert!(ellipse_touches_point([0.0, 1.14], &target, Some(0.01)));
    assert!(!ellipse_touches_point([0.0, 2.8], &target, None));
    assert!(!ellipse_touches_point([2.0, 1.2], &target, None));
}

#[test]
fn point_in_ellipse() {
    let target = ellipse([0.0, 0.0], 2.0, 1.0);
    for p in [[0.0, 1.0], [0.0, -1.0], [2.0, 0.0], [-2.0, 0.0]] {
        assert!(ellipse_includes_point(p, &target));
    }
    assert!(ellipse_includes_point([-1.0, 0.8], &target));
    assert!(ellipse_includes_point([1.0, -0.8], &target));
    assert!(ellipse_includes_point([2.0, 0.0], &target));
    assert!(!ellipse_includes_point([-1.0, 1.0], &target));
    assert!(!ellipse_includes_point([-1.4, 0.8], &target));
}

#[test]
fn point_distance_to_circle_outline() {
    let center = [0.0, 0.0];
    let circle = ellipse(center, 100.0, 100.0);
    assert_eq!(ellipse_distance_from_point(center, &circle), 100.0);
    assert_eq!(ellipse_distance_from_point([1.0, 0.0], &circle), 99.0);
    assert_eq!(ellipse_distance_from_point([30.0, 40.0], &circle), 50.0);
}

#[test]
fn point_distance_on_axes_of_non_circular_ellipse() {
    let wide = ellipse([0.0, 0.0], 200.0, 50.0);
    let close = |a: f64, b: f64, digits: i32| {
        assert!((a - b).abs() < 10f64.powi(-digits) / 2.0, "{a} vs {b}")
    };
    close(ellipse_distance_from_point([0.0, 0.0], &wide), 50.0, 2);
    close(ellipse_distance_from_point([10.0, 0.0], &wide), 49.93, 1);
    close(ellipse_distance_from_point([-150.0, 0.0], &wide), 31.62, 1);
    close(ellipse_distance_from_point([0.0, 10.0], &wide), 40.0, 2);
    close(ellipse_distance_from_point([250.0, 0.0], &wide), 50.0, 2);
}

#[test]
fn segment_and_ellipse() {
    let e = ellipse([0.0, 0.0], 2.0, 2.0);
    assert!(
        ellipse_segment_intercept_points(&e, &line_segment([-100.0, 0.0], [-10.0, 0.0])).is_empty()
    );
    assert_eq!(
        ellipse_segment_intercept_points(&e, &line_segment([-10.0, 0.0], [10.0, 0.0])),
        vec![[-2.0, 0.0], [2.0, 0.0]]
    );
    assert_eq!(
        ellipse_segment_intercept_points(&e, &line_segment([-10.0, -2.0], [10.0, -2.0])),
        vec![[0.0, -2.0]]
    );
    assert!(
        ellipse_segment_intercept_points(&e, &line_segment([0.0, -1.0], [0.0, 1.0])).is_empty()
    );
}

#[test]
fn line_and_ellipse() {
    let e = ellipse([0.0, 0.0], 2.0, 2.0);
    assert!(ellipse_line_intersection_points(&e, &line([-10.0, -10.0], [10.0, -10.0])).is_empty());
    assert_eq!(
        ellipse_line_intersection_points(&e, &line([0.0, -1.0], [0.0, 1.0])),
        vec![[0.0, 2.0], [0.0, -2.0]]
    );
    let rounded: Vec<Point> =
        ellipse_line_intersection_points(&e, &line([-100.0, 0.0], [-10.0, 0.0]))
            .into_iter()
            .map(|[x, y]| [x.round(), y.round()])
            .collect();
    assert_eq!(rounded, vec![[2.0, 0.0], [-2.0, 0.0]]);
    assert_eq!(
        ellipse_line_intersection_points(&e, &line([-2.0, -2.0], [2.0, -2.0])),
        vec![[0.0, -2.0]]
    );
}

// --- excalidraw/tests/element/bounds.test.ts ------------------------------

#[test]
fn absolute_coords() {
    let e = ce(10.0, 20.0, 10.0, 0.0, 0.0, "rectangle");
    let els = [e.clone()];
    let c = get_element_absolute_coords(&e, ElementsMap::new(&els), false);
    assert_eq!(c[0], 10.0);
    assert_eq!(c[2], 20.0);

    let e = ce(0.0, 10.0, 0.0, 10.0, 0.0, "rectangle");
    let els = [e.clone()];
    let c = get_element_absolute_coords(&e, ElementsMap::new(&els), false);
    assert_eq!(c[1], 10.0);
    assert_eq!(c[3], 20.0);
}

fn bounds_of(e: Element) -> [f64; 4] {
    let els = [e.clone()];
    get_element_bounds(&e, ElementsMap::new(&els), false)
}

#[test]
fn rectangle_bounds() {
    assert_eq!(
        bounds_of(ce(40.0, 30.0, 20.0, 10.0, PI / 4.0, "rectangle")),
        [
            39.39339828220179,
            24.393398282201787,
            60.60660171779821,
            45.60660171779821
        ]
    );
}

#[test]
fn diamond_bounds() {
    assert_eq!(
        bounds_of(ce(40.0, 30.0, 20.0, 10.0, PI / 4.0, "diamond")),
        [
            42.928932188134524,
            27.928932188134524,
            57.071067811865476,
            42.071067811865476
        ]
    );
}

#[test]
fn ellipse_bounds() {
    assert_eq!(
        bounds_of(ce(40.0, 30.0, 20.0, 10.0, PI / 4.0, "ellipse")),
        [
            42.09430584957905,
            27.09430584957905,
            57.90569415042095,
            42.90569415042095
        ]
    );
}

#[test]
fn curved_line_bounds() {
    let e = element(
        "line",
        json!({
            "x": 449.58203125, "y": 186.0625, "width": 170.12890625, "height": 92.48828125,
            "angle": 0.6447741904932416,
            "points": [[0, 0], [67.33984375, 92.48828125], [-102.7890625, 52.15625]]
        }),
    );
    assert_eq!(
        bounds_of(e),
        [
            360.9291017525165,
            185.24770129343722,
            481.4815539037601,
            319.8162855827246
        ]
    );
}

// --- additional checks ------------------------------------------------------

#[test]
fn common_bounds_of_nothing_is_zero() {
    assert_eq!(get_common_bounds(&[], None), [0.0, 0.0, 0.0, 0.0]);
    let els = [
        ce(0.0, 0.0, 10.0, 10.0, 0.0, "rectangle"),
        ce(20.0, -5.0, 10.0, 10.0, 0.0, "ellipse"),
    ];
    assert_eq!(get_common_bounds(&els, None), [0.0, -5.0, 30.0, 10.0]);
}

#[test]
fn grid_point_and_rescale() {
    assert_eq!(get_grid_point(14.0, 26.0, Some(20.0)), [20.0, 20.0]);
    assert_eq!(get_grid_point(14.0, 26.0, None), [14.0, 26.0]);
    // JS Math.round: halves round up
    assert_eq!(get_grid_point(-10.0, 10.0, Some(20.0)), [0.0, 20.0]);
    assert_eq!(
        rescale_points(0, 20.0, &[[0.0, 0.0], [10.0, 5.0]], true),
        vec![[0.0, 0.0], [20.0, 5.0]]
    );
}

#[test]
fn linear_point_coordinates_round_trip() {
    let e = element(
        "arrow",
        json!({"x": 10, "y": 20, "width": 100, "height": 50, "angle": 0.7, "roughness": 1,
               "roundness": null, "points": [[0, 0], [100, 50]]}),
    );
    let els = [e.clone()];
    let map = ElementsMap::new(&els);
    let global = lee::get_point_at_index_global_coordinates(&e, -1, map);
    assert_eq!(global, lee::get_points_global_coordinates(&e, map)[1]);
    let local = lee::point_from_absolute_coords(&e, global, map);
    assert!((local[0] - 100.0).abs() < 1e-9 && (local[1] - 50.0).abs() < 1e-9);
    let created = lee::create_point_at(&e, map, global[0], global[1], None);
    assert_eq!(created, local);
}

#[test]
fn label_centers_on_middle_point_or_middle_segment() {
    let three = element(
        "arrow",
        json!({"x": 0, "y": 0, "roundness": null, "points": [[0, 0], [100, 0], [100, 100]]}),
    );
    let els = [three.clone()];
    assert_eq!(
        lee::get_bound_text_element_center(&three, ElementsMap::new(&els)),
        [100.0, 0.0]
    );

    let four = element(
        "arrow",
        json!({"x": 0, "y": 0, "roundness": null, "points": [[0, 0], [100, 0], [100, 100], [0, 100]]}),
    );
    let els = [four.clone()];
    assert_eq!(
        lee::get_bound_text_element_center(&four, ElementsMap::new(&els)),
        [100.0, 50.0]
    );
    // path parameter 0.5 of a 300px path: 150px in, the middle of segment 2
    assert_eq!(
        lee::get_point_at_path_parameter(&four, 0.5, ElementsMap::new(&els)),
        Some([100.0, 50.0])
    );
    assert_eq!(lee::get_path_length(&four, ElementsMap::new(&els)), 300.0);
    assert_eq!(
        lee::get_path_parameter_at_point(&four, [50.0, 110.0], ElementsMap::new(&els)),
        Some(250.0 / 300.0)
    );
}

// Pure tests of `linearElementEditor.test.tsx`. The three-point fixture is
// `createThreePointerLinearElement`: from (20, 20) through (70, 50) to
// (40, 0), local.

fn three_pointer_arrow() -> Element {
    element(
        "arrow",
        json!({"id": "arrow", "x": 20, "y": 20, "width": 20, "height": 0, "roundness": null,
               "points": [[0, 0], [70, 50], [40, 0]]}),
    )
}

fn label(container: &str) -> Element {
    element(
        "text",
        json!({"id": "label", "x": 0, "y": 0, "width": 30, "height": 20, "containerId": container,
               "text": "Online", "originalText": "Online", "roundness": null}),
    )
}

#[test]
fn bound_text_element_position_of_a_two_point_arrow() {
    let arrow = element(
        "arrow",
        json!({"id": "arrow", "x": 20, "y": 20, "width": 40, "height": 0, "roundness": null,
               "points": [[0, 0], [40, 0]],
               "boundElements": [{"type": "text", "id": "label"}]}),
    );
    let text = label("arrow");
    let els = [arrow.clone(), text.clone()];
    assert_eq!(
        lee::get_bound_text_element_position(&arrow, &text, ElementsMap::new(&els)),
        [25.0, 10.0]
    );
}

#[test]
fn bound_text_element_position_of_an_arrow_with_odd_points() {
    let arrow = element(
        "arrow",
        json!({"id": "arrow", "x": 20, "y": 20, "width": 20, "height": 0,
               "roundness": {"type": 2}, "points": [[0, 0], [70, 50], [40, 0]],
               "boundElements": [{"type": "text", "id": "label"}]}),
    );
    let text = label("arrow");
    let els = [arrow.clone(), text.clone()];
    assert_eq!(
        lee::get_bound_text_element_position(&arrow, &text, ElementsMap::new(&els)),
        [75.0, 60.0]
    );
}

#[test]
fn point_at_path_parameter_survives_midpoint_insertion() {
    let before = element(
        "arrow",
        json!({"x": 0, "y": 0, "width": 100, "height": 0, "roundness": null,
               "points": [[0, 0], [100, 0]]}),
    );
    let els = [before.clone()];
    let p = lee::get_point_at_path_parameter(&before, 0.25, ElementsMap::new(&els)).unwrap();
    assert!((p[0] - 25.0).abs() < 1e-9 && p[1].abs() < 1e-9);

    let after = element(
        "arrow",
        json!({"x": 0, "y": 0, "width": 100, "height": 0, "roundness": null,
               "points": [[0, 0], [50, 0], [100, 0]]}),
    );
    let els = [after.clone()];
    let q = lee::get_point_at_path_parameter(&after, 0.25, ElementsMap::new(&els)).unwrap();
    assert!((q[0] - p[0]).abs() < 1e-9 && (q[1] - p[1]).abs() < 1e-9);
}

#[test]
fn point_at_path_parameter_uses_the_unrounded_path_of_elbow_arrows() {
    let arrow = element(
        "arrow",
        json!({"x": 0, "y": 0, "width": 100, "height": 100, "elbowed": true,
               "points": [[0, 0], [100, 0], [100, 100]]}),
    );
    let els = [arrow.clone()];
    let map = ElementsMap::new(&els);
    assert_eq!(
        excalidraw_crossbuild_core::geometry::utils::get_linear_element_path_segments(&arrow, map)
            .len(),
        2
    );
    let expected = [
        [0.0, 0.0],
        [50.0, 0.0],
        [100.0, 0.0],
        [100.0, 50.0],
        [100.0, 100.0],
    ];
    for (parameter, want) in [0.0, 0.25, 0.5, 0.75, 1.0].into_iter().zip(expected) {
        assert_eq!(
            lee::get_point_at_path_parameter(&arrow, parameter, map),
            Some(want)
        );
    }
}

#[test]
fn move_points_moves_the_end_back_when_the_start_moves_forward() {
    let mut els = vec![three_pointer_arrow()];
    let mut env = excalidraw_crossbuild_core::DeterministicEnv::new(7);
    let updates = [(0, [10.0, 10.0]), (2, [30.0, -10.0])]
        .into_iter()
        .map(|(i, p)| (i, lee::PointUpdate::new(p)))
        .collect();
    lee::move_points(&mut els, 0, updates, None, Default::default(), &mut env);
    assert_eq!((els[0].x, els[0].y), (30.0, 30.0));
    assert_eq!(els[0].points().unwrap()[2], [20.0, -20.0]);
}

#[test]
fn move_points_can_move_the_midpoints_with_the_element() {
    let mut els = vec![three_pointer_arrow()];
    let mut env = excalidraw_crossbuild_core::DeterministicEnv::new(7);
    let updates = [(0, [10.0, 10.0]), (2, [50.0, 10.0])]
        .into_iter()
        .map(|(i, p)| (i, lee::PointUpdate::new(p)))
        .collect();
    let options = lee::MovePointsOptions {
        move_mid_points_with_element: true,
        ..Default::default()
    };
    lee::move_points(&mut els, 0, updates, None, options, &mut env);
    assert_eq!((els[0].x, els[0].y), (30.0, 30.0));
    // local coordinates unchanged: the midpoint moved with the element
    assert_eq!(els[0].points().unwrap()[1], [70.0, 50.0]);
    assert_eq!(els[0].points().unwrap()[2], [40.0, 0.0]);
    assert!(!els[0]
        .to_json()
        .to_string()
        .contains("moveMidPointsWithElement"));
}
