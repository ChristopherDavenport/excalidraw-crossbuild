//! Port of `packages/excalidraw/tests/element/resize.test.tsx` (the tests
//! that assert element data), driven through `transform_elements` the way
//! `UI.resize` drives the app: pointer down on the handle, one pointer move
//! by `move`, with the app's resize offset and modifier handling.
//!
//! Not ported: the line/arrow/elbow-arrow, bound-arrow (`UI.createElement`
//! binds arrows through the binding strategies, which are not ported),
//! multiple-element and crop tests; `golden/cases/transform-*.json` cover
//! those code paths against upstream output.

use excalidraw_crossbuild_core::geometry::bounds::get_common_bounds_of;
use excalidraw_crossbuild_core::geometry::get_element_absolute_coords;
use excalidraw_crossbuild_core::geometry::math::point_rotate_rads;
use excalidraw_crossbuild_core::geometry::type_checks::{is_image_element, ElementsMap};
use excalidraw_crossbuild_core::text::{compute_container_dimension_for_bound_text, TestMeasurer};
use excalidraw_crossbuild_core::transform::{
    change_property, commit_text_edit, get_resize_offset_xy, resize_single_element,
    text_edit_change, transform_elements, OriginalContainerCache, Property, PropertyTarget,
    TransformHandleDirection, TransformHandleType, TransformOptions,
};
use excalidraw_crossbuild_core::{DeterministicEnv, Element};
use serde_json::{json, Value};

fn base(id: &str, kind: &str, x: f64, y: f64, width: f64, height: f64) -> Value {
    json!({
        "id": id, "type": kind, "x": x, "y": y, "width": width, "height": height, "angle": 0,
        "strokeColor": "#1e1e1e", "backgroundColor": "transparent", "fillStyle": "solid",
        "strokeWidth": 2, "strokeStyle": "solid", "roughness": 0, "opacity": 100, "groupIds": [],
        "frameId": null, "index": null, "roundness": null, "seed": 1, "version": 1, "versionNonce": 0,
        "isDeleted": false, "boundElements": null, "updated": 1, "link": null, "locked": false
    })
}

fn with(mut v: Value, extra: Value) -> Element {
    for (k, val) in extra.as_object().unwrap() {
        v[k] = val.clone();
    }
    Element::from_json(v).unwrap()
}

fn shape(kind: &str, width: f64, height: f64) -> Element {
    with(base("el", kind, 0.0, 0.0, width, height), json!({}))
}

fn free_text(id: &str, x: f64, y: f64) -> Element {
    with(
        base(id, "text", x, y, 0.0, 25.0),
        json!({
            "fontSize": 20, "fontFamily": 5, "text": "", "originalText": "", "textAlign": "left",
            "verticalAlign": "top", "containerId": null, "lineHeight": 1.25, "autoResize": true
        }),
    )
}

struct Editor {
    elements: Vec<Element>,
    env: DeterministicEnv,
    m: TestMeasurer,
    cache: OriginalContainerCache,
}

impl Editor {
    fn new(elements: Vec<Element>) -> Self {
        Editor {
            elements,
            env: DeterministicEnv::new(7),
            m: TestMeasurer::new(),
            cache: Default::default(),
        }
    }

    fn get(&self, id: &str) -> &Element {
        self.elements.iter().find(|e| e.id == id).unwrap()
    }

    /// `UI.editText(element, text)`: edits a text element, or creates a
    /// label in a container and edits it.
    fn edit_text(&mut self, id: &str, text: &str) -> String {
        let text_id = if self.get(id).text().is_some() {
            id.to_owned()
        } else {
            let c = self.get(id).clone();
            let label = with(
                base(
                    "label",
                    "text",
                    c.x + c.width / 2.0,
                    c.y + c.height / 2.0,
                    0.0,
                    25.0,
                ),
                json!({
                    "fontSize": 20, "fontFamily": 5, "text": "", "originalText": "", "textAlign": "center",
                    "verticalAlign": "middle", "containerId": id, "lineHeight": 1.25, "autoResize": true
                }),
            );
            self.elements.push(label);
            "label".to_owned()
        };
        text_edit_change(
            &mut self.elements,
            &text_id,
            text,
            None,
            &self.m,
            &mut self.env,
        );
        commit_text_edit(
            &mut self.elements,
            &text_id,
            text,
            None,
            &mut self.cache,
            &self.m,
            &mut self.env,
        );
        text_id
    }

    /// `UI.resize(element, handle, move, {shift, alt})`.
    fn resize(&mut self, id: &str, handle: &str, mv: [f64; 2], shift: bool, alt: bool) {
        self.resize_many(&[id], handle, mv, shift, alt);
    }

    /// `UI.resize([elements], handle, move, {shift, alt})`.
    fn resize_many(&mut self, ids: &[&str], handle: &str, mv: [f64; 2], shift: bool, alt: bool) {
        let dir = TransformHandleDirection::parse(handle).unwrap();
        let handle_type = TransformHandleType::Resize(dir);
        let ids: Vec<String> = ids.iter().map(|s| s.to_string()).collect();
        let map = ElementsMap::non_deleted(&self.elements);
        let selected: Vec<&Element> = ids.iter().map(|id| map.get(id).unwrap()).collect();
        let ([x1, y1, x2, y2], angle) = if selected.len() == 1 {
            let [x1, y1, x2, y2, _, _] = get_element_absolute_coords(selected[0], map, false);
            ([x1, y1, x2, y2], selected[0].angle)
        } else {
            (get_common_bounds_of(selected.iter().copied(), map), 0.0)
        };
        let (cx, cy) = ((x1 + x2) / 2.0, (y1 + y2) / 2.0);
        // where the pointer goes down: on the handle (its offset from the
        // edge is taken out again by the resize offset)
        let hx = if dir.has('w') {
            x1
        } else if dir.has('e') {
            x2
        } else {
            cx
        };
        let hy = if dir.has('n') {
            y1
        } else if dir.has('s') {
            y2
        } else {
            cy
        };
        let [down_x, down_y] = point_rotate_rads([hx, hy], [cx, cy], angle);
        let [ox, oy] =
            get_resize_offset_xy(Some(handle_type), &self.elements, &ids, down_x, down_y);
        let [bx1, by1, bx2, by2] = get_common_bounds_of(selected.iter().copied(), map);
        let center = [(bx1 + bx2) / 2.0, (by1 + by2) / 2.0];
        // App.selectionTool.ts: images are proportional by default
        let proportional_by_default = selected.iter().any(|e| is_image_element(e));
        let original: Vec<Element> = self
            .elements
            .iter()
            .filter(|e| !e.is_deleted)
            .cloned()
            .collect();
        let opts = TransformOptions {
            should_rotate_with_discrete_angle: shift,
            should_resize_from_center: alt,
            should_maintain_aspect_ratio: proportional_by_default != shift,
        };
        let pointer = [down_x + mv[0] - ox, down_y + mv[1] - oy];
        transform_elements(
            &mut self.elements,
            &original,
            handle_type,
            &ids,
            opts,
            pointer,
            center,
            &self.m,
            &mut self.env,
        );
    }
}

fn close(a: f64, b: f64) {
    // `toBeCloseTo(b)`: 2 digits
    assert!((a - b).abs() < 0.005, "{a} is not close to {b}");
}

fn close_digits(a: f64, b: f64, digits: i32) {
    assert!(
        (a - b).abs() < 10f64.powi(-digits) / 2.0,
        "{a} is not close to {b} ({digits} digits)"
    );
}

fn xywh(e: &Element) -> [f64; 4] {
    [e.x, e.y, e.width, e.height]
}

fn assert_rect(e: &Element, [x, y, w, h]: [f64; 4]) {
    close(e.x, x);
    close(e.y, y);
    close(e.width, w);
    close(e.height, h);
    close(e.angle, 0.0);
}

// --- generic element ----------------------------------------------------------

/// handle, move, size, position
type ResizeCase = (&'static str, [f64; 2], [f64; 2], [f64; 2]);

#[test]
fn generic_element_resizes() {
    let cases: [ResizeCase; 8] = [
        ("n", [10.0, -27.0], [200.0, 127.0], [0.0, -27.0]),
        ("e", [67.0, -45.0], [267.0, 100.0], [0.0, 0.0]),
        ("s", [-50.0, -39.0], [200.0, 61.0], [0.0, 0.0]),
        ("w", [20.0, 90.0], [180.0, 100.0], [20.0, 0.0]),
        ("ne", [5.0, -33.0], [205.0, 133.0], [0.0, -33.0]),
        ("se", [-30.0, -81.0], [170.0, 19.0], [0.0, 0.0]),
        ("sw", [37.0, 25.0], [163.0, 125.0], [37.0, 0.0]),
        ("nw", [-34.0, 42.0], [234.0, 58.0], [-34.0, 42.0]),
    ];
    for (handle, mv, [w, h], [x, y]) in cases {
        let mut ed = Editor::new(vec![shape("rectangle", 200.0, 100.0)]);
        ed.resize("el", handle, mv, false, false);
        assert_rect(ed.get("el"), [x, y, w, h]);
    }
}

#[test]
fn generic_element_flips_while_resizing() {
    let cases: [ResizeCase; 8] = [
        ("n", [15.0, 139.0], [200.0, 39.0], [0.0, 100.0]),
        ("e", [-245.0, 67.0], [45.0, 100.0], [-45.0, 0.0]),
        ("s", [-26.0, -210.0], [200.0, 110.0], [0.0, -110.0]),
        ("w", [241.0, 0.0], [41.0, 100.0], [200.0, 0.0]),
        ("ne", [-250.0, 125.0], [50.0, 25.0], [-50.0, 100.0]),
        ("se", [-283.0, -58.0], [83.0, 42.0], [-83.0, 0.0]),
        ("sw", [40.0, -123.0], [160.0, 23.0], [40.0, -23.0]),
        ("nw", [270.0, 133.0], [70.0, 33.0], [200.0, 100.0]),
    ];
    for (handle, mv, [w, h], [x, y]) in cases {
        let mut ed = Editor::new(vec![shape("rectangle", 200.0, 100.0)]);
        ed.resize("el", handle, mv, false, false);
        assert_rect(ed.get("el"), [x, y, w, h]);
    }
}

#[test]
fn generic_element_resizes_with_locked_aspect_ratio() {
    let mut ed = Editor::new(vec![shape("rectangle", 200.0, 100.0)]);
    ed.resize("el", "se", [100.0, 10.0], true, false);
    assert_rect(ed.get("el"), [0.0, 0.0, 300.0, 150.0]);
    ed.resize("el", "n", [30.0, 50.0], true, false);
    assert_rect(ed.get("el"), [50.0, 50.0, 200.0, 100.0]);
}

#[test]
fn generic_element_resizes_from_center() {
    let mut ed = Editor::new(vec![shape("rectangle", 200.0, 100.0)]);
    ed.resize("el", "nw", [20.0, 10.0], false, true);
    assert_rect(ed.get("el"), [20.0, 10.0, 160.0, 80.0]);
    ed.resize("el", "e", [15.0, 43.0], false, true);
    assert_rect(ed.get("el"), [5.0, 10.0, 190.0, 80.0]);
}

fn assert_label_centered(ed: &Editor, container: &str, label: &str, digits: i32) {
    let c = ed.get(container);
    let l = ed.get(label);
    close_digits(l.x + l.width / 2.0, c.x + c.width / 2.0, digits);
    close_digits(l.y + l.height / 2.0, c.y + c.height / 2.0, digits);
}

#[test]
fn generic_element_resizes_with_a_label() {
    let mut ed = Editor::new(vec![shape("rectangle", 200.0, 100.0)]);
    let label = ed.edit_text("el", "Hello world");
    ed.resize("el", "se", [50.0, 50.0], false, false);
    assert_label_centered(&ed, "el", &label, 2);
    close(ed.get(&label).angle, ed.get("el").angle);
    assert_eq!(ed.get(&label).text().unwrap().font_size, 20.0);

    ed.resize("el", "w", [190.0, 0.0], false, false);
    assert_label_centered(&ed, "el", &label, 2);
    close(ed.get(&label).angle, ed.get("el").angle);
    assert_eq!(ed.get(&label).text().unwrap().font_size, 20.0);
}

#[test]
fn container_with_a_label_flips_horizontally_while_resizing() {
    for kind in ["rectangle", "ellipse", "diamond"] {
        for proportional in [false, true] {
            let mut ed = Editor::new(vec![shape(kind, 200.0, 100.0)]);
            let label = ed.edit_text("el", "Hello");
            ed.resize(
                "el",
                if proportional { "se" } else { "e" },
                [-500.0, 0.0],
                proportional,
                false,
            );
            let c = ed.get("el");
            close(c.x, -300.0);
            close(c.y, 0.0);
            close(c.width, 300.0);
            close(c.height, if proportional { 150.0 } else { 100.0 });
            assert_label_centered(&ed, "el", &label, 0);
            assert_eq!(ed.get(&label).angle, 0.0);
            let font_size = ed.get(&label).text().unwrap().font_size;
            if proportional {
                assert!(font_size > 20.0, "{kind}: {font_size}");
            } else {
                assert_eq!(font_size, 20.0, "{kind}");
            }
        }
    }
}

#[test]
fn resizes_from_center_with_multi_line_label_with_respect_to_min_height() {
    for (handle, mv) in [("n", [0.0, 100.0]), ("s", [0.0, -100.0])] {
        let mut ed = Editor::new(vec![shape("rectangle", 200.0, 100.0)]);
        let label = ed.edit_text("el", "hello\nhello\nhello\nhello\nhello");
        let c = ed.get("el");
        let init_center_y = c.y + c.height / 2.0;
        let min_container_height =
            compute_container_dimension_for_bound_text(ed.get(&label).height, "rectangle");
        ed.resize("el", handle, mv, false, true);
        let c = ed.get("el");
        close(c.y + c.height / 2.0, init_center_y);
        close(c.height, min_container_height);
    }
}

#[test]
fn keeps_the_flipped_corner_anchored_while_wrapped_text_sets_the_minimum_height() {
    let mut ed = Editor::new(vec![shape("rectangle", 200.0, 200.0)]);
    let label = ed.edit_text("el", "first second third fourth");
    let original: Vec<Element> = ed
        .elements
        .iter()
        .filter(|e| !e.is_deleted)
        .cloned()
        .collect();
    let orig = original.iter().find(|e| e.id == "el").unwrap().clone();
    let mut min_height = 0.0;
    for next_height in [-10.0, -40.0, -80.0, -200.0] {
        resize_single_element(
            &mut ed.elements,
            &original,
            "el",
            80.0,
            next_height,
            TransformHandleDirection::Se,
            false,
            false,
            &ed.m,
            &mut ed.env,
        );
        let r = ed.get("el");
        let l = ed.get(&label);
        assert_eq!(r.x, orig.x);
        assert_eq!(r.y + r.height, orig.y);
        assert!(l.y > r.y);
        assert!(l.y + l.height < r.y + r.height);
        if next_height == -10.0 {
            min_height = r.height;
            assert!(min_height > 80.0);
        }
        assert_eq!(r.height, f64::max(min_height, -next_height));
    }
}

// --- freedraw -------------------------------------------------------------------

fn freedraw() -> Element {
    let points = json!([
        [0, 0],
        [-2.474600807561444, 41.021700699972],
        [3.6627956000014024, 47.84174560617245],
        [40.495224145598115, 47.15909710753482]
    ]);
    with(
        base(
            "el",
            "freedraw",
            0.0,
            0.0,
            42.96982495315956,
            47.84174560617245,
        ),
        json!({ "points": points, "pressures": [], "simulatePressure": true }),
    )
}

/// `getBoundsFromPoints` of the test file, for freedraw.
fn points_bounds(e: &Element) -> [f64; 4] {
    let pts = e.points().unwrap();
    let min_x = pts.iter().map(|p| p[0]).fold(f64::INFINITY, f64::min);
    let min_y = pts.iter().map(|p| p[1]).fold(f64::INFINITY, f64::min);
    let max_x = pts.iter().map(|p| p[0]).fold(f64::NEG_INFINITY, f64::max);
    let max_y = pts.iter().map(|p| p[1]).fold(f64::NEG_INFINITY, f64::max);
    [min_x + e.x, min_y + e.y, max_x + e.x, max_y + e.y]
}

#[test]
fn freedraw_resizes() {
    let mut ed = Editor::new(vec![freedraw()]);
    let b = points_bounds(ed.get("el"));
    ed.resize("el", "ne", [30.0, -60.0], false, false);
    let n = points_bounds(ed.get("el"));
    close(n[0], b[0]);
    close(n[1], b[1] - 60.0);
    close(n[2], b[2] + 30.0);
    close(n[3], b[3]);
    close(ed.get("el").angle, 0.0);
}

#[test]
fn freedraw_flips_while_resizing() {
    let mut ed = Editor::new(vec![freedraw()]);
    let b = points_bounds(ed.get("el"));
    ed.resize("el", "sw", [140.0, -80.0], false, false);
    let n = points_bounds(ed.get("el"));
    close(n[0], b[2]);
    close(n[1], b[3] - 80.0);
    close(n[2], b[0] + 140.0);
    close(n[3], b[1]);
}

#[test]
fn freedraw_resizes_with_locked_aspect_ratio() {
    let mut ed = Editor::new(vec![freedraw()]);
    let b = points_bounds(ed.get("el"));
    ed.resize("el", "ne", [30.0, -60.0], true, false);
    let n = points_bounds(ed.get("el"));
    let scale = 1.0 + 60.0 / (b[3] - b[1]);
    close(n[0], b[0]);
    close(n[1], b[1] - 60.0);
    close(n[2], b[0] + (b[2] - b[0]) * scale);
    close(n[3], b[3]);
}

#[test]
fn freedraw_resizes_from_center() {
    let mut ed = Editor::new(vec![freedraw()]);
    let b = points_bounds(ed.get("el"));
    ed.resize("el", "nw", [-20.0, -30.0], false, true);
    let n = points_bounds(ed.get("el"));
    close(n[0], b[0] - 20.0);
    close(n[1], b[1] - 30.0);
    close(n[2], b[2] + 20.0);
    close(n[3], b[3] + 30.0);
}

// --- text -----------------------------------------------------------------------

fn text_editor(content: &str) -> Editor {
    let mut ed = Editor::new(vec![free_text("t", 0.0, 0.0)]);
    ed.edit_text("t", content);
    ed
}

fn font_size(ed: &Editor) -> f64 {
    ed.get("t").text().unwrap().font_size
}

#[test]
fn text_resizes() {
    let mut ed = text_editor("hello\nworld");
    let [_, _, width, height] = xywh(ed.get("t"));
    let fs = font_size(&ed);
    let scale = 40.0 / height + 1.0;
    ed.resize("t", "se", [30.0, 40.0], false, false);
    assert_rect(ed.get("t"), [0.0, 0.0, width * scale, height * scale]);
    close(font_size(&ed), fs * scale);
}

#[test]
fn text_resizes_by_a_corner_following_the_axis_it_grows_most() {
    let mut ed = text_editor("hello\nworld");
    let [_, _, width, height] = xywh(ed.get("t"));
    let fs = font_size(&ed);
    let scale = 60.0 / width + 1.0;
    ed.resize("t", "se", [60.0, 5.0], false, false);
    close(ed.get("t").width, width * scale);
    close(ed.get("t").height, height * scale);
    close(font_size(&ed), fs * scale);
}

#[test]
fn text_updates_font_size_via_keyboard() {
    let mut ed = text_editor("abc");
    let fs = font_size(&ed);
    let ids = vec!["t".to_owned()];
    let target = PropertyTarget {
        selected_ids: &ids,
        editing_text_id: None,
    };
    change_property(
        &mut ed.elements,
        target,
        &Property::IncreaseFontSize,
        &ed.m,
        &mut ed.env,
    );
    assert_eq!(font_size(&ed), fs * 1.1);
    change_property(
        &mut ed.elements,
        target,
        &Property::DecreaseFontSize,
        &ed.m,
        &mut ed.env,
    );
    assert_eq!(font_size(&ed), fs);
}

#[test]
fn text_can_be_resized_from_e() {
    let mut ed = text_editor("Excalidraw\nEditor");
    let [_, _, width, height] = xywh(ed.get("t"));
    ed.resize("t", "e", [30.0, 0.0], false, false);
    assert_eq!(ed.get("t").width, width + 30.0);
    assert_eq!(ed.get("t").height, height);
    ed.resize("t", "e", [-30.0, 0.0], false, false);
    assert_eq!(ed.get("t").width, width);
    assert_eq!(ed.get("t").height, height);
}

#[test]
fn text_can_be_resized_from_w() {
    let mut ed = text_editor("Excalidraw\nEditor");
    let [_, _, width, height] = xywh(ed.get("t"));
    ed.resize("t", "w", [-50.0, 0.0], false, false);
    assert_eq!(ed.get("t").width, width + 50.0);
    assert_eq!(ed.get("t").height, height);
    ed.resize("t", "w", [50.0, 0.0], false, false);
    assert_eq!(ed.get("t").width, width);
    assert_eq!(ed.get("t").height, height);
}

#[test]
fn text_wraps_when_width_is_narrower_than_texts_inside() {
    let mut ed = text_editor("Excalidraw\nEditor");
    let [_, _, prev_width, prev_height] = xywh(ed.get("t"));
    let prev_text = ed.get("t").text().unwrap().text.clone();
    let check = |ed: &Editor, width: f64, wrapped: bool| {
        let t = ed.get("t");
        assert_eq!(t.width, width);
        if wrapped {
            assert!(t.height > prev_height);
            assert_ne!(t.text().unwrap().text, prev_text);
        } else {
            assert_eq!(t.height, prev_height);
            assert_eq!(t.text().unwrap().text, prev_text);
        }
        assert!(!t.text().unwrap().auto_resize);
    };
    ed.resize("t", "w", [50.0, 0.0], false, false);
    check(&ed, prev_width - 50.0, true);
    ed.resize("t", "w", [-50.0, 0.0], false, false);
    check(&ed, prev_width, false);
    ed.resize("t", "e", [-20.0, 0.0], false, false);
    check(&ed, prev_width - 20.0, true);
    ed.resize("t", "e", [20.0, 0.0], false, false);
    check(&ed, prev_width, false);
}

#[test]
fn text_keeps_properties_when_wrapped() {
    let mut ed = text_editor("Excalidraw\nEditor");
    let before = ed.get("t").text().unwrap().clone();
    for mv in [-60.0, 60.0] {
        ed.resize("t", "e", [mv, 0.0], false, false);
        let t = ed.get("t").text().unwrap();
        assert_eq!(t.text_align, before.text_align);
        assert_eq!(t.font_size, before.font_size);
        assert_eq!(t.font_family, before.font_family);
        assert!(!t.auto_resize);
    }
}

#[test]
fn text_has_a_minimum_width_when_wrapped() {
    let mut ed = text_editor("Excalidraw\nEditor");
    let width = ed.get("t").width;
    ed.resize("t", "e", [-width, 0.0], false, false);
    assert_ne!(ed.get("t").width, 0.0);
    let w = ed.get("t").width;
    ed.resize("t", "e", [width - w, 0.0], false, false);
    assert_eq!(ed.get("t").width, width);
    assert!(!ed.get("t").text().unwrap().auto_resize);

    ed.resize("t", "w", [width, 0.0], false, false);
    assert_ne!(ed.get("t").width, 0.0);
    let w = ed.get("t").width;
    ed.resize("t", "w", [w - width, 0.0], false, false);
    assert_eq!(ed.get("t").width, width);
    assert!(!ed.get("t").text().unwrap().auto_resize);
}

// --- image ----------------------------------------------------------------------

fn image() -> Element {
    with(
        base("el", "image", 0.0, 0.0, 100.0, 100.0),
        json!({ "fileId": null, "status": "pending", "scale": [1, 1], "crop": null }),
    )
}

fn scale(ed: &Editor) -> Value {
    ed.get("el").to_json()["scale"].clone()
}

#[test]
fn image_resizes() {
    let mut ed = Editor::new(vec![image()]);
    ed.resize("el", "ne", [-20.0, -30.0], false, false);
    assert_rect(ed.get("el"), [0.0, -30.0, 130.0, 130.0]);
    assert_eq!(scale(&ed), json!([1, 1]));
}

#[test]
fn image_flips_while_resizing() {
    let mut ed = Editor::new(vec![image()]);
    ed.resize("el", "sw", [150.0, -150.0], false, false);
    assert_rect(ed.get("el"), [100.0, -50.0, 50.0, 50.0]);
    assert_eq!(scale(&ed), json!([-1, -1]));
}

#[test]
fn image_resizes_with_locked_and_unlocked_aspect_ratio() {
    let mut ed = Editor::new(vec![image()]);
    ed.resize("el", "ne", [30.0, -20.0], false, false);
    assert_rect(ed.get("el"), [0.0, -30.0, 130.0, 130.0]);
    ed.resize("el", "ne", [-30.0, 50.0], true, false);
    assert_rect(ed.get("el"), [0.0, 20.0, 100.0, 80.0]);
}

#[test]
fn image_resizes_from_center() {
    let mut ed = Editor::new(vec![image()]);
    ed.resize("el", "nw", [25.0, 15.0], false, true);
    assert_rect(ed.get("el"), [15.0, 15.0, 70.0, 70.0]);
    assert_eq!(scale(&ed), json!([1, 1]));
}

// --- line -----------------------------------------------------------------------

fn line_at(id: &str, x: f64, y: f64, points: Value, roundness: Value) -> Element {
    let pts: Vec<[f64; 2]> = serde_json::from_value(points.clone()).unwrap();
    let w = pts.iter().map(|p| p[0]).fold(f64::NEG_INFINITY, f64::max)
        - pts.iter().map(|p| p[0]).fold(f64::INFINITY, f64::min);
    let h = pts.iter().map(|p| p[1]).fold(f64::NEG_INFINITY, f64::max)
        - pts.iter().map(|p| p[1]).fold(f64::INFINITY, f64::min);
    with(
        base(id, "line", x, y, w, h),
        json!({
            "points": points, "roundness": roundness, "startBinding": null, "endBinding": null,
            "startArrowhead": null, "endArrowhead": null, "polygon": false
        }),
    )
}

fn line() -> Element {
    line_at(
        "el",
        0.0,
        0.0,
        json!([[0, 0], [60, -20], [20, 40], [-40, 0]]),
        json!({ "type": 2 }),
    )
}

/// `getSizeFromPoints(points)`.
fn size_from_points(e: &Element) -> (f64, f64) {
    let b = points_bounds(e);
    (b[2] - b[0], b[3] - b[1])
}

#[test]
fn line_resizes() {
    let mut ed = Editor::new(vec![line()]);
    let [prev_x, prev_y, prev_w, prev_h] = xywh(ed.get("el"));
    let original = ed.elements.clone();
    let (next_w, next_h) = (prev_w + 30.0, prev_h + 30.0);
    resize_single_element(
        &mut ed.elements,
        &original,
        "el",
        next_w,
        next_h,
        TransformHandleDirection::Ne,
        false,
        false,
        &ed.m,
        &mut ed.env,
    );
    let e = ed.get("el");
    assert_ne!(e.x, prev_x);
    assert_ne!(e.y, prev_y);
    assert_eq!(e.width, next_w);
    assert_eq!(e.height, next_h);
    assert_eq!(e.points().unwrap()[0], [0.0, 0.0]);
    assert_eq!(size_from_points(e), (e.width, e.height));
}

#[test]
fn line_flips_while_resizing() {
    let mut ed = Editor::new(vec![line()]);
    let [_, _, prev_w, prev_h] = xywh(ed.get("el"));
    let prev_points = ed.get("el").points().unwrap().to_vec();
    let original = ed.elements.clone();
    resize_single_element(
        &mut ed.elements,
        &original,
        "el",
        -prev_w,
        -prev_h,
        TransformHandleDirection::Se,
        false,
        false,
        &ed.m,
        &mut ed.env,
    );
    let e = ed.get("el");
    assert_eq!(e.width, prev_w);
    assert_eq!(e.height, prev_h);
    for (p, q) in e.points().unwrap().iter().zip(&prev_points) {
        close(p[0], -q[0]);
        close(p[1], -q[1]);
    }
}

#[test]
fn line_resizes_with_locked_aspect_ratio() {
    let mut ed = Editor::new(vec![line()]);
    let [_, _, prev_w, prev_h] = xywh(ed.get("el"));
    ed.resize("el", "ne", [30.0, -60.0], true, false);
    let e = ed.get("el");
    close(e.width / prev_w, e.height / prev_h);
}

#[test]
fn line_resizes_from_center() {
    let points = json!([
        [0, 0],
        [338.05644048727373, -180.4761618151104],
        [338.05644048727373, 180.4761618151104],
        [-338.05644048727373, 180.4761618151104],
        [-338.05644048727373, -180.4761618151104]
    ]);
    let mut ed = Editor::new(vec![line_at("el", 0.0, 0.0, points, json!({ "type": 2 }))]);
    let [prev_x, prev_y, prev_w, prev_h] = xywh(ed.get("el"));
    let xs = |e: &Element| {
        let p = e.points().unwrap();
        (
            p.iter().map(|p| p[0]).fold(f64::INFINITY, f64::min),
            p.iter().map(|p| p[0]).fold(f64::NEG_INFINITY, f64::max),
        )
    };
    let (prev_smallest, prev_biggest) = xs(ed.get("el"));
    let original = ed.elements.clone();
    resize_single_element(
        &mut ed.elements,
        &original,
        "el",
        prev_w + 20.0,
        prev_h,
        TransformHandleDirection::E,
        false,
        true,
        &ed.m,
        &mut ed.env,
    );
    let e = ed.get("el");
    close(e.width, prev_w + 20.0);
    close(e.height, prev_h);
    close(e.x, prev_x);
    close(e.y, prev_y);
    let (smallest, biggest) = xs(e);
    close(smallest, prev_smallest - 10.0);
    close(biggest, prev_biggest + 10.0);
}

// --- multiple selection -----------------------------------------------------------

fn shape_at(id: &str, kind: &str, x: f64, y: f64, width: f64, height: f64) -> Element {
    with(base(id, kind, x, y, width, height), json!({}))
}

#[test]
fn multiple_keeps_a_flipped_text_container_anchored_when_its_label_requires_extra_height() {
    let mut ed = Editor::new(vec![shape_at("el", "rectangle", 0.0, 0.0, 200.0, 35.0)]);
    let label = ed.edit_text("el", "hello");
    ed.elements
        .push(shape_at("other", "rectangle", 300.0, 0.0, 100.0, 100.0));
    let original_height = ed.get("el").height;
    ed.resize_many(&["el", "other"], "se", [-200.0, -150.0], true, false);
    let l = ed.get(&label).text().unwrap();
    close(l.font_size, 10.0);
    assert_eq!(l.text, "hello");
    let r = ed.get("el");
    assert!(r.height > original_height / 2.0);
    close(r.y + r.height, 0.0);
}

#[test]
fn multiple_resizes_with_generic_elements() {
    let mut ed = Editor::new(vec![shape_at("el", "rectangle", 0.0, 0.0, 100.0, 80.0)]);
    let label = ed.edit_text("el", "hello\nworld");
    ed.elements
        .push(shape_at("diamond", "diamond", 140.0, 40.0, 80.0, 80.0));
    ed.elements
        .push(shape_at("ellipse", "ellipse", 40.0, 100.0, 80.0, 60.0));
    let mv = [50.0, 30.0];
    let scale = f64::max(1.0 + mv[0] / 220.0, 1.0 + mv[1] / 160.0);
    ed.resize_many(&["el", "diamond", "ellipse"], "se", mv, true, false);

    assert_rect(ed.get("el"), [0.0, 0.0, 100.0 * scale, 80.0 * scale]);
    let l = ed.get(&label);
    assert_eq!(l.text().unwrap().container_id.as_deref(), Some("el"));
    assert_label_centered(&ed, "el", &label, 2);
    assert_eq!(l.angle, 0.0);
    close_digits(l.text().unwrap().font_size, 20.0 * scale, -1);
    assert_rect(
        ed.get("diamond"),
        [140.0 * scale, 40.0 * scale, 80.0 * scale, 80.0 * scale],
    );
    assert_rect(
        ed.get("ellipse"),
        [40.0 * scale, 100.0 * scale, 80.0 * scale, 60.0 * scale],
    );
}

#[test]
fn multiple_resizes_with_linear_elements_with_more_than_2_points() {
    let line = line_at(
        "line",
        60.0,
        40.0,
        json!([[0, 0], [-40, 40], [-60, 0], [0, -40], [40, 20], [0, 40]]),
        Value::Null,
    );
    let free = with(
        base(
            "free",
            "freedraw",
            63.56072661326618,
            100.0,
            62.6173395442529,
            77.1390098521619,
        ),
        json!({
            "points": [
                [0, 0],
                [-43.56072661326618, 18.15048126846341],
                [-43.56072661326618, 29.041198460587566],
                [-38.115368017204105, 42.652452795512204],
                [-19.964886748740696, 66.24829266003775],
                [19.056612930986716, 77.1390098521619]
            ],
            "pressures": [], "simulatePressure": true
        }),
    );
    let mut ed = Editor::new(vec![line, free]);
    let mv = [-25.0, -25.0];
    let scale = f64::max(1.0 + mv[0] / 100.0, 1.0 + mv[1] / 177.1390098521619);
    ed.resize_many(&["line", "free"], "se", mv, true, false);
    assert_rect(
        ed.get("line"),
        [60.0 * scale, 40.0 * scale, 100.0 * scale, 80.0 * scale],
    );
    assert_rect(
        ed.get("free"),
        [
            63.56072661326618 * scale,
            100.0 * scale,
            62.6173395442529 * scale,
            77.1390098521619 * scale,
        ],
    );
}

#[test]
fn multiple_resizes_with_text_elements() {
    let mut ed = Editor::new(vec![free_text("top", 0.0, 0.0), {
        let mut t = free_text("bottom", 40.0, 40.0).to_json();
        t["fontSize"] = json!(28);
        Element::from_json(t).unwrap()
    }]);
    ed.edit_text("top", "lorem ipsum");
    ed.edit_text("bottom", "dolor\nsit amet");
    let b = ed.get("bottom");
    let (sel_w, sel_h) = (40.0 + b.width, 40.0 + b.height);
    let mv = [30.0, -40.0];
    let scale = f64::max(1.0 + mv[0] / sel_w, 1.0 - mv[1] / sel_h);
    ed.resize_many(&["top", "bottom"], "ne", mv, true, false);

    let top = ed.get("top");
    close(top.x, 0.0);
    close(top.y, -sel_h * (scale - 1.0));
    close(top.text().unwrap().font_size, 20.0 * scale);
    assert_eq!(top.angle, 0.0);
    let bottom = ed.get("bottom");
    close(bottom.x, 40.0 * scale);
    close(bottom.y, 40.0 - (sel_h - 40.0) * (scale - 1.0));
    close(bottom.text().unwrap().font_size, 28.0 * scale);
    assert_eq!(bottom.angle, 0.0);
}

#[test]
fn multiple_resizes_with_images_proportional() {
    let image_at = |id: &str, x: f64, y: f64, w: f64, h: f64| {
        with(
            base(id, "image", x, y, w, h),
            json!({ "fileId": null, "status": "pending", "scale": [1, 1], "crop": null }),
        )
    };
    let mut ed = Editor::new(vec![
        image_at("top", 0.0, 0.0, 200.0, 100.0),
        image_at("bottom", 30.0, 150.0, 120.0, 80.0),
    ]);
    let mv = [-50.0, -50.0];
    let scale = f64::max(1.0 + mv[0] / 200.0, 1.0 + mv[1] / 230.0);
    ed.resize_many(&["top", "bottom"], "se", mv, false, false);
    assert_rect(ed.get("top"), [0.0, 0.0, 200.0 * scale, 100.0 * scale]);
    assert_rect(
        ed.get("bottom"),
        [30.0 * scale, 150.0 * scale, 120.0 * scale, 80.0 * scale],
    );
    assert_eq!(ed.get("top").to_json()["scale"], json!([1, 1]));
    assert_eq!(ed.get("bottom").to_json()["scale"], json!([1, 1]));
}

#[test]
fn multiple_resizes_from_center() {
    let mut ed = Editor::new(vec![
        shape_at("rect", "rectangle", -200.0, -140.0, 120.0, 100.0),
        shape_at("ellipse", "ellipse", 60.0, 60.0, 140.0, 80.0),
    ]);
    let mv = [-80.0, -80.0];
    let scale = f64::max(1.0 + 2.0 * mv[0] / 400.0, 1.0 + 2.0 * mv[1] / 280.0);
    ed.resize_many(&["rect", "ellipse"], "se", mv, true, true);
    assert_rect(
        ed.get("rect"),
        [-200.0 * scale, -140.0 * scale, 120.0 * scale, 100.0 * scale],
    );
    assert_rect(
        ed.get("ellipse"),
        [60.0 * scale, 60.0 * scale, 140.0 * scale, 80.0 * scale],
    );
}
