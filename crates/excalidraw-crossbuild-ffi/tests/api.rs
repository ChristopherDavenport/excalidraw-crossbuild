//! Drives the exported API the way a Kotlin/Swift app would.

use std::sync::Arc;

use excalidraw_crossbuild_ffi::MeasureError;
use excalidraw_crossbuild_ffi::{ExcalidrawDocument, TextMeasurer};
use serde_json::Value;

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

#[test]
fn open_png_edit_move_save_reopen() {
    let doc =
        ExcalidrawDocument::open(fixture("smiley_embedded_v2.png"), Some(Arc::new(Mono))).unwrap();
    let ids = doc.element_ids();
    assert_eq!(ids.len(), 1);
    let id = ids[0].clone();

    let before: Value = serde_json::from_str(&doc.element_json(id.clone()).unwrap()).unwrap();
    assert!(doc
        .update_element(id.clone(), r##"{"strokeColor": "#e03131"}"##.into(), None)
        .unwrap());
    // same value again: no change, no version bump
    assert!(!doc
        .update_element(id.clone(), r##"{"strokeColor": "#e03131"}"##.into(), None)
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
    let reopened = ExcalidrawDocument::open(saved.into_bytes(), Some(Arc::new(Mono))).unwrap();
    assert_eq!(reopened.element_json(id.clone()), doc.element_json(id));
}

#[test]
fn reconcile_takes_newer_remote_version() {
    let doc =
        ExcalidrawDocument::open(fixture("smiley_embedded_v2.png"), Some(Arc::new(Mono))).unwrap();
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
    assert!(ExcalidrawDocument::open(fixture("smiley.png"), Some(Arc::new(Mono))).is_err());
    assert!(
        ExcalidrawDocument::open(b"{\"type\":\"other\"}".to_vec(), Some(Arc::new(Mono))).is_err()
    );
}

#[test]
fn create_group_reorder_copy_paste_delete() {
    use excalidraw_crossbuild_ffi::ZOrder;
    let doc = ExcalidrawDocument::new_empty(Some(Arc::new(Mono)));
    let a = doc
        .create_element(
            "rectangle".into(),
            r#"{"x":0,"y":0,"width":100,"height":50}"#.into(),
            None,
        )
        .unwrap();
    let b = doc
        .create_element(
            "ellipse".into(),
            r#"{"x":200,"y":0,"width":80,"height":80}"#.into(),
            None,
        )
        .unwrap();
    assert_eq!(doc.element_ids(), vec![a.clone(), b.clone()]);

    let group = doc
        .group(Some(vec![a.clone(), b.clone()]))
        .unwrap()
        .expect("grouped");
    let a_json: Value = serde_json::from_str(&doc.element_json(a.clone()).unwrap()).unwrap();
    assert_eq!(a_json["groupIds"], serde_json::json!([group]));

    doc.ungroup(Some(vec![a.clone()])).unwrap();
    doc.reorder(Some(vec![a.clone()]), ZOrder::BringToFront)
        .unwrap();
    assert_eq!(doc.element_ids(), vec![b.clone(), a.clone()]);

    let clip = doc.copy(Some(vec![a.clone()]));
    let pasted = doc.paste(clip, 500.0, 500.0).unwrap();
    assert_eq!(pasted.len(), 1);
    assert_ne!(pasted[0], a);

    let deleted = doc.delete_elements(Some(vec![b.clone()])).unwrap();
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
    use excalidraw_crossbuild_ffi::{ArrowBindMode, ArrowEnd, TransformModifiers};
    let doc = ExcalidrawDocument::new_empty(Some(Arc::new(Mono)));
    let rect = doc
        .create_element(
            "rectangle".into(),
            r#"{"x":0,"y":0,"width":100,"height":60}"#.into(),
            None,
        )
        .unwrap();
    let text = doc
        .create_element("text".into(), r#"{"x":0,"y":0,"text":"hi"}"#.into(), None)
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
            Some(vec![rect.clone()]),
            "changeStrokeColor".into(),
            r##"{"color":"#e03131"}"##.into(),
        )
        .unwrap();
    assert!(
        changed.contains(&rect) && changed.contains(&text),
        "{changed:?}"
    );

    // Resize gesture from the south-east handle.
    doc.begin_transform(Some(vec![rect.clone()]));
    let h = el(&doc, &rect)["height"].as_f64().unwrap();
    doc.update_transform("se".into(), 300.0, h, TransformModifiers::default())
        .unwrap();
    doc.end_transform().unwrap();
    assert_eq!(el(&doc, &rect)["width"].as_f64().unwrap(), 300.0);

    // Arrow bound to the rectangle follows it when the rectangle moves.
    let arrow = doc
        .create_element(
            "arrow".into(),
            r#"{"x":400,"y":200,"points":[[0,0],[-50,-100]]}"#.into(),
            None,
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

fn element(doc: &ExcalidrawDocument, id: &str) -> Value {
    serde_json::from_str(&doc.element_json(id.into()).unwrap()).unwrap()
}

#[test]
fn dropping_into_a_frame_and_out_again() {
    let doc = ExcalidrawDocument::new_empty(Some(Arc::new(Mono)));
    let frame = doc
        .create_element(
            "frame".into(),
            r#"{"x":0,"y":0,"width":400,"height":300}"#.into(),
            None,
        )
        .unwrap();
    let rect = doc
        .create_element(
            "rectangle".into(),
            r#"{"x":500,"y":50,"width":50,"height":50}"#.into(),
            None,
        )
        .unwrap();
    assert!(element(&doc, &rect)["frameId"].is_null());

    doc.move_elements(vec![rect.clone()], -400.0, 0.0);
    let target = doc.drop_elements(vec![rect.clone()], 125.0, 75.0).unwrap();
    assert_eq!(target.as_deref(), Some(frame.as_str()));
    assert_eq!(
        element(&doc, &rect)["frameId"],
        Value::String(frame.clone())
    );

    doc.move_elements(vec![rect.clone()], 600.0, 0.0);
    assert_eq!(
        doc.drop_elements(vec![rect.clone()], 725.0, 75.0).unwrap(),
        None
    );
    assert!(element(&doc, &rect)["frameId"].is_null());
}

#[test]
fn a_new_frame_adopts_the_elements_inside_it() {
    let doc = ExcalidrawDocument::new_empty(Some(Arc::new(Mono)));
    let rect = |x: f64| {
        doc.create_element(
            "rectangle".into(),
            format!(r#"{{"x":{x},"y":50,"width":50,"height":50}}"#),
            None,
        )
        .unwrap()
    };
    let (inside, across, outside) = (rect(50.0), rect(375.0), rect(500.0));
    let frame = doc
        .create_element(
            "frame".into(),
            r#"{"x":0,"y":0,"width":400,"height":300}"#.into(),
            None,
        )
        .unwrap();
    let frame_id = Value::String(frame.clone());
    assert_eq!(element(&doc, &inside)["frameId"], frame_id);
    // only elements wholly inside join (`getElementsInNewFrame`)
    assert!(element(&doc, &across)["frameId"].is_null());
    assert!(element(&doc, &outside)["frameId"].is_null());
    assert_eq!(doc.selection().element_ids, vec![frame.clone()]);
    // children come before their frame in the order
    let ids = doc.element_ids();
    let pos = |id: &str| ids.iter().position(|i| i == id).unwrap();
    assert!(pos(&inside) < pos(&frame));
    // one undo step: the frame goes and the rectangle leaves it
    assert!(doc.undo());
    assert!(element(&doc, &inside)["frameId"].is_null());
    assert_eq!(element(&doc, &frame)["isDeleted"], true);
}

#[test]
fn creating_then_typing_text_is_one_undo_step() {
    use excalidraw_crossbuild_ffi::UndoCapture;
    let doc = ExcalidrawDocument::new_empty(Some(Arc::new(Mono)));
    let rect = doc
        .create_element(
            "rectangle".into(),
            r#"{"x":0,"y":0,"width":200,"height":100}"#.into(),
            None,
        )
        .unwrap();

    // a free text: created empty, then typed
    let text = doc
        .create_element(
            "text".into(),
            r#"{"x":300,"y":0,"text":""}"#.into(),
            Some(UndoCapture::Eventually),
        )
        .unwrap();
    doc.set_text(text.clone(), "hello".into()).unwrap();
    assert_eq!(element(&doc, &text)["text"], "hello");
    assert!(doc.undo());
    assert!(doc
        .element_json(text.clone())
        .is_none_or(|j| { serde_json::from_str::<Value>(&j).unwrap()["isDeleted"] == true }));

    // a label: created, then bound to its container
    let label = doc
        .create_element(
            "text".into(),
            r#"{"x":0,"y":0,"text":"label"}"#.into(),
            Some(UndoCapture::Eventually),
        )
        .unwrap();
    assert!(doc.bind_text(rect.clone(), label.clone()));
    assert_eq!(
        element(&doc, &label)["containerId"],
        Value::String(rect.clone())
    );
    assert!(doc.undo());
    let gone = doc
        .element_json(label.clone())
        .is_none_or(|j| serde_json::from_str::<Value>(&j).unwrap()["isDeleted"] == true);
    assert!(gone, "undo removes the label with its binding");
    assert!(element(&doc, &rect)["boundElements"]
        .as_array()
        .is_none_or(|b| b.is_empty()));
    // the rectangle itself is still there: its own step
    assert!(element(&doc, &rect)["isDeleted"] == false);
}

#[test]
fn elbow_arrow_is_routed_on_update() {
    let doc = ExcalidrawDocument::new_empty(Some(Arc::new(Mono)));
    let arrow = doc
        .create_element(
            "arrow".into(),
            r#"{"x":0,"y":0,"elbowed":true,"points":[[0,0],[100,100]]}"#.into(),
            None,
        )
        .unwrap();
    doc.update_element(
        arrow.clone(),
        r#"{"points":[[0,0],[200,100]]}"#.into(),
        None,
    )
    .unwrap();
    let points = element(&doc, &arrow)["points"].as_array().unwrap().clone();
    assert!(
        points.len() > 2,
        "routed into orthogonal segments: {points:?}"
    );
    for w in points.windows(2) {
        let (a, b) = (&w[0], &w[1]);
        assert!(
            a[0] == b[0] || a[1] == b[1],
            "segment not orthogonal: {a:?} -> {b:?}"
        );
    }
}

#[test]
fn obsidian_markdown_round_trip_and_edit() {
    let path = format!(
        "{}/../excalidraw-crossbuild-core/tests/data/obsidian/anasberka-mainmap.md",
        env!("CARGO_MANIFEST_DIR")
    );
    let original = std::fs::read_to_string(path).unwrap();
    let doc =
        ExcalidrawDocument::open(original.clone().into_bytes(), Some(Arc::new(Mono))).unwrap();
    assert!(doc.is_obsidian());
    assert_eq!(doc.to_obsidian_markdown(None), original);

    let id = doc.element_ids()[0].clone();
    doc.move_elements(vec![id.clone()], 10.0, 0.0);
    let edited = doc.to_obsidian_markdown(None);
    assert_ne!(edited, original);
    let reopened = ExcalidrawDocument::open(edited.into_bytes(), Some(Arc::new(Mono))).unwrap();
    assert_eq!(element(&reopened, &id)["x"], element(&doc, &id)["x"]);

    let fresh = ExcalidrawDocument::new_empty(Some(Arc::new(Mono)));
    assert!(!fresh.is_obsidian());
    let md = fresh.to_obsidian_markdown(Some(true));
    assert!(md.contains("```compressed-json"));
    assert!(
        ExcalidrawDocument::open(md.into_bytes(), Some(Arc::new(Mono)))
            .unwrap()
            .is_obsidian()
    );
}

#[test]
fn bundled_fonts_measure_text_by_default() {
    let doc = ExcalidrawDocument::new_empty(None);
    let id = doc
        .create_element("text".into(), r#"{"x":0,"y":0,"text":""}"#.into(), None)
        .unwrap();
    doc.set_text(id.clone(), "Hello".into()).unwrap();
    let el = element(&doc, &id);
    let width = el["width"].as_f64().unwrap();
    // real Excalifont advances, not the 10px-per-character test metrics
    assert!(width > 0.0 && width != 50.0, "width {width}");

    // `i` is narrower than `W` in a real font
    doc.set_text(id.clone(), "iiiii".into()).unwrap();
    let narrow = element(&doc, &id)["width"].as_f64().unwrap();
    doc.set_text(id.clone(), "WWWWW".into()).unwrap();
    let wide = element(&doc, &id)["width"].as_f64().unwrap();
    assert!(narrow < wide, "{narrow} < {wide}");
}

/// A rectangle labelled "hello", then an ellipse rotated by 0.5 rad.
fn labelled_rect_and_rotated_ellipse() -> (ExcalidrawDocument, String, String, String) {
    let doc = ExcalidrawDocument::new_empty(Some(Arc::new(Mono)));
    let rect = doc
        .create_element(
            "rectangle".into(),
            r#"{"x":0,"y":0,"width":100,"height":60}"#.into(),
            None,
        )
        .unwrap();
    let text = doc
        .create_element(
            "text".into(),
            r#"{"x":0,"y":0,"text":"hello"}"#.into(),
            None,
        )
        .unwrap();
    assert!(doc.bind_text(rect.clone(), text.clone()));
    let ellipse = doc
        .create_element(
            "ellipse".into(),
            r#"{"x":200,"y":0,"width":80,"height":40}"#.into(),
            None,
        )
        .unwrap();
    assert!(doc
        .update_element(ellipse.clone(), r#"{"angle":0.5}"#.into(), None)
        .unwrap());
    (doc, rect, text, ellipse)
}

#[test]
fn display_list_items_in_paint_order() {
    use excalidraw_crossbuild_ffi::{DrawPrimitive, PathCommand, TextAnchor};
    let (doc, rect, text, ellipse) = labelled_rect_and_rotated_ellipse();
    let list = doc.display_list(false, None);
    assert_eq!(list.background_color, "#ffffff");
    let ids: Vec<&str> = list.items.iter().map(|i| i.element_id.as_str()).collect();
    assert_eq!(ids, [rect.as_str(), text.as_str(), ellipse.as_str()]);

    // the rectangle: rough paths in local coordinates, unrotated
    let r = &list.items[0];
    assert_eq!(
        (r.transform.x, r.transform.y, r.transform.angle),
        (0.0, 0.0, 0.0)
    );
    assert!(!r.primitives.is_empty());
    for p in &r.primitives {
        let DrawPrimitive::Path { commands, .. } = p else {
            panic!("expected a path, got {p:?}");
        };
        assert!(matches!(commands[0], PathCommand::MoveTo { .. }));
        assert!(commands.len() > 1);
    }

    // the label: one centered line of text
    let t = &list.items[1];
    assert!(matches!(
        &t.primitives[..],
        [DrawPrimitive::Text { text, anchor: TextAnchor::Middle, .. }] if text == "hello"
    ));

    // the ellipse: rotated about its center
    let e = &list.items[2];
    assert_eq!(e.transform.angle, 0.5);
    assert_eq!((e.transform.x, e.transform.y), (200.0, 0.0));
    assert_eq!((e.transform.cx, e.transform.cy), (40.0, 20.0));
    assert!(
        matches!(&e.primitives[0], DrawPrimitive::Path { commands, .. } if !commands.is_empty())
    );

    // dark mode filters the background
    assert_ne!(doc.display_list(true, None).background_color, "#ffffff");
}

#[test]
fn path_to_svg_formats_commands() {
    use excalidraw_crossbuild_ffi::{path_to_svg, PathCommand};
    let d = path_to_svg(vec![
        PathCommand::MoveTo { x: 0.0, y: 1.5 },
        PathCommand::LineTo { x: 10.0, y: 0.0 },
        PathCommand::CubicTo {
            x1: 1.0,
            y1: 2.0,
            x2: 3.0,
            y2: 4.0,
            x: 5.0,
            y: 6.0,
        },
        PathCommand::QuadTo {
            x1: 1.0,
            y1: 2.0,
            x: 3.0,
            y: 4.0,
        },
        PathCommand::Close,
    ]);
    assert_eq!(d, "M0 1.5 L10 0 C1 2, 3 4, 5 6 Q1 2, 3 4 Z");
}

#[test]
fn export_svg_draws_the_elements() {
    use excalidraw_crossbuild_ffi::{path_to_svg, DrawPrimitive, PathCommand};
    let (doc, rect, _, _) = labelled_rect_and_rotated_ellipse();
    let svg = doc.export_svg(None).unwrap();
    assert!(svg.starts_with("<svg"), "{}", &svg[..svg.len().min(80)]);
    assert!(svg.contains(">hello</text>"));

    // The display list replays the shapes the export draws: the rectangle's
    // path appears in the SVG, which rounds coordinates to two decimals.
    let list = doc.display_list(false, None);
    let item = list.items.iter().find(|i| i.element_id == rect).unwrap();
    let DrawPrimitive::Path { commands, .. } = &item.primitives[0] else {
        panic!("expected a path");
    };
    let r = |v: f64| (v * 100.0).round() / 100.0;
    let rounded = commands
        .iter()
        .map(|c| match *c {
            PathCommand::MoveTo { x, y } => PathCommand::MoveTo { x: r(x), y: r(y) },
            PathCommand::CubicTo {
                x1,
                y1,
                x2,
                y2,
                x,
                y,
            } => PathCommand::CubicTo {
                x1: r(x1),
                y1: r(y1),
                x2: r(x2),
                y2: r(y2),
                x: r(x),
                y: r(y),
            },
            other => panic!("unexpected {other:?}"),
        })
        .collect();
    let d = path_to_svg(rounded);
    assert!(svg.contains(&format!("d=\"{d}\"")), "{d} not in {svg}");
}

#[test]
fn export_svg_embeds_the_scene() {
    let (doc, _, _, _) = labelled_rect_and_rotated_ellipse();
    let plain = doc.export_svg(Some("{}".into())).unwrap();
    assert!(!plain.contains("payload-start"));

    let svg = doc
        .export_svg(Some(r#"{"embedScene":true,"theme":"dark"}"#.into()))
        .unwrap();
    assert!(svg.contains("<metadata>"));
    assert!(svg.contains("payload-start"));
    let reopened = ExcalidrawDocument::open(svg.into_bytes(), Some(Arc::new(Mono))).unwrap();
    assert_eq!(reopened.element_ids(), doc.element_ids());
}

#[test]
fn export_svg_rejects_invalid_config() {
    use excalidraw_crossbuild_ffi::ExcalidrawError;
    let doc = ExcalidrawDocument::new_empty(Some(Arc::new(Mono)));
    for bad in ["{", "[1]", "true"] {
        assert!(
            matches!(
                doc.export_svg(Some(bad.into())),
                Err(ExcalidrawError::InvalidJson { .. })
            ),
            "{bad}"
        );
    }
}

#[test]
fn bundled_fonts_and_licenses() {
    let fonts = excalidraw_crossbuild_ffi::bundled_fonts();
    assert!(fonts.iter().any(|f| f.family == "Excalifont"));
    assert!(fonts
        .iter()
        .all(|f| f.data.len() > 1000 && &f.data[..4] != b"wOF2"));
    // the first Excalifont face covering 'A' is the one the browser uses
    let a = fonts
        .iter()
        .find(|f| {
            f.family == "Excalifont"
                && (f.unicode_ranges.is_empty()
                    || f.unicode_ranges
                        .iter()
                        .any(|r| r.start <= 0x41 && 0x41 <= r.end))
        })
        .unwrap();
    assert_eq!(
        Some(a.name.as_str()),
        excalidraw_crossbuild_fonts::Family::Excalifont
            .face_for('A')
            .map(|f| f.file_stem())
    );
    let licenses = excalidraw_crossbuild_ffi::font_licenses();
    assert!(licenses
        .iter()
        .all(|l| l.spdx == "OFL-1.1" || l.spdx == "MIT"));
    assert!(licenses.iter().all(|l| !l.text.is_empty()));
}

/// A measurer that fails, as a Kotlin/Swift/JS callback that throws does,
/// while `failing` is set; otherwise [`Mono`]. Counts its calls.
#[derive(Default)]
struct Failing {
    failing: std::sync::atomic::AtomicBool,
    calls: std::sync::atomic::AtomicUsize,
}

impl Failing {
    fn set(&self, failing: bool) {
        self.failing
            .store(failing, std::sync::atomic::Ordering::SeqCst);
    }

    fn calls(&self) -> usize {
        self.calls.load(std::sync::atomic::Ordering::SeqCst)
    }
}

impl TextMeasurer for Failing {
    fn line_width(&self, text: String, font: String) -> Result<f64, MeasureError> {
        self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        if self.failing.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(MeasureError::Failed {
                reason: "boom".into(),
            });
        }
        Mono.line_width(text, font)
    }
}

fn is_measure_failure(e: &excalidraw_crossbuild_ffi::ExcalidrawError) -> bool {
    matches!(e, excalidraw_crossbuild_ffi::ExcalidrawError::Failed { reason } if reason.contains("text measurer failed: boom"))
}

#[test]
fn failing_measurer_fails_the_call_and_changes_nothing() {
    let m = Arc::new(Failing::default());
    m.set(true);
    let doc = ExcalidrawDocument::new_empty(Some(m.clone()));
    let rect = doc
        .create_element(
            "rectangle".into(),
            r#"{"x":0,"y":0,"width":10,"height":10}"#.into(),
            None,
        )
        .unwrap();
    let before = doc.to_json(false);
    let e = doc
        .create_element("text".into(), r#"{"x":0,"y":0,"text":"hi"}"#.into(), None)
        .unwrap_err();
    assert!(is_measure_failure(&e), "{e:?}");
    // the app was asked once: the rest of the call used the fallback
    assert_eq!(m.calls(), 1);
    assert_eq!(doc.to_json(false), before);
    assert_eq!(doc.element_ids(), vec![rect.clone()]);
    // the document still works, and undo undoes the rectangle
    doc.move_elements(vec![rect.clone()], 5.0, 0.0);
    assert_eq!(element(&doc, &rect)["x"], 5.0);
    assert!(doc.undo());
    m.set(false);
    doc.create_element("text".into(), r#"{"x":0,"y":0,"text":"hi"}"#.into(), None)
        .unwrap();
}

#[test]
fn failing_measurer_rolls_back_text_edits_and_history() {
    let m = Arc::new(Failing::default());
    let doc = ExcalidrawDocument::new_empty(Some(m.clone()));
    let rect = doc
        .create_element(
            "rectangle".into(),
            r#"{"x":0,"y":0,"width":200,"height":100}"#.into(),
            None,
        )
        .unwrap();
    let label = doc
        .create_element("text".into(), r#"{"x":0,"y":0,"text":""}"#.into(), None)
        .unwrap();
    assert!(doc.bind_text(rect.clone(), label.clone()));
    doc.set_text(label.clone(), "first".into()).unwrap();
    let before = doc.to_json(false);
    let (can_undo, can_redo) = (doc.can_undo(), doc.can_redo());
    let selection = doc.selection().element_ids;

    m.set(true);
    let e = doc
        .set_text(label.clone(), "a much longer label that wraps".into())
        .unwrap_err();
    assert!(is_measure_failure(&e), "{e:?}");
    assert_eq!(doc.to_json(false), before);
    assert_eq!((doc.can_undo(), doc.can_redo()), (can_undo, can_redo));
    assert!(doc
        .set_property(None, "changeFontSize".into(), "36".into())
        .is_err());
    assert_eq!(doc.to_json(false), before);
    // undo re-measures the label: it reports no change and keeps both stacks
    assert!(!doc.undo());
    assert_eq!(doc.to_json(false), before);
    assert_eq!((doc.can_undo(), doc.can_redo()), (can_undo, can_redo));
    assert_eq!(doc.selection().element_ids, selection);

    // a resize of the container re-wraps the label
    doc.begin_transform(Some(vec![rect.clone()]));
    let e = doc
        .update_transform("e".into(), 400.0, 50.0, Default::default())
        .unwrap_err();
    assert!(is_measure_failure(&e), "{e:?}");
    assert_eq!(doc.to_json(false), before);

    // with the measurer working again, everything goes through
    m.set(false);
    assert!(doc
        .update_transform("e".into(), 400.0, 50.0, Default::default())
        .unwrap());
    doc.end_transform().unwrap();
    doc.set_text(label.clone(), "a much longer label that wraps".into())
        .unwrap();
    // measured by the app (10px a character), not with the fallback widths
    // the failed calls cached
    let text = element(&doc, &label);
    let widest = text["text"]
        .as_str()
        .unwrap()
        .lines()
        .map(|l| l.encode_utf16().count())
        .max()
        .unwrap();
    assert_eq!(text["width"], widest as f64 * 10.0);
    assert!(doc.undo());
    assert!(doc.export_svg(None).is_ok());
}

#[test]
fn failing_measurer_fails_convert() {
    let m = Arc::new(Failing::default());
    m.set(true);
    let e = excalidraw_crossbuild_ffi::convert_to_excalidraw_elements(
        r#"[{"type":"text","x":0,"y":0,"text":"hi"}]"#.into(),
        true,
        Some(m.clone()),
    )
    .unwrap_err();
    assert!(is_measure_failure(&e), "{e:?}");
}

#[test]
fn copy_includes_labels_and_frame_children() {
    let doc = ExcalidrawDocument::new_empty(Some(Arc::new(Mono)));
    let rect = doc
        .create_element(
            "rectangle".into(),
            r#"{"x":0,"y":0,"width":200,"height":100}"#.into(),
            None,
        )
        .unwrap();
    let label = doc
        .create_element("text".into(), r#"{"x":0,"y":0,"text":""}"#.into(), None)
        .unwrap();
    assert!(doc.bind_text(rect.clone(), label.clone()));
    doc.set_text(label, "Copy me".into()).unwrap();
    let pasted = doc.paste(doc.copy(Some(vec![rect])), 600.0, 40.0).unwrap();
    assert_eq!(pasted.len(), 2, "the label is copied with its box");

    let frame = doc
        .create_element(
            "frame".into(),
            r#"{"x":0,"y":300,"width":300,"height":200}"#.into(),
            None,
        )
        .unwrap();
    let child = doc
        .create_element(
            "ellipse".into(),
            r#"{"x":50,"y":350,"width":50,"height":50}"#.into(),
            None,
        )
        .unwrap();
    doc.move_elements(vec![child.clone()], 1.0, 0.0);
    doc.drop_elements(vec![child], 75.0, 375.0).unwrap();
    let pasted = doc
        .paste(doc.copy(Some(vec![frame])), 600.0, 400.0)
        .unwrap();
    assert_eq!(pasted.len(), 2, "the frame is copied with its child");
}

#[derive(Default)]
struct Recorder(std::sync::Mutex<Vec<(bool, bool)>>);
impl excalidraw_crossbuild_ffi::HistoryListener for Recorder {
    fn on_history_changed(&self, can_undo: bool, can_redo: bool) {
        self.0.lock().unwrap().push((can_undo, can_redo));
    }
}

#[test]
fn undo_redo_edits_and_gestures() {
    use excalidraw_crossbuild_ffi::{TransformModifiers, UndoCapture};
    let doc = ExcalidrawDocument::new_empty(Some(Arc::new(Mono)));
    let recorder = Arc::new(Recorder::default());
    doc.set_history_listener(Some(recorder.clone()));
    assert!(!doc.can_undo() && !doc.can_redo());

    let a = doc
        .create_element(
            "rectangle".into(),
            r#"{"x":0,"y":0,"width":100,"height":50}"#.into(),
            None,
        )
        .unwrap();
    assert!(doc.can_undo());
    assert_eq!(recorder.0.lock().unwrap().last(), Some(&(true, false)));

    // a drag is one undo step: moves are EVENTUALLY, the drop captures them
    for _ in 0..3 {
        doc.move_elements(vec![a.clone()], 10.0, 0.0);
    }
    doc.drop_elements(vec![a.clone()], 80.0, 25.0).unwrap();
    assert_eq!(el(&doc, &a)["x"], Value::from(30));

    // so is a resize
    doc.begin_transform(Some(vec![a.clone()]));
    for x in [150.0, 160.0, 170.0] {
        doc.update_transform("e".into(), x, 25.0, TransformModifiers::default())
            .unwrap();
    }
    doc.end_transform().unwrap();
    let resized = el(&doc, &a)["width"].as_f64().unwrap();
    assert_ne!(resized, 100.0);

    doc.set_property(
        Some(vec![a.clone()]),
        "changeStrokeColor".into(),
        r##"{"color":"#e03131"}"##.into(),
    )
    .unwrap();

    assert!(doc.undo());
    assert_eq!(el(&doc, &a)["strokeColor"], Value::from("#1e1e1e"));
    assert_eq!(el(&doc, &a)["width"].as_f64(), Some(resized));
    assert!(doc.undo());
    assert_eq!(el(&doc, &a)["width"], Value::from(100));
    assert_eq!(el(&doc, &a)["x"], Value::from(30));
    assert!(doc.undo());
    assert_eq!(el(&doc, &a)["x"], Value::from(0));
    assert!(doc.undo());
    assert!(el(&doc, &a)["isDeleted"].as_bool().unwrap());
    assert!(!doc.can_undo() && doc.can_redo());
    assert!(!doc.undo());

    assert!(doc.redo());
    assert!(!el(&doc, &a)["isDeleted"].as_bool().unwrap());
    assert!(doc.redo());
    assert_eq!(el(&doc, &a)["x"], Value::from(30));

    // a new change clears the redo stack
    doc.update_element(
        a.clone(),
        r#"{"y":40}"#.into(),
        Some(UndoCapture::Immediately),
    )
    .unwrap();
    assert!(!doc.can_redo());
    assert_eq!(recorder.0.lock().unwrap().last(), Some(&(true, false)));

    doc.clear_history();
    assert!(!doc.can_undo() && !doc.can_redo());
    assert_eq!(recorder.0.lock().unwrap().last(), Some(&(false, false)));
}

#[test]
fn background_color_is_undoable_and_saved() {
    let doc = ExcalidrawDocument::new_empty(Some(Arc::new(Mono)));
    doc.set_view_background_color("#ffc9c9".into());
    let saved: Value = serde_json::from_str(&doc.to_json(false)).unwrap();
    assert_eq!(
        saved["appState"]["viewBackgroundColor"],
        Value::from("#ffc9c9")
    );
    assert!(doc.undo());
    let saved: Value = serde_json::from_str(&doc.to_json(false)).unwrap();
    assert_eq!(
        saved["appState"]["viewBackgroundColor"],
        Value::from("#ffffff")
    );
    assert!(doc.redo());
    let saved: Value = serde_json::from_str(&doc.to_json(false)).unwrap();
    assert_eq!(
        saved["appState"]["viewBackgroundColor"],
        Value::from("#ffc9c9")
    );
}

#[test]
fn remote_changes_are_not_undone() {
    let doc = ExcalidrawDocument::new_empty(Some(Arc::new(Mono)));
    let a = doc
        .create_element(
            "rectangle".into(),
            r#"{"x":0,"y":0,"width":100,"height":50}"#.into(),
            None,
        )
        .unwrap();
    doc.set_property(
        Some(vec![a.clone()]),
        "changeBackgroundColor".into(),
        r##"{"color":"#ffc9c9"}"##.into(),
    )
    .unwrap();

    // a collaborator moves it
    let mut remote = el(&doc, &a);
    remote["version"] = Value::from(remote["version"].as_i64().unwrap() + 1);
    remote["y"] = Value::from(300);
    doc.reconcile(Value::Array(vec![remote]).to_string())
        .unwrap();
    assert_eq!(el(&doc, &a)["y"], Value::from(300));

    // undo reverts our color, not their move
    assert!(doc.undo());
    let now = el(&doc, &a);
    assert_eq!(now["backgroundColor"], Value::from("transparent"));
    assert_eq!(now["y"], Value::from(300));

    // and a peer's delete makes our older entries invisible: undo skips them
    assert!(doc.redo());
    let mut remote = el(&doc, &a);
    remote["version"] = Value::from(remote["version"].as_i64().unwrap() + 1);
    remote["isDeleted"] = Value::from(true);
    doc.reconcile(Value::Array(vec![remote]).to_string())
        .unwrap();
    doc.undo();
    assert!(!doc.can_undo());
    assert!(el(&doc, &a)["isDeleted"].as_bool().unwrap());
}

#[test]
fn increments_for_sync() {
    let doc = ExcalidrawDocument::new_empty(Some(Arc::new(Mono)));
    assert_eq!(doc.take_increments(), "[]");
    doc.enable_increments(true);
    let a = doc
        .create_element(
            "rectangle".into(),
            r#"{"x":0,"y":0,"width":100,"height":50}"#.into(),
            None,
        )
        .unwrap();
    doc.move_elements(vec![a.clone()], 5.0, 0.0);
    let increments: Value = serde_json::from_str(&doc.take_increments()).unwrap();
    let types: Vec<&str> = increments
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["type"].as_str().unwrap())
        .collect();
    assert_eq!(types, ["durable", "ephemeral"]);
    let durable = &increments[0];
    assert_eq!(durable["change"]["elements"][&a]["x"], Value::from(0));
    assert!(durable["delta"]["elements"]["added"][&a].is_object());
    assert_eq!(increments[1]["change"]["elements"][&a]["x"], Value::from(5));
    assert_eq!(doc.take_increments(), "[]");
}
