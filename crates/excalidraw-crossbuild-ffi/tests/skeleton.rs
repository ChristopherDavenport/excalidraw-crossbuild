//! The skeleton API through the exported API: converting skeletons and
//! inserting them into a document.

use std::sync::Arc;

use excalidraw_crossbuild_ffi::MeasureError;
use excalidraw_crossbuild_ffi::{
    convert_to_excalidraw_elements, ExcalidrawDocument, TextMeasurer, Tool,
};
use serde_json::{json, Value};

struct Mono;
impl TextMeasurer for Mono {
    fn line_width(&self, text: String, _font: String) -> Result<f64, MeasureError> {
        Ok(text.encode_utf16().count() as f64 * 10.0)
    }
}

/// A labelled rectangle, and an arrow from it to a new ellipse.
fn skeleton() -> String {
    json!([
        {
            "id": "box", "type": "rectangle", "x": 0, "y": 0, "width": 200, "height": 100,
            "label": { "text": "Hello" }
        },
        {
            "type": "arrow", "x": 210, "y": 50, "width": 200,
            "start": { "id": "box" },
            "end": { "type": "ellipse" }
        }
    ])
    .to_string()
}

fn by_type<'a>(elements: &'a [Value], t: &str) -> Vec<&'a Value> {
    elements.iter().filter(|e| e["type"] == t).collect()
}

fn bound_ids(element: &Value) -> Vec<String> {
    element["boundElements"]
        .as_array()
        .map(|a| {
            a.iter()
                .map(|b| b["id"].as_str().unwrap().to_owned())
                .collect()
        })
        .unwrap_or_default()
}

/// Checks the converted skeleton: a label bound to the rectangle, and an
/// arrow bound to it and to a new ellipse, which list the arrow.
fn check_converted(elements: &[Value]) {
    assert_eq!(elements.len(), 4, "{elements:#?}");
    let rect = by_type(elements, "rectangle")[0];
    let text = by_type(elements, "text")[0];
    let arrow = by_type(elements, "arrow")[0];
    let ellipse = by_type(elements, "ellipse")[0];

    assert_eq!(text["containerId"], rect["id"]);
    assert_eq!(text["text"], "Hello");
    assert_eq!(arrow["startBinding"]["elementId"], rect["id"]);
    assert_eq!(arrow["endBinding"]["elementId"], ellipse["id"]);
    let arrow_id = arrow["id"].as_str().unwrap().to_owned();
    let rect_bound = bound_ids(rect);
    assert!(rect_bound.contains(&text["id"].as_str().unwrap().to_owned()));
    assert!(rect_bound.contains(&arrow_id));
    assert_eq!(bound_ids(ellipse), [arrow_id]);
    // every element has a fractional index
    assert!(elements.iter().all(|e| e["index"].is_string()));
}

#[test]
fn converts_labels_and_arrow_bindings() {
    let out = convert_to_excalidraw_elements(skeleton(), true, Some(Arc::new(Mono))).unwrap();
    let elements: Vec<Value> = serde_json::from_str(&out).unwrap();
    check_converted(&elements);
    // regenerated ids
    assert!(elements.iter().all(|e| e["id"] != "box"));
}

#[test]
fn keeps_ids_without_regenerating() {
    let out = convert_to_excalidraw_elements(skeleton(), false, None).unwrap();
    let elements: Vec<Value> = serde_json::from_str(&out).unwrap();
    check_converted(&elements);
    assert_eq!(by_type(&elements, "rectangle")[0]["id"], "box");
}

#[test]
fn rejects_what_is_not_a_skeleton_array() {
    assert!(convert_to_excalidraw_elements("{}".into(), true, None).is_err());
    assert!(convert_to_excalidraw_elements(r#"[{"type":"nope"}]"#.into(), true, None).is_err());
}

#[test]
fn insert_skeleton_is_one_undo_step_and_selects_the_new_elements() {
    let doc = ExcalidrawDocument::new_empty(Some(Arc::new(Mono)));
    let existing = doc
        .create_element(
            "rectangle".into(),
            r#"{"x":-500,"y":-500,"width":10,"height":10}"#.into(),
            None,
        )
        .unwrap();
    doc.set_active_tool(Tool::Rectangle, false);
    let before: Vec<Value> = serde_json::from_str(&doc.elements_json(false)).unwrap();

    let ids = doc.insert_skeleton(skeleton(), 1000.0, 1000.0).unwrap();
    assert_eq!(ids.len(), 4);
    let elements: Vec<Value> = serde_json::from_str(&doc.elements_json(false)).unwrap();
    assert_eq!(elements.len(), 5);
    let inserted: Vec<Value> = elements
        .iter()
        .filter(|e| ids.contains(&e["id"].as_str().unwrap().to_owned()))
        .cloned()
        .collect();
    check_converted(&inserted);
    assert!(!ids.contains(&existing));

    // centred on (1000, 1000): the inserted elements' box straddles it
    let min_x = inserted
        .iter()
        .map(|e| e["x"].as_f64().unwrap())
        .fold(f64::MAX, f64::min);
    let min_y = inserted
        .iter()
        .map(|e| e["y"].as_f64().unwrap())
        .fold(f64::MAX, f64::min);
    assert!(min_x < 1000.0 && min_x > 0.0, "{min_x}");
    assert!(min_y < 1000.0 && min_y > 0.0, "{min_y}");

    // the selection is the inserted elements (bound text comes with its
    // container), and the selection tool is active
    let mut selected = doc.selection().element_ids;
    selected.sort();
    let mut expected: Vec<String> = inserted
        .iter()
        .filter(|e| e["type"] != "text")
        .map(|e| e["id"].as_str().unwrap().to_owned())
        .collect();
    expected.sort();
    assert_eq!(selected, expected);
    assert_eq!(doc.active_tool().tool, Tool::Selection);

    // one undo removes them all
    assert!(doc.undo());
    let after: Vec<Value> = serde_json::from_str(&doc.elements_json(false)).unwrap();
    let ids_of = |v: &[Value]| -> Vec<String> {
        v.iter()
            .map(|e| e["id"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(ids_of(&after), ids_of(&before));
}

#[test]
fn insert_empty_skeleton_changes_nothing() {
    let doc = ExcalidrawDocument::new_empty(None);
    assert_eq!(
        doc.insert_skeleton("[]".into(), 0.0, 0.0).unwrap(),
        Vec::<String>::new()
    );
    assert!(!doc.can_undo());
    assert!(doc.insert_skeleton("not json".into(), 0.0, 0.0).is_err());
}

#[test]
fn paste_converts_skeleton_clipboard_data() {
    // `App.clipboard.ts`: `data.programmaticAPI` holds skeletons
    let doc = ExcalidrawDocument::new_empty(Some(Arc::new(Mono)));
    doc.set_active_tool(Tool::Ellipse, false);
    let clipboard = json!({
        "type": "excalidraw/clipboard",
        "programmaticAPI": true,
        "elements": serde_json::from_str::<Value>(&skeleton()).unwrap(),
    })
    .to_string();
    let ids = doc.paste(clipboard, 500.0, 500.0).unwrap();
    assert_eq!(ids.len(), 4);
    let elements: Vec<Value> = serde_json::from_str(&doc.elements_json(false)).unwrap();
    check_converted(&elements);
    assert_eq!(doc.active_tool().tool, Tool::Selection);
    assert!(doc.undo());
    assert_eq!(doc.elements_json(false), "[]");
}
