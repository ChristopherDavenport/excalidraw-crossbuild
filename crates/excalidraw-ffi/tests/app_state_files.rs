//! App state (background, name, grid) and files through the exported API.

use std::sync::Arc;

use excalidraw_ffi::MeasureError;
use excalidraw_ffi::{ExcalidrawDocument, TextMeasurer};
use serde_json::{json, Value};

/// Upstream test-mode metrics: 10px per UTF-16 code unit.
struct Mono;
impl TextMeasurer for Mono {
    fn line_width(&self, text: String, _font: String) -> Result<f64, MeasureError> {
        Ok(text.encode_utf16().count() as f64 * 10.0)
    }
}

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(format!(
        "{}/../excalidraw-core/tests/data/embed/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

fn saved(doc: &ExcalidrawDocument) -> Value {
    serde_json::from_str(&doc.to_json(false)).unwrap()
}

fn new_doc() -> ExcalidrawDocument {
    ExcalidrawDocument::new_empty(Some(Arc::new(Mono)))
}

#[test]
fn new_document_has_the_default_app_state() {
    let doc = new_doc();
    assert_eq!(doc.view_background_color(), "#ffffff");
    assert_eq!(doc.name(), None);
    let grid = doc.grid();
    assert_eq!((grid.size, grid.step, grid.enabled), (20.0, 5.0, false));
    assert_eq!(
        saved(&doc)["appState"],
        json!({"gridSize": 20, "gridStep": 5, "gridModeEnabled": false,
            "viewBackgroundColor": "#ffffff", "lockedMultiSelections": {}})
    );
}

#[test]
fn grid_changes_are_normalized_and_not_undoable() {
    let doc = new_doc();
    doc.set_grid_mode_enabled(true);
    assert_eq!(doc.set_grid_step(12.6), 13.0);
    assert_eq!(doc.set_grid_size(500.0), 100.0);
    assert_eq!(doc.set_grid_step(f64::NAN), 5.0);
    assert_eq!(doc.set_grid_size(0.2), 1.0);
    assert!(!doc.can_undo());
    let grid = doc.grid();
    assert_eq!((grid.size, grid.step, grid.enabled), (1.0, 5.0, true));
    let app_state = &saved(&doc)["appState"];
    assert_eq!(app_state["gridModeEnabled"], true);
    assert_eq!(app_state["gridSize"], 1);
    let reopened =
        ExcalidrawDocument::open(doc.to_json(false).into_bytes(), Some(Arc::new(Mono))).unwrap();
    assert_eq!(reopened.grid(), doc.grid());
}

#[test]
fn background_is_its_own_undo_step_and_name_joins_the_next() {
    let doc = new_doc();
    doc.set_view_background_color("#ffc9c9".into());
    assert!(doc.can_undo());
    assert!(doc.undo());
    assert_eq!(doc.view_background_color(), "#ffffff");
    assert!(doc.redo());
    assert_eq!(doc.view_background_color(), "#ffc9c9");

    // `actionChangeProjectName` is EVENTUALLY: alone it is no undo step
    doc.set_name(Some("plan".into()));
    assert_eq!(doc.name().as_deref(), Some("plan"));
    let id = doc
        .create_element(
            "rectangle".into(),
            r#"{"x":0,"y":0,"width":10,"height":10}"#.into(),
        )
        .unwrap();
    assert!(doc.undo());
    assert_eq!(doc.name(), None);
    assert!(!saved(&doc)["elements"]
        .as_array()
        .unwrap()
        .iter()
        .any(|e| e["id"] == id.as_str()));
    assert_eq!(doc.view_background_color(), "#ffc9c9");
    assert!(doc.redo());
    assert_eq!(doc.name().as_deref(), Some("plan"));

    // the name is not saved in the file
    assert_eq!(saved(&doc)["appState"].get("name"), None);
    doc.set_name(None);
    assert_eq!(doc.name(), None);
}

#[test]
fn files_add_read_and_save() {
    let doc = new_doc();
    let png = fixture("smiley_embedded_v2.png");
    let id = doc.add_file("image/png".into(), png.clone(), None);
    assert_eq!(id, excalidraw_core::files::generate_id_from_file(&png));
    assert_eq!(doc.file_ids(), vec![id.clone()]);
    let data = doc.file_data(id.clone()).unwrap();
    assert_eq!(data.mime_type, "image/png");
    assert!(data.data_url.starts_with("data:image/png;base64,"));
    assert_eq!(Some(data.created), data.last_retrieved);
    assert_eq!(doc.file_bytes(id.clone()).unwrap(), png);
    assert_eq!(doc.file_data("missing".into()), None);
    assert!(!doc.can_undo(), "files are not in the undo history");

    // an existing id is kept, as `addMissingFiles` does
    assert_eq!(
        doc.add_file("image/jpeg".into(), vec![1, 2, 3], Some(id.clone())),
        id
    );
    assert_eq!(doc.file_data(id.clone()).unwrap().mime_type, "image/png");
    let mut other = data.clone();
    other.id = "other".into();
    other.version = Some(2);
    assert_eq!(
        doc.add_files(vec![data.clone(), other.clone()]),
        vec!["other".to_string()]
    );
    assert_eq!(doc.file_data("other".into()), Some(other));

    // saving keeps only the files image elements use
    assert_eq!(saved(&doc)["files"], json!({}));
    doc.create_element(
        "image".into(),
        format!(r#"{{"x":0,"y":0,"width":10,"height":10,"fileId":"{id}"}}"#),
    )
    .unwrap();
    let file_keys: Vec<String> = saved(&doc)["files"]
        .as_object()
        .unwrap()
        .keys()
        .cloned()
        .collect();
    assert_eq!(file_keys, vec![id.clone()]);
    let reopened =
        ExcalidrawDocument::open(doc.to_json(false).into_bytes(), Some(Arc::new(Mono))).unwrap();
    assert_eq!(reopened.file_bytes(id).unwrap(), png);
}
