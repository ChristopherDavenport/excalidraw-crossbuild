//! Libraries through the exported API: loading, saving, adding the
//! selection and inserting items into a document.

use std::sync::Arc;

use excalidraw_crossbuild_ffi::MeasureError;
use excalidraw_crossbuild_ffi::{
    ExcalidrawDocument, ExcalidrawError, ExcalidrawLibrary, TextMeasurer, Tool,
};
use serde_json::{json, Value};

struct Mono;
impl TextMeasurer for Mono {
    fn line_width(&self, text: String, _font: String) -> Result<f64, MeasureError> {
        Ok(text.encode_utf16().count() as f64 * 10.0)
    }
}

const FIXTURE: &str = include_str!(
    "../../excalidraw-crossbuild-core/tests/data/library/fixture_library.excalidrawlib"
);

fn doc() -> ExcalidrawDocument {
    ExcalidrawDocument::new_empty(Some(Arc::new(Mono)))
}

fn rect(doc: &ExcalidrawDocument, x: f64, y: f64) -> String {
    doc.create_element(
        "rectangle".into(),
        format!(r#"{{"x":{x},"y":{y},"width":100,"height":50}}"#),
        None,
    )
    .unwrap()
}

/// The non-deleted elements.
fn elements(doc: &ExcalidrawDocument) -> Vec<Value> {
    serde_json::from_str(&doc.elements_json(false)).unwrap()
}

fn library(json: &str) -> Arc<ExcalidrawLibrary> {
    Arc::new(
        ExcalidrawLibrary::from_json(json.into(), "unpublished".into(), Some(Arc::new(Mono)))
            .unwrap(),
    )
}

#[test]
fn loads_the_v1_fixture_and_saves_it_as_v2() {
    let lib = library(FIXTURE);
    let items = lib.items();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].status, "unpublished");
    assert_eq!(items[0].element_count, 1);
    assert!(!items[0].id.is_empty());
    assert!(items[0].created > 0);

    let saved: Value = serde_json::from_str(&lib.to_json()).unwrap();
    assert_eq!(saved["type"], "excalidrawlib");
    assert_eq!(saved["version"], 2);
    assert_eq!(saved["source"], "https://excalidraw.com");
    assert_eq!(saved["libraryItems"][0]["id"], json!(items[0].id));
    assert_eq!(saved["libraryItems"][0]["elements"][0]["id"], "A");

    // what was saved loads back unchanged
    let again = library(&lib.to_json());
    assert_eq!(again.items(), items);
    assert_eq!(again.to_json(), lib.to_json());
    assert_eq!(again.hash(), lib.hash());
}

#[test]
fn rejects_what_is_not_a_library() {
    let err = |json: &str| {
        ExcalidrawLibrary::from_json(json.into(), "unpublished".into(), None)
            .err()
            .unwrap()
    };
    assert!(matches!(err("{"), ExcalidrawError::InvalidJson { .. }));
    assert!(matches!(
        err(r#"{"type":"excalidraw","elements":[]}"#),
        ExcalidrawError::InvalidFile { .. }
    ));
    assert!(matches!(
        err(r#"{"type":"excalidrawlib","version":3}"#),
        ExcalidrawError::InvalidFile { .. }
    ));
    let published = ExcalidrawLibrary::from_json(FIXTURE.into(), "published".into(), None).unwrap();
    assert_eq!(published.items()[0].status, "published");
}

#[test]
fn adds_the_selection_as_a_new_first_item() {
    let doc = doc();
    let lib = Arc::new(ExcalidrawLibrary::new_empty());
    let a = rect(&doc, 0.0, 0.0);
    let b = rect(&doc, 200.0, 0.0);
    let before = doc.to_json(true);

    doc.select(vec![a.clone()], false);
    let first = doc.add_to_library(lib.clone(), None).unwrap();
    let second = doc
        .add_to_library(lib.clone(), Some(vec![a.clone(), b.clone()]))
        .unwrap();
    // the scene doesn't change
    assert_eq!(doc.to_json(true), before);

    let items = lib.items();
    assert_eq!(
        items.iter().map(|i| i.id.clone()).collect::<Vec<_>>(),
        [second, first]
    );
    assert_eq!(items[0].element_count, 2);
    assert_eq!(items[1].element_count, 1);
    assert_eq!(items[1].status, "unpublished");
    assert_eq!(items[1].name, None);
    let elements: Value =
        serde_json::from_str(&lib.item_elements_json(items[1].id.clone()).unwrap()).unwrap();
    assert_eq!(elements[0]["id"], json!(a));
}

#[test]
fn refuses_images_and_an_empty_selection() {
    let doc = doc();
    let lib = Arc::new(ExcalidrawLibrary::new_empty());
    let image = doc
        .create_element(
            "image".into(),
            r#"{"x":0,"y":0,"width":10,"height":10,"fileId":"f"}"#.into(),
            None,
        )
        .unwrap();
    let a = rect(&doc, 0.0, 0.0);
    assert!(doc
        .add_to_library(lib.clone(), Some(vec![a, image]))
        .is_err());
    doc.clear_selection();
    assert!(doc.add_to_library(lib.clone(), None).is_err());
    assert!(lib.items().is_empty());
}

#[test]
fn inserting_is_one_undo_step_and_selects_the_new_elements() {
    let doc = doc();
    rect(&doc, 0.0, 0.0);
    doc.set_active_tool(Tool::Rectangle, false);
    doc.clear_history();
    let before = elements(&doc);

    let lib = library(FIXTURE);
    let item = lib.items()[0].id.clone();
    let ids = doc
        .insert_library_items(lib.clone(), vec![item.clone()], 500.0, 300.0)
        .unwrap();
    assert_eq!(ids.len(), 1);
    assert_ne!(ids[0], "A", "inserted elements get new ids");
    assert_eq!(doc.selection().element_ids, ids);
    assert_eq!(doc.active_tool().tool, Tool::Selection);

    let after = elements(&doc);
    assert_eq!(after.len(), before.len() + 1);
    // centred on (500, 300): the fixture's rectangle is 50 x 30
    let inserted = after.iter().find(|e| e["id"] == json!(ids[0])).unwrap();
    assert_eq!(
        (inserted["x"].clone(), inserted["y"].clone()),
        (json!(475), json!(285))
    );

    assert!(doc.undo());
    assert_eq!(elements(&doc), before);
    assert!(doc.redo());
    assert_eq!(elements(&doc).len(), after.len());

    // inserting the same item again gives other ids
    let again = doc
        .insert_library_items(lib.clone(), vec![item], 0.0, 0.0)
        .unwrap();
    assert_ne!(again, ids);
    assert!(doc
        .insert_library_items(lib, vec!["missing".into()], 0.0, 0.0)
        .is_err());
}

#[test]
fn inserting_keeps_bindings_within_an_item() {
    let doc = doc();
    let a = rect(&doc, 0.0, 0.0);
    let arrow = doc
        .create_element(
            "arrow".into(),
            r#"{"x":110,"y":25,"points":[[0,0],[100,0]],"width":100,"height":0}"#.into(),
            None,
        )
        .unwrap();
    assert!(doc.bind_arrow(
        arrow.clone(),
        excalidraw_crossbuild_ffi::ArrowEnd::Start,
        a.clone(),
        excalidraw_crossbuild_ffi::ArrowBindMode::Orbit,
        50.0,
        25.0,
    ));
    let lib = Arc::new(ExcalidrawLibrary::new_empty());
    let item = doc
        .add_to_library(lib.clone(), Some(vec![a.clone(), arrow.clone()]))
        .unwrap();

    let ids = doc
        .insert_library_items(lib, vec![item], 1000.0, 1000.0)
        .unwrap();
    assert_eq!(ids.len(), 2);
    let all = elements(&doc);
    let get = |id: &str| all.iter().find(|e| e["id"] == json!(id)).unwrap().clone();
    let (new_rect, new_arrow) = if get(&ids[0])["type"] == "arrow" {
        (get(&ids[1]), get(&ids[0]))
    } else {
        (get(&ids[0]), get(&ids[1]))
    };
    assert_eq!(new_arrow["startBinding"]["elementId"], new_rect["id"]);
    assert_eq!(new_rect["boundElements"][0]["id"], new_arrow["id"]);
}

#[test]
fn merge_puts_new_items_first_and_skips_known_ones() {
    let doc = doc();
    let a = rect(&doc, 0.0, 0.0);
    let b = rect(&doc, 200.0, 0.0);
    let local = Arc::new(ExcalidrawLibrary::new_empty());
    let first = doc.add_to_library(local.clone(), Some(vec![a])).unwrap();

    let other = library(&local.to_json());
    let second = doc.add_to_library(other.clone(), Some(vec![b])).unwrap();

    let hash = local.hash();
    local.merge(other.clone());
    let ids: Vec<String> = local.items().into_iter().map(|i| i.id).collect();
    assert_eq!(ids, [second, first.clone()]);
    assert_ne!(local.hash(), hash);

    // merging again, or with itself, adds nothing
    local.merge(other);
    local.merge(local.clone());
    assert_eq!(local.items().len(), 2);

    let hash = local.hash();
    local
        .set_item_name(first.clone(), Some("box".into()))
        .unwrap();
    assert_eq!(local.items()[1].name.as_deref(), Some("box"));
    assert_ne!(local.hash(), hash);
    local.set_item_name(first.clone(), None).unwrap();
    assert_eq!(local.hash(), hash);
    assert!(local.set_item_name("missing".into(), None).is_err());

    assert_eq!(local.remove_items(vec![first, "missing".into()]), 1);
    assert_eq!(local.items().len(), 1);
}

#[test]
fn item_svg_is_the_export_of_its_elements_without_background_or_fonts() {
    let d = doc();
    let a = rect(&d, 10.0, 20.0);
    let b = d
        .create_element(
            "ellipse".into(),
            r#"{"x":150,"y":20,"width":60,"height":40}"#.into(),
            None,
        )
        .unwrap();
    let lib = Arc::new(ExcalidrawLibrary::new_empty());
    let id = d
        .add_to_library(lib.clone(), Some(vec![a.clone(), b.clone()]))
        .unwrap();

    let svg = lib
        .item_svg(id.clone(), false, Some(Arc::new(Mono)))
        .unwrap()
        .unwrap();
    assert!(svg.starts_with("<svg"));
    assert_eq!(
        svg.matches("<g stroke-linecap=\"round\"").count(),
        2,
        "{svg}"
    );
    assert!(!svg.contains("style-fonts"));

    // the same as the document's own export with the preview's options
    let expected = d
        .export_svg(Some(
            r#"{"canvasBackgroundColor":false,"skipInliningFonts":true}"#.into(),
        ))
        .unwrap();
    let start = expected.find("<style class=\"style-fonts\">").unwrap();
    let end = start + expected[start..].find("</style>").unwrap() + "</style>".len();
    let expected = format!("{}{}", &expected[..start], &expected[end..]);
    assert_eq!(svg, expected);

    // dark exports in the dark theme
    let dark = lib
        .item_svg(id.clone(), true, Some(Arc::new(Mono)))
        .unwrap()
        .unwrap();
    assert_ne!(dark, svg);

    assert_eq!(lib.item_svg("nope".into(), false, None).unwrap(), None);
}

#[test]
fn item_canvas_export_draws_its_elements_without_background() {
    let d = doc();
    let a = rect(&d, 10.0, 20.0);
    let b = rect(&d, 200.0, 20.0);
    let lib = Arc::new(ExcalidrawLibrary::new_empty());
    let id = d.add_to_library(lib.clone(), Some(vec![a, b])).unwrap();

    let export = lib
        .item_canvas_export(id, false, Some(Arc::new(Mono)))
        .unwrap()
        .unwrap();
    assert_eq!(export.background, None);
    assert_eq!(export.display_list.items.len(), 2);
    // 290 × 50 plus the default padding of 10 on each side
    assert_eq!((export.width, export.height), (310, 70));
    assert_eq!(
        lib.item_canvas_export("nope".into(), false, None).unwrap(),
        None
    );
}
