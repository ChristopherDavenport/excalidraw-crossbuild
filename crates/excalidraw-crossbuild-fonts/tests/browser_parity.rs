//! Compares `FontMeasurer` with canvas `measureText` widths measured in real
//! browsers (tests/browser/measure.mjs writes tests/data/*.json).
//!
//! Only cases whose every character is drawn with a bundled font named in
//! the font string count: the browsers drew the rest with system fonts
//! (`sans-serif`, emoji), and CJK needs the `cjk` feature. Run with
//! `--nocapture` for the per-engine report.

use excalidraw_crossbuild_fonts::{Engine, FontMeasurer};
use serde_json::Value;

struct Report {
    total: usize,
    exact: usize,
    skipped: usize,
    max_dev: f64,
    worst: String,
}

fn load(name: &str) -> Value {
    let path = format!("{}/tests/data/{name}.json", env!("CARGO_MANIFEST_DIR"));
    serde_json::from_str(&std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}")))
        .unwrap()
}

/// Compares the cases `filter` accepts (by font size).
fn compare(name: &str, engine: Engine, filter: impl Fn(f64) -> bool) -> Report {
    let corpus = load("corpus");
    let data = load(name);
    let m = FontMeasurer::with_engine(engine);
    let mut r = Report {
        total: 0,
        exact: 0,
        skipped: 0,
        max_dev: 0.0,
        worst: String::new(),
    };
    let fonts = corpus["fonts"].as_array().unwrap();
    let sizes = corpus["sizes"].as_array().unwrap();
    let texts = corpus["texts"].as_array().unwrap();
    for (fi, family) in fonts.iter().enumerate() {
        for (si, size) in sizes.iter().enumerate() {
            if !filter(size.as_f64().unwrap()) {
                continue;
            }
            let font = format!("{size}px {}", family.as_str().unwrap());
            for (ti, text) in texts.iter().enumerate() {
                let text = text.as_str().unwrap();
                if !m.covers(text, &font) {
                    r.skipped += 1;
                    continue;
                }
                // stored as the shortest decimal of the browser's f32
                let want = f64::from(data["widths"][fi][si][ti].as_f64().unwrap() as f32);
                let got = m.measure(text, &font);
                r.total += 1;
                let dev = (got - want).abs();
                if dev == 0.0 {
                    r.exact += 1;
                } else if dev > r.max_dev {
                    r.max_dev = dev;
                    r.worst = format!("{font} {text:?}: got {got}, browser {want}");
                }
            }
        }
    }
    let version = data["version"].as_str().unwrap_or("?");
    println!(
        "{name} {version} vs {engine:?}: {}/{} exact ({:.2}%), max deviation {:.6} px{}; {} uncovered cases skipped",
        r.exact,
        r.total,
        100.0 * r.exact as f64 / r.total as f64,
        r.max_dev,
        if r.worst.is_empty() { String::new() } else { format!(" ({})", r.worst) },
        r.skipped
    );
    r
}

/// Sizes no engine represents exactly (not a multiple of 1/64 px), such as
/// the 100/7 px of zoomed or scaled text.
fn fractional(size: f64) -> bool {
    (size * 64.0).fract() != 0.0
}

/// Every case, then the fractional sizes alone, must match the browser.
fn assert_parity(name: &str, engine: Engine) {
    for (filter, min_total) in [
        (None, 20_000),
        (Some(fractional as fn(f64) -> bool), 10_000),
    ] {
        let r = compare(name, engine, |s| filter.is_none_or(|f| f(s)));
        assert!(r.total > min_total);
        assert!(r.exact as f64 >= 0.999 * r.total as f64, "{}", r.worst);
        assert!(r.max_dev < 0.001, "{}", r.worst);
    }
}

#[test]
fn chromium() {
    assert_parity("chromium", Engine::Chromium);
}

#[test]
fn webkit() {
    assert_parity("webkit", Engine::WebKit);
}

#[test]
fn firefox() {
    assert_parity("firefox", Engine::Firefox);
}

#[test]
fn engines_against_each_other() {
    // how far the rules of one engine are from another's browser: what an
    // app picking one engine gets in the others
    compare("webkit", Engine::Chromium, |_| true);
    compare("chromium", Engine::WebKit, |_| true);
}
