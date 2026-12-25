//! Golden tests for `excalidraw_crossbuild_core::rough`: the op sets must equal, bit for
//! bit, what upstream's `@excalidraw/sloppy` generates in node.
//!
//! The data comes from `tests/data/rough/gen/gen.ts` (regenerate with
//! `tests/data/rough/gen/run.sh`).

use std::fmt::Write as _;
use std::io::Read as _;

use excalidraw_crossbuild_core::model::Element;
use excalidraw_crossbuild_core::rough::{
    generate_linear_element_shape, generate_rough_options, get_curve_path_ops,
    get_min_max_xy_from_curve_path_ops, jsmath, Drawable, MathRandom, Op, OpSet, Options, Point,
    RoughGenerator,
};
use serde_json::Value;

fn load(name: &str) -> Value {
    let path = format!("{}/tests/data/rough/{name}", env!("CARGO_MANIFEST_DIR"));
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    let mut text = String::new();
    if name.ends_with(".gz") {
        flate2::read::GzDecoder::new(&bytes[..])
            .read_to_string(&mut text)
            .unwrap();
    } else {
        text = String::from_utf8(bytes).unwrap();
    }
    serde_json::from_str(&text).unwrap()
}

/// A number as `gen.ts` writes it (non-finite values and -0 as strings).
fn num(v: &Value) -> f64 {
    match v {
        Value::Number(n) => n.as_f64().unwrap(),
        Value::String(s) => match s.as_str() {
            "-0" => -0.0,
            "NaN" => f64::NAN,
            "Infinity" => f64::INFINITY,
            "-Infinity" => f64::NEG_INFINITY,
            other => panic!("bad number {other}"),
        },
        other => panic!("bad number {other}"),
    }
}

fn same(a: f64, b: f64) -> bool {
    a.to_bits() == b.to_bits() || (a.is_nan() && b.is_nan())
}

fn points(v: &Value) -> Vec<Point> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|p| [num(&p[0]), num(&p[1])])
        .collect()
}

fn options(v: &Value) -> Option<Options> {
    let m = v.as_object()?;
    let f = |k: &str| m.get(k).map(num);
    let b = |k: &str| m.get(k).map(|v| v.as_bool().unwrap());
    let s = |k: &str| m.get(k).map(|v| v.as_str().unwrap().to_owned());
    let known = [
        "maxRandomnessOffset",
        "roughness",
        "bowing",
        "stroke",
        "strokeWidth",
        "curveFitting",
        "curveTightness",
        "curveStepCount",
        "fill",
        "fillStyle",
        "fillWeight",
        "hachureAngle",
        "hachureGap",
        "simplification",
        "dashOffset",
        "dashGap",
        "zigzagOffset",
        "seed",
        "strokeLineDash",
        "disableMultiStroke",
        "disableMultiStrokeFill",
        "preserveVertices",
        "fillShapeRoughnessGain",
    ];
    for k in m.keys() {
        assert!(
            known.contains(&k.as_str()),
            "option {k} not handled by the test"
        );
    }
    Some(Options {
        max_randomness_offset: f("maxRandomnessOffset"),
        roughness: f("roughness"),
        bowing: f("bowing"),
        stroke: s("stroke"),
        stroke_width: f("strokeWidth"),
        curve_fitting: f("curveFitting"),
        curve_tightness: f("curveTightness"),
        curve_step_count: f("curveStepCount"),
        fill: s("fill"),
        fill_style: s("fillStyle"),
        fill_weight: f("fillWeight"),
        hachure_angle: f("hachureAngle"),
        hachure_gap: f("hachureGap"),
        simplification: f("simplification"),
        dash_offset: f("dashOffset"),
        dash_gap: f("dashGap"),
        zigzag_offset: f("zigzagOffset"),
        seed: f("seed"),
        stroke_line_dash: m
            .get("strokeLineDash")
            .map(|v| v.as_array().unwrap().iter().map(num).collect()),
        disable_multi_stroke: b("disableMultiStroke"),
        disable_multi_stroke_fill: b("disableMultiStrokeFill"),
        preserve_vertices: b("preserveVertices"),
        fill_shape_roughness_gain: f("fillShapeRoughnessGain"),
        ..Options::default()
    })
}

fn call(
    generator: &mut RoughGenerator,
    method: &str,
    args: &[Value],
    options: Option<&Options>,
) -> Drawable {
    let n = |i: usize| num(&args[i]);
    match method {
        "line" => generator.line(n(0), n(1), n(2), n(3), options),
        "rectangle" => generator.rectangle(n(0), n(1), n(2), n(3), options),
        "ellipse" => generator.ellipse(n(0), n(1), n(2), n(3), options),
        "circle" => generator.circle(n(0), n(1), n(2), options),
        "linearPath" => generator.linear_path(&points(&args[0]), options),
        "polygon" => generator.polygon(&points(&args[0]), options),
        "curve" => generator.curve(&points(&args[0]), options),
        "arc" => generator.arc(
            n(0),
            n(1),
            n(2),
            n(3),
            n(4),
            n(5),
            args[6].as_bool().unwrap(),
            options,
        ),
        "path" => generator.path(args[0].as_str().unwrap(), options).unwrap(),
        other => panic!("unknown method {other}"),
    }
}

/// Describes the first difference between the expected sets and ours.
fn diff_sets(expected: &Value, actual: &[OpSet]) -> Option<String> {
    let expected = expected.as_array().unwrap();
    if expected.len() != actual.len() {
        return Some(format!(
            "{} sets, expected {}",
            actual.len(),
            expected.len()
        ));
    }
    for (si, (e, a)) in expected.iter().zip(actual).enumerate() {
        if e["type"].as_str().unwrap() != a.kind.as_str() {
            return Some(format!(
                "set {si}: type {}, expected {}",
                a.kind.as_str(),
                e["type"]
            ));
        }
        let eops = e["ops"].as_array().unwrap();
        for (oi, (eo, ao)) in eops.iter().zip(&a.ops).enumerate() {
            let eo = eo.as_array().unwrap();
            let edata: Vec<f64> = eo[1..].iter().map(num).collect();
            if eo[0].as_str().unwrap() != ao.name()
                || edata.len() != ao.data().len()
                || edata.iter().zip(ao.data()).any(|(x, y)| !same(*x, *y))
            {
                return Some(format!(
                    "set {si} op {oi}: {} {:?}, expected {} {:?}",
                    ao.name(),
                    ao.data(),
                    eo[0],
                    edata
                ));
            }
        }
        if eops.len() != a.ops.len() {
            return Some(format!(
                "set {si}: {} ops, expected {}",
                a.ops.len(),
                eops.len()
            ));
        }
    }
    None
}

/// Cases `gen.ts` flags with `knownDifference` may differ: a path with a
/// single-point subpath, a pattern fill and `simplification < 1` (see the
/// DEVIATION in `RoughGenerator::path`). Upstream rotates the point object,
/// which appears twice in its polygon, twice; the stroke drawn from the
/// filled point sets can then differ in the last bits.
fn known_difference(case: &Value) -> bool {
    case["knownDifference"].as_bool() == Some(true)
}

#[test]
fn generator_matches_upstream() {
    let data = load("generator.json.gz");
    let math_seed = data["mathRandomSeed"].as_i64().unwrap() as i32;
    let cases = data["cases"].as_array().unwrap();
    let mut failures = Vec::new();
    let mut calls = 0;
    let mut known = 0;
    for case in cases {
        let name = case["name"].as_str().unwrap();
        let mut generator = match options(&case["generatorOptions"]) {
            Some(o) => RoughGenerator::with_options(&o),
            None => RoughGenerator::new(),
        };
        generator.default_options.math_random = MathRandom::seeded(math_seed);
        for (c, expected) in case["calls"]
            .as_array()
            .unwrap()
            .iter()
            .zip(case["results"].as_array().unwrap())
        {
            calls += 1;
            let o = options(&c["options"]);
            let d = call(
                &mut generator,
                c["method"].as_str().unwrap(),
                c["args"].as_array().unwrap(),
                o.as_ref(),
            );
            let problem = if d.shape != expected["shape"].as_str().unwrap() {
                Some(format!("shape {}", d.shape))
            } else {
                diff_sets(&expected["sets"], &d.sets)
            };
            if let Some(p) = problem {
                if known_difference(case) {
                    known += 1;
                } else {
                    failures.push(format!("{name}: {p}"));
                }
            }
        }
    }
    assert!(calls > 1000, "only {calls} golden calls");
    // the dedicated case still shows the difference
    assert!(known >= 1, "no known difference left: drop the DEVIATION?");
    assert!(
        failures.is_empty(),
        "{} of {calls} calls differ:\n{}",
        failures.len(),
        failures
            .iter()
            .take(20)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
}

fn options_json(o: &Options) -> Vec<(&'static str, Value)> {
    let mut out = Vec::new();
    let f = |v: f64| Value::from(v);
    let mut put = |k: &'static str, v: Option<Value>| {
        if let Some(v) = v {
            out.push((k, v));
        }
    };
    put("seed", o.seed.map(f));
    put(
        "strokeLineDash",
        o.stroke_line_dash
            .as_ref()
            .map(|d| Value::Array(d.iter().map(|v| f(*v)).collect())),
    );
    put(
        "disableMultiStroke",
        o.disable_multi_stroke.map(Value::from),
    );
    put("strokeWidth", o.stroke_width.map(f));
    put("fillWeight", o.fill_weight.map(f));
    put("hachureGap", o.hachure_gap.map(f));
    put("roughness", o.roughness.map(f));
    put("stroke", o.stroke.clone().map(Value::from));
    put("preserveVertices", o.preserve_vertices.map(Value::from));
    put("fillStyle", o.fill_style.clone().map(Value::from));
    put("fill", o.fill.clone().map(Value::from));
    put("curveFitting", o.curve_fitting.map(f));
    out
}

fn value_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(_), Value::Number(_)) => same(a.as_f64().unwrap(), b.as_f64().unwrap()),
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(p, q)| value_eq(p, q))
        }
        _ => a == b,
    }
}

#[test]
fn elements_match_upstream() {
    let data = load("elements.json");
    let math_seed = data["mathRandomSeed"].as_i64().unwrap() as i32;
    let cases = data["cases"].as_array().unwrap();
    let mut failures = String::new();
    for case in cases {
        let element = Element::from_json(case["element"].clone()).unwrap();
        let label = format!(
            "{} {:?} r={} {} bg={}",
            element.type_name(),
            element.points(),
            element.roughness,
            element.stroke_style,
            element.background_color
        );

        // generateRoughOptions
        let options = generate_rough_options(&element, false).unwrap();
        let ours = options_json(&options);
        let expected = case["options"].as_object().unwrap();
        let ours_keys: Vec<&str> = ours.iter().map(|(k, _)| *k).collect();
        let mut expected_keys: Vec<&str> = expected.keys().map(String::as_str).collect();
        expected_keys.sort();
        let mut sorted = ours_keys.clone();
        sorted.sort();
        if sorted != expected_keys {
            let _ = writeln!(
                failures,
                "{label}: option keys {sorted:?}, expected {expected_keys:?}"
            );
            continue;
        }
        for (k, v) in &ours {
            if !value_eq(v, &expected[*k]) {
                let _ = writeln!(
                    failures,
                    "{label}: option {k} = {v}, expected {}",
                    expected[*k]
                );
            }
        }

        // the shape, from the same call shape.ts / bounds.ts make
        let mut generator = RoughGenerator::new();
        generator.default_options.math_random = MathRandom::seeded(math_seed);
        let c = &case["call"];
        let d = call(
            &mut generator,
            c["method"].as_str().unwrap(),
            c["args"].as_array().unwrap(),
            Some(&options),
        );
        if let Some(p) = diff_sets(&case["sets"], &d.sets) {
            let _ = writeln!(failures, "{label}: {p}");
            continue;
        }
        if element.is_linear() {
            let shape = generate_linear_element_shape(&element).unwrap();
            assert_eq!(shape.sets, d.sets, "{label}: generate_linear_element_shape");
        }

        // getMinMaxXYFromCurvePathOps, plain and rotated as in
        // getLinearElementRotatedBounds
        let ops: &[Op] = get_curve_path_ops(&d);
        let bounds = get_min_max_xy_from_curve_path_ops(ops, None);
        let cx = element.x + element.width / 2.0;
        let cy = element.y + element.height / 2.0;
        let (x0, y0, angle) = (element.x, element.y, element.angle);
        // pointRotateRads
        let rotate = move |[x, y]: Point| -> Point {
            let (x, y) = (x0 + x, y0 + y);
            if angle == 0.0 {
                return [x, y];
            }
            [
                (x - cx) * jsmath::cos(angle) - (y - cy) * jsmath::sin(angle) + cx,
                (x - cx) * jsmath::sin(angle) + (y - cy) * jsmath::cos(angle) + cy,
            ]
        };
        let rotated = get_min_max_xy_from_curve_path_ops(ops, Some(&rotate));
        for (what, ours, expected) in [
            ("bounds", bounds, &case["bounds"]),
            ("rotated", rotated, &case["rotatedBounds"]),
        ] {
            let expected: Vec<f64> = expected.as_array().unwrap().iter().map(num).collect();
            if !ours.iter().zip(&expected).all(|(a, b)| same(*a, *b)) {
                let _ = writeln!(failures, "{label}: {what} {ours:?}, expected {expected:?}");
            }
        }
    }
    assert!(cases.len() > 100);
    assert!(failures.is_empty(), "{failures}");
}

/// `fills.test.ts`: pattern fills leave the caller's points untouched.
#[test]
fn pattern_fills_leave_points_untouched() {
    let points: Vec<Point> = vec![[0.0, 0.0], [150.0, -40.0], [120.0, 130.0], [-60.0, 90.0]];
    let before = points.clone();
    let mut generator = RoughGenerator::new();
    for fill_style in ["hachure", "cross-hatch", "zigzag", "dashed"] {
        let o = Options {
            seed: Some(1.0),
            fill: Some("red".into()),
            fill_style: Some(fill_style.into()),
            ..Options::default()
        };
        generator.polygon(&points, Some(&o));
    }
    assert_eq!(points, before);
}

#[test]
fn ops_to_path_formats_like_js() {
    let generator = RoughGenerator::new();
    let set = OpSet::path(vec![
        Op::Move([1.0, -0.5]),
        Op::BCurveTo([0.1 + 0.2, 2.0, 3.0, 4.0, 5.0, 1e21]),
        Op::LineTo([7.0, 8.0]),
    ]);
    assert_eq!(
        generator.ops_to_path(&set, None),
        "M1 -0.5 C0.30000000000000004 2, 3 4, 5 1e+21 L7 8"
    );
    assert_eq!(
        generator.ops_to_path(&set, Some(2)),
        "M1 -0.5 C0.3 2, 3 4, 5 1e+21 L7 8"
    );
}
