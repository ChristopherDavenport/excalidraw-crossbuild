//! The freedraw stroke outlines against the real JS packages:
//! perfect-freehand 1.2.0 (`getStrokePoints`, `getStroke`) and
//! `@excalidraw/laser-pointer` (`getStrokeOutline`), on random walks of 0 to
//! 80 points with every option perfect-freehand has (tapers, caps, easings,
//! simulated and real pressure). Data: tests/data/freehand (see gen/gen.ts).
//! Results must be bit-identical.

use std::io::Read;

use excalidraw_crossbuild_core::geometry::laser_pointer::{LaserPointer, SizeMappingDetails};
use excalidraw_crossbuild_core::geometry::perfect_freehand::{
    get_stroke, get_stroke_points, CapOptions, InputPoint, StrokeOptions,
};
use excalidraw_crossbuild_core::rough::jsmath;
use serde_json::Value;

fn load() -> Value {
    let path = format!(
        "{}/tests/data/freehand/cases.json.gz",
        env!("CARGO_MANIFEST_DIR")
    );
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    let mut text = String::new();
    flate2::read::GzDecoder::new(&bytes[..])
        .read_to_string(&mut text)
        .unwrap();
    serde_json::from_str(&text).unwrap()
}

fn num(v: &Value) -> f64 {
    match v {
        Value::Number(n) => n.as_f64().unwrap(),
        Value::String(s) => match s.as_str() {
            "NaN" => f64::NAN,
            "Infinity" => f64::INFINITY,
            "-Infinity" => f64::NEG_INFINITY,
            _ => panic!("bad number {s}"),
        },
        _ => panic!("bad number {v}"),
    }
}

fn same(a: f64, b: f64) -> bool {
    a.to_bits() == b.to_bits() || (a.is_nan() && b.is_nan())
}

fn easing(name: &str) -> fn(f64) -> f64 {
    match name {
        "linear" => |t| t,
        "easeOutSine" => |t| jsmath::sin((t * std::f64::consts::PI) / 2.0),
        "easeInQuad" => |t| t * t,
        "easeOutCubic" => |t| {
            let t = t - 1.0;
            t * t * t + 1.0
        },
        _ => panic!("unknown easing {name}"),
    }
}

fn cap(v: Option<&Value>) -> CapOptions {
    let Some(v) = v else {
        return CapOptions::default();
    };
    CapOptions {
        cap: v["cap"].as_bool().unwrap(),
        taper: match v.get("taper") {
            None => None,
            Some(Value::Bool(true)) => Some(f64::INFINITY),
            Some(Value::Bool(false)) => Some(0.0),
            Some(t) => Some(num(t)),
        },
        easing: Some(easing(v["easing"].as_str().unwrap())),
    }
}

fn input_points(v: &Value) -> Vec<InputPoint> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|p| {
            let p = p.as_array().unwrap();
            [num(&p[0]), num(&p[1]), p.get(2).map_or(f64::NAN, num)]
        })
        .collect()
}

#[test]
fn perfect_freehand_matches_js() {
    let data = load();
    let cases = data["freehand"].as_array().unwrap();
    assert!(cases.len() >= 100);
    for (i, c) in cases.iter().enumerate() {
        let o = &c["options"];
        let options = StrokeOptions {
            size: num(&o["size"]),
            thinning: num(&o["thinning"]),
            smoothing: num(&o["smoothing"]),
            streamline: num(&o["streamline"]),
            easing: Some(easing(o["easing"].as_str().unwrap())),
            simulate_pressure: o["simulatePressure"].as_bool().unwrap(),
            last: o["last"].as_bool().unwrap(),
            start: cap(o.get("start")),
            end: cap(o.get("end")),
        };
        let points = input_points(&c["points"]);

        let sp = get_stroke_points(&points, &options);
        let exp_sp = c["strokePoints"].as_array().unwrap();
        assert_eq!(sp.len(), exp_sp.len(), "case {i}: stroke point count");
        for (j, (g, e)) in sp.iter().zip(exp_sp).enumerate() {
            let e: Vec<f64> = e.as_array().unwrap().iter().map(num).collect();
            let got = [
                g.point[0],
                g.point[1],
                g.pressure,
                g.distance,
                g.running_length,
            ];
            assert!(
                got.iter().zip(&e).all(|(a, b)| same(*a, *b)),
                "case {i} stroke point {j}: got {got:?}, expected {e:?}"
            );
        }

        let stroke = get_stroke(&points, &options);
        let exp: Vec<[f64; 2]> = c["stroke"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| [num(&p[0]), num(&p[1])])
            .collect();
        assert_eq!(stroke.len(), exp.len(), "case {i}: outline length");
        for (j, (g, e)) in stroke.iter().zip(&exp).enumerate() {
            assert!(
                same(g[0], e[0]) && same(g[1], e[1]),
                "case {i} outline point {j}: got {g:?}, expected {e:?}"
            );
        }
    }
}

#[test]
fn laser_pointer_matches_js() {
    let data = load();
    let cases = data["laser"].as_array().unwrap();
    for (i, c) in cases.iter().enumerate() {
        let points = input_points(&c["points"]);
        if points.is_empty() {
            continue;
        }
        let mut lp = LaserPointer::new(
            num(&c["size"]),
            num(&c["streamline"]),
            |d: SizeMappingDetails| jsmath::max(0.1, d.pressure),
        );
        for p in &points {
            lp.add_point([p[0], p[1], if p[2].is_nan() { 1.0 } else { p[2] }]);
        }
        let got = lp.get_stroke_outline();
        let exp = c["outline"].as_array().unwrap();
        assert_eq!(got.len(), exp.len(), "case {i}: outline length");
        for (j, (g, e)) in got.iter().zip(exp).enumerate() {
            let e: Vec<f64> = e.as_array().unwrap().iter().map(num).collect();
            assert!(
                g.iter().zip(&e).all(|(a, b)| same(*a, *b)),
                "case {i} outline point {j}: got {g:?}, expected {e:?}"
            );
        }
    }
}
