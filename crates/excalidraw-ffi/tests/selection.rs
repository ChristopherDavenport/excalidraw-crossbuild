//! The selection and the selection tool, driven through the exported API
//! the way an app's touch handling would.

use std::sync::Arc;

use excalidraw_ffi::MeasureError;
use excalidraw_ffi::{
    ExcalidrawDocument, FormFactor, PointerAction, PointerKind, PointerModifiers,
    SelectionBorderKind, TextMeasurer,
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

fn rect(doc: &ExcalidrawDocument, x: f64, y: f64) -> String {
    doc.create_element(
        "rectangle".into(),
        format!(r##"{{"x":{x},"y":{y},"width":100,"height":100,"backgroundColor":"#ffc9c9","fillStyle":"solid"}}"##),
    )
    .unwrap()
}

fn tap(doc: &ExcalidrawDocument, x: f64, y: f64, modifiers: PointerModifiers) -> Vec<String> {
    doc.pointer_down(x, y, PointerKind::Touch, modifiers, 0.5);
    doc.pointer_up(x, y, modifiers)
        .unwrap()
        .selection
        .element_ids
}

fn el(doc: &ExcalidrawDocument, id: &str) -> Value {
    serde_json::from_str(&doc.element_json(id.into()).unwrap()).unwrap()
}

/// Two filled squares side by side, nothing selected, no history.
fn two_squares() -> (ExcalidrawDocument, String, String) {
    let doc = ExcalidrawDocument::new_empty(Some(Arc::new(Mono)));
    let a = rect(&doc, 0.0, 0.0);
    let b = rect(&doc, 200.0, 0.0);
    // a tap on the canvas clears the selection as an undo step; (a
    // `clear_selection()` would join the next one)
    tap(&doc, 500.0, 500.0, NONE);
    doc.clear_history();
    (doc, a, b)
}

#[test]
fn created_elements_are_selected() {
    let doc = ExcalidrawDocument::new_empty(Some(Arc::new(Mono)));
    let a = rect(&doc, 0.0, 0.0);
    assert_eq!(doc.selection().element_ids, vec![a.clone()]);
    let b = rect(&doc, 200.0, 0.0);
    assert_eq!(doc.selection().element_ids, vec![b]);
    // undo restores the selection with the scene
    assert!(doc.undo());
    assert_eq!(doc.selection().element_ids, vec![a]);
}

#[test]
fn tap_shift_tap_and_tap_on_canvas() {
    let (doc, a, b) = two_squares();
    assert_eq!(tap(&doc, 50.0, 50.0, NONE), vec![a.clone()]);
    assert_eq!(tap(&doc, 250.0, 50.0, NONE), vec![b.clone()]);
    assert_eq!(tap(&doc, 50.0, 50.0, SHIFT), vec![a.clone(), b.clone()]);
    // shift-tap on a selected element deselects it
    assert_eq!(tap(&doc, 250.0, 50.0, SHIFT), vec![a.clone()]);
    assert_eq!(tap(&doc, 500.0, 500.0, NONE), Vec::<String>::new());

    // each selection change is an undo step, as on the web
    assert!(doc.undo());
    assert_eq!(doc.selection().element_ids, vec![a.clone()]);
    assert!(doc.undo());
    assert_eq!(doc.selection().element_ids, vec![a, b]);
}

#[test]
fn element_at_and_bounds() {
    let (doc, a, b) = two_squares();
    assert_eq!(doc.element_at(50.0, 50.0), Some(a.clone()));
    assert_eq!(doc.element_at(150.0, 50.0), None);
    assert_eq!(doc.elements_at(250.0, 50.0, false, false), vec![b.clone()]);
    let bounds = doc.element_bounds(b.clone()).unwrap();
    assert_eq!(
        (
            bounds.x1,
            bounds.y1,
            bounds.x2,
            bounds.y2,
            bounds.cx,
            bounds.angle
        ),
        (200.0, 0.0, 300.0, 100.0, 250.0, 0.0)
    );
    assert!(doc.selection_bounds().is_none());
    doc.select_all();
    let all = doc.selection_bounds().unwrap();
    assert_eq!((all.x1, all.x2), (0.0, 300.0));
}

#[test]
fn groups_select_together_and_double_tap_enters_them() {
    let (doc, a, b) = two_squares();
    doc.select(vec![a.clone(), b.clone()], false);
    let group = doc.group(None).unwrap().expect("grouped");
    assert_eq!(doc.selection().group_ids, vec![group.clone()]);

    tap(&doc, 500.0, 500.0, NONE);
    assert_eq!(tap(&doc, 50.0, 50.0, NONE), vec![a.clone(), b.clone()]);
    assert_eq!(doc.double_tap(50.0, 50.0, NONE), Some(group.clone()));
    let sel = doc.selection();
    assert_eq!(sel.element_ids, vec![a.clone()]);
    assert_eq!(sel.editing_group_id, Some(group.clone()));
    // inside the group, a tap selects one member
    assert_eq!(tap(&doc, 250.0, 50.0, NONE), vec![b.clone()]);
    assert_eq!(doc.selection().editing_group_id, Some(group));
    // a tap outside leaves the group
    tap(&doc, 500.0, 500.0, NONE);
    assert_eq!(doc.selection().editing_group_id, None);
}

#[test]
fn dragging_moves_the_selection_in_one_undo_step() {
    let (doc, a, b) = two_squares();
    assert_eq!(
        doc.pointer_down(50.0, 50.0, PointerKind::Touch, NONE, 0.5),
        PointerAction::None
    );
    for x in [60.0, 80.0, 100.0] {
        assert_eq!(
            doc.pointer_move(x, 70.0, NONE, 0.5).unwrap(),
            PointerAction::Drag
        );
    }
    assert_eq!(
        doc.pointer_up(100.0, 70.0, NONE)
            .unwrap()
            .selection
            .element_ids,
        vec![a.clone()]
    );
    assert_eq!(
        (el(&doc, &a)["x"].as_f64(), el(&doc, &a)["y"].as_f64()),
        (Some(50.0), Some(20.0))
    );
    assert_eq!(el(&doc, &b)["x"].as_f64(), Some(200.0));

    assert!(doc.undo());
    assert_eq!(el(&doc, &a)["x"].as_f64(), Some(0.0));
    assert!(doc.selection().element_ids.is_empty());
}

#[test]
fn box_selection() {
    let (doc, a, b) = two_squares();
    doc.pointer_down(-10.0, -10.0, PointerKind::Touch, NONE, 0.5);
    let mut action = PointerAction::None;
    for (x, y) in [(50.0, 50.0), (150.0, 120.0)] {
        action = doc.pointer_move(x, y, NONE, 0.5).unwrap();
    }
    assert_eq!(action, PointerAction::BoxSelect);
    let band = doc.selection_box().expect("rubber band");
    assert_eq!(
        (band.x1, band.y1, band.x2, band.y2),
        (-10.0, -10.0, 150.0, 120.0)
    );
    assert_eq!(doc.selection().element_ids, vec![a.clone()]);
    // the box only selects what it contains
    doc.pointer_move(310.0, 120.0, NONE, 0.5).unwrap();
    assert_eq!(
        doc.pointer_up(310.0, 120.0, NONE)
            .unwrap()
            .selection
            .element_ids,
        vec![a, b]
    );
    assert!(doc.selection_box().is_none());
}

#[test]
fn touch_handles_resize_the_selection() {
    let (doc, a, _) = two_squares();
    doc.set_form_factor(FormFactor::Phone);
    tap(&doc, 50.0, 50.0, NONE);

    let overlay = doc.selection_overlay(Some(PointerKind::Touch));
    assert_eq!(overlay.borders.len(), 1);
    assert_eq!(overlay.borders[0].kind, SelectionBorderKind::Element);
    let handles: Vec<&str> = overlay.handles.iter().map(|h| h.handle.as_str()).collect();
    // phones resize from side handles rather than the borders
    for h in ["nw", "ne", "sw", "se", "rotation", "n", "s", "w", "e"] {
        assert!(handles.contains(&h), "{h} in {handles:?}");
    }
    let se = overlay.handles.iter().find(|h| h.handle == "se").unwrap();
    let (cx, cy) = (se.x + se.width / 2.0, se.y + se.height / 2.0);
    assert_eq!(
        doc.transform_handle_at(cx, cy, PointerKind::Touch),
        Some("se".into())
    );

    assert_eq!(
        doc.pointer_down(cx, cy, PointerKind::Touch, NONE, 0.5),
        PointerAction::Transform {
            handle: "se".into()
        }
    );
    doc.pointer_move(cx + 50.0, cy + 20.0, NONE, 0.5).unwrap();
    doc.pointer_up(cx + 50.0, cy + 20.0, NONE).unwrap();
    let resized = el(&doc, &a);
    assert_eq!(resized["width"].as_f64(), Some(150.0));
    assert_eq!(resized["height"].as_f64(), Some(120.0));

    assert!(doc.undo());
    assert_eq!(el(&doc, &a)["width"].as_f64(), Some(100.0));
}

#[test]
fn actions_default_to_the_selection_and_select_their_results() {
    let (doc, a, b) = two_squares();
    doc.select(vec![a.clone()], false);
    let copies = doc.duplicate_elements(None).unwrap();
    assert_eq!(copies.len(), 1);
    assert_eq!(doc.selection().element_ids, copies);

    doc.select_all();
    assert_eq!(doc.selection().element_ids.len(), 3);
    doc.set_property(
        None,
        "changeStrokeColor".into(),
        r##"{"color":"#e03131"}"##.into(),
    )
    .unwrap();
    assert_eq!(el(&doc, &b)["strokeColor"], "#e03131");

    let deleted = doc.delete_elements(None).unwrap();
    assert_eq!(deleted.len(), 3);
    assert!(doc.selection().element_ids.is_empty());
    assert!(doc.undo());
    assert_eq!(doc.selection().element_ids.len(), 3);
}

#[test]
fn paste_selects_the_pasted_elements() {
    let (doc, a, _) = two_squares();
    let clip = doc.copy(Some(vec![a]));
    let pasted = doc.paste(clip, 600.0, 600.0).unwrap();
    assert_eq!(doc.selection().element_ids, pasted);
}
