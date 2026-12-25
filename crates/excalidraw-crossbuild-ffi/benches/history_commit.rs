//! Measures one small undoable edit (`update_element` of one element's
//! `strokeColor`, `Immediately`) on a generated 2,000-element scene, and
//! the parts of its store commit.
//!
//! Run with `cargo bench -p excalidraw-crossbuild-ffi --bench history_commit`.
//! Times are in milliseconds, median and p90 over `RUNS` runs after
//! `WARMUP` untimed runs.

#[path = "../../excalidraw-crossbuild-core/tests/support/scene_gen.rs"]
mod scene_gen;

use std::hint::black_box;
use std::time::{Duration, Instant};

use excalidraw_crossbuild_core::env::SystemEnv;
use excalidraw_crossbuild_core::history::types::default_history_app_state;
use excalidraw_crossbuild_core::history::{elements_map, CaptureUpdateAction, History, Store};
use excalidraw_crossbuild_core::model::Element;
use excalidraw_crossbuild_core::mutate;
use excalidraw_crossbuild_core::restore::{load_scene, RestoreOptions};
use excalidraw_crossbuild_ffi::{ExcalidrawDocument, UndoCapture};
use excalidraw_crossbuild_fonts::FontMeasurer;
use serde_json::Value;

const ELEMENTS: usize = 2000;
const SEED: u64 = 7;
const WARMUP: usize = 5;
const RUNS: usize = 100;

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1e3
}

/// Median and p90 of `f` over `RUNS` runs after `WARMUP` untimed ones.
fn measure<T>(mut f: impl FnMut(usize) -> T) -> (f64, f64) {
    for i in 0..WARMUP {
        black_box(f(i));
    }
    let mut samples: Vec<f64> = (0..RUNS)
        .map(|i| {
            let t = Instant::now();
            let out = f(WARMUP + i);
            let elapsed = ms(t.elapsed());
            black_box(out);
            elapsed
        })
        .collect();
    samples.sort_by(f64::total_cmp);
    let at = |q: f64| samples[((samples.len() - 1) as f64 * q).round() as usize];
    (at(0.5), at(0.9))
}

fn row(label: &str, (median, p90): (f64, f64)) {
    println!("  {label:<46} {median:>10.3} {p90:>10.3}");
}

fn color(i: usize) -> &'static str {
    if i % 2 == 0 {
        "#e03131"
    } else {
        "#1971c2"
    }
}

fn main() {
    let scene = scene_gen::generate_scene(ELEMENTS, SEED);
    let bytes = serde_json::to_vec(&scene).expect("scene serializes");
    let fm = FontMeasurer::new();
    let mut env = SystemEnv::default();
    let mut elements: Vec<Element> =
        load_scene(&bytes, None, RestoreOptions::default(), &fm, &mut env)
            .expect("generated scene restores")
            .elements;
    let id = elements[ELEMENTS / 2].id.clone();
    println!(
        "scene: {} elements, seed {SEED}; {RUNS} runs after {WARMUP} warm-up runs; ms (median / p90)",
        elements.len()
    );

    let doc = ExcalidrawDocument::open(bytes.clone(), None).expect("document opens");
    row(
        "ExcalidrawDocument::update_element, Immediately",
        measure(|i| {
            doc.update_element(
                id.clone(),
                format!(r#"{{"strokeColor":"{}"}}"#, color(i)),
                Some(UndoCapture::Immediately),
            )
            .expect("update applies")
        }),
    );

    println!("  breakdown:");
    row(
        "elements_map (scene -> SceneElementsMap)",
        measure(|_| elements_map(&elements)),
    );
    let app_state = default_history_app_state();
    let mut store = Store::new();
    let mut history = History::new();
    store.schedule_action(CaptureUpdateAction::Immediately);
    store.commit(
        Some(&elements),
        Some(&app_state),
        Some(&mut history),
        &mut env,
    );
    row(
        "Store::commit, Immediately, scene unchanged",
        measure(|_| {
            store.schedule_action(CaptureUpdateAction::Immediately);
            store.commit(
                Some(&elements),
                Some(&app_state),
                Some(&mut history),
                &mut env,
            );
        }),
    );
    let index = ELEMENTS / 2;
    row(
        "mutate + Store::commit, Immediately, one change",
        measure(|i| {
            let mut updates = serde_json::Map::new();
            updates.insert("strokeColor".into(), Value::String(color(i).into()));
            mutate::mutate_element_json(&mut elements[index], &mut env, &updates)
                .expect("update applies");
            store.schedule_action(CaptureUpdateAction::Immediately);
            store.commit(
                Some(&elements),
                Some(&app_state),
                Some(&mut history),
                &mut env,
            );
        }),
    );
}
