//! The selection and the selection tool, driven through the exported API
//! the way an app's touch handling would.

use std::sync::Arc;

use excalidraw_crossbuild_ffi::MeasureError;
use excalidraw_crossbuild_ffi::{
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
        format!(r##"{{"x":{x},"y":{y},"width":100,"height":100,"backgroundColor":"#ffc9c9","fillStyle":"solid"}}"##), None,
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
    let outcome = doc.double_tap(50.0, 50.0, NONE);
    assert_eq!(outcome.entered_group, Some(group.clone()));
    assert_eq!(outcome.edit_text, None);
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

const ALT: PointerModifiers = PointerModifiers {
    shift: false,
    ctrl_or_cmd: false,
    alt: true,
};
const CTRL: PointerModifiers = PointerModifiers {
    shift: false,
    ctrl_or_cmd: true,
    alt: false,
};

fn text(doc: &ExcalidrawDocument, x: f64, y: f64, s: &str) -> String {
    doc.create_element(
        "text".into(),
        format!(r#"{{"x":{x},"y":{y},"text":"{s}"}}"#),
        None,
    )
    .unwrap()
}

/// (text_id, container_id, x, y) of a double tap's text target.
fn edit_target(
    doc: &ExcalidrawDocument,
    x: f64,
    y: f64,
    modifiers: PointerModifiers,
) -> (Option<String>, Option<String>, f64, f64) {
    let outcome = doc.double_tap(x, y, modifiers);
    assert_eq!(outcome.entered_group, None);
    assert_eq!(outcome.embeddable, None);
    let t = outcome.edit_text.expect("opens the text editor");
    (t.text_id, t.container_id, t.x, t.y)
}

#[test]
fn double_tap_on_an_empty_spot_starts_a_free_text_there() {
    let (doc, _, _) = two_squares();
    let (text_id, container_id, x, y) = edit_target(&doc, 500.0, 500.0, NONE);
    assert_eq!((text_id, container_id), (None, None));
    // the first line (20px × 1.25) centers on the point
    assert_eq!((x, y), (500.0, 487.5));
    // nothing is created or selected until the app commits text
    assert_eq!(doc.element_ids().len(), 2);
}

#[test]
fn double_tap_in_a_filled_rectangle_labels_it_at_its_center() {
    let (doc, a, _) = two_squares();
    let (text_id, container_id, x, y) = edit_target(&doc, 10.0, 10.0, NONE);
    assert_eq!((text_id, container_id), (None, Some(a)));
    assert_eq!((x, y), (50.0, 50.0));
    // Ctrl/Cmd skips the container: a free text at the point
    let (text_id, container_id, x, _) = edit_target(&doc, 10.0, 10.0, CTRL);
    assert_eq!((text_id, container_id, x), (None, None, 10.0));
}

#[test]
fn double_tap_in_a_labelled_rectangle_edits_its_label() {
    let (doc, a, _) = two_squares();
    let label = text(&doc, 400.0, 400.0, "hi");
    assert!(doc.bind_text(a.clone(), label.clone()));
    doc.clear_selection();
    let (text_id, container_id, ..) = edit_target(&doc, 10.0, 10.0, NONE);
    assert_eq!((text_id, container_id), (Some(label), None));
}

#[test]
fn double_tap_on_a_text_edits_it() {
    let (doc, _, _) = two_squares();
    let t = text(&doc, 400.0, 400.0, "hello");
    doc.clear_selection();
    let (text_id, container_id, ..) = edit_target(&doc, 410.0, 410.0, NONE);
    assert_eq!((text_id, container_id), (Some(t.clone()), None));
    // and so does one anywhere while that text is the selection
    doc.select(vec![t.clone()], false);
    let (text_id, ..) = edit_target(&doc, 700.0, 700.0, NONE);
    assert_eq!(text_id, Some(t));
}

#[test]
fn double_tap_anywhere_with_a_lone_selected_container_edits_its_label() {
    let doc = ExcalidrawDocument::new_empty(Some(Arc::new(Mono)));
    let r = doc
        .create_element(
            "rectangle".into(),
            r#"{"x":0,"y":0,"width":100,"height":100}"#.into(),
            None,
        )
        .unwrap();
    let label = text(&doc, 400.0, 400.0, "hi");
    assert!(doc.bind_text(r.clone(), label.clone()));
    doc.select(vec![r], false);
    let (text_id, container_id, ..) = edit_target(&doc, 700.0, 700.0, NONE);
    assert_eq!((text_id, container_id), (Some(label), None));
}

#[test]
fn double_tap_with_alt_does_nothing() {
    let (doc, a, _) = two_squares();
    doc.select(vec![a], false);
    assert_eq!(doc.double_tap(10.0, 10.0, ALT), Default::default());
    assert_eq!(doc.double_tap(500.0, 500.0, ALT), Default::default());
}

/// Alt-drags from (x, y) by (dx, dy) in three moves, Alt held throughout
/// unless `release_alt`, which lets go of it after the first move.
fn alt_drag(doc: &ExcalidrawDocument, x: f64, y: f64, dx: f64, dy: f64, release_alt: bool) {
    doc.pointer_down(x, y, PointerKind::Mouse, ALT, 0.5);
    for (i, t) in [0.25, 0.5, 1.0].into_iter().enumerate() {
        let m = if release_alt && i > 0 { NONE } else { ALT };
        assert_eq!(
            doc.pointer_move(x + dx * t, y + dy * t, m, 0.5).unwrap(),
            PointerAction::Drag
        );
    }
    doc.pointer_up(x + dx, y + dy, NONE).unwrap();
}

fn new_ids(doc: &ExcalidrawDocument, before: &[String]) -> Vec<String> {
    doc.element_ids()
        .into_iter()
        .filter(|id| !before.contains(id))
        .collect()
}

#[test]
fn alt_drag_duplicates_the_selection_in_one_undo_step() {
    let (doc, a, b) = two_squares();
    tap(&doc, 50.0, 50.0, NONE);
    doc.clear_history();
    let before = doc.element_ids();
    alt_drag(&doc, 50.0, 50.0, 100.0, 120.0, false);

    let copies = new_ids(&doc, &before);
    assert_eq!(copies.len(), 1);
    let copy = &copies[0];
    // the original stays, the copy moved by the drag
    assert_eq!(
        (el(&doc, &a)["x"].as_f64(), el(&doc, &a)["y"].as_f64()),
        (Some(0.0), Some(0.0))
    );
    assert_eq!(
        (el(&doc, copy)["x"].as_f64(), el(&doc, copy)["y"].as_f64()),
        (Some(100.0), Some(120.0))
    );
    assert_eq!(el(&doc, &b)["x"].as_f64(), Some(200.0));
    // right above the original
    assert_eq!(doc.element_ids(), vec![a.clone(), copy.clone(), b.clone()]);
    assert!(el(&doc, &a)["index"].as_str() < el(&doc, copy)["index"].as_str());
    assert!(el(&doc, copy)["index"].as_str() < el(&doc, &b)["index"].as_str());
    assert_eq!(doc.selection().element_ids, vec![copy.clone()]);

    assert!(doc.undo());
    assert!(el(&doc, copy)["isDeleted"].as_bool().unwrap());
    assert_eq!(el(&doc, &a)["x"].as_f64(), Some(0.0));
    assert_eq!(doc.selection().element_ids, vec![a.clone()]);
    assert!(!doc.undo());
}

#[test]
fn releasing_alt_mid_drag_keeps_dragging_the_copy() {
    let (doc, a, _) = two_squares();
    tap(&doc, 50.0, 50.0, NONE);
    let before = doc.element_ids();
    alt_drag(&doc, 50.0, 50.0, 100.0, 0.0, true);
    let copies = new_ids(&doc, &before);
    assert_eq!(copies.len(), 1);
    assert_eq!(el(&doc, &a)["x"].as_f64(), Some(0.0));
    assert_eq!(el(&doc, &copies[0])["x"].as_f64(), Some(100.0));
}

/// A labelled rectangle (`box`) with an arrow from it to an ellipse, all
/// selected; returns the ids and the rectangle's center.
fn labelled_box_with_arrow(doc: &ExcalidrawDocument) -> (Vec<String>, [f64; 2]) {
    let skeleton = serde_json::json!([
        {
            "id": "box", "type": "rectangle", "x": 0, "y": 0, "width": 200, "height": 100,
            "backgroundColor": "#ffc9c9", "fillStyle": "solid",
            "label": { "text": "Hello" }
        },
        {
            "type": "arrow", "x": 210, "y": 50, "width": 200,
            "start": { "id": "box" },
            "end": { "type": "ellipse" }
        }
    ]);
    let ids = doc
        .insert_skeleton(skeleton.to_string(), 300.0, 300.0)
        .unwrap();
    let elements: Vec<Value> = serde_json::from_str(&doc.elements_json(false)).unwrap();
    let rect = elements
        .iter()
        .find(|e| {
            e["type"] == "rectangle"
                && e["boundElements"]
                    .as_array()
                    .is_some_and(|b| b.iter().any(|b| b["type"] == "text"))
        })
        .unwrap();
    let c = [
        rect["x"].as_f64().unwrap() + 20.0,
        rect["y"].as_f64().unwrap() + 20.0,
    ];
    (ids, c)
}

#[test]
fn alt_drag_copies_labels_and_arrow_bindings() {
    let doc = ExcalidrawDocument::new_empty(Some(Arc::new(Mono)));
    let (_, [x, y]) = labelled_box_with_arrow(&doc);
    let all: Vec<Value> = serde_json::from_str(&doc.elements_json(false)).unwrap();
    // select everything, then Alt-drag it by the labelled rectangle
    doc.select(
        all.iter()
            .map(|e| e["id"].as_str().unwrap().to_owned())
            .collect(),
        false,
    );
    let before = doc.element_ids();
    alt_drag(&doc, x, y, 0.0, 300.0, false);

    let copies: Vec<Value> = new_ids(&doc, &before)
        .iter()
        .map(|id| el(&doc, id))
        .collect();
    assert_eq!(copies.len(), before.len());
    let of = |t: &str| copies.iter().find(|e| e["type"] == t).unwrap();
    let (rect, label, arrow, ellipse) = (of("rectangle"), of("text"), of("arrow"), of("ellipse"));
    // the label is bound to the copy
    assert_eq!(label["containerId"], rect["id"]);
    assert!(rect["boundElements"]
        .as_array()
        .unwrap()
        .iter()
        .any(|b| b["id"] == label["id"]));
    // the arrow binds the copies
    assert_eq!(arrow["startBinding"]["elementId"], rect["id"]);
    assert_eq!(arrow["endBinding"]["elementId"], ellipse["id"]);
    assert!(ellipse["boundElements"]
        .as_array()
        .unwrap()
        .iter()
        .any(|b| b["id"] == arrow["id"]));
    // the originals stay
    for id in &before {
        let original = all.iter().find(|e| e["id"] == id.as_str()).unwrap();
        assert_eq!(el(&doc, id)["y"], original["y"]);
    }
    let mut selected = doc.selection().element_ids;
    selected.sort();
    let mut expected: Vec<String> = copies
        .iter()
        .filter(|e| e["type"] != "text")
        .map(|e| e["id"].as_str().unwrap().to_owned())
        .collect();
    expected.sort();
    assert_eq!(selected, expected);
}

/// A lasso with the lasso tool: a loop through `points`, from pointer
/// down at the first to pointer up at the last.
fn lasso(
    doc: &ExcalidrawDocument,
    points: &[[f64; 2]],
    modifiers: PointerModifiers,
) -> excalidraw_crossbuild_ffi::PointerUp {
    let [x0, y0] = points[0];
    assert_eq!(
        doc.pointer_down(x0, y0, PointerKind::Mouse, modifiers, 0.5),
        PointerAction::Lasso
    );
    assert!(doc.lasso_path().is_some());
    for &[x, y] in &points[1..] {
        assert_eq!(
            doc.pointer_move(x, y, modifiers, 0.5).unwrap(),
            PointerAction::Lasso
        );
    }
    let path = doc.lasso_path().unwrap();
    assert_eq!(path.len(), points.len());
    let [x, y] = *points.last().unwrap();
    let up = doc.pointer_up(x, y, modifiers).unwrap();
    assert_eq!(doc.lasso_path(), None);
    up
}

/// A loop around the squares at x 0 and 200 (not one at 400).
const AROUND_TWO: [[f64; 2]; 6] = [
    [-20.0, -20.0],
    [320.0, -20.0],
    [320.0, 120.0],
    [-20.0, 120.0],
    [-20.0, -10.0],
    [-20.0, -20.0],
];

#[test]
fn lasso_selects_what_it_encloses_and_the_tool_stays() {
    let (doc, a, b) = two_squares();
    let c = rect(&doc, 400.0, 0.0);
    doc.set_active_tool(excalidraw_crossbuild_ffi::Tool::Lasso, false);
    let up = lasso(&doc, &AROUND_TWO, NONE);
    let mut selected = up.selection.element_ids.clone();
    selected.sort();
    let mut expected = vec![a.clone(), b.clone()];
    expected.sort();
    assert_eq!(selected, expected);
    assert!(!selected.contains(&c));
    // the lasso tool stays active
    assert_eq!(up.active_tool.tool, excalidraw_crossbuild_ffi::Tool::Lasso);

    // without Shift, a new lasso replaces the selection
    let up = lasso(
        &doc,
        &[
            [380.0, -20.0],
            [520.0, -20.0],
            [520.0, 120.0],
            [380.0, 120.0],
            [380.0, -20.0],
        ],
        NONE,
    );
    assert_eq!(up.selection.element_ids, vec![c.clone()]);
}

#[test]
fn lasso_with_shift_keeps_the_previous_selection() {
    let (doc, a, b) = two_squares();
    let c = rect(&doc, 400.0, 0.0);
    doc.select(vec![c.clone()], false);
    doc.set_active_tool(excalidraw_crossbuild_ffi::Tool::Lasso, false);
    // picking the lasso tool clears the selection
    assert!(doc.selection().element_ids.is_empty());
    doc.select(vec![c.clone()], false);
    // the lasso starts away from the selection
    let up = lasso(&doc, &AROUND_TWO, SHIFT);
    let mut selected = up.selection.element_ids;
    selected.sort();
    let mut expected = vec![a, b, c];
    expected.sort();
    assert_eq!(selected, expected);
}

#[test]
fn lasso_around_a_lone_line_opens_its_line_editor() {
    let doc = ExcalidrawDocument::new_empty(Some(Arc::new(Mono)));
    let line = doc
        .create_element(
            "line".into(),
            r#"{"x":0,"y":0,"points":[[0,0],[100,50]]}"#.into(),
            None,
        )
        .unwrap();
    tap(&doc, 500.0, 500.0, NONE);
    doc.set_active_tool(excalidraw_crossbuild_ffi::Tool::Lasso, false);
    let up = lasso(
        &doc,
        &[
            [-20.0, -20.0],
            [150.0, -20.0],
            [150.0, 80.0],
            [-20.0, 80.0],
            [-20.0, -20.0],
        ],
        NONE,
    );
    assert_eq!(up.selection.element_ids, vec![line.clone()]);
    let editor = doc.line_editor().unwrap();
    assert_eq!(editor.element_id, line);
    assert!(!editor.is_editing);
}

#[test]
fn ctrl_alt_on_an_element_lassoes_from_the_selection_tool() {
    let (doc, a, b) = two_squares();
    let ctrl_alt = PointerModifiers {
        shift: false,
        ctrl_or_cmd: true,
        alt: true,
    };
    let [x0, y0] = [50.0, 50.0];
    assert_eq!(
        doc.pointer_down(x0, y0, PointerKind::Mouse, ctrl_alt, 0.5),
        PointerAction::Lasso
    );
    assert_eq!(
        doc.active_tool().tool,
        excalidraw_crossbuild_ffi::Tool::Lasso
    );
    // a loop starting on `a` cuts through it: only `b` is enclosed
    for [x, y] in [
        [150.0, -20.0],
        [320.0, -20.0],
        [320.0, 120.0],
        [150.0, 120.0],
    ] {
        doc.pointer_move(x, y, ctrl_alt, 0.5).unwrap();
    }
    let up = doc.pointer_up(150.0, 120.0, ctrl_alt).unwrap();
    // back to the selection tool
    assert_eq!(
        up.active_tool.tool,
        excalidraw_crossbuild_ffi::Tool::Selection
    );
    assert_eq!(doc.lasso_path(), None);
    assert_eq!(up.selection.element_ids, vec![b]);
    assert!(!doc.selection().element_ids.contains(&a));
}

/// Drags `id`'s square from its center (50, 50) to (50 + dx, 50 + dy).
fn drag_square(doc: &ExcalidrawDocument, dx: f64, dy: f64, m: PointerModifiers) {
    doc.pointer_down(50.0, 50.0, PointerKind::Mouse, m, 0.5);
    doc.pointer_move(50.0 + dx / 2.0, 50.0 + dy / 2.0, m, 0.5)
        .unwrap();
    doc.pointer_move(50.0 + dx, 50.0 + dy, m, 0.5).unwrap();
    doc.pointer_up(50.0 + dx, 50.0 + dy, m).unwrap();
}

fn xy(doc: &ExcalidrawDocument, id: &str) -> (f64, f64) {
    let e = el(doc, id);
    (e["x"].as_f64().unwrap(), e["y"].as_f64().unwrap())
}

#[test]
fn drags_snap_to_the_grid_unless_ctrl_and_shift_locks_an_axis() {
    let ctrl = PointerModifiers {
        shift: false,
        ctrl_or_cmd: true,
        alt: false,
    };
    // without the grid: as dragged
    let (doc, a, _) = two_squares();
    drag_square(&doc, 33.0, 47.0, NONE);
    assert_eq!(xy(&doc, &a), (33.0, 47.0));

    // with the grid (20): the selection's corner snaps
    // (`dragSelectedElements` with `getEffectiveGridSize()`)
    let (doc, a, _) = two_squares();
    doc.set_grid_mode_enabled(true);
    drag_square(&doc, 33.0, 47.0, NONE);
    assert_eq!(xy(&doc, &a), (40.0, 40.0));
    // Ctrl/Cmd skips it
    let (doc, a, _) = two_squares();
    doc.set_grid_mode_enabled(true);
    // (Ctrl on pointer down would add to the selection: select first)
    tap(&doc, 50.0, 50.0, NONE);
    doc.pointer_down(50.0, 50.0, PointerKind::Mouse, NONE, 0.5);
    doc.pointer_move(83.0, 97.0, ctrl, 0.5).unwrap();
    doc.pointer_up(83.0, 97.0, ctrl).unwrap();
    assert_eq!(xy(&doc, &a), (33.0, 47.0));

    // Shift locks the drag to its longer axis
    let (doc, a, _) = two_squares();
    drag_square(&doc, 33.0, 12.0, SHIFT);
    assert_eq!(xy(&doc, &a), (33.0, 0.0));
}

#[test]
fn resizing_snaps_to_the_grid() {
    let (doc, a, _) = two_squares();
    doc.set_grid_mode_enabled(true);
    doc.set_form_factor(FormFactor::Phone);
    tap(&doc, 50.0, 50.0, NONE);
    let se = doc
        .selection_overlay(Some(PointerKind::Touch))
        .handles
        .into_iter()
        .find(|h| h.handle == "se")
        .unwrap();
    let (cx, cy) = (se.x + se.width / 2.0, se.y + se.height / 2.0);
    doc.pointer_down(cx, cy, PointerKind::Touch, NONE, 0.5);
    doc.pointer_move(cx + 47.0, cy + 13.0, NONE, 0.5).unwrap();
    doc.pointer_up(cx + 47.0, cy + 13.0, NONE).unwrap();
    let resized = el(&doc, &a);
    // the corner lands on the grid: 100 + 47 -> 140, 100 + 13 -> 120
    let w = resized["width"].as_f64().unwrap();
    let h = resized["height"].as_f64().unwrap();
    assert_eq!((w % 20.0, h % 20.0), (0.0, 0.0), "{w} x {h}");
}

#[test]
fn drags_snap_to_other_elements_with_object_snapping() {
    use excalidraw_crossbuild_ffi::SnapLineKind;
    let ctrl = PointerModifiers {
        shift: false,
        ctrl_or_cmd: true,
        alt: false,
    };
    // `a` (0..100) dragged by (95, 3): its right edge comes 5 from `b`'s
    // left edge (200) and its top 3 below `b`'s, within the snap distance
    // (8 at zoom 1), so both align exactly
    let (doc, a, _) = two_squares();
    assert!(!doc.objects_snap_mode_enabled());
    doc.set_objects_snap_mode_enabled(true);
    assert!(doc.objects_snap_mode_enabled());
    tap(&doc, 50.0, 50.0, NONE);
    doc.pointer_down(50.0, 50.0, PointerKind::Mouse, NONE, 0.5);
    doc.pointer_move(100.0, 51.0, NONE, 0.5).unwrap();
    doc.pointer_move(145.0, 53.0, NONE, 0.5).unwrap();
    assert_eq!(xy(&doc, &a), (100.0, 0.0));
    let lines = doc.snap_lines();
    assert!(!lines.is_empty());
    assert!(lines.iter().any(|l| l.kind == SnapLineKind::Points));
    // a vertical line at x = 200 through the touching edges
    assert!(lines
        .iter()
        .any(|l| l.points.len() >= 2 && l.points.iter().all(|p| p.x == 200.0)));
    doc.pointer_up(145.0, 53.0, NONE).unwrap();
    assert!(doc.snap_lines().is_empty());
    assert_eq!(xy(&doc, &a), (100.0, 0.0));

    // Ctrl/Cmd turns it off for the move
    let (doc, a, _) = two_squares();
    doc.set_objects_snap_mode_enabled(true);
    tap(&doc, 50.0, 50.0, NONE);
    doc.pointer_down(50.0, 50.0, PointerKind::Mouse, NONE, 0.5);
    doc.pointer_move(145.0, 53.0, ctrl, 0.5).unwrap();
    assert!(doc.snap_lines().is_empty());
    doc.pointer_up(145.0, 53.0, ctrl).unwrap();
    assert_eq!(xy(&doc, &a), (95.0, 3.0));

    // with the mode off: as dragged
    let (doc, a, _) = two_squares();
    drag_square(&doc, 95.0, 3.0, NONE);
    assert_eq!(xy(&doc, &a), (95.0, 3.0));

    // turning the grid on turns object snapping off, and back
    let (doc, _, _) = two_squares();
    doc.set_objects_snap_mode_enabled(true);
    doc.set_grid_mode_enabled(true);
    assert!(!doc.objects_snap_mode_enabled());
    doc.set_objects_snap_mode_enabled(true);
    assert!(!doc.grid().enabled);
}
