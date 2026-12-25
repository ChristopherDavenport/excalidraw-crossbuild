//! Port of the element-data test of
//! `packages/excalidraw/actions/actionProperties.test.tsx` ("should apply
//! stroke width by element type"). The other tests there check the
//! properties panel UI. `golden/cases/transform-properties*.json` cover the
//! actions against upstream output.

use excalidraw_crossbuild_core::text::TestMeasurer;
use excalidraw_crossbuild_core::transform::properties::StrokeWidthKey;
use excalidraw_crossbuild_core::transform::{change_property, Property, PropertyTarget};
use excalidraw_crossbuild_core::{DeterministicEnv, Element};
use serde_json::json;

fn element(id: &str, kind: &str, stroke_width: f64, extra: serde_json::Value) -> Element {
    let mut v = json!({
        "id": id, "type": kind, "x": 0, "y": 0, "width": 100, "height": 100, "angle": 0,
        "strokeColor": "#1e1e1e", "backgroundColor": "transparent", "fillStyle": "solid",
        "strokeWidth": stroke_width, "strokeStyle": "solid", "roughness": 1, "opacity": 100, "groupIds": [],
        "frameId": null, "index": null, "roundness": null, "seed": 1, "version": 1, "versionNonce": 0,
        "isDeleted": false, "boundElements": null, "updated": 1, "link": null, "locked": false
    });
    for (k, val) in extra.as_object().unwrap() {
        v[k] = val.clone();
    }
    Element::from_json(v).unwrap()
}

#[test]
fn should_apply_stroke_width_by_element_type() {
    let mut elements = vec![
        element("rect", "rectangle", 1.0, json!({})),
        element(
            "free",
            "freedraw",
            0.5,
            json!({ "points": [[0, 0], [100, 100]], "pressures": [], "simulatePressure": true }),
        ),
    ];
    let ids = vec!["rect".to_owned(), "free".to_owned()];
    let target = PropertyTarget {
        selected_ids: &ids,
        editing_text_id: None,
    };
    let changed = change_property(
        &mut elements,
        target,
        &Property::StrokeWidth(StrokeWidthKey::Bold),
        &TestMeasurer::new(),
        &mut DeterministicEnv::new(1),
    );
    assert_eq!(changed.len(), 2);
    // STROKE_WIDTH.bold, FREEDRAW_STROKE_WIDTH.bold
    assert_eq!(elements[0].stroke_width, 4.0);
    assert_eq!(elements[1].stroke_width, 2.0);
}
