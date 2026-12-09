//! PNG export through the exported API: `exportCanvas` and
//! `embedSceneInPng`.

use std::sync::Arc;

use excalidraw_ffi::MeasureError;
use excalidraw_ffi::{ExcalidrawDocument, ExcalidrawError, TextMeasurer};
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
        "{}/../excalidraw-core/tests/data/embed/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

fn rectangle_doc() -> ExcalidrawDocument {
    let doc = ExcalidrawDocument::new_empty(Some(Arc::new(Mono)));
    doc.create_element(
        "rectangle".into(),
        r#"{"x": 100, "y": 50, "width": 200, "height": 100, "roughness": 0}"#.into(),
        None,
    )
    .unwrap();
    doc
}

#[test]
fn canvas_covers_the_content_with_padding() {
    let doc = rectangle_doc();
    let c = doc.export_canvas(None).unwrap();
    // 200×100 plus the default padding of 10 on each side
    assert_eq!((c.width, c.height), (220, 120));
    assert_eq!(c.scale, 1.0);
    // the rectangle's top-left corner lands at pixel (10, 10)
    assert_eq!(
        (
            (100.0 + c.scroll_x) * c.scale,
            (50.0 + c.scroll_y) * c.scale
        ),
        (10.0, 10.0)
    );
    assert_eq!(c.background.as_deref(), Some("#ffffff"));
    assert_eq!(c.clip, None);
    assert_eq!(c.display_list.items.len(), 1);

    let c = doc
        .export_canvas(Some(r#"{"scale": 2, "padding": 0}"#.into()))
        .unwrap();
    assert_eq!((c.width, c.height), (400, 200));
    assert_eq!(c.scale, 2.0);
    assert_eq!(
        (
            (100.0 + c.scroll_x) * c.scale,
            (50.0 + c.scroll_y) * c.scale
        ),
        (0.0, 0.0)
    );

    let c = doc
        .export_canvas(Some(r#"{"canvasBackgroundColor": false}"#.into()))
        .unwrap();
    assert_eq!(c.background, None);
    // still rendered against the scene's background
    assert_eq!(c.display_list.background_color, "#ffffff");

    doc.set_view_background_color("#ffc9c9".into());
    let c = doc.export_canvas(None).unwrap();
    assert_eq!(c.background.as_deref(), Some("#ffc9c9"));
    let dark = doc
        .export_canvas(Some(r#"{"theme": "dark"}"#.into()))
        .unwrap();
    assert_ne!(dark.background.as_deref(), Some("#ffc9c9"));
    assert_eq!(dark.background, Some(dark.display_list.background_color));

    assert!(matches!(
        doc.export_canvas(Some("[]".into())),
        Err(ExcalidrawError::InvalidJson { .. })
    ));
}

#[test]
fn embedded_png_opens_as_the_scene() {
    let doc =
        ExcalidrawDocument::open(fixture("smiley_embedded_v2.png"), Some(Arc::new(Mono))).unwrap();
    doc.set_view_background_color("#e7f5ff".into());
    // a PNG as the app would encode it: no scene of its own
    let png = fixture("smiley.png");
    let out = doc.embed_scene_in_png(png.clone()).unwrap();
    assert!(out.len() > png.len());
    assert_eq!(&out[..8], &png[..8]);

    let reopened = ExcalidrawDocument::open(out, Some(Arc::new(Mono))).unwrap();
    let parse = |s: String| -> Value { serde_json::from_str(&s).unwrap() };
    assert_eq!(
        parse(reopened.elements_json(false)),
        parse(doc.elements_json(false))
    );
    let scene = parse(reopened.to_json(false));
    assert_eq!(scene["appState"]["viewBackgroundColor"], "#e7f5ff");
}

#[test]
fn embedding_needs_a_png() {
    let doc = rectangle_doc();
    assert!(matches!(
        doc.embed_scene_in_png(b"not a png".to_vec()),
        Err(ExcalidrawError::InvalidFile { .. })
    ));
}
