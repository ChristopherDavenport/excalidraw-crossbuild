//! Measures building the display list of a generated 2,000-element scene,
//! and a drag over it, with and without the display-list cache, and with a
//! `DisplayListSession` sending only the changed items.
//!
//! Run with `cargo bench -p excalidraw-crossbuild-ffi --bench display_list`.
//! Times are in milliseconds, median and p90 over `RUNS` runs after
//! `WARMUP` untimed runs. Times exclude dropping the result, which the
//! caller does after the timer stops.

#[path = "../../excalidraw-crossbuild-core/tests/support/scene_gen.rs"]
mod scene_gen;

use std::collections::BTreeMap;
use std::hint::black_box;
use std::sync::Arc;
use std::time::{Duration, Instant};

use excalidraw_crossbuild_core::env::SystemEnv;
use excalidraw_crossbuild_core::geometry::bounds::get_common_bounds;
use excalidraw_crossbuild_core::geometry::freedraw::get_freedraw_outline_points;
use excalidraw_crossbuild_core::history::types::default_history_app_state;
use excalidraw_crossbuild_core::history::{CaptureUpdateAction, History, Store};
use excalidraw_crossbuild_core::model::{Element, ElementData};
use excalidraw_crossbuild_core::mutate;
use excalidraw_crossbuild_core::render::display_list::{
    build_display_list, build_display_list_cached, drawable_primitives, stroke_outline_commands,
    DisplayListCache, DisplayListConfig, Primitive,
};
use excalidraw_crossbuild_core::render::shape::{
    generate_element_shape, get_svg_path_from_stroke, ElementShape, FreedrawShape, ShapeConfig,
};
use excalidraw_crossbuild_core::restore::{load_scene, RestoreOptions};
use excalidraw_crossbuild_ffi::{
    Bounds, DisplayList as FfiDisplayList, ExcalidrawDocument, PointerAction, PointerKind,
    PointerModifiers,
};
use excalidraw_crossbuild_fonts::FontMeasurer;
use serde_json::Value;

const ELEMENTS: usize = 2000;
const SEED: u64 = 7;
const WARMUP: usize = 3;
const RUNS: usize = 30;
const DRAG_STEPS: usize = 60;
const BACKGROUND: &str = "#ffffff";

/// Median and 90th percentile, in milliseconds.
#[derive(Clone, Copy)]
struct Stat {
    median: f64,
    p90: f64,
}

fn stat(mut ms: Vec<f64>) -> Stat {
    ms.sort_by(f64::total_cmp);
    let at = |q: f64| ms[((ms.len() - 1) as f64 * q).round() as usize];
    Stat {
        median: at(0.5),
        p90: at(0.9),
    }
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1e3
}

/// Times `f` over `RUNS` runs after `WARMUP` untimed ones. The result is
/// returned from `f` so it is dropped after each timer stops.
fn measure<T>(mut f: impl FnMut() -> T) -> Stat {
    for _ in 0..WARMUP {
        black_box(f());
    }
    let samples = (0..RUNS)
        .map(|_| {
            let t = Instant::now();
            let out = f();
            let elapsed = ms(t.elapsed());
            black_box(out);
            elapsed
        })
        .collect();
    stat(samples)
}

fn row(label: &str, s: Stat) {
    println!("  {:<34} {:>10.3} {:>10.3}", label, s.median, s.p90);
}

/// The number of primitives a shape paints (with the path work
/// `build_display_list` does on the shape's parts).
fn paint_count(shape: &ElementShape) -> usize {
    match shape {
        ElementShape::None => 0,
        ElementShape::Single(d) => drawable_primitives(d).len(),
        ElementShape::Linear(ds) => ds.iter().map(|d| drawable_primitives(d).len()).sum(),
        ElementShape::Freedraw(parts) => parts
            .iter()
            .map(|part| match part {
                FreedrawShape::Fill(d) => drawable_primitives(d).len(),
                FreedrawShape::Stroke { outline } => {
                    black_box(stroke_outline_commands(outline));
                    1
                }
            })
            .sum(),
    }
}

/// The shape of an element with `"id"` and `"x"`, `"y"`, `"width"`,
/// `"height"`: its center, from the generated JSON.
fn center_of(el: &Value) -> (f64, f64) {
    let f = |k: &str| el[k].as_f64().unwrap_or(0.0);
    (f("x") + f("width") / 2.0, f("y") + f("height") / 2.0)
}

fn modifiers() -> PointerModifiers {
    PointerModifiers {
        shift: false,
        ctrl_or_cmd: false,
        alt: false,
    }
}

/// Whether a pointer down at the center of `el` (JSON) starts dragging it
/// alone (no arrow or other element on top of its center). Cancels the
/// gesture either way.
fn grabs(doc: &ExcalidrawDocument, el: &Value) -> bool {
    let (cx, cy) = center_of(el);
    doc.clear_selection();
    let action = doc.pointer_down(cx, cy, PointerKind::Mouse, modifiers(), 0.5);
    // a press on an element returns `None` and selects it; the drag starts
    // with the first move
    let ok = matches!(action, PointerAction::None | PointerAction::Drag)
        && doc.selection().element_ids == [el["id"].as_str().unwrap_or_default()];
    doc.pointer_cancel(cx, cy).expect("pointer_cancel");
    doc.clear_selection();
    ok
}

/// A 1400x900 viewport (a desktop browser window at zoom 1) centred on
/// scene point (x, y).
fn viewport_at(x: f64, y: f64) -> Bounds {
    Bounds {
        x1: x - 700.0,
        y1: y - 450.0,
        x2: x + 700.0,
        y2: y + 450.0,
    }
}

/// What [`drag`] measured, per step.
struct DragStats {
    moves: Stat,
    lists: Stat,
    uncached: Stat,
    culled: Stat,
    /// `session.update(None)` after each move.
    updates: Stat,
    /// The UniFFI lowering of `display_list(false)`'s result and of the
    /// session's delta.
    lower_list: Stat,
    lower_delta: Stat,
    /// Items in the delta's `changed` (min, max) and its `order`; the
    /// lowered sizes in bytes (medians).
    changed: (usize, usize),
    order: usize,
    list_bytes: usize,
    delta_bytes: usize,
    /// How far the element moved in the document.
    moved: f64,
}

/// The UniFFI lowering of `value` into a `RustBuffer`: its time in ms and
/// the buffer's length.
fn lower<T: uniffi::Lower<(), FfiType = uniffi::RustBuffer>>(value: T) -> (f64, usize) {
    let t = Instant::now();
    let buf = T::lower(value);
    let elapsed = ms(t.elapsed());
    let len = buf.len();
    buf.destroy();
    (elapsed, len)
}

fn median_usize(mut v: Vec<usize>) -> usize {
    v.sort_unstable();
    v[v.len() / 2]
}

/// Drags the rectangle `el` (JSON) by `DRAG_STEPS` small steps, timing each
/// `pointer_move` and, after it: `display_list(false)` (whole, then its
/// lowering), uncached, culled to [`viewport_at`] the element, and a
/// `DisplayListSession`'s `update(None)` (then its lowering). The session
/// is made, and its first (full) update taken, before the drag.
fn drag(doc: &Arc<ExcalidrawDocument>, el: &Value) -> DragStats {
    let id = el["id"].as_str().unwrap_or_default().to_owned();
    let (cx, cy) = center_of(el);
    let session = Arc::clone(doc).display_list_session(false);
    assert!(session.update(None).reset);
    doc.clear_selection();
    doc.pointer_down(cx, cy, PointerKind::Mouse, modifiers(), 0.5);
    let mut moves = Vec::with_capacity(DRAG_STEPS);
    let mut lists = Vec::with_capacity(DRAG_STEPS);
    let mut uncached = Vec::with_capacity(DRAG_STEPS);
    let mut culled = Vec::with_capacity(DRAG_STEPS);
    let mut updates = Vec::with_capacity(DRAG_STEPS);
    let mut lower_list = Vec::with_capacity(DRAG_STEPS);
    let mut lower_delta = Vec::with_capacity(DRAG_STEPS);
    let mut changed = Vec::with_capacity(DRAG_STEPS);
    let mut order = Vec::with_capacity(DRAG_STEPS);
    let mut list_bytes = Vec::with_capacity(DRAG_STEPS);
    let mut delta_bytes = Vec::with_capacity(DRAG_STEPS);
    let (mut lx, mut ly) = (cx, cy);
    for i in 1..=DRAG_STEPS {
        lx = cx + 3.0 * i as f64;
        ly = cy + 2.0 * i as f64;
        let t = Instant::now();
        let action = doc
            .pointer_move(lx, ly, modifiers(), 0.5)
            .expect("pointer_move");
        moves.push(ms(t.elapsed()));
        drop(action);
        let t = Instant::now();
        let list = doc.display_list(false, None);
        lists.push(ms(t.elapsed()));
        let (elapsed, bytes) = lower(list);
        lower_list.push(elapsed);
        list_bytes.push(bytes);
        let t = Instant::now();
        let delta = session.update(None);
        updates.push(ms(t.elapsed()));
        assert!(!delta.reset);
        changed.push(delta.changed.len());
        order.push(delta.order.len());
        let (elapsed, bytes) = lower(delta);
        lower_delta.push(elapsed);
        delta_bytes.push(bytes);
        let t = Instant::now();
        let list = doc.display_list_uncached(false, None);
        uncached.push(ms(t.elapsed()));
        drop(list);
        let t = Instant::now();
        let list = doc.display_list(false, Some(viewport_at(lx, ly)));
        culled.push(ms(t.elapsed()));
        drop(list);
    }
    doc.pointer_up(lx, ly, modifiers()).expect("pointer_up");
    let after: Value = serde_json::from_str(
        &doc.element_json(id)
            .expect("the dragged element is in the scene"),
    )
    .expect("element JSON");
    DragStats {
        moves: stat(moves),
        lists: stat(lists),
        uncached: stat(uncached),
        culled: stat(culled),
        updates: stat(updates),
        lower_list: stat(lower_list),
        lower_delta: stat(lower_delta),
        changed: (
            changed.iter().copied().min().unwrap_or(0),
            changed.iter().copied().max().unwrap_or(0),
        ),
        order: median_usize(order),
        list_bytes: median_usize(list_bytes),
        delta_bytes: median_usize(delta_bytes),
        moved: after["x"].as_f64().unwrap_or(0.0) - el["x"].as_f64().unwrap_or(0.0),
    }
}

fn main() {
    let scene = scene_gen::generate_scene(ELEMENTS, SEED);
    let bytes = serde_json::to_vec(&scene).expect("scene serializes");
    let json_elements = scene["elements"].as_array().expect("elements array");

    let fm = FontMeasurer::new();
    let mut env = SystemEnv::default();
    let loaded = load_scene(&bytes, None, RestoreOptions::default(), &fm, &mut env)
        .expect("generated scene restores");
    let elements: Vec<Element> = loaded.elements;
    let doc = Arc::new(ExcalidrawDocument::open(bytes.clone(), None).expect("document opens"));

    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for el in elements.iter().filter(|e| !e.is_deleted) {
        *counts.entry(el.data.type_name().to_owned()).or_default() += 1;
    }
    println!(
        "scene: {} elements, seed {SEED}; {RUNS} runs after {WARMUP} warm-up runs; times in ms (median / p90)",
        elements.len()
    );
    let mix: Vec<String> = counts.iter().map(|(k, v)| format!("{k} {v}")).collect();
    println!("types: {}", mix.join(", "));
    println!();

    let config = DisplayListConfig::default();
    let shape_cfg = ShapeConfig {
        is_exporting: config.is_exporting,
        canvas_background_color: config.canvas_background_color.clone(),
        embeds_validation_status: None,
        dark: false,
    };

    // A. Full build
    println!("A. full build (median / p90, ms)");
    let full = measure(|| build_display_list(&elements, BACKGROUND, &config, &fm, &mut env));
    let dl = build_display_list(&elements, BACKGROUND, &config, &fm, &mut env);
    let items = dl.items.len();
    let primitives: usize = dl.items.iter().map(|i| i.primitives.len()).sum();
    let path_commands: usize = dl
        .items
        .iter()
        .flat_map(|i| i.primitives.iter())
        .map(|p| match p {
            Primitive::Path { commands, .. } => commands.len(),
            _ => 0,
        })
        .sum();
    row("(a) build_display_list", full);

    // Cached builds (`DisplayListCache`): (a2) a new cache each run, (a3) one
    // cache and an unchanged scene, (a4) one rectangle moved before each build.
    row(
        "(a2) build_display_list_cached, cold",
        measure(|| {
            let mut cache = DisplayListCache::new();
            let list = build_display_list_cached(
                &elements, BACKGROUND, &config, &fm, &mut env, &mut cache,
            );
            (list, cache)
        }),
    );
    let mut warm = DisplayListCache::new();
    build_display_list_cached(&elements, BACKGROUND, &config, &fm, &mut env, &mut warm);
    row(
        "(a3) build_display_list_cached, warm",
        measure(|| {
            build_display_list_cached(&elements, BACKGROUND, &config, &fm, &mut env, &mut warm)
        }),
    );
    // The timed closure includes the one-field edit (`mutate_element`), which
    // is a few microseconds next to the build.
    let mut moved = elements.clone();
    let rect = moved
        .iter()
        .position(|e| matches!(e.data, ElementData::Rectangle))
        .expect("the scene has a rectangle");
    let mut moved_cache = DisplayListCache::new();
    build_display_list_cached(&moved, BACKGROUND, &config, &fm, &mut env, &mut moved_cache);
    row(
        "(a4) cached, one element moved",
        measure(|| {
            mutate::mutate_element(&mut moved[rect], &mut env, |e| e.x += 1.0);
            build_display_list_cached(&moved, BACKGROUND, &config, &fm, &mut env, &mut moved_cache)
        }),
    );

    // The cache's hit test compares each element with its cached copy.
    let copies = elements.clone();
    row(
        "(a5) Element == on every element",
        measure(|| elements.iter().zip(&copies).filter(|(a, b)| a == b).count()),
    );

    println!("  (b) per type: generate_element_shape, then drawable_primitives + outline paths");
    println!(
        "  {:<34} {:>10} {:>10} {:>10} {:>10}",
        "type", "generate", "p90", "paint", "p90"
    );
    let mut sum_generate = 0.0;
    let mut sum_paint = 0.0;
    for (kind, refs) in group_by_type(&elements) {
        let generate = measure(|| {
            refs.iter()
                .map(|el| generate_element_shape(el, &shape_cfg))
                .collect::<Vec<_>>()
        });
        let shapes: Vec<ElementShape> = refs
            .iter()
            .map(|el| generate_element_shape(el, &shape_cfg))
            .collect();
        let paint = measure(|| shapes.iter().map(paint_count).sum::<usize>());
        sum_generate += generate.median;
        sum_paint += paint.median;
        println!(
            "  {:<34} {:>10.3} {:>10.3} {:>10.3} {:>10.3}  ({} elements)",
            kind,
            generate.median,
            generate.p90,
            paint.median,
            paint.p90,
            refs.len()
        );
    }
    println!(
        "  {:<34} {:>10.3} {:>10} {:>10.3}",
        "sum over types (medians)", sum_generate, "", sum_paint
    );
    // Freedraw's parts: the outline (perfect-freehand / laser pointer) and
    // the SVG path string `generate_element_shape` also builds for export.
    let freedraws: Vec<&Element> = elements
        .iter()
        .filter(|e| !e.is_deleted && matches!(e.data, ElementData::Freedraw(_)))
        .collect();
    let outlines: Vec<_> = freedraws
        .iter()
        .map(|e| get_freedraw_outline_points(e))
        .collect();
    row(
        "freedraw: outline points",
        measure(|| {
            freedraws
                .iter()
                .map(|e| get_freedraw_outline_points(e))
                .collect::<Vec<_>>()
        }),
    );
    row(
        "freedraw: SVG path string",
        measure(|| {
            outlines
                .iter()
                .map(|o| get_svg_path_from_stroke(o))
                .collect::<Vec<_>>()
        }),
    );
    println!(
        "  freedraw outline points: {} total",
        outlines.iter().map(Vec::len).sum::<usize>()
    );
    let texts: Vec<Element> = elements
        .iter()
        .filter(|e| !e.is_deleted && matches!(e.data, ElementData::Text(_)))
        .cloned()
        .collect();
    let text_build = measure(|| build_display_list(&texts, BACKGROUND, &config, &fm, &mut env));
    row(&format!("text only ({} elements)", texts.len()), text_build);
    println!();

    let core_list = build_display_list(&elements, BACKGROUND, &config, &fm, &mut env);
    println!("  (c) core DisplayList -> FFI DisplayList (From)");
    let mut conv = Vec::with_capacity(RUNS);
    for run in 0..WARMUP + RUNS {
        let input = core_list.clone();
        let t = Instant::now();
        let out: FfiDisplayList = input.into();
        let elapsed = ms(t.elapsed());
        drop(out);
        if run >= WARMUP {
            conv.push(elapsed);
        }
    }
    row("(c) core -> FFI conversion", stat(conv));

    println!("  (d) UniFFI lower of the FFI DisplayList into a RustBuffer");
    let ffi_list: FfiDisplayList = core_list.clone().into();
    let mut lowered = Vec::with_capacity(RUNS);
    let mut buffer_len = 0;
    for run in 0..WARMUP + RUNS {
        let input = ffi_list.clone();
        let t = Instant::now();
        let buf = <FfiDisplayList as uniffi::Lower<()>>::lower(input);
        let elapsed = ms(t.elapsed());
        buffer_len = buf.len();
        buf.destroy();
        if run >= WARMUP {
            lowered.push(elapsed);
        }
    }
    row(&format!("(d) lower ({buffer_len} bytes)"), stat(lowered));

    println!("  (e) ExcalidrawDocument::display_list, end to end");
    row(
        "(e) display_list(false)",
        measure(|| doc.display_list(false, None)),
    );
    row(
        "(e) display_list(true)",
        measure(|| doc.display_list(true, None)),
    );
    row(
        "(e) display_list_uncached(false)",
        measure(|| doc.display_list_uncached(false, None)),
    );
    let [sx1, sy1, _, _] = get_common_bounds(&elements, None);
    let window = viewport_at(sx1 + 700.0, sy1 + 450.0);
    let in_view = doc.display_list(false, Some(window)).items.len();
    row(
        &format!("(e) 1400x900 viewport ({in_view} items)"),
        measure(|| doc.display_list(false, Some(window))),
    );
    println!();
    println!("display list: {items} items, {primitives} primitives, {path_commands} path commands");
    println!();

    // B. Drag one element
    println!("B. drag one rectangle, {DRAG_STEPS} steps (median / p90, ms)");
    let rects: Vec<&Value> = json_elements
        .iter()
        .filter(|e| e["type"] == "rectangle" && e["backgroundColor"] != "transparent")
        .collect();
    let with_arrows = rects.iter().find(|e| {
        e["boundElements"]
            .as_array()
            .is_some_and(|b| b.iter().any(|x| x["type"] == "arrow"))
            && grabs(&doc, e)
    });
    let without_arrows = rects
        .iter()
        .find(|e| e["boundElements"].is_null() && grabs(&doc, e));
    let mut drag_stat = None;
    for (label, pick) in [
        ("with bound arrows", with_arrows),
        ("without arrows", without_arrows),
    ] {
        let Some(el) = pick else {
            println!("  no filled rectangle {label} in the scene");
            continue;
        };
        let d = drag(&doc, el);
        println!(
            "  {label} (moved {:.0} px in x): pointer_move, then display_list",
            d.moved
        );
        row("pointer_move", d.moves);
        row("display_list(false) after each move", d.lists);
        row(
            &format!("  lower it ({} bytes)", d.list_bytes),
            d.lower_list,
        );
        row("session.update(None), same", d.updates);
        println!(
            "    (changed {}..={} of {} items)",
            d.changed.0, d.changed.1, d.order
        );
        row(
            &format!("  lower the delta ({} bytes)", d.delta_bytes),
            d.lower_delta,
        );
        row("display_list_uncached(false), same", d.uncached);
        row("display_list, 1400x900 viewport", d.culled);
        drag_stat = Some(d.moves);
    }
    println!();

    // B2. What pointer_move does beyond the hit test and geometry: the store
    // commit (`Inner::commit`), reproduced on the restored scene. The
    // scene is unchanged, so this is the snapshot-and-diff cost per commit.
    println!("  commit breakdown (store.commit as Inner::commit calls it, scene unchanged)");
    let app_state = default_history_app_state();
    let mut store = Store::new();
    let mut history = History::new();
    row(
        "Store::commit, Eventually",
        measure(|| {
            store.schedule_action(CaptureUpdateAction::Eventually);
            store.commit(
                Some(&elements),
                Some(&app_state),
                Some(&mut history),
                &mut env,
            );
        }),
    );
    row(
        "Store::commit, Immediately",
        measure(|| {
            store.schedule_action(CaptureUpdateAction::Immediately);
            store.commit(
                Some(&elements),
                Some(&app_state),
                Some(&mut history),
                &mut env,
            );
        }),
    );
    if let Some(m) = drag_stat {
        println!(
            "  (pointer_move median {:.3} ms; the commit above is one part of it)",
            m.median
        );
    }
}

/// The non-deleted elements grouped by type name, in name order.
fn group_by_type(elements: &[Element]) -> BTreeMap<String, Vec<&Element>> {
    let mut kinds: BTreeMap<String, Vec<&Element>> = BTreeMap::new();
    for el in elements.iter().filter(|e| !e.is_deleted) {
        kinds
            .entry(el.data.type_name().to_owned())
            .or_default()
            .push(el);
    }
    kinds
}
