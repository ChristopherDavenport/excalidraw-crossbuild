//! Port of `packages/excalidraw/tests/element/textElement.test.ts` (bound
//! text geometry) and the label-layout tests of
//! `packages/element/src/__tests__/stickyNote.test.ts`, plus checks of
//! `redrawTextBoundingBox`, `handleBindTextResize` and
//! `refreshTextDimensions` under the test measurer.

use std::f64::consts::PI;

use excalidraw_crossbuild_core::model::{font_family, FontFamily};
use excalidraw_crossbuild_core::text::element::{get_text_from_elements, is_valid_text_container};
use excalidraw_crossbuild_core::text::sticky_note::{
    get_sticky_note_layout, get_sticky_note_min_size, normalize_sticky_note_font_size,
    update_sticky_note_layout, StickyNoteLayoutOpts, DEFAULT_STICKY_NOTE_SIZE, MIN_FONT_SIZE,
    STICKY_NOTE_BODY_INSET_Y, STICKY_NOTE_FALLBACK_FONT_SIZE, STICKY_NOTE_FOOTER_HEIGHT,
    STICKY_NOTE_MAX_FONT_SIZE, STICKY_NOTE_MIN_FONT_SIZE, STICKY_NOTE_MIN_SIZE,
    STICKY_NOTE_PADDING,
};
use excalidraw_crossbuild_core::text::{
    compute_bound_text_position, compute_container_dimension_for_bound_text,
    get_bound_text_element, get_bound_text_max_height, get_bound_text_max_width,
    get_container_coords, get_container_element, handle_bind_text_resize, redraw_text_bounding_box,
    refresh_text_dimensions, TestMeasurer, TextDimensionsUpdate,
};
use excalidraw_crossbuild_core::{DeterministicEnv, Element};
use serde_json::{json, Value};

fn base(id: &str, kind: &str, x: f64, y: f64, width: f64, height: f64) -> Value {
    json!({
        "id": id, "type": kind, "x": x, "y": y, "width": width, "height": height, "angle": 0,
        "strokeColor": "#1e1e1e", "backgroundColor": "transparent", "fillStyle": "solid",
        "strokeWidth": 2, "strokeStyle": "solid", "roughness": 1, "opacity": 100, "groupIds": [],
        "frameId": null, "index": null, "roundness": null, "seed": 1, "version": 1, "versionNonce": 0,
        "isDeleted": false, "boundElements": null, "updated": 1, "link": null, "locked": false
    })
}

fn with(mut v: Value, extra: Value) -> Element {
    for (k, val) in extra.as_object().unwrap() {
        v[k] = val.clone();
    }
    if v["type"] == "arrow" {
        for (k, val) in [
            ("points", json!([[0, 0], [v["width"], v["height"]]])),
            ("startBinding", Value::Null),
            ("endBinding", Value::Null),
            ("startArrowhead", Value::Null),
            ("endArrowhead", json!("arrow")),
        ] {
            if v.get(k).is_none() {
                v[k] = val;
            }
        }
    }
    if v["type"] == "stickynote" && v.get("baseHeight").is_none() {
        v["baseHeight"] = v["height"].clone();
    }
    Element::from_json(v).unwrap()
}

fn shape(kind: &str, x: f64, y: f64, width: f64, height: f64) -> Element {
    with(base("container-id", kind, x, y, width, height), json!({}))
}

fn text(id: &str, text: &str, extra: Value) -> Element {
    let mut v = base(id, "text", 0.0, 0.0, 0.0, 0.0);
    for (k, val) in [
        ("fontSize", json!(20)),
        ("fontFamily", json!(font_family::EXCALIFONT)),
        ("text", json!(text)),
        ("textAlign", json!("center")),
        ("verticalAlign", json!("middle")),
        ("containerId", Value::Null),
        ("originalText", json!(text)),
        ("autoResize", json!(true)),
        ("lineHeight", json!(1.25)),
    ] {
        v[k] = val;
    }
    with(v, extra)
}

// ---------------------------------------------------------------------------
// textElement.test.ts
// ---------------------------------------------------------------------------

mod get_container_coords {
    use super::*;

    #[test]
    fn ellipse() {
        let el = shape("ellipse", 10.0, 20.0, 200.0, 100.0);
        #[allow(clippy::excessive_precision)]
        let expected = (44.2893218813452455, 39.64466094067262);
        assert_eq!(get_container_coords(&el), expected);
    }

    #[test]
    fn rectangle() {
        assert_eq!(
            get_container_coords(&shape("rectangle", 10.0, 20.0, 200.0, 100.0)),
            (15.0, 25.0)
        );
    }

    #[test]
    fn diamond() {
        assert_eq!(
            get_container_coords(&shape("diamond", 10.0, 20.0, 200.0, 100.0)),
            (65.0, 50.0)
        );
    }
}

mod compute_container_dimension_for_bound_text {
    use super::*;

    #[test]
    fn rectangle() {
        assert_eq!(
            compute_container_dimension_for_bound_text(150.0, "rectangle"),
            160.0
        );
    }

    #[test]
    fn ellipse() {
        assert_eq!(
            compute_container_dimension_for_bound_text(150.0, "ellipse"),
            226.0
        );
    }

    #[test]
    fn diamond() {
        assert_eq!(
            compute_container_dimension_for_bound_text(150.0, "diamond"),
            320.0
        );
    }

    #[test]
    fn arrow_and_fractions() {
        assert_eq!(
            compute_container_dimension_for_bound_text(150.2, "arrow"),
            231.0
        );
        assert_eq!(
            compute_container_dimension_for_bound_text(149.1, "rectangle"),
            160.0
        );
    }
}

mod get_bound_text_max_width {
    use super::*;

    #[test]
    fn rectangle() {
        assert_eq!(
            get_bound_text_max_width(&shape("rectangle", 0.0, 0.0, 178.0, 194.0), None),
            168.0
        );
    }

    #[test]
    fn ellipse() {
        assert_eq!(
            get_bound_text_max_width(&shape("ellipse", 0.0, 0.0, 178.0, 194.0), None),
            116.0
        );
    }

    #[test]
    fn diamond() {
        assert_eq!(
            get_bound_text_max_width(&shape("diamond", 0.0, 0.0, 178.0, 194.0), None),
            79.0
        );
    }

    #[test]
    fn arrow_and_sticky_note() {
        // max(0.7 * width, fontSize * 11)
        assert_eq!(
            get_bound_text_max_width(&shape("arrow", 0.0, 0.0, 400.0, 0.0), None),
            280.0
        );
        assert_eq!(
            get_bound_text_max_width(&shape("arrow", 0.0, 0.0, 100.0, 0.0), None),
            220.0
        );
        let t = text("t", "x", json!({"fontSize": 10}));
        assert_eq!(
            get_bound_text_max_width(&shape("arrow", 0.0, 0.0, 100.0, 0.0), Some(&t)),
            110.0
        );
        assert_eq!(
            get_bound_text_max_width(&shape("stickynote", 0.0, 0.0, 250.0, 250.0), None),
            218.0
        );
    }
}

mod get_bound_text_max_height {
    use super::*;

    fn bound_text() -> Element {
        text(
            "text-id",
            "Excalidraw is a\nvirtual \nopensource \nwhiteboard for \nsketching \nhand-drawn like\ndiagrams",
            json!({
                "x": 560.51171875, "y": 202.033203125, "width": 154, "height": 175,
                "fontFamily": 1, "containerId": "\"container-id"
            }),
        )
    }

    #[test]
    fn rectangle() {
        assert_eq!(
            get_bound_text_max_height(&shape("rectangle", 0.0, 0.0, 178.0, 194.0), &bound_text()),
            184.0
        );
    }

    #[test]
    fn ellipse() {
        assert_eq!(
            get_bound_text_max_height(&shape("ellipse", 0.0, 0.0, 178.0, 194.0), &bound_text()),
            127.0
        );
    }

    #[test]
    fn diamond() {
        assert_eq!(
            get_bound_text_max_height(&shape("diamond", 0.0, 0.0, 178.0, 194.0), &bound_text()),
            87.0
        );
    }

    #[test]
    fn arrow() {
        assert_eq!(
            get_bound_text_max_height(&shape("arrow", 0.0, 0.0, 178.0, 194.0), &bound_text()),
            194.0
        );
    }

    #[test]
    fn arrow_below_threshold() {
        let container = with(
            base("container-id", "arrow", 0.0, 0.0, 178.0, 70.0),
            json!({"boundElements": [{"type": "text", "id": "text-id"}]}),
        );
        assert_eq!(get_bound_text_max_height(&container, &bound_text()), 175.0);
    }

    #[test]
    fn sticky_note() {
        assert_eq!(
            get_bound_text_max_height(&shape("stickynote", 0.0, 0.0, 250.0, 250.0), &bound_text()),
            250.0 - STICKY_NOTE_BODY_INSET_Y
        );
        assert_eq!(
            get_bound_text_max_height(&shape("stickynote", 0.0, 0.0, 40.0, 40.0), &bound_text()),
            0.0
        );
    }
}

mod compute_bound_text_position_rotated {
    use super::*;

    fn case(text_align: &str, vertical_align: &str) -> (f64, f64) {
        let mut container = shape("rectangle", 100.0, 100.0, 200.0, 100.0);
        container.angle = PI / 2.0;
        let bound = text(
            "t",
            "hello darkness my old friend",
            json!({
                "width": 80, "height": 40, "textAlign": text_align,
                "verticalAlign": vertical_align, "containerId": container.id
            }),
        );
        compute_bound_text_position(&container, &bound, &[])
    }

    fn close((x, y): (f64, f64), ex: f64, ey: f64) {
        // toBeCloseTo(v, 1)
        assert!(
            (x - ex).abs() < 0.05 && (y - ey).abs() < 0.05,
            "({x}, {y}) vs ({ex}, {ey})"
        );
    }

    #[test]
    fn left_top() {
        close(case("left", "top"), 185.0, 75.0);
    }

    #[test]
    fn left_middle() {
        close(case("left", "middle"), 160.0, 75.0);
    }

    #[test]
    fn left_bottom() {
        close(case("left", "bottom"), 135.0, 75.0);
    }

    #[test]
    fn center_top() {
        close(case("center", "top"), 185.0, 130.0);
    }

    #[test]
    fn center_middle() {
        close(case("center", "middle"), 160.0, 130.0);
    }

    #[test]
    fn center_bottom() {
        close(case("center", "bottom"), 135.0, 130.0);
    }

    #[test]
    fn right_top() {
        close(case("right", "top"), 185.0, 185.0);
    }

    #[test]
    fn right_middle() {
        close(case("right", "middle"), 160.0, 185.0);
    }

    #[test]
    fn right_bottom() {
        close(case("right", "bottom"), 135.0, 185.0);
    }
}

// ---------------------------------------------------------------------------
// bound text layout
// ---------------------------------------------------------------------------

fn bound_pair(kind: &str, width: f64, height: f64, label: &str) -> Vec<Element> {
    let container = with(
        base("c", kind, 0.0, 0.0, width, height),
        json!({"boundElements": [{"type": "text", "id": "t"}]}),
    );
    let label = text("t", label, json!({"containerId": "c"}));
    vec![container, label]
}

#[test]
fn lookups_between_container_and_bound_text() {
    let elements = bound_pair("rectangle", 100.0, 50.0, "Hi");
    assert_eq!(
        get_bound_text_element(&elements[0], &elements).map(|e| e.id.as_str()),
        Some("t")
    );
    assert_eq!(
        get_container_element(&elements[1], &elements).map(|e| e.id.as_str()),
        Some("c")
    );
    assert!(get_container_element(&elements[0], &elements).is_none());
    assert!(is_valid_text_container(&elements[0]));
    assert!(!is_valid_text_container(&elements[1]));
    assert_eq!(get_text_from_elements(&elements, "\n\n"), "Hi");
}

#[test]
fn redraw_wraps_text_grows_container_and_centers_text() {
    let mut elements = bound_pair("rectangle", 100.0, 50.0, "Hello world");
    let mut env = DeterministicEnv::new(1);
    redraw_text_bounding_box(
        &mut elements,
        "t",
        Some("c"),
        &TestMeasurer::new(),
        &mut env,
    );

    let (c, t) = (&elements[0], &elements[1]);
    // "Hello world" (110) doesn't fit 100 - 2 * 5: two lines, 50 high, which
    // don't fit 50 - 2 * 5 either
    assert_eq!(c.height, 60.0);
    assert_eq!(c.width, 100.0);
    assert_eq!(c.version, 2);
    assert_eq!(t.text().unwrap().text, "Hello\nworld");
    assert_eq!((t.x, t.y, t.width, t.height), (25.0, 5.0, 50.0, 50.0));
    assert_eq!(t.version, 2);
}

#[test]
fn redraw_grows_container_width_for_unbreakable_text() {
    let mut elements = bound_pair("diamond", 40.0, 200.0, "😀");
    let mut env = DeterministicEnv::new(1);
    redraw_text_bounding_box(
        &mut elements,
        "t",
        Some("c"),
        &TestMeasurer::new(),
        &mut env,
    );
    // max width round(40 / 2) - 10 = 10 < 20: width becomes 2 * (20 + 10)
    assert_eq!(elements[0].width, 60.0);
    assert_eq!(elements[0].height, 200.0);
    assert_eq!(elements[0].version, 2);
}

#[test]
fn redraw_free_text_without_auto_resize_wraps_at_its_width() {
    let mut elements = vec![text(
        "t",
        "Hello world",
        json!({"width": 60, "autoResize": false, "x": 3, "y": 4, "angle": 1}),
    )];
    let mut env = DeterministicEnv::new(1);
    redraw_text_bounding_box(&mut elements, "t", None, &TestMeasurer::new(), &mut env);
    let t = &elements[0];
    assert_eq!(t.text().unwrap().text, "Hello\nworld");
    assert_eq!(
        (t.x, t.y, t.width, t.height, t.angle),
        (3.0, 4.0, 60.0, 50.0, 1.0)
    );
}

#[test]
fn redraw_arrow_label_takes_angle_zero_and_centers_on_arrow() {
    let mut elements = bound_pair("arrow", 300.0, 0.0, "Hello world");
    elements[1].x = 7.0;
    elements[1].y = 8.0;
    elements[1].angle = 0.5;
    let mut env = DeterministicEnv::new(1);
    redraw_text_bounding_box(
        &mut elements,
        "t",
        Some("c"),
        &TestMeasurer::new(),
        &mut env,
    );
    let (c, t) = (&elements[0], &elements[1]);
    // max width max(0.7 * 300, 20 * 11) = 220: no wrap; arrows don't grow
    assert_eq!(t.text().unwrap().text, "Hello world");
    assert_eq!((t.width, t.height, t.angle), (110.0, 25.0, 0.0));
    assert_eq!(c.version, 1);
    // without a labelPosition the label centers on the middle of the arrow's
    // single segment, (150, 0) (`LinearElementEditor.getBoundTextElementCenter`)
    assert_eq!((t.x, t.y), (150.0 - 110.0 / 2.0, -25.0 / 2.0));
}

#[test]
fn redraw_is_a_no_op_when_nothing_changes() {
    let mut elements = bound_pair("rectangle", 100.0, 50.0, "Hi");
    let mut env = DeterministicEnv::new(1);
    let m = TestMeasurer::new();
    redraw_text_bounding_box(&mut elements, "t", Some("c"), &m, &mut env);
    let after_first = elements.clone();
    redraw_text_bounding_box(&mut elements, "t", Some("c"), &m, &mut env);
    assert_eq!(elements, after_first);
}

#[test]
fn handle_bind_text_resize_rewraps_and_grows_container() {
    let mut elements = bound_pair("rectangle", 200.0, 50.0, "Hello world");
    let m = TestMeasurer::new();
    let mut env = DeterministicEnv::new(1);
    redraw_text_bounding_box(&mut elements, "t", Some("c"), &m, &mut env);
    assert_eq!(elements[1].text().unwrap().text, "Hello world");

    // resized from the east edge to 60 wide
    elements[0].width = 60.0;
    handle_bind_text_resize(
        &mut elements,
        "c",
        Some("e"),
        false,
        false,
        false,
        &m,
        &mut env,
    );
    let (c, t) = (&elements[0], &elements[1]);
    assert_eq!(t.text().unwrap().text, "Hello\nworld");
    assert_eq!((c.x, c.y, c.width, c.height), (0.0, 0.0, 60.0, 60.0));
    assert_eq!((t.x, t.y, t.width, t.height), (5.0, 5.0, 50.0, 50.0));
}

#[test]
fn handle_bind_text_resize_from_north_keeps_bottom_edge() {
    let mut elements = bound_pair("rectangle", 60.0, 30.0, "Hello\nworld");
    elements[1].height = 50.0;
    let m = TestMeasurer::new();
    let mut env = DeterministicEnv::new(1);
    // vertical-only handle: the text isn't re-wrapped, the container grows
    // to 60 and keeps its bottom edge
    handle_bind_text_resize(
        &mut elements,
        "c",
        Some("n"),
        false,
        false,
        false,
        &m,
        &mut env,
    );
    let c = &elements[0];
    assert_eq!((c.y, c.height), (-30.0, 60.0));
}

#[test]
fn refresh_text_dimensions_for_free_text() {
    let m = TestMeasurer::new();
    let el = text(
        "t",
        "Hi",
        json!({"x": 10, "y": 10, "width": 20, "height": 25, "textAlign": "left", "verticalAlign": "top"}),
    );
    assert_eq!(
        refresh_text_dimensions(&el, None, &[], Some("Hello"), None, &m),
        Some(TextDimensionsUpdate {
            text: "Hello".into(),
            x: 10.0,
            y: 10.0,
            width: 50.0,
            height: 25.0,
            auto_resize: None
        })
    );

    // centered text grows about its center
    let el = text(
        "t",
        "Hi",
        json!({"x": 10, "y": 10, "width": 20, "height": 25}),
    );
    let r = refresh_text_dimensions(&el, None, &[], Some("Hello"), None, &m).unwrap();
    assert_eq!((r.x, r.y, r.width), (-5.0, 10.0, 50.0));

    // past `max_width` it stops growing and wraps from then on
    let el = text(
        "t",
        "Hi",
        json!({"x": 10, "y": 10, "width": 20, "height": 25, "textAlign": "left", "verticalAlign": "top"}),
    );
    assert_eq!(
        refresh_text_dimensions(&el, None, &[], Some("Hello world"), Some(30.0), &m),
        Some(TextDimensionsUpdate {
            text: "Hel\nlo\nwor\nld".into(),
            x: 10.0,
            y: 10.0,
            width: 30.0,
            height: 100.0,
            auto_resize: Some(false)
        })
    );

    let mut deleted = el.clone();
    deleted.is_deleted = true;
    assert_eq!(
        refresh_text_dimensions(&deleted, None, &[], None, None, &m),
        None
    );
}

#[test]
fn refresh_text_dimensions_for_bound_text() {
    let m = TestMeasurer::new();
    let elements = bound_pair("rectangle", 100.0, 50.0, "Hello world");
    let r = refresh_text_dimensions(&elements[1], Some(&elements[0]), &elements, None, None, &m)
        .unwrap();
    assert_eq!(r.text, "Hello\nworld");
    assert_eq!((r.width, r.height), (50.0, 50.0));
}

// ---------------------------------------------------------------------------
// stickyNote.test.ts (label layout)
// ---------------------------------------------------------------------------

mod sticky_note {
    use super::*;

    const STICKY_FONT_SIZE: f64 = 28.0;

    /// `createStickyWithText`: a 250×250 note at (100, 100) with a centered
    /// label, laid out with `redrawTextBoundingBox`.
    fn create_sticky_with_text(original_text: &str) -> (Vec<Element>, DeterministicEnv) {
        let sticky = with(
            base(
                "s",
                "stickynote",
                100.0,
                100.0,
                DEFAULT_STICKY_NOTE_SIZE,
                DEFAULT_STICKY_NOTE_SIZE,
            ),
            json!({"baseHeight": DEFAULT_STICKY_NOTE_SIZE, "boundElements": [{"type": "text", "id": "t"}]}),
        );
        let label = text(
            "t",
            original_text,
            json!({
                "x": 225, "y": 225, "fontSize": STICKY_FONT_SIZE, "baseFontSize": STICKY_FONT_SIZE,
                "containerId": "s"
            }),
        );
        let mut elements = vec![sticky, label];
        let mut env = DeterministicEnv::new(1);
        redraw_text_bounding_box(
            &mut elements,
            "t",
            Some("s"),
            &TestMeasurer::new(),
            &mut env,
        );
        (elements, env)
    }

    fn base_height(e: &Element) -> f64 {
        match e.data {
            excalidraw_crossbuild_core::ElementData::StickyNote { base_height } => base_height,
            _ => panic!("not a sticky note"),
        }
    }

    fn layout(
        elements: &[Element],
        opts: StickyNoteLayoutOpts,
    ) -> excalidraw_crossbuild_core::text::sticky_note::StickyNoteLayout {
        get_sticky_note_layout(
            &elements[0],
            Some(&elements[1]),
            &opts,
            &TestMeasurer::new(),
        )
    }

    #[test]
    fn respects_user_font_size_below_the_minimum() {
        let (mut elements, _) = create_sticky_with_text("short");
        let font_size = STICKY_NOTE_MIN_FONT_SIZE - 1.0;
        let t = elements[1].text_mut().unwrap();
        t.font_size = font_size;
        t.base_font_size = Some(font_size);
        assert_eq!(
            layout(&elements, Default::default())
                .text
                .unwrap()
                .font_size,
            font_size
        );
    }

    #[test]
    fn normalizes_non_finite_and_out_of_range_font_ceilings() {
        assert_eq!(
            normalize_sticky_note_font_size(f64::NAN),
            STICKY_NOTE_FALLBACK_FONT_SIZE
        );
        assert_eq!(
            normalize_sticky_note_font_size(f64::INFINITY),
            STICKY_NOTE_FALLBACK_FONT_SIZE
        );
        assert_eq!(
            normalize_sticky_note_font_size(f64::NEG_INFINITY),
            STICKY_NOTE_FALLBACK_FONT_SIZE
        );
        assert_eq!(
            normalize_sticky_note_font_size(1e20),
            STICKY_NOTE_MAX_FONT_SIZE
        );
        assert_eq!(normalize_sticky_note_font_size(0.0), MIN_FONT_SIZE);
        assert_eq!(normalize_sticky_note_font_size(24.0), 24.0);
    }

    #[test]
    fn terminates_the_font_fit_for_pathological_font_ceilings() {
        let (mut elements, _) = create_sticky_with_text("some text that must wrap");
        for base_font_size in [1e20, f64::INFINITY, f64::NAN] {
            elements[1].text_mut().unwrap().base_font_size = Some(base_font_size);
            let l = layout(&elements, Default::default());
            let t = l.text.unwrap();
            assert!(t.font_size.is_finite());
            assert!(t.font_size <= STICKY_NOTE_MAX_FONT_SIZE);
            assert!(l.container.height.is_finite());
        }
    }

    #[test]
    fn downscales_font_to_fit_the_base_size_before_growing_height() {
        let seven_lines = ["abcdefghij"; 7].join("\n");
        let (elements, _) = create_sticky_with_text(&seven_lines);
        let (sticky, t) = (&elements[0], &elements[1]);
        assert_eq!(sticky.width, DEFAULT_STICKY_NOTE_SIZE);
        assert_eq!(sticky.height, DEFAULT_STICKY_NOTE_SIZE);
        assert_eq!(base_height(sticky), DEFAULT_STICKY_NOTE_SIZE);
        assert!(t.x - sticky.x >= STICKY_NOTE_PADDING);
        assert!(t.y - sticky.y >= STICKY_NOTE_PADDING);
        let td = t.text().unwrap();
        assert!(td.font_size < td.base_font_size.unwrap());
        assert!(td.font_size > STICKY_NOTE_MIN_FONT_SIZE);
        // 7 × 22 × 1.25 = 192.5 fits the 198px body, 7 × 24 × 1.25 doesn't
        assert_eq!(td.font_size, 22.0);
    }

    #[test]
    fn grows_downward_at_min_font_and_shrinks_back_when_text_is_deleted() {
        let overflowing = ["abcdefghijklmnopqrstuvwx"; 40].join("\n");
        let (mut elements, mut env) = create_sticky_with_text(&overflowing);
        assert_eq!(
            elements[1].text().unwrap().font_size,
            STICKY_NOTE_MIN_FONT_SIZE
        );
        assert!(elements[0].height > base_height(&elements[0]));
        assert_eq!(elements[0].y, 100.0);

        let t = elements[1].text_mut().unwrap();
        t.original_text = "short".into();
        t.text = "short".into();
        redraw_text_bounding_box(
            &mut elements,
            "t",
            Some("s"),
            &TestMeasurer::new(),
            &mut env,
        );

        assert_eq!(elements[0].height, base_height(&elements[0]));
        assert_eq!(elements[0].y, 100.0);
        let td = elements[1].text().unwrap();
        assert_eq!(Some(td.font_size), td.base_font_size);
    }

    #[test]
    fn measures_the_fit_through_the_given_measurer() {
        let per_char = 3.0;
        let wide = TestMeasurer::with_unit_width(10.0 * per_char);
        let (mut elements, mut env) = create_sticky_with_text("short");
        let default_width = layout(&elements, Default::default()).text.unwrap().width;
        assert_eq!(default_width, "short".len() as f64 * 10.0);

        // the pure layout
        let l =
            get_sticky_note_layout(&elements[0], Some(&elements[1]), &Default::default(), &wide);
        assert_eq!(l.text.unwrap().width, default_width * per_char);

        // ...and both ways of applying it
        update_sticky_note_layout(
            &mut elements,
            "s",
            None,
            &Default::default(),
            excalidraw_crossbuild_core::text::sticky_note::StickyBindings::Update(None),
            &wide,
            &mut env,
        );
        assert_eq!(elements[1].width, default_width * per_char);

        redraw_text_bounding_box(
            &mut elements,
            "t",
            Some("s"),
            &TestMeasurer::new(),
            &mut env,
        );
        assert_eq!(elements[1].width, default_width);

        redraw_text_bounding_box(&mut elements, "t", Some("s"), &wide, &mut env);
        assert_eq!(elements[1].width, default_width * per_char);
    }

    #[test]
    fn honors_a_lowered_ceiling_even_when_the_old_size_still_fits() {
        let (elements, _) = create_sticky_with_text("short");
        assert_eq!(elements[1].text().unwrap().font_size, STICKY_FONT_SIZE);
        let t = layout(
            &elements,
            StickyNoteLayoutOpts {
                base_font_size: Some(20.0),
                ..Default::default()
            },
        )
        .text
        .unwrap();
        assert_eq!(t.font_size, 20.0);
        assert_eq!(t.base_font_size, 20.0);
    }

    #[test]
    fn keeps_odd_and_fractional_ceilings_reachable_on_the_ceiling_anchored_grid() {
        let (elements, _) = create_sticky_with_text("short");
        let fit = |base_font_size: f64, original_text: Option<String>| {
            layout(
                &elements,
                StickyNoteLayoutOpts {
                    base_font_size: Some(base_font_size),
                    original_text,
                    ..Default::default()
                },
            )
            .text
            .unwrap()
            .font_size
        };
        assert_eq!(fit(27.0, None), 27.0);
        assert_eq!(fit(27.5, None), 27.5);

        let fitted = fit(27.0, Some(["abcdefghij"; 7].join("\n")));
        assert!(fitted < 27.0);
        assert!(fitted == STICKY_NOTE_MIN_FONT_SIZE || (27.0 - fitted) % 2.0 == 0.0);
    }

    #[test]
    fn sizes_the_minimum_note_to_fit_one_line_at_the_ceiling() {
        let excalifont = FontFamily::Id(font_family::EXCALIFONT);
        // a 25px line: the constant floor wins horizontally, the footer
        // pushes the height above it
        assert_eq!(
            get_sticky_note_min_size(20.0, &excalifont),
            (STICKY_NOTE_MIN_SIZE, 25.0 + STICKY_NOTE_BODY_INSET_Y)
        );
        // a 60px line
        assert_eq!(
            get_sticky_note_min_size(48.0, &excalifont),
            (
                60.0 + STICKY_NOTE_PADDING * 2.0,
                60.0 + STICKY_NOTE_BODY_INSET_Y
            )
        );
    }

    #[test]
    fn pushes_a_middle_aligned_label_up_only_once_centering_would_overlap_the_footer() {
        let (elements, _) = create_sticky_with_text("Tall");
        let sticky = &elements[0];
        let padded_height = sticky.height - STICKY_NOTE_PADDING * 2.0;
        let body_bottom =
            sticky.y + sticky.height - STICKY_NOTE_PADDING - STICKY_NOTE_FOOTER_HEIGHT;

        // fits centered with room to spare above the footer
        let mut short = elements[1].clone();
        short.height = 100.0;
        let (_, y) = compute_bound_text_position(sticky, &short, &elements);
        assert!(
            (y - (sticky.y + STICKY_NOTE_PADDING + (padded_height - 100.0) / 2.0)).abs() < 0.005
        );

        // centered it would run into the footer: it ends at the body's bottom
        let mut tall = elements[1].clone();
        tall.height = padded_height - STICKY_NOTE_FOOTER_HEIGHT;
        let (_, y) = compute_bound_text_position(sticky, &tall, &elements);
        assert!((y - (body_bottom - tall.height)).abs() < 0.005);
    }

    #[test]
    fn keeps_bottom_aligned_text_above_the_date_footer_when_rotated() {
        for angle in [0.0, PI / 4.0, PI / 2.0] {
            let (mut elements, mut env) = create_sticky_with_text("Last line");
            elements[0].angle = angle;
            elements[1].text_mut().unwrap().vertical_align =
                excalidraw_crossbuild_core::model::VerticalAlign::Bottom;
            redraw_text_bounding_box(
                &mut elements,
                "t",
                Some("s"),
                &TestMeasurer::new(),
                &mut env,
            );
            let (sticky, t) = (&elements[0], &elements[1]);

            // bring the label's center back into the note's local frame
            let (cx, cy) = (t.x + t.width / 2.0, t.y + t.height / 2.0);
            let (ox, oy) = (
                sticky.x + sticky.width / 2.0,
                sticky.y + sticky.height / 2.0,
            );
            let center_y = (cx - ox) * (-angle).sin() + (cy - oy) * (-angle).cos() + oy;
            let expected =
                sticky.y + sticky.height - STICKY_NOTE_PADDING - STICKY_NOTE_FOOTER_HEIGHT;
            assert!(
                (center_y + t.height / 2.0 - expected).abs() < 0.005,
                "angle {angle}"
            );
            assert_eq!(base_height(sticky), DEFAULT_STICKY_NOTE_SIZE);
            assert_eq!(sticky.height, DEFAULT_STICKY_NOTE_SIZE);
            assert_eq!(t.angle, angle);
        }
    }
}
