//! The line editor, driven through the exported API the way an app's
//! pointer handling would.

use std::sync::Arc;

use excalidraw_ffi::MeasureError;
use excalidraw_ffi::{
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
