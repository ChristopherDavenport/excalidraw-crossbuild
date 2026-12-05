//! Drives the exported API the way a Kotlin/Swift app would.

use std::sync::Arc;

use excalidraw_ffi::{ExcalidrawDocument, TextMeasurer};
use serde_json::Value;

/// Upstream test-mode metrics: 10px per UTF-16 code unit.
struct Mono;
impl TextMeasurer for Mono {
    fn line_width(&self, text: String, _font: String) -> f64 {
        text.encode_utf16().count() as f64 * 10.0
    }
}

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(format!(
        "{}/../excalidraw-core/tests/data/embed/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

#[test]
fn open_png_edit_move_save_reopen() {
    let doc = ExcalidrawDocument::open(fixture("smiley_embedded_v2.png"), Arc::new(Mono)).unwrap();
    let ids = doc.element_ids();
    assert_eq!(ids.len(), 1);
    let id = ids[0].clone();

    let before: Value = serde_json::from_str(&doc.element_json(id.clone()).unwrap()).unwrap();
    assert!(doc
        .update_element(id.clone(), r##"{"strokeColor": "#e03131"}"##.into())
        .unwrap());
    // same value again: no change, no version bump
    assert!(!doc
        .update_element(id.clone(), r##"{"strokeColor": "#e03131"}"##.into())
        .unwrap());
    doc.move_elements(vec![id.clone()], 10.0, 5.0);

    let after: Value = serde_json::from_str(&doc.element_json(id.clone()).unwrap()).unwrap();
    assert_eq!(
        after["x"].as_f64().unwrap(),
        before["x"].as_f64().unwrap() + 10.0
    );
    assert_eq!(
        after["version"].as_i64().unwrap(),
        before["version"].as_i64().unwrap() + 2
    );

    let saved = doc.to_json(false);
    let reopened = ExcalidrawDocument::open(saved.into_bytes(), Arc::new(Mono)).unwrap();
    assert_eq!(reopened.element_json(id.clone()), doc.element_json(id));
}

#[test]
fn reconcile_takes_newer_remote_version() {
    let doc = ExcalidrawDocument::open(fixture("smiley_embedded_v2.png"), Arc::new(Mono)).unwrap();
    let id = doc.element_ids()[0].clone();
    let mut remote: Value = serde_json::from_str(&doc.element_json(id.clone()).unwrap()).unwrap();
    remote["version"] = Value::from(remote["version"].as_i64().unwrap() + 5);
    remote["x"] = Value::from(999);
    doc.reconcile(Value::Array(vec![remote]).to_string())
        .unwrap();
    let merged: Value = serde_json::from_str(&doc.element_json(id).unwrap()).unwrap();
    assert_eq!(merged["x"], Value::from(999));
}

#[test]
fn rejects_non_excalidraw_input() {
    assert!(ExcalidrawDocument::open(fixture("smiley.png"), Arc::new(Mono)).is_err());
    assert!(ExcalidrawDocument::open(b"{\"type\":\"other\"}".to_vec(), Arc::new(Mono)).is_err());
}

#[test]
fn create_group_reorder_copy_paste_delete() {
    use excalidraw_ffi::ZOrder;
    let doc = ExcalidrawDocument::new_empty(Arc::new(Mono));
    let a = doc
        .create_element(
            "rectangle".into(),
            r#"{"x":0,"y":0,"width":100,"height":50}"#.into(),
        )
        .unwrap();
    let b = doc
        .create_element(
            "ellipse".into(),
            r#"{"x":200,"y":0,"width":80,"height":80}"#.into(),
        )
        .unwrap();
    assert_eq!(doc.element_ids(), vec![a.clone(), b.clone()]);

    let group = doc
        .group(vec![a.clone(), b.clone()])
        .unwrap()
        .expect("grouped");
    let a_json: Value = serde_json::from_str(&doc.element_json(a.clone()).unwrap()).unwrap();
    assert_eq!(a_json["groupIds"], serde_json::json!([group]));

    doc.ungroup(vec![a.clone()]).unwrap();
    doc.reorder(vec![a.clone()], ZOrder::BringToFront).unwrap();
    assert_eq!(doc.element_ids(), vec![b.clone(), a.clone()]);

    let clip = doc.copy(vec![a.clone()]);
    let pasted = doc.paste(clip, 500.0, 500.0).unwrap();
    assert_eq!(pasted.len(), 1);
    assert_ne!(pasted[0], a);

    let deleted = doc.delete_elements(vec![b.clone()]).unwrap();
    assert_eq!(deleted, vec![b.clone()]);
    let saved: Value = serde_json::from_str(&doc.to_json(false)).unwrap();
    assert_eq!(saved["elements"].as_array().unwrap().len(), 2);

    // indices stay strictly increasing in z-order
    let all: Value = serde_json::from_str(&doc.elements_json(true)).unwrap();
    let idx: Vec<&str> = all
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["index"].as_str().unwrap())
        .collect();
    assert!(idx.windows(2).all(|w| w[0] < w[1]), "{idx:?}");
}

fn el(doc: &ExcalidrawDocument, id: &str) -> Value {
    serde_json::from_str(&doc.element_json(id.to_owned()).unwrap()).unwrap()
}

#[test]
fn label_style_resize_and_bound_arrow() {
    use excalidraw_ffi::{ArrowBindMode, ArrowEnd, TransformModifiers};
    let doc = ExcalidrawDocument::new_empty(Arc::new(Mono));
    let rect = doc
        .create_element(
            "rectangle".into(),
            r#"{"x":0,"y":0,"width":100,"height":60}"#.into(),
        )
        .unwrap();
    let text = doc
        .create_element("text".into(), r#"{"x":0,"y":0,"text":"hi"}"#.into())
        .unwrap();
    assert!(doc.bind_text(rect.clone(), text.clone()));
    assert_eq!(el(&doc, &text)["containerId"], Value::from(rect.clone()));

    // A long label wraps inside the 100px box and grows it vertically.
    doc.set_text(text.clone(), "a fairly long label that must wrap".into())
        .unwrap();
    assert!(el(&doc, &text)["text"].as_str().unwrap().contains('\n'));
    assert!(el(&doc, &rect)["height"].as_f64().unwrap() > 60.0);

    // Style change applies to the container and its label.
    let changed = doc
        .set_property(
            vec![rect.clone()],
            "changeStrokeColor".into(),
            r##"{"color":"#e03131"}"##.into(),
        )
        .unwrap();
    assert!(
        changed.contains(&rect) && changed.contains(&text),
        "{changed:?}"
    );

    // Resize gesture from the south-east handle.
    doc.begin_transform(vec![rect.clone()]);
    let h = el(&doc, &rect)["height"].as_f64().unwrap();
    doc.update_transform("se".into(), 300.0, h, TransformModifiers::default())
        .unwrap();
    doc.end_transform();
    assert_eq!(el(&doc, &rect)["width"].as_f64().unwrap(), 300.0);

    // Arrow bound to the rectangle follows it when the rectangle moves.
    let arrow = doc
        .create_element(
            "arrow".into(),
            r#"{"x":400,"y":200,"points":[[0,0],[-50,-100]]}"#.into(),
        )
        .unwrap();
    assert!(doc.bind_arrow(
        arrow.clone(),
        ArrowEnd::End,
        rect.clone(),
        ArrowBindMode::Orbit,
        150.0,
        30.0
    ));
    assert_eq!(
        el(&doc, &arrow)["endBinding"]["elementId"],
        Value::from(rect.clone())
    );
    let before = el(&doc, &arrow)["points"].clone();
    doc.move_elements(vec![rect.clone()], 0.0, 50.0);
    assert_ne!(
        el(&doc, &arrow)["points"],
        before,
        "bound arrow end should follow its target"
    );
}
