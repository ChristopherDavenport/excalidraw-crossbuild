//! The line editor, driven through the exported API the way an app's
//! pointer handling would.

use std::sync::Arc;

use excalidraw_crossbuild_ffi::MeasureError;
use excalidraw_crossbuild_ffi::{
    ExcalidrawDocument, FormFactor, PointerAction, PointerKind, PointerModifiers, TextMeasurer,
};
use serde_json::Value;

struct Mono;
impl TextMeasurer for Mono {
    fn line_width(&self, text: String, _font: String) -> Result<f64, MeasureError> {
        Ok(text.encode_utf16().count() as f64 * 10.0)
    }
}

const NONE: PointerModifiers = PointerModifiers {
    shift: false,
    ctrl_or_cmd: false,
    alt: false,
};

const SHIFT: PointerModifiers = PointerModifiers {
    shift: true,
    ctrl_or_cmd: false,
    alt: false,
};

fn el(doc: &ExcalidrawDocument, id: &str) -> Value {
    serde_json::from_str(&doc.element_json(id.into()).unwrap()).unwrap()
}

fn points(doc: &ExcalidrawDocument, id: &str) -> Vec<[f64; 2]> {
    el(doc, id)["points"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| [p[0].as_f64().unwrap(), p[1].as_f64().unwrap()])
        .collect()
}

fn click(doc: &ExcalidrawDocument, x: f64, y: f64) -> Vec<String> {
    doc.pointer_down(x, y, PointerKind::Mouse, NONE, 0.5);
    doc.pointer_up(x, y, NONE).unwrap().selection.element_ids
}

/// A line at (100, 100) through the given points, nothing selected, no
/// history.
fn line(pts: &str) -> (ExcalidrawDocument, String) {
    let doc = ExcalidrawDocument::new_empty(Some(Arc::new(Mono)));
    let id = doc
        .create_element(
            "line".into(),
            format!(r#"{{"x":100,"y":100,"points":{pts}}}"#),
            None,
        )
        .unwrap();
    click(&doc, 900.0, 900.0);
    doc.clear_history();
    (doc, id)
}

#[test]
fn a_click_on_a_line_gives_it_point_handles() {
    let (doc, id) = line("[[0,0],[100,0]]");
    assert_eq!(doc.line_editor(), None);
    assert_eq!(click(&doc, 150.0, 100.0), vec![id.clone()]);
    let editor = doc.line_editor().expect("a line editor");
    assert_eq!(editor.element_id, id);
    assert!(!editor.is_editing);
    assert!(editor.selected_points_indices.is_empty());

    // a line of two points: its ends and its midpoint, no transform handles
    let handles = doc.line_editor_handles().expect("handles");
    let ends: Vec<(f64, f64)> = handles
        .handles
        .iter()
        .filter(|h| !h.midpoint)
        .map(|h| (h.x, h.y))
        .collect();
    assert_eq!(ends, vec![(100.0, 100.0), (200.0, 100.0)]);
    assert_eq!(handles.handles.iter().filter(|h| h.midpoint).count(), 1);
    assert!(handles.handles.iter().all(|h| h.radius == 5.0));
    assert!(doc.selection_overlay(None).handles.is_empty());
    assert_eq!(
        doc.transform_handle_at(200.0, 100.0, PointerKind::Mouse),
        None
    );
}

#[test]
fn dragging_an_end_moves_the_point_as_one_undo_step() {
    let (doc, id) = line("[[0,0],[100,0]]");
    click(&doc, 150.0, 100.0);
    doc.pointer_down(200.0, 100.0, PointerKind::Mouse, NONE, 0.5);
    let action = doc.pointer_move(230.0, 140.0, NONE, 0.5).unwrap();
    assert_eq!(action, PointerAction::EditPoints);
    doc.pointer_move(250.0, 150.0, NONE, 0.5).unwrap();
    doc.pointer_up(250.0, 150.0, NONE).unwrap();
    assert_eq!(points(&doc, &id), vec![[0.0, 0.0], [150.0, 50.0]]);
    assert_eq!(doc.line_editor().unwrap().element_id, id);

    assert!(doc.undo());
    assert_eq!(points(&doc, &id), vec![[0.0, 0.0], [100.0, 0.0]]);
}

#[test]
fn hovering_a_point_reports_it() {
    let (doc, id) = line("[[0,0],[100,0]]");
    click(&doc, 150.0, 100.0);
    doc.pointer_move(201.0, 101.0, NONE, 0.5).unwrap();
    assert_eq!(doc.line_editor().unwrap().hover_point_index, Some(1));
    let handles = doc.line_editor_handles().unwrap();
    assert_eq!(handles.element_id, id);
    assert_eq!(
        (handles.highlight_x, handles.highlight_y),
        (Some(200.0), Some(100.0))
    );
    doc.pointer_move(400.0, 400.0, NONE, 0.5).unwrap();
    assert_eq!(doc.line_editor().unwrap().hover_point_index, None);
    assert_eq!(doc.line_editor_handles().unwrap().highlight_x, None);
}

#[test]
fn the_editor_selects_deletes_and_duplicates_points() {
    let (doc, id) = line("[[0,0],[100,0],[200,50]]");
    click(&doc, 150.0, 100.0);
    // three points: small point handles, no midpoints, and (on a desktop)
    // the bounding box's transform handles
    let handles = doc.line_editor_handles().unwrap().handles;
    assert_eq!(handles.len(), 3);
    assert!(handles.iter().all(|h| !h.midpoint && h.radius == 5.0));
    assert!(doc.selection_overlay(None).handles.is_empty());
    doc.set_form_factor(FormFactor::Desktop);
    assert!(!doc.selection_overlay(None).handles.is_empty());

    // a double click opens the editor
    click(&doc, 150.0, 100.0);
    click(&doc, 150.0, 100.0);
    doc.double_tap(150.0, 100.0, NONE);
    let editor = doc.line_editor().unwrap();
    assert!(editor.is_editing);
    assert!(doc.selection_overlay(None).handles.is_empty());
    let handles = doc.line_editor_handles().unwrap().handles;
    assert_eq!(handles.iter().filter(|h| !h.midpoint).count(), 3);
    assert_eq!(handles.iter().filter(|h| h.midpoint).count(), 2);
    assert!(handles.iter().all(|h| h.midpoint || h.radius == 10.0));

    // a click on a point selects it
    click(&doc, 200.0, 100.0);
    assert_eq!(doc.line_editor().unwrap().selected_points_indices, vec![1]);
    assert!(doc.line_editor_handles().unwrap().handles[1].selected);

    // Cmd+D duplicates it, delete removes the selected points
    assert_eq!(doc.duplicate_elements(None).unwrap(), Vec::<String>::new());
    assert_eq!(points(&doc, &id).len(), 4);
    assert_eq!(doc.delete_elements(None).unwrap(), Vec::<String>::new());
    assert_eq!(points(&doc, &id).len(), 3);
    assert!(doc.undo());
    assert_eq!(points(&doc, &id).len(), 4);

    // Escape closes the editor; the line stays selected
    assert!(doc.exit_line_editor());
    assert!(!doc.exit_line_editor());
    let editor = doc.line_editor().unwrap();
    assert!(!editor.is_editing);
    assert_eq!(doc.selection().element_ids, vec![id.clone()]);

    // Enter opens it again
    assert!(doc.enter_line_editor());
    assert!(doc.line_editor().unwrap().is_editing);
}

#[test]
fn deleting_every_point_deletes_the_line() {
    let (doc, id) = line("[[0,0],[100,0],[200,50]]");
    doc.select(vec![id.clone()], false);
    assert!(doc.enter_line_editor());
    // Shift+clicks add points to the selection
    click(&doc, 100.0, 100.0);
    for (x, y) in [(200.0, 100.0), (300.0, 150.0)] {
        doc.pointer_down(x, y, PointerKind::Mouse, SHIFT, 0.5);
        doc.pointer_up(x, y, SHIFT).unwrap();
    }
    assert_eq!(
        doc.line_editor().unwrap().selected_points_indices,
        vec![0, 1, 2]
    );
    assert_eq!(doc.delete_elements(None).unwrap(), vec![id.clone()]);
    assert!(el(&doc, &id)["isDeleted"].as_bool().unwrap());
    assert_eq!(doc.line_editor(), None);
}

#[test]
fn enter_does_not_open_an_editor_without_a_lone_line() {
    let (doc, _) = line("[[0,0],[100,0]]");
    assert!(!doc.enter_line_editor());
    assert!(!doc.exit_line_editor());
}

// Ported from `linearElementEditor.test.tsx` ("dragging the label along the
// arrow"), through the selection tool's pointer handling.

/// An arrow from (100, 100) to (300, 100) labeled "label" at its middle,
/// with `extra` elements (JSON objects) before or after it.
fn labeled_arrow(before: &str, after: &str) -> ExcalidrawDocument {
    let json = format!(
        r#"{{"type":"excalidraw","version":2,"elements":[{before}
        {{"id":"arrow","type":"arrow","x":100,"y":100,"width":200,"height":0,
          "points":[[0,0],[200,0]],"boundElements":[{{"type":"text","id":"label"}}]}},
        {{"id":"label","type":"text","x":175,"y":87.5,"width":50,"height":25,
          "text":"label","originalText":"label","containerId":"arrow",
          "labelPosition":0.5}}{after}]}}"#
    );
    let doc = ExcalidrawDocument::open(json.into_bytes(), Some(Arc::new(Mono))).unwrap();
    doc.clear_history();
    doc
}

fn label_position(doc: &ExcalidrawDocument) -> Option<f64> {
    el(doc, "label")["labelPosition"].as_f64()
}

/// Selects the arrow (a click near its start), then drags from `from` to
/// `to`.
fn drag_label(doc: &ExcalidrawDocument, from: [f64; 2], to: [f64; 2]) {
    assert_eq!(click(doc, 110.0, 100.0), vec!["arrow".to_string()]);
    assert_eq!(doc.line_editor().unwrap().element_id, "arrow");
    doc.pointer_down(from[0], from[1], PointerKind::Mouse, NONE, 0.5);
    doc.pointer_move((from[0] + to[0]) / 2.0, (from[1] + to[1]) / 2.0, NONE, 0.5)
        .unwrap();
    doc.pointer_move(to[0], to[1], NONE, 0.5).unwrap();
    doc.pointer_up(to[0], to[1], NONE).unwrap();
}

#[test]
fn dragging_an_arrows_label_moves_it_along_the_arrow_as_one_undo_step() {
    let doc = labeled_arrow("", "");
    let before = el(&doc, "arrow");
    assert_eq!(label_position(&doc), Some(0.5));

    // inside the label, off the midpoint knob and the arrow's path
    drag_label(&doc, [215.0, 110.0], [255.0, 110.0]);

    let pos = label_position(&doc).unwrap();
    assert!((pos - 0.7).abs() < 1e-9, "labelPosition {pos}");
    let label = el(&doc, "label");
    assert!((label["x"].as_f64().unwrap() - 215.0).abs() < 1e-9);
    assert!((label["y"].as_f64().unwrap() - 87.5).abs() < 1e-9);
    // the arrow itself didn't change, and stays selected
    assert_eq!(el(&doc, "arrow"), before);
    assert_eq!(doc.line_editor().unwrap().element_id, "arrow");
    assert!(doc
        .line_editor()
        .unwrap()
        .selected_points_indices
        .is_empty());

    assert!(doc.undo());
    assert_eq!(label_position(&doc), Some(0.5));
    // the step before is the click that selected the arrow
    assert!(doc.redo());
    assert!((label_position(&doc).unwrap() - 0.7).abs() < 1e-9);
}

#[test]
fn dragging_a_bound_arrows_label_keeps_its_bindings() {
    let doc = labeled_arrow(
        "",
        r#",{"id":"box","type":"rectangle","x":300,"y":50,"width":100,"height":100,
           "boundElements":[{"type":"arrow","id":"arrow"}]}"#,
    );
    // bind the arrow's end to the box
    let json = doc.to_json(false);
    let mut scene: Value = serde_json::from_str(&json).unwrap();
    for e in scene["elements"].as_array_mut().unwrap() {
        if e["id"] == "arrow" {
            e["endBinding"] = serde_json::json!({
                "elementId": "box", "fixedPoint": [0.0, 0.5], "mode": "orbit"
            });
        }
    }
    let doc =
        ExcalidrawDocument::open(scene.to_string().into_bytes(), Some(Arc::new(Mono))).unwrap();
    doc.clear_history();
    let before = el(&doc, "arrow");
    assert!(!before["endBinding"].is_null());

    drag_label(&doc, [215.0, 110.0], [175.0, 110.0]);

    let pos = label_position(&doc).unwrap();
    assert!(pos < 0.5, "labelPosition {pos}");
    let after = el(&doc, "arrow");
    assert_eq!(after["points"], before["points"]);
    assert_eq!(after["startBinding"], before["startBinding"]);
    assert_eq!(after["endBinding"], before["endBinding"]);
    assert_eq!(after["version"], before["version"]);
}

#[test]
fn a_label_covered_by_an_element_above_the_arrow_is_not_grabbed() {
    // covers the label and the midpoint knob, not the arrow's start
    let doc = labeled_arrow(
        "",
        r##",{"id":"cover","type":"rectangle","x":160,"y":80,"width":80,"height":50,
           "backgroundColor":"#ff0000","fillStyle":"solid"}"##,
    );
    drag_label(&doc, [215.0, 110.0], [255.0, 110.0]);
    assert_eq!(label_position(&doc), Some(0.5));
}

#[test]
fn a_label_covered_by_an_element_below_the_arrow_is_grabbed() {
    let doc = labeled_arrow(
        r##"{"id":"cover","type":"rectangle","x":160,"y":80,"width":80,"height":50,
           "backgroundColor":"#ff0000","fillStyle":"solid"},"##,
        "",
    );
    drag_label(&doc, [215.0, 110.0], [255.0, 110.0]);
    let pos = label_position(&doc).unwrap();
    assert!((pos - 0.7).abs() < 1e-9, "labelPosition {pos}");
}

// The focus point handles of a bound arrow (`arrows/focus.ts`, wired as
// `App.selectionTool.ts` and `App.tsx` do).

/// An arrow from box "a" (0, 0, 100, 100) to box "b" (300, 0, 100, 100),
/// both ends bound in orbit aiming at the boxes' centers, the arrow
/// selected, no history.
fn arrow_between_boxes() -> ExcalidrawDocument {
    let json = r#"{"type":"excalidraw","version":2,"elements":[
        {"id":"a","type":"rectangle","x":0,"y":0,"width":100,"height":100,
         "boundElements":[{"type":"arrow","id":"arrow"}]},
        {"id":"b","type":"rectangle","x":300,"y":0,"width":100,"height":100,
         "boundElements":[{"type":"arrow","id":"arrow"}]},
        {"id":"arrow","type":"arrow","x":105,"y":50,"width":190,"height":0,
         "points":[[0,0],[190,0]],
         "startBinding":{"elementId":"a","fixedPoint":[0.5,0.5],"mode":"orbit"},
         "endBinding":{"elementId":"b","fixedPoint":[0.5,0.5],"mode":"orbit"}}]}"#;
    let doc = ExcalidrawDocument::open(json.as_bytes().to_vec(), Some(Arc::new(Mono))).unwrap();
    assert_eq!(click(&doc, 150.0, 50.0), vec!["arrow".to_string()]);
    doc.clear_history();
    doc
}

fn drag(doc: &ExcalidrawDocument, from: [f64; 2], to: [f64; 2]) {
    doc.pointer_down(from[0], from[1], PointerKind::Mouse, NONE, 0.5);
    doc.pointer_move((from[0] + to[0]) / 2.0, (from[1] + to[1]) / 2.0, NONE, 0.5)
        .unwrap();
    doc.pointer_move(to[0], to[1], NONE, 0.5).unwrap();
    doc.pointer_up(to[0], to[1], NONE).unwrap();
}

/// Within 0.02 (`normalizeFixedPoint` nudges a fixed point of 0.5 to
/// 0.5001, and the focus point with it).
fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 0.02
}

fn fixed_point(arrow: &Value, binding: &str) -> [f64; 2] {
    let p = &arrow[binding]["fixedPoint"];
    [p[0].as_f64().unwrap(), p[1].as_f64().unwrap()]
}

#[test]
fn a_selected_bound_arrow_shows_its_focus_points() {
    let doc = arrow_between_boxes();
    let focus = doc.selection_overlay(None).focus_points;
    assert_eq!(focus.len(), 2, "{focus:?}");
    assert!(
        near(focus[0].x, 50.0) && near(focus[0].y, 50.0),
        "{focus:?}"
    );
    assert!(
        near(focus[1].x, 350.0) && near(focus[1].y, 50.0),
        "{focus:?}"
    );
    let start = points(&doc, "arrow")[0];
    let arrow = el(&doc, "arrow");
    let x = arrow["x"].as_f64().unwrap();
    assert_eq!(focus[0].arrow_x, x + start[0]);
    assert!(focus.iter().all(|f| !f.hovered && f.radius > 0.0));

    // hovering one highlights it
    doc.pointer_move(350.0, 52.0, NONE, 0.5).unwrap();
    let focus = doc.selection_overlay(None).focus_points;
    assert!(!focus[0].hovered);
    assert!(focus[1].hovered && focus[1].highlighted);
}

#[test]
fn dragging_a_focus_point_moves_where_the_end_aims_as_one_undo_step() {
    let doc = arrow_between_boxes();
    let before = el(&doc, "arrow");
    let end_before = *points(&doc, "arrow").last().unwrap();

    drag(&doc, [350.0, 50.0], [350.0, 80.0]);

    let after = el(&doc, "arrow");
    let [fx, fy] = fixed_point(&after, "endBinding");
    assert!(near(fx, 0.5) && near(fy, 0.8), "{fx} {fy}");
    assert_eq!(after["endBinding"]["elementId"], "b");
    assert_eq!(after["startBinding"], before["startBinding"]);
    let end_after = *points(&doc, "arrow").last().unwrap();
    assert_ne!(end_after, end_before);
    // the arrow stays selected, its focus point where it was dropped
    assert_eq!(doc.line_editor().unwrap().element_id, "arrow");
    let focus = doc.selection_overlay(None).focus_points;
    assert!(focus.iter().any(|f| near(f.x, 350.0) && near(f.y, 80.0)));

    assert!(doc.undo());
    assert_eq!(el(&doc, "arrow")["endBinding"], before["endBinding"]);
    // undo re-fits the bound end to its binding's gap (the file put it
    // 5px off the box, the orbit gap is less)
    let end_undone = *points(&doc, "arrow").last().unwrap();
    assert!((end_undone[0] - end_before[0]).abs() < 5.0 && end_undone[1] == end_before[1]);
    assert!(!doc.can_undo());
}

#[test]
fn dragging_a_focus_point_off_every_shape_unbinds_that_end() {
    let doc = arrow_between_boxes();
    drag(&doc, [50.0, 50.0], [150.0, 250.0]);

    let after = el(&doc, "arrow");
    assert!(after["startBinding"].is_null(), "{after}");
    assert_eq!(after["endBinding"]["elementId"], "b");
    let a = el(&doc, "a");
    assert!(!a["boundElements"]
        .as_array()
        .is_some_and(|b| b.iter().any(|b| b["id"] == "arrow")));
    // the start went where the focus point was dropped
    let start = points(&doc, "arrow")[0];
    let x = after["x"].as_f64().unwrap() + start[0];
    let y = after["y"].as_f64().unwrap() + start[1];
    assert!(near(x, 150.0) && near(y, 250.0), "{x} {y}");
}
