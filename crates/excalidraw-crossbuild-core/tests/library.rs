//! Libraries (`.excalidrawlib`): ports of upstream's
//! `packages/excalidraw/tests/library.test.tsx` that apply to the core, and
//! tests of the rest of `excalidraw_crossbuild_core::library`. Exact outputs are
//! checked by the `library-*` golden cases.

use std::collections::BTreeSet;

use serde_json::{json, Value};

use excalidraw_crossbuild_core::env::DeterministicEnv;
use excalidraw_crossbuild_core::geometry::bounds::get_common_bounding_box;
use excalidraw_crossbuild_core::geometry::frame::HitTestContext;
use excalidraw_crossbuild_core::library::{
    add_to_library, distribute_library_items_on_square_grid, get_library_items_hash,
    insert_library_items, is_valid_library, merge_library_items, parse_library_json,
    restore_library_items, serialize_library_as_json, LibraryError, LibraryItem,
};
use excalidraw_crossbuild_core::model::{Element, ElementData};
use excalidraw_crossbuild_core::text::measurements::TestMeasurer;

/// `packages/excalidraw/tests/fixtures/fixture_library.excalidrawlib`.
const FIXTURE: &str = include_str!("data/library/fixture_library.excalidrawlib");

fn rect(id: &str, x: f64, y: f64, width: f64, height: f64) -> Value {
    json!({ "id": id, "type": "rectangle", "x": x, "y": y, "width": width, "height": height })
}

fn restore(items: Value, env: &mut DeterministicEnv) -> Vec<LibraryItem> {
    restore_library_items(
        items.as_array().unwrap(),
        "unpublished",
        &TestMeasurer::new(),
        env,
    )
}

fn insert(items: &[LibraryItem], env: &mut DeterministicEnv) -> (Vec<Element>, Vec<String>) {
    let mut scene = Vec::new();
    let refs: Vec<&LibraryItem> = items.iter().collect();
    let ids = insert_library_items(
        &mut scene,
        &refs,
        0.0,
        0.0,
        None,
        &HitTestContext::default(),
        &TestMeasurer::new(),
        env,
    )
    .unwrap();
    (scene, ids)
}

fn by_type<'a>(elements: &'a [Element], type_name: &str) -> &'a Element {
    elements
        .iter()
        .find(|e| e.type_name() == type_name)
        .unwrap()
}

// --- library.test.tsx ----------------------------------------------------------------

/// "library items inserting": should regenerate ids but retain bindings on
/// library insert.
#[test]
fn insert_regenerates_ids_but_retains_bindings() {
    let mut env = DeterministicEnv::new(1);
    let items = restore(
        json!([{
            "id": "libraryItem_id0", "status": "unpublished", "created": 0, "name": "test",
            "elements": [
                {
                    "id": "rectangle1", "type": "rectangle", "x": 0, "y": 0, "width": 100, "height": 100,
                    "boundElements": [{ "type": "text", "id": "text1" }, { "type": "arrow", "id": "arrow1" }]
                },
                {
                    "id": "text1", "type": "text", "x": 0, "y": 0, "width": 30, "height": 25,
                    "text": "ola", "originalText": "ola", "containerId": "rectangle1"
                },
                {
                    "id": "arrow1", "type": "arrow", "x": 0, "y": 0, "width": 100, "height": 0,
                    "points": [[0, 0], [100, 0]],
                    "endBinding": { "elementId": "rectangle1", "fixedPoint": [0.5, 1], "mode": "orbit" }
                }
            ]
        }]),
        &mut env,
    );
    assert_eq!(items.len(), 1);
    let (scene, ids) = insert(&items, &mut env);
    assert_eq!(scene.len(), 3);
    assert_eq!(ids.len(), 3);

    let rectangle = by_type(&scene, "rectangle");
    let text = by_type(&scene, "text");
    let arrow = by_type(&scene, "arrow");
    assert_ne!(rectangle.id, "rectangle1");
    assert_ne!(text.id, "text1");
    assert_ne!(arrow.id, "arrow1");

    let bound = rectangle.to_json()["boundElements"].clone();
    let bound = bound.as_array().unwrap();
    assert!(
        bound.contains(&json!({ "id": text.id, "type": "text" })),
        "{bound:?}"
    );
    assert!(
        bound.contains(&json!({ "id": arrow.id, "type": "arrow" })),
        "{bound:?}"
    );
    match &text.data {
        ElementData::Text(t) => assert_eq!(t.container_id.as_deref(), Some(rectangle.id.as_str())),
        _ => unreachable!(),
    }
    let end_binding = arrow.to_json()["endBinding"].clone();
    assert_eq!(end_binding["elementId"], json!(rectangle.id));
}

/// "library": import library via drag&drop (`loadLibraryFromBlob` of the
/// v1 fixture).
#[test]
fn import_v1_fixture() {
    let mut env = DeterministicEnv::new(1);
    let items = parse_library_json(FIXTURE, "unpublished", &TestMeasurer::new(), &mut env).unwrap();
    assert_eq!(items.len(), 1);
    let item = items[0].to_json();
    let keys: Vec<&str> = item
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(keys, ["status", "elements", "id", "created"]);
    assert_eq!(item["status"], "unpublished");
    assert!(item["id"].is_string());
    assert!(item["created"].is_number());
    let ids: Vec<&str> = items[0].elements.iter().map(|e| e.id.as_str()).collect();
    assert_eq!(ids, ["A"]);
}

/// "library": drop library item onto canvas (the fixture, saved and
/// loaded again, then inserted).
#[test]
fn drop_library_item_onto_canvas() {
    let mut env = DeterministicEnv::new(1);
    let m = TestMeasurer::new();
    let items = parse_library_json(FIXTURE, "unpublished", &m, &mut env).unwrap();
    let saved = serialize_library_as_json(&items, None);
    let items = parse_library_json(&saved, "unpublished", &m, &mut env).unwrap();
    let (scene, ids) = insert(&items, &mut env);
    assert_eq!(scene.len(), 1);
    assert_eq!(ids, [scene[0].id.clone()]);
    assert_ne!(scene[0].id, "A");
    assert_eq!(scene[0].type_name(), "rectangle");
}

/// "library": should fix duplicate ids between items on insert.
#[test]
fn insert_fixes_duplicate_ids_between_items() {
    let mut env = DeterministicEnv::new(1);
    let item1 = json!({
        "id": "item1", "status": "published", "created": 1,
        "elements": [rect("elem1", 0.0, 0.0, 100.0, 100.0)]
    });
    let items = restore(json!([item1, item1]), &mut env);
    assert_eq!(items.len(), 2);
    let (scene, _) = insert(&items, &mut env);
    assert_eq!(scene.len(), 2);
    assert_ne!(scene[0].id, scene[1].id);
    assert!(scene.iter().all(|e| e.id != "elem1"));
}

/// "distributeLibraryItemsOnSquareGrid()": should distribute items on a
/// grid.
#[test]
fn distribute_items_on_a_grid() {
    const PADDING: f64 = 50.0;
    let mut env = DeterministicEnv::new(1);
    let item = |elements: Value| json!({ "id": "x", "status": "unpublished", "created": 1, "elements": elements });
    let items = restore(
        json!([
            item(json!([rect("id1", 0.0, 0.0, 100.0, 100.0)])),
            item(json!([rect("id2", -100.0, -50.0, 100.0, 80.0)])),
            item(json!([rect("id3", -100.0, -50.0, 40.0, 50.0)])),
            item(json!([
                rect("id4", 0.0, 0.0, 50.0, 50.0),
                rect("id5", 40.0, 0.0, 70.0, 100.0)
            ])),
        ]),
        &mut env,
    );
    let el45_width = get_common_bounding_box(&items[3].elements).width;

    let distributed = distribute_library_items_on_square_grid(&items);
    assert_eq!(distributed.len(), 5);
    let at = |id: &str| {
        let e = distributed.iter().find(|e| e.id == id).unwrap();
        (e.x, e.y)
    };
    assert_eq!(at("id1"), (0.0, 0.0));
    assert_eq!(
        at("id2"),
        (
            100.0 + PADDING + (el45_width - 100.0) / 2.0,
            (100.0f64 - 80.0).abs() / 2.0
        )
    );
    assert_eq!(
        at("id3"),
        (
            (100.0f64 - 40.0).abs() / 2.0,
            100.0 + PADDING + (50.0f64 - 100.0).abs() / 2.0
        )
    );
    assert_eq!(at("id4"), (100.0 + PADDING, 100.0 + PADDING));
    assert_eq!(at("id5"), (100.0 + PADDING + 40.0, 100.0 + PADDING));
}

// --- the rest of the module ------------------------------------------------------------

#[test]
fn is_valid_library_checks_type_and_version() {
    assert!(is_valid_library(
        &json!({ "type": "excalidrawlib", "version": 1 })
    ));
    assert!(is_valid_library(
        &json!({ "type": "excalidrawlib", "version": 2 })
    ));
    assert!(!is_valid_library(
        &json!({ "type": "excalidrawlib", "version": 3 })
    ));
    assert!(!is_valid_library(
        &json!({ "type": "excalidrawlib", "version": "2" })
    ));
    assert!(!is_valid_library(
        &json!({ "type": "excalidraw", "version": 2 })
    ));
    assert!(!is_valid_library(&json!([1, 2])));
    assert!(!is_valid_library(&Value::Null));
}

#[test]
fn parse_errors() {
    let mut env = DeterministicEnv::new(1);
    let m = TestMeasurer::new();
    assert!(matches!(
        parse_library_json("{", "unpublished", &m, &mut env),
        Err(LibraryError::InvalidJson(_))
    ));
    assert_eq!(
        parse_library_json(
            r#"{"type":"excalidraw","version":2}"#,
            "unpublished",
            &m,
            &mut env
        ),
        Err(LibraryError::InvalidLibrary)
    );
    assert_eq!(
        parse_library_json(
            r#"{"type":"excalidrawlib","version":2}"#,
            "unpublished",
            &m,
            &mut env
        ),
        Ok(Vec::new())
    );
}

/// Saving and loading again gives the same items, keys in the same order.
#[test]
fn serialize_round_trip() {
    let mut env = DeterministicEnv::new(1);
    let m = TestMeasurer::new();
    let items = restore(
        json!([
            { "name": "first", "elements": [rect("a", 0.0, 0.0, 10.0, 10.0)], "custom": { "k": 1 } },
            [rect("b", 5.0, 5.0, 20.0, 20.0)]
        ]),
        &mut env,
    );
    let saved = serialize_library_as_json(&items, Some("https://example.com"));
    let file: Value = serde_json::from_str(&saved).unwrap();
    let keys: Vec<&str> = file
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(keys, ["type", "version", "source", "libraryItems"]);
    assert_eq!(file["source"], "https://example.com");
    assert_eq!(file["version"], 2);
    let first_keys: Vec<&str> = file["libraryItems"][0]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(
        first_keys,
        ["name", "elements", "custom", "id", "status", "created"]
    );

    let again = parse_library_json(&saved, "published", &m, &mut env).unwrap();
    assert_eq!(again, items);
    assert_eq!(
        serialize_library_as_json(&again, Some("https://example.com")),
        saved
    );
}

#[test]
fn merge_puts_unique_other_items_first() {
    let mut env = DeterministicEnv::new(1);
    let local = restore(
        json!([{ "id": "l1", "status": "unpublished", "created": 1, "elements": [rect("a", 0.0, 0.0, 10.0, 10.0)] }]),
        &mut env,
    );
    let mut same = local[0].clone();
    same.props.insert("id".into(), json!("o1"));
    let other_new = restore(
        json!([{ "id": "o2", "status": "published", "created": 1, "elements": [rect("b", 0.0, 0.0, 10.0, 10.0)] }]),
        &mut env,
    );
    let merged = merge_library_items(&local, &[same, other_new[0].clone()]);
    let ids: Vec<String> = merged.iter().map(LibraryItem::id).collect();
    // an item with the same elements (ids and nonces) is a duplicate
    assert_eq!(ids, ["o2", "l1"]);
}

#[test]
fn items_hash_ignores_order_and_sees_names() {
    let mut env = DeterministicEnv::new(1);
    let items = restore(
        json!([
            { "id": "1", "elements": [rect("a", 0.0, 0.0, 10.0, 10.0)] },
            { "id": "2", "elements": [rect("b", 0.0, 0.0, 10.0, 10.0)] }
        ]),
        &mut env,
    );
    let reversed: Vec<LibraryItem> = items.iter().rev().cloned().collect();
    assert_eq!(
        get_library_items_hash(&items),
        get_library_items_hash(&reversed)
    );
    let mut renamed = items.clone();
    renamed[0].set_name(Some("named"));
    assert_ne!(
        get_library_items_hash(&items),
        get_library_items_hash(&renamed)
    );
    renamed[0].set_name(None);
    assert_eq!(
        get_library_items_hash(&items),
        get_library_items_hash(&renamed)
    );
}

#[test]
fn add_to_library_prepends_an_unpublished_item() {
    let mut env = DeterministicEnv::new(1);
    let m = TestMeasurer::new();
    let scene: Vec<Element> = restore_library_items(
        &[json!([
            rect("r", 0.0, 0.0, 10.0, 10.0),
            { "id": "img", "type": "image", "x": 0, "y": 0, "width": 10, "height": 10 }
        ])],
        "unpublished",
        &m,
        &mut env,
    )
    .remove(0)
    .elements;
    let mut library = restore(
        json!([{ "id": "old", "status": "published", "created": 1, "elements": [rect("o", 0.0, 0.0, 10.0, 10.0)] }]),
        &mut env,
    );

    let selected: BTreeSet<String> = ["r".to_owned()].into();
    let id = add_to_library(&mut library, &scene, &selected, &mut env).unwrap();
    assert_eq!(library.len(), 2);
    assert_eq!(library[0].id(), id);
    let keys: Vec<String> = library[0]
        .to_json()
        .as_object()
        .unwrap()
        .keys()
        .cloned()
        .collect();
    assert_eq!(keys, ["id", "status", "elements", "created"]);
    assert_eq!(library[0].status(), Some("unpublished"));
    assert_eq!(library[0].elements[0].id, "r");

    let with_image: BTreeSet<String> = ["r".to_owned(), "img".to_owned()].into();
    assert_eq!(
        add_to_library(&mut library, &scene, &with_image, &mut env),
        Err(LibraryError::DisabledType("image".into()))
    );
    assert_eq!(
        add_to_library(&mut library, &scene, &BTreeSet::new(), &mut env),
        Err(LibraryError::NothingSelected)
    );
    assert_eq!(library.len(), 2);
}
