//! Replays `golden/cases/*.json` and compares every step with the output the
//! real upstream code produced (`golden/expected/*.json`). See golden/README.md.
//!
//! Ops this crate cannot run yet are reported as unsupported; from that point
//! the runner adopts upstream's state for the step so later ops in the same
//! case are still checked. Once state has been adopted, PRNG draws are out of
//! sync with upstream, so `versionNonce` is masked for the rest of the case.
//!
//! Run with `cargo test -p excalidraw-core --test golden -- --nocapture` to
//! see the per-case report. Set `GOLDEN_STRICT=1` to fail on unsupported ops.

use std::fs;
use std::path::{Path, PathBuf};

use excalidraw_core::env::DeterministicEnv;
use excalidraw_core::fractional_index::{sync_invalid_indices, sync_moved_indices};
use excalidraw_core::geometry::{
    drag_selected_elements, get_selected_element_ids, update_bound_elements,
};
use excalidraw_core::model::{Element, JsonMap};
use excalidraw_core::mutate::{bump_version, scene_mutate_element};
use excalidraw_core::reconcile::{bump_element_versions, reconcile_elements, LocalInProgress};
use excalidraw_core::restore::{restore_app_state, restore_elements, RestoreOptions};
use excalidraw_core::text::{
    element::get_container_element, measurements::TestMeasurer, redraw_text_bounding_box,
};
use serde_json::Value;
use std::collections::HashSet;

/// Steps known to fail because the port is incomplete: (case, step index, reason).
/// They are reported but don't fail the test. Remove entries as gaps close;
/// a listed step that passes is reported so the entry can be dropped.
const KNOWN_GAPS: &[(&str, usize, &str)] = &[];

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
    container_cache: excalidraw_core::transform::OriginalContainerCache,
    /// The store and history, created by the first history op.
    history: Option<history_ops::HistoryState>,
    /// What the last op returned (transformHandles ops), compared with the
    /// step's `result`.
    result: Option<Value>,
}

enum Outcome {
    Ok,
    Unsupported(String),
    Error(String),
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
    };
    let ops = case["ops"].as_array().cloned().unwrap_or_default();
    let steps = expected["steps"].as_array().cloned().unwrap_or_default();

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
                        if let Some((_, _, why)) =
                            KNOWN_GAPS.iter().find(|(c, s, _)| *c == name && *s == i)
                        {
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
                tally.steps_failed += 1;
                tally
                    .failures
                    .push(format!("{name} step {i} ({op_name}): error: {e}"));
            }
            Outcome::Unsupported(op) => {
                tally.steps_unsupported += 1;
                *tally.unsupported_ops.entry(op.clone()).or_default() += 1;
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

    use excalidraw_core::geometry::bounds::get_common_bounds_of;
    use excalidraw_core::geometry::type_checks::ElementsMap;
    use excalidraw_core::geometry::{get_selected_element_ids, StartOrEnd};
    use excalidraw_core::model::{BindMode, JsonMap};
    use excalidraw_core::text::measurements::TestMeasurer;

    use excalidraw_core::transform::{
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
                    excalidraw_core::transform::text_edit_fit_container(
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

    use excalidraw_core::actions::insert::{
        insert_elements_at_index, insert_new_element, paste_elements, PasteOptions,
    };
    use excalidraw_core::actions::new_element::new_element_from_json;
    use excalidraw_core::actions::selection::{get_selected_elements, SelectedElementsOpts};
    use excalidraw_core::actions::{
        action_bring_forward, action_bring_to_front, action_delete_selected,
        action_duplicate_selection, action_group, action_send_backward, action_send_to_back,
        action_ungroup, select_groups_for_selected_elements, ElementsState,
    };
    use excalidraw_core::scene::clipboard_json;
    use excalidraw_core::text::measurements::TestMeasurer;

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

    use excalidraw_core::actions::frame::{
        add_elements_in_new_frame, update_frame_membership_after_drag,
        update_frame_membership_after_resize, update_frame_membership_of_selected_elements,
    };
    use excalidraw_core::actions::{select_groups_for_selected_elements, ElementsState};
    use excalidraw_core::geometry::frame::{FrameMembershipState, HitTestContext};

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
    use excalidraw_core::embed::decode_svg_base64_payload;
    use excalidraw_core::model::{Element, JsonMap};
    use excalidraw_core::render::{export_to_svg, ExportConfig};
    use excalidraw_core::text::measurements::TestMeasurer;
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
    use excalidraw_core::actions::history::{action_redo, action_undo, sync_action_result};
    use excalidraw_core::history::types::{default_history_app_state, get_observed_app_state};
    use excalidraw_core::history::{CaptureUpdateAction, History, Store};
    use excalidraw_core::transform::update::{new_element_with_copy, Updates};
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
    use excalidraw_core::geometry::bounds::{get_common_bounds, get_element_absolute_coords};
    use excalidraw_core::geometry::math::point_rotate_rads;
    use excalidraw_core::geometry::resize_test::{
        get_element_with_transform_handle_type, get_transform_handle_type_from_coords,
        ResizeTestState,
    };
    use excalidraw_core::geometry::transform_handles::{
        get_omit_sides_for_editor_interface, get_transform_handles,
        get_transform_handles_from_coords, has_bounding_box, EditorInterface, FormFactor,
        PointerType, TransformHandles, DEFAULT_TRANSFORM_HANDLE_SPACING,
    };
    use excalidraw_core::geometry::ElementsMap;
    use excalidraw_core::transform::TransformHandleType;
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

    use excalidraw_core::actions::app_selection::{self, SelectOptions};
    use excalidraw_core::actions::selection::BoxSelectionMode;
    use excalidraw_core::actions::selection_tool::{
        action_select_all, handle_double_click_on_group, handle_selection_on_pointer_down,
        handle_selection_on_pointer_move, handle_selection_on_pointer_up, SelectionModifiers,
        SelectionPointerDown, SelectionPointerMove,
    };
    use excalidraw_core::actions::ElementsState;
    use excalidraw_core::geometry::frame::HitTestContext;
    use excalidraw_core::model::JsonMap;
    use serde_json::{json, Value};

    use super::{str_list, State};

    /// What the editor keeps between ops: the pointer gesture in progress
    /// and `appState.boxSelectionMode`.
    #[derive(Default)]
    struct Session {
        pointer_down: Option<SelectionPointerDown>,
        box_selection_mode: Option<BoxSelectionMode>,
    }

    thread_local! {
        static SESSION: RefCell<Session> = RefCell::new(Session::default());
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
        state: &State,
        sel: &mut ElementsState,
        op: &JsonMap,
    ) -> Result<Value, String> {
        let pd = handle_selection_on_pointer_down(
            &state.elements,
            sel,
            point(op)?,
            modifiers(op),
            &HitTestContext::default(),
        );
        let previous = id_map(&pd.previous_selected_element_ids);
        session.pointer_down = Some(pd);
        Ok(previous)
    }

    fn pointer_up(
        session: &mut Session,
        state: &State,
        sel: &mut ElementsState,
        op: &JsonMap,
    ) -> Result<bool, String> {
        let pd = session
            .pointer_down
            .take()
            .ok_or("pointer up without pointer down")?;
        Ok(handle_selection_on_pointer_up(
            &state.elements,
            sel,
            &pd,
            modifiers(op),
            &HitTestContext::default(),
        ))
    }

    fn run_in(session: &mut Session, state: &mut State, op: &JsonMap) -> Result<(), String> {
        let name = op.get("op").and_then(Value::as_str).unwrap_or("");
        let mut sel = read_state(&state.app_state);
        let elements = &state.elements;
        let ids = || op.get("ids").map(str_list).unwrap_or(Ok(Vec::new()));
        let flag = |k: &str| op.get(k).and_then(Value::as_bool).unwrap_or(false);
        let mut extra: Vec<(&str, Value)> = Vec::new();
        match name {
            "appSelect" => app_selection::select(
                elements,
                &mut sel,
                ids()?,
                SelectOptions {
                    deep: flag("deep"),
                    include_locked: flag("includeLocked"),
                },
            ),
            "appAdd" => app_selection::add(elements, &mut sel, ids()?, flag("includeLocked")),
            "appRemove" => app_selection::remove(elements, &mut sel, ids()?),
            "appClear" => app_selection::clear(&mut sel),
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
                    elements,
                    &mut sel,
                    pd,
                    point(op)?,
                    modifiers(op),
                    session
                        .box_selection_mode
                        .unwrap_or(BoxSelectionMode::Contain),
                    &HitTestContext::default(),
                );
                if outcome == SelectionPointerMove::DragSelection {
                    return Err("dragging the selection is not supported".into());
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
            "appSelectAll" => sel = action_select_all(elements),
            other => return Err(format!("unknown app op {other}")),
        }
        state.app_state = write_state(&sel);
        for (k, v) in extra {
            state.app_state.insert(k.into(), v);
        }
        Ok(())
    }
}
