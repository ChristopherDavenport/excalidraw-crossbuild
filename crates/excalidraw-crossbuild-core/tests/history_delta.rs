//! Port of `packages/excalidraw/tests/history/delta.test.tsx`.
//!
//! Not ported: "guards against untracked layout mutations" (it spies on
//! `redrawElements`; the port has no such guard, see `ElementsDelta::apply_to`).

use std::sync::Arc;

use excalidraw_crossbuild_core::history::delta::ApplyToOptions;
use excalidraw_crossbuild_core::history::delta_base::Delta;
use excalidraw_crossbuild_core::history::{AppStateDelta, ElementsDelta, SceneElementsMap};
use excalidraw_crossbuild_core::model::JsonMap;
use excalidraw_crossbuild_core::text::TestMeasurer;
use excalidraw_crossbuild_core::transform::update::{new_element_with_copy, Updates};
use excalidraw_crossbuild_core::{DeterministicEnv, Element};
use serde_json::{json, Value};

/// `API.createElement` (`tests/helpers/api.ts`) with the defaults these
/// tests rely on.
fn create(kind: &str, extra: Value) -> Element {
    let mut v = json!({
        "id": kind, "type": kind, "x": 0, "y": 0, "width": 100, "height": 100, "angle": 0,
        "strokeColor": "#1e1e1e", "backgroundColor": "transparent", "fillStyle": "solid",
        "strokeWidth": 2, "strokeStyle": "solid", "roughness": 1, "opacity": 100, "groupIds": [],
        "frameId": null, "index": null, "roundness": null, "seed": 1, "version": 1, "versionNonce": 0,
        "isDeleted": false, "boundElements": null, "updated": 1, "link": null, "locked": false
    });
    for (k, val) in extra.as_object().unwrap() {
        v[k.as_str()] = val.clone();
    }
    let defaults: Vec<(&str, Value)> = match kind {
        "arrow" => vec![
            ("points", json!([[0, 0], [v["width"], v["height"]]])),
            ("startBinding", Value::Null),
            ("endBinding", Value::Null),
            ("startArrowhead", Value::Null),
            ("endArrowhead", json!("arrow")),
            ("elbowed", json!(false)),
        ],
        "text" => vec![
            ("fontSize", json!(20)),
            ("fontFamily", json!(5)),
            ("text", json!("test")),
            ("originalText", json!("test")),
            ("textAlign", json!("left")),
            ("verticalAlign", json!("top")),
            ("containerId", Value::Null),
            ("lineHeight", json!(1.25)),
            ("autoResize", json!(true)),
        ],
        "stickynote" => vec![("baseHeight", v["height"].clone())],
        _ => vec![],
    };
    for (k, val) in defaults {
        if v.get(k).is_none() {
            v[k] = val;
        }
    }
    Element::from_json(v).unwrap()
}

fn map(elements: &[Element]) -> SceneElementsMap {
    elements
        .iter()
        .map(|e| (e.id.clone(), Arc::new(e.clone())))
        .collect()
}

fn with(element: &Element, updates: Value, env: &mut DeterministicEnv) -> Element {
    let Value::Object(u) = updates else { panic!() };
    new_element_with_copy(element, env, &Updates(u), false)
}

fn history_options() -> ApplyToOptions {
    ApplyToOptions {
        excluded_properties: vec!["version", "versionNonce"],
    }
}

/// `ElementsDelta.calculate(before, after).applyTo(before, before, {excludedProperties})`
fn apply(
    before: &SceneElementsMap,
    after: &SceneElementsMap,
    env: &mut DeterministicEnv,
) -> (SceneElementsMap, bool) {
    let mut delta = ElementsDelta::calculate(before, after, env);
    delta.apply_to(
        before,
        before,
        &history_options(),
        &TestMeasurer::default(),
        env,
    )
}

fn obj(v: Value) -> JsonMap {
    match v {
        Value::Object(m) => m,
        _ => panic!(),
    }
}

fn d(deleted: Value, inserted: Value) -> Delta {
    Delta::new(obj(deleted), obj(inserted))
}

fn record(entries: Vec<(&str, Delta)>) -> excalidraw_crossbuild_core::history::delta::DeltaRecord {
    entries
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v))
        .collect()
}

/// `boundText(type, text)`: a container with a label, and the state with
/// the label deleted.
fn bound_text(
    kind: &str,
    text: &str,
    env: &mut DeterministicEnv,
) -> (Element, Element, SceneElementsMap, SceneElementsMap) {
    let mut extra = json!({
        "id": "container", "index": "a0", "width": 250,
        "height": if kind == "arrow" { 0 } else { 250 },
        "boundElements": [{ "id": "label", "type": "text" }],
    });
    if kind == "arrow" {
        extra["points"] = json!([[0, 0], [250, 0]]);
    }
    let container = create(kind, extra);
    let label = create(
        "text",
        json!({
            "id": "label", "index": "a1", "containerId": "container", "fontSize": 20,
            "textAlign": "center", "verticalAlign": "middle", "text": text, "originalText": text,
        }),
    );
    let before = map(&[container.clone(), label.clone()]);
    let after = map(&[
        with(&container, json!({ "boundElements": [] }), env),
        with(&label, json!({ "isDeleted": true }), env),
    ]);
    (container, label, before, after)
}

#[test]
fn ignores_empty_label_deletion_and_restoration() {
    for kind in ["rectangle", "stickynote"] {
        let env = &mut DeterministicEnv::new(1);
        let (container, label, before, after) = bound_text(kind, "", env);
        let (deleted, deletion_is_visible) = apply(&before, &after, env);
        assert!(!deletion_is_visible, "{kind}");
        assert!(deleted[&label.id].is_deleted);
        assert_eq!(deleted[&container.id].bound_elements, Some(vec![]));

        let (restored, restoration_is_visible) = apply(&after, &before, env);
        assert!(!restoration_is_visible, "{kind}");
        assert!(!restored[&label.id].is_deleted);
        assert_eq!(
            restored[&container.id]
                .bound_elements
                .as_ref()
                .map(|b| b.len()),
            Some(1)
        );
    }
}

#[test]
fn keeps_deletion_and_restoration_of_nonempty_labels_visible() {
    let env = &mut DeterministicEnv::new(1);
    let (_, _, before, after) = bound_text("stickynote", "hello", env);
    assert!(apply(&before, &after, env).1);
    assert!(apply(&after, &before, env).1);
}

#[test]
fn ignores_excluded_and_already_applied_properties_when_deciding_visibility() {
    for excluded in [true, false] {
        let env = &mut DeterministicEnv::new(1);
        let element = create("rectangle", json!({ "index": "a0" }));
        let before = map(std::slice::from_ref(&element));
        let after = map(&[with(&element, json!({ "strokeColor": "red" }), env)]);
        let mut delta = ElementsDelta::calculate(&before, &after, env);
        let current = if excluded { &before } else { &after };
        let mut options = history_options();
        if excluded {
            options.excluded_properties.push("strokeColor");
        }
        let (elements, visible) =
            delta.apply_to(current, current, &options, &TestMeasurer::default(), env);
        assert_eq!(
            elements[&element.id].stroke_color,
            current[&element.id].stroke_color
        );
        assert!(!visible);
    }
}

#[test]
fn keeps_snapshot_restoration_visible_for_a_metadata_only_update() {
    let env = &mut DeterministicEnv::new(1);
    let element = create("rectangle", json!({ "index": "a0" }));
    let before = map(std::slice::from_ref(&element));
    let after = map(&[with(
        &element,
        json!({ "version": element.version + 1 }),
        env,
    )]);
    let mut delta = ElementsDelta::calculate(&before, &after, env);
    let (elements, visible) = delta.apply_to(
        &SceneElementsMap::new(),
        &before,
        &ApplyToOptions::default(),
        &TestMeasurer::default(),
        env,
    );
    assert!(!elements[&element.id].is_deleted);
    assert!(visible);
}

#[test]
fn keeps_an_arrows_empty_label_gap_visible() {
    let env = &mut DeterministicEnv::new(1);
    let (_, _, before, after) = bound_text("arrow", "", env);
    assert!(apply(&before, &after, env).1);
    assert!(apply(&after, &before, env).1);
}

#[test]
fn detects_a_container_resized_by_restoring_an_empty_label() {
    let env = &mut DeterministicEnv::new(1);
    let (container, label, _, _) = bound_text("rectangle", "", env);
    let small = with(
        &container,
        json!({ "width": 20, "height": 10, "boundElements": [] }),
        env,
    );
    let before = map(&[
        small.clone(),
        with(&label, json!({ "isDeleted": true }), env),
    ]);
    let after = map(&[
        with(
            &small,
            json!({ "boundElements": [{ "id": "label", "type": "text" }] }),
            env,
        ),
        with(&label, json!({ "isDeleted": false }), env),
    ]);
    let (elements, visible) = apply(&before, &after, env);
    assert!(elements[&container.id].height > 10.0);
    assert!(visible);
}

#[test]
fn detects_a_bound_label_repositioned_by_a_containers_redraw() {
    let env = &mut DeterministicEnv::new(1);
    let (container, label, _, _) = bound_text("rectangle", "hello", env);
    let misplaced = with(&label, json!({ "x": -100, "y": -100 }), env);
    let before = map(&[container.clone(), misplaced.clone()]);
    let after = map(&[
        with(&container, json!({ "version": container.version + 1 }), env),
        misplaced,
    ]);
    let (elements, visible) = apply(&before, &after, env);
    assert_eq!(elements[&container.id].height, container.height);
    assert_ne!(elements[&label.id].x, -100.0);
    assert!(visible);
}

#[test]
fn detects_a_bound_arrow_repositioned_by_a_containers_redraw() {
    let env = &mut DeterministicEnv::new(1);
    let container = create(
        "rectangle",
        json!({ "id": "container", "index": "a0", "boundElements": [{ "id": "arrow", "type": "arrow" }] }),
    );
    let arrow = create(
        "arrow",
        json!({
            "id": "arrow", "index": "a1", "x": 200, "y": 50, "points": [[0, 0], [100, 0]],
            "startBinding": { "elementId": "container", "mode": "orbit", "fixedPoint": [1, 0.5] },
        }),
    );
    let before = map(&[container.clone(), arrow.clone()]);
    let after = map(&[
        with(&container, json!({ "version": container.version + 1 }), env),
        arrow,
    ]);
    let (elements, visible) = apply(&before, &after, env);
    assert_eq!(elements[&container.id].width, container.width);
    assert_ne!(elements["arrow"].x, 200.0);
    assert!(visible);
}

#[test]
fn keeps_an_empty_text_elements_arrow_bindings_visible() {
    let env = &mut DeterministicEnv::new(1);
    let label = create(
        "text",
        json!({ "id": "label", "index": "a0", "boundElements": [{ "id": "arrow", "type": "arrow" }], "text": "", "originalText": "" }),
    );
    let arrow = create(
        "arrow",
        json!({
            "id": "arrow", "index": "a1",
            "startBinding": { "elementId": "label", "mode": "orbit", "fixedPoint": [1, 0.5] },
        }),
    );
    let before = map(&[label.clone(), arrow.clone()]);
    let after = map(&[
        with(
            &label,
            json!({ "isDeleted": true, "boundElements": [] }),
            env,
        ),
        with(&arrow, json!({ "startBinding": null }), env),
    ]);
    assert!(apply(&before, &after, env).1);
}

#[test]
fn index_collisions_dont_change_the_elements_given() {
    let env = &mut DeterministicEnv::new(1);
    let rectangle = |id: &str, index: &str, deleted: bool| {
        create(
            "rectangle",
            json!({ "id": id, "index": index, "isDeleted": deleted }),
        )
    };
    let mut reindex = |elements: &SceneElementsMap, indices: &[(&str, &str)]| {
        let mut next = elements.clone();
        for (id, index) in indices {
            next.insert(
                id.to_string(),
                Arc::new(with(&elements[*id], json!({ "index": index }), env)),
            );
        }
        let mut delta = ElementsDelta::calculate(elements, &next, env);
        delta
            .apply_to(
                elements,
                &SceneElementsMap::new(),
                &ApplyToOptions::default(),
                &TestMeasurer::default(),
                env,
            )
            .0
    };
    let indices = |elements: &SceneElementsMap| -> Vec<String> {
        elements
            .values()
            .map(|e| format!("{}:{}", e.id, e.index.as_deref().unwrap_or("")))
            .collect()
    };

    // an element given the index of the next one
    let elements = map(&[rectangle("a", "a1", false), rectangle("b", "a2", false)]);
    let next = reindex(&elements, &[("a", "a2")]);
    assert_eq!(indices(&elements), ["a:a1", "b:a2"]);
    assert!(Arc::ptr_eq(&next["b"], &elements["b"]));

    // an element and a deleted one given the index of a third
    let elements = map(&[
        rectangle("c", "a1", false),
        rectangle("a", "a2", false),
        rectangle("b", "a3", true),
    ]);
    let next = reindex(&elements, &[("a", "a1"), ("b", "a1")]);
    assert_eq!(indices(&elements), ["c:a1", "a:a2", "b:a3"]);
    assert!(Arc::ptr_eq(&next["c"], &elements["c"]));
    assert_eq!(next.keys().cloned().collect::<Vec<_>>(), ["a", "b", "c"]);
}

#[test]
fn calculation_does_not_fail_on_removed_or_added_deleted_elements() {
    let env = &mut DeterministicEnv::new(1);
    let element = create(
        "rectangle",
        json!({ "x": 100, "y": 100, "isDeleted": true }),
    );
    let removed = ElementsDelta::calculate(
        &map(std::slice::from_ref(&element)),
        &SceneElementsMap::new(),
        env,
    );
    assert!(removed.updated.contains_key(&element.id));
    let added = ElementsDelta::calculate(
        &SceneElementsMap::new(),
        &map(std::slice::from_ref(&element)),
        env,
    );
    assert!(added.updated.contains_key(&element.id));
}

#[test]
fn creates_updated_delta_for_a_version_only_change() {
    let env = &mut DeterministicEnv::new(1);
    let base = create(
        "rectangle",
        json!({ "x": 100, "y": 100, "backgroundColor": "#ffffff" }),
    );
    let mut modified = base.clone();
    modified.version += 1;
    modified.version_nonce += 1;
    let delta = ElementsDelta::calculate(&map(std::slice::from_ref(&base)), &map(&[modified]), env);
    assert_eq!(
        delta,
        ElementsDelta::create(
            record(vec![]),
            record(vec![]),
            record(vec![(
                "rectangle",
                d(
                    json!({ "version": base.version, "versionNonce": base.version_nonce }),
                    json!({ "version": base.version + 1, "versionNonce": base.version_nonce + 1 }),
                ),
            )]),
            false,
        )
    );
}

#[test]
fn squash_skips_an_empty_delta() {
    let updated = d(
        json!({ "x": 100, "version": 1, "versionNonce": 1 }),
        json!({ "x": 200, "version": 2, "versionNonce": 2 }),
    );
    let mut delta = ElementsDelta::create(
        record(vec![]),
        record(vec![]),
        record(vec![("id1", updated.clone())]),
        false,
    );
    delta.squash(&ElementsDelta::empty());
    assert!(!delta.is_empty());
    assert_eq!(delta.updated["id1"], updated);
}

#[test]
fn squash_mutually_exclusive_delta_types() {
    let added = d(
        json!({ "x": 100, "version": 1, "versionNonce": 1, "isDeleted": true }),
        json!({ "x": 200, "version": 2, "versionNonce": 2, "isDeleted": false }),
    );
    let removed = d(
        json!({ "x": 100, "version": 1, "versionNonce": 1, "isDeleted": false }),
        json!({ "x": 200, "version": 2, "versionNonce": 2, "isDeleted": true }),
    );
    let updated = d(
        json!({ "x": 100, "version": 1, "versionNonce": 1 }),
        json!({ "x": 200, "version": 2, "versionNonce": 2 }),
    );
    let mut delta = ElementsDelta::create(
        record(vec![("id1", added.clone())]),
        record(vec![("id2", removed.clone())]),
        record(vec![]),
        false,
    );
    delta.squash(&ElementsDelta::create(
        record(vec![]),
        record(vec![]),
        record(vec![("id3", updated.clone())]),
        false,
    ));
    assert_eq!(delta.added["id1"], added);
    assert_eq!(delta.removed["id2"], removed);
    assert_eq!(delta.updated["id3"], updated);
}

#[test]
fn squash_the_same_delta_types() {
    let mut delta = ElementsDelta::create(
        record(vec![(
            "id1",
            d(
                json!({ "x": 100, "version": 1, "versionNonce": 1, "isDeleted": true }),
                json!({ "x": 200, "version": 2, "versionNonce": 2, "isDeleted": false }),
            ),
        )]),
        record(vec![(
            "id2",
            d(
                json!({ "x": 100, "version": 1, "versionNonce": 1, "isDeleted": false }),
                json!({ "x": 200, "version": 2, "versionNonce": 2, "isDeleted": true }),
            ),
        )]),
        record(vec![(
            "id3",
            d(
                json!({ "x": 100, "version": 1, "versionNonce": 1 }),
                json!({ "x": 200, "version": 2, "versionNonce": 2 }),
            ),
        )]),
        false,
    );
    delta.squash(&ElementsDelta::create(
        record(vec![(
            "id1",
            d(
                json!({ "y": 100, "version": 2, "versionNonce": 2, "isDeleted": true }),
                json!({ "y": 200, "version": 3, "versionNonce": 3, "isDeleted": false }),
            ),
        )]),
        record(vec![(
            "id2",
            d(
                json!({ "y": 100, "version": 2, "versionNonce": 2, "isDeleted": false }),
                json!({ "y": 200, "version": 3, "versionNonce": 3, "isDeleted": true }),
            ),
        )]),
        record(vec![(
            "id3",
            d(
                json!({ "y": 100, "version": 2, "versionNonce": 2 }),
                json!({ "y": 200, "version": 3, "versionNonce": 3 }),
            ),
        )]),
        false,
    ));
    assert_eq!(
        delta.added["id1"],
        d(
            json!({ "x": 100, "y": 100, "version": 2, "versionNonce": 2, "isDeleted": true }),
            json!({ "x": 200, "y": 200, "version": 3, "versionNonce": 3, "isDeleted": false })
        )
    );
    assert_eq!(
        delta.removed["id2"],
        d(
            json!({ "x": 100, "y": 100, "version": 2, "versionNonce": 2, "isDeleted": false }),
            json!({ "x": 200, "y": 200, "version": 3, "versionNonce": 3, "isDeleted": true })
        )
    );
    assert_eq!(
        delta.updated["id3"],
        d(
            json!({ "x": 100, "y": 100, "version": 2, "versionNonce": 2 }),
            json!({ "x": 200, "y": 200, "version": 3, "versionNonce": 3 })
        )
    );
}

#[test]
fn squash_different_delta_types() {
    // id1: added -> updated => added; id2: removed -> added => added;
    // id3: updated -> removed => removed
    let mut delta = ElementsDelta::create(
        record(vec![(
            "id1",
            d(
                json!({ "x": 100, "version": 1, "versionNonce": 1, "isDeleted": true }),
                json!({ "x": 101, "version": 2, "versionNonce": 2, "isDeleted": false }),
            ),
        )]),
        record(vec![(
            "id2",
            d(
                json!({ "x": 200, "version": 1, "versionNonce": 1, "isDeleted": false }),
                json!({ "x": 201, "version": 2, "versionNonce": 2, "isDeleted": true }),
            ),
        )]),
        record(vec![(
            "id3",
            d(
                json!({ "x": 300, "version": 1, "versionNonce": 1 }),
                json!({ "x": 301, "version": 2, "versionNonce": 2 }),
            ),
        )]),
        false,
    );
    delta.squash(&ElementsDelta::create(
        record(vec![(
            "id2",
            d(
                json!({ "y": 200, "version": 2, "versionNonce": 2, "isDeleted": true }),
                json!({ "y": 201, "version": 3, "versionNonce": 3, "isDeleted": false }),
            ),
        )]),
        record(vec![(
            "id3",
            d(
                json!({ "y": 300, "version": 2, "versionNonce": 2, "isDeleted": false }),
                json!({ "y": 301, "version": 3, "versionNonce": 3, "isDeleted": true }),
            ),
        )]),
        record(vec![(
            "id1",
            d(
                json!({ "y": 100, "version": 2, "versionNonce": 2 }),
                json!({ "y": 101, "version": 3, "versionNonce": 3 }),
            ),
        )]),
        false,
    ));
    assert_eq!(delta.added.len(), 2);
    assert_eq!(delta.removed.len(), 1);
    assert!(delta.updated.is_empty());
    assert_eq!(
        delta.added["id1"],
        d(
            json!({ "x": 100, "y": 100, "version": 2, "versionNonce": 2, "isDeleted": true }),
            json!({ "x": 101, "y": 101, "version": 3, "versionNonce": 3, "isDeleted": false })
        )
    );
    assert_eq!(
        delta.added["id2"],
        d(
            json!({ "x": 200, "y": 200, "version": 2, "versionNonce": 2, "isDeleted": true }),
            json!({ "x": 201, "y": 201, "version": 3, "versionNonce": 3, "isDeleted": false })
        )
    );
    assert_eq!(
        delta.removed["id3"],
        d(
            json!({ "x": 300, "y": 300, "version": 2, "versionNonce": 2, "isDeleted": false }),
            json!({ "x": 301, "y": 301, "version": 3, "versionNonce": 3, "isDeleted": true })
        )
    );
}

#[test]
fn squash_bound_elements() {
    let mut delta = ElementsDelta::create(
        record(vec![]),
        record(vec![]),
        record(vec![(
            "id1",
            d(
                json!({ "version": 1, "versionNonce": 1, "boundElements": [{ "id": "t1", "type": "text" }] }),
                json!({ "version": 2, "versionNonce": 2, "boundElements": [{ "id": "t2", "type": "text" }] }),
            ),
        )]),
        false,
    );
    delta.squash(&ElementsDelta::create(
        record(vec![]),
        record(vec![]),
        record(vec![("id1", d(
            json!({ "version": 2, "versionNonce": 2, "boundElements": [{ "id": "a1", "type": "arrow" }] }),
            json!({ "version": 3, "versionNonce": 3, "boundElements": [{ "id": "a2", "type": "arrow" }] }),
        ))]),
        false,
    ));
    assert_eq!(
        delta.updated["id1"].deleted["boundElements"],
        json!([{ "id": "t1", "type": "text" }, { "id": "a1", "type": "arrow" }])
    );
    assert_eq!(
        delta.updated["id1"].inserted["boundElements"],
        json!([{ "id": "t2", "type": "text" }, { "id": "a2", "type": "arrow" }])
    );
}

fn stringify(delta: &AppStateDelta) -> String {
    excalidraw_crossbuild_core::json::stringify(&delta.to_json(), 0)
}

#[test]
fn app_state_delta_has_a_stable_property_order() {
    let common = json!({
        "viewBackgroundColor": "#ffffff", "selectedElementIds": {}, "selectedGroupIds": {},
        "editingGroupId": null, "croppingElementId": null, "lockedMultiSelections": {}, "activeLockedId": null,
    });
    let linear = json!({ "elementId": "id1", "isEditing": false });
    let with_common = |first: Value, common_first: bool| {
        let mut out = JsonMap::new();
        let (a, b) = if common_first {
            (common.clone(), first)
        } else {
            (first, common.clone())
        };
        for part in [a, b] {
            for (k, v) in obj(part) {
                out.insert(k, v);
            }
        }
        out
    };
    let d1 = AppStateDelta::calculate(
        &with_common(json!({ "name": "", "selectedLinearElement": null }), true),
        &with_common(
            json!({ "name": "untitled scene", "selectedLinearElement": linear }),
            true,
        ),
    );
    let d2 = AppStateDelta::calculate(
        &with_common(json!({ "selectedLinearElement": null, "name": "" }), false),
        &with_common(
            json!({ "selectedLinearElement": linear, "name": "untitled scene" }),
            false,
        ),
    );
    assert_eq!(stringify(&d1), stringify(&d2));

    let base = |ids: Value| {
        obj(json!({
            "name": "", "viewBackgroundColor": "#ffffff", "selectedGroupIds": {}, "editingGroupId": null,
            "croppingElementId": null, "selectedLinearElement": null, "activeLockedId": null,
            "lockedMultiSelections": {}, "selectedElementIds": ids,
        }))
    };
    let d1 = AppStateDelta::calculate(
        &base(json!({ "id5": true, "id2": true, "id4": true })),
        &base(json!({ "id1": true, "id2": true, "id3": true })),
    );
    let d2 = AppStateDelta::calculate(
        &base(json!({ "id4": true, "id2": true, "id5": true })),
        &base(json!({ "id3": true, "id2": true, "id1": true })),
    );
    assert_eq!(stringify(&d1), stringify(&d2));
}

#[test]
fn app_state_squash() {
    // an empty delta changes nothing
    let delta = d(
        json!({ "name": "untitled scene" }),
        json!({ "name": "titled scene" }),
    );
    let mut a = AppStateDelta::create(delta.clone());
    a.squash(&AppStateDelta::empty());
    assert_eq!(a.delta, delta);

    // exclusive properties
    let mut a = AppStateDelta::create(d(
        json!({ "name": "untitled scene" }),
        json!({ "name": "titled scene" }),
    ));
    a.squash(&AppStateDelta::create(d(
        json!({ "viewBackgroundColor": "#ffffff" }),
        json!({ "viewBackgroundColor": "#000000" }),
    )));
    assert_eq!(
        a.delta,
        d(
            json!({ "name": "untitled scene", "viewBackgroundColor": "#ffffff" }),
            json!({ "name": "titled scene", "viewBackgroundColor": "#000000" })
        )
    );

    // selectedElementIds, selectedGroupIds and lockedMultiSelections merge
    let mut a = AppStateDelta::create(d(
        json!({ "name": "untitled scene", "selectedElementIds": { "id1": true }, "selectedGroupIds": {}, "lockedMultiSelections": { "g1": true } }),
        json!({ "name": "titled scene", "selectedElementIds": { "id2": true }, "selectedGroupIds": { "g1": true }, "lockedMultiSelections": {} }),
    ));
    a.squash(&AppStateDelta::create(d(
        json!({ "selectedElementIds": { "id3": true }, "selectedGroupIds": { "g1": true }, "lockedMultiSelections": {} }),
        json!({ "selectedElementIds": { "id2": true }, "selectedGroupIds": { "g2": true, "g3": true }, "lockedMultiSelections": { "g3": true } }),
    )));
    assert_eq!(
        a.delta,
        d(
            json!({ "name": "untitled scene", "selectedElementIds": { "id1": true, "id3": true }, "selectedGroupIds": { "g1": true }, "lockedMultiSelections": { "g1": true } }),
            json!({ "name": "titled scene", "selectedElementIds": { "id2": true }, "selectedGroupIds": { "g1": true, "g2": true, "g3": true }, "lockedMultiSelections": { "g3": true } }),
        )
    );
}
