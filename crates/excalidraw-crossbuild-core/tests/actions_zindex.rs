//! Port of `packages/excalidraw/tests/element/zindex.test.tsx`: z-order
//! actions (`assertZindex`), duplication keeping z-order integrity, and
//! reorders on broken (non-contiguous) input.
//!
//! The `assertZindex` / `assertReorderPreservesElements` cases are
//! transcribed mechanically from upstream; the specs are upstream's object
//! literals.

use serde_json::{json, Value};

use excalidraw_crossbuild_core::actions::insert::replace_all_elements;
use excalidraw_crossbuild_core::actions::new_element::new_element_from_json;
use excalidraw_crossbuild_core::actions::{
    action_bring_forward, action_bring_to_front, action_duplicate_selection, action_send_backward,
    action_send_to_back, select_groups_for_selected_elements, ElementsState,
};
use excalidraw_crossbuild_core::env::DeterministicEnv;
use excalidraw_crossbuild_core::model::{BoundElement, BoundElementType, Element};
use excalidraw_crossbuild_core::text::measurements::TestMeasurer;

struct Populated {
    elements: Vec<Element>,
    state: ElementsState,
    env: DeterministicEnv,
}

/// `populateElements(elements, appState)`: 100x100 rectangles at (100, 100)
/// (text when `containerId` is set), containers get `boundElements` for the
/// text right after them, the scene is committed (indices synced), and the
/// selection is extended to groups and then overridden by `appState`.
fn populate(elements: &Value, app_state: Option<&Value>) -> Populated {
    let mut env = DeterministicEnv::new(7);
    let m = TestMeasurer::new();
    let specs = elements.as_array().expect("elements");
    let mut els: Vec<Element> = specs
        .iter()
        .map(|spec| {
            let container_id = spec.get("containerId").and_then(Value::as_str);
            let type_name =
                spec.get("type")
                    .and_then(Value::as_str)
                    .unwrap_or(if container_id.is_some() {
                        "text"
                    } else {
                        "rectangle"
                    });
            let mut opts = json!({
                "id": spec["id"],
                "x": 100, "y": 100, "width": 100, "height": 100,
                "groupIds": spec.get("groupIds").cloned().unwrap_or(json!([])),
                "frameId": spec.get("frameId").cloned().unwrap_or(Value::Null),
            });
            if type_name == "text" {
                opts["text"] = json!("");
                opts["containerId"] = json!(container_id);
            }
            let mut el =
                new_element_from_json(type_name, opts.as_object().unwrap(), &m, &mut env).unwrap();
            el.is_deleted = spec
                .get("isDeleted")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            el
        })
        .collect();
    for i in 0..els.len().saturating_sub(1) {
        let next = &els[i + 1];
        if let Some(container) = next.text().and_then(|t| t.container_id.clone()) {
            if container == els[i].id {
                let id = next.id.clone();
                els[i].bound_elements = Some(vec![BoundElement {
                    id,
                    kind: BoundElementType::Text,
                }]);
            }
        }
    }
    replace_all_elements(&mut els, &mut env).unwrap();

    let selected: Vec<String> = specs
        .iter()
        .filter(|s| {
            s.get("isSelected")
                .and_then(Value::as_bool)
                .unwrap_or(false)
        })
        .map(|s| s["id"].as_str().unwrap().to_owned())
        .collect();
    let editing = app_state
        .and_then(|a| a.get("editingGroupId"))
        .and_then(Value::as_str)
        .map(str::to_owned);
    let mut state = select_groups_for_selected_elements(
        &ElementsState {
            editing_group_id: editing.clone(),
            ..ElementsState::with_selected(selected.clone())
        },
        &els,
    );
    if let Some(groups) = app_state
        .and_then(|a| a.get("selectedGroupIds"))
        .and_then(Value::as_object)
    {
        state.selected_group_ids = groups
            .iter()
            .map(|(k, v)| (k.clone(), v.as_bool().unwrap()))
            .collect();
    }
    state.editing_group_id = editing;
    state.selected_element_ids = selected.into_iter().collect();
    Populated {
        elements: els,
        state,
        env,
    }
}

fn ids(elements: &[Element]) -> Vec<&str> {
    elements.iter().map(|e| e.id.as_str()).collect()
}

fn run(action: &str, p: &mut Populated) {
    let res = match action {
        "bringForward" => action_bring_forward(&mut p.elements, &p.state, &mut p.env),
        "sendBackward" => action_send_backward(&mut p.elements, &p.state, &mut p.env),
        "bringToFront" => action_bring_to_front(&mut p.elements, &p.state, &mut p.env),
        "sendToBack" => action_send_to_back(&mut p.elements, &p.state, &mut p.env),
        other => panic!("unknown action {other}"),
    };
    res.unwrap();
}

/// Indices strictly increase after every action (the app commits through
/// `replaceAllElements`, which syncs them).
fn assert_indices_valid(elements: &[Element]) {
    let indices: Vec<&str> = elements
        .iter()
        .map(|e| e.index.as_deref().expect("index"))
        .collect();
    assert!(
        indices.windows(2).all(|w| w[0] < w[1]),
        "indices not increasing: {indices:?}"
    );
}

/// `assertZindex({elements, appState, operations})`.
fn assert_zindex(spec: Value) {
    let mut p = populate(&spec["elements"], spec.get("appState"));
    let selected = p.state.selected_element_ids.clone();
    for op in spec["operations"].as_array().unwrap() {
        let action = op[0].as_str().unwrap();
        run(action, &mut p);
        let expected: Vec<&str> = op[1]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        assert_eq!(
            ids(&p.elements),
            expected,
            "{action} on {}",
            spec["elements"]
        );
        assert_eq!(p.state.selected_element_ids, selected);
        assert_indices_valid(&p.elements);
    }
}

/// `assertReorderPreservesElements(elements, appState, cases)`: each case on
/// a freshly populated state.
fn assert_reorder_preserves_elements(elements: Value, app_state: Value, cases: Value) {
    for case in cases.as_array().unwrap() {
        let mut p = populate(&elements, Some(&app_state).filter(|a| !a.is_null()));
        let before = p.elements.len();
        run(case[0].as_str().unwrap(), &mut p);
        let after = ids(&p.elements);
        assert_eq!(after.len(), before);
        let unique: std::collections::HashSet<&str> = after.iter().copied().collect();
        assert_eq!(unique.len(), after.len());
        let expected: Vec<&str> = case[1]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        assert_eq!(after, expected, "{}", case[0]);
    }
}

/// `populateElements` + `API.executeAction(actionDuplicateSelection)`;
/// returns the ids with `getCloneByOrigId(x).id` written as `x'`.
fn duplicate(elements: Value, app_state: Option<Value>) -> Vec<String> {
    let mut p = populate(&elements, app_state.as_ref());
    let res = action_duplicate_selection(&mut p.elements, &p.state, &mut p.env).unwrap();
    assert_indices_valid(&p.elements);
    let clone_of: std::collections::HashMap<&String, &String> = res
        .orig_id_to_duplicate_id
        .iter()
        .map(|(k, v)| (v, k))
        .collect();
    p.elements
        .iter()
        .map(|e| match clone_of.get(&e.id) {
            Some(orig) => format!("{orig}'"),
            None => e.id.clone(),
        })
        .collect()
}

/// zindex.test.tsx: it("duplicating elements should retain zindex integrity")
#[test]
fn duplicating_elements_should_retain_zindex_integrity() {
    assert_eq!(
        duplicate(
            json!([{"id": "A", "isSelected": true}, {"id": "B", "isSelected": true}]),
            None
        ),
        ["A", "A'", "B", "B'"]
    );

    let mut p = populate(
        &json!([
            {"id": "A", "groupIds": ["g1"], "isSelected": true},
            {"id": "B", "groupIds": ["g1"], "isSelected": true},
            {"id": "C"},
        ]),
        None,
    );
    action_duplicate_selection(&mut p.elements, &p.state, &mut p.env).unwrap();
    assert_eq!(p.elements.len(), 5);
    assert_eq!(&ids(&p.elements)[..2], ["A", "B"]);
    assert_eq!(p.elements[4].id, "C");
    for copy in &p.elements[2..4] {
        // a new group id: `expect.stringMatching(/.{3,}/)` upstream, where ids
        // are nanoids; DeterministicEnv makes `id0`, `id1`...
        assert_eq!(copy.group_ids.len(), 1);
        assert_ne!(copy.group_ids[0], "g1");
    }
    assert_eq!(p.elements[2].group_ids, p.elements[3].group_ids);

    assert_eq!(
        duplicate(
            json!([
                {"id": "A", "groupIds": ["g1"], "isSelected": true},
                {"id": "B", "groupIds": ["g1"], "isSelected": true},
            ]),
            None
        ),
        ["A", "B", "A'", "B'"]
    );

    assert_eq!(
        duplicate(
            json!([
                {"id": "A", "groupIds": ["g1"], "isSelected": true},
                {"id": "B", "groupIds": ["g1"], "isSelected": true},
                {"id": "C", "isSelected": true},
            ]),
            None
        ),
        ["A", "B", "A'", "B'", "C", "C'"]
    );

    assert_eq!(
        duplicate(
            json!([
                {"id": "A", "groupIds": ["g1"], "isSelected": true},
                {"id": "B", "groupIds": ["g1"], "isSelected": true},
                {"id": "C", "groupIds": ["g2"], "isSelected": true},
                {"id": "D", "groupIds": ["g2"], "isSelected": true},
            ]),
            None
        ),
        ["A", "B", "A'", "B'", "C", "D", "C'", "D'"]
    );

    assert_eq!(
        duplicate(
            json!([
                {"id": "A", "groupIds": ["g1", "g2"], "isSelected": true},
                {"id": "B", "groupIds": ["g1", "g2"], "isSelected": true},
                {"id": "C", "groupIds": ["g2"], "isSelected": true},
            ]),
            Some(json!({"selectedGroupIds": {"g1": true}}))
        ),
        ["A", "B", "A'", "B'", "C", "C'"]
    );

    assert_eq!(
        duplicate(
            json!([
                {"id": "A", "groupIds": ["g1", "g2"], "isSelected": true},
                {"id": "B", "groupIds": ["g1", "g2"], "isSelected": true},
                {"id": "C", "groupIds": ["g2"], "isSelected": true},
            ]),
            Some(json!({"selectedGroupIds": {"g2": true}}))
        ),
        ["A", "B", "C", "A'", "B'", "C'"]
    );

    assert_eq!(
        duplicate(
            json!([
                {"id": "A", "groupIds": ["g1", "g2"], "isSelected": true},
                {"id": "B", "groupIds": ["g1", "g2"], "isSelected": true},
                {"id": "C", "groupIds": ["g2"], "isSelected": true},
                {"id": "D", "groupIds": ["g3", "g4"], "isSelected": true},
                {"id": "E", "groupIds": ["g3", "g4"], "isSelected": true},
                {"id": "F", "groupIds": ["g4"], "isSelected": true},
            ]),
            Some(json!({"selectedGroupIds": {"g2": true, "g4": true}}))
        ),
        ["A", "B", "C", "A'", "B'", "C'", "D", "E", "F", "D'", "E'", "F'"]
    );

    assert_eq!(
        duplicate(
            json!([
                {"id": "A", "groupIds": ["g1", "g2"], "isSelected": true},
                {"id": "B", "groupIds": ["g1", "g2"]},
                {"id": "C", "groupIds": ["g2"]},
            ]),
            Some(json!({"editingGroupId": "g1"}))
        ),
        ["A", "A'", "B", "C"]
    );

    assert_eq!(
        duplicate(
            json!([
                {"id": "A", "groupIds": ["g1", "g2"]},
                {"id": "B", "groupIds": ["g1", "g2"], "isSelected": true},
                {"id": "C", "groupIds": ["g2"]},
            ]),
            Some(json!({"editingGroupId": "g1"}))
        ),
        ["A", "B", "B'", "C"]
    );

    assert_eq!(
        duplicate(
            json!([
                {"id": "A", "groupIds": ["g1", "g2"], "isSelected": true},
                {"id": "B", "groupIds": ["g1", "g2"], "isSelected": true},
                {"id": "C", "groupIds": ["g2"]},
            ]),
            Some(json!({"editingGroupId": "g1"}))
        ),
        ["A", "A'", "B", "B'", "C"]
    );
}

/// zindex.test.tsx: it("duplicating incorrectly interleaved elements (group
/// elements should be together) should still produce reasonable result")
#[test]
fn duplicating_incorrectly_interleaved_elements() {
    assert_eq!(
        duplicate(
            json!([
                {"id": "A", "groupIds": ["g1"], "isSelected": true},
                {"id": "B"},
                {"id": "C", "groupIds": ["g1"], "isSelected": true},
            ]),
            None
        ),
        ["A", "C", "A'", "C'", "B"]
    );
}

/// zindex.test.tsx: it("group-selected duplication should includes deleted
/// elements that weren't selected on account of being deleted")
#[test]
fn group_selected_duplication_includes_deleted_elements() {
    let p = populate(
        &json!([
            {"id": "A", "groupIds": ["g1"], "isDeleted": true},
            {"id": "B", "groupIds": ["g1"], "isSelected": true},
            {"id": "C", "groupIds": ["g1"], "isSelected": true},
            {"id": "D"},
        ]),
        None,
    );
    assert_eq!(
        p.state.selected_group_ids,
        [("g1".to_owned(), true)].into_iter().collect()
    );
    assert_eq!(
        duplicate(
            json!([
                {"id": "A", "groupIds": ["g1"], "isDeleted": true},
                {"id": "B", "groupIds": ["g1"], "isSelected": true},
                {"id": "C", "groupIds": ["g1"], "isSelected": true},
                {"id": "D"},
            ]),
            None
        ),
        ["A", "B", "C", "A'", "B'", "C'", "D"]
    );
}

/// zindex.test.tsx: describe("z-index manipulation") / it("send back")
#[test]
fn send_back() {
    assert_zindex(
        json!({"elements": [{"id": "A"}, {"id": "B", "isDeleted": true}, {"id": "C", "isDeleted": true}, {"id": "D", "isSelected": true}], "operations": [["sendBackward", ["D", "A", "B", "C"]], ["sendBackward", ["D", "A", "B", "C"]]]}),
    );
    assert_zindex(
        json!({"elements": [{"id": "A", "isSelected": true}, {"id": "B", "isSelected": true}, {"id": "C", "isSelected": true}], "operations": [["sendBackward", ["A", "B", "C"]]]}),
    );
    assert_zindex(
        json!({"elements": [{"id": "A", "isDeleted": true}, {"id": "B"}, {"id": "C", "isDeleted": true}, {"id": "D", "isSelected": true}], "operations": [["sendBackward", ["A", "D", "B", "C"]]]}),
    );
    assert_zindex(
        json!({"elements": [{"id": "A"}, {"id": "B", "isDeleted": true}, {"id": "C", "isDeleted": true}, {"id": "D", "isSelected": true}, {"id": "E", "isSelected": true}, {"id": "F"}], "operations": [["sendBackward", ["D", "E", "A", "B", "C", "F"]], ["sendBackward", ["D", "E", "A", "B", "C", "F"]]]}),
    );
    assert_zindex(
        json!({"elements": [{"id": "A"}, {"id": "B"}, {"id": "C", "isDeleted": true}, {"id": "D", "isDeleted": true}, {"id": "E", "isSelected": true}, {"id": "F"}, {"id": "G", "isSelected": true}], "operations": [["sendBackward", ["A", "E", "B", "C", "D", "G", "F"]], ["sendBackward", ["E", "A", "G", "B", "C", "D", "F"]], ["sendBackward", ["E", "G", "A", "B", "C", "D", "F"]], ["sendBackward", ["E", "G", "A", "B", "C", "D", "F"]]]}),
    );
    assert_zindex(
        json!({"elements": [{"id": "A"}, {"id": "B"}, {"id": "C", "isDeleted": true}, {"id": "D", "isSelected": true}, {"id": "E", "isDeleted": true}, {"id": "F", "isSelected": true}, {"id": "G"}], "operations": [["sendBackward", ["A", "D", "E", "F", "B", "C", "G"]], ["sendBackward", ["D", "E", "F", "A", "B", "C", "G"]], ["sendBackward", ["D", "E", "F", "A", "B", "C", "G"]]]}),
    );
    assert_zindex(
        json!({"elements": [{"id": "A", "containerId": "C"}, {"id": "B"}, {"id": "C", "isSelected": true}], "operations": [["sendBackward", ["A", "C", "B"]], ["sendBackward", ["A", "C", "B"]]]}),
    );
    assert_zindex(
        json!({"elements": [{"id": "A"}, {"id": "B", "groupIds": ["g1"]}, {"id": "C", "groupIds": ["g1"]}, {"id": "D", "isDeleted": true}, {"id": "E", "isDeleted": true}, {"id": "F", "isSelected": true}], "operations": [["sendBackward", ["A", "F", "B", "C", "D", "E"]], ["sendBackward", ["F", "A", "B", "C", "D", "E"]], ["sendBackward", ["F", "A", "B", "C", "D", "E"]]]}),
    );
    assert_zindex(
        json!({"elements": [{"id": "A"}, {"id": "B", "groupIds": ["g2", "g1"]}, {"id": "C", "groupIds": ["g2", "g1"]}, {"id": "D", "groupIds": ["g1"]}, {"id": "E", "isDeleted": true}, {"id": "F", "isSelected": true}], "operations": [["sendBackward", ["A", "F", "B", "C", "D", "E"]], ["sendBackward", ["F", "A", "B", "C", "D", "E"]], ["sendBackward", ["F", "A", "B", "C", "D", "E"]]]}),
    );
    assert_zindex(
        json!({"elements": [{"id": "A"}, {"id": "B", "groupIds": ["g1"]}, {"id": "C", "groupIds": ["g2", "g1"]}, {"id": "D", "groupIds": ["g2", "g1"]}, {"id": "E", "isDeleted": true}, {"id": "F", "isSelected": true}], "operations": [["sendBackward", ["A", "F", "B", "C", "D", "E"]], ["sendBackward", ["F", "A", "B", "C", "D", "E"]], ["sendBackward", ["F", "A", "B", "C", "D", "E"]]]}),
    );
    assert_zindex(
        json!({"elements": [{"id": "A"}, {"id": "B1", "groupIds": ["g1"]}, {"id": "C1", "groupIds": ["g1"]}, {"id": "D2", "groupIds": ["g2"], "isSelected": true}, {"id": "E2", "groupIds": ["g2"], "isSelected": true}], "appState": {"editingGroupId": null}, "operations": [["sendBackward", ["A", "D2", "E2", "B1", "C1"]]]}),
    );
    assert_zindex(
        json!({"elements": [{"id": "A"}, {"id": "B", "groupIds": ["g1"]}, {"id": "C", "groupIds": ["g2", "g1"]}, {"id": "D", "groupIds": ["g2", "g1"], "isSelected": true}], "appState": {"editingGroupId": "g2"}, "operations": [["sendBackward", ["A", "B", "D", "C"]], ["sendBackward", ["A", "B", "D", "C"]]]}),
    );
    assert_zindex(
        json!({"elements": [{"id": "A"}, {"id": "B", "groupIds": ["g2", "g1"]}, {"id": "C", "groupIds": ["g2", "g1"]}, {"id": "D", "groupIds": ["g1"], "isSelected": true}], "appState": {"editingGroupId": "g1"}, "operations": [["sendBackward", ["A", "D", "B", "C"]], ["sendBackward", ["A", "D", "B", "C"]]]}),
    );
    assert_zindex(
        json!({"elements": [{"id": "A"}, {"id": "B", "groupIds": ["g1"]}, {"id": "C", "groupIds": ["g2", "g1"], "isSelected": true}, {"id": "D", "groupIds": ["g2", "g1"], "isDeleted": true}, {"id": "E", "groupIds": ["g2", "g1"], "isSelected": true}], "appState": {"editingGroupId": "g1"}, "operations": [["sendBackward", ["A", "C", "D", "E", "B"]], ["sendBackward", ["A", "C", "D", "E", "B"]]]}),
    );
    assert_zindex(
        json!({"elements": [{"id": "A"}, {"id": "B", "groupIds": ["g1"]}, {"id": "C", "groupIds": ["g2", "g1"]}, {"id": "D", "groupIds": ["g2", "g1"]}, {"id": "E", "groupIds": ["g3", "g1"], "isSelected": true}, {"id": "F", "groupIds": ["g3", "g1"], "isSelected": true}], "appState": {"editingGroupId": "g1"}, "operations": [["sendBackward", ["A", "B", "E", "F", "C", "D"]], ["sendBackward", ["A", "E", "F", "B", "C", "D"]], ["sendBackward", ["A", "E", "F", "B", "C", "D"]]]}),
    );
    assert_zindex(
        json!({"elements": [{"id": "A", "groupIds": ["g1"]}, {"id": "B", "groupIds": ["g2"]}, {"id": "C", "groupIds": ["g1"]}, {"id": "D", "groupIds": ["g2"], "isSelected": true}, {"id": "E", "groupIds": ["g2"], "isSelected": true}], "appState": {"editingGroupId": "g2"}, "operations": [["sendBackward", ["A", "D", "E", "B", "C"]], ["sendBackward", ["A", "D", "E", "B", "C"]]]}),
    );
    assert_zindex(
        json!({"elements": [{"id": "A", "groupIds": ["g1"]}, {"id": "B", "groupIds": ["g2"]}, {"id": "C", "groupIds": ["g1"]}, {"id": "D", "groupIds": ["g2"], "isSelected": true}, {"id": "F"}, {"id": "G", "groupIds": ["g2"], "isSelected": true}], "appState": {"editingGroupId": "g2"}, "operations": [["sendBackward", ["A", "D", "G", "B", "C", "F"]], ["sendBackward", ["A", "D", "G", "B", "C", "F"]]]}),
    );
}

/// zindex.test.tsx: describe("z-index manipulation") / it("bring forward")
#[test]
fn bring_forward() {
    assert_zindex(
        json!({"elements": [{"id": "A"}, {"id": "B", "isSelected": true}, {"id": "C", "isSelected": true}, {"id": "D", "isDeleted": true}, {"id": "E"}], "operations": [["bringForward", ["A", "D", "E", "B", "C"]], ["bringForward", ["A", "D", "E", "B", "C"]]]}),
    );
    assert_zindex(
        json!({"elements": [{"id": "A", "isSelected": true}, {"id": "B", "isSelected": true}, {"id": "C", "isSelected": true}], "operations": [["bringForward", ["A", "B", "C"]]]}),
    );
    assert_zindex(
        json!({"elements": [{"id": "A", "isSelected": true}, {"id": "B", "isDeleted": true}, {"id": "C", "isDeleted": true}, {"id": "D"}, {"id": "E", "isSelected": true}, {"id": "F", "isDeleted": true}, {"id": "G"}], "operations": [["bringForward", ["B", "C", "D", "A", "F", "G", "E"]], ["bringForward", ["B", "C", "D", "F", "G", "A", "E"]], ["bringForward", ["B", "C", "D", "F", "G", "A", "E"]]]}),
    );
    assert_zindex(
        json!({"elements": [{"id": "A", "isSelected": true}, {"id": "B", "isDeleted": true}, {"id": "C", "isDeleted": true}, {"id": "D", "groupIds": ["g1"]}, {"id": "E", "groupIds": ["g1"]}, {"id": "F"}], "operations": [["bringForward", ["B", "C", "D", "E", "A", "F"]], ["bringForward", ["B", "C", "D", "E", "F", "A"]], ["bringForward", ["B", "C", "D", "E", "F", "A"]]]}),
    );
    assert_zindex(
        json!({"elements": [{"id": "A"}, {"id": "B", "isSelected": true}, {"id": "C", "groupIds": ["g2", "g1"]}, {"id": "D", "groupIds": ["g2", "g1"]}, {"id": "E", "groupIds": ["g1"]}, {"id": "F"}], "operations": [["bringForward", ["A", "C", "D", "E", "B", "F"]], ["bringForward", ["A", "C", "D", "E", "F", "B"]], ["bringForward", ["A", "C", "D", "E", "F", "B"]]]}),
    );
    assert_zindex(
        json!({"elements": [{"id": "A"}, {"id": "B", "isSelected": true}, {"id": "C", "groupIds": ["g1"]}, {"id": "D", "groupIds": ["g2", "g1"]}, {"id": "E", "groupIds": ["g2", "g1"]}, {"id": "F"}], "operations": [["bringForward", ["A", "C", "D", "E", "B", "F"]], ["bringForward", ["A", "C", "D", "E", "F", "B"]], ["bringForward", ["A", "C", "D", "E", "F", "B"]]]}),
    );
    assert_zindex(
        json!({"elements": [{"id": "A"}, {"id": "B", "groupIds": ["g2", "g1"], "isSelected": true}, {"id": "C", "groupIds": ["g2", "g1"]}, {"id": "D", "groupIds": ["g1"]}], "appState": {"editingGroupId": "g2"}, "operations": [["bringForward", ["A", "C", "B", "D"]], ["bringForward", ["A", "C", "B", "D"]]]}),
    );
    assert_zindex(
        json!({"elements": [{"id": "A", "groupIds": ["g1"], "isSelected": true}, {"id": "B", "groupIds": ["g2", "g1"]}, {"id": "C", "groupIds": ["g2", "g1"]}, {"id": "D"}], "appState": {"editingGroupId": "g1"}, "operations": [["bringForward", ["B", "C", "A", "D"]], ["bringForward", ["B", "C", "A", "D"]]]}),
    );
    assert_zindex(
        json!({"elements": [{"id": "A", "groupIds": ["g2", "g1"], "isSelected": true}, {"id": "B", "groupIds": ["g2", "g1"], "isSelected": true}, {"id": "C", "groupIds": ["g1"]}, {"id": "D"}], "appState": {"editingGroupId": "g1"}, "operations": [["bringForward", ["C", "A", "B", "D"]], ["bringForward", ["C", "A", "B", "D"]]]}),
    );
    assert_zindex(
        json!({"elements": [{"id": "A", "groupIds": ["g2"], "isSelected": true}, {"id": "B", "groupIds": ["g2"], "isSelected": true}, {"id": "C", "groupIds": ["g1"]}, {"id": "D", "groupIds": ["g2"]}, {"id": "E", "groupIds": ["g1"]}], "appState": {"editingGroupId": "g2"}, "operations": [["bringForward", ["C", "D", "A", "B", "E"]], ["bringForward", ["C", "D", "A", "B", "E"]]]}),
    );
    assert_zindex(
        json!({"elements": [{"id": "A", "groupIds": ["g2"], "isSelected": true}, {"id": "B"}, {"id": "C", "groupIds": ["g2"], "isSelected": true}, {"id": "D", "groupIds": ["g1"]}, {"id": "E", "groupIds": ["g2"]}, {"id": "F", "groupIds": ["g1"]}], "appState": {"editingGroupId": "g2"}, "operations": [["bringForward", ["B", "D", "E", "A", "C", "F"]], ["bringForward", ["B", "D", "E", "A", "C", "F"]]]}),
    );
}

/// zindex.test.tsx: describe("z-index manipulation") / it("bring to front")
#[test]
fn bring_to_front() {
    assert_zindex(
        json!({"elements": [{"id": "0"}, {"id": "A", "isSelected": true}, {"id": "B", "isDeleted": true}, {"id": "C", "isDeleted": true}, {"id": "D"}, {"id": "E", "isSelected": true}, {"id": "F", "isDeleted": true}, {"id": "G"}], "operations": [["bringToFront", ["0", "B", "C", "D", "F", "G", "A", "E"]], ["bringToFront", ["0", "B", "C", "D", "F", "G", "A", "E"]]]}),
    );
    assert_zindex(
        json!({"elements": [{"id": "A", "isSelected": true}, {"id": "B", "isSelected": true}, {"id": "C", "isSelected": true}], "operations": [["bringToFront", ["A", "B", "C"]]]}),
    );
    assert_zindex(
        json!({"elements": [{"id": "A"}, {"id": "B", "isSelected": true}, {"id": "C", "isSelected": true}], "operations": [["bringToFront", ["A", "B", "C"]]]}),
    );
    assert_zindex(
        json!({"elements": [{"id": "A", "isSelected": true}, {"id": "B", "isSelected": true}, {"id": "C"}], "operations": [["bringToFront", ["C", "A", "B"]], ["bringToFront", ["C", "A", "B"]]]}),
    );
    assert_zindex(
        json!({"elements": [{"id": "A"}, {"id": "B", "groupIds": ["g1"]}, {"id": "C", "groupIds": ["g1"], "isSelected": true}, {"id": "D", "groupIds": ["g1"]}, {"id": "E", "groupIds": ["g1"], "isSelected": true}, {"id": "F", "groupIds": ["g2", "g1"]}, {"id": "G", "groupIds": ["g2", "g1"]}, {"id": "H", "groupIds": ["g3", "g1"]}, {"id": "I", "groupIds": ["g3", "g1"]}], "appState": {"editingGroupId": "g1"}, "operations": [["bringToFront", ["A", "B", "D", "F", "G", "H", "I", "C", "E"]], ["bringToFront", ["A", "B", "D", "F", "G", "H", "I", "C", "E"]]]}),
    );
    assert_zindex(
        json!({"elements": [{"id": "A"}, {"id": "B", "groupIds": ["g2", "g1"], "isSelected": true}, {"id": "D", "groupIds": ["g2", "g1"]}, {"id": "C", "groupIds": ["g1"]}], "appState": {"editingGroupId": "g2"}, "operations": [["bringToFront", ["A", "D", "B", "C"]], ["bringToFront", ["A", "D", "B", "C"]]]}),
    );
    assert_zindex(
        json!({"elements": [{"id": "A", "groupIds": ["g2", "g3"], "isSelected": true}, {"id": "B", "groupIds": ["g1", "g3"]}, {"id": "C", "groupIds": ["g2", "g3"]}, {"id": "D", "groupIds": ["g1", "g3"]}], "appState": {"editingGroupId": "g2"}, "operations": [["bringToFront", ["B", "C", "A", "D"]], ["bringToFront", ["B", "C", "A", "D"]]]}),
    );
    assert_zindex(
        json!({"elements": [{"id": "A", "groupIds": ["g2"], "isSelected": true}, {"id": "B", "groupIds": ["g1"]}, {"id": "C", "groupIds": ["g2"]}, {"id": "D", "groupIds": ["g1"]}], "appState": {"editingGroupId": "g2"}, "operations": [["bringToFront", ["B", "C", "A", "D"]], ["bringToFront", ["B", "C", "A", "D"]]]}),
    );
}

/// zindex.test.tsx: describe("z-index manipulation") / it("send to back")
#[test]
fn send_to_back() {
    assert_zindex(
        json!({"elements": [{"id": "A"}, {"id": "B", "isDeleted": true}, {"id": "C"}, {"id": "D", "isDeleted": true}, {"id": "E", "isSelected": true}, {"id": "F", "isDeleted": true}, {"id": "G"}, {"id": "H", "isSelected": true}, {"id": "I"}], "operations": [["sendToBack", ["E", "H", "A", "B", "C", "D", "F", "G", "I"]], ["sendToBack", ["E", "H", "A", "B", "C", "D", "F", "G", "I"]]]}),
    );
    assert_zindex(
        json!({"elements": [{"id": "A", "isSelected": true}, {"id": "B", "isSelected": true}, {"id": "C", "isSelected": true}], "operations": [["sendToBack", ["A", "B", "C"]]]}),
    );
    assert_zindex(
        json!({"elements": [{"id": "A", "isSelected": true}, {"id": "B", "isSelected": true}, {"id": "C"}], "operations": [["sendToBack", ["A", "B", "C"]]]}),
    );
    assert_zindex(
        json!({"elements": [{"id": "A"}, {"id": "B", "isSelected": true}, {"id": "C", "isSelected": true}], "operations": [["sendToBack", ["B", "C", "A"]], ["sendToBack", ["B", "C", "A"]]]}),
    );
    assert_zindex(
        json!({"elements": [{"id": "A"}, {"id": "B", "groupIds": ["g2", "g1"]}, {"id": "C", "groupIds": ["g2", "g1"]}, {"id": "D", "groupIds": ["g3", "g1"]}, {"id": "E", "groupIds": ["g3", "g1"]}, {"id": "F", "groupIds": ["g1"], "isSelected": true}, {"id": "G", "groupIds": ["g1"]}, {"id": "H", "groupIds": ["g1"], "isSelected": true}, {"id": "I", "groupIds": ["g1"]}], "appState": {"editingGroupId": "g1"}, "operations": [["sendToBack", ["A", "F", "H", "B", "C", "D", "E", "G", "I"]], ["sendToBack", ["A", "F", "H", "B", "C", "D", "E", "G", "I"]]]}),
    );
    assert_zindex(
        json!({"elements": [{"id": "A"}, {"id": "B", "groupIds": ["g1"]}, {"id": "C", "groupIds": ["g2", "g1"]}, {"id": "D", "groupIds": ["g2", "g1"], "isSelected": true}], "appState": {"editingGroupId": "g2"}, "operations": [["sendToBack", ["A", "B", "D", "C"]], ["sendToBack", ["A", "B", "D", "C"]]]}),
    );
    assert_zindex(
        json!({"elements": [{"id": "A", "groupIds": ["g1", "g3"]}, {"id": "B", "groupIds": ["g2", "g3"]}, {"id": "C", "groupIds": ["g1", "g3"]}, {"id": "D", "groupIds": ["g2", "g3"], "isSelected": true}], "appState": {"editingGroupId": "g2"}, "operations": [["sendToBack", ["A", "D", "B", "C"]], ["sendToBack", ["A", "D", "B", "C"]]]}),
    );
    assert_zindex(
        json!({"elements": [{"id": "A", "groupIds": ["g1"]}, {"id": "B", "groupIds": ["g2"]}, {"id": "C", "groupIds": ["g1"]}, {"id": "D", "groupIds": ["g2"], "isSelected": true}], "appState": {"editingGroupId": "g2"}, "operations": [["sendToBack", ["A", "D", "B", "C"]], ["sendToBack", ["A", "D", "B", "C"]]]}),
    );
}

/// zindex.test.tsx: describe("z-index manipulation") / it("text-container binding should be atomic")
#[test]
fn text_container_binding_should_be_atomic() {
    assert_zindex(
        json!({"elements": [{"id": "A", "isSelected": true}, {"id": "B"}, {"id": "C", "containerId": "B"}], "operations": [["bringForward", ["B", "C", "A"]], ["sendBackward", ["A", "B", "C"]]]}),
    );
    assert_zindex(
        json!({"elements": [{"id": "A"}, {"id": "B", "isSelected": true}, {"id": "C", "containerId": "B"}], "operations": [["sendBackward", ["B", "C", "A"]], ["bringForward", ["A", "B", "C"]]]}),
    );
    assert_zindex(
        json!({"elements": [{"id": "A", "isSelected": true, "groupIds": ["g1"]}, {"id": "B", "groupIds": ["g1"]}, {"id": "C", "containerId": "B", "groupIds": ["g1"]}], "appState": {"editingGroupId": "g1"}, "operations": [["bringForward", ["B", "C", "A"]], ["sendBackward", ["A", "B", "C"]]]}),
    );
    assert_zindex(
        json!({"elements": [{"id": "A", "groupIds": ["g1"]}, {"id": "B", "groupIds": ["g1"], "isSelected": true}, {"id": "C", "containerId": "B", "groupIds": ["g1"]}], "appState": {"editingGroupId": "g1"}, "operations": [["sendBackward", ["B", "C", "A"]], ["bringForward", ["A", "B", "C"]]]}),
    );
    assert_zindex(
        json!({"elements": [{"id": "A", "groupIds": ["g1"]}, {"id": "B", "isSelected": true, "groupIds": ["g1"]}, {"id": "C"}, {"id": "D", "containerId": "C"}], "appState": {"editingGroupId": "g1"}, "operations": [["bringForward", ["A", "B", "C", "D"]]]}),
    );
}

/// zindex.test.tsx: describe("z-indexing with frames") / it("moving whole frame by one (normalized)")
#[test]
fn moving_whole_frame_by_one_normalized() {
    assert_zindex(
        json!({"elements": [{"id": "F1_1", "frameId": "F1"}, {"id": "F1_2", "frameId": "F1"}, {"id": "F1", "type": "frame", "isSelected": true}, {"id": "R1"}, {"id": "R2"}], "operations": [["bringForward", ["R1", "F1_1", "F1_2", "F1", "R2"]], ["bringForward", ["R1", "R2", "F1_1", "F1_2", "F1"]], ["bringForward", ["R1", "R2", "F1_1", "F1_2", "F1"]], ["sendBackward", ["R1", "F1_1", "F1_2", "F1", "R2"]], ["sendBackward", ["F1_1", "F1_2", "F1", "R1", "R2"]], ["sendBackward", ["F1_1", "F1_2", "F1", "R1", "R2"]]]}),
    );
}

/// zindex.test.tsx: describe("z-indexing with frames") / it("moving whole frame by one (DENORMALIZED)")
#[test]
fn moving_whole_frame_by_one_denormalized() {
    assert_zindex(
        json!({"elements": [{"id": "F1_1", "frameId": "F1"}, {"id": "F1", "type": "frame", "isSelected": true}, {"id": "F1_2", "frameId": "F1"}, {"id": "R1"}, {"id": "R2"}], "operations": [["bringForward", ["R1", "F1_1", "F1", "F1_2", "R2"]], ["bringForward", ["R1", "R2", "F1_1", "F1", "F1_2"]], ["bringForward", ["R1", "R2", "F1_1", "F1", "F1_2"]]]}),
    );
    assert_zindex(
        json!({"elements": [{"id": "F1_1", "frameId": "F1"}, {"id": "F1", "type": "frame", "isSelected": true}, {"id": "R1"}, {"id": "F1_2", "frameId": "F1"}, {"id": "R2"}], "operations": [["bringForward", ["R1", "F1_1", "F1", "R2", "F1_2"]], ["bringForward", ["R1", "R2", "F1_1", "F1", "F1_2"]], ["bringForward", ["R1", "R2", "F1_1", "F1", "F1_2"]]]}),
    );
    assert_zindex(
        json!({"elements": [{"id": "F1_1", "frameId": "F1"}, {"id": "R1"}, {"id": "F1", "type": "frame", "isSelected": true}, {"id": "R2"}, {"id": "F1_2", "frameId": "F1"}, {"id": "R3"}], "operations": [["bringForward", ["R1", "F1_1", "R2", "F1", "R3", "F1_2"]], ["bringForward", ["R1", "R2", "F1_1", "R3", "F1", "F1_2"]], ["bringForward", ["R1", "R2", "R3", "F1_1", "F1", "F1_2"]]]}),
    );
    assert_zindex(
        json!({"elements": [{"id": "F1_1", "frameId": "F1"}, {"id": "R1"}, {"id": "F1", "type": "frame", "isSelected": true}, {"id": "R2"}, {"id": "F1_2", "frameId": "F1"}, {"id": "R3"}], "operations": [["sendBackward", ["F1_1", "F1", "R1", "F1_2", "R2", "R3"]], ["sendBackward", ["F1_1", "F1", "F1_2", "R1", "R2", "R3"]]]}),
    );
}

/// zindex.test.tsx: describe("z-indexing with frames") / it("moving selected frame children by one (normalized)")
#[test]
fn moving_selected_frame_children_by_one_normalized() {
    assert_zindex(
        json!({"elements": [{"id": "F1_1", "frameId": "F1", "isSelected": true}, {"id": "F1_2", "frameId": "F1"}, {"id": "F1", "type": "frame"}, {"id": "R1"}], "operations": [["bringForward", ["F1_2", "F1_1", "F1", "R1"]], ["bringForward", ["F1_2", "F1_1", "F1", "R1"]]]}),
    );
    assert_zindex(
        json!({"elements": [{"id": "F1_1", "frameId": "F1", "isSelected": true}, {"id": "F1_2", "frameId": "F1"}, {"id": "F1", "type": "frame"}, {"id": "R1"}, {"id": "F2_1", "frameId": "F2", "isSelected": true}, {"id": "F2_2", "frameId": "F2"}, {"id": "F2", "type": "frame"}, {"id": "R2"}], "operations": [["bringForward", ["F1_2", "F1_1", "F1", "R1", "F2_2", "F2_1", "F2", "R2"]], ["bringForward", ["F1_2", "F1_1", "F1", "R1", "F2_2", "F2_1", "F2", "R2"]]]}),
    );
}

/// zindex.test.tsx: describe("z-indexing with frames") / it("moving selected frame children by one (DENORMALIZED)")
#[test]
fn moving_selected_frame_children_by_one_denormalized() {
    assert_zindex(
        json!({"elements": [{"id": "F1_1", "frameId": "F1", "isSelected": true}, {"id": "F1", "type": "frame"}, {"id": "F1_2", "frameId": "F1"}, {"id": "R1"}], "operations": [["bringForward", ["F1", "F1_2", "F1_1", "R1"]], ["bringForward", ["F1", "F1_2", "F1_1", "R1"]], ["sendBackward", ["F1", "F1_1", "F1_2", "R1"]], ["sendBackward", ["F1", "F1_1", "F1_2", "R1"]]]}),
    );
    assert_zindex(
        json!({"elements": [{"id": "F1_1", "frameId": "F1", "isSelected": true}, {"id": "R1"}, {"id": "F1", "type": "frame"}, {"id": "F1_2", "frameId": "F1"}, {"id": "R2"}], "operations": [["bringForward", ["R1", "F1", "F1_2", "F1_1", "R2"]], ["bringForward", ["R1", "F1", "F1_2", "F1_1", "R2"]], ["sendBackward", ["R1", "F1", "F1_1", "F1_2", "R2"]], ["sendBackward", ["R1", "F1", "F1_1", "F1_2", "R2"]]]}),
    );
}

/// zindex.test.tsx: describe("z-indexing with frames") / it("moving whole frame to front/end")
#[test]
fn moving_whole_frame_to_front_end() {
    assert_zindex(
        json!({"elements": [{"id": "F1_1", "frameId": "F1"}, {"id": "F1_2", "frameId": "F1"}, {"id": "F1", "type": "frame", "isSelected": true}, {"id": "R1"}, {"id": "R2"}], "operations": [["bringToFront", ["R1", "R2", "F1_1", "F1_2", "F1"]], ["bringToFront", ["R1", "R2", "F1_1", "F1_2", "F1"]], ["sendToBack", ["F1_1", "F1_2", "F1", "R1", "R2"]], ["sendToBack", ["F1_1", "F1_2", "F1", "R1", "R2"]]]}),
    );
    assert_zindex(
        json!({"elements": [{"id": "F1_1", "frameId": "F1"}, {"id": "F1", "type": "frame", "isSelected": true}, {"id": "F1_2", "frameId": "F1"}, {"id": "R1"}, {"id": "R2"}], "operations": [["bringToFront", ["R1", "R2", "F1_1", "F1", "F1_2"]], ["bringToFront", ["R1", "R2", "F1_1", "F1", "F1_2"]], ["sendToBack", ["F1_1", "F1", "F1_2", "R1", "R2"]], ["sendToBack", ["F1_1", "F1", "F1_2", "R1", "R2"]]]}),
    );
    assert_zindex(
        json!({"elements": [{"id": "F1_1", "frameId": "F1"}, {"id": "F1", "type": "frame", "isSelected": true}, {"id": "R1"}, {"id": "F1_2", "frameId": "F1"}, {"id": "R2"}], "operations": [["bringToFront", ["R1", "R2", "F1_1", "F1", "F1_2"]]]}),
    );
    assert_zindex(
        json!({"elements": [{"id": "F1_1", "frameId": "F1"}, {"id": "R1"}, {"id": "F1", "type": "frame", "isSelected": true}, {"id": "R2"}, {"id": "F1_2", "frameId": "F1"}, {"id": "R3"}], "operations": [["bringToFront", ["R1", "R2", "R3", "F1_1", "F1", "F1_2"]]]}),
    );
}

/// zindex.test.tsx: describe("z-indexing with frames") / it("bringing to front / sending to back children of MULTIPLE frames at once moves all of them")
#[test]
fn bringing_to_front_sending_to_back_children_of_multiple_frames_at_once_moves_all_of_them() {
    assert_zindex(
        json!({"elements": [{"id": "F1_1", "frameId": "F1", "isSelected": true}, {"id": "F1_2", "frameId": "F1"}, {"id": "F1", "type": "frame"}, {"id": "F2_1", "frameId": "F2", "isSelected": true}, {"id": "F2_2", "frameId": "F2"}, {"id": "F2", "type": "frame"}], "operations": [["bringToFront", ["F1_2", "F1", "F1_1", "F2_2", "F2", "F2_1"]], ["sendToBack", ["F1_1", "F1_2", "F1", "F2_1", "F2_2", "F2"]]]}),
    );
}

/// zindex.test.tsx: describe("z-indexing with frames") / it("send to back / bring to front of a grouped frame child (in group-editing mode) must not duplicate elements")
#[test]
fn send_to_back_bring_to_front_of_a_grouped_frame_child_in_group_editing_mode_must_not_duplicate_elements(
) {
    assert_zindex(
        json!({"elements": [{"id": "F1_1", "frameId": "F1", "groupIds": ["g1"]}, {"id": "F1_2", "frameId": "F1", "groupIds": ["g1"], "isSelected": true}, {"id": "F1", "type": "frame"}, {"id": "F2_1", "frameId": "F2", "groupIds": ["g2"]}, {"id": "F2_2", "frameId": "F2", "groupIds": ["g2"]}, {"id": "F2", "type": "frame"}], "appState": {"editingGroupId": "g1"}, "operations": [["sendToBack", ["F1_2", "F1_1", "F1", "F2_1", "F2_2", "F2"]], ["bringToFront", ["F1_1", "F1", "F1_2", "F2_1", "F2_2", "F2"]]]}),
    );
}

/// zindex.test.tsx: describe("z-index reordering with broken contiguity (invariant-violating input)") / it("discontiguous frame children (foreign frame's child interleaved in span)")
#[test]
fn broken_contiguity_discontiguous_frame_children_foreign_frame_s_child_interleaved_in_span() {
    assert_reorder_preserves_elements(
        json!([{"id": "F1_1", "frameId": "F1", "isSelected": true}, {"id": "F2_1", "frameId": "F2"}, {"id": "F1_2", "frameId": "F1"}, {"id": "F1", "type": "frame"}, {"id": "F2", "type": "frame"}]),
        json!(null),
        json!([
            ["bringForward", ["F2_1", "F1_2", "F1_1", "F1", "F2"]],
            ["sendBackward", ["F1_1", "F2_1", "F1_2", "F1", "F2"]],
            ["bringToFront", ["F2_1", "F1_2", "F1", "F1_1", "F2"]],
            ["sendToBack", ["F1_1", "F2_1", "F1_2", "F1", "F2"]]
        ]),
    );
}

/// zindex.test.tsx: describe("z-index reordering with broken contiguity (invariant-violating input)") / it("discontiguous group, whole group selected")
#[test]
fn broken_contiguity_discontiguous_group_whole_group_selected() {
    assert_reorder_preserves_elements(
        json!([{"id": "A", "groupIds": ["g1"], "isSelected": true}, {"id": "B"}, {"id": "C", "groupIds": ["g1"], "isSelected": true}, {"id": "D"}]),
        json!(null),
        json!([
            ["bringForward", ["B", "A", "D", "C"]],
            ["sendBackward", ["A", "C", "B", "D"]],
            ["bringToFront", ["B", "D", "A", "C"]],
            ["sendToBack", ["A", "C", "B", "D"]]
        ]),
    );
}

/// zindex.test.tsx: describe("z-index reordering with broken contiguity (invariant-violating input)") / it("discontiguous group, single member selected in group-editing mode")
#[test]
fn broken_contiguity_discontiguous_group_single_member_selected_in_group_editing_mode() {
    assert_reorder_preserves_elements(
        json!([{"id": "A", "groupIds": ["g1"]}, {"id": "B"}, {"id": "C", "groupIds": ["g1"], "isSelected": true}, {"id": "D"}]),
        json!({"editingGroupId": "g1"}),
        json!([
            ["bringForward", ["A", "B", "C", "D"]],
            ["sendBackward", ["C", "A", "B", "D"]],
            ["bringToFront", ["A", "B", "C", "D"]],
            ["sendToBack", ["C", "A", "B", "D"]]
        ]),
    );
}

/// zindex.test.tsx: describe("z-index reordering with broken contiguity (invariant-violating input)") / it("two interleaved groups, both fully selected")
#[test]
fn broken_contiguity_two_interleaved_groups_both_fully_selected() {
    assert_reorder_preserves_elements(
        json!([{"id": "A", "groupIds": ["g1"], "isSelected": true}, {"id": "X", "groupIds": ["g2"], "isSelected": true}, {"id": "C", "groupIds": ["g1"], "isSelected": true}, {"id": "Y", "groupIds": ["g2"], "isSelected": true}, {"id": "Z"}]),
        json!(null),
        json!([
            ["bringForward", ["Z", "A", "X", "C", "Y"]],
            ["sendBackward", ["A", "X", "C", "Y", "Z"]],
            ["bringToFront", ["Z", "A", "X", "C", "Y"]],
            ["sendToBack", ["A", "X", "C", "Y", "Z"]]
        ]),
    );
}

/// zindex.test.tsx: describe("z-index reordering with inconsistent group-editing state") / it("does not duplicate or drop elements when selected elements fall outside the edited group scope")
#[test]
fn does_not_duplicate_or_drop_elements_when_selected_elements_fall_outside_the_edited_group_scope()
{
    assert_zindex(
        json!({"elements": [{"id": "A", "groupIds": ["g1"], "isSelected": true}, {"id": "C", "groupIds": ["g1"]}, {"id": "X", "groupIds": ["g2"]}, {"id": "Y", "groupIds": ["g2"]}, {"id": "R"}], "appState": {"editingGroupId": "g2"}, "operations": [["sendToBack", ["A", "C", "X", "Y", "R"]]]}),
    );
    assert_zindex(
        json!({"elements": [{"id": "A", "groupIds": ["g1"]}, {"id": "C", "groupIds": ["g1"]}, {"id": "X", "groupIds": ["g2"], "isSelected": true}, {"id": "Y", "groupIds": ["g2"]}, {"id": "R"}], "appState": {"editingGroupId": "g1"}, "operations": [["bringToFront", ["A", "C", "X", "Y", "R"]]]}),
    );
}
