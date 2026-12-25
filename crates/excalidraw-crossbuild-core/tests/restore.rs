//! Port of upstream's `packages/excalidraw/tests/data/restore.test.ts`
//! (the element, binding repair and library parts; of `restoreAppState`
//! only what a saved file keeps is ported, see `restore::restore_app_state`).

use excalidraw_crossbuild_core::env::DeterministicEnv;
use excalidraw_crossbuild_core::model::{Element, ElementData, FontFamily, JsonMap};
use excalidraw_crossbuild_core::mutate::mutate_element;
use excalidraw_crossbuild_core::restore::{
    bump_element_versions, load_scene, normalize_fixed_point, restore, restore_app_state,
    restore_elements, restore_library_items, RestoreOptions,
};
use excalidraw_crossbuild_core::scene::RawScene;
use excalidraw_crossbuild_core::text::font::get_line_height;
use excalidraw_crossbuild_core::text::sticky_note::{
    get_sticky_note_layout, StickyNoteLayoutOpts, STICKY_NOTE_MAX_FONT_SIZE,
    STICKY_NOTE_MIN_FONT_SIZE,
};
use excalidraw_crossbuild_core::text::TestMeasurer;
use serde_json::{json, Value};

/// `API.createElement` (`tests/helpers/api.ts`): a complete element of
/// `type_` with `overrides` applied.
fn create(type_: &str, overrides: Value) -> Value {
    let mut el = json!({
        "id": format!("id-{type_}"), "type": type_, "x": 0, "y": 0, "width": 100, "height": 100,
        "angle": 0, "strokeColor": "#1e1e1e", "backgroundColor": "transparent", "fillStyle": "solid",
        "strokeWidth": 2, "strokeStyle": "solid", "roughness": 1, "opacity": 100, "groupIds": [],
        "frameId": null, "index": null, "roundness": null, "seed": 1, "version": 1, "versionNonce": 0,
        "isDeleted": false, "boundElements": null, "updated": 1, "created": 1, "link": null, "locked": false,
    });
    let m = el.as_object_mut().unwrap();
    match type_ {
        "text" => {
            for (k, v) in [
                ("fontSize", json!(20)),
                ("fontFamily", json!(5)),
                ("text", json!("")),
                ("textAlign", json!("left")),
                ("verticalAlign", json!("top")),
                ("containerId", json!(null)),
                ("originalText", json!("")),
                ("autoResize", json!(true)),
                ("lineHeight", json!(1.25)),
            ] {
                m.insert(k.into(), v);
            }
        }
        "line" | "arrow" => {
            m.insert("points".into(), json!([[0, 0], [100, 100]]));
            m.insert("startBinding".into(), Value::Null);
            m.insert("endBinding".into(), Value::Null);
            m.insert("startArrowhead".into(), Value::Null);
            m.insert(
                "endArrowhead".into(),
                if type_ == "arrow" {
                    json!("arrow")
                } else {
                    Value::Null
                },
            );
            if type_ == "arrow" {
                m.insert("elbowed".into(), json!(false));
            } else {
                m.insert("polygon".into(), json!(false));
            }
        }
        "freedraw" => {
            m.insert("points".into(), json!([[0, 0], [100, 100]]));
            m.insert("pressures".into(), json!([]));
            m.insert("simulatePressure".into(), json!(true));
        }
        "stickynote" => {
            m.insert("baseHeight".into(), json!(100));
        }
        _ => {}
    }
    if type_ == "text" {
        if let Some(text) = overrides.get("text").cloned() {
            m.insert("originalText".into(), text);
        }
    }
    for (k, v) in overrides.as_object().unwrap() {
        m.insert(k.clone(), v.clone());
    }
    el
}

fn run(elements: &[Value], opts: RestoreOptions) -> Vec<Element> {
    let mut env = DeterministicEnv::new(1);
    restore_elements(elements, None, opts, &TestMeasurer::new(), &mut env)
}

/// `restoreElements(elements, null)`: no options.
fn run_plain(elements: &[Value]) -> Vec<Element> {
    run(elements, RestoreOptions::none())
}

fn opts(repair_bindings: bool, delete_invisible_elements: bool) -> RestoreOptions {
    RestoreOptions {
        refresh_dimensions: false,
        repair_bindings,
        delete_invisible_elements,
    }
}

fn json_of(e: &Element) -> Value {
    e.to_json()
}

fn find<'a>(elements: &'a [Element], id: &str) -> &'a Element {
    elements.iter().find(|e| e.id == id).unwrap()
}

// --- restoreElements ----------------------------------------------------------

#[test]
fn basic_restore_elements() {
    let elements = [create("text", json!({})), create("rectangle", json!({}))];
    assert_eq!(run_plain(&elements).len(), 2);
}

#[test]
fn restores_created_without_substituting_load_or_update_time() {
    for created in [json!(123), json!(0), json!(null), Value::Null] {
        let mut el = create(
            "rectangle",
            json!({ "index": "a0", "created": created, "updated": 456 }),
        );
        if created.is_null() {
            el.as_object_mut().unwrap().shift_remove("created");
        }
        let restored = run_plain(&[el]);
        let out = json_of(&restored[0]);
        let expected_created = if created.is_null() {
            Value::Null
        } else {
            created.clone()
        };
        assert_eq!(out["created"], expected_created);
        assert_eq!(out["updated"], json!(456));
        // restoring the export again is a no-op
        let again = run_plain(std::slice::from_ref(&out));
        assert_eq!(json_of(&again[0]), out);
    }
}

#[test]
fn preserves_creation_metadata_when_repairing_duplicate_ids() {
    let el = create("rectangle", json!({ "created": 123 }));
    let mut dup = el.clone();
    dup["created"] = Value::Null;
    let restored = run_plain(&[el, dup]);
    let created: Vec<Value> = restored
        .iter()
        .map(|e| json_of(e)["created"].clone())
        .collect();
    assert_eq!(created, [json!(123), Value::Null]);
    assert_ne!(restored[0].id, restored[1].id);
}

#[test]
fn restores_transparent_sticky_note_stroke_as_black() {
    let note = create("stickynote", json!({ "strokeColor": "transparent" }));
    assert_eq!(run_plain(&[note])[0].stroke_color, "#1e1e1e");
}

#[test]
fn empty_input_gives_no_elements() {
    assert!(run_plain(&[]).is_empty());
    assert!(run_plain(&[Value::Null]).is_empty());
}

#[test]
fn drops_selection_elements() {
    assert!(run(&[json!({ "type": "selection" })], RestoreOptions::default()).is_empty());
}

#[test]
fn drops_unsupported_types() {
    let el = create("text", json!({ "type": "not supported" }));
    assert!(run_plain(&[el]).is_empty());
}

#[test]
fn marks_invisibly_small_elements_deleted() {
    let el = create("rectangle", json!({ "width": 0, "height": 0 }));
    let restored = run(&[el], opts(false, true));
    assert!(restored[0].is_deleted);
}

#[test]
fn restores_text_element_passing_value_for_each_attribute() {
    let el = create(
        "text",
        json!({ "fontSize": 14, "fontFamily": 1, "text": "text", "textAlign": "center",
                "verticalAlign": "middle", "id": "id-text01", "x": -20, "y": -8.75 }),
    );
    let restored = run_plain(&[el]);
    let out = json_of(&restored[0]);
    let expected = json!({
        "angle": 0, "autoResize": true, "backgroundColor": "transparent", "baseFontSize": null,
        "boundElements": [], "containerId": null, "created": 1, "fillStyle": "solid",
        "fontFamily": 1, "fontSize": 14, "frameId": null, "groupIds": [], "height": 100,
        "id": "id-text01", "index": "a0", "isDeleted": false, "labelPosition": null,
        "lineHeight": 1.25, "link": null, "locked": false, "opacity": 100, "originalText": "text",
        "roughness": 1, "roundness": null, "strokeColor": "#1e1e1e", "strokeStyle": "solid",
        "strokeWidth": 2, "text": "text", "textAlign": "center", "type": "text", "updated": 1,
        "version": 2, "verticalAlign": "middle", "width": 100, "x": -20, "y": -8.75,
    });
    for (k, v) in expected.as_object().unwrap() {
        assert_eq!(&out[k], v, "{k}");
    }
}

fn restored_font_family(font_family: Option<Value>) -> Value {
    let mut el = create("text", json!({ "text": "text" }));
    match font_family {
        Some(f) => el["fontFamily"] = f,
        None => {
            el.as_object_mut().unwrap().shift_remove("fontFamily");
        }
    }
    json_of(&run_plain(&[el])[0])["fontFamily"].clone()
}

#[test]
fn font_family_is_kept_as_the_document_holds_it() {
    assert_eq!(restored_font_family(Some(json!(1))), json!(1));
    assert_eq!(restored_font_family(Some(json!(5))), json!(5));
    // forward compatibility: unknown numeric families
    assert_eq!(restored_font_family(Some(json!(9999))), json!(9999));
    assert_eq!(
        restored_font_family(Some(json!("google:Roboto"))),
        json!("google:Roboto")
    );
    assert_eq!(
        restored_font_family(Some(json!("google:Lilita One"))),
        json!("google:Lilita One")
    );
    // values it can't interpret are kept too
    assert_eq!(
        restored_font_family(Some(json!("Comic Sans MS"))),
        json!("Comic Sans MS")
    );
    assert_eq!(
        restored_font_family(Some(json!(":Roboto"))),
        json!(":Roboto")
    );
    assert_eq!(restored_font_family(Some(json!(""))), json!(""));
    let future_shape = json!({ "family": "Roboto", "weight": 700 });
    assert_eq!(
        restored_font_family(Some(future_shape.clone())),
        future_shape
    );
    // a missing family gets the default
    assert_eq!(restored_font_family(None), json!(5));
    assert_eq!(restored_font_family(Some(Value::Null)), json!(5));
}

#[test]
fn maps_legacy_font_names() {
    let legacy = create("text", json!({ "text": "text", "font": "20px Virgil" }));
    assert_eq!(
        run_plain(&[legacy])[0].text().unwrap().font_family,
        FontFamily::Id(1)
    );
    let unknown = create("text", json!({ "text": "text", "font": "20px Random" }));
    assert_eq!(
        run_plain(&[unknown])[0].text().unwrap().font_family,
        FontFamily::Id(5)
    );
}

#[test]
fn keeps_empty_text_without_delete_invisible_elements() {
    let el = create("text", json!({ "text": "" }));
    let restored = run_plain(&[el]);
    assert!(!restored[0].is_deleted);
}

#[test]
fn restores_text_with_unknown_font_null_text_and_undefined_alignment() {
    let mut el = create(
        "text",
        json!({ "id": "id-text01", "text": null, "font": "10 unknown" }),
    );
    let m = el.as_object_mut().unwrap();
    m.shift_remove("textAlign");
    m.shift_remove("verticalAlign");
    let restored = run(&[el], opts(false, true));
    let out = json_of(&restored[0]);
    assert_eq!(out["isDeleted"], json!(true));
    assert_eq!(out["font"], json!("10 unknown"));
    assert_eq!(out["fontFamily"], json!(5));
    assert_eq!(out["fontSize"], json!(10));
    assert_eq!(out["text"], json!(""));
    assert_eq!(out["originalText"], json!(""));
    assert_eq!(out["textAlign"], json!("left"));
    assert_eq!(out["verticalAlign"], json!("top"));
    assert_eq!(out["lineHeight"], json!(1.25));
    // bumped for the deletion, then for the index
    assert_eq!(out["version"], json!(3));
}

#[test]
fn detects_line_height_of_text_with_only_legacy_font() {
    let mut el = create(
        "text",
        json!({ "id": "legacy", "font": "20px Virgil", "text": "hi", "height": 50 }),
    );
    let m = el.as_object_mut().unwrap();
    m.shift_remove("fontSize");
    m.shift_remove("fontFamily");
    m.shift_remove("lineHeight");
    let restored = run_plain(&[el]);
    let t = restored[0].text().unwrap();
    assert_eq!(t.font_size, 20.0);
    assert_eq!(t.font_family, FontFamily::Id(1));
    assert_eq!(t.line_height, 2.5);
}

#[test]
fn falls_back_to_font_line_height_when_undetectable() {
    let mut el = create("text", json!({ "text": "hi", "height": "unknown" }));
    el.as_object_mut().unwrap().shift_remove("lineHeight");
    let restored = run_plain(&[el]);
    assert_eq!(
        restored[0].text().unwrap().line_height,
        get_line_height(&FontFamily::Id(5))
    );
}

#[test]
fn sanitizes_non_finite_font_sizes() {
    let el = create(
        "text",
        json!({ "text": "text", "fontSize": "NaN", "baseFontSize": "abc" }),
    );
    let restored = run_plain(&[el]);
    let t = restored[0].text().unwrap();
    assert_eq!(t.font_size, 20.0);
    assert_eq!(t.base_font_size, None);
}

#[test]
fn clamps_restored_font_ceilings() {
    let el = create("text", json!({ "text": "text", "baseFontSize": 1e20 }));
    assert_eq!(
        run_plain(&[el])[0].text().unwrap().base_font_size,
        Some(STICKY_NOTE_MAX_FONT_SIZE)
    );
}

#[test]
fn clears_font_ceiling_on_text_not_bound_to_sticky_note() {
    let el = create(
        "text",
        json!({ "text": "text", "fontSize": 20, "baseFontSize": 28 }),
    );
    let restored = run(&[el], opts(true, false));
    assert_eq!(restored[0].text().unwrap().base_font_size, None);
}

#[test]
fn seeds_font_ceiling_and_visible_stroke_on_sticky_label() {
    let note = create(
        "stickynote",
        json!({ "id": "sticky", "boundElements": [{ "type": "text", "id": "label" }] }),
    );
    let label = create(
        "text",
        json!({ "id": "label", "text": "text", "fontSize": 20, "containerId": "sticky", "strokeColor": "transparent" }),
    );
    let restored = run(&[note, label], opts(true, false));
    let label = find(&restored, "label");
    assert_eq!(label.text().unwrap().base_font_size, Some(20.0));
    assert_eq!(label.stroke_color, "#1e1e1e");
}

#[test]
fn gives_a_note_its_labels_color() {
    let note = create(
        "stickynote",
        json!({ "id": "sticky", "strokeColor": "#1e1e1e", "boundElements": [{ "type": "text", "id": "label" }] }),
    );
    let label = create(
        "text",
        json!({ "id": "label", "text": "text", "fontSize": 20, "containerId": "sticky", "strokeColor": "#e03131" }),
    );
    let restored = run(&[note, label], opts(true, false));
    assert_eq!(find(&restored, "sticky").stroke_color, "#e03131");
    assert_eq!(find(&restored, "label").stroke_color, "#e03131");
}

#[test]
fn refits_sticky_note_with_label_when_refreshing_dimensions() {
    let note = create(
        "stickynote",
        json!({ "id": "sticky", "width": 250, "height": 250, "baseHeight": 250,
                "boundElements": [{ "type": "text", "id": "label" }] }),
    );
    let text = vec!["abcdefghijklmnopqrstuvwx"; 40].join("\n");
    let label = create(
        "text",
        json!({ "id": "label", "text": text, "fontSize": 28, "containerId": "sticky" }),
    );
    let restored = run(
        &[note, label],
        RestoreOptions {
            refresh_dimensions: true,
            repair_bindings: true,
            delete_invisible_elements: false,
        },
    );
    let note = find(&restored, "sticky");
    let text = find(&restored, "label");
    assert_eq!(note.data, ElementData::StickyNote { base_height: 250.0 });
    assert!(note.height > 250.0);
    assert_eq!(text.text().unwrap().font_size, STICKY_NOTE_MIN_FONT_SIZE);
    assert_eq!(text.text().unwrap().base_font_size, Some(28.0));
    let layout = get_sticky_note_layout(
        note,
        Some(text),
        &StickyNoteLayoutOpts::default(),
        &TestMeasurer::new(),
    );
    assert!((note.height - layout.container.height).abs() < 0.01);
}

#[test]
fn restores_freedraw_element() {
    let el = create(
        "freedraw",
        json!({ "id": "id-freedraw01", "points": [[0, 0], [10, 10]] }),
    );
    let out = json_of(&run_plain(&[el])[0]);
    assert_eq!(out["points"], json!([[0, 0], [10, 10]]));
    assert_eq!(out["pressures"], json!([]));
    assert_eq!(out["simulatePressure"], json!(true));
    assert_eq!(
        out["strokeOptions"],
        json!({ "variability": "variable", "streamline": 0.5 })
    );
}

#[test]
fn restores_only_valid_freedraw_points_with_aligned_pressures() {
    let el = create(
        "freedraw",
        json!({ "simulatePressure": false,
                "points": [[0, 0], ["Infinity", 10], null, [20, 20], [null, 30], [40, null]],
                "pressures": [0.1, 0.2, 0.3, 0.4, 0.5, 0.6] }),
    );
    let out = json_of(&run_plain(&[el])[0]);
    assert_eq!(out["points"], json!([[0, 0], [20, 20]]));
    assert_eq!(out["pressures"], json!([0.1, 0.4]));
}

#[test]
fn restores_freedraw_stroke_variability() {
    let mk = |id: &str, opts: Value| {
        let mut el = create("freedraw", json!({ "id": id }));
        if !opts.is_null() {
            el["strokeOptions"] = opts;
        }
        el
    };
    let restored = run_plain(&[
        mk("missing", Value::Null),
        mk("bogusString", json!({ "variability": "scribble" })),
        mk("bogusNumber", json!({ "variability": 42 })),
        mk(
            "valid",
            json!({ "variability": "constant", "streamline": 0.8 }),
        ),
        mk(
            "variable",
            json!({ "variability": "variable", "streamline": 0.8 }),
        ),
    ]);
    let get = |id: &str| json_of(find(&restored, id))["strokeOptions"].clone();
    assert_eq!(
        get("missing"),
        json!({ "variability": "variable", "streamline": 0.5 })
    );
    assert_eq!(
        get("bogusString"),
        json!({ "variability": "variable", "streamline": 0.5 })
    );
    assert_eq!(
        get("bogusNumber"),
        json!({ "variability": "variable", "streamline": 0.5 })
    );
    assert_eq!(
        get("valid"),
        json!({ "variability": "constant", "streamline": 0.8 })
    );
    assert_eq!(
        get("variable"),
        json!({ "variability": "variable", "streamline": 0.8 })
    );
}

#[test]
fn restores_line_and_draw_elements() {
    let line = create("line", json!({ "id": "id-line01" }));
    let draw = create("line", json!({ "id": "id-draw01", "type": "draw" }));
    let restored = run_plain(&[line, draw]);
    let line = json_of(&restored[0]);
    let draw = json_of(&restored[1]);
    assert_eq!(line["type"], json!("line"));
    assert_eq!(draw["type"], json!("line"));
    assert_eq!(line["polygon"], json!(false));
    // `polygon` is only set for elements that were lines already
    assert_eq!(draw.get("polygon"), Some(&json!(false)));
    assert_eq!(draw["points"], json!([[0, 0], [100, 100]]));
    assert_eq!(draw["startBinding"], Value::Null);
}

#[test]
fn restores_arrow_element() {
    let arrow = create("arrow", json!({ "id": "id-arrow01" }));
    let out = json_of(&run_plain(&[arrow])[0]);
    assert_eq!(out["type"], json!("arrow"));
    assert_eq!(out["points"], json!([[0, 0], [100, 100]]));
    assert_eq!(out["endArrowhead"], json!("arrow"));
    assert_eq!(out["elbowed"], json!(false));
    assert_eq!(out["version"], json!(2));
}

#[test]
fn normalizes_legacy_crowfoot_arrowheads() {
    let arrow = create(
        "arrow",
        json!({ "startArrowhead": "crowfoot_one", "endArrowhead": "crowfoot_one_or_many" }),
    );
    let out = json_of(&run_plain(&[arrow])[0]);
    assert_eq!(out["startArrowhead"], json!("cardinality_one"));
    assert_eq!(out["endArrowhead"], json!("cardinality_one_or_many"));
}

#[test]
fn strips_leaked_move_mid_points_with_element() {
    let arrow = create("arrow", json!({ "moveMidPointsWithElement": false }));
    let line = create("line", json!({ "moveMidPointsWithElement": true }));
    let restored = run_plain(&[arrow, line]);
    assert_eq!(restored.len(), 2);
    for e in &restored {
        assert!(json_of(e).get("moveMidPointsWithElement").is_none());
    }
}

#[test]
fn strips_element_if_restore_fails() {
    // upstream: a getter that throws; here: a link `restore` cannot `.trim()`
    let rect1 = create("rectangle", json!({ "id": "r1", "boundElements": [] }));
    let rect2 = create(
        "rectangle",
        json!({ "id": "r2", "boundElements": [], "link": 42 }),
    );
    let restored = run_plain(&[rect1, rect2]);
    assert_eq!(restored.len(), 1);
    assert_eq!(restored[0].id, "r1");
}

#[test]
fn removes_imperceptibly_small_arrows() {
    let arrow = create("arrow", json!({ "points": [[0, 0], [0.02, 0.05]] }));
    let restored = run(&[arrow], opts(false, true));
    assert!(restored[0].is_deleted);
}

#[test]
fn keeps_imperceptibly_small_freedraw_and_lines() {
    let freedraw = create("freedraw", json!({ "points": [[0, 0], [0.0001, 0.0001]] }));
    let line = create("line", json!({ "points": [[0, 0], [0.0001, 0.0001]] }));
    let restored = run_plain(&[freedraw, line]);
    assert_eq!(restored.len(), 2);
    assert!(restored.iter().all(|e| !e.is_deleted));
}

#[test]
fn restores_loop_linears() {
    let pts = json!([[0, 0], [100, 100], [100, 200], [0, 0]]);
    let line = create("line", json!({ "points": pts }));
    let arrow = create("arrow", json!({ "points": pts, "x": 500, "y": 500 }));
    let restored = run_plain(&[line, arrow]);
    assert_eq!(restored[0].type_name(), "line");
    assert_eq!(json_of(&restored[0])["points"], pts);
    assert_eq!(restored[1].type_name(), "arrow");
    assert_eq!(json_of(&restored[1])["points"], pts);
}

#[test]
fn arrow_end_arrowhead_defaults() {
    // null stays null
    let arrow = create("arrow", json!({ "endArrowhead": null }));
    assert_eq!(
        json_of(&run_plain(&[arrow])[0])["endArrowhead"],
        Value::Null
    );
    // undefined becomes "arrow"
    let mut arrow = create("arrow", json!({}));
    arrow.as_object_mut().unwrap().shift_remove("endArrowhead");
    assert_eq!(
        json_of(&run_plain(&[arrow])[0])["endArrowhead"],
        json!("arrow")
    );
}

#[test]
fn line_points_not_an_array() {
    let line = create(
        "line",
        json!({ "width": 100, "height": 200, "points": "not an array" }),
    );
    assert_eq!(
        json_of(&run_plain(&[line])[0])["points"],
        json!([[0, 0], [100, 200]])
    );
}

#[test]
fn restores_only_valid_linear_points() {
    let line = create(
        "line",
        json!({ "x": 10, "y": 20, "width": 100, "height": 200,
                "points": [[2, 3], null, ["Infinity", 4], [5, 7], [null, 8], [9, null]] }),
    );
    let arrow = create(
        "arrow",
        json!({ "width": 100, "height": 200, "points": [[null, 0], ["Infinity", 4]] }),
    );
    let restored = run_plain(&[line, arrow]);
    let line = json_of(&restored[0]);
    assert_eq!(line["points"], json!([[0, 0], [3, 4]]));
    assert_eq!(
        (line["x"].clone(), line["y"].clone()),
        (json!(12), json!(23))
    );
    assert_eq!(
        (line["width"].clone(), line["height"].clone()),
        (json!(3), json!(4))
    );
    assert_eq!(json_of(&restored[1])["points"], json!([[0, 0], [100, 200]]));
}

#[test]
fn marks_extremely_large_linears_deleted() {
    let huge_line = create(
        "line",
        json!({ "x": 419048829414166i64, "y": 8484,
                "points": [[0, 0], [-302985021938436i64, 0], [-838097658820234i64, 30]] }),
    );
    let huge_arrow = create("arrow", json!({ "points": [[0, 0], [900000, 0]] }));
    let normal = create("line", json!({ "points": [[0, 0], [100, 200]] }));
    let restored = run_plain(&[huge_line, huge_arrow, normal]);
    for e in &restored[..2] {
        assert!(e.is_deleted);
        assert_eq!((e.width, e.height), (100.0, 100.0));
    }
    assert!(!restored[2].is_deleted);
    assert_eq!((restored[2].width, restored[2].height), (100.0, 200.0));
}

#[test]
fn line_points_are_rebased_to_the_first_point() {
    let l0 = create(
        "line",
        json!({ "width": 100, "height": 200, "x": 10, "y": 20, "points": [[0, 0], [1, 1]] }),
    );
    let l1 = create(
        "line",
        json!({ "width": 200, "height": 400, "x": 30, "y": 40, "points": [[3, 4], [5, 6]] }),
    );
    let restored = run_plain(&[l0, l1]);
    assert_eq!(json_of(&restored[0])["points"], json!([[0, 0], [1, 1]]));
    assert_eq!(json_of(&restored[1])["points"], json!([[0, 0], [2, 2]]));
    assert_eq!((restored[1].x, restored[1].y), (33.0, 44.0));
}

#[test]
fn restores_rectangle_ellipse_and_diamond() {
    let elements: Vec<Value> = ["rectangle", "ellipse", "diamond"]
        .iter()
        .enumerate()
        .map(|(i, t)| {
            create(
                t,
                json!({ "id": (i + 1).to_string(), "fillStyle": "cross-hatch", "strokeWidth": 2,
                        "strokeStyle": "dashed", "roughness": 2, "opacity": 10, "x": 10, "y": 20,
                        "strokeColor": "red", "backgroundColor": "blue", "width": 100, "height": 200,
                        "groupIds": ["1", "2", "3"], "roundness": { "type": 2 } }),
            )
        })
        .collect();
    let restored = run_plain(&elements);
    for (e, t) in restored.iter().zip(["rectangle", "ellipse", "diamond"]) {
        let out = json_of(e);
        assert_eq!(out["type"], json!(t));
        assert_eq!(out["fillStyle"], json!("cross-hatch"));
        assert_eq!(out["strokeStyle"], json!("dashed"));
        assert_eq!(out["roughness"], json!(2));
        assert_eq!(out["opacity"], json!(10));
        assert_eq!(out["strokeColor"], json!("red"));
        assert_eq!(out["backgroundColor"], json!("blue"));
        assert_eq!(out["groupIds"], json!(["1", "2", "3"]));
        assert_eq!(out["roundness"], json!({ "type": 2 }));
        assert_eq!(out["boundElements"], json!([]));
        assert_eq!(out["version"], json!(2));
    }
}

#[test]
fn bumps_versions_of_local_duplicates() {
    let mut env = DeterministicEnv::new(1);
    let m = TestMeasurer::new();
    let rectangle = create("rectangle", json!({ "id": "rect" }));
    let ellipse = create("ellipse", json!({ "id": "ell" }));
    let mut rectangle_modified = Element::from_json(rectangle.clone()).unwrap();
    mutate_element(&mut rectangle_modified, &mut env, |e| e.is_deleted = true); // version 2

    let mut restored = restore_elements(
        &[rectangle, ellipse],
        None,
        RestoreOptions::none(),
        &m,
        &mut env,
    );
    bump_element_versions(&mut restored, Some(&[rectangle_modified.clone()]), &mut env);
    assert_eq!(restored[0].id, "rect");
    assert_eq!(restored[0].version, rectangle_modified.version + 1);
    // the ellipse was re-indexed (version 2) only
    assert_eq!(restored[1].version, 2);
}

#[test]
fn bumps_versions_of_local_duplicates_with_same_version() {
    let mut env = DeterministicEnv::new(1);
    let m = TestMeasurer::new();
    let rectangle = create("rectangle", json!({ "id": "rect" }));
    let r1 = restore_elements(&[rectangle], None, RestoreOptions::none(), &m, &mut env).remove(0);
    let r2 =
        restore_elements(&[r1.to_json()], None, RestoreOptions::none(), &m, &mut env).remove(0);
    // restored once: +1 for the index; restoring again doesn't re-index
    assert_eq!(r1.version, 2);
    assert_eq!(
        (r1.version, r1.version_nonce),
        (r2.version, r2.version_nonce)
    );

    let mut m1 = r1.clone();
    mutate_element(&mut m1, &mut env, |e| e.width = 500.0);
    let mut m2 = r2.clone();
    mutate_element(&mut m2, &mut env, |e| e.width = 600.0);

    let mut restored =
        restore_elements(&[m1.to_json()], None, RestoreOptions::none(), &m, &mut env);
    bump_element_versions(&mut restored, Some(&[m2.clone()]), &mut env);
    assert_ne!(restored[0].version_nonce, m1.version_nonce);
    assert_eq!(restored[0].version, m2.version + 1);
}

// --- restoreAppState (persisted keys) -------------------------------------------

fn app_state(v: Value) -> JsonMap {
    v.as_object().unwrap().clone()
}

#[test]
fn app_state_defaults() {
    assert_eq!(
        Value::Object(restore_app_state(&JsonMap::new())),
        json!({ "gridSize": 20, "gridStep": 5, "gridModeEnabled": false,
                "viewBackgroundColor": "#ffffff", "lockedMultiSelections": {} })
    );
}

#[test]
fn app_state_keeps_supplied_values_and_normalizes_grid() {
    let restored = restore_app_state(&app_state(json!({
        "gridSize": 0.4, "gridStep": 1000, "gridModeEnabled": true,
        "viewBackgroundColor": "#000", "lockedMultiSelections": { "g": true },
        "zoom": { "value": 2 }, "theme": "dark", "name": "x",
    })));
    assert_eq!(
        Value::Object(restored),
        json!({ "gridSize": 1, "gridStep": 100, "gridModeEnabled": true,
                "viewBackgroundColor": "#000", "lockedMultiSelections": { "g": true } })
    );
    let restored = restore_app_state(&app_state(json!({ "gridSize": "big", "gridStep": 7.5 })));
    assert_eq!(restored["gridSize"], json!(20));
    assert_eq!(restored["gridStep"], json!(8));
}

// --- repairing bindings --------------------------------------------------------

#[test]
fn repairs_bound_label_order_and_fractional_index() {
    for container_type in ["arrow", "rectangle"] {
        let container = create(
            container_type,
            json!({ "id": "container", "index": "b2f", "boundElements": [{ "type": "text", "id": "label" }] }),
        );
        let label = create(
            "text",
            json!({ "id": "label", "index": "b2a", "containerId": "container" }),
        );
        let restored = run(&[label, container], opts(true, false));
        let ids: Vec<&str> = restored.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids, ["container", "label"]);
        assert_eq!(restored[0].index.as_deref(), Some("b2f"));
        assert!(restored[1].index.as_deref().unwrap() > restored[0].index.as_deref().unwrap());
    }
}

#[test]
fn strips_arrow_binding_if_repair_fails() {
    let container = create(
        "rectangle",
        json!({ "id": "box", "boundElements": [{ "type": "arrow", "id": "id-arrow01" }] }),
    );
    // invalid reference
    let arrow = create(
        "arrow",
        json!({ "id": "id-arrow01", "endBinding": { "elementId": 42 } }),
    );
    let restored = run_plain(&[arrow, container]);
    let out = json_of(&restored[0]);
    assert_eq!(out["id"], json!("id-arrow01"));
    assert_eq!(out["endBinding"], Value::Null);
    assert_eq!(out["startBinding"], Value::Null);
}

#[test]
fn repairs_container_bound_elements() {
    let container = create("rectangle", json!({ "id": "box", "boundElements": [] }));
    let text = create("text", json!({ "id": "t", "containerId": "box" }));

    let restored = run_plain(&[container.clone(), text.clone()]);
    assert_eq!(json_of(&restored[0])["boundElements"], json!([]));
    assert_eq!(json_of(&restored[1])["containerId"], json!("box"));

    let restored = run(&[container, text], opts(true, false));
    assert_eq!(
        json_of(&restored[0])["boundElements"],
        json!([{ "type": "text", "id": "t" }])
    );
    assert_eq!(json_of(&restored[1])["containerId"], json!("box"));
}

#[test]
fn repairs_container_id_of_bound_elements() {
    let text = create("text", json!({ "id": "t", "containerId": null }));
    let container = create(
        "rectangle",
        json!({ "id": "box", "boundElements": [{ "type": "text", "id": "t" }] }),
    );

    let restored = run_plain(&[container.clone(), text.clone()]);
    assert_eq!(json_of(&restored[1])["containerId"], Value::Null);

    let restored = run(&[container, text], opts(true, false));
    assert_eq!(
        json_of(&restored[0])["boundElements"],
        json!([{ "type": "text", "id": "t" }])
    );
    assert_eq!(json_of(&restored[1])["containerId"], json!("box"));
}

#[test]
fn ignores_deleted_bound_element() {
    let container = create("rectangle", json!({ "id": "box", "boundElements": [] }));
    let text = create(
        "text",
        json!({ "id": "t", "containerId": "box", "isDeleted": true }),
    );
    let restored = run_plain(&[container, text]);
    assert_eq!(json_of(&restored[0])["boundElements"], json!([]));
    assert_eq!(json_of(&restored[1])["containerId"], json!("box"));
}

#[test]
fn removes_bindings_of_deleted_elements() {
    let bindings = json!([{ "type": "text", "id": "deleted" }, { "type": "text", "id": "invisible" },
                          { "type": "text", "id": "non-existent" }]);
    let container = create(
        "rectangle",
        json!({ "id": "box", "boundElements": bindings }),
    );
    let deleted = create(
        "text",
        json!({ "id": "deleted", "containerId": "box", "isDeleted": true }),
    );
    let invisible = create(
        "text",
        json!({ "id": "invisible", "containerId": "box", "width": 0, "height": 0 }),
    );
    let input = [container, invisible, deleted];

    let restored = run(&input, opts(false, true));
    assert_eq!(json_of(&restored[0])["boundElements"], bindings);
    assert!(restored[1].is_deleted);

    let restored = run(&input, opts(true, true));
    assert_eq!(json_of(&restored[0])["boundElements"], json!([]));
    assert!(restored[1].is_deleted);
    assert_eq!(json_of(&restored[1])["containerId"], json!("box"));
    assert_eq!(json_of(&restored[2])["containerId"], json!("box"));
}

#[test]
fn removes_container_id_if_container_does_not_exist() {
    let text = create("text", json!({ "id": "t1", "containerId": "non-existent" }));
    let deleted = create(
        "text",
        json!({ "id": "t2", "containerId": "non-existent", "isDeleted": true }),
    );

    let restored = run_plain(&[text.clone(), deleted.clone()]);
    assert!(restored
        .iter()
        .all(|e| json_of(e)["containerId"] == json!("non-existent")));

    let restored = run(&[text, deleted], opts(true, false));
    assert!(restored
        .iter()
        .all(|e| json_of(e)["containerId"] == Value::Null));
}

#[test]
fn drops_a_malformed_container_id_without_a_container() {
    let text = create("text", json!({ "id": "t", "containerId": 5 }));
    let restored = run(&[text], opts(true, false));
    assert_eq!(json_of(&restored[0])["containerId"], Value::Null);
}

// --- restoreLibraryItems -----------------------------------------------------------

#[test]
fn library_items_accept_missing_creation_metadata() {
    let mut legacy = create("rectangle", json!({ "id": "a" }));
    legacy.as_object_mut().unwrap().shift_remove("created");
    let elements = json!([
        legacy,
        create("rectangle", json!({ "id": "b", "created": 123 })),
        create("rectangle", json!({ "id": "c", "created": null }))
    ]);
    let current = json!({ "id": "library-item", "status": "unpublished", "created": 456, "elements": elements });

    for item in [elements.clone(), current] {
        let mut env = DeterministicEnv::new(1);
        let items = restore_library_items(
            std::slice::from_ref(&item),
            "unpublished",
            &TestMeasurer::new(),
            &mut env,
        );
        assert_eq!(items.len(), 1);
        let created: Vec<Value> = items[0]
            .elements
            .iter()
            .map(|e| json_of(e)["created"].clone())
            .collect();
        assert_eq!(created, [Value::Null, json!(123), Value::Null]);
        let ids: Vec<&str> = items[0].elements.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids, ["a", "b", "c"]);
        if item.is_object() {
            assert_eq!(items[0].props["created"], json!(456));
        }
    }
}

// --- helpers and entry points -------------------------------------------------------

#[test]
fn normalizes_fixed_points() {
    assert_eq!(normalize_fixed_point([0.5, 0.5]), [0.5001, 0.5001]);
    assert_eq!(normalize_fixed_point([0.50005, 0.2]), [0.5001, 0.2]);
    assert_eq!(normalize_fixed_point([20.0, -20.0]), [10.0, -10.0]);
    assert_eq!(normalize_fixed_point([f64::NAN, 0.0]), [0.5001, 0.5001]);
}

#[test]
fn restore_and_load_scene() {
    let file = json!({
        "type": "excalidraw", "version": 2, "source": "test",
        "elements": [create("rectangle", json!({ "id": "r" })), { "type": "selection" }],
        "appState": { "viewBackgroundColor": "#123456", "zoom": 3 },
        "files": { "f": { "id": "f" } },
    });
    let text = serde_json::to_string(&file).unwrap();
    let mut env = DeterministicEnv::new(1);
    let scene = load_scene(
        text.as_bytes(),
        None,
        RestoreOptions::default(),
        &TestMeasurer::new(),
        &mut env,
    )
    .unwrap();
    assert_eq!(scene.elements.len(), 1);
    assert_eq!(scene.elements[0].index.as_deref(), Some("a0"));
    assert_eq!(scene.app_state["viewBackgroundColor"], json!("#123456"));
    assert!(scene.app_state.get("zoom").is_none());
    assert_eq!(scene.files["f"], json!({ "id": "f" }));
    assert_eq!(scene.source.as_deref(), Some("test"));

    let raw = RawScene::parse(&text).unwrap();
    let mut env2 = DeterministicEnv::new(1);
    assert_eq!(
        restore(
            raw,
            None,
            RestoreOptions::default(),
            &TestMeasurer::new(),
            &mut env2
        ),
        scene
    );

    assert!(load_scene(
        b"not a scene",
        None,
        RestoreOptions::default(),
        &TestMeasurer::new(),
        &mut env
    )
    .is_err());
}
