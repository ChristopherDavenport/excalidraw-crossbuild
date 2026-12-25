//! Drawing with the editor's tools, driven through the exported API the
//! way an app's touch and mouse handling would.

use std::sync::Arc;

use excalidraw_crossbuild_ffi::MeasureError;
use excalidraw_crossbuild_ffi::{
    ExcalidrawDocument, FormFactor, PointerAction, PointerKind, PointerModifiers, TextMeasurer,
    Tool,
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

fn doc() -> ExcalidrawDocument {
    ExcalidrawDocument::new_empty(Some(Arc::new(Mono)))
}

fn elements(doc: &ExcalidrawDocument) -> Vec<Value> {
    serde_json::from_str::<Value>(&doc.elements_json(false))
        .unwrap()
        .as_array()
        .unwrap()
        .clone()
}

fn el(doc: &ExcalidrawDocument, id: &str) -> Value {
    serde_json::from_str(&doc.element_json(id.into()).unwrap()).unwrap()
}

fn points(element: &Value) -> Vec<[f64; 2]> {
    element["points"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| [p[0].as_f64().unwrap(), p[1].as_f64().unwrap()])
        .collect()
}

/// A drag from `from` through `to` with `kind`, returning the pointer up.
fn drag(
    doc: &ExcalidrawDocument,
    kind: PointerKind,
    from: (f64, f64),
    to: &[(f64, f64)],
) -> excalidraw_crossbuild_ffi::PointerUp {
    doc.pointer_down(from.0, from.1, kind, NONE, 0.5);
    for &(x, y) in to {
        doc.pointer_move(x, y, NONE, 0.5).unwrap();
    }
    let &(x, y) = to.last().unwrap_or(&from);
    doc.pointer_up(x, y, NONE).unwrap()
}

#[test]
fn drawing_a_rectangle_selects_it_and_reverts_the_tool() {
    let doc = doc();
    doc.set_active_tool(Tool::Rectangle, false);
    let action = doc.pointer_down(100.0, 100.0, PointerKind::Mouse, NONE, 0.5);
    let PointerAction::Draw {
        element_id: Some(id),
    } = action
    else {
        panic!("expected a drawing, got {action:?}");
    };
    doc.pointer_move(150.0, 120.0, NONE, 0.5).unwrap();
    doc.pointer_move(200.0, 160.0, NONE, 0.5).unwrap();
    let up = doc.pointer_up(200.0, 160.0, NONE).unwrap();
    assert_eq!(up.selection.element_ids, vec![id.clone()]);
    assert_eq!(up.active_tool.tool, Tool::Selection);
    assert_eq!(up.edit_text_in_container, None);
    let r = el(&doc, &id);
    assert_eq!(r["type"], "rectangle");
    assert_eq!(
        [&r["x"], &r["y"], &r["width"], &r["height"]],
        [100.0, 100.0, 100.0, 60.0]
    );
    // production defaults: round corners, medium stroke
    assert_eq!(r["roundness"]["type"], 3);
    assert_eq!(r["strokeWidth"], 2.0);
    assert_eq!(doc.drawing_element(), None);

    // one undo step
    assert!(doc.undo());
    assert!(elements(&doc).is_empty());
    assert!(!doc.can_undo());
}

#[test]
fn a_locked_tool_stays_and_leaves_the_drawings_unselected() {
    let doc = doc();
    doc.set_active_tool(Tool::Ellipse, true);
    for x in [0.0, 200.0] {
        let up = drag(&doc, PointerKind::Touch, (x, 0.0), &[(x + 50.0, 50.0)]);
        assert!(up.selection.element_ids.is_empty());
        assert_eq!(up.active_tool.tool, Tool::Ellipse);
        assert!(up.active_tool.locked);
    }
    assert_eq!(elements(&doc).len(), 2);
}

#[test]
fn the_current_item_style_applies_to_new_elements() {
    let doc = doc();
    doc.set_current_item(
        r##"{"currentItemStrokeColor":"#e03131","currentItemStrokeWidthKey":"bold","currentItemRoundness":"sharp"}"##
            .into(),
    )
    .unwrap();
    let style: Value = serde_json::from_str(&doc.current_item()).unwrap();
    assert_eq!(style["currentItemStrokeColor"], "#e03131");
    doc.set_active_tool(Tool::Diamond, false);
    let up = drag(&doc, PointerKind::Mouse, (0.0, 0.0), &[(40.0, 40.0)]);
    let d = el(&doc, &up.selection.element_ids[0]);
    assert_eq!(d["strokeColor"], "#e03131");
    assert_eq!(d["strokeWidth"], 4.0);
    assert_eq!(d["roundness"], Value::Null);
    // a wrongly typed value changes nothing
    assert!(doc
        .set_current_item(r#"{"currentItemOpacity":"x"}"#.into())
        .is_err());
}

#[test]
fn a_freedraw_stroke_keeps_the_tool_and_selects_nothing() {
    let doc = doc();
    doc.set_active_tool(Tool::Freedraw, false);
    let up = drag(
        &doc,
        PointerKind::Mouse,
        (10.0, 10.0),
        &[(20.0, 15.0), (20.0, 15.0), (30.0, 25.0)],
    );
    assert!(up.selection.element_ids.is_empty());
    assert_eq!(up.active_tool.tool, Tool::Freedraw);
    let els = elements(&doc);
    assert_eq!(els.len(), 1);
    assert_eq!(els[0]["type"], "freedraw");
    // the start, two moves (the repeated one is discarded) and the end
    assert_eq!(points(&els[0]).len(), 4);
    assert_eq!(els[0]["simulatePressure"], true);
    assert!(doc.can_undo());
}

#[test]
fn a_touch_tap_with_the_line_tool_draws_a_fixed_line() {
    let doc = doc();
    doc.set_active_tool(Tool::Line, false);
    let up = drag(&doc, PointerKind::Touch, (100.0, 100.0), &[]);
    assert_eq!(up.active_tool.tool, Tool::Selection);
    let line = el(&doc, &up.selection.element_ids[0]);
    assert_eq!(points(&line), vec![[0.0, 0.0], [100.0, 0.0]]);
    assert_eq!(line["x"], 50.0);

    // a narrow canvas gives a shorter line
    doc.set_viewport_size(100.0, 400.0);
    doc.set_active_tool(Tool::Arrow, false);
    let up = drag(&doc, PointerKind::Touch, (100.0, 300.0), &[]);
    let arrow = el(&doc, &up.selection.element_ids[0]);
    assert_eq!(points(&arrow)[1][0], 70.0);
}

#[test]
fn mouse_clicks_place_a_line_point_by_point() {
    let doc = doc();
    doc.set_form_factor(FormFactor::Desktop);
    doc.set_active_tool(Tool::Line, false);
    drag(&doc, PointerKind::Mouse, (0.0, 0.0), &[]);
    assert!(doc.is_placing_points());
    let id = doc.drawing_element().unwrap();
    // hovering moves the next point
    doc.pointer_move(100.0, 0.0, NONE, 0.5).unwrap();
    assert_eq!(points(&el(&doc, &id)), vec![[0.0, 0.0], [100.0, 0.0]]);
    // a click places it
    drag(&doc, PointerKind::Mouse, (100.0, 0.0), &[]);
    assert!(doc.is_placing_points());
    // past the commit zone, a new point follows the pointer
    doc.pointer_move(100.0, 100.0, NONE, 0.5).unwrap();
    assert_eq!(points(&el(&doc, &id)).len(), 3);
    // Enter: the point following the pointer goes
    let selection = doc.finalize_drawing();
    assert_eq!(selection.element_ids, vec![id.clone()]);
    assert_eq!(points(&el(&doc, &id)), vec![[0.0, 0.0], [100.0, 0.0]]);
    assert!(!doc.is_placing_points());
    assert_eq!(doc.active_tool().tool, Tool::Selection);
    // nothing to finish now
    assert_eq!(doc.finalize_drawing().element_ids, vec![id]);
}

#[test]
fn a_sticky_note_asks_for_its_label() {
    let doc = doc();
    doc.set_active_tool(Tool::StickyNote, false);
    let up = drag(&doc, PointerKind::Touch, (300.0, 300.0), &[]);
    let id = up.edit_text_in_container.expect("a note to label");
    assert_eq!(up.active_tool.tool, Tool::Selection);
    let note = el(&doc, &id);
    assert_eq!(note["type"], "stickynote");
    assert_eq!([&note["width"], &note["height"]], [250.0, 250.0]);
    assert_eq!([&note["x"], &note["y"]], [175.0, 175.0]);
}

#[test]
fn pen_mode_ignores_fingers() {
    let doc = doc();
    doc.set_active_tool(Tool::Freedraw, false);
    // the first pen stroke turns pen mode on, and later strokes vary in
    // width (the first keeps the old setting)
    assert!(!doc.pen_mode());
    drag(&doc, PointerKind::Pen, (0.0, 0.0), &[(10.0, 10.0)]);
    assert!(doc.pen_mode());
    let first = elements(&doc)[0].clone();
    assert_eq!(first["strokeOptions"]["variability"], "constant");
    let style: Value = serde_json::from_str(&doc.current_item()).unwrap();
    assert_eq!(style["currentItemStrokeVariability"], "variable");

    // a finger draws nothing
    drag(&doc, PointerKind::Touch, (50.0, 50.0), &[(80.0, 80.0)]);
    assert_eq!(elements(&doc).len(), 1);

    doc.set_pen_mode(false);
    drag(&doc, PointerKind::Touch, (50.0, 50.0), &[(80.0, 80.0)]);
    assert_eq!(elements(&doc).len(), 2);
}

#[test]
fn a_second_finger_discards_a_short_stroke() {
    let doc = doc();
    doc.set_active_tool(Tool::Freedraw, false);
    doc.pointer_down(0.0, 0.0, PointerKind::Touch, NONE, 0.5);
    doc.pointer_move(5.0, 5.0, NONE, 0.5).unwrap();
    // a second finger lands: the short stroke was a spike
    doc.pointer_down(100.0, 100.0, PointerKind::Touch, NONE, 0.5);
    assert!(elements(&doc).is_empty());
    assert_eq!(doc.drawing_element(), None);
    // the stroke never reaches the history
    assert!(!doc.can_undo());
}

#[test]
fn a_line_with_only_its_start_is_deleted_and_unselected() {
    let doc = doc();
    doc.set_form_factor(FormFactor::Desktop);
    doc.set_active_tool(Tool::Line, false);
    drag(&doc, PointerKind::Mouse, (0.0, 0.0), &[]);
    let id = doc.drawing_element().unwrap();
    assert_eq!(doc.selection().element_ids, vec![id.clone()]);
    // Escape before a second point is placed
    let selection = doc.finalize_drawing();
    assert!(selection.element_ids.is_empty());
    assert_eq!(el(&doc, &id)["isDeleted"], true);
    assert_eq!(doc.active_tool().tool, Tool::Selection);
}

#[test]
fn a_hover_past_the_commit_zone_is_undone_with_the_next_point() {
    let doc = doc();
    doc.set_form_factor(FormFactor::Desktop);
    doc.set_active_tool(Tool::Line, false);
    drag(&doc, PointerKind::Mouse, (0.0, 0.0), &[]);
    let id = doc.drawing_element().unwrap();
    doc.pointer_move(100.0, 0.0, NONE, 0.5).unwrap();
    drag(&doc, PointerKind::Mouse, (100.0, 0.0), &[]);
    // the scene is captured before the next point is added
    doc.pointer_move(100.0, 100.0, NONE, 0.5).unwrap();
    assert_eq!(points(&el(&doc, &id)).len(), 3);
    assert!(doc.can_undo());
}

#[test]
fn a_cancelled_pointer_ends_the_drawing_and_keeps_the_tool() {
    let doc = doc();
    doc.set_active_tool(Tool::Rectangle, false);
    doc.pointer_down(0.0, 0.0, PointerKind::Touch, NONE, 0.5);
    doc.pointer_move(60.0, 40.0, NONE, 0.5).unwrap();
    doc.pointer_cancel(60.0, 40.0).unwrap();
    assert_eq!(elements(&doc).len(), 1);
    assert_eq!(doc.drawing_element(), None);
    assert_eq!(doc.active_tool().tool, Tool::Rectangle);
}

#[test]
fn an_arrow_dragged_from_one_rectangle_into_another_binds_both_ends() {
    let doc = doc();
    doc.set_active_tool(Tool::Rectangle, true);
    let a = drag(&doc, PointerKind::Mouse, (100.0, 100.0), &[(200.0, 200.0)]);
    let b = drag(&doc, PointerKind::Mouse, (400.0, 100.0), &[(500.0, 200.0)]);
    assert!(a.selection.element_ids.is_empty() && b.selection.element_ids.is_empty());
    let ids: Vec<String> = elements(&doc)
        .iter()
        .map(|e| e["id"].as_str().unwrap().to_owned())
        .collect();
    let (a, b) = (&ids[0], &ids[1]);

    assert!(doc.binding_preference());
    doc.set_active_tool(Tool::Arrow, false);
    doc.pointer_down(150.0, 150.0, PointerKind::Mouse, NONE, 0.5);
    assert_eq!(doc.suggested_binding().as_deref(), Some(a.as_str()));
    doc.pointer_move(300.0, 150.0, NONE, 0.5).unwrap();
    doc.pointer_move(450.0, 150.0, NONE, 0.5).unwrap();
    assert_eq!(doc.suggested_binding().as_deref(), Some(b.as_str()));
    let up = doc.pointer_up(450.0, 150.0, NONE).unwrap();
    let arrow_id = up.selection.element_ids[0].clone();

    let arrow = el(&doc, &arrow_id);
    assert_eq!(arrow["startBinding"]["elementId"], a.as_str());
    assert_eq!(arrow["startBinding"]["mode"], "inside");
    assert_eq!(arrow["endBinding"]["elementId"], b.as_str());
    assert_eq!(arrow["endBinding"]["mode"], "inside");
    for id in [a, b] {
        assert_eq!(el(&doc, id)["boundElements"][0]["id"], arrow_id.as_str());
    }

    // with Ctrl held, the arrow binds nowhere
    let ctrl = PointerModifiers {
        ctrl_or_cmd: true,
        ..NONE
    };
    doc.set_active_tool(Tool::Arrow, false);
    doc.pointer_down(150.0, 180.0, PointerKind::Mouse, ctrl, 0.5);
    doc.pointer_move(450.0, 180.0, ctrl, 0.5).unwrap();
    let up = doc.pointer_up(450.0, 180.0, ctrl).unwrap();
    let unbound = el(&doc, &up.selection.element_ids[0]);
    assert!(unbound["startBinding"].is_null() && unbound["endBinding"].is_null());

    // and so it does with the preference off
    doc.set_binding_preference(false);
    assert!(!doc.binding_preference());
    doc.set_active_tool(Tool::Arrow, false);
    let up = drag(&doc, PointerKind::Mouse, (150.0, 120.0), &[(450.0, 120.0)]);
    let unbound = el(&doc, &up.selection.element_ids[0]);
    assert!(unbound["startBinding"].is_null() && unbound["endBinding"].is_null());
}
