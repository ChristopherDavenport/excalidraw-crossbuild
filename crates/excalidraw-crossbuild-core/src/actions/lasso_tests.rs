//! Ported from `packages/excalidraw/tests/lasso.test.tsx`: the
//! "Box selection mode (through the lasso tool)" block and the
//! "respects boxSelectionMode" case of "Special cases".

use serde_json::{json, Value};

use super::*;

fn el(mut v: Value) -> Element {
    // `API.createElement` defaults the test relies on
    let o = v.as_object_mut().unwrap();
    o.entry("angle").or_insert(json!(0));
    o.entry("groupIds").or_insert(json!([]));
    o.entry("strokeWidth").or_insert(json!(2));
    o.entry("roughness").or_insert(json!(1));
    o.entry("seed").or_insert(json!(1));
    Element::from_json(v).unwrap()
}

fn rect(id: &str, x: f64, y: f64, w: f64, h: f64) -> Element {
    el(json!({"type": "rectangle", "id": id, "x": x, "y": y, "width": w, "height": h}))
}

fn pts(points: &[[f64; 2]]) -> Vec<Point> {
    points.to_vec()
}

/// `drawLasso(points)`: `startPath`, `addPointToPath` for the rest, `endPath`.
fn draw_lasso(
    elements: &[Element],
    points: &[Point],
    mode: BoxSelectionMode,
    state: &mut ElementsState,
) -> Vec<String> {
    let mut session = LassoSession::start(points[0], false, state);
    for &p in &points[1..] {
        session.add_point(p, false, elements, elements, 1.0, mode, state);
    }
    session.end();
    state.selected_element_ids.iter().cloned().collect()
}

fn selected(elements: &[Element], points: &[Point], mode: BoxSelectionMode) -> Vec<String> {
    draw_lasso(elements, points, mode, &mut ElementsState::default())
}

const CONTAIN: BoxSelectionMode = BoxSelectionMode::Contain;
const OVERLAP: BoxSelectionMode = BoxSelectionMode::Overlap;

#[test]
fn respects_box_selection_mode() {
    let elements = vec![
        rect("rect1", 100.0, 100.0, 50.0, 50.0),
        rect("rect2", 300.0, 300.0, 50.0, 50.0),
    ];
    let start = [80.0, 80.0];
    let path: Vec<Point> = [
        [0.0, 0.0],
        [100.0, 0.0],
        [240.0, 240.0],
        [240.0, 320.0],
        [0.0, 320.0],
        [0.0, 0.0],
    ]
    .iter()
    .map(|p| [start[0] + p[0], start[1] + p[1]])
    .collect();
    let mut all = vec![start];
    all.extend(path);
    let overlap = selected(&elements, &all, OVERLAP);
    assert!(overlap.contains(&"rect1".to_owned()));
    assert!(overlap.contains(&"rect2".to_owned()));
    let contain = selected(&elements, &all, CONTAIN);
    assert!(contain.contains(&"rect1".to_owned()));
    assert!(!contain.contains(&"rect2".to_owned()));
}

fn enclosed_and_crossed() -> (Vec<Element>, Vec<Point>) {
    (
        vec![
            rect("enclosed", 100.0, 100.0, 50.0, 50.0),
            rect("crossed", 300.0, 100.0, 50.0, 50.0),
        ],
        pts(&[
            [80.0, 80.0],
            [320.0, 80.0],
            [320.0, 220.0],
            [80.0, 220.0],
            [80.0, 80.0],
        ]),
    )
}

#[test]
fn selects_only_enclosed_elements_in_contain_mode() {
    let (elements, lasso) = enclosed_and_crossed();
    assert_eq!(selected(&elements, &lasso, CONTAIN), ["enclosed"]);
}

#[test]
fn selects_intersected_elements_as_well_in_overlap_mode() {
    let (elements, lasso) = enclosed_and_crossed();
    assert_eq!(
        selected(&elements, &lasso, OVERLAP),
        ["crossed", "enclosed"]
    );
}

#[test]
fn does_not_treat_an_element_as_contained_when_the_lasso_cuts_through_it() {
    let elements = vec![rect("rect", 100.0, 100.0, 50.0, 50.0)];
    let lasso = pts(&[
        [80.0, 80.0],
        [120.0, 80.0],
        [120.0, 125.0],
        [130.0, 125.0],
        [130.0, 80.0],
        [170.0, 80.0],
        [170.0, 170.0],
        [80.0, 170.0],
        [80.0, 80.0],
    ]);
    assert!(selected(&elements, &lasso, CONTAIN).is_empty());
    assert_eq!(selected(&elements, &lasso, OVERLAP), ["rect"]);
}

#[test]
fn does_not_select_a_container_whose_label_alone_is_enclosed() {
    let elements = vec![
        el(json!({
            "type": "rectangle", "id": "container", "x": 100, "y": 100,
            "width": 200, "height": 100,
            "boundElements": [{"type": "text", "id": "label"}],
        })),
        el(json!({
            "type": "text", "id": "label", "x": 140, "y": 130,
            "width": 80, "height": 25, "containerId": "container",
            "text": "label", "originalText": "label",
            "fontSize": 20, "fontFamily": 5, "lineHeight": 1.25,
            "textAlign": "center", "verticalAlign": "middle",
        })),
    ];
    let lasso = pts(&[
        [130.0, 120.0],
        [230.0, 120.0],
        [230.0, 165.0],
        [130.0, 165.0],
        [130.0, 120.0],
    ]);
    assert!(selected(&elements, &lasso, CONTAIN).is_empty());
    assert_eq!(selected(&elements, &lasso, OVERLAP), ["container"]);
}

fn group_members() -> Vec<Element> {
    vec![
        el(
            json!({"type": "rectangle", "id": "member1", "x": 100, "y": 100,
            "width": 50, "height": 50, "groupIds": ["group"]}),
        ),
        el(
            json!({"type": "rectangle", "id": "member2", "x": 300, "y": 100,
            "width": 50, "height": 50, "groupIds": ["group"]}),
        ),
    ]
}

const GROUP_LASSO: [[f64; 2]; 5] = [
    [80.0, 80.0],
    [200.0, 80.0],
    [200.0, 200.0],
    [80.0, 200.0],
    [80.0, 80.0],
];

#[test]
fn selects_nothing_in_contain_mode_as_the_group_is_not_complete() {
    assert!(selected(&group_members(), &GROUP_LASSO, CONTAIN).is_empty());
}

#[test]
fn selects_the_whole_group_in_overlap_mode() {
    let mut state = ElementsState::default();
    let ids = draw_lasso(&group_members(), &GROUP_LASSO, OVERLAP, &mut state);
    assert_eq!(ids, ["member1", "member2"]);
    assert_eq!(state.selected_group_ids.get("group"), Some(&true));
}

#[test]
fn selects_the_whole_group_once_all_its_members_are_enclosed() {
    let lasso = pts(&[
        [80.0, 80.0],
        [400.0, 80.0],
        [400.0, 200.0],
        [80.0, 200.0],
        [80.0, 80.0],
    ]);
    assert_eq!(
        selected(&group_members(), &lasso, CONTAIN),
        ["member1", "member2"]
    );
}

#[test]
fn contains_an_element_whose_frame_clipped_part_is_enclosed() {
    let elements = vec![
        el(json!({"type": "frame", "id": "frame", "x": 0, "y": 0, "width": 200, "height": 200})),
        el(
            json!({"type": "rectangle", "id": "overflowing", "x": 150, "y": 50,
            "width": 100, "height": 50, "frameId": "frame"}),
        ),
    ];
    let lasso = pts(&[
        [140.0, 40.0],
        [210.0, 40.0],
        [210.0, 110.0],
        [140.0, 110.0],
        [140.0, 40.0],
    ]);
    assert_eq!(selected(&elements, &lasso, CONTAIN), ["overflowing"]);
}

#[test]
fn contains_elements_without_an_outline_such_as_a_freedraw_dot() {
    let elements = vec![el(json!({
        "type": "freedraw", "id": "dot", "x": 100, "y": 100,
        "width": 0, "height": 0, "points": [[0, 0]], "pressures": [],
        "simulatePressure": true,
    }))];
    let lasso = pts(&[
        [80.0, 80.0],
        [120.0, 80.0],
        [120.0, 120.0],
        [80.0, 120.0],
        [80.0, 80.0],
    ]);
    assert_eq!(selected(&elements, &lasso, CONTAIN), ["dot"]);
}

#[test]
fn contains_elements_whose_outline_lies_exactly_on_the_lasso_path() {
    let elements = vec![rect("rect", 100.0, 100.0, 50.0, 50.0)];
    let lassos: [(&str, [[f64; 2]; 4]); 4] = [
        (
            "right",
            [[80.0, 80.0], [150.0, 80.0], [150.0, 200.0], [80.0, 200.0]],
        ),
        (
            "left",
            [[100.0, 80.0], [200.0, 80.0], [200.0, 200.0], [100.0, 200.0]],
        ),
        (
            "top",
            [[80.0, 100.0], [200.0, 100.0], [200.0, 200.0], [80.0, 200.0]],
        ),
        (
            "bottom",
            [[80.0, 50.0], [200.0, 50.0], [200.0, 150.0], [80.0, 150.0]],
        ),
    ];
    for (side, lasso) in lassos {
        let mut path = lasso.to_vec();
        path.push(lasso[0]);
        assert_eq!(
            (side, selected(&elements, &path, CONTAIN)),
            (side, vec!["rect".to_owned()])
        );
    }
}

// Not in upstream's tests: the `LassoTrail` behaviors around the computation.

#[test]
fn shift_keeps_the_previous_selection() {
    let (elements, lasso) = enclosed_and_crossed();
    let mut state = ElementsState::default();
    state.selected_element_ids.insert("crossed".to_owned());
    let mut session = LassoSession::start(lasso[0], true, &mut state);
    for &p in &lasso[1..] {
        session.add_point(p, true, &elements, &elements, 1.0, CONTAIN, &mut state);
    }
    assert_eq!(session.path().len(), lasso.len());
    let ids: Vec<_> = state.selected_element_ids.iter().cloned().collect();
    assert_eq!(ids, ["crossed", "enclosed"]);
}

#[test]
fn start_without_shift_clears_the_selection() {
    let mut state = ElementsState::default();
    state.selected_element_ids.insert("x".to_owned());
    let _ = LassoSession::start([0.0, 0.0], false, &mut state);
    assert!(state.selected_element_ids.is_empty());
}

#[test]
fn selecting_a_frame_drops_its_children() {
    let elements = vec![
        el(
            json!({"type": "frame", "id": "frame", "x": 100, "y": 100, "width": 100, "height": 100}),
        ),
        el(
            json!({"type": "rectangle", "id": "child", "x": 120, "y": 120,
            "width": 20, "height": 20, "frameId": "frame"}),
        ),
    ];
    let lasso = pts(&[
        [80.0, 80.0],
        [300.0, 80.0],
        [300.0, 300.0],
        [80.0, 300.0],
        [80.0, 80.0],
    ]);
    assert_eq!(selected(&elements, &lasso, CONTAIN), ["frame"]);
}

#[test]
fn a_lone_linear_element_opens_the_line_editor() {
    let elements = vec![el(json!({
        "type": "line", "id": "line", "x": 100, "y": 100, "width": 50, "height": 0,
        "points": [[0, 0], [50, 0]],
    }))];
    let lasso = pts(&[
        [80.0, 80.0],
        [200.0, 80.0],
        [200.0, 200.0],
        [80.0, 200.0],
        [80.0, 80.0],
    ]);
    let mut state = ElementsState::default();
    assert_eq!(draw_lasso(&elements, &lasso, CONTAIN, &mut state), ["line"]);
    assert_eq!(
        state.selected_linear_element.map(|l| l.element_id),
        Some("line".to_owned())
    );
}
