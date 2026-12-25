//! Ports of the element-data tests of
//! `packages/excalidraw/tests/element/elbowArrow.test.tsx`: routing through
//! `scene.mutateElement`, binding with `bindBindingElement`, duplication and
//! changing the arrow type of an inside bound arrow.
//!
//! Upstream draws the arrows of the duplication tests with the pointer; here
//! they are made as in "can generate proper points for bound elbow arrow",
//! which gives the same route. The tests of pointer gestures (segment
//! dragging, binding while dragging, click-to-place) need the editor and
//! are not ported; `golden/cases/elbow-*.json` cover the editing operations
//! against upstream output.

use excalidraw_crossbuild_core::actions::duplicate::action_duplicate_selection;
use excalidraw_crossbuild_core::actions::ElementsState;
use excalidraw_crossbuild_core::geometry::binding::StartOrEnd;
use excalidraw_crossbuild_core::geometry::elbow_arrow::validate_elbow_points_default;
use excalidraw_crossbuild_core::model::BindMode;
use excalidraw_crossbuild_core::mutate::scene_mutate_element;
use excalidraw_crossbuild_core::text::TestMeasurer;
use excalidraw_crossbuild_core::transform::properties::ArrowType;
use excalidraw_crossbuild_core::transform::{
    bind_binding_element, change_property, Property, PropertyTarget,
};
use excalidraw_crossbuild_core::{DeterministicEnv, Element};
use serde_json::{json, Value};

/// `API.createElement` (`tests/helpers/api.ts`) with upstream's defaults.
fn create(id: &str, kind: &str, extra: Value) -> Element {
    let mut v = json!({
        "id": id, "type": kind, "x": 0, "y": 0, "width": 100, "height": 100, "angle": 0,
        "strokeColor": "#1e1e1e", "backgroundColor": "transparent", "fillStyle": "solid",
        "strokeWidth": 2, "strokeStyle": "solid", "roughness": 1, "opacity": 100, "groupIds": [],
        "frameId": null, "index": null, "roundness": null, "seed": 1, "version": 1, "versionNonce": 0,
        "isDeleted": false, "boundElements": null, "updated": 1, "link": null, "locked": false
    });
    if kind == "arrow" {
        for (k, val) in [
            ("points", json!([[0, 0], [100, 100]])),
            ("startBinding", Value::Null),
            ("endBinding", Value::Null),
            ("startArrowhead", Value::Null),
            ("endArrowhead", json!("arrow")),
            ("elbowed", json!(false)),
            ("fixedSegments", Value::Null),
            ("startIsSpecial", Value::Null),
            ("endIsSpecial", Value::Null),
        ] {
            v[k] = val;
        }
    }
    for (k, val) in extra.as_object().unwrap() {
        v[k.as_str()] = val.clone();
    }
    Element::from_json(v).unwrap()
}

fn mutate(elements: &mut [Element], id: &str, env: &mut DeterministicEnv, updates: Value) {
    let index = elements.iter().position(|e| e.id == id).unwrap();
    let Value::Object(updates) = updates else {
        unreachable!()
    };
    scene_mutate_element(elements, index, env, &updates).unwrap();
}

fn get<'a>(elements: &'a [Element], id: &str) -> &'a Element {
    elements.iter().find(|e| e.id == id).unwrap()
}

fn points(element: &Element) -> Vec<[f64; 2]> {
    element.points().unwrap().to_vec()
}

/// `toCloselyEqualPoints` (`setupTests.ts`). Called without a precision
/// upstream compares to within `10 ** 2` (`1 / undefined` is `NaN`, not 0),
/// loose enough that some expected points upstream are not what it computes
/// (the bound arrow's `[39, 0] .. [78, 200]` comes out `[44, 0] .. [88, 200]`,
/// see `golden/cases/elbow-bind.json`). These ports check upstream's actual
/// output to 0.01.
fn assert_closely_equal_points(received: &[[f64; 2]], expected: &[[f64; 2]]) {
    assert!(
        received.len() >= expected.len(),
        "{received:?} vs {expected:?}"
    );
    for (r, e) in received.iter().zip(expected) {
        assert!(
            (r[0] - e[0]).abs() < 0.01 && (r[1] - e[1]).abs() < 0.01,
            "{received:?} vs {expected:?}"
        );
    }
}

#[test]
fn can_properly_generate_orthogonal_arrow_points() {
    let mut env = DeterministicEnv::new(1);
    let mut elements = vec![create("arrow", "arrow", json!({ "elbowed": true }))];
    mutate(
        &mut elements,
        "arrow",
        &mut env,
        json!({ "points": [[-45.0, -100.1], [45.0, 99.9]] }),
    );
    let arrow = get(&elements, "arrow");
    assert_eq!(
        points(arrow),
        vec![[0.0, 0.0], [0.0, 100.0], [90.0, 100.0], [90.0, 200.0]]
    );
    assert_eq!(arrow.x, -45.0);
    assert_eq!(arrow.y, -100.1);
    assert_eq!(arrow.width, 90.0);
    assert_eq!(arrow.height, 200.0);
}

#[test]
fn can_move_an_elbow_arrow_to_the_origin_while_routing_it() {
    let mut env = DeterministicEnv::new(1);
    let mut elements = vec![create(
        "arrow",
        "arrow",
        json!({ "elbowed": true, "x": 5, "y": 5, "points": [[0, 0], [100, 0]] }),
    )];
    mutate(
        &mut elements,
        "arrow",
        &mut env,
        json!({ "x": 0, "y": 0, "points": [[0, 0], [100, 0]] }),
    );
    let arrow = get(&elements, "arrow");
    assert_eq!([arrow.x, arrow.y], [0.0, 0.0]);
}

/// The scene of "can generate proper points for bound elbow arrow": two
/// rectangles and an elbow arrow bound to both, routed.
fn bound_elbow_arrow_scene(env: &mut DeterministicEnv) -> Vec<Element> {
    let mut elements = vec![
        create(
            "rectangle1",
            "rectangle",
            json!({ "x": -150, "y": -150, "width": 100, "height": 100 }),
        ),
        create(
            "rectangle2",
            "rectangle",
            json!({ "x": 50, "y": 50, "width": 100, "height": 100 }),
        ),
        create(
            "arrow",
            "arrow",
            json!({
                "elbowed": true, "x": -45, "y": -100.1, "width": 90, "height": 200,
                "points": [[0, 0], [90, 200]]
            }),
        ),
    ];
    assert!(bind_binding_element(
        &mut elements,
        "arrow",
        "rectangle1",
        BindMode::Orbit,
        StartOrEnd::Start,
        None,
        env,
    ));
    assert!(bind_binding_element(
        &mut elements,
        "arrow",
        "rectangle2",
        BindMode::Orbit,
        StartOrEnd::End,
        None,
        env,
    ));
    let arrow = get(&elements, "arrow").linear().unwrap();
    assert!(arrow.start_binding.is_some());
    assert!(arrow.end_binding.is_some());
    mutate(
        &mut elements,
        "arrow",
        env,
        json!({ "points": [[0, 0], [90, 200]] }),
    );
    elements
}

#[test]
fn can_generate_proper_points_for_bound_elbow_arrow() {
    let mut env = DeterministicEnv::new(1);
    let elements = bound_elbow_arrow_scene(&mut env);
    assert_closely_equal_points(
        &points(get(&elements, "arrow")),
        &[[0.0, 0.0], [44.0, 0.0], [44.0, 200.0], [88.0, 200.0]],
    );
}

#[test]
fn keeps_arrow_shape_when_the_whole_set_of_arrow_and_bindables_are_duplicated() {
    let mut env = DeterministicEnv::new(1);
    let mut elements = bound_elbow_arrow_scene(&mut env);
    let state = ElementsState::with_selected(["rectangle1", "rectangle2", "arrow"]);
    let result = action_duplicate_selection(&mut elements, &state, &mut env).unwrap();
    assert_eq!(elements.len(), 6);
    let duplicated = get(&elements, &result.orig_id_to_duplicate_id["arrow"]);
    assert_ne!(duplicated.id, "arrow");
    assert!(duplicated.is_elbow_arrow());
    assert_closely_equal_points(
        &points(duplicated),
        &[[0.0, 0.0], [44.0, 0.0], [44.0, 200.0], [88.0, 200.0]],
    );
    let arrow = get(&elements, "arrow").linear().unwrap();
    assert!(arrow.start_binding.is_some());
    assert!(arrow.end_binding.is_some());
}

#[test]
fn changes_arrow_shape_to_unbind_variant_if_only_the_connected_elbow_arrow_is_duplicated() {
    let mut env = DeterministicEnv::new(1);
    let mut elements = bound_elbow_arrow_scene(&mut env);
    let state = ElementsState::with_selected(["arrow"]);
    let result = action_duplicate_selection(&mut elements, &state, &mut env).unwrap();
    assert_eq!(elements.len(), 4);
    let duplicated = get(&elements, &result.orig_id_to_duplicate_id["arrow"]);
    assert_ne!(duplicated.id, "arrow");
    assert!(duplicated.is_elbow_arrow());
    assert_closely_equal_points(
        &points(duplicated),
        &[[0.0, 0.0], [0.0, 100.0], [88.0, 100.0], [88.0, 200.0]],
    );
}

/// "changing the arrow type of an inside bound arrow": a straight arrow
/// from the canvas into `rect`, its end bound inside at [0.54, 0.35].
fn inside_bound_scene(elbowed: bool) -> Vec<Element> {
    let points = if elbowed {
        json!([[0, 0], [127, 0], [127, -15], [254, -15]])
    } else {
        json!([[0, 0], [254, -15]])
    };
    vec![
        create(
            "rect",
            "rectangle",
            json!({
                "x": 200, "y": 0, "width": 100, "height": 100,
                "boundElements": [{ "id": "arrow", "type": "arrow" }]
            }),
        ),
        create(
            "arrow",
            "arrow",
            json!({
                "x": 0, "y": 50, "elbowed": elbowed, "points": points,
                "endBinding": { "elementId": "rect", "mode": "inside", "fixedPoint": [0.54, 0.35] }
            }),
        ),
    ]
}

fn change_arrow_type(elements: &mut [Element], arrow_type: ArrowType) {
    let ids = vec!["arrow".to_owned()];
    change_property(
        elements,
        PropertyTarget {
            selected_ids: &ids,
            editing_text_id: None,
        },
        &Property::ArrowType(arrow_type),
        &TestMeasurer::new(),
        &mut DeterministicEnv::new(1),
    );
}

fn assert_inside_anchor_kept(arrow: &Element) {
    let binding = arrow.linear().unwrap().end_binding.as_ref().unwrap();
    assert_eq!(binding.element_id, "rect");
    assert_eq!(binding.mode, BindMode::Inside);
    assert!((binding.fixed_point[0] - 0.54).abs() < 0.005);
    assert!((binding.fixed_point[1] - 0.35).abs() < 0.005);
    let end = *arrow.points().unwrap().last().unwrap();
    assert_closely_equal_points(&[[arrow.x + end[0], arrow.y + end[1]]], &[[254.0, 35.0]]);
}

#[test]
fn keeps_the_inside_anchor_when_changed_to_elbow() {
    let mut elements = inside_bound_scene(false);
    change_arrow_type(&mut elements, ArrowType::Elbow);
    let arrow = get(&elements, "arrow");
    assert!(arrow.is_elbow_arrow());
    assert_inside_anchor_kept(arrow);
    assert!(validate_elbow_points_default(arrow.points().unwrap()));
}

#[test]
fn keeps_the_inside_anchor_when_changed_from_elbow() {
    let mut elements = inside_bound_scene(true);
    change_arrow_type(&mut elements, ArrowType::Sharp);
    let arrow = get(&elements, "arrow");
    assert!(!arrow.is_elbow_arrow());
    assert_inside_anchor_kept(arrow);
}

#[test]
fn keeps_the_inside_anchor_when_changed_to_round() {
    let mut elements = inside_bound_scene(false);
    change_arrow_type(&mut elements, ArrowType::Round);
    let arrow = get(&elements, "arrow");
    assert!(arrow.roundness.is_some());
    assert_inside_anchor_kept(arrow);
}
