//! Replays `golden/cases/*.json` and compares every step with the output the
//! real upstream code produced (`golden/expected/*.json`). See golden/README.md.
//!
//! Ops this crate cannot run yet are reported as unsupported; from that point
//! the runner adopts upstream's state for the step so later ops in the same
//! case are still checked. Once state has been adopted, PRNG draws are out of
//! sync with upstream, so `versionNonce` is masked for the rest of the case.
//!
//! Run with `cargo test -p excalidraw-crossbuild-core --test golden -- --nocapture` to
//! see the per-case report. Set `GOLDEN_STRICT=1` to fail on unsupported ops.

use std::fs;
use std::path::{Path, PathBuf};

use excalidraw_crossbuild_core::env::DeterministicEnv;
use excalidraw_crossbuild_core::fractional_index::{sync_invalid_indices, sync_moved_indices};
use excalidraw_crossbuild_core::geometry::{
    drag_selected_elements, get_selected_element_ids, update_bound_elements,
};
use excalidraw_crossbuild_core::model::{Element, JsonMap};
use excalidraw_crossbuild_core::mutate::{bump_version, scene_mutate_element};
use excalidraw_crossbuild_core::reconcile::{
    bump_element_versions, reconcile_elements, LocalInProgress,
};
use excalidraw_crossbuild_core::restore::{restore_app_state, restore_elements, RestoreOptions};
use excalidraw_crossbuild_core::text::{
    element::get_container_element, measurements::TestMeasurer, redraw_text_bounding_box,
};
use serde_json::Value;
use std::collections::HashSet;

/// Steps known to fail because the port is incomplete: (case, step index, reason),
/// [`EVERY_STEP`] for a whole case. They are reported but don't fail the
/// test. Remove entries as gaps close; a listed step that passes is reported
/// so the entry can be dropped.
const KNOWN_GAPS: &[(&str, usize, &str)] = &[
    (
        "app-draw-sticky",
        17,
        "a sticky note's label (`startTextEditing`) is left to the app",
    ),
    (
        "app-draw-sticky",
        18,
        "a sticky note's label (`startTextEditing`) is left to the app",
    ),
];

/// A [`KNOWN_GAPS`] step: every step of the case.
const EVERY_STEP: usize = usize::MAX;

/// The [`KNOWN_GAPS`] entry for a step.
fn known_gap(case: &str, step: usize) -> Option<&'static str> {
    KNOWN_GAPS
        .iter()
        .find(|(c, s, _)| *c == case && (*s == step || *s == EVERY_STEP))
        .map(|(_, _, why)| *why)
}

fn golden_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../golden")
}

struct State {
    elements: Vec<Element>,
    /// The persisted appState (`cleanAppStateForExport`), as of the last restore.
    app_state: JsonMap,
    env: DeterministicEnv,
    /// True once we adopted upstream output (PRNG no longer in sync).
    mask_nonce: bool,
    /// `originalContainerCache` (module state upstream), for the transform ops.
    container_cache: excalidraw_crossbuild_core::transform::OriginalContainerCache,
    /// The store and history, created by the first history op.
    history: Option<history_ops::HistoryState>,
    /// What the last op returned (transformHandles ops), compared with the
    /// step's `result`.
    result: Option<Value>,
    /// The library of the library ops (`state.library` in the harness).
    library: Vec<excalidraw_crossbuild_core::library::LibraryItem>,
    /// The display-list caches (light, dark), kept across the case's steps so
    /// every edit, undo and adopted state is a cache update to check.
    display_cache: [excalidraw_crossbuild_core::render::display_list::DisplayListCache; 2],
}

enum Outcome {
    Ok,
    Unsupported(String),
    Error(String),
}

/// The display list built with the case's caches equals the one built
/// without, in both themes. Each build gets its own copy of the env, so
/// embeddable labels draw the same ids and the case's draws are untouched.
fn check_display_list_cache(state: &mut State) -> Result<(), String> {
    use excalidraw_crossbuild_core::render::display_list::{
        build_display_list, build_display_list_cached, DisplayListConfig,
    };
    let background = state
        .app_state
        .get("viewBackgroundColor")
        .and_then(Value::as_str)
        .filter(|c| !c.is_empty())
        .unwrap_or("#ffffff")
        .to_owned();
    // the whole scene, then culled to its top-left quarter
    let visible: Vec<Element> = state
        .elements
        .iter()
        .filter(|e| !e.is_deleted)
        .cloned()
        .collect();
    let [x1, y1, x2, y2] =
        excalidraw_crossbuild_core::geometry::bounds::get_common_bounds(&visible, None);
    let quarter = [x1, y1, (x1 + x2) / 2.0, (y1 + y2) / 2.0];
    let viewports = [
        None,
        Some(quarter).filter(|q| q.iter().all(|v| v.is_finite())),
    ];
    for (dark, viewport) in [false, true]
        .into_iter()
        .flat_map(|dark| viewports.map(|v| (dark, v)))
    {
        let config = DisplayListConfig {
            dark,
            canvas_background_color: background.clone(),
            is_exporting: false,
            viewport,
            ..DisplayListConfig::default()
        };
        let m = TestMeasurer::new();
        let cached = build_display_list_cached(
            &state.elements,
            &background,
            &config,
            &m,
            &mut state.env.clone(),
            &mut state.display_cache[usize::from(dark)],
        );
        let uncached = build_display_list(
            &state.elements,
            &background,
            &config,
            &m,
            &mut state.env.clone(),
        );
        // `Debug` compares NaN coords (an elbow arrow without a shape) as
        // equal, where `PartialEq` never does
        if format!("{cached:?}") != format!("{uncached:?}") {
            let at = cached
                .items
                .iter()
                .zip(&uncached.items)
                .find(|(a, b)| a != b)
                .map_or_else(
                    || format!("{} vs {} items", cached.items.len(), uncached.items.len()),
                    |(a, _)| format!("item {}", a.element_id),
                );
            return Err(format!(
                "cached display list (dark: {dark}, viewport: {viewport:?}) differs from the uncached one at {at}"
            ));
        }
    }
    Ok(())
}

fn decode_all(values: &[Value]) -> Result<Vec<Element>, String> {
    values
        .iter()
        .map(|v| Element::from_json(v.clone()).map_err(|e| e.to_string()))
        .collect()
}

fn str_list(v: &Value) -> Result<Vec<String>, String> {
    Ok(v.as_array()
        .ok_or("expected array of ids")?
        .iter()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect())
}

fn find<'a>(elements: &'a mut [Element], id: &str) -> Result<&'a mut Element, String> {
    elements
        .iter_mut()
        .find(|e| e.id == id)
        .ok_or_else(|| format!("no element {id}"))
}

fn run_op(state: &mut State, op: &JsonMap) -> Outcome {
    let name = op.get("op").and_then(Value::as_str).unwrap_or("");
    let res: Result<(), String> = match name {
        // data/blob.ts `loadSceneOrLibraryFromBlob`
        "restore" => (|| {
            let raw: Vec<Value> = state.elements.iter().map(Element::to_json).collect();
            let local = match op.get("localElements").and_then(Value::as_array) {
                Some(l) => Some(decode_all(l)?),
                None => None,
            };
            let flag =
                |k: &str, default: bool| op.get(k).and_then(Value::as_bool).unwrap_or(default);
            let opts = RestoreOptions {
                refresh_dimensions: flag("refreshDimensions", false),
                repair_bindings: flag("repairBindings", true),
                delete_invisible_elements: flag("deleteInvisibleElements", true),
            };
            state.elements = restore_elements(
                &raw,
                local.as_deref(),
                opts,
                &TestMeasurer::new(),
                &mut state.env,
            );
            state.app_state = restore_app_state(&state.app_state);
            Ok(())
        })(),
        "mutate" => (|| {
            let id = op["id"].as_str().ok_or("id")?;
            let updates = op["updates"].as_object().ok_or("updates")?;
            // mutateElement(element, getNonDeletedElements(elements).elementsMap, updates)
            let index = state
                .elements
                .iter()
                .position(|e| e.id == id)
                .ok_or_else(|| format!("no element {id}"))?;
            scene_mutate_element(&mut state.elements, index, &mut state.env, updates)
                .map_err(|e| e.to_string())?;
            Ok(())
        })(),
        "bumpVersion" => (|| {
            let id = op["id"].as_str().ok_or("id")?;
            let version = op.get("version").and_then(Value::as_i64);
            let el = find(&mut state.elements, id)?;
            bump_version(el, &mut state.env, version);
            Ok(())
        })(),
        "reorder" => (|| {
            let ids: Vec<&str> = op["ids"]
                .as_array()
                .ok_or("ids")?
                .iter()
                .filter_map(Value::as_str)
                .collect();
            let mut next = Vec::with_capacity(ids.len());
            for id in ids {
                let pos = state
                    .elements
                    .iter()
                    .position(|e| e.id == id)
                    .ok_or("unknown id")?;
                next.push(state.elements.remove(pos));
            }
            next.append(&mut state.elements);
            state.elements = next;
            Ok(())
        })(),
        "syncInvalidIndices" => {
            sync_invalid_indices(&mut state.elements, &mut state.env).map_err(|e| e.to_string())
        }
        "syncMovedIndices" => (|| {
            let ids: HashSet<String> = str_list(&op["ids"])?.into_iter().collect();
            sync_moved_indices(&mut state.elements, &ids, &mut state.env).map_err(|e| e.to_string())
        })(),
        "reconcile" => (|| {
            let remote = decode_all(op["remote"].as_array().ok_or("remote")?)?;
            let local = match op.get("local").and_then(Value::as_array) {
                Some(l) => decode_all(l)?,
                None => std::mem::take(&mut state.elements),
            };
            let app = op.get("localAppState");
            let get = |k: &str| {
                app.and_then(|a| a.get(k))
                    .and_then(Value::as_str)
                    .map(str::to_owned)
            };
            let in_progress = LocalInProgress {
                resizing_element_id: get("resizingElementId"),
                new_element_id: get("newElementId"),
            };
            let current = local.clone();
            let mut reconciled = reconcile_elements(local, remote, &in_progress, &mut state.env)
                .map_err(|e| e.to_string())?;
            if let Some(action) = op.get("captureUpdate").and_then(Value::as_str) {
                // App.updateScene({elements, captureUpdate})
                history_ops::schedule_update(state, action, &current, &reconciled)?;
                sync_invalid_indices(&mut reconciled, &mut state.env).map_err(|e| e.to_string())?;
            }
            state.elements = reconciled;
            Ok(())
        })(),
        "bumpElementVersions" => (|| {
            let local = decode_all(op["localElements"].as_array().ok_or("localElements")?)?;
            bump_element_versions(&mut state.elements, Some(&local), &mut state.env);
            Ok(())
        })(),
        "redrawTextBoundingBox" => (|| {
            let text_id = op["textId"].as_str().ok_or("textId")?;
            let container_id: Option<String> = match op.get("containerId") {
                Some(Value::String(s)) => Some(s.clone()),
                Some(_) => None,
                // omitted: getContainerElement(text, nonDeletedElementsMap)
                None => {
                    let text = state
                        .elements
                        .iter()
                        .find(|e| e.id == text_id)
                        .ok_or("no text")?;
                    get_container_element(text, &state.elements)
                        .filter(|c| !c.is_deleted)
                        .map(|c| c.id.clone())
                }
            };
            redraw_text_bounding_box(
                &mut state.elements,
                text_id,
                container_id.as_deref(),
                &TestMeasurer::new(),
                &mut state.env,
            );
            Ok(())
        })(),
        "updateBoundElements" => (|| {
            let id = op["id"].as_str().ok_or("id")?;
            // scene.getSelectedElements({selectedElementIds}) -> their ids
            let simultaneously_updated: Option<HashSet<String>> =
                match op.get("simultaneouslyUpdated") {
                    Some(v) if !v.is_null() => {
                        let ids = str_list(v)?;
                        let refs: Vec<&str> = ids.iter().map(String::as_str).collect();
                        Some(
                            get_selected_element_ids(&state.elements, &refs)
                                .into_iter()
                                .collect(),
                        )
                    }
                    _ => None,
                };
            update_bound_elements(
                &mut state.elements,
                id,
                simultaneously_updated.as_ref(),
                &TestMeasurer::new(),
                &mut state.env,
            );
            Ok(())
        })(),
        "moveElements" => (|| {
            let ids = str_list(&op["ids"])?;
            let dx = op["dx"].as_f64().ok_or("dx")?;
            let dy = op["dy"].as_f64().ok_or("dy")?;
            let grid_size = op.get("gridSize").and_then(Value::as_f64);
            // pointer-down state: copies of all non-deleted elements
            let original: Vec<Element> = state
                .elements
                .iter()
                .filter(|e| !e.is_deleted)
                .cloned()
                .collect();
            let refs: Vec<&str> = ids.iter().map(String::as_str).collect();
            let selected = get_selected_element_ids(&state.elements, &refs);
            drag_selected_elements(
                &mut state.elements,
                &original,
                &selected,
                [dx, dy],
                [0.0, 0.0],
                grid_size,
                &TestMeasurer::new(),
                &mut state.env,
            );
            Ok(())
        })(),
        "transform" | "changeProperty" | "updateText" | "bindText" | "unbindText" | "bindArrow"
        | "bindArrowEnd" | "unbindArrow" => transform_ops::run(state, op),
        "newElement" | "insertElements" | "paste" | "copyPaste" | "deleteSelected"
        | "duplicateSelection" | "zindex" | "group" | "ungroup" => actions_ops::run(state, op),
        "dropSelection"
        | "resizeFrameMembership"
        | "newFrameMembership"
        | "updateFrameMembership" => frames_ops::run(state, op),
        "updateScene" | "setAppState" | "commit" | "undo" | "redo" => history_ops::run(state, op),
        "transformHandles" => transform_handles_ops::run(state, op),
        // element/src/transform.ts `convertToExcalidrawElements`
        "convertToExcalidrawElements" => (|| {
            let skeleton = op["skeleton"].as_array().ok_or("skeleton")?;
            let opts = excalidraw_crossbuild_core::skeleton::ConvertOptions {
                regenerate_ids: op
                    .get("regenerateIds")
                    .and_then(Value::as_bool)
                    .unwrap_or(true),
            };
            state.elements = excalidraw_crossbuild_core::skeleton::convert_to_excalidraw_elements(
                skeleton,
                opts,
                &TestMeasurer::new(),
                &mut state.env,
            )
            .map_err(|e| e.to_string())?;
            Ok(())
        })(),
        n if library_ops::OPS.contains(&n) => library_ops::run(state, op),
        n if n.starts_with("app") => app_selection_ops::run(state, op),
        other => return Outcome::Unsupported(other.to_owned()),
    };
    match res {
        Ok(()) => Outcome::Ok,
        Err(e) => Outcome::Error(e),
    }
}

/// Structural JSON comparison: key order ignored, numbers compared as f64,
/// `versionNonce` optionally ignored. Returns the first difference.
fn diff(path: &str, a: &Value, b: &Value, mask_nonce: bool) -> Option<String> {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) if x.as_f64() == y.as_f64() => None,
        (Value::Array(x), Value::Array(y)) => {
            if x.len() != y.len() {
                return Some(format!(
                    "{path}: length {} vs expected {}",
                    x.len(),
                    y.len()
                ));
            }
            x.iter()
                .zip(y)
                .enumerate()
                .find_map(|(i, (x, y))| diff(&format!("{path}[{i}]"), x, y, mask_nonce))
        }
        (Value::Object(x), Value::Object(y)) => {
            for (k, yv) in y {
                if mask_nonce && k == "versionNonce" {
                    continue;
                }
                let label = match x.get("id").and_then(Value::as_str) {
                    Some(id) => format!("{path}({id}).{k}"),
                    None => format!("{path}.{k}"),
                };
                match x.get(k) {
                    None => return Some(format!("{label}: missing, expected {yv}")),
                    Some(xv) => {
                        if let Some(d) = diff(&label, xv, yv, mask_nonce) {
                            return Some(d);
                        }
                    }
                }
            }
            x.keys()
                .find(|k| !y.contains_key(*k))
                .map(|k| format!("{path}.{k}: unexpected key"))
        }
        _ if a == b => None,
        _ => Some(format!("{path}: got {a}, expected {b}")),
    }
}

#[derive(Default)]
struct Tally {
    steps_ok: usize,
    steps_failed: usize,
    steps_unsupported: usize,
    unsupported_ops: std::collections::BTreeMap<String, usize>,
    failures: Vec<String>,
    known: Vec<String>,
}

fn run_case(name: &str, case: &Value, expected: &Value, tally: &mut Tally) {
    let seed = case["seed"].as_i64().unwrap_or(1);
    // Initial state: the input elements as given (restore is an explicit op).
    let input_elements = match &case["input"] {
        Value::Array(a) => a.clone(),
        v => v
            .get("elements")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default(),
    };
    let elements = match decode_all(&input_elements) {
        Ok(els) => els,
        Err(e) => {
            tally
                .failures
                .push(format!("{name}: cannot decode input: {e}"));
            return;
        }
    };
    let app_state = case["input"]
        .get("appState")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let mut state = State {
        elements,
        app_state,
        env: DeterministicEnv::new(seed),
        mask_nonce: false,
        container_cache: Default::default(),
        history: None,
        result: None,
        library: Vec::new(),
        display_cache: Default::default(),
    };
    let ops = case["ops"].as_array().cloned().unwrap_or_default();
    let steps = expected["steps"].as_array().cloned().unwrap_or_default();
    app_selection_ops::reset(
        case["recordDrawing"].as_bool() == Some(true),
        case["recordLinearEditor"].as_bool() == Some(true),
    );

    for (i, (op, step)) in ops.iter().zip(&steps).enumerate() {
        let op = op.as_object().expect("op object");
        let op_name = op["op"].as_str().unwrap_or("?");
        // render ops (render-*.json): compare the exported SVG
        if op_name == "exportToSvg" {
            let files = case["input"]
                .get("files")
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            match render_golden::check_export_to_svg(&mut state, &files, op, step) {
                Ok(()) => tally.steps_ok += 1,
                Err(e) => {
                    tally.steps_failed += 1;
                    tally
                        .failures
                        .push(format!("{name} step {i} ({op_name}): {e}"));
                }
            }
            if let Err(e) = check_display_list_cache(&mut state) {
                tally.failures.push(format!("{name} step {i}: {e}"));
            }
            continue;
        }
        let Some(exp_elements) = step.get("elements").and_then(Value::as_array) else {
            // upstream threw; we don't replay error steps yet
            tally.steps_unsupported += 1;
            break;
        };

        state.result = None;
        let outcome = run_op(&mut state, op);

        match &outcome {
            Outcome::Ok => {
                let got = Value::Array(state.elements.iter().map(Element::to_json).collect());
                let mut d = diff(
                    "elements",
                    &got,
                    &Value::Array(exp_elements.clone()),
                    state.mask_nonce,
                );
                if let (None, Some(exp_history)) = (&d, step.get("history")) {
                    d = match &mut state.history {
                        Some(h) => diff("history", &h.step(), exp_history, state.mask_nonce),
                        None => Some("history: expected a history state".into()),
                    };
                }
                if let (None, Some(exp_app_state)) = (&d, step.get("appState")) {
                    // restore steps also carry the persisted appState
                    d = diff(
                        "appState",
                        &Value::Object(state.app_state.clone()),
                        exp_app_state,
                        false,
                    );
                }
                if let (None, Some(exp_result)) = (&d, step.get("result")) {
                    d = match &state.result {
                        Some(r) if op_name == "serializeLibrary" => {
                            library_ops::diff_serialized(r, exp_result)
                        }
                        Some(r) => diff("result", r, exp_result, false),
                        None => Some("result: expected a result".into()),
                    };
                }
                match d {
                    None => {
                        tally.steps_ok += 1;
                        if KNOWN_GAPS.iter().any(|(c, s, _)| *c == name && *s == i) {
                            tally.known.push(format!(
                                "{name} step {i}: listed in KNOWN_GAPS but passes; remove it"
                            ));
                        }
                    }
                    Some(d) => {
                        if let Some(why) = known_gap(name, i) {
                            tally
                                .known
                                .push(format!("{name} step {i} ({op_name}): {d} [known: {why}]"));
                        } else {
                            tally.steps_failed += 1;
                            tally
                                .failures
                                .push(format!("{name} step {i} ({op_name}): {d}"));
                        }
                    }
                }
            }
            Outcome::Error(e) => {
                if let Some(why) = known_gap(name, i) {
                    tally.known.push(format!(
                        "{name} step {i} ({op_name}): error: {e} [known: {why}]"
                    ));
                } else {
                    tally.steps_failed += 1;
                    tally
                        .failures
                        .push(format!("{name} step {i} ({op_name}): error: {e}"));
                }
            }
            Outcome::Unsupported(op) => {
                if let Some(why) = known_gap(name, i) {
                    tally.known.push(format!(
                        "{name} step {i} ({op_name}): unsupported op {op} [known: {why}]"
                    ));
                } else {
                    tally.steps_unsupported += 1;
                    *tally.unsupported_ops.entry(op.clone()).or_default() += 1;
                }
            }
        }

        if !matches!(outcome, Outcome::Ok) {
            // Adopt upstream's state so later steps can still be checked.
            match decode_all(exp_elements) {
                Ok(els) => {
                    // The model must round-trip upstream's output losslessly.
                    let back = Value::Array(els.iter().map(Element::to_json).collect());
                    if let Some(d) = diff(
                        "elements",
                        &back,
                        &Value::Array(exp_elements.clone()),
                        false,
                    ) {
                        tally.failures.push(format!(
                            "{name} step {i} ({op_name}): model round-trip: {d}"
                        ));
                    }
                    state.elements = els;
                    state.mask_nonce = true;
                }
                Err(e) => {
                    tally.failures.push(format!(
                        "{name} step {i} ({op_name}): cannot decode upstream output: {e}"
                    ));
                    return;
                }
            }
        }
        if let Err(e) = check_display_list_cache(&mut state) {
            tally.failures.push(format!("{name} step {i}: {e}"));
        }
    }
}

#[test]
fn golden_cases() {
    let dir = golden_dir();
    let mut names: Vec<String> = fs::read_dir(dir.join("cases"))
        .expect("golden/cases")
        .filter_map(|e| e.ok())
        .filter_map(|e| e.file_name().to_str().map(str::to_owned))
        .filter(|n| n.ends_with(".json"))
        .collect();
    names.sort();
    assert!(!names.is_empty(), "no golden cases found");

    let mut tally = Tally::default();
    for name in &names {
        let case: Value =
            serde_json::from_str(&fs::read_to_string(dir.join("cases").join(name)).unwrap())
                .unwrap();
        let expected: Value =
            serde_json::from_str(&fs::read_to_string(dir.join("expected").join(name)).unwrap())
                .unwrap();
        run_case(name.trim_end_matches(".json"), &case, &expected, &mut tally);
    }

    println!(
        "golden: {} cases, {} steps ok, {} failed, {} unsupported",
        names.len(),
        tally.steps_ok,
        tally.steps_failed,
        tally.steps_unsupported
    );
    if !tally.unsupported_ops.is_empty() {
        println!("  unsupported ops: {:?}", tally.unsupported_ops);
    }
    for k in &tally.known {
        println!("  KNOWN {k}");
    }
    for f in &tally.failures {
        println!("  FAIL {f}");
    }
    assert!(
        tally.failures.is_empty(),
        "{} golden failures",
        tally.failures.len()
    );
    if std::env::var("GOLDEN_STRICT").is_ok() {
        assert_eq!(tally.steps_unsupported, 0, "unsupported golden steps");
    }
}

/// The transform ops (see "Transform ops" in golden/README.md).
mod transform_ops {
    use serde_json::Value;

    use excalidraw_crossbuild_core::geometry::bounds::get_common_bounds_of;
    use excalidraw_crossbuild_core::geometry::type_checks::ElementsMap;
    use excalidraw_crossbuild_core::geometry::{get_selected_element_ids, StartOrEnd};
    use excalidraw_crossbuild_core::model::{BindMode, JsonMap};
    use excalidraw_crossbuild_core::text::measurements::TestMeasurer;

    use excalidraw_crossbuild_core::transform::{
        bind_arrow_end, bind_binding_element, bind_text, change_property, commit_text_edit,
        text_edit_change, transform_elements, unbind_arrow_end, unbind_text, Property,
        PropertyTarget, TransformHandleType, TransformOptions,
    };

    use super::{str_list, State};

    fn ids(op: &JsonMap) -> Result<Vec<String>, String> {
        match op.get("ids") {
            Some(v) => str_list(v),
            None => Ok(Vec::new()),
        }
    }

    fn point(v: &Value) -> Result<[f64; 2], String> {
        let a = v.as_array().ok_or("expected [x, y]")?;
        Ok([a[0].as_f64().ok_or("x")?, a[1].as_f64().ok_or("y")?])
    }

    fn start_or_end(op: &JsonMap) -> Result<StartOrEnd, String> {
        match op["startOrEnd"].as_str() {
            Some("start") => Ok(StartOrEnd::Start),
            Some("end") => Ok(StartOrEnd::End),
            _ => Err("startOrEnd".into()),
        }
    }

    fn property(action: &str, value: &Value) -> Result<Property, String> {
        Property::from_action(action, value)
    }

    pub(super) fn run(state: &mut State, op: &JsonMap) -> Result<(), String> {
        let m = TestMeasurer::new();
        let env = &mut state.env;
        match op["op"].as_str().unwrap_or("") {
            "transform" => {
                let refs_owned = ids(op)?;
                let refs: Vec<&str> = refs_owned.iter().map(String::as_str).collect();
                let selected = get_selected_element_ids(&state.elements, &refs);
                // pointer-down state: copies of all non-deleted elements
                let original: Vec<_> = state
                    .elements
                    .iter()
                    .filter(|e| !e.is_deleted)
                    .cloned()
                    .collect();
                let map = ElementsMap::non_deleted(&state.elements);
                let [x1, y1, x2, y2] =
                    get_common_bounds_of(selected.iter().filter_map(|id| map.get(id)), map);
                let center = [(x1 + x2) / 2.0, (y1 + y2) / 2.0];
                let handle = TransformHandleType::parse(op["handle"].as_str().ok_or("handle")?)
                    .ok_or("handle")?;
                let flag = |k: &str| op.get(k).and_then(Value::as_bool).unwrap_or(false);
                let opts = TransformOptions {
                    should_rotate_with_discrete_angle: flag("discrete"),
                    should_resize_from_center: flag("fromCenter"),
                    should_maintain_aspect_ratio: flag("keepAspectRatio"),
                };
                let pointers: Vec<[f64; 2]> = match op.get("pointers") {
                    Some(Value::Array(list)) => list.iter().map(point).collect::<Result<_, _>>()?,
                    _ => vec![point(&op["pointer"])?],
                };
                for pointer in pointers {
                    transform_elements(
                        &mut state.elements,
                        &original,
                        handle,
                        &selected,
                        opts,
                        pointer,
                        center,
                        &m,
                        env,
                    );
                }
                Ok(())
            }
            "changeProperty" => {
                let action = op["action"].as_str().ok_or("action")?;
                let property = property(action, op.get("value").unwrap_or(&Value::Null))?;
                let selected = ids(op)?;
                let target = PropertyTarget {
                    selected_ids: &selected,
                    editing_text_id: op.get("editingTextId").and_then(Value::as_str),
                };
                change_property(&mut state.elements, target, &property, &m, env);
                Ok(())
            }
            "updateText" => {
                let id = op["id"].as_str().ok_or("id")?;
                let text = op["text"].as_str().ok_or("text")?;
                let max_width = op.get("maxWidth").and_then(Value::as_f64);
                text_edit_change(&mut state.elements, id, text, max_width, &m, env);
                if op
                    .get("fitContainer")
                    .and_then(Value::as_bool)
                    .unwrap_or(false)
                {
                    excalidraw_crossbuild_core::transform::text_edit_fit_container(
                        &mut state.elements,
                        id,
                        &mut state.container_cache,
                        &m,
                        env,
                    );
                }
                commit_text_edit(
                    &mut state.elements,
                    id,
                    text,
                    max_width,
                    &mut state.container_cache,
                    &m,
                    env,
                );
                Ok(())
            }
            "bindText" => {
                bind_text(
                    &mut state.elements,
                    &ids(op)?,
                    &mut state.container_cache,
                    &m,
                    env,
                );
                Ok(())
            }
            "unbindText" => {
                unbind_text(
                    &mut state.elements,
                    &ids(op)?,
                    &mut state.container_cache,
                    &m,
                    env,
                );
                Ok(())
            }
            "bindArrow" | "bindArrowEnd" => {
                let arrow = op["arrowId"].as_str().ok_or("arrowId")?;
                let target = op["targetId"].as_str().ok_or("targetId")?;
                let mode = BindMode::parse(op["mode"].as_str().ok_or("mode")?);
                let focus = match op.get("focusPoint") {
                    Some(v) if !v.is_null() => Some(point(v)?),
                    _ => None,
                };
                if op["op"] == "bindArrowEnd" {
                    bind_arrow_end(
                        &mut state.elements,
                        arrow,
                        target,
                        mode,
                        start_or_end(op)?,
                        focus.ok_or("focusPoint")?,
                        env,
                    );
                } else {
                    bind_binding_element(
                        &mut state.elements,
                        arrow,
                        target,
                        mode,
                        start_or_end(op)?,
                        focus,
                        env,
                    );
                }
                Ok(())
            }
            "unbindArrow" => {
                let arrow = op["arrowId"].as_str().ok_or("arrowId")?;
                unbind_arrow_end(&mut state.elements, arrow, start_or_end(op)?, env);
                Ok(())
            }
            other => Err(format!("not a transform op: {other}")),
        }
    }
}

/// The actions ops (see "Actions ops" in golden/README.md).
mod actions_ops {
    use serde_json::Value;

    use excalidraw_crossbuild_core::actions::insert::{
        insert_elements_at_index, insert_new_element, paste_elements, PasteOptions,
    };
    use excalidraw_crossbuild_core::actions::new_element::new_element_from_json;
    use excalidraw_crossbuild_core::actions::selection::{
        get_selected_elements, SelectedElementsOpts,
    };
    use excalidraw_crossbuild_core::actions::{
        action_bring_forward, action_bring_to_front, action_delete_selected,
        action_duplicate_selection, action_group, action_send_backward, action_send_to_back,
        action_ungroup, select_groups_for_selected_elements, ElementsState,
    };
    use excalidraw_crossbuild_core::scene::clipboard_json;
    use excalidraw_crossbuild_core::text::measurements::TestMeasurer;

    use super::{decode_all, str_list, State};

    /// The state an action sees after the user selected `selectedElementIds`
    /// (while editing `editingGroupId`), as the harness's `actionsAppState`.
    fn action_state(
        state: &State,
        op: &serde_json::Map<String, Value>,
    ) -> Result<ElementsState, String> {
        let selected = match op.get("selectedElementIds") {
            Some(v) => str_list(v)?,
            None => Vec::new(),
        };
        let base = ElementsState {
            selected_element_ids: selected.into_iter().collect(),
            selected_group_ids: Default::default(),
            editing_group_id: op
                .get("editingGroupId")
                .and_then(Value::as_str)
                .map(str::to_owned),
            selected_linear_element: None,
        };
        Ok(select_groups_for_selected_elements(&base, &state.elements))
    }

    pub(super) fn run(
        state: &mut State,
        op: &serde_json::Map<String, Value>,
    ) -> Result<(), String> {
        let m = TestMeasurer::new();
        let name = op["op"].as_str().unwrap_or("");
        // "copyPaste": actionCopy's selection, then serializeAsClipboardJSON
        let copied: Option<Vec<Value>> = if name == "copyPaste" {
            let selection = action_state(state, op)?;
            let positions = get_selected_elements(
                &state.elements,
                &selection.selected_element_ids,
                SelectedElementsOpts {
                    include_bound_text_element: true,
                    include_elements_in_frames: true,
                },
            );
            let json = clipboard_json(&state.elements, &Default::default(), &positions);
            let v: Value = serde_json::from_str(&json).map_err(|e| e.to_string())?;
            Some(v["elements"].as_array().cloned().unwrap_or_default())
        } else {
            None
        };
        let env = &mut state.env;
        match name {
            "newElement" => {
                let type_name = op["type"].as_str().ok_or("type")?;
                let empty = serde_json::Map::new();
                let opts = op.get("opts").and_then(Value::as_object).unwrap_or(&empty);
                let element = new_element_from_json(type_name, opts, &m, env)?;
                insert_new_element(&mut state.elements, element, env).map_err(|e| e.to_string())
            }
            "insertElements" => {
                let elements = decode_all(op["elements"].as_array().ok_or("elements")?)?;
                let index = op.get("index").and_then(Value::as_u64).map(|i| i as usize);
                insert_elements_at_index(&mut state.elements, elements, index, env)
                    .map_err(|e| e.to_string())
            }
            "copyPaste" | "paste" => {
                let pasted = match &copied {
                    Some(copied) => copied,
                    None => op["elements"].as_array().ok_or("elements")?,
                };
                let opts = PasteOptions {
                    grid_size: op.get("gridSize").and_then(Value::as_f64),
                    retain_seed: op
                        .get("retainSeed")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                    preserve_frame_children_order: op
                        .get("preserveFrameChildrenOrder")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                };
                let x = op["x"].as_f64().ok_or("x")?;
                let y = op["y"].as_f64().ok_or("y")?;
                paste_elements(&mut state.elements, pasted, x, y, opts, &m, env)
                    .map_err(|e| e.to_string())?;
                Ok(())
            }
            _ => {
                let selection = action_state(state, op)?;
                let env = &mut state.env;
                let elements = &mut state.elements;
                let res = match name {
                    "deleteSelected" => {
                        let with_frame_children = op
                            .get("withFrameChildren")
                            .and_then(Value::as_bool)
                            .unwrap_or(false);
                        action_delete_selected(elements, &selection, with_frame_children, env)
                            .map(|_| ())
                    }
                    "duplicateSelection" => {
                        action_duplicate_selection(elements, &selection, env).map(|_| ())
                    }
                    "zindex" => match op["action"].as_str().unwrap_or("") {
                        "sendBackward" => {
                            action_send_backward(elements, &selection, env).map(|_| ())
                        }
                        "bringForward" => {
                            action_bring_forward(elements, &selection, env).map(|_| ())
                        }
                        "sendToBack" => action_send_to_back(elements, &selection, env).map(|_| ()),
                        "bringToFront" => {
                            action_bring_to_front(elements, &selection, env).map(|_| ())
                        }
                        other => return Err(format!("unknown zindex action {other}")),
                    },
                    "group" => action_group(elements, &selection, env).map(|_| ()),
                    "ungroup" => action_ungroup(elements, &selection, env).map(|_| ()),
                    other => return Err(format!("not an actions op: {other}")),
                };
                res.map_err(|e| e.to_string())
            }
        }
    }
}

/// Frames ops (frame membership by geometry): see "Frames ops" in
/// golden/README.md.
mod frames_ops {
    use serde_json::Value;

    use excalidraw_crossbuild_core::actions::frame::{
        add_elements_in_new_frame, update_frame_membership_after_drag,
        update_frame_membership_after_resize, update_frame_membership_of_selected_elements,
    };
    use excalidraw_crossbuild_core::actions::{select_groups_for_selected_elements, ElementsState};
    use excalidraw_crossbuild_core::geometry::frame::{FrameMembershipState, HitTestContext};

    use super::{str_list, State};

    /// The harness's `actionsAppState`: the selection extended to groups.
    fn action_state(
        state: &State,
        op: &serde_json::Map<String, Value>,
    ) -> Result<ElementsState, String> {
        let selected = match op.get("selectedElementIds") {
            Some(v) => str_list(v)?,
            None => Vec::new(),
        };
        let base = ElementsState {
            selected_element_ids: selected.into_iter().collect(),
            selected_group_ids: Default::default(),
            editing_group_id: op
                .get("editingGroupId")
                .and_then(Value::as_str)
                .map(str::to_owned),
            selected_linear_element: None,
        };
        Ok(select_groups_for_selected_elements(&base, &state.elements))
    }

    pub(super) fn run(
        state: &mut State,
        op: &serde_json::Map<String, Value>,
    ) -> Result<(), String> {
        match op["op"].as_str().unwrap_or("") {
            "dropSelection" => {
                let selection = action_state(state, op)?;
                let pointer = op["pointer"].as_array().ok_or("pointer")?;
                let x = pointer.first().and_then(Value::as_f64).ok_or("pointer")?;
                let y = pointer.get(1).and_then(Value::as_f64).ok_or("pointer")?;
                update_frame_membership_after_drag(
                    &mut state.elements,
                    &selection,
                    [x, y],
                    &HitTestContext::default(),
                    &mut state.env,
                )
                .map(|_| ())
                .map_err(|e| e.to_string())
            }
            "resizeFrameMembership" => {
                let selection = action_state(state, op)?;
                update_frame_membership_after_resize(
                    &mut state.elements,
                    &selection,
                    &mut state.env,
                )
                .map_err(|e| e.to_string())
            }
            "newFrameMembership" => {
                let frame_id = op["frameId"].as_str().ok_or("frameId")?;
                add_elements_in_new_frame(&mut state.elements, frame_id, &mut state.env)
                    .map(|_| ())
                    .map_err(|e| e.to_string())
            }
            "updateFrameMembership" => {
                let membership = FrameMembershipState {
                    selected_element_ids: match op.get("selectedElementIds") {
                        Some(v) => str_list(v)?.into_iter().collect(),
                        None => Default::default(),
                    },
                    selected_elements_are_being_dragged: op
                        .get("dragging")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                    frame_to_highlight: op
                        .get("frameToHighlightId")
                        .and_then(Value::as_str)
                        .map(str::to_owned),
                    editing_group_id: op
                        .get("editingGroupId")
                        .and_then(Value::as_str)
                        .map(str::to_owned),
                };
                update_frame_membership_of_selected_elements(
                    &mut state.elements,
                    &membership,
                    &mut state.env,
                );
                Ok(())
            }
            other => Err(format!("unknown frames op {other}")),
        }
    }
}

/// The `exportToSvg` render op (see "Render ops" in golden/README.md).
mod render_golden {
    use super::State;
    use excalidraw_crossbuild_core::embed::decode_svg_base64_payload;
    use excalidraw_crossbuild_core::model::{Element, JsonMap};
    use excalidraw_crossbuild_core::render::{export_to_svg, ExportConfig};
    use excalidraw_crossbuild_core::text::measurements::TestMeasurer;
    use serde_json::Value;

    /// `window.location.origin` in the harness' jsdom, the embedded scene's
    /// `source`.
    const HARNESS_ORIGIN: &str = "http://localhost:3000";

    /// The SVG with its `<metadata>` contents removed, and the scene
    /// embedded there (decoded) if any. Our zlib output differs from pako's
    /// byte for byte, so embedded scenes are compared decoded.
    fn split_metadata(svg: &str) -> Result<(String, Option<Value>), String> {
        let (Some(start), Some(end)) = (svg.find("<metadata>"), svg.find("</metadata>")) else {
            return Ok((svg.to_owned(), None));
        };
        let inner = &svg[start + "<metadata>".len()..end];
        let rest = format!("{}{}", &svg[..start + "<metadata>".len()], &svg[end..]);
        if inner.is_empty() {
            return Ok((rest, None));
        }
        let json = decode_svg_base64_payload(inner).map_err(|e| e.to_string())?;
        let scene = serde_json::from_str(&json).map_err(|e| e.to_string())?;
        Ok((rest, Some(scene)))
    }

    pub fn check_export_to_svg(
        state: &mut State,
        files: &JsonMap,
        op: &JsonMap,
        step: &Value,
    ) -> Result<(), String> {
        let expected = step
            .get("svg")
            .and_then(Value::as_str)
            .ok_or("upstream threw")?;
        let mut config = ExportConfig {
            test_data_ids: true,
            source: Some(HARNESS_ORIGIN.into()),
            now_ms: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0.0, |d| d.as_millis() as f64),
            ..ExportConfig::default()
        };
        if let Some(c) = op.get("config").and_then(Value::as_object) {
            config.apply_json(c);
        }
        if let Some(id) = op.get("exportingFrameId").and_then(Value::as_str) {
            config.exporting_frame = state.elements.iter().find(|e| e.id == id).cloned();
        }
        let elements: Vec<Value> = state.elements.iter().map(Element::to_json).collect();
        let got = export_to_svg(
            &elements,
            &state.app_state,
            files,
            &config,
            &TestMeasurer::new(),
            &mut state.env,
        )
        .to_svg_string();

        let (got_svg, got_scene) = split_metadata(&got)?;
        let (exp_svg, exp_scene) = split_metadata(expected)?;
        if got_svg != exp_svg {
            let at = got_svg
                .bytes()
                .zip(exp_svg.bytes())
                .position(|(a, b)| a != b)
                .unwrap_or(got_svg.len().min(exp_svg.len()));
            let from = at.saturating_sub(120);
            return Err(format!(
                "svg differs at byte {at}:\n    got: …{}…\n    exp: …{}…",
                got_svg
                    .get(from..(at + 200).min(got_svg.len()))
                    .unwrap_or(""),
                exp_svg
                    .get(from..(at + 200).min(exp_svg.len()))
                    .unwrap_or(""),
            ));
        }
        if got_scene != exp_scene {
            return Err(format!(
                "embedded scene differs:\n    got: {}\n    exp: {}",
                got_scene.map(|v| v.to_string()).unwrap_or_default(),
                exp_scene.map(|v| v.to_string()).unwrap_or_default()
            ));
        }
        Ok(())
    }
}

/// History ops: see "History ops" in golden/README.md.
mod history_ops {
    use super::*;
    use excalidraw_crossbuild_core::actions::history::{
        action_redo, action_undo, sync_action_result,
    };
    use excalidraw_crossbuild_core::history::types::{
        default_history_app_state, get_observed_app_state,
    };
    use excalidraw_crossbuild_core::history::{CaptureUpdateAction, History, Store};
    use excalidraw_crossbuild_core::transform::update::{new_element_with_copy, Updates};
    use serde_json::json;

    pub(super) struct HistoryState {
        store: Store,
        history: History,
        app_state: JsonMap,
    }

    impl HistoryState {
        /// What a step records: observed app state, stacks, and the
        /// increments since the last step.
        pub(super) fn step(&mut self) -> Value {
            let increments: Vec<Value> = self
                .store
                .take_increments()
                .iter()
                .map(|i| i.to_json())
                .collect();
            json!({
                "appState": get_observed_app_state(&self.app_state),
                "undoStack": self.history.undo_stack.iter().map(|d| d.to_json()).collect::<Vec<_>>(),
                "redoStack": self.history.redo_stack.iter().map(|d| d.to_json()).collect::<Vec<_>>(),
                "increments": increments,
            })
        }
    }

    fn get(state: &mut State) -> &mut HistoryState {
        state.history.get_or_insert_with(|| {
            let mut store = Store::new();
            // the harness collects the increments (an `onIncrement` host)
            store.set_increments_enabled(true);
            HistoryState {
                store,
                history: History::new(),
                app_state: default_history_app_state(),
            }
        })
    }

    fn capture_update(name: &str) -> Result<CaptureUpdateAction, String> {
        CaptureUpdateAction::parse(name).ok_or_else(|| format!("unknown captureUpdate {name}"))
    }

    pub(super) fn schedule_update(
        state: &mut State,
        action: &str,
        current: &[Element],
        elements: &[Element],
    ) -> Result<(), String> {
        let action = capture_update(action)?;
        get(state);
        let h = state.history.as_mut().expect("created");
        h.store.schedule_micro_action(
            action,
            current,
            &h.app_state,
            Some(elements),
            None,
            &mut state.env,
        );
        Ok(())
    }

    fn commit(state: &mut State) {
        let h = state.history.as_mut().expect("created");
        h.store.commit(
            Some(&state.elements),
            Some(&h.app_state),
            Some(&mut h.history),
            &mut state.env,
        );
    }

    pub(super) fn run(state: &mut State, op: &JsonMap) -> Result<(), String> {
        get(state);
        match op["op"].as_str().unwrap_or("") {
            "updateScene" => {
                let mut next = Vec::new();
                for entry in op["elements"].as_array().ok_or("elements")? {
                    match entry.get("with") {
                        Some(Value::Object(updates)) => {
                            let id = entry["id"].as_str().ok_or("id")?;
                            let current = state
                                .elements
                                .iter()
                                .find(|e| e.id == id)
                                .ok_or_else(|| format!("no element with id {id}"))?;
                            next.push(new_element_with_copy(
                                current,
                                &mut state.env,
                                &Updates(updates.clone()),
                                false,
                            ));
                        }
                        _ => next.push(decode_all(std::slice::from_ref(entry))?.remove(0)),
                    }
                }
                if let Some(action) = op.get("captureUpdate").and_then(Value::as_str) {
                    let current = state.elements.clone();
                    schedule_update(state, action, &current, &next)?;
                }
                sync_invalid_indices(&mut next, &mut state.env).map_err(|e| e.to_string())?;
                state.elements = next;
                commit(state);
            }
            "setAppState" => {
                let h = state.history.as_mut().expect("created");
                for (k, v) in op["appState"].as_object().ok_or("appState")? {
                    h.app_state.insert(k.clone(), v.clone());
                }
            }
            "commit" => {
                if let Some(action) = op.get("captureUpdate").and_then(Value::as_str) {
                    let action = capture_update(action)?;
                    state
                        .history
                        .as_mut()
                        .expect("created")
                        .store
                        .schedule_action(action);
                }
                commit(state);
            }
            name @ ("undo" | "redo") => {
                let h = state.history.as_mut().expect("created");
                let m = TestMeasurer::new();
                let result = if name == "undo" {
                    action_undo(
                        &mut h.history,
                        &mut h.store,
                        &state.elements,
                        &h.app_state,
                        false,
                        &m,
                        &mut state.env,
                    )
                } else {
                    action_redo(
                        &mut h.history,
                        &mut h.store,
                        &state.elements,
                        &h.app_state,
                        false,
                        &m,
                        &mut state.env,
                    )
                };
                sync_action_result(
                    result,
                    &mut h.store,
                    &mut state.elements,
                    &mut h.app_state,
                    &mut state.env,
                );
                commit(state);
            }
            other => return Err(format!("not a history op: {other}")),
        }
        Ok(())
    }
}

/// Transform-handle ops: see "Transform-handle ops" in golden/README.md.
mod transform_handles_ops {
    use super::*;
    use excalidraw_crossbuild_core::geometry::bounds::{
        get_common_bounds, get_element_absolute_coords,
    };
    use excalidraw_crossbuild_core::geometry::math::point_rotate_rads;
    use excalidraw_crossbuild_core::geometry::resize_test::{
        get_element_with_transform_handle_type, get_transform_handle_type_from_coords,
        ResizeTestState,
    };
    use excalidraw_crossbuild_core::geometry::transform_handles::{
        get_omit_sides_for_editor_interface, get_transform_handles,
        get_transform_handles_from_coords, has_bounding_box, EditorInterface, FormFactor,
        PointerType, TransformHandles, DEFAULT_TRANSFORM_HANDLE_SPACING,
    };
    use excalidraw_crossbuild_core::geometry::ElementsMap;
    use excalidraw_crossbuild_core::transform::TransformHandleType;
    use serde_json::{json, Map};
    use std::collections::BTreeSet;

    fn handles_json(handles: &TransformHandles) -> Value {
        Value::Object(
            handles
                .iter()
                .map(|(t, h)| (t.as_str().to_owned(), json!(h)))
                .collect::<Map<_, _>>(),
        )
    }

    fn hit_json(hit: Option<TransformHandleType>) -> Value {
        hit.map_or(Value::Bool(false), |t| json!(t.as_str()))
    }

    fn editor_interface(v: &Value) -> Result<EditorInterface, String> {
        Ok(EditorInterface {
            form_factor: match v["formFactor"].as_str() {
                Some("phone") => FormFactor::Phone,
                Some("tablet") => FormFactor::Tablet,
                Some("desktop") => FormFactor::Desktop,
                other => return Err(format!("formFactor {other:?}")),
            },
            is_mobile_device: v["isMobileDevice"].as_bool().ok_or("isMobileDevice")?,
        })
    }

    /// `transformHandlesProbes` of the harness.
    fn probes(
        handles: &TransformHandles,
        [x1, y1, x2, y2, cx, cy]: [f64; 6],
        angle: f64,
        zoom: f64,
    ) -> Vec<[f64; 2]> {
        let mut probes = Vec::new();
        for (_, [x, y, w, h]) in handles.iter() {
            probes.extend([
                [x + w / 2.0, y + h / 2.0],
                [x, y],
                [x - 1.0 / zoom, y + h / 2.0],
            ]);
        }
        let mut boxed = vec![[cx, cy], [cx, y1 - 9.0 / zoom]];
        for out in [0.0, 4.0 / zoom] {
            boxed.extend([
                [cx, y1 - out],
                [x2 + out, cy],
                [cx, y2 + out],
                [x1 - out, y1 + (y2 - y1) / 4.0],
            ]);
        }
        probes.extend(
            boxed
                .into_iter()
                .map(|p| point_rotate_rads(p, [cx, cy], angle)),
        );
        probes
    }

    fn f64_list(v: &Value) -> Result<Vec<f64>, String> {
        v.as_array()
            .ok_or("expected array")?
            .iter()
            .map(|x| x.as_f64().ok_or_else(|| "expected number".to_owned()))
            .collect()
    }

    pub(super) fn run(state: &mut State, op: &JsonMap) -> Result<(), String> {
        let elements = &state.elements;
        let elements_map = ElementsMap::non_deleted(elements);
        let non_deleted = || elements.iter().filter(|e| !e.is_deleted);
        let ids = op.get("ids").map(str_list).transpose()?.unwrap_or_default();
        let selections: Vec<Vec<String>> = match op.get("selections") {
            Some(v) => v
                .as_array()
                .ok_or("selections")?
                .iter()
                .map(str_list)
                .collect::<Result<_, _>>()?,
            None => Vec::new(),
        };
        let cropping_element_id = op.get("croppingElementId").and_then(Value::as_str);
        let mut result = Vec::new();
        for zoom in f64_list(&op["zooms"])? {
            for pointer_type_value in op["pointerTypes"].as_array().ok_or("pointerTypes")? {
                let pointer_type = pointer_type_value
                    .as_str()
                    .and_then(PointerType::parse)
                    .ok_or("pointerType")?;
                for ei_value in op["editorInterfaces"]
                    .as_array()
                    .ok_or("editorInterfaces")?
                {
                    let ei = editor_interface(ei_value)?;
                    let omit_sides = get_omit_sides_for_editor_interface(&ei);
                    for id in &ids {
                        let element = elements_map.get(id).ok_or_else(|| format!("no {id}"))?;
                        let handles = get_transform_handles(
                            element,
                            zoom,
                            elements_map,
                            pointer_type,
                            &omit_sides,
                        );
                        let coords = get_element_absolute_coords(element, elements_map, true);
                        let selected = BTreeSet::from([id.clone()]);
                        let app_state = ResizeTestState {
                            selected_element_ids: &selected,
                            cropping_element_id,
                        };
                        let probes: Vec<Value> = probes(&handles, coords, element.angle, zoom)
                            .into_iter()
                            .map(|[x, y]| {
                                let hit = get_element_with_transform_handle_type(
                                    non_deleted(),
                                    &app_state,
                                    x,
                                    y,
                                    zoom,
                                    pointer_type,
                                    elements_map,
                                    &ei,
                                );
                                json!([x, y, hit_json(hit.map(|(_, t)| t))])
                            })
                            .collect();
                        result.push(json!({
                            "id": id,
                            "zoom": zoom,
                            "pointerType": pointer_type.as_str(),
                            "editorInterface": ei_value,
                            "handles": handles_json(&handles),
                            "hasBoundingBox": has_bounding_box(&[element], None, &ei),
                            "probes": probes,
                        }));
                    }
                    for ids in &selections {
                        let selected: Vec<Element> = ids
                            .iter()
                            .map(|id| {
                                elements_map
                                    .get(id)
                                    .cloned()
                                    .ok_or_else(|| format!("no {id}"))
                            })
                            .collect::<Result<_, _>>()?;
                        let bounds = get_common_bounds(&selected, None);
                        let [x1, y1, x2, y2] = bounds;
                        let coords = [x1, y1, x2, y2, (x1 + x2) / 2.0, (y1 + y2) / 2.0];
                        let handles = get_transform_handles_from_coords(
                            coords,
                            0.0,
                            zoom,
                            pointer_type,
                            &omit_sides,
                            4.0,
                            DEFAULT_TRANSFORM_HANDLE_SPACING,
                        );
                        let probes: Vec<Value> = probes(&handles, coords, 0.0, zoom)
                            .into_iter()
                            .map(|[x, y]| {
                                let hit = get_transform_handle_type_from_coords(
                                    bounds,
                                    x,
                                    y,
                                    zoom,
                                    pointer_type,
                                    &ei,
                                );
                                json!([x, y, hit_json(hit)])
                            })
                            .collect();
                        result.push(json!({
                            "ids": ids,
                            "zoom": zoom,
                            "pointerType": pointer_type.as_str(),
                            "editorInterface": ei_value,
                            "bounds": bounds,
                            "handles": handles_json(&handles),
                            "probes": probes,
                        }));
                    }
                }
            }
        }
        state.result = Some(Value::Array(result));
        Ok(())
    }
}

/// App ops (`app-*` cases, generated by golden/generate-app.test.tsx on the
/// real editor): the selection tool and `AppSelection`. See "App ops" in
/// golden/README.md. Each op's step records the selection (and the
/// pointer-down / capture results) as its `appState`, so the selection is
/// read from and written back to `state.app_state`.
mod app_selection_ops {
    use std::cell::RefCell;
    use std::collections::{BTreeMap, BTreeSet};

    use excalidraw_crossbuild_core::actions::app_selection::{self, SelectOptions};
    use excalidraw_crossbuild_core::actions::duplicate::duplicate_dragged_selection;
    use excalidraw_crossbuild_core::actions::frame::update_frame_membership_after_drag;
    use excalidraw_crossbuild_core::actions::selection::BoxSelectionMode;
    use excalidraw_crossbuild_core::actions::selection_tool::{
        action_select_all, handle_double_click_on_group, handle_selection_on_pointer_down,
        handle_selection_on_pointer_move, handle_selection_on_pointer_up, SelectionModifiers,
        SelectionPointerDown, SelectionPointerMove,
    };
    use excalidraw_crossbuild_core::actions::ElementsState;
    use excalidraw_crossbuild_core::geometry::frame::HitTestContext;
    use excalidraw_crossbuild_core::geometry::{
        drag_selected_elements_in_scene, get_selected_element_ids,
    };
    use excalidraw_crossbuild_core::model::{Element, JsonMap};
    use excalidraw_crossbuild_core::text::measurements::TestMeasurer;
    use serde_json::{json, Value};

    use super::{str_list, State};

    /// What the editor keeps between ops: the pointer gesture in progress
    /// and `appState.boxSelectionMode`, and in a case that records drawing,
    /// the drawing state.
    #[derive(Default)]
    struct Session {
        pointer_down: Option<SelectionPointerDown>,
        box_selection_mode: Option<BoxSelectionMode>,
        drawing: Option<drawing::Drawing>,
        /// `pointerDownState.originalElements` of a selection drag.
        drag_originals: Vec<Element>,
        /// The gesture dragged the selection (not a line editor's points):
        /// its pointer up runs `handleSelectionDragOnPointerUp`.
        selection_dragged: bool,
        /// The editor has loaded the case's elements (outside drawing cases;
        /// those keep their own flag).
        loaded: bool,
    }

    thread_local! {
        static SESSION: RefCell<Session> = RefCell::new(Session::default());
    }

    /// A new editor for the next case; `record_drawing` and
    /// `record_linear_editor` as the case's `"recordDrawing"` and
    /// `"recordLinearEditor"`.
    pub(super) fn reset(record_drawing: bool, record_linear_editor: bool) {
        SESSION.with(|session| {
            *session.borrow_mut() = Session {
                drawing: (record_drawing || record_linear_editor)
                    .then(|| drawing::Drawing::new(record_linear_editor)),
                ..Session::default()
            }
        });
    }

    fn ids_of(v: Option<&Value>) -> BTreeSet<String> {
        v.and_then(Value::as_object)
            .map(|m| {
                m.iter()
                    .filter(|(_, v)| v.as_bool() == Some(true))
                    .map(|(k, _)| k.clone())
                    .collect()
            })
            .unwrap_or_default()
    }

    fn read_state(app_state: &JsonMap) -> ElementsState {
        ElementsState {
            selected_element_ids: ids_of(app_state.get("selectedElementIds")),
            selected_group_ids: app_state
                .get("selectedGroupIds")
                .and_then(Value::as_object)
                .map(|m| {
                    m.iter()
                        .filter_map(|(k, v)| v.as_bool().map(|b| (k.clone(), b)))
                        .collect::<BTreeMap<_, _>>()
                })
                .unwrap_or_default(),
            editing_group_id: app_state
                .get("editingGroupId")
                .and_then(Value::as_str)
                .map(str::to_owned),
            // (kept by the drawing runner, which records it)
            selected_linear_element: None,
        }
    }

    fn id_map<'a>(ids: impl IntoIterator<Item = &'a String>) -> Value {
        Value::Object(
            ids.into_iter()
                .map(|id| (id.clone(), json!(true)))
                .collect(),
        )
    }

    fn write_state(s: &ElementsState) -> JsonMap {
        let mut m = JsonMap::new();
        m.insert("selectedElementIds".into(), id_map(&s.selected_element_ids));
        m.insert(
            "selectedGroupIds".into(),
            Value::Object(
                s.selected_group_ids
                    .iter()
                    .map(|(k, v)| (k.clone(), json!(v)))
                    .collect(),
            ),
        );
        m.insert("editingGroupId".into(), json!(s.editing_group_id));
        m
    }

    fn modifiers(op: &JsonMap) -> SelectionModifiers {
        let flag = |k: &str| op.get(k).and_then(Value::as_bool).unwrap_or(false);
        SelectionModifiers {
            shift: flag("shift"),
            ctrl_or_cmd: flag("ctrl"),
            alt: flag("alt"),
        }
    }

    fn point(op: &JsonMap) -> Result<[f64; 2], String> {
        let x = op.get("x").and_then(Value::as_f64).ok_or("x")?;
        let y = op.get("y").and_then(Value::as_f64).ok_or("y")?;
        Ok([x, y])
    }

    pub(super) fn run(state: &mut State, op: &JsonMap) -> Result<(), String> {
        SESSION.with(|session| run_in(&mut session.borrow_mut(), state, op))
    }

    fn pointer_down(
        session: &mut Session,
        state: &mut State,
        sel: &mut ElementsState,
        op: &JsonMap,
    ) -> Result<Value, String> {
        let pd = handle_selection_on_pointer_down(
            &state.elements,
            sel,
            point(op)?,
            modifiers(op),
            &HitTestContext::default(),
            &mut state.env,
        );
        let previous = id_map(&pd.previous_selected_element_ids);
        session.pointer_down = Some(pd);
        session.drag_originals = drag_originals(&state.elements);
        session.selection_dragged = false;
        Ok(previous)
    }

    fn pointer_up(
        session: &mut Session,
        state: &mut State,
        sel: &mut ElementsState,
        op: &JsonMap,
    ) -> Result<bool, String> {
        let pd = session
            .pointer_down
            .take()
            .ok_or("pointer up without pointer down")?;
        if std::mem::take(&mut session.selection_dragged) {
            drop_selection(state, sel, &pd, op)?;
        }
        Ok(handle_selection_on_pointer_up(
            &state.elements,
            sel,
            &pd,
            modifiers(op),
            &HitTestContext::default(),
        )
        .capture)
    }

    // Selection drags, as the FFI's `pointer_move` / `pointer_up` drive
    // them (`AppSelectionTool.handleSelectionDragOnPointerMove` and
    // `handleSelectionDragOnPointerUp`): shared by both runners.

    /// `pointerDownState.originalElements`, taken at pointer down.
    fn drag_originals(elements: &[Element]) -> Vec<Element> {
        elements.iter().filter(|e| !e.is_deleted).cloned().collect()
    }

    /// A pointer move that drags the selection: moves it from where it was
    /// at pointer down, and on the first move with Alt, duplicates it
    /// (`duplicateDraggedSelection`).
    fn drag_selection(
        state: &mut State,
        sel: &mut ElementsState,
        pd: &mut SelectionPointerDown,
        originals: &mut Vec<Element>,
        op: &JsonMap,
    ) -> Result<(), String> {
        let [x, y] = point(op)?;
        let selected: Vec<&str> = sel
            .selected_element_ids
            .iter()
            .map(String::as_str)
            .collect();
        let ids = get_selected_element_ids(&state.elements, &selected);
        let [ox, oy] = pd.origin;
        let m = TestMeasurer::new();
        drag_selected_elements_in_scene(
            &mut state.elements,
            originals,
            &ids,
            [x - ox, y - oy],
            [0.0, 0.0],
            None,
            true,
            &m,
            &mut state.env,
        );
        if modifiers(op).alt && !pd.has_been_duplicated {
            duplicate_dragged_selection(
                &mut state.elements,
                sel,
                pd,
                originals,
                [x, y],
                &m,
                &mut state.env,
            )
            .map_err(|e| format!("duplicate_dragged_selection: {e:?}"))?;
        }
        Ok(())
    }

    /// A pointer up after a drag: the dragged elements join or leave frames.
    fn drop_selection(
        state: &mut State,
        sel: &mut ElementsState,
        pd: &SelectionPointerDown,
        op: &JsonMap,
    ) -> Result<(), String> {
        if pd.drag_has_occurred {
            let dropped = update_frame_membership_after_drag(
                &mut state.elements,
                sel,
                point(op)?,
                &HitTestContext::default(),
                &mut state.env,
            )
            .map_err(|e| format!("update_frame_membership_after_drag: {e:?}"))?;
            // the editor's `scene.replaceAllElements` ends with
            // `triggerUpdate`, a draw
            excalidraw_crossbuild_core::scene::trigger_update(&mut state.env);
            if dropped.exited_editing_group {
                sel.editing_group_id = None;
            }
        }
        Ok(())
    }

    /// The `AppSelection` ops and `appSelectAll`: false for another op.
    fn app_selection_op(
        elements: &[Element],
        sel: &mut ElementsState,
        op: &JsonMap,
    ) -> Result<bool, String> {
        let ids = || op.get("ids").map(str_list).unwrap_or(Ok(Vec::new()));
        let flag = |k: &str| op.get(k).and_then(Value::as_bool).unwrap_or(false);
        match op.get("op").and_then(Value::as_str).unwrap_or("") {
            "appSelect" => app_selection::select(
                elements,
                sel,
                ids()?,
                SelectOptions {
                    deep: flag("deep"),
                    include_locked: flag("includeLocked"),
                },
            ),
            "appAdd" => app_selection::add(elements, sel, ids()?, flag("includeLocked")),
            "appRemove" => app_selection::remove(elements, sel, ids()?),
            "appClear" => app_selection::clear(sel),
            "appSelectAll" => {
                // (upstream does nothing in the line editor)
                if !sel
                    .selected_linear_element
                    .as_ref()
                    .is_some_and(|l| l.is_editing)
                {
                    *sel = action_select_all(elements);
                }
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    fn run_in(session: &mut Session, state: &mut State, op: &JsonMap) -> Result<(), String> {
        if session.drawing.is_some() {
            return drawing::run(session, state, op);
        }
        if !session.loaded {
            // `API.setElements`: the scene is replaced (`Scene.triggerUpdate`)
            session.loaded = true;
            excalidraw_crossbuild_core::scene::trigger_update(&mut state.env);
        }
        let name = op.get("op").and_then(Value::as_str).unwrap_or("");
        let mut sel = read_state(&state.app_state);
        let elements = &state.elements;
        let mut extra: Vec<(&str, Value)> = Vec::new();
        match name {
            "appSelect" | "appAdd" | "appRemove" | "appClear" | "appSelectAll" => {
                app_selection_op(elements, &mut sel, op)?;
            }
            "appSetState" => {
                session.box_selection_mode =
                    match op.get("boxSelectionMode").and_then(Value::as_str) {
                        Some("overlap") => Some(BoxSelectionMode::Overlap),
                        Some("contain") | None => Some(BoxSelectionMode::Contain),
                        Some(other) => return Err(format!("boxSelectionMode {other}")),
                    }
            }
            "appPointerDown" => {
                let previous = pointer_down(session, state, &mut sel, op)?;
                extra.push(("previousSelectedElementIds", previous));
            }
            "appPointerMove" => {
                let pd = session
                    .pointer_down
                    .as_mut()
                    .ok_or("pointer move without pointer down")?;
                let outcome = handle_selection_on_pointer_move(
                    &state.elements,
                    &mut sel,
                    pd,
                    point(op)?,
                    modifiers(op),
                    session
                        .box_selection_mode
                        .unwrap_or(BoxSelectionMode::Contain),
                    &HitTestContext::default(),
                    &mut state.env,
                );
                if outcome == SelectionPointerMove::DragSelection {
                    drag_selection(state, &mut sel, pd, &mut session.drag_originals, op)?;
                    session.selection_dragged = true;
                }
            }
            "appPointerUp" => {
                let capture = pointer_up(session, state, &mut sel, op)?;
                extra.push(("capture", json!(capture)));
            }
            "appClick" => {
                pointer_down(session, state, &mut sel, op)?;
                let capture = pointer_up(session, state, &mut sel, op)?;
                extra.push(("capture", json!(capture)));
            }
            "appDoubleClick" => {
                let entered = handle_double_click_on_group(
                    elements,
                    &mut sel,
                    point(op)?,
                    modifiers(op),
                    &HitTestContext::default(),
                );
                extra.push(("capture", json!(entered)));
            }
            other => return Err(format!("unknown app op {other}")),
        }
        state.app_state = write_state(&sel);
        for (k, v) in extra {
            state.app_state.insert(k.into(), v);
        }
        Ok(())
    }

    /// Drawing with the editor's tools (`"recordDrawing"` cases) and the
    /// line editor (`"recordLinearEditor"` cases): ports in
    /// `actions::drawing_tool` and `actions::line_editor`, with the store and
    /// history the editor commits to after each op (its captures draw ids,
    /// `StoreDelta.create`).
    mod drawing {
        use std::collections::BTreeSet;

        use excalidraw_crossbuild_core::actions::app_selection;
        use excalidraw_crossbuild_core::actions::drawing_tool::{
            action_finalize, drawing_hover, drawing_hover_adds_point, drawing_pointer_down,
            drawing_pointer_move, drawing_pointer_up, set_drawing_tool_active, DrawingContext,
            DrawingOutcome, DrawingPointer, DrawingSession, DrawingTool, ItemStyle,
        };
        use excalidraw_crossbuild_core::actions::line_editor::{
            self, LineEditorContext, LineEditorOutcome, LineEditorPointerDown,
            LineEditorPointerMove,
        };
        use excalidraw_crossbuild_core::actions::selection::BoxSelectionMode;
        use excalidraw_crossbuild_core::actions::selection_tool::{
            handle_double_click_on_group, SelectionModifiers, SelectionPointerMove,
        };
        use excalidraw_crossbuild_core::actions::ElementsState;
        use excalidraw_crossbuild_core::geometry::frame::HitTestContext;
        use excalidraw_crossbuild_core::geometry::linear_element_editor::{
            LinearElementEditor, SuggestedBinding,
        };
        use excalidraw_crossbuild_core::geometry::transform_handles::PointerType;
        use excalidraw_crossbuild_core::history::types::default_history_app_state;
        use excalidraw_crossbuild_core::history::{CaptureUpdateAction, History, Store};
        use excalidraw_crossbuild_core::json::number;
        use excalidraw_crossbuild_core::model::{Element, JsonMap, StrokeVariability};
        use excalidraw_crossbuild_core::scene::trigger_update;
        use excalidraw_crossbuild_core::transform::properties::Edges;
        use serde_json::{json, Value};

        use super::super::State;
        use super::{app_selection_op, id_map, modifiers, point, read_state, write_state, Session};

        /// The editor state drawing and the line editor read and record.
        pub(in super::super) struct Drawing {
            tool: Option<DrawingTool>,
            locked: bool,
            session: Option<DrawingSession>,
            style: ItemStyle,
            grid_mode: bool,
            grid_size: f64,
            width: f64,
            is_touch_screen: bool,
            pen_mode: bool,
            pen_detected: bool,
            /// Record `selectedLinearElement` in full, and `suggestedBinding`.
            record_linear_editor: bool,
            /// `appState.selectedLinearElement` (the selection is read from
            /// the recorded keys, which don't hold all of it).
            linear_editor: Option<LinearElementEditor>,
            /// `appState.suggestedBinding` outside drawing.
            suggested_binding: Option<SuggestedBinding>,
            /// `appState.previousSelectedElementIds`.
            previous_selected: BTreeSet<String>,
            /// The pointer down was an Alt+click adding a point in the line
            /// editor: upstream doesn't follow that gesture.
            added_point: bool,
            /// `lastPointerMoveEvent`'s position, for `refreshHover`.
            last_move: Option<[f64; 2]>,
            /// `app.modifiers`: the keys held as of the last key or canvas
            /// pointer move event.
            held: SelectionModifiers,
            store: Store,
            history: History,
            /// The editor has loaded the case's elements.
            loaded: bool,
        }

        impl Drawing {
            pub(in super::super) fn new(record_linear_editor: bool) -> Self {
                Self {
                    tool: None,
                    locked: false,
                    session: None,
                    // upstream's test mode draws with sharp edges
                    style: ItemStyle {
                        roundness: Edges::Sharp,
                        ..ItemStyle::default()
                    },
                    grid_mode: false,
                    grid_size: 20.0,
                    // jsdom's viewport is 0 x 0, a desktop with no touch
                    width: 0.0,
                    is_touch_screen: false,
                    pen_mode: false,
                    pen_detected: false,
                    record_linear_editor,
                    linear_editor: None,
                    suggested_binding: None,
                    previous_selected: BTreeSet::new(),
                    added_point: false,
                    last_move: None,
                    held: SelectionModifiers::default(),
                    store: Store::new(),
                    history: History::new(),
                    loaded: false,
                }
            }
        }

        fn pointer_of(op: &JsonMap) -> Result<DrawingPointer, String> {
            let [x, y] = point(op)?;
            let pointer_type = match op.get("pointerType").and_then(Value::as_str) {
                None | Some("mouse") => PointerType::Mouse,
                Some("touch") => PointerType::Touch,
                Some("pen") => PointerType::Pen,
                Some(other) => return Err(format!("pointerType {other}")),
            };
            Ok(DrawingPointer {
                x,
                y,
                pointer_type,
                pressure: op.get("pressure").and_then(Value::as_f64).unwrap_or(0.5),
                modifiers: modifiers(op),
            })
        }

        /// What one op did to the store and the recorded keys.
        #[derive(Default)]
        struct Effects {
            outcome: DrawingOutcome,
            /// `capture` (pointer up, click): `store.scheduleCapture()` called
            capture_key: Option<bool>,
            previous: Option<Value>,
            /// The outcome of a click's pointer down, settled before its
            /// pointer up.
            earlier: Option<DrawingOutcome>,
        }

        impl Effects {
            /// A line editor call's store actions.
            fn line_editor(&mut self, outcome: &LineEditorOutcome) {
                self.outcome.merge(DrawingOutcome {
                    capture: outcome.capture,
                    scheduled_capture: outcome.scheduled_capture,
                    ..DrawingOutcome::default()
                });
            }
        }

        fn line_editor_context<'a>(
            hit_test: &'a HitTestContext,
            d: &Drawing,
        ) -> LineEditorContext<'a> {
            LineEditorContext {
                grid_size: d.grid_mode.then_some(d.grid_size),
                zoom: 1.0,
                binding_enabled: true,
                is_midpoint_snapping_enabled: true,
                hit_test,
            }
        }

        pub(in super::super) fn run(
            session: &mut Session,
            state: &mut State,
            op: &JsonMap,
        ) -> Result<(), String> {
            let name = op.get("op").and_then(Value::as_str).unwrap_or("");
            let hit_test = HitTestContext::default();
            {
                let d = session.drawing.as_mut().expect("drawing");
                if !d.loaded {
                    // `API.setElements`: the scene is replaced
                    d.loaded = true;
                    trigger_update(&mut state.env);
                }
            }
            let mut sel = read_state(&state.app_state);
            sel.selected_linear_element = session
                .drawing
                .as_ref()
                .and_then(|d| d.linear_editor.clone());
            let mut before: Vec<Element> = state.elements.clone();
            let mut fx = Effects::default();
            let mut hover_captured = false;
            let tool_is_drawing = session.drawing.as_ref().and_then(|d| d.tool).is_some();
            match name {
                "appSetTool" => {
                    let d = session.drawing.as_mut().expect("drawing");
                    let tool = op.get("tool").and_then(Value::as_str).ok_or("tool")?;
                    d.locked = op.get("locked").and_then(Value::as_bool).unwrap_or(false);
                    if tool == "selection" {
                        d.tool = None;
                    } else {
                        let t = DrawingTool::parse(tool).ok_or_else(|| format!("tool {tool}"))?;
                        d.tool = Some(t);
                        fx.outcome = set_drawing_tool_active(&mut sel, &mut d.session);
                        sel.selected_linear_element = None;
                        d.suggested_binding = None;
                        if t == DrawingTool::Freedraw {
                            fx.outcome.capture = Some(CaptureUpdateAction::Immediately);
                        }
                    }
                }
                "appSetState" => {
                    let d = session.drawing.as_mut().expect("drawing");
                    let mut style = JsonMap::new();
                    for (k, v) in op.iter().filter(|(k, _)| k.as_str() != "op") {
                        match k.as_str() {
                            "gridModeEnabled" => d.grid_mode = v.as_bool().ok_or(k.clone())?,
                            "gridSize" => d.grid_size = v.as_f64().ok_or(k.clone())?,
                            "gridStep" | "height" => {}
                            "width" => d.width = v.as_f64().ok_or(k.clone())?,
                            "boxSelectionMode" => {
                                session.box_selection_mode = match v.as_str() {
                                    Some("overlap") => Some(BoxSelectionMode::Overlap),
                                    _ => Some(BoxSelectionMode::Contain),
                                }
                            }
                            k if k.starts_with("currentItem") => {
                                style.insert(k.into(), v.clone());
                            }
                            other => return Err(format!("appSetState {other}")),
                        }
                    }
                    d.style.apply_json(&style)?;
                }
                "appPointerDown" | "appClick" if tool_is_drawing => {
                    if name == "appPointerDown" {
                        fx.previous = Some(id_map(&sel.selected_element_ids));
                    }
                    draw_down(session, state, &mut sel, op, &mut fx)?;
                    if name == "appClick" {
                        // the editor commits between the two events
                        let d = session.drawing.as_mut().expect("drawing");
                        settle(d, state, &mut sel, &before, &fx.outcome);
                        before = state.elements.clone();
                        fx.earlier = Some(std::mem::take(&mut fx.outcome));
                        draw_up(session, state, &mut sel, op, &mut fx)?;
                    } else {
                        fx.capture_key = None;
                    }
                }
                "appPointerMove" => {
                    let d = session.drawing.as_mut().expect("drawing");
                    let pointer = pointer_of(op)?;
                    // `handleCanvasPointerMove` syncs the modifier keys
                    d.last_move = Some([pointer.x, pointer.y]);
                    d.held = pointer.modifiers;
                    if d.session
                        .as_ref()
                        .is_some_and(DrawingSession::is_pointer_down)
                    {
                        let ctx_parts = context_parts(d);
                        let ctx = ctx_parts.context(&d.style);
                        fx.outcome = drawing_pointer_move(
                            &mut state.elements,
                            &mut d.session,
                            pointer,
                            &ctx,
                            &mut state.env,
                        );
                    } else if d
                        .session
                        .as_ref()
                        .is_some_and(DrawingSession::is_placing_points)
                    {
                        if drawing_hover_adds_point(&state.elements, &d.session, &pointer) {
                            // upstream commits before the point is added
                            d.store.schedule_capture();
                            let app_state = history_app_state(&sel, d);
                            d.store.commit(
                                Some(&state.elements),
                                Some(&app_state),
                                Some(&mut d.history),
                                &mut state.env,
                            );
                            hover_captured = true;
                        }
                        let ctx_parts = context_parts(d);
                        let ctx = ctx_parts.context(&d.style);
                        fx.outcome = drawing_hover(
                            &mut state.elements,
                            &mut d.session,
                            pointer,
                            &ctx,
                            &mut state.env,
                        );
                    } else if let Some(pd) = session.pointer_down.as_mut() {
                        let ctx = line_editor_context(&hit_test, d);
                        // jsdom's pointer event polyfill also dispatches the
                        // move to the window, which runs the drag handler
                        // up to its target check
                        line_editor::drag_fixed_segment(
                            &mut state.elements,
                            &mut sel,
                            &pointer,
                            &ctx,
                            &mut state.env,
                        );
                        let (moved, outcome) = line_editor::selection_pointer_move(
                            &mut state.elements,
                            &mut sel,
                            &mut d.suggested_binding,
                            pd,
                            &pointer,
                            session
                                .box_selection_mode
                                .unwrap_or(BoxSelectionMode::Contain),
                            &ctx,
                            &mut state.env,
                        );
                        fx.line_editor(&outcome);
                        if moved
                            == LineEditorPointerMove::Selection(SelectionPointerMove::DragSelection)
                        {
                            super::drag_selection(
                                state,
                                &mut sel,
                                pd,
                                &mut session.drag_originals,
                                op,
                            )?;
                            session.selection_dragged = true;
                        }
                    } else if !d.added_point {
                        let ctx = line_editor_context(&hit_test, d);
                        let outcome = line_editor::hover(
                            &mut state.elements,
                            &mut sel,
                            &pointer,
                            &ctx,
                            &mut state.env,
                        );
                        fx.line_editor(&outcome);
                    }
                }
                "appPointerUp"
                    if session.drawing.as_ref().is_some_and(|d| {
                        d.session
                            .as_ref()
                            .is_some_and(DrawingSession::is_pointer_down)
                    }) =>
                {
                    draw_up(session, state, &mut sel, op, &mut fx)?;
                }
                "appPointerUp" if tool_is_drawing => {
                    // a pointer down that drew nothing (pen mode, a second
                    // finger): nothing to end
                    fx.capture_key = Some(false);
                }
                "appPointerDown" => {
                    touch_screen(session, op)?;
                    selection_down(session, state, &mut sel, op, &mut fx)?;
                    pen_detection(session, op)?;
                }
                "appPointerUp" | "appClick" => {
                    let mut scheduled = false;
                    if name == "appClick" {
                        touch_screen(session, op)?;
                        scheduled = selection_down(session, state, &mut sel, op, &mut fx)?;
                        fx.previous = None;
                        pen_detection(session, op)?;
                        // the editor commits between the two events
                        let d = session.drawing.as_mut().expect("drawing");
                        settle(d, state, &mut sel, &before, &fx.outcome);
                        before = state.elements.clone();
                        fx.earlier = Some(std::mem::take(&mut fx.outcome));
                    }
                    scheduled |= selection_up(session, state, &mut sel, op, &mut fx)?;
                    fx.capture_key = Some(scheduled);
                }
                "appDoubleClick" => {
                    let d = session.drawing.as_mut().expect("drawing");
                    let pointer = pointer_of(op)?;
                    let ctx = line_editor_context(&hit_test, d);
                    // `doubleClickAt` moves the pointer there first
                    d.last_move = Some([pointer.x, pointer.y]);
                    d.held = pointer.modifiers;
                    let hovered = line_editor::hover(
                        &mut state.elements,
                        &mut sel,
                        &pointer,
                        &ctx,
                        &mut state.env,
                    );
                    fx.line_editor(&hovered);
                    let outcome = line_editor::double_click(
                        &mut state.elements,
                        &mut sel,
                        &pointer,
                        &ctx,
                        &mut state.env,
                    );
                    fx.line_editor(&outcome);
                    let mut captured = outcome.scheduled_capture;
                    if !outcome.handled {
                        let entered = handle_double_click_on_group(
                            &state.elements,
                            &mut sel,
                            [pointer.x, pointer.y],
                            pointer.modifiers,
                            &hit_test,
                        );
                        if entered {
                            captured = true;
                            fx.outcome.capture = Some(CaptureUpdateAction::Immediately);
                        }
                    }
                    fx.capture_key = Some(captured);
                }
                "appKey" => {
                    let d = session.drawing.as_mut().expect("drawing");
                    let held = modifiers(op);
                    // keydown syncs the modifier keys
                    d.held = held;
                    let key = op.get("key").and_then(Value::as_str).ok_or("key")?;
                    let placing = d
                        .session
                        .as_ref()
                        .is_some_and(DrawingSession::is_placing_points);
                    let editing = sel
                        .selected_linear_element
                        .as_ref()
                        .is_some_and(|l| l.is_editing);
                    let ctx = line_editor_context(&hit_test, d);
                    match key {
                        "Enter" | "Escape" if placing => {
                            let ctx_parts = context_parts(d);
                            let ctx = ctx_parts.context(&d.style);
                            fx.outcome = action_finalize(
                                &mut state.elements,
                                &mut sel,
                                &mut d.session,
                                None,
                                &ctx,
                                &mut state.env,
                            );
                        }
                        "Enter" => {
                            let outcome =
                                line_editor::enter_key(&state.elements, &mut sel, held.ctrl_or_cmd);
                            fx.line_editor(&outcome);
                        }
                        "Escape" if editing => {
                            let outcome = line_editor::action_finalize(
                                &mut state.elements,
                                &mut sel,
                                &mut d.suggested_binding,
                                &ctx,
                                &mut state.env,
                            );
                            fx.line_editor(&outcome);
                        }
                        "Escape" => {}
                        "Delete" | "Backspace" => {
                            let outcome = line_editor::action_delete_selected_points(
                                &mut state.elements,
                                &mut sel,
                                &mut state.env,
                            )
                            .ok_or("deleting elements is not supported by the runner")?;
                            fx.line_editor(&outcome);
                        }
                        "d" if held.ctrl_or_cmd => {
                            let outcome = line_editor::action_duplicate_selected_points(
                                &mut state.elements,
                                &mut sel,
                                &mut state.env,
                            )
                            .ok_or("duplicating elements is not supported by the runner")?;
                            fx.line_editor(&outcome);
                        }
                        other => return Err(format!("appKey {other}")),
                    }
                }
                "appFinalize" => {
                    let d = session.drawing.as_mut().expect("drawing");
                    d.held = SelectionModifiers::default();
                    if d.session
                        .as_ref()
                        .is_some_and(DrawingSession::is_placing_points)
                    {
                        let ctx_parts = context_parts(d);
                        let ctx = ctx_parts.context(&d.style);
                        fx.outcome = action_finalize(
                            &mut state.elements,
                            &mut sel,
                            &mut d.session,
                            None,
                            &ctx,
                            &mut state.env,
                        );
                    }
                }
                "appExitTextEditor" => {
                    return Err(
                        "text editing is left to the app (startTextEditing is not ported)".into(),
                    );
                }
                other => {
                    if !app_selection_op(&state.elements, &mut sel, op)? {
                        return Err(format!("unknown app op {other}"));
                    }
                }
            }

            let d = session.drawing.as_mut().expect("drawing");
            settle(d, state, &mut sel, &before, &fx.outcome);
            d.linear_editor = sel.selected_linear_element.clone();
            // the store actions of the whole op
            let mut outcome = fx.earlier.take().unwrap_or_default();
            outcome.merge(fx.outcome.clone());
            let outcome = &outcome;
            let mut app_state = write_state(&sel);
            if let Some(previous) = fx.previous {
                app_state.insert("previousSelectedElementIds".into(), previous);
            }
            if let Some(capture) = fx.capture_key {
                app_state.insert("capture".into(), json!(capture));
            }
            let s = d.session.as_ref();
            let new_element = s.and_then(DrawingSession::element_id);
            app_state.insert(
                "activeTool".into(),
                json!(d.tool.map_or("selection", DrawingTool::as_str)),
            );
            app_state.insert("activeToolLocked".into(), json!(d.locked));
            app_state.insert("newElement".into(), json!(new_element));
            app_state.insert(
                "multiElement".into(),
                json!(s
                    .filter(|s| s.is_placing_points())
                    .and_then(DrawingSession::element_id)),
            );
            let editor = recorded_editor(d, &sel);
            app_state.insert(
                "selectedLinearElement".into(),
                if d.record_linear_editor {
                    editor.map_or(Value::Null, editor_json)
                } else {
                    json!(editor.map(|l| &l.element_id))
                },
            );
            app_state.insert("editingTextElement".into(), Value::Null);
            app_state.insert("penMode".into(), json!(d.pen_mode));
            app_state.insert("isTouchScreen".into(), json!(d.is_touch_screen));
            app_state.insert(
                "storeAction".into(),
                match outcome
                    .capture
                    .or(hover_captured.then_some(CaptureUpdateAction::Immediately))
                {
                    Some(CaptureUpdateAction::Immediately) => json!("IMMEDIATELY"),
                    Some(CaptureUpdateAction::Never) => json!("NEVER"),
                    Some(CaptureUpdateAction::Eventually) => json!("EVENTUALLY"),
                    None => Value::Null,
                },
            );
            app_state.insert(
                "storeMicroActions".into(),
                if outcome.update_scene_never {
                    json!(["NEVER"])
                } else {
                    json!([])
                },
            );
            if d.record_linear_editor {
                let suggested = match s.filter(|s| s.element_id().is_some()) {
                    Some(s) => s.suggested_binding(),
                    None => d.suggested_binding.as_ref(),
                };
                app_state.insert(
                    "suggestedBinding".into(),
                    json!(suggested.map(|b| &b.element_id)),
                );
            }
            state.app_state = app_state;
            Ok(())
        }

        /// `appState.selectedLinearElement`: the drawing's while a line is
        /// drawn.
        fn recorded_editor<'a>(
            d: &'a Drawing,
            sel: &'a ElementsState,
        ) -> Option<&'a LinearElementEditor> {
            d.session
                .as_ref()
                .and_then(DrawingSession::linear_editor)
                .or(sel.selected_linear_element.as_ref())
        }

        fn editor_json(l: &LinearElementEditor) -> Value {
            json!({
                "elementId": l.element_id,
                "isEditing": l.is_editing,
                "selectedPointsIndices": l.selected_points_indices,
                "lastClickedPoint": l.initial_state.last_clicked_point,
                "isDragging": l.is_dragging,
                "hoverPointIndex": l.hover_point_index,
                "segmentMidPointHoveredCoords": l
                    .segment_mid_point_hovered_coords
                    .map_or(Value::Null, |[x, y]| json!([number(x), number(y)])),
            })
        }

        /// The selection tool's pointer down, with the line editor's.
        /// Returns whether it scheduled a capture.
        fn selection_down(
            session: &mut Session,
            state: &mut State,
            sel: &mut ElementsState,
            op: &JsonMap,
            fx: &mut Effects,
        ) -> Result<bool, String> {
            let hit_test = HitTestContext::default();
            let d = session.drawing.as_mut().expect("drawing");
            let pointer = pointer_of(op)?;
            let ctx = line_editor_context(&hit_test, d);
            let (down, outcome) = line_editor::selection_pointer_down(
                &mut state.elements,
                sel,
                [pointer.x, pointer.y],
                pointer.modifiers,
                &ctx,
                &mut state.env,
            );
            fx.line_editor(&outcome);
            match down {
                LineEditorPointerDown::AddedPoint => {
                    d.added_point = true;
                    session.pointer_down = None;
                }
                LineEditorPointerDown::Gesture(pd) => {
                    d.added_point = false;
                    d.previous_selected = pd.previous_selected_element_ids.clone();
                    session.pointer_down = Some(*pd);
                    session.drag_originals = super::drag_originals(&state.elements);
                    session.selection_dragged = false;
                }
            }
            fx.previous = Some(id_map(&d.previous_selected));
            Ok(outcome.scheduled_capture)
        }

        /// The selection tool's pointer up, with the line editor's, and the
        /// hover it refreshes. Returns whether it scheduled a capture.
        fn selection_up(
            session: &mut Session,
            state: &mut State,
            sel: &mut ElementsState,
            op: &JsonMap,
            fx: &mut Effects,
        ) -> Result<bool, String> {
            let hit_test = HitTestContext::default();
            let d = session.drawing.as_mut().expect("drawing");
            if std::mem::take(&mut d.added_point) {
                // no pointer up handler
                return Ok(false);
            }
            let pd = session
                .pointer_down
                .take()
                .ok_or("pointer up without pointer down")?;
            if std::mem::take(&mut session.selection_dragged) {
                super::drop_selection(state, sel, &pd, op)?;
            }
            let pointer = DrawingPointer {
                pressure: 0.0,
                ..pointer_of(op)?
            };
            let ctx = line_editor_context(&hit_test, d);
            let (_, outcome) = line_editor::selection_pointer_up(
                &mut state.elements,
                sel,
                &mut d.suggested_binding,
                &pd,
                &pointer,
                &ctx,
                &mut state.env,
            );
            fx.line_editor(&outcome);
            if outcome.refresh_hover {
                // `cursor.refreshHover()`: a pointer move at the last
                // position, with the keys held
                let [x, y] = d.last_move.unwrap_or([pointer.x, pointer.y]);
                let hover = DrawingPointer {
                    x,
                    y,
                    modifiers: d.held,
                    ..DrawingPointer::mouse(x, y)
                };
                let hovered =
                    line_editor::hover(&mut state.elements, sel, &hover, &ctx, &mut state.env);
                fx.line_editor(&hovered);
                d.last_move = Some([x, y]);
            }
            Ok(outcome.scheduled_capture)
        }

        /// What the editor does after an update: the tool and line editor
        /// change as the outcome says, the store commits (after the micro
        /// action of an `updateScene`), and `componentDidUpdate` drops
        /// deleted elements from the selection.
        fn settle(
            d: &mut Drawing,
            state: &mut State,
            sel: &mut ElementsState,
            before: &[Element],
            outcome: &DrawingOutcome,
        ) {
            if outcome.revert_tool {
                d.tool = None;
            }
            if let Some(linear) = &outcome.selected_linear_element {
                sel.selected_linear_element = linear.as_ref().and_then(|id| {
                    state
                        .elements
                        .iter()
                        .find(|e| &e.id == id)
                        .map(|e| LinearElementEditor::new(e, false))
                });
            }
            let history_app_state = history_app_state(sel, d);
            if outcome.update_scene_never {
                // the elements go with it only when one was removed
                let removed = before.len() != state.elements.len();
                d.store.schedule_micro_action(
                    CaptureUpdateAction::Never,
                    before,
                    &history_app_state,
                    removed.then_some(&state.elements[..]),
                    None,
                    &mut state.env,
                );
                if removed {
                    trigger_update(&mut state.env);
                }
            }
            if let Some(action) = outcome.capture {
                d.store.schedule_action(action);
            }
            d.store.commit(
                Some(&state.elements),
                Some(&history_app_state),
                Some(&mut d.history),
                &mut state.env,
            );
            app_selection::drop_deleted(sel, &state.elements);
        }

        /// The app state the history records.
        fn history_app_state(sel: &ElementsState, d: &Drawing) -> JsonMap {
            let mut app_state = default_history_app_state();
            for (k, v) in write_state(sel) {
                app_state.insert(k, v);
            }
            app_state.insert(
                "selectedLinearElement".into(),
                recorded_editor(d, sel).map_or(
                    Value::Null,
                    |l| json!({"elementId": l.element_id, "isEditing": l.is_editing}),
                ),
            );
            app_state
        }

        /// The parts of a [`DrawingContext`] that aren't borrowed.
        struct ContextParts {
            hit_test: HitTestContext,
            grid_size: Option<f64>,
            tool_locked: bool,
            is_touch_screen: bool,
            viewport_width: f64,
            pen_mode: bool,
        }

        impl ContextParts {
            fn context<'a>(&'a self, style: &'a ItemStyle) -> DrawingContext<'a> {
                DrawingContext {
                    style,
                    grid_size: self.grid_size,
                    zoom: 1.0,
                    tool_locked: self.tool_locked,
                    is_touch_screen: self.is_touch_screen,
                    viewport_width: self.viewport_width,
                    pen_mode: self.pen_mode,
                    hit_test: &self.hit_test,
                    binding_enabled: true,
                    is_midpoint_snapping_enabled: true,
                }
            }
        }

        fn context_parts(d: &Drawing) -> ContextParts {
            ContextParts {
                hit_test: HitTestContext::default(),
                grid_size: d.grid_mode.then_some(d.grid_size),
                tool_locked: d.locked,
                is_touch_screen: d.is_touch_screen,
                viewport_width: d.width,
                pen_mode: d.pen_mode,
            }
        }

        /// `editorInterface.isTouchScreen` is set, for good, by a touch or
        /// pen pointer down.
        fn touch_screen(session: &mut Session, op: &JsonMap) -> Result<(), String> {
            let d = session.drawing.as_mut().expect("drawing");
            if pointer_of(op)?.pointer_type != PointerType::Mouse {
                d.is_touch_screen = true;
            }
            Ok(())
        }

        /// The first pen pointer down turns on pen mode and variable
        /// strokes (after the pointer down: the state update is batched).
        fn pen_detection(session: &mut Session, op: &JsonMap) -> Result<(), String> {
            let d = session.drawing.as_mut().expect("drawing");
            if !d.pen_detected && pointer_of(op)?.pointer_type == PointerType::Pen {
                d.pen_mode = true;
                d.pen_detected = true;
                d.style.stroke_variability = StrokeVariability::Variable;
            }
            Ok(())
        }

        fn draw_down(
            session: &mut Session,
            state: &mut State,
            sel: &mut ElementsState,
            op: &JsonMap,
            fx: &mut Effects,
        ) -> Result<(), String> {
            touch_screen(session, op)?;
            let d = session.drawing.as_mut().expect("drawing");
            let pointer = pointer_of(op)?;
            let tool = d.tool.ok_or("no drawing tool")?;
            let parts = context_parts(d);
            let ctx = parts.context(&d.style);
            fx.outcome = drawing_pointer_down(
                &mut state.elements,
                sel,
                &mut d.session,
                tool,
                pointer,
                &ctx,
                &mut state.env,
            );
            pen_detection(session, op)?;
            Ok(())
        }

        fn draw_up(
            session: &mut Session,
            state: &mut State,
            sel: &mut ElementsState,
            op: &JsonMap,
            fx: &mut Effects,
        ) -> Result<(), String> {
            let d = session.drawing.as_mut().expect("drawing");
            if !d
                .session
                .as_ref()
                .is_some_and(DrawingSession::is_pointer_down)
            {
                fx.capture_key = Some(false);
                return Ok(());
            }
            // browsers report no pressure on pointer up
            let pointer = DrawingPointer {
                pressure: 0.0,
                ..pointer_of(op)?
            };
            let parts = context_parts(d);
            let ctx = parts.context(&d.style);
            let up = drawing_pointer_up(
                &mut state.elements,
                sel,
                &mut d.session,
                pointer,
                &ctx,
                &mut state.env,
                true,
            );
            fx.capture_key = Some(up.scheduled_capture);
            fx.outcome.merge(up);
            Ok(())
        }
    }
}

/// Library ops (`.excalidrawlib`): see "Library ops" in golden/README.md.
/// The library is `State::library`; each op records it, or what it
/// returned, in the step's `result`.
mod library_ops {
    use serde_json::{json, Value};

    use excalidraw_crossbuild_core::actions::{select_groups_for_selected_elements, ElementsState};
    use excalidraw_crossbuild_core::geometry::frame::HitTestContext;
    use excalidraw_crossbuild_core::library::{
        add_to_library, distribute_library_items_on_square_grid, get_library_items_hash,
        insert_library_items, merge_library_items, parse_library_json, restore_library_items,
        serialize_library_as_json, LibraryError, LibraryItem, STATUS_UNPUBLISHED,
    };
    use excalidraw_crossbuild_core::model::{Element, JsonMap};
    use excalidraw_crossbuild_core::text::measurements::TestMeasurer;

    use super::{str_list, State};

    pub(super) const OPS: [&str; 8] = [
        "parseLibrary",
        "restoreLibraryItems",
        "serializeLibrary",
        "addToLibrary",
        "mergeLibraryItems",
        "libraryItemsHash",
        "distributeLibraryItems",
        "insertLibraryItems",
    ];

    fn library_json(library: &[LibraryItem]) -> Value {
        json!({ "library": library.iter().map(LibraryItem::to_json).collect::<Vec<_>>() })
    }

    /// The harness's `libraryItemsOf`: the items with `itemIds`, in that
    /// order, or all of them.
    fn items_of<'a>(
        library: &'a [LibraryItem],
        op: &JsonMap,
    ) -> Result<Vec<&'a LibraryItem>, String> {
        match op.get("itemIds") {
            Some(ids) => str_list(ids)?
                .iter()
                .map(|id| {
                    library
                        .iter()
                        .find(|item| item.id() == *id)
                        .ok_or_else(|| format!("no library item with id {id:?}"))
                })
                .collect(),
            None => Ok(library.iter().collect()),
        }
    }

    /// Compares a `serializeLibrary` result with upstream's file byte for
    /// byte, except for the key order inside elements: upstream keeps the
    /// order restore built, ours is `Element::to_json`'s (as for scenes).
    /// The expected elements' keys are put in our order (after checking
    /// that the values match), then both strings must be equal.
    pub(super) fn diff_serialized(got: &Value, expected: &Value) -> Option<String> {
        let (Some(got_s), Some(exp_s)) = (got.as_str(), expected.as_str()) else {
            return super::diff("result", got, expected, false);
        };
        let got_v: Value = serde_json::from_str(got_s).ok()?;
        let Ok(mut exp_v) = serde_json::from_str::<Value>(exp_s) else {
            return Some("result: expected is not JSON".into());
        };
        if let Some(d) = super::diff("result", &got_v, &exp_v, false) {
            return Some(d);
        }
        let got_items = got_v["libraryItems"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        if let Some(exp_items) = exp_v["libraryItems"].as_array_mut() {
            for (exp_item, got_item) in exp_items.iter_mut().zip(&got_items) {
                let got_elements = got_item["elements"].as_array().cloned().unwrap_or_default();
                let Some(exp_elements) = exp_item["elements"].as_array_mut() else {
                    continue;
                };
                for (exp_el, got_el) in exp_elements.iter_mut().zip(&got_elements) {
                    reorder_like(exp_el, got_el);
                }
            }
        }
        let exp_s = excalidraw_crossbuild_core::json::stringify(&exp_v, 2);
        (got_s != exp_s).then(|| {
            let at = got_s
                .bytes()
                .zip(exp_s.bytes())
                .position(|(a, b)| a != b)
                .unwrap_or(got_s.len().min(exp_s.len()));
            let from = at.saturating_sub(80);
            format!(
                "result: serialized library differs at byte {at}: got {:?}, expected {:?}",
                &got_s[from..(at + 80).min(got_s.len())],
                &exp_s[from..(at + 80).min(exp_s.len())]
            )
        })
    }

    /// Puts the keys of `v`'s objects, at every depth, in `like`'s order.
    fn reorder_like(v: &mut Value, like: &Value) {
        match (v, like) {
            (Value::Object(o), Value::Object(l)) => {
                let mut reordered: JsonMap = l
                    .iter()
                    .filter_map(|(k, lv)| {
                        let mut ov = o.get(k)?.clone();
                        reorder_like(&mut ov, lv);
                        Some((k.clone(), ov))
                    })
                    .collect();
                std::mem::swap(o, &mut reordered);
            }
            (Value::Array(a), Value::Array(l)) => {
                for (av, lv) in a.iter_mut().zip(l) {
                    reorder_like(av, lv);
                }
            }
            _ => {}
        }
    }

    fn default_status(op: &JsonMap) -> &str {
        op.get("defaultStatus")
            .and_then(Value::as_str)
            .unwrap_or(STATUS_UNPUBLISHED)
    }

    pub(super) fn run(state: &mut State, op: &JsonMap) -> Result<(), String> {
        let m = TestMeasurer::new();
        let env = &mut state.env;
        let name = op["op"].as_str().unwrap_or("");
        match name {
            "parseLibrary" => {
                let json = match &op["json"] {
                    Value::String(s) => s.clone(),
                    v => serde_json::to_string(v).map_err(|e| e.to_string())?,
                };
                let result = match parse_library_json(&json, default_status(op), &m, env) {
                    Ok(library) => {
                        state.library = library;
                        library_json(&state.library)
                    }
                    Err(e) => json!({ "error": e.to_string() }),
                };
                state.result = Some(result);
            }
            "restoreLibraryItems" => {
                let items = op["items"].as_array().ok_or("items")?;
                state.library = restore_library_items(items, default_status(op), &m, env);
                state.result = Some(library_json(&state.library));
            }
            "serializeLibrary" => {
                let items: Vec<LibraryItem> =
                    items_of(&state.library, op)?.into_iter().cloned().collect();
                state.result = Some(Value::String(serialize_library_as_json(
                    &items,
                    Some("https://excalidraw.com"),
                )));
            }
            "addToLibrary" => {
                let selected = match op.get("selectedElementIds") {
                    Some(v) => str_list(v)?,
                    None => Vec::new(),
                };
                let base = ElementsState {
                    selected_element_ids: selected.into_iter().collect(),
                    selected_group_ids: Default::default(),
                    editing_group_id: op
                        .get("editingGroupId")
                        .and_then(Value::as_str)
                        .map(str::to_owned),
                    selected_linear_element: None,
                };
                let selection = select_groups_for_selected_elements(&base, &state.elements);
                let result = match add_to_library(
                    &mut state.library,
                    &state.elements,
                    &selection.selected_element_ids,
                    env,
                ) {
                    Ok(_) => library_json(&state.library),
                    Err(LibraryError::DisabledType(t)) => {
                        json!({ "error": format!("libraryElementTypeError.{t}") })
                    }
                    Err(e) => json!({ "error": e.to_string() }),
                };
                state.result = Some(result);
            }
            "mergeLibraryItems" => {
                let items = op["items"].as_array().ok_or("items")?;
                let other = restore_library_items(items, STATUS_UNPUBLISHED, &m, env);
                state.library = merge_library_items(&state.library, &other);
                state.result = Some(library_json(&state.library));
            }
            "libraryItemsHash" => {
                state.result = Some(Value::from(get_library_items_hash(&state.library)));
            }
            "distributeLibraryItems" => {
                let items: Vec<LibraryItem> =
                    items_of(&state.library, op)?.into_iter().cloned().collect();
                let distributed = distribute_library_items_on_square_grid(&items);
                state.result = Some(Value::Array(
                    distributed.iter().map(Element::to_json).collect(),
                ));
            }
            "insertLibraryItems" => {
                let items = items_of(&state.library, op)?;
                let x = op["x"].as_f64().ok_or("x")?;
                let y = op["y"].as_f64().ok_or("y")?;
                insert_library_items(
                    &mut state.elements,
                    &items,
                    x,
                    y,
                    op.get("gridSize").and_then(Value::as_f64),
                    &HitTestContext::default(),
                    &m,
                    env,
                )
                .map_err(|e| e.to_string())?;
            }
            other => return Err(format!("not a library op: {other}")),
        }
        Ok(())
    }
}
