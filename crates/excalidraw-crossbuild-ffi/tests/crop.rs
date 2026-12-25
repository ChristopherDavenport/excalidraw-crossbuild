//! The crop editor of images through the FFI (`start_image_cropping`,
//! crop handle drags, in-crop drags, double taps).

use excalidraw_crossbuild_ffi::{ExcalidrawDocument, ImageInsert, PointerKind, PointerModifiers};
use serde_json::Value;

const NONE: PointerModifiers = PointerModifiers {
    shift: false,
    ctrl_or_cmd: false,
    alt: false,
};

/// The header of a PNG of this size (enough for its natural size).
fn png_header(width: u32, height: u32) -> Vec<u8> {
    let mut b = vec![137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13];
    b.extend_from_slice(b"IHDR");
    b.extend_from_slice(&width.to_be_bytes());
    b.extend_from_slice(&height.to_be_bytes());
    b.extend_from_slice(&[8, 6, 0, 0, 0, 0, 0, 0, 0]);
    b
}

fn image_doc() -> (ExcalidrawDocument, String) {
    let doc = ExcalidrawDocument::new_empty(None);
    doc.set_viewport_size(1200.0, 800.0);
    let ids = doc
        .insert_images(
            vec![ImageInsert {
                mime_type: "image/png".into(),
                bytes: png_header(400, 200),
                id: None,
            }],
            300.0,
            200.0,
        )
        .unwrap();
    (doc, ids[0].clone())
}

fn element(doc: &ExcalidrawDocument, id: &str) -> Value {
    serde_json::from_str(&doc.element_json(id.into()).unwrap()).unwrap()
}

fn f(v: &Value, key: &str) -> f64 {
    v[key].as_f64().unwrap()
}

/// A point on the handle `name` of the selection.
fn handle_point(doc: &ExcalidrawDocument, near: [f64; 2], name: &str) -> [f64; 2] {
    for dx in -20..=20 {
        for dy in -20..=20 {
            let p = [near[0] + dx as f64, near[1] + dy as f64];
            if doc
                .transform_handle_at(p[0], p[1], PointerKind::Mouse)
                .as_deref()
                == Some(name)
            {
                return p;
            }
        }
    }
    panic!("no {name} handle near {near:?}");
}

fn drag(doc: &ExcalidrawDocument, from: [f64; 2], to: [f64; 2]) {
    doc.pointer_down(from[0], from[1], PointerKind::Mouse, NONE, 0.5);
    let mid = [(from[0] + to[0]) / 2.0, (from[1] + to[1]) / 2.0];
    doc.pointer_move(mid[0], mid[1], NONE, 0.5).unwrap();
    doc.pointer_move(to[0], to[1], NONE, 0.5).unwrap();
    doc.pointer_up(to[0], to[1], NONE).unwrap();
}

#[test]
fn crop_handles_crop_and_dragging_pans_the_crop() {
    let (doc, id) = image_doc();
    assert_eq!(doc.cropping_element_id(), None);
    assert!(doc.start_image_cropping(None));
    assert_eq!(doc.cropping_element_id().as_deref(), Some(id.as_str()));
    // no rotation handle while cropping
    let e = element(&doc, &id);
    let (x, y, w, h) = (f(&e, "x"), f(&e, "y"), f(&e, "width"), f(&e, "height"));
    assert!(e["crop"].is_null());

    // the se handle crops inward
    let se = handle_point(&doc, [x + w, y + h], "se");
    drag(&doc, se, [se[0] - w / 2.0, se[1] - h / 2.0]);
    let e = element(&doc, &id);
    assert!(f(&e, "width") < w, "{e}");
    assert!(f(&e, "height") < h, "{e}");
    let crop = &e["crop"];
    assert_eq!(f(crop, "x"), 0.0);
    assert_eq!(f(crop, "y"), 0.0);
    assert_eq!(f(crop, "naturalWidth"), 400.0);
    assert!(f(crop, "width") < 400.0);
    // still cropping: the handle drag didn't leave it
    assert_eq!(doc.cropping_element_id().as_deref(), Some(id.as_str()));
    assert!(!doc.is_cropping());
    // one undo step: undoing restores the uncropped image
    assert!(doc.can_undo());

    // dragging inside the cropped image pans the image: dragging left
    // shows more of its right
    let (cx, cy) = (
        f(&e, "x") + f(&e, "width") / 2.0,
        f(&e, "y") + f(&e, "height") / 2.0,
    );
    drag(&doc, [cx, cy], [cx - 40.0, cy - 30.0]);
    let moved = element(&doc, &id);
    assert_eq!(f(&moved, "x"), f(&e, "x"), "the element stays put");
    let (mx, my) = (f(&moved["crop"], "x"), f(&moved["crop"], "y"));
    assert!(mx > 0.0 && my > 0.0, "{moved}");
    // clamped to the image
    drag(&doc, [cx, cy], [cx - 4000.0, cy - 4000.0]);
    let clamped = element(&doc, &id);
    let c = &clamped["crop"];
    assert_eq!(f(c, "x"), 400.0 - f(c, "width"));
    assert_eq!(f(c, "y"), 200.0 - f(c, "height"));
    assert_eq!(doc.cropping_element_id().as_deref(), Some(id.as_str()));

    // each gesture is an undo step
    assert!(doc.undo());
    let c = &element(&doc, &id)["crop"];
    assert_eq!((f(c, "x"), f(c, "y")), (mx, my));
    assert!(doc.undo());
    let c = &element(&doc, &id)["crop"];
    assert_eq!((f(c, "x"), f(c, "y")), (0.0, 0.0));
    assert!(doc.redo());
    assert!(doc.redo());

    // a tap on empty canvas leaves the crop editor
    doc.pointer_down(10.0, 10.0, PointerKind::Mouse, NONE, 0.5);
    doc.pointer_up(10.0, 10.0, NONE).unwrap();
    assert_eq!(doc.cropping_element_id(), None);
}

#[test]
fn double_tap_starts_cropping_and_uncrops_a_side() {
    let (doc, id) = image_doc();
    let e = element(&doc, &id);
    let (x, y, w, h) = (f(&e, "x"), f(&e, "y"), f(&e, "width"), f(&e, "height"));
    let outcome = doc.double_tap(x + w / 2.0, y + h / 2.0, NONE);
    assert_eq!(outcome.cropping.as_deref(), Some(id.as_str()));
    assert_eq!(doc.cropping_element_id().as_deref(), Some(id.as_str()));

    let se = handle_point(&doc, [x + w, y + h], "se");
    drag(&doc, se, [se[0] - w / 2.0, se[1] - h / 2.0]);
    let cropped = element(&doc, &id);
    let (cw, ch) = (f(&cropped, "width"), f(&cropped, "height"));

    // a double tap on the e handle uncrops the right side
    let e_handle = handle_point(&doc, [x + cw, y + ch / 2.0], "e");
    let outcome = doc.double_tap(e_handle[0], e_handle[1], NONE);
    assert_eq!(outcome, Default::default());
    let uncropped = element(&doc, &id);
    assert!((f(&uncropped, "width") - w).abs() < 1e-6, "{uncropped}");
    assert_eq!(f(&uncropped, "height"), ch);
    assert_eq!(f(&uncropped["crop"], "width"), 400.0);
    assert_eq!(doc.cropping_element_id().as_deref(), Some(id.as_str()));

    doc.finish_image_cropping();
    assert_eq!(doc.cropping_element_id(), None);
}

#[test]
fn start_image_cropping_needs_an_image() {
    let doc = ExcalidrawDocument::new_empty(None);
    assert!(!doc.start_image_cropping(None));
    assert!(!doc.start_image_cropping(Some("nope".into())));
    assert_eq!(doc.cropping_element_id(), None);
}
