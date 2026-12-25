//! Ports of `packages/excalidraw/tests/element/dragElements.test.ts`, of the
//! binding hit tests of `packages/excalidraw/tests/element/collision.test.tsx`, and of
//! the parts of `packages/excalidraw/tests/element/binding.test.tsx` that
//! don't need the editor (pointer gestures, binding strategies), plus checks
//! of `normalizeFixedPoint`, `getBindingGap`, `unbindBindingElement` and
//! `updateBoundPoint`.

use excalidraw_crossbuild_core::geometry::binding::{
    calculate_fixed_point_for_non_elbow_arrow_binding, get_binding_gap,
    get_global_fixed_point_for_bindable_element, normalize_fixed_point, unbind_binding_element,
    update_bound_elements, update_bound_point, StartOrEnd,
};
use excalidraw_crossbuild_core::geometry::drag_elements::{
    drag_selected_elements, get_selected_element_ids,
};
use excalidraw_crossbuild_core::geometry::linear_element_editor::get_point_at_index_global_coordinates;
use excalidraw_crossbuild_core::geometry::ElementsMap;
use excalidraw_crossbuild_core::text::TestMeasurer;
use excalidraw_crossbuild_core::{DeterministicEnv, Element};
use serde_json::{json, Value};

/// `API.createElement` (`tests/helpers/api.ts`): `y` defaults to `x`,
/// `height` to `width`.
fn create(kind: &str, extra: Value) -> Element {
    let x = extra.get("x").cloned().unwrap_or(json!(0));
    let width = extra.get("width").cloned().unwrap_or(json!(100));
    let mut v = json!({
        "id": kind, "type": kind, "x": x, "y": x, "width": width, "height": width, "angle": 0,
        "strokeColor": "#1e1e1e", "backgroundColor": "transparent", "fillStyle": "solid",
        "strokeWidth": 2, "strokeStyle": "solid", "roughness": 1, "opacity": 100, "groupIds": [],
        "frameId": null, "index": null, "roundness": null, "seed": 1, "version": 1, "versionNonce": 0,
        "isDeleted": false, "boundElements": null, "updated": 1, "link": null, "locked": false
    });
    for (k, val) in extra.as_object().unwrap() {
        v[k.as_str()] = val.clone();
    }
    if kind == "arrow" {
        for (k, val) in [
            ("points", json!([[0, 0], [v["width"], v["height"]]])),
            ("startBinding", Value::Null),
            ("endBinding", Value::Null),
            ("startArrowhead", Value::Null),
            ("endArrowhead", json!("arrow")),
            ("elbowed", json!(false)),
        ] {
            if v.get(k).is_none() {
                v[k] = val;
            }
        }
    }
    if kind == "text" {
        for (k, val) in [
            ("fontSize", json!(20)),
            ("fontFamily", json!(5)),
            ("text", json!("")),
            ("originalText", json!("")),
            ("textAlign", json!("left")),
            ("verticalAlign", json!("top")),
            ("containerId", Value::Null),
            ("lineHeight", json!(1.25)),
            ("autoResize", json!(true)),
        ] {
            if v.get(k).is_none() {
                v[k] = val;
            }
        }
    }
    if kind == "frame" && v.get("name").is_none() {
        v["name"] = Value::Null;
    }
    Element::from_json(v).unwrap()
}

/// `drag(scene, selectedElements, offset, pointerDownState)` of
/// `dragElements.test.ts`, with the pointer-down copies taken now.
fn drag(elements: &mut [Element], selected: &[&str], offset: [f64; 2], env: &mut DeterministicEnv) {
    let original: Vec<Element> = elements.iter().filter(|e| !e.is_deleted).cloned().collect();
    drag_from(elements, &original, selected, offset, env);
}

fn drag_from(
    elements: &mut [Element],
    original: &[Element],
    selected: &[&str],
    offset: [f64; 2],
    env: &mut DeterministicEnv,
) {
    // the tests pass the selection in their own order
    let selected: Vec<String> = selected.iter().map(|s| s.to_string()).collect();
    drag_selected_elements(
        elements,
        original,
        &selected,
        offset,
        [0.0, 0.0],
        None,
        &TestMeasurer::new(),
        env,
    );
}

fn get<'a>(elements: &'a [Element], id: &str) -> &'a Element {
    elements.iter().find(|e| e.id == id).unwrap()
}

fn xy(elements: &[Element]) -> Vec<(f64, f64)> {
    elements.iter().map(|e| (e.x, e.y)).collect()
}

/// `createBoundArrow` of `dragElements.test.ts`.
fn create_bound_arrow() -> Vec<Element> {
    vec![
        create(
            "rectangle",
            json!({"boundElements": [{"id": "arrow", "type": "arrow"}]}),
        ),
        create(
            "arrow",
            json!({
                "x": 25, "y": 25, "width": 200, "height": 0, "points": [[0, 0], [200, 0]],
                "startBinding": {"elementId": "rectangle", "fixedPoint": [0.25, 0.25], "mode": "inside"}
            }),
        ),
    ]
}

// --- dragElements.test.ts -------------------------------------------------

#[test]
fn moves_grouped_elements_and_their_bound_label_across_z_order() {
    let mut elements = vec![
        create(
            "rectangle",
            json!({"groupIds": ["group"], "boundElements": [{"id": "label", "type": "text"}]}),
        ),
        create(
            "text",
            json!({"id": "label", "containerId": "rectangle", "x": 10, "y": 15, "width": 80, "height": 20,
                   "groupIds": ["group"]}),
        ),
        create("rectangle", json!({"id": "unrelated", "x": 500, "y": 600})),
        create(
            "rectangle",
            json!({"id": "second", "x": 200, "y": 300, "groupIds": ["group"]}),
        ),
    ];
    let order: Vec<String> = elements.iter().map(|e| e.id.clone()).collect();
    let mut env = DeterministicEnv::new(1);
    drag(
        &mut elements,
        &["rectangle", "second"],
        [20.0, 30.0],
        &mut env,
    );
    assert_eq!(
        xy(&elements),
        vec![(20.0, 30.0), (30.0, 45.0), (500.0, 600.0), (220.0, 330.0)]
    );
    assert_eq!(
        elements.iter().map(|e| e.id.clone()).collect::<Vec<_>>(),
        order
    );
}

#[test]
fn moves_a_frame_and_its_children_once_even_when_a_child_is_also_selected() {
    let mut elements = vec![
        create(
            "rectangle",
            json!({"id": "selectedChild", "x": 10, "frameId": "frame"}),
        ),
        create(
            "rectangle",
            json!({"id": "otherChild", "x": 200, "frameId": "frame"}),
        ),
        create("frame", json!({"width": 400, "height": 400})),
    ];
    let versions: Vec<i64> = elements.iter().map(|e| e.version).collect();
    let mut env = DeterministicEnv::new(1);
    drag(
        &mut elements,
        &["frame", "selectedChild"],
        [20.0, 30.0],
        &mut env,
    );
    assert_eq!(
        xy(&elements),
        vec![(30.0, 40.0), (220.0, 230.0), (20.0, 30.0)]
    );
    assert_eq!(
        elements.iter().map(|e| e.version).collect::<Vec<_>>(),
        versions.iter().map(|v| v + 1).collect::<Vec<_>>()
    );
}

#[test]
fn updates_an_unselected_bound_arrow() {
    let mut elements = create_bound_arrow();
    let mut env = DeterministicEnv::new(1);
    drag(&mut elements, &["rectangle"], [20.0, 30.0], &mut env);
    let (rectangle, arrow) = (&elements[0], &elements[1]);
    assert_eq!((rectangle.x, rectangle.y), (20.0, 30.0));
    let map = ElementsMap::non_deleted(&elements);
    assert_eq!(
        get_point_at_index_global_coordinates(arrow, 0, map),
        [45.0, 55.0]
    );
    assert_eq!(
        get_point_at_index_global_coordinates(arrow, -1, map),
        [225.0, 25.0]
    );
    assert_eq!(
        arrow
            .linear()
            .unwrap()
            .start_binding
            .as_ref()
            .unwrap()
            .element_id,
        "rectangle"
    );
}

#[test]
fn preserves_bindings_when_translating_an_arrow_with_its_attached_element() {
    let mut elements = create_bound_arrow();
    let arrow_version = elements[1].version;
    let original_points = elements[1].points().unwrap().to_vec();
    let mut env = DeterministicEnv::new(1);
    drag(
        &mut elements,
        &["rectangle", "arrow"],
        [20.0, 30.0],
        &mut env,
    );
    let (rectangle, arrow) = (&elements[0], &elements[1]);
    assert_eq!(
        (arrow.x, arrow.y, arrow.version),
        (45.0, 55.0, arrow_version + 1)
    );
    assert_eq!(
        arrow
            .linear()
            .unwrap()
            .start_binding
            .as_ref()
            .unwrap()
            .element_id,
        "rectangle"
    );
    assert_eq!(arrow.points().unwrap(), original_points.as_slice());
    let bound = rectangle.bound_elements.as_ref().unwrap();
    assert_eq!(bound.len(), 1);
    assert_eq!(bound[0].id, "arrow");
}

#[test]
fn unbinds_a_translated_arrow_from_an_unselected_element() {
    let mut elements = create_bound_arrow();
    let mut env = DeterministicEnv::new(1);
    drag(&mut elements, &["arrow"], [20.0, 30.0], &mut env);
    let (rectangle, arrow) = (&elements[0], &elements[1]);
    assert_eq!((arrow.x, arrow.y), (45.0, 55.0));
    assert!(arrow.linear().unwrap().start_binding.is_none());
    assert_eq!((rectangle.x, rectangle.y), (0.0, 0.0));
    assert_eq!(rectangle.bound_elements.as_deref(), Some(&[][..]));
}

#[test]
fn does_not_mutate_for_unchanged_coordinates() {
    let mut elements = vec![
        create("rectangle", json!({})),
        create("rectangle", json!({"id": "second", "x": 200})),
    ];
    let original = elements.clone();
    let versions = |els: &[Element]| els.iter().map(|e| e.version).collect::<Vec<_>>();
    let initial = versions(&elements);
    let mut env = DeterministicEnv::new(1);

    drag_from(
        &mut elements,
        &original,
        &["rectangle", "second"],
        [0.0, 0.0],
        &mut env,
    );
    assert_eq!(versions(&elements), initial);

    drag_from(
        &mut elements,
        &original,
        &["rectangle", "second"],
        [20.0, 30.0],
        &mut env,
    );
    let moved = versions(&elements);
    assert_eq!(moved, initial.iter().map(|v| v + 1).collect::<Vec<_>>());

    drag_from(
        &mut elements,
        &original,
        &["rectangle", "second"],
        [20.0, 30.0],
        &mut env,
    );
    assert_eq!(versions(&elements), moved);
}

#[test]
fn a_lone_bound_arrow_stays_bound_below_the_dragging_threshold() {
    let mut elements = create_bound_arrow();
    let mut env = DeterministicEnv::new(1);
    drag(&mut elements, &["arrow"], [3.0, 4.0], &mut env);
    let arrow = &elements[1];
    assert_eq!((arrow.x, arrow.y, arrow.version), (25.0, 25.0, 1));
    assert!(arrow.linear().unwrap().start_binding.is_some());
}

#[test]
fn selection_ids_are_in_scene_order_and_skip_deleted() {
    let mut elements = create_bound_arrow();
    elements.push(create("ellipse", json!({"isDeleted": true})));
    assert_eq!(
        get_selected_element_ids(&elements, &["ellipse", "arrow", "rectangle"]),
        vec!["rectangle".to_owned(), "arrow".to_owned()]
    );
}

// --- binding.test.tsx -----------------------------------------------------

/// "3+ point arrow should be dragged along with the bindable"
#[test]
fn inner_points_stay_when_only_one_end_moves() {
    let mut elements = vec![
        create(
            "rectangle",
            json!({"id": "rectLeft", "boundElements": [{"id": "arrow", "type": "arrow"}]}),
        ),
        create(
            "rectangle",
            json!({"id": "rectRight", "x": 300, "y": 0, "boundElements": [{"id": "arrow", "type": "arrow"}]}),
        ),
        create(
            "arrow",
            json!({
                "x": 100, "y": 50, "width": 200, "height": 0,
                "points": [[0, 0], [50, -20], [150, 20], [200, 0]],
                "startBinding": {"elementId": "rectLeft", "fixedPoint": [0.5, 0.5], "mode": "orbit"},
                "endBinding": {"elementId": "rectRight", "fixedPoint": [0.5, 0.5], "mode": "orbit"}
            }),
        ),
    ];
    let mut env = DeterministicEnv::new(1);
    drag(&mut elements, &["rectRight"], [0.0, 50.0], &mut env);
    assert_eq!(get(&elements, "rectRight").y, 50.0);
    // Upstream's version of this test leaves `boundElements` unset, so the
    // drag never reaches the arrow. With them set, both bound ends are
    // re-placed (the start moves onto rectLeft's outline + gap); the inner
    // points must stay where they were in the scene.
    let arrow = get(&elements, "arrow");
    let map = ElementsMap::non_deleted(&elements);
    assert_eq!(
        get_point_at_index_global_coordinates(arrow, 1, map),
        [150.0, 30.0]
    );
    assert_eq!(
        get_point_at_index_global_coordinates(arrow, 2, map),
        [250.0, 70.0]
    );
}

/// "binding to a point-like (sub-pixel) element": simple arrows bind to
/// the center and stay put when the element grows.
#[test]
fn binding_to_a_point_like_element_uses_its_center() {
    let rect = create(
        "rectangle",
        json!({"x": 200, "y": 50, "width": 0.00005, "height": 0.00005,
               "boundElements": [{"id": "arrow", "type": "arrow"}]}),
    );
    let arrow = create(
        "arrow",
        json!({"x": 0, "y": 50, "width": 195, "height": 0, "points": [[0, 0], [195, 0]]}),
    );
    let els = vec![rect.clone(), arrow.clone()];
    let fixed_point = calculate_fixed_point_for_non_elbow_arrow_binding(
        &arrow,
        &rect,
        StartOrEnd::End,
        ElementsMap::new(&els),
        None,
    );
    assert_eq!(fixed_point, [0.5001, 0.5001]);

    let mut elements = vec![
        rect,
        create(
            "arrow",
            json!({"x": 0, "y": 50, "width": 195, "height": 0, "points": [[0, 0], [195, 0]],
                   "endBinding": {"elementId": "rectangle", "fixedPoint": fixed_point, "mode": "orbit"}}),
        ),
    ];
    elements[0].width = 300.0;
    elements[0].height = 200.0;
    let mut env = DeterministicEnv::new(1);
    update_bound_elements(
        &mut elements,
        "rectangle",
        None,
        &TestMeasurer::new(),
        &mut env,
    );
    let arrow = &elements[1];
    assert!(arrow.width.abs() < 1000.0 && arrow.height.abs() < 1000.0);
    assert_eq!(arrow.version, 2);
}

// --- binding.ts helpers -----------------------------------------------------

#[test]
fn normalize_fixed_point_avoids_exact_halves_and_clamps() {
    assert_eq!(normalize_fixed_point([0.5, 0.25]), [0.5001, 0.25]);
    assert_eq!(normalize_fixed_point([0.50005, 0.5]), [0.5001, 0.5001]);
    assert_eq!(normalize_fixed_point([12.0, -11.0]), [10.0, -10.0]);
    assert_eq!(normalize_fixed_point([f64::NAN, 0.3]), [0.5001, 0.5001]);
    assert_eq!(
        normalize_fixed_point([0.2, f64::INFINITY]),
        [0.5001, 0.5001]
    );
}

#[test]
fn binding_gap_includes_half_the_stroke() {
    let rect = create("rectangle", json!({"strokeWidth": 4}));
    assert_eq!(get_binding_gap(&rect), 7.0);
}

#[test]
fn global_fixed_point_follows_rotation() {
    let rect = create(
        "rectangle",
        json!({"x": 0, "y": 0, "width": 100, "height": 50, "angle": std::f64::consts::PI}),
    );
    let els = [rect.clone()];
    let p = get_global_fixed_point_for_bindable_element([0.0, 0.0], &rect, ElementsMap::new(&els));
    assert!(
        (p[0] - 100.0).abs() < 1e-9 && (p[1] - 50.0).abs() < 1e-9,
        "{p:?}"
    );
}

#[test]
fn unbind_keeps_the_record_when_the_other_end_is_bound_to_the_same_element() {
    let mut elements = create_bound_arrow();
    let fixed = json!({"elementId": "rectangle", "fixedPoint": [0.75, 0.75], "mode": "inside"});
    let mut v = elements[1].to_json();
    v["endBinding"] = fixed;
    elements[1] = Element::from_json(v).unwrap();
    let mut env = DeterministicEnv::new(1);

    assert_eq!(
        unbind_binding_element(&mut elements, "arrow", StartOrEnd::Start, &mut env).as_deref(),
        Some("rectangle")
    );
    assert_eq!(elements[0].bound_elements.as_ref().unwrap().len(), 1);
    assert_eq!(elements[0].version, 1);
    assert!(elements[1].linear().unwrap().start_binding.is_none());

    assert_eq!(
        unbind_binding_element(&mut elements, "arrow", StartOrEnd::End, &mut env).as_deref(),
        Some("rectangle")
    );
    assert_eq!(elements[0].bound_elements.as_deref(), Some(&[][..]));
    assert_eq!(elements[0].version, 2);
    assert_eq!(
        unbind_binding_element(&mut elements, "arrow", StartOrEnd::End, &mut env),
        None
    );
}

#[test]
fn orbit_binding_ends_outside_the_outline_by_the_binding_gap() {
    // an arrow pointing right at the left side of a rectangle, bound to its
    // center: the end goes to the outline grown by the gap (5 + 2 / 2)
    let rect = create(
        "rectangle",
        json!({"x": 200, "y": 0, "width": 100, "height": 100}),
    );
    let arrow = create(
        "arrow",
        json!({"x": 0, "y": 50, "width": 150, "height": 0, "points": [[0, 0], [150, 0]],
               "endBinding": {"elementId": "rectangle", "fixedPoint": [0.5001, 0.5], "mode": "orbit"}}),
    );
    let els = [rect.clone(), arrow.clone()];
    let map = ElementsMap::new(&els);
    let binding = arrow.linear().unwrap().end_binding.as_ref();
    let p = update_bound_point(&arrow, StartOrEnd::End, binding, &rect, map, false).unwrap();
    assert!(
        (p[0] - 194.0).abs() < 1e-6 && (p[1] - 0.0).abs() < 1e-2,
        "{p:?}"
    );

    // `inside` goes exactly to the fixed point
    let inside = json!({"elementId": "rectangle", "fixedPoint": [0.25, 0.75], "mode": "inside"});
    let mut v = arrow.to_json();
    v["endBinding"] = inside;
    let arrow = Element::from_json(v).unwrap();
    let binding = arrow.linear().unwrap().end_binding.as_ref();
    let p = update_bound_point(&arrow, StartOrEnd::End, binding, &rect, map, false).unwrap();
    assert_eq!(p, [225.0, 75.0 - 50.0]);
}

// Ported from `packages/excalidraw/tests/element/collision.test.tsx`
// ("binding hit tests").
mod binding_hit_tests {
    use excalidraw_crossbuild_core::geometry::collision::{
        get_all_hovered_element_at_point, get_hovered_element_for_binding,
    };
    use excalidraw_crossbuild_core::geometry::ElementsMap;
    use excalidraw_crossbuild_core::Element;
    use serde_json::{json, Value};

    use super::create;

    fn shape(kind: &str, id: &str, [x, y, width, height]: [f64; 4], extra: Value) -> Element {
        let mut props = json!({"id": id, "x": x, "y": y, "width": width, "height": height});
        for (k, v) in extra.as_object().unwrap() {
            props[k.as_str()] = v.clone();
        }
        create(kind, props)
    }

    fn hit_test(elements: &[Element], point: [f64; 2], zoom: f64) -> (Option<String>, Vec<String>) {
        let map = ElementsMap::new(elements);
        (
            get_hovered_element_for_binding(point, map, zoom).map(|e| e.id.clone()),
            get_all_hovered_element_at_point(point, map, zoom)
                .iter()
                .map(|e| e.id.clone())
                .collect(),
        )
    }

    fn some(id: &str) -> Option<String> {
        Some(id.to_owned())
    }

    #[test]
    fn both_use_the_zoom_aware_binding_distance() {
        let rect = shape("rectangle", "rect", [0.0, 0.0, 100.0, 100.0], json!({}));
        // 20px outside the right edge
        let point = [120.0, 50.0];
        // 15px binding distance at zoom 1
        assert_eq!(
            hit_test(std::slice::from_ref(&rect), point, 1.0),
            (None, vec![])
        );
        // 25px binding distance at zoom 0.4
        assert_eq!(
            hit_test(&[rect], point, 0.4),
            (some("rect"), vec!["rect".to_owned()])
        );
    }

    #[test]
    fn both_skip_elements_hidden_behind_an_opaque_element() {
        let hidden = shape("rectangle", "hidden", [30.0, 30.0, 40.0, 40.0], json!({}));
        let cover = |bg: &str| {
            shape(
                "rectangle",
                "cover",
                [0.0, 0.0, 100.0, 100.0],
                json!({ "backgroundColor": bg }),
            )
        };
        let point = [50.0, 50.0];
        assert_eq!(
            hit_test(&[hidden.clone(), cover("#ffc9c9")], point, 1.0),
            (some("cover"), vec!["cover".to_owned()])
        );
        assert_eq!(
            hit_test(&[hidden, cover("transparent")], point, 1.0),
            (
                some("hidden"),
                vec!["cover".to_owned(), "hidden".to_owned()]
            )
        );
    }

    #[test]
    fn an_image_and_a_locked_opaque_element_hide_whats_behind_them() {
        let hidden = shape("rectangle", "hidden", [30.0, 30.0, 40.0, 40.0], json!({}));
        let point = [50.0, 50.0];
        let image = shape(
            "image",
            "image",
            [0.0, 0.0, 100.0, 100.0],
            json!({"fileId": null, "status": "pending", "scale": [1, 1], "crop": null}),
        );
        assert_eq!(
            hit_test(&[hidden.clone(), image], point, 1.0),
            (some("image"), vec!["image".to_owned()])
        );
        let locked = |bg: &str| {
            shape(
                "rectangle",
                "locked",
                [0.0, 0.0, 100.0, 100.0],
                json!({ "backgroundColor": bg, "locked": true }),
            )
        };
        // can't bind to the locked element, nor through it
        assert_eq!(
            hit_test(&[hidden.clone(), locked("#ffc9c9")], point, 1.0),
            (None, vec![])
        );
        // a transparent locked element hides nothing
        assert_eq!(
            hit_test(&[hidden, locked("transparent")], point, 1.0),
            (some("hidden"), vec!["hidden".to_owned()])
        );
    }

    #[test]
    fn binds_to_the_containers_edge_next_to_a_nested_element() {
        let container = shape(
            "rectangle",
            "container",
            [0.0, 0.0, 200.0, 200.0],
            json!({}),
        );
        // 18px inside the container's left edge
        let child = shape("rectangle", "child", [18.0, 80.0, 60.0, 40.0], json!({}));
        let elements = [container, child];
        // 5px inside the container's edge, 13px outside the child
        assert_eq!(hit_test(&elements, [5.0, 100.0], 1.0).0, some("container"));
        // closer to the child's outline than to the container's
        assert_eq!(hit_test(&elements, [10.0, 100.0], 1.0).0, some("child"));
    }

    #[test]
    fn binds_to_a_smaller_element_straddling_the_containers_edge_when_inside_both() {
        let container = shape(
            "rectangle",
            "container",
            [0.0, 0.0, 200.0, 200.0],
            json!({}),
        );
        let badge = shape("rectangle", "badge", [-30.0, 80.0, 60.0, 40.0], json!({}));
        let elements = [container, badge];
        // 3px inside the container's edge, inside the badge
        assert_eq!(hit_test(&elements, [3.0, 92.0], 1.0).0, some("badge"));
        // 5px outside the container's edge, inside the badge: the closer
        // container outline wins
        assert_eq!(hit_test(&elements, [-5.0, 108.0], 1.0).0, some("container"));
    }

    #[test]
    fn binds_at_a_circles_exact_center_where_an_opaque_circle_still_occludes() {
        let hidden = shape("rectangle", "hidden", [90.0, 90.0, 20.0, 20.0], json!({}));
        let circle = |bg: &str| {
            shape(
                "ellipse",
                "circle",
                [0.0, 0.0, 200.0, 200.0],
                json!({ "backgroundColor": bg }),
            )
        };
        let center = [100.0, 100.0];
        assert_eq!(
            hit_test(&[circle("transparent")], center, 1.0).0,
            some("circle")
        );
        assert_eq!(
            hit_test(&[hidden, circle("#ffc9c9")], center, 1.0),
            (some("circle"), vec!["circle".to_owned()])
        );
    }
}
