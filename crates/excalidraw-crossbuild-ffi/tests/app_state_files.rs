//! App state (background, name, grid) and files through the exported API.

use std::sync::Arc;

use excalidraw_crossbuild_ffi::MeasureError;
use excalidraw_crossbuild_ffi::{ExcalidrawDocument, TextMeasurer};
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
        "{}/../excalidraw-crossbuild-core/tests/data/embed/{name}",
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
            None,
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
    assert_eq!(
        id,
        excalidraw_crossbuild_core::files::generate_id_from_file(&png)
    );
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
        None,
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

/// The leading bytes of a PNG of the given size: enough for its header.
fn png_header(width: u32, height: u32) -> Vec<u8> {
    let mut b = vec![137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13];
    b.extend_from_slice(b"IHDR");
    b.extend_from_slice(&width.to_be_bytes());
    b.extend_from_slice(&height.to_be_bytes());
    b.extend_from_slice(&[8, 6, 0, 0, 0, 0, 0, 0, 0]);
    b
}

#[test]
fn insert_images_sizes_centers_selects_and_is_one_undo_step() {
    use excalidraw_crossbuild_ffi::ImageInsert;
    let doc = new_doc();
    doc.set_current_item(r##"{"currentItemBackgroundColor":"#ffc9c9"}"##.into())
        .unwrap();
    doc.set_zoom(2.0);
    doc.set_viewport_size(1200.0, 800.0);
    let bytes = png_header(1000, 500);
    let ids = doc
        .insert_images(
            vec![ImageInsert {
                mime_type: "image/png".into(),
                bytes: bytes.clone(),
                id: None,
            }],
            100.0,
            50.0,
        )
        .unwrap();
    assert_eq!(ids.len(), 1);
    let el: Value = serde_json::from_str(&doc.element_json(ids[0].clone()).unwrap()).unwrap();
    // at most half the viewport (400px) on screen: 200 scene units tall at
    // zoom 2, keeping the aspect ratio, centered on the point
    assert_eq!(el["type"], "image");
    assert_eq!(
        [&el["x"], &el["y"], &el["width"], &el["height"]],
        [&json!(-100), &json!(-50), &json!(400), &json!(200)]
    );
    assert_eq!(el["backgroundColor"], "#ffc9c9");
    let file_id = excalidraw_crossbuild_core::files::generate_id_from_file(&bytes);
    assert_eq!(el["fileId"], file_id.as_str());
    assert_eq!(doc.file_ids(), vec![file_id.clone()]);
    assert_eq!(doc.file_bytes(file_id.clone()).unwrap(), bytes);
    assert_eq!(doc.selection().element_ids, ids);

    // one undo step removes the image (its file stays, as upstream)
    assert!(doc.undo());
    assert!(!doc.can_undo());
    assert_eq!(saved(&doc)["elements"], json!([]));
    assert!(doc.selection().element_ids.is_empty());
    assert_eq!(doc.file_ids(), vec![file_id]);

    // an undecodable file fails the call and changes nothing
    let err = doc.insert_images(
        vec![
            ImageInsert {
                mime_type: "image/png".into(),
                bytes: png_header(10, 10),
                id: None,
            },
            ImageInsert {
                mime_type: "image/png".into(),
                bytes: b"\x89PNG broken".to_vec(),
                id: Some("bad".into()),
            },
        ],
        0.0,
        0.0,
    );
    assert!(err.is_err());
    assert_eq!(doc.element_ids(), ids);
    assert_eq!(saved(&doc)["elements"], json!([]));
    assert_eq!(doc.file_ids().len(), 1);
    assert!(!doc.can_undo());
}
