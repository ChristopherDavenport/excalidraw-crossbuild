//! Unit tests of `convertToExcalidrawElements`, ported from the non-snapshot
//! assertions of upstream's `packages/element/src/__tests__/transform.test.ts`.
//! The full outputs are pinned by the `skeleton-*` golden cases.

use serde_json::{json, Value};

use excalidraw_crossbuild_core::env::DeterministicEnv;
use excalidraw_crossbuild_core::geometry::get_binding_gap;
use excalidraw_crossbuild_core::model::{BoundElementType, Element, ElementData};
use excalidraw_crossbuild_core::skeleton::{
    convert_to_excalidraw_elements, ConvertOptions, SkeletonError,
};
use excalidraw_crossbuild_core::text::TestMeasurer;

fn convert_with(skeleton: Value, regenerate_ids: bool) -> Result<Vec<Element>, SkeletonError> {
    let mut env = DeterministicEnv::new(1);
    convert_to_excalidraw_elements(
        skeleton.as_array().unwrap(),
        ConvertOptions { regenerate_ids },
        &TestMeasurer::new(),
        &mut env,
    )
}

fn convert(skeleton: Value) -> Vec<Element> {
    convert_with(skeleton, false).unwrap()
}

fn get<'a>(elements: &'a [Element], id: &str) -> &'a Element {
    elements.iter().find(|e| e.id == id).unwrap()
}

fn label_of<'a>(elements: &'a [Element], container: &Element) -> &'a Element {
    get(elements, container.bound_text_id().unwrap())
}

fn end_point(arrow: &Element, last: bool) -> [f64; 2] {
    let points = arrow.points().unwrap();
    let p = if last {
        points[points.len() - 1]
    } else {
        points[0]
    };
    [arrow.x + p[0], arrow.y + p[1]]
}

#[test]
fn generates_ids_unless_regenerate_ids_is_false() {
    let skeleton = json!([{ "type": "rectangle", "x": 10, "y": 10, "id": "rect-1" }]);
    let data = convert_with(skeleton.clone(), true).unwrap();
    assert_eq!(data.len(), 1);
    assert_eq!(data[0].id, "id0");
    let data = convert_with(skeleton, false).unwrap();
    assert_eq!(data[0].id, "rect-1");
}

#[test]
fn frame_dimensions_given_win_over_computed_ones() {
    let elements = convert(json!([
        { "type": "rectangle", "x": 10, "y": 10, "id": "1" },
        { "type": "diamond", "x": 120, "y": 20, "id": "2" },
        { "type": "frame", "id": "f", "children": ["1", "2"], "width": 800, "height": 100 },
        { "type": "frame", "id": "g", "children": [], "x": 100, "y": 300 }
    ]));
    let f = get(&elements, "f");
    assert_eq!((f.width, f.height), (800.0, 100.0));
    assert_eq!(get(&elements, "1").frame_id.as_deref(), Some("f"));
    assert_eq!(get(&elements, "2").frame_id.as_deref(), Some("f"));
    let g = get(&elements, "g");
    assert_eq!((g.x, g.y), (100.0, 300.0));
}

#[test]
fn binds_when_ids_are_referenced_before_the_element() {
    let elements = convert(json!([
        { "type": "arrow", "id": "arrow", "x": 460, "y": 239, "end": { "id": "rect-1" } },
        { "type": "rectangle", "x": 560, "y": 139, "id": "rect-1", "width": 100, "height": 200 }
    ]));
    assert_eq!(elements.len(), 2);
    let arrow = get(&elements, "arrow");
    let binding = arrow.linear().unwrap().end_binding.as_ref().unwrap();
    assert_eq!(binding.element_id, "rect-1");
    let bound = get(&elements, "rect-1").bound_elements.clone().unwrap();
    assert_eq!(bound.len(), 1);
    assert_eq!(bound[0].id, "arrow");
    assert_eq!(bound[0].kind, BoundElementType::Arrow);
}

#[test]
fn creates_shapes_for_start_and_end_without_ids() {
    let elements = convert(json!([{
        "type": "arrow", "id": "arrow", "x": 255, "y": 239,
        "start": { "type": "rectangle" }, "end": { "type": "ellipse" }
    }]));
    assert_eq!(elements.len(), 3);
    let arrow = get(&elements, "arrow");
    let linear = arrow.linear().unwrap();
    for (binding, type_name) in [
        (&linear.start_binding, "rectangle"),
        (&linear.end_binding, "ellipse"),
    ] {
        let shape = get(&elements, &binding.as_ref().unwrap().element_id);
        assert_eq!(shape.type_name(), type_name);
        assert_eq!(shape.bound_elements.as_ref().unwrap()[0].id, "arrow");
    }
}

#[test]
fn skips_duplicate_ids() {
    let elements = convert(json!([
        { "type": "rectangle", "x": 300, "y": 100, "id": "rect-1" },
        { "type": "rectangle", "x": 100, "y": 200, "id": "rect-1" }
    ]));
    assert_eq!(elements.len(), 1);
    assert_eq!(elements[0].x, 300.0);
}

#[test]
fn keeps_custom_data() {
    let elements = convert(json!([
        { "type": "rectangle", "x": 0, "y": 0, "customData": { "createdBy": "user01" } }
    ]));
    assert_eq!(
        elements[0].to_json()["customData"],
        json!({ "createdBy": "user01" })
    );
}

#[test]
fn timestamps_are_fresh_when_regenerating_and_kept_otherwise() {
    let skeleton = json!([
        { "type": "rectangle", "x": 0, "y": 0, "id": "a", "created": 123 },
        { "type": "text", "x": 0, "y": 0, "id": "b", "text": "hi", "created": 123 }
    ]);
    // DeterministicEnv's clock is getUpdatedTimestamp() in test mode: 1
    for e in convert_with(skeleton.clone(), true).unwrap() {
        assert_eq!(e.to_json()["created"], json!(1));
    }
    for e in convert_with(skeleton, false).unwrap() {
        assert_eq!(e.to_json()["created"], json!(123));
    }
    for e in convert(json!([{ "type": "ellipse", "x": 0, "y": 0, "id": "c" }])) {
        assert_eq!(e.to_json()["created"], json!(1));
    }
}

#[test]
fn sticky_note_defaults_and_label_color() {
    let elements = convert(json!([{ "type": "stickynote", "id": "n", "x": 0, "y": 0 }]));
    let note = &elements[0];
    assert_eq!((note.width, note.height), (250.0, 250.0));
    assert!(matches!(note.data, ElementData::StickyNote { base_height } if base_height == 250.0));

    let elements = convert(json!([{
        "type": "stickynote", "id": "n", "x": 0, "y": 0,
        "label": { "text": "hi", "strokeColor": "#e03131" }
    }]));
    let note = get(&elements, "n");
    assert_eq!(note.stroke_color, "#e03131");
    assert_eq!(label_of(&elements, note).stroke_color, "#e03131");
}

#[test]
fn arrow_labels_take_and_clamp_label_position() {
    let elements = convert(json!([
        { "type": "arrow", "id": "q", "x": 100, "y": 100, "points": [[0, 0], [200, 0]],
          "label": { "text": "QUARTER", "labelPosition": 0.25 } },
        { "type": "arrow", "id": "h", "x": 100, "y": 200, "points": [[0, 0], [200, 0]],
          "label": { "text": "HALF" } },
        { "type": "arrow", "id": "lo", "x": 100, "y": 300, "label": { "text": "A", "labelPosition": -1 } },
        { "type": "arrow", "id": "hi", "x": 100, "y": 400, "label": { "text": "B", "labelPosition": 2 } }
    ]));
    let position = |id: &str| {
        label_of(&elements, get(&elements, id))
            .text()
            .unwrap()
            .label_position
            .as_option()
            .copied()
    };
    assert_eq!(position("q"), Some(0.25));
    assert_eq!(position("h"), Some(0.5));
    assert_eq!(position("lo"), Some(0.0));
    assert_eq!(position("hi"), Some(1.0));
}

#[test]
fn extends_arrow_ends_falling_short_of_their_elements() {
    let elements = convert(json!([
        { "type": "rectangle", "id": "A", "x": 0, "y": 0, "width": 100, "height": 20 },
        { "type": "rectangle", "id": "B", "x": 500, "y": 0, "width": 100, "height": 20 },
        { "type": "arrow", "id": "short", "x": 150, "y": 10, "points": [[0, 0], [250, 0]], "end": { "id": "B" } },
        { "type": "arrow", "id": "stub", "x": 180, "y": 10, "points": [[0, 0], [20, 0]], "start": { "id": "A" } },
        { "type": "arrow", "id": "too-short", "x": 200, "y": 10, "points": [[0, 0], [100, 0]], "end": { "id": "B" } }
    ]));
    let gap_b = get_binding_gap(get(&elements, "B"));
    let gap_a = get_binding_gap(get(&elements, "A"));

    let short = get(&elements, "short");
    assert_eq!(
        short
            .linear()
            .unwrap()
            .end_binding
            .as_ref()
            .unwrap()
            .element_id,
        "B"
    );
    let [x, y] = end_point(short, true);
    assert!((x - (500.0 - gap_b)).abs() < 0.01 && (y - 10.0).abs() < 0.01);

    let stub = get(&elements, "stub");
    assert_eq!(
        stub.linear()
            .unwrap()
            .start_binding
            .as_ref()
            .unwrap()
            .element_id,
        "A"
    );
    let [x, y] = end_point(stub, false);
    assert!((x - (100.0 + gap_a)).abs() < 0.01 && (y - 10.0).abs() < 0.01);

    // extended by its length (100), it doesn't reach B: unbound
    let too_short = get(&elements, "too-short");
    assert!(too_short.linear().unwrap().end_binding.is_none());
    let ids = |id: &str| -> Vec<String> {
        get(&elements, id)
            .bound_elements
            .iter()
            .flatten()
            .map(|b| b.id.clone())
            .collect()
    };
    assert_eq!(ids("A"), ["stub"]);
    assert_eq!(ids("B"), ["short"]);
}

#[test]
fn frames_take_arrows_unbound_from_their_children() {
    let elements = convert(json!([
        { "type": "rectangle", "id": "A", "x": 0, "y": 0, "width": 100, "height": 100 },
        { "type": "arrow", "id": "arrow", "x": 400, "y": 400, "points": [[0, 0], [100, 0]],
          "start": { "id": "A" } },
        { "type": "frame", "id": "frame", "children": ["A"] }
    ]));
    let arrow = get(&elements, "arrow");
    assert!(arrow.linear().unwrap().start_binding.is_none());
    assert_eq!(arrow.frame_id.as_deref(), Some("frame"));
    let frame = get(&elements, "frame");
    assert!(frame.x + frame.width >= 500.0);
}

#[test]
fn errors_on_unmapped_frame_children_and_unknown_types() {
    assert!(matches!(
        convert_with(json!([{ "type": "frame", "children": ["nope"] }]), false),
        Err(SkeletonError::FrameChildren(_))
    ));
    assert!(matches!(
        convert_with(json!([{ "type": "pentagon" }]), false),
        Err(SkeletonError::UnhandledType(_))
    ));
}

#[test]
fn every_element_gets_a_fractional_index() {
    let elements = convert(json!([
        { "type": "rectangle", "id": "r", "x": 0, "y": 0, "label": { "text": "R" } },
        { "type": "arrow", "id": "a", "x": 200, "y": 50, "start": { "type": "text", "text": "T" },
          "end": { "type": "diamond" }, "label": { "text": "L" } }
    ]));
    let indices: Vec<&str> = elements
        .iter()
        .map(|e| e.index.as_deref().unwrap())
        .collect();
    let mut sorted = indices.clone();
    sorted.sort();
    assert_eq!(indices, sorted);
    assert_eq!(elements.len(), 6);
}
