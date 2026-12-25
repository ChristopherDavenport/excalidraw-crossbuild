//! Port of the element-level tests in
//! `packages/excalidraw/tests/element/duplicate.test.tsx` (`duplicateElement`,
//! `duplicateElements`, and the Cmd+D cases of "group-related duplication" and
//! "duplication z-order"). The alt-drag, list-marker and text-editing cases
//! drive the UI and are not ported.

use std::collections::HashMap;

use serde_json::{json, Value};

use excalidraw_crossbuild_core::actions::duplicate::DuplicateKind;
use excalidraw_crossbuild_core::actions::new_element::new_element_from_json;
use excalidraw_crossbuild_core::actions::{
    action_duplicate_selection, duplicate_element, duplicate_elements,
    insert::replace_all_elements, select_groups_for_selected_elements, DuplicateOptions,
    ElementsState,
};
use excalidraw_crossbuild_core::env::{DeterministicEnv, Env};
use excalidraw_crossbuild_core::model::{BoundElement, BoundElementType, Element, Field};
use excalidraw_crossbuild_core::text::measurements::TestMeasurer;

/// `API.createElement(spec)`: the type's constructor, then the remaining
/// props as given.
fn create(env: &mut dyn Env, spec: Value) -> Element {
    let type_name = spec["type"].as_str().unwrap().to_owned();
    let mut opts = spec.as_object().unwrap().clone();
    if type_name == "text" && !opts.contains_key("text") {
        opts.insert("text".into(), json!(""));
    }
    let el = new_element_from_json(&type_name, &opts, &TestMeasurer::new(), env).unwrap();
    let mut value = el.to_json();
    for (k, v) in spec.as_object().unwrap() {
        value[k] = v.clone();
    }
    Element::from_json(value).unwrap()
}

fn binding(element_id: &str) -> Value {
    json!({"elementId": element_id, "fixedPoint": [0.5, 1], "mode": "orbit"})
}

fn everything(elements: &[Element], env: &mut dyn Env) -> Vec<Element> {
    duplicate_elements(
        elements,
        DuplicateKind::Everything {
            preserve_frame_children_order: false,
        },
        &DuplicateOptions::default(),
        env,
    )
    .into_duplicated_elements()
}

fn start_id(el: &Element) -> Option<&str> {
    el.linear()
        .unwrap()
        .start_binding
        .as_ref()
        .map(|b| b.element_id.as_str())
}

fn end_id(el: &Element) -> Option<&str> {
    el.linear()
        .unwrap()
        .end_binding
        .as_ref()
        .map(|b| b.element_id.as_str())
}

fn container_id(el: &Element) -> Option<&str> {
    el.text().unwrap().container_id.as_deref()
}

/// it.each([123, 0, null])("preserves created=%s on a deep copy and resets it
/// for a new instance")
#[test]
fn preserves_created_on_a_deep_copy_and_resets_it_for_a_new_instance() {
    for created in [json!(123), json!(0), Value::Null] {
        let mut env = DeterministicEnv::new(1);
        let element = create(&mut env, json!({"type": "rectangle", "created": created}));
        let cloned = element.clone();
        let duplicate = duplicate_element(None, &mut HashMap::new(), &element, false, &mut env);

        assert_eq!(cloned, element);
        assert_eq!(duplicate.created, Field::Set(env.now_ms()));
        assert_eq!(duplicate.version, element.version);
        assert_eq!(duplicate.version_nonce, element.version_nonce);
        assert_ne!(duplicate.id, element.id);
        assert_eq!(element.to_json()["created"], created);
    }
}

/// it("clones arrow element")
#[test]
fn clones_arrow_element() {
    let mut env = DeterministicEnv::new(1);
    let element = create(
        &mut env,
        json!({
            "type": "arrow", "x": 0, "y": 0, "strokeColor": "#000000", "backgroundColor": "transparent",
            "fillStyle": "hachure", "strokeWidth": 1, "strokeStyle": "solid", "roundness": {"type": 3},
            "roughness": 1, "opacity": 100, "points": [[1, 2], [3, 4]],
        }),
    );
    let copy = duplicate_element(None, &mut HashMap::new(), &element, true, &mut env);

    assert_ne!(copy.id, element.id);
    assert_ne!(copy.seed, element.seed);
    let mut expected = element.to_json();
    let actual = copy.to_json();
    for key in ["id", "seed", "version", "versionNonce"] {
        expected[key] = actual[key].clone();
    }
    assert_eq!(actual, expected);
}

/// it("clones text element")
#[test]
fn clones_text_element() {
    let mut env = DeterministicEnv::new(1);
    let element = create(
        &mut env,
        json!({
            "type": "text", "x": 0, "y": 0, "strokeColor": "#000000", "backgroundColor": "transparent",
            "fillStyle": "hachure", "strokeWidth": 1, "strokeStyle": "solid", "roundness": null,
            "roughness": 1, "opacity": 100, "text": "hello", "fontSize": 20, "fontFamily": 1,
            "textAlign": "left", "verticalAlign": "top",
        }),
    );
    let copy = duplicate_element(None, &mut HashMap::new(), &element, false, &mut env);
    assert!(copy.points().is_none());
    assert_ne!(copy.id, element.id);
    assert_eq!(copy.text(), element.text());
}

/// it("duplicateElements should clone bindings")
#[test]
fn duplicate_elements_should_clone_bindings() {
    let mut env = DeterministicEnv::new(1);
    let rectangle1 = create(
        &mut env,
        json!({"type": "rectangle", "id": "rectangle1", "boundElements": [
            {"id": "arrow1", "type": "arrow"},
            {"id": "arrow2", "type": "arrow"},
            {"id": "text1", "type": "text"},
        ]}),
    );
    let text1 = create(
        &mut env,
        json!({"type": "text", "id": "text1", "containerId": "rectangle1"}),
    );
    let arrow1 = create(
        &mut env,
        json!({"type": "arrow", "id": "arrow1", "startBinding": binding("rectangle1")}),
    );
    let arrow2 = create(
        &mut env,
        json!({"type": "arrow", "id": "arrow2", "endBinding": binding("rectangle1"),
               "boundElements": [{"id": "text2", "type": "text"}]}),
    );
    let text2 = create(
        &mut env,
        json!({"type": "text", "id": "text2", "containerId": "arrow2"}),
    );

    let orig = vec![rectangle1, text1, arrow1, arrow2, text2];
    let dup = everything(&orig, &mut env);

    assert_eq!(
        orig.iter().map(Element::type_name).collect::<Vec<_>>(),
        dup.iter().map(Element::type_name).collect::<Vec<_>>()
    );
    for (o, c) in orig.iter().zip(&dup) {
        assert_ne!(o.id, c.id);
        if let Some(t) = o.text() {
            assert_ne!(t.container_id.as_deref(), container_id(c));
        }
        if let Some(l) = o.linear() {
            match &l.start_binding {
                Some(b) => assert_ne!(Some(b.element_id.as_str()), start_id(c)),
                None => assert_eq!(start_id(c), None),
            }
            match &l.end_binding {
                Some(b) => assert_ne!(Some(b.element_id.as_str()), end_id(c)),
                None => assert_eq!(end_id(c), None),
            }
        }
    }

    let (rect, t1, a2, label) = (&dup[0], &dup[1], &dup[3], &dup[4]);
    let bound = rect.bound_elements.as_ref().unwrap();
    assert_eq!(container_id(t1), Some(rect.id.as_str()));
    assert!(bound.contains(&BoundElement {
        id: t1.id.clone(),
        kind: BoundElementType::Text
    }));
    for arrow in dup.iter().filter(|e| e.type_name() == "arrow") {
        assert!(bound.contains(&BoundElement {
            id: arrow.id.clone(),
            kind: BoundElementType::Arrow
        }));
        if let Some(id) = end_id(arrow) {
            assert_eq!(id, rect.id);
        }
        if let Some(id) = start_id(arrow) {
            assert_eq!(id, rect.id);
        }
    }
    assert_eq!(
        a2.bound_elements,
        Some(vec![BoundElement {
            id: label.id.clone(),
            kind: BoundElementType::Text
        }])
    );
    assert_eq!(container_id(label), Some(a2.id.as_str()));
}

/// it("should remove id references of elements that aren't found")
#[test]
fn should_remove_id_references_of_elements_that_arent_found() {
    let mut env = DeterministicEnv::new(1);
    let rectangle1 = create(
        &mut env,
        json!({"type": "rectangle", "id": "rectangle1", "boundElements": [
            {"id": "arrow1", "type": "arrow"},
            {"id": "arrow-not-exists", "type": "arrow"},
            {"id": "text-not-exists", "type": "text"},
        ]}),
    );
    let arrow1 = create(
        &mut env,
        json!({"type": "arrow", "id": "arrow1", "startBinding": binding("rectangle1")}),
    );
    let text1 = create(
        &mut env,
        json!({"type": "text", "id": "text1", "containerId": "rectangle-not-exists"}),
    );
    let arrow2 = create(
        &mut env,
        json!({"type": "arrow", "id": "arrow2", "startBinding": binding("rectangle1"),
               "endBinding": binding("rectangle-not-exists")}),
    );
    let arrow3 = create(
        &mut env,
        json!({"type": "arrow", "id": "arrow3", "startBinding": binding("rectangle-not-exists"),
               "endBinding": binding("rectangle1")}),
    );

    let orig = vec![rectangle1, text1, arrow1, arrow2.clone(), arrow3.clone()];
    let dup = everything(&orig, &mut env);
    let (rect, t1, a1, a2, a3) = (&dup[0], &dup[1], &dup[2], &dup[3], &dup[4]);

    assert_eq!(
        rect.bound_elements,
        Some(vec![BoundElement {
            id: a1.id.clone(),
            kind: BoundElementType::Arrow
        }])
    );
    assert_eq!(container_id(t1), None);

    let mut expected = arrow2.linear().unwrap().start_binding.clone().unwrap();
    expected.element_id = rect.id.clone();
    assert_eq!(a2.linear().unwrap().start_binding, Some(expected));
    assert_eq!(end_id(a2), None);
    assert_eq!(start_id(a3), None);
    let mut expected = arrow3.linear().unwrap().end_binding.clone().unwrap();
    expected.element_id = rect.id.clone();
    assert_eq!(a3.linear().unwrap().end_binding, Some(expected));
}

/// it("should regenerate all group ids and keep them consistent across elements")
#[test]
fn should_regenerate_all_group_ids_and_keep_them_consistent_across_elements() {
    let mut env = DeterministicEnv::new(1);
    let r1 = create(&mut env, json!({"type": "rectangle", "groupIds": ["g1"]}));
    let r2 = create(
        &mut env,
        json!({"type": "rectangle", "groupIds": ["g2", "g1"]}),
    );
    let r3 = create(
        &mut env,
        json!({"type": "rectangle", "groupIds": ["g2", "g1"]}),
    );
    let dup = everything(&[r1.clone(), r2.clone(), r3], &mut env);

    assert_ne!(r1.group_ids[0], dup[0].group_ids[0]);
    assert_ne!(r2.group_ids[0], dup[1].group_ids[0]);
    assert_ne!(r2.group_ids[1], dup[1].group_ids[1]);

    assert_eq!(dup[0].group_ids[0], dup[1].group_ids[1]);
    assert_eq!(dup[1].group_ids[0], dup[2].group_ids[0]);
    assert_eq!(dup[1].group_ids[1], dup[2].group_ids[1]);
}

/// it("should keep and regenerate ids of groups even if invalid")
#[test]
fn should_keep_and_regenerate_ids_of_groups_even_if_invalid() {
    let mut env = DeterministicEnv::new(1);
    let r1 = create(&mut env, json!({"type": "rectangle", "groupIds": ["g1"]}));
    let dup = everything(std::slice::from_ref(&r1), &mut env);
    assert_eq!(dup[0].group_ids.len(), 1);
    assert_ne!(r1.group_ids[0], dup[0].group_ids[0]);
}

/// `API.setElements(elements)` + `API.setSelectedElements(selected,
/// editingGroupId)` + Cmd+D: the ids afterwards, a clone written as `x'`,
/// and the ids of the duplicates (the new selection).
fn cmd_d(
    specs: &[Value],
    selected: &[&str],
    editing_group_id: Option<&str>,
) -> (Vec<String>, Vec<String>) {
    let mut env = DeterministicEnv::new(1);
    let mut elements: Vec<Element> = specs.iter().map(|s| create(&mut env, s.clone())).collect();
    replace_all_elements(&mut elements, &mut env).unwrap();
    let state = select_groups_for_selected_elements(
        &ElementsState {
            editing_group_id: editing_group_id.map(str::to_owned),
            ..ElementsState::with_selected(selected.iter().copied())
        },
        &elements,
    );
    let res = action_duplicate_selection(&mut elements, &state, &mut env).unwrap();
    let orig_of: HashMap<&String, &String> = res
        .orig_id_to_duplicate_id
        .iter()
        .map(|(k, v)| (v, k))
        .collect();
    let name = |id: &String| match orig_of.get(id) {
        Some(orig) => format!("{orig}'"),
        None => id.clone(),
    };
    (
        elements.iter().map(|e| name(&e.id)).collect(),
        res.duplicated_ids.iter().map(name).collect(),
    )
}

/// describe("group-related duplication") / it("action-duplicating within group")
#[test]
fn action_duplicating_within_group() {
    let (ids, duplicated) = cmd_d(
        &[
            json!({"type": "rectangle", "id": "r1", "x": 0, "y": 0, "groupIds": ["group1"]}),
            json!({"type": "rectangle", "id": "r2", "x": 10, "y": 10, "groupIds": ["group1"]}),
        ],
        &["r2"],
        Some("group1"),
    );
    assert_eq!(ids, ["r1", "r2", "r2'"]);
    assert_eq!(duplicated, ["r2'"]);
}

/// it("duplication z order with Cmd+D for the lowest / highest z-ordered
/// element should be +1 for the clone")
#[test]
fn duplication_z_order_with_cmd_d() {
    let specs = [
        json!({"type": "rectangle", "id": "r1", "x": 0, "y": 0}),
        json!({"type": "rectangle", "id": "r2", "x": 10, "y": 10}),
        json!({"type": "rectangle", "id": "r3", "x": 20, "y": 20}),
    ];
    assert_eq!(cmd_d(&specs, &["r1"], None).0, ["r1", "r1'", "r2", "r3"]);
    assert_eq!(cmd_d(&specs, &["r3"], None).0, ["r1", "r2", "r3", "r3'"]);
}
