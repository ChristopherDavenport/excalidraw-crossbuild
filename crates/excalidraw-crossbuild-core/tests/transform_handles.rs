//! `AppSelectionTool.getTransformHandleAt` (`App.selectionTool.ts`): which
//! handle a pointer grabs, and the editor states that disable handles. The
//! geometry underneath is checked against upstream by the golden case
//! `selection-transform-handles`.

use std::collections::BTreeSet;

use excalidraw_crossbuild_core::env::DeterministicEnv;
use excalidraw_crossbuild_core::geometry::resize_test::{
    get_transform_handle_at, TransformHandleAtState,
};
use excalidraw_crossbuild_core::geometry::transform_handles::{
    get_omit_sides_for_editor_interface, get_transform_handles, EditorInterface, FormFactor,
    PointerType, SelectedLinearElement,
};
use excalidraw_crossbuild_core::geometry::ElementsMap;
use excalidraw_crossbuild_core::model::Element;
use excalidraw_crossbuild_core::restore::{restore_elements, RestoreOptions};
use excalidraw_crossbuild_core::text::measurements::TestMeasurer;
use excalidraw_crossbuild_core::transform::{
    TransformHandleDirection as D, TransformHandleType as H,
};
use serde_json::json;

/// The elements, through `restoreElements` (which fills in the defaults
/// that the rough line shapes need).
fn scene() -> Vec<Element> {
    let raw = vec![
        json!({"id": "R", "type": "rectangle", "x": 100, "y": 100, "width": 200, "height": 100}),
        json!({"id": "S", "type": "rectangle", "x": 400, "y": 100, "width": 100, "height": 100}),
        json!({"id": "L2", "type": "line", "x": 100, "y": 300, "width": 100, "height": 100,
            "points": [[0, 0], [100, 100]]}),
        json!({"id": "L3", "type": "line", "x": 300, "y": 300, "width": 100, "height": 100,
            "points": [[0, 0], [50, 100], [100, 0]]}),
        json!({"id": "T", "type": "text", "x": 100, "y": 500, "width": 50, "height": 25,
            "text": "Hello", "originalText": "Hello", "fontSize": 20, "fontFamily": 5}),
    ];
    restore_elements(
        &raw,
        None,
        RestoreOptions::default(),
        &TestMeasurer::new(),
        &mut DeterministicEnv::new(1),
    )
}

fn ids(ids: &[&str]) -> BTreeSet<String> {
    ids.iter().map(|s| (*s).to_owned()).collect()
}

fn state(selected: &BTreeSet<String>) -> TransformHandleAtState<'_> {
    TransformHandleAtState {
        selected_element_ids: selected,
        zoom: 1.0,
        element_link_selector_open: false,
        selected_linear_element: None,
        editing_text_element_id: None,
        cropping_element_id: None,
    }
}

fn selected<'a>(scene: &'a [Element], ids: &BTreeSet<String>) -> Vec<&'a Element> {
    scene.iter().filter(|e| ids.contains(&e.id)).collect()
}

/// Centre of the handle `t` of the element `id`.
fn centre(scene: &[Element], id: &str, t: H, ei: &EditorInterface, p: PointerType) -> [f64; 2] {
    let el = scene.iter().find(|e| e.id == id).unwrap();
    let h = get_transform_handles(
        el,
        1.0,
        ElementsMap::non_deleted(scene),
        p,
        &get_omit_sides_for_editor_interface(ei),
    )
    .get(t)
    .unwrap();
    [h[0] + h[2] / 2.0, h[1] + h[3] / 2.0]
}

#[test]
fn single_element_handles_and_sides() {
    let scene = scene();
    let sel = ids(&["R"]);
    let desktop = EditorInterface::default();
    let at = |[x, y]: [f64; 2], p| {
        get_transform_handle_at(
            &selected(&scene, &sel),
            &scene,
            x,
            y,
            p,
            &desktop,
            &state(&sel),
        )
    };
    let se = centre(&scene, "R", H::Resize(D::Se), &desktop, PointerType::Touch);
    assert_eq!(
        at(se, PointerType::Touch),
        Some((Some("R"), H::Resize(D::Se)))
    );
    let rot = centre(&scene, "R", H::Rotation, &desktop, PointerType::Mouse);
    assert_eq!(at(rot, PointerType::Mouse), Some((Some("R"), H::Rotation)));
    // on the side border (4px out), sides resize on desktop
    assert_eq!(
        at([200.0, 96.0], PointerType::Mouse),
        Some((Some("R"), H::Resize(D::N)))
    );
    // inside: nothing
    assert_eq!(at([200.0, 150.0], PointerType::Mouse), None);
}

#[test]
fn phone_has_side_handles_but_no_side_borders() {
    let scene = scene();
    let sel = ids(&["R"]);
    let phone = EditorInterface {
        form_factor: FormFactor::Phone,
        is_mobile_device: true,
    };
    let at = |[x, y]: [f64; 2]| {
        get_transform_handle_at(
            &selected(&scene, &sel),
            &scene,
            x,
            y,
            PointerType::Touch,
            &phone,
            &state(&sel),
        )
    };
    let e = centre(&scene, "R", H::Resize(D::E), &phone, PointerType::Touch);
    assert_eq!(at(e), Some((Some("R"), H::Resize(D::E))));
    // (the n handle covers the middle of the top side)
    assert_eq!(at([150.0, 96.0]), None);
}

#[test]
fn states_without_handles() {
    let scene = scene();
    let desktop = EditorInterface::default();
    let rot = centre(&scene, "R", H::Rotation, &desktop, PointerType::Mouse);
    let sel = ids(&["R"]);
    let at = |sel: &BTreeSet<String>, st: &TransformHandleAtState<'_>, ei: &EditorInterface| {
        get_transform_handle_at(
            &selected(&scene, sel),
            &scene,
            rot[0],
            rot[1],
            PointerType::Mouse,
            ei,
            st,
        )
    };
    assert!(at(&sel, &state(&sel), &desktop).is_some());
    let link = TransformHandleAtState {
        element_link_selector_open: true,
        ..state(&sel)
    };
    assert!(at(&sel, &link, &desktop).is_none());
    let hovering = TransformHandleAtState {
        selected_linear_element: Some(SelectedLinearElement {
            hover_point_index: 1,
            ..Default::default()
        }),
        ..state(&sel)
    };
    assert!(at(&sel, &hovering, &desktop).is_none());
    let editing = TransformHandleAtState {
        selected_linear_element: Some(SelectedLinearElement {
            is_editing: true,
            ..Default::default()
        }),
        ..state(&sel)
    };
    assert!(at(&sel, &editing, &desktop).is_none());
    // a selected linear element that is neither edited nor hovered
    let idle = TransformHandleAtState {
        selected_linear_element: Some(SelectedLinearElement::default()),
        ..state(&sel)
    };
    assert!(at(&sel, &idle, &desktop).is_some());

    // the text being edited
    let t = ids(&["T"]);
    let t_nw = centre(&scene, "T", H::Resize(D::Nw), &desktop, PointerType::Mouse);
    let text_at = |st: &TransformHandleAtState<'_>| {
        get_transform_handle_at(
            &selected(&scene, &t),
            &scene,
            t_nw[0],
            t_nw[1],
            PointerType::Mouse,
            &desktop,
            st,
        )
    };
    assert!(text_at(&state(&t)).is_some());
    let editing_text = TransformHandleAtState {
        editing_text_element_id: Some("T"),
        ..state(&t)
    };
    assert!(text_at(&editing_text).is_none());
}

#[test]
fn lines() {
    let scene = scene();
    let desktop = EditorInterface::default();
    let mobile = EditorInterface {
        form_factor: FormFactor::Tablet,
        is_mobile_device: true,
    };
    for (id, ei, expected) in [
        ("L2", desktop, false),
        ("L3", desktop, true),
        ("L3", mobile, false),
    ] {
        let sel = ids(&[id]);
        let [x, y] = centre(&scene, id, H::Resize(D::Nw), &ei, PointerType::Mouse);
        let hit = get_transform_handle_at(
            &selected(&scene, &sel),
            &scene,
            x,
            y,
            PointerType::Mouse,
            &ei,
            &state(&sel),
        );
        assert_eq!(hit.is_some(), expected, "{id} {ei:?}");
    }
}

#[test]
fn multi_selection_uses_common_bounds() {
    let scene = scene();
    let sel = ids(&["R", "S"]);
    let desktop = EditorInterface::default();
    let at = |x, y| {
        get_transform_handle_at(
            &selected(&scene, &sel),
            &scene,
            x,
            y,
            PointerType::Mouse,
            &desktop,
            &state(&sel),
        )
    };
    // common bounds [100, 100, 500, 200]; the se handle (mouse, margin 4,
    // centering offset 2) is [502, 202, 8, 8]
    assert_eq!(at(506.0, 206.0), Some((None, H::Resize(D::Se))));
    assert_eq!(at(510.0, 210.0), Some((None, H::Resize(D::Se))));
    assert_eq!(at(510.5, 210.5), None);
    // the right side border, 4px out
    assert_eq!(at(504.0, 150.0), Some((None, H::Resize(D::E))));
    assert_eq!(at(300.0, 150.0), None);
}
