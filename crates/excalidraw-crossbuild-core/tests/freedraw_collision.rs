//! Port of the freedraw hit-test tests of
//! `packages/excalidraw/tests/element/collision.test.tsx`
//! (describe("freedraw collision matches the rendered stroke width"),
//! describe("%s freedraw loop containment"), describe("freedraw loop fill
//! containment")).
//!
//! The "must not replace the cached stroke geometry" checks have nothing to
//! test here: we cache neither the stroke outline nor the fill contour.

use std::f64::consts::PI;

use excalidraw_crossbuild_core::actions::new_element::{new_free_draw_element, ElementOpts};
use excalidraw_crossbuild_core::env::DeterministicEnv;
use excalidraw_crossbuild_core::geometry::bounds::get_element_bounds;
use excalidraw_crossbuild_core::geometry::collision::{
    hit_element_itself, is_point_in_element, HitTestArgs,
};
use excalidraw_crossbuild_core::geometry::distance::distance_to_element;
use excalidraw_crossbuild_core::geometry::math::{point_rotate_rads, Point};
use excalidraw_crossbuild_core::geometry::type_checks::ElementsMap;
use excalidraw_crossbuild_core::model::{
    Element, ElementData, FillStyle, JsonMap, StrokeOptions, StrokeVariability,
};
use excalidraw_crossbuild_core::mutate::mutate_element;

fn stroke_options(variability: StrokeVariability) -> StrokeOptions {
    StrokeOptions {
        variability,
        streamline: 0.5,
        extra: JsonMap::new(),
    }
}

fn hit(element: &Element, point: Point, threshold: f64) -> bool {
    let elements = std::slice::from_ref(element);
    hit_element_itself(HitTestArgs {
        point,
        element,
        threshold,
        elements_map: ElementsMap::new(elements),
        frame_name_bound: None,
        override_should_test_inside: false,
    })
}

fn distance_at(element: &Element, point: Point) -> f64 {
    distance_to_element(
        element,
        ElementsMap::new(std::slice::from_ref(element)),
        point,
    )
}

fn inside(element: &Element, point: Point) -> bool {
    is_point_in_element(
        point,
        element,
        ElementsMap::new(std::slice::from_ref(element)),
    )
}

// describe("freedraw collision matches the rendered stroke width")

/// A straight, horizontal stroke centered on y === 0, as `API.createElement`
/// makes it (100 × 100, simulated pressure).
fn create_free_draw(variability: StrokeVariability) -> Element {
    let mut env = DeterministicEnv::new(1);
    let points: Vec<Point> = (0..21).map(|i| [f64::from(i) * 5.0, 0.0]).collect();
    new_free_draw_element(
        &ElementOpts {
            stroke_width: 10.0,
            ..ElementOpts::rect(0.0, 0.0, 100.0, 100.0)
        },
        points,
        Vec::new(),
        true,
        Some(stroke_options(variability)),
        &mut env,
    )
}

/// it("treats a point on the centerline as a direct hit for both modes")
#[test]
fn point_on_the_centerline_is_a_direct_hit() {
    assert_eq!(
        distance_at(&create_free_draw(StrokeVariability::Variable), [50.0, 0.0]),
        0.0
    );
    assert_eq!(
        distance_at(&create_free_draw(StrokeVariability::Constant), [50.0, 0.0]),
        0.0
    );
}

/// it("hits across the body of a thick stroke, not just near the centerline")
#[test]
fn hits_across_the_body_of_a_thick_stroke() {
    assert_eq!(
        distance_at(&create_free_draw(StrokeVariability::Variable), [50.0, 20.0]),
        0.0
    );
}

/// it("uses a wider hit area for variable-width than for constant-width
/// strokes")
#[test]
fn variable_width_hit_area_is_wider_than_constant_width() {
    let variable = distance_at(&create_free_draw(StrokeVariability::Variable), [50.0, 20.0]);
    let constant = distance_at(&create_free_draw(StrokeVariability::Constant), [50.0, 20.0]);
    assert_eq!(variable, 0.0);
    assert!(constant > 0.0);
    assert!(variable < constant);
}

/// it("does not hit points clearly outside even the widest stroke")
#[test]
fn does_not_hit_points_outside_the_widest_stroke() {
    assert!(distance_at(&create_free_draw(StrokeVariability::Variable), [50.0, 45.0]) > 0.0);
}

/// it("hits thick ink outside the centerline bounds")
#[test]
fn hits_thick_ink_outside_the_centerline_bounds() {
    let variable = create_free_draw(StrokeVariability::Variable);
    let constant = create_free_draw(StrokeVariability::Constant);
    // The centerline bounds have zero height, far below the ink's reach.
    assert!(hit(&variable, [50.0, 20.0], 1.0));
    assert!(hit(&variable, [50.0, -20.0], 1.0));
    assert!(hit(&constant, [50.0, 10.0], 1.0));
    assert!(!hit(&constant, [50.0, 20.0], 1.0));
    assert!(!hit(&variable, [50.0, 45.0], 1.0));
}

/// it("hits the start cap of a short stroke reaching past its stroke size")
#[test]
fn hits_the_start_cap_of_a_short_stroke() {
    let mut env = DeterministicEnv::new(1);
    // Under 3px long, perfect-freehand draws the start cap around the first
    // point from the last point's outline, reaching past the stroke size.
    let element = new_free_draw_element(
        &ElementOpts {
            stroke_width: 1.0,
            ..ElementOpts::rect(0.0, 0.0, 0.0, 0.0)
        },
        vec![[0.0, 0.0], [0.01, 0.0], [2.9, 0.0]],
        vec![1.0, 1.0, 1.0],
        false,
        Some(stroke_options(StrokeVariability::Variable)),
        &mut env,
    );
    let point = [0.1, 4.9];
    assert_eq!(distance_at(&element, point), 0.0);
    // The hit threshold at 30x zoom.
    assert!(hit(&element, point, 0.6));
}

// createLoop

struct Loop {
    angle: f64,
    background_color: &'static str,
    variability: StrokeVariability,
    points: Option<Vec<Point>>,
}

impl Default for Loop {
    fn default() -> Self {
        Loop {
            angle: 0.0,
            background_color: "#ffc9c9",
            variability: StrokeVariability::Variable,
            points: None,
        }
    }
}

fn create_loop(spec: Loop) -> Element {
    let mut env = DeterministicEnv::new(1);
    let points = spec.points.unwrap_or_else(|| {
        (0..81)
            .map(|i| {
                let t = (f64::from(i) / 80.0) * 2.0 * PI;
                [80.0 + 80.0 * t.cos(), 40.0 + 40.0 * t.sin()]
            })
            .collect()
    });
    // getSizeFromPoints
    let xs = points.iter().map(|p| p[0]);
    let ys = points.iter().map(|p| p[1]);
    let width = xs.clone().fold(f64::NEG_INFINITY, f64::max) - xs.fold(f64::INFINITY, f64::min);
    let height = ys.clone().fold(f64::NEG_INFINITY, f64::max) - ys.fold(f64::INFINITY, f64::min);
    new_free_draw_element(
        &ElementOpts {
            angle: spec.angle,
            stroke_width: 2.0,
            background_color: spec.background_color.into(),
            fill_style: FillStyle::Solid,
            ..ElementOpts::rect(300.0, 200.0, width, height)
        },
        points,
        Vec::new(),
        true,
        Some(stroke_options(spec.variability)),
        &mut env,
    )
}

const VARIABILITIES: [StrokeVariability; 2] =
    [StrokeVariability::Variable, StrokeVariability::Constant];
const ANGLES: [f64; 2] = [0.0, PI / 4.0];

// describe.each(["variable", "constant"])("%s freedraw loop containment")

/// it.each([0, PI / 4])("hits the fill independently of the stroke at angle
/// %s")
#[test]
fn hits_the_fill_independently_of_the_stroke() {
    for variability in VARIABILITIES {
        for angle in ANGLES {
            let element = create_loop(Loop {
                angle,
                variability: variability.clone(),
                ..Loop::default()
            });
            let point = point_rotate_rads([400.0, 250.0], [380.0, 240.0], angle);
            assert!(distance_at(&element, point) > 10.0);
            assert!(inside(&element, point));
            assert!(hit(&element, point, 1.0));
        }
    }
}

/// it.each([0, PI / 4])("does not hit the interior of a transparent loop at
/// angle %s")
#[test]
fn does_not_hit_the_interior_of_a_transparent_loop() {
    for variability in VARIABILITIES {
        for angle in ANGLES {
            let element = create_loop(Loop {
                angle,
                background_color: "transparent",
                variability: variability.clone(),
                ..Loop::default()
            });
            let point = point_rotate_rads([400.0, 250.0], [380.0, 240.0], angle);
            assert!(!hit(&element, point, 1.0));
        }
    }
}

/// it("does not treat the empty corners of the loop bounds as fill")
#[test]
fn empty_corners_of_the_loop_bounds_are_not_fill() {
    for variability in VARIABILITIES {
        let element = create_loop(Loop {
            variability,
            ..Loop::default()
        });
        assert!(!inside(&element, [310.0, 210.0]));
        assert!(!hit(&element, [310.0, 210.0], 1.0));
    }
}

// describe("freedraw loop fill containment")

/// it.each([0, PI / 4])("hits the center and axes of a loop with curve
/// junctions at angle %s")
#[test]
fn hits_the_center_and_axes_of_a_loop() {
    for angle in ANGLES {
        let element = create_loop(Loop {
            angle,
            ..Loop::default()
        });
        let center = [380.0, 240.0];
        for point in [center, [400.0, 240.0], [380.0, 250.0]] {
            assert!(inside(&element, point_rotate_rads(point, center, angle)));
        }
    }
}

fn set_points(element: &mut Element, points: Vec<Point>) {
    let mut env = DeterministicEnv::new(1);
    mutate_element(element, &mut env, |e| {
        if let ElementData::Freedraw(f) = &mut e.data {
            f.points = points;
        }
    });
}

/// it.each([0, PI / 4])("implicitly closes the fill of an unsnapped loop at
/// angle %s")
#[test]
fn implicitly_closes_the_fill_of_an_unsnapped_loop() {
    for angle in ANGLES {
        let mut element = create_loop(Loop {
            angle,
            ..Loop::default()
        });
        let mut points = element.points().unwrap().to_vec();
        points.pop();
        points.push([160.0, 36.0]);
        set_points(&mut element, points);
        let point = point_rotate_rads([440.0, 239.5], [380.0, 240.0], angle);
        assert!(inside(&element, point));
    }
}

fn triangle() -> Vec<Point> {
    vec![[0.0, 0.0], [200.0, 0.0], [0.0, 100.0], [0.0, 0.0]]
}

/// it("rotates around the unrotated bounds center of an asymmetric loop")
#[test]
fn rotates_around_the_unrotated_bounds_center() {
    let element = create_loop(Loop {
        angle: PI / 4.0,
        points: Some(triangle()),
        ..Loop::default()
    });
    let point = point_rotate_rads([330.0, 205.0], [400.0, 250.0], element.angle);
    assert!(inside(&element, point));
}

/// it("hits smoothed fill outside the rotated bounds of the points")
#[test]
fn hits_smoothed_fill_outside_the_rotated_bounds() {
    let element = create_loop(Loop {
        angle: (2.0 * PI) / 3.0,
        points: Some(triangle()),
        ..Loop::default()
    });
    // Outside the raw triangle, inside the curve bulging past its hypotenuse.
    let point = point_rotate_rads([436.0, 240.0], [400.0, 250.0], element.angle);
    let [x1, y1, x2, y2] = get_element_bounds(
        &element,
        ElementsMap::new(std::slice::from_ref(&element)),
        false,
    );
    assert!(point[0] < x1 || point[0] > x2 || point[1] < y1 || point[1] > y2);
    assert!(inside(&element, point));
    assert!(hit(&element, point, 1.0));
}

/// it.each(...)("contains nothing for $name")
#[test]
fn degenerate_loops_contain_nothing() {
    let cases: [(Vec<Point>, Point); 2] = [
        // a three-point retraced path
        (vec![[0.0, 0.0], [100.0, 100.0], [0.0, 0.0]], [350.0, 250.0]),
        // a loop that simplifies to two identical points
        (
            vec![[0.0, 0.0], [0.3, 0.0], [0.3, 0.3], [0.0, 0.3], [0.0, 0.0]],
            [300.15, 200.15],
        ),
    ];
    for (points, point) in cases {
        let element = create_loop(Loop {
            points: Some(points),
            ..Loop::default()
        });
        assert!(!inside(&element, point));
    }
}

/// it("preserves the curved fill of a nearly closed three-point path")
#[test]
fn preserves_the_curved_fill_of_a_nearly_closed_path() {
    let element = create_loop(Loop {
        points: Some(vec![[0.0, 0.0], [100.0, 100.0], [3.0, 0.0]]),
        ..Loop::default()
    });
    assert!(inside(&element, [350.0, 250.0]));
}

/// it("includes the smoothed fill beyond the raw-point polygon")
#[test]
fn includes_the_smoothed_fill_beyond_the_raw_points() {
    let element = create_loop(Loop {
        points: Some(vec![
            [200.0, 100.0],
            [100.0, 200.0],
            [0.0, 100.0],
            [100.0, 0.0],
            [200.0, 100.0],
        ]),
        ..Loop::default()
    });
    assert!(inside(&element, [305.0, 285.0]));
}

/// it("uses even-odd fill for a self-intersecting loop")
#[test]
fn self_intersecting_loop_uses_even_odd_fill() {
    let points: Vec<Point> = (0..6)
        .map(|i| {
            let angle = -PI / 2.0 + ((f64::from((i * 2) % 5)) / 5.0) * 2.0 * PI;
            [100.0 + 95.0 * angle.cos(), 100.0 + 95.0 * angle.sin()]
        })
        .collect();
    let element = create_loop(Loop {
        points: Some(points),
        ..Loop::default()
    });
    assert!(!inside(&element, [400.0, 300.0]));
}

/// it("invalidates the fill contour when points change on the same element")
#[test]
fn fill_follows_point_changes() {
    let mut element = create_loop(Loop::default());
    let point = [415.0, 255.0];
    let version = element.version;
    assert!(inside(&element, point));

    set_points(
        &mut element,
        vec![[0.0, 0.0], [160.0, 0.0], [0.0, 80.0], [0.0, 0.0]],
    );

    assert!(element.version > version);
    assert!(!inside(&element, point));
}
