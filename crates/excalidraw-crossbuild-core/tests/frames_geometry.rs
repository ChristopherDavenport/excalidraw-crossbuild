//! Port of the frame-membership tests of
//! `packages/excalidraw/tests/element/frame.test.tsx` that assert on element
//! data. The UI gestures they drive (`mouse.downAt`, `moveTo`, `up`) are
//! replaced by the calls the editor makes: `dragSelectedElements` then
//! [`update_frame_membership_after_drag`] for a drag,
//! [`update_frame_membership_after_resize`] for a resize,
//! [`add_elements_in_new_frame`] for a new frame and
//! [`get_top_layer_frame_at_scene_coords`] for the frame a new element is
//! drawn in.
//!
//! Not ported: the clip (`shouldApplyFrameClip`), highlight, z-order preview
//! and export tests (rendering), the `it.skip` tests, and the arrow tests
//! (they drive the linear editor and the stats panel).

use std::collections::BTreeSet;

use excalidraw_crossbuild_core::actions::frame::{
    add_elements_in_new_frame, update_frame_membership_after_drag,
    update_frame_membership_after_resize,
};
use excalidraw_crossbuild_core::actions::new_element::{
    new_element, new_frame_element, ElementOpts, GenericElementType,
};
use excalidraw_crossbuild_core::actions::{select_groups_for_selected_elements, ElementsState};
use excalidraw_crossbuild_core::env::DeterministicEnv;
use excalidraw_crossbuild_core::geometry::frame::{
    element_overlaps_with_frame, get_top_layer_frame_at_scene_coords, HitTestContext,
    TopLayerFrameOptions,
};
use excalidraw_crossbuild_core::geometry::type_checks::ElementsMap;
use excalidraw_crossbuild_core::geometry::{drag_selected_elements, get_selected_element_ids};
use excalidraw_crossbuild_core::model::Element;
use excalidraw_crossbuild_core::text::measurements::TestMeasurer;

/// `API.createElement` defaults: `y = x`, `width = 100`, `height = width`.
fn opts(id: &str, x: f64, y: f64, width: f64, height: f64) -> ElementOpts {
    ElementOpts {
        id: Some(id.to_owned()),
        ..ElementOpts::rect(x, y, width, height)
    }
}

fn rect(env: &mut DeterministicEnv, o: ElementOpts) -> Element {
    new_element(GenericElementType::Rectangle, &o, env)
}

fn frame(env: &mut DeterministicEnv, o: ElementOpts) -> Element {
    new_frame_element(&o, None, env)
}

/// The `frame` of the `beforeEach`: `{id: "id0", type: "frame", x: 0,
/// width: 150}`.
fn default_frame(env: &mut DeterministicEnv) -> Element {
    frame(env, opts("id0", 0.0, 0.0, 150.0, 150.0))
}

fn get<'a>(elements: &'a [Element], id: &str) -> &'a Element {
    elements.iter().find(|e| e.id == id).unwrap()
}

fn frame_id<'a>(elements: &'a [Element], id: &str) -> Option<&'a str> {
    get(elements, id).frame_id.as_deref()
}

fn state(selected: &[&str], editing_group_id: Option<&str>, elements: &[Element]) -> ElementsState {
    let base = ElementsState {
        selected_element_ids: selected.iter().map(|s| (*s).to_owned()).collect(),
        selected_group_ids: Default::default(),
        editing_group_id: editing_group_id.map(str::to_owned),
        selected_linear_element: None,
    };
    select_groups_for_selected_elements(&base, elements)
}

/// Drags the selection (`ids`, with their groups unless a group is edited)
/// so that the pointer goes from `from` to `to`, then drops it at `to`.
/// Returns whether the drop left the edited group.
fn drag(
    elements: &mut Vec<Element>,
    ids: &[&str],
    editing_group_id: Option<&str>,
    from: [f64; 2],
    to: [f64; 2],
    env: &mut DeterministicEnv,
) -> bool {
    let selection = state(ids, editing_group_id, elements);
    let original: Vec<Element> = elements.iter().filter(|e| !e.is_deleted).cloned().collect();
    let refs: Vec<&str> = selection
        .selected_element_ids
        .iter()
        .map(String::as_str)
        .collect();
    let selected = get_selected_element_ids(elements, &refs);
    drag_selected_elements(
        elements,
        &original,
        &selected,
        [to[0] - from[0], to[1] - from[1]],
        [0.0, 0.0],
        None,
        &TestMeasurer::new(),
        env,
    );
    update_frame_membership_after_drag(elements, &selection, to, &HitTestContext::default(), env)
        .unwrap()
        .exited_editing_group
}

fn center(e: &Element) -> [f64; 2] {
    [e.x + e.width / 2.0, e.y + e.height / 2.0]
}

/// The frame a new element drawn from `point` joins.
fn frame_at(elements: &[Element], point: [f64; 2]) -> Option<String> {
    get_top_layer_frame_at_scene_coords(
        elements,
        point,
        TopLayerFrameOptions::default(),
        &HitTestContext::default(),
    )
    .map(|i| elements[i].id.clone())
}

fn cover(env: &mut DeterministicEnv) -> Element {
    rect(
        env,
        ElementOpts {
            background_color: "#ffc9c9".into(),
            ..opts("cover", 10.0, 10.0, 80.0, 80.0)
        },
    )
}

/// it("should treat an element fully containing a frame as overlapping the
/// frame")
#[test]
fn element_fully_containing_a_frame_overlaps_it() {
    let mut env = DeterministicEnv::new(1);
    let containing = rect(&mut env, opts("containing", -50.0, -50.0, 250.0, 250.0));
    let frame = default_frame(&mut env);
    let elements = vec![containing, frame];
    assert!(element_overlaps_with_frame(
        &elements[0],
        &elements[1],
        ElementsMap::new(&elements)
    ));
}

/// it("should add a group a new frame matches edge to edge")
#[test]
fn new_frame_adds_a_group_it_matches_edge_to_edge() {
    let mut env = DeterministicEnv::new(1);
    // a hair outside, as snapping the frame to it leaves it
    let mut elements: Vec<Element> = [("a", 100.0 - 1e-8, 100.0), ("b", 200.0, 100.0 + 1e-8)]
        .into_iter()
        .map(|(id, x, width)| {
            rect(
                &mut env,
                ElementOpts {
                    stroke_width: 4.0,
                    group_ids: vec!["group".into()],
                    ..opts(id, x, 100.0, width, 100.0)
                },
            )
        })
        .collect();
    // the frame drawn from (100, 100) to (300, 200)
    elements.push(frame(&mut env, opts("frame", 100.0, 100.0, 200.0, 100.0)));

    add_elements_in_new_frame(&mut elements, "frame", &mut env).unwrap();

    assert_eq!(frame_id(&elements, "a"), Some("frame"));
    assert_eq!(frame_id(&elements, "b"), Some("frame"));
}

/// it("should add a group a resized frame matches edge to edge")
#[test]
fn resized_frame_adds_a_group_it_matches_edge_to_edge() {
    let mut env = DeterministicEnv::new(1);
    // the frame after its corner is dragged to (250, 100)
    let mut elements = vec![frame(&mut env, opts("id0", 0.0, 0.0, 250.0, 100.0))];
    for (id, x, width) in [("a", 160.0, 40.0), ("b", 200.0, 50.0 + 1e-8)] {
        elements.push(rect(
            &mut env,
            ElementOpts {
                group_ids: vec!["group".into()],
                ..opts(id, x, 0.0, width, 100.0)
            },
        ));
    }

    let selection = state(&["id0"], None, &elements);
    update_frame_membership_after_resize(&mut elements, &selection, &mut env).unwrap();

    assert_eq!(frame_id(&elements, "a"), Some("id0"));
    assert_eq!(frame_id(&elements, "b"), Some("id0"));
}

/// it("should not add a newly created element to a frame behind a non-frame
/// element")
#[test]
fn new_element_does_not_join_a_frame_behind_a_non_frame_element() {
    let mut env = DeterministicEnv::new(1);
    let elements = vec![default_frame(&mut env), cover(&mut env)];
    assert_eq!(frame_at(&elements, [20.0, 20.0]), None);
}

/// it("should add a newly created element to a frame over a non-frame
/// element")
#[test]
fn new_element_joins_a_frame_over_a_non_frame_element() {
    let mut env = DeterministicEnv::new(1);
    let elements = vec![cover(&mut env), default_frame(&mut env)];
    assert_eq!(frame_at(&elements, [20.0, 20.0]).as_deref(), Some("id0"));
}

/// it("should add a newly created element to a frame behind another frame")
#[test]
fn new_element_joins_a_frame_behind_a_locked_frame() {
    let mut env = DeterministicEnv::new(1);
    let locked = frame(
        &mut env,
        ElementOpts {
            locked: true,
            ..opts("lockedFrame", 10.0, 10.0, 80.0, 80.0)
        },
    );
    let elements = vec![default_frame(&mut env), locked];
    assert_eq!(frame_at(&elements, [20.0, 20.0]).as_deref(), Some("id0"));
}

/// `dragElementIntoFrame(frame, element)`: from the element's center to the
/// frame's.
fn drag_element_into_frame(
    elements: &mut Vec<Element>,
    frame_id: &str,
    element_id: &str,
    env: &mut DeterministicEnv,
) {
    let from = center(get(elements, element_id));
    let to = center(get(elements, frame_id));
    drag(elements, &[element_id], None, from, to, env);
}

/// describe("dragging elements into the frame"): it("should add a dragged
/// element fully containing the frame")
#[test]
fn dragged_element_fully_containing_the_frame_joins_it() {
    let mut env = DeterministicEnv::new(1);
    let containing = rect(&mut env, opts("containing", 220.0, 20.0, 300.0, 300.0));
    let mut elements = vec![default_frame(&mut env), containing];

    drag_element_into_frame(&mut elements, "id0", "containing", &mut env);

    assert_eq!(frame_id(&elements, "containing"), Some("id0"));
}

/// it("should drag an element into a frame")
#[test]
fn dragged_element_joins_the_frame() {
    let mut env = DeterministicEnv::new(1);
    let rect2 = rect(&mut env, opts("id2", 200.0, 200.0, 50.0, 50.0));
    let mut elements = vec![rect2, default_frame(&mut env)];

    drag_element_into_frame(&mut elements, "id0", "id2", &mut env);

    assert_eq!(frame_id(&elements, "id2"), Some("id0"));
}

/// it("should move an element dragged from one frame into another")
#[test]
fn element_dragged_from_one_frame_into_another_moves() {
    let mut env = DeterministicEnv::new(1);
    let frame0 = default_frame(&mut env);
    let child = rect(
        &mut env,
        ElementOpts {
            frame_id: Some("id0".into()),
            ..opts("frameChild", 50.0, 50.0, 20.0, 20.0)
        },
    );
    let other = frame(&mut env, opts("otherFrame", 300.0, 0.0, 150.0, 150.0));
    let mut elements = vec![frame0, child, other];

    drag_element_into_frame(&mut elements, "otherFrame", "frameChild", &mut env);

    assert_eq!(frame_id(&elements, "frameChild"), Some("otherFrame"));
}

/// it("should not drag an element into a frame behind a non-frame element")
#[test]
fn element_dragged_onto_a_frame_behind_a_non_frame_element_stays_out() {
    let mut env = DeterministicEnv::new(1);
    let rect2 = rect(&mut env, opts("id2", 200.0, 200.0, 50.0, 50.0));
    let mut elements = vec![default_frame(&mut env), cover(&mut env), rect2];

    let from = center(get(&elements, "id2"));
    drag(&mut elements, &["id2"], None, from, [20.0, 20.0], &mut env);

    assert_eq!(frame_id(&elements, "id2"), None);
}

/// it("should drag an element into a frame over a non-frame element")
#[test]
fn element_dragged_onto_a_frame_over_a_non_frame_element_joins_it() {
    let mut env = DeterministicEnv::new(1);
    let rect2 = rect(&mut env, opts("id2", 200.0, 200.0, 50.0, 50.0));
    let mut elements = vec![cover(&mut env), rect2, default_frame(&mut env)];

    let from = center(get(&elements, "id2"));
    drag(&mut elements, &["id2"], None, from, [20.0, 20.0], &mut env);

    assert_eq!(frame_id(&elements, "id2"), Some("id0"));
}

/// it("should keep dragging a frame child over a non-frame element above its
/// frame")
#[test]
fn frame_child_dragged_over_a_non_frame_element_above_its_frame_stays() {
    let mut env = DeterministicEnv::new(1);
    let child = rect(
        &mut env,
        ElementOpts {
            frame_id: Some("id0".into()),
            ..opts("frameChild", 100.0, 20.0, 20.0, 20.0)
        },
    );
    let mut elements = vec![child, default_frame(&mut env), cover(&mut env)];

    let from = center(get(&elements, "frameChild"));
    drag(
        &mut elements,
        &["frameChild"],
        None,
        from,
        [20.0, 20.0],
        &mut env,
    );

    assert_eq!(frame_id(&elements, "frameChild"), Some("id0"));
}

fn group_ids<'a>(elements: &'a [Element], id: &str) -> Vec<&'a str> {
    get(elements, id)
        .group_ids
        .iter()
        .map(String::as_str)
        .collect()
}

/// it("should keep group intact when dragging a member within the same frame
/// while editing group")
#[test]
fn edited_group_stays_intact_when_a_member_moves_within_its_frame() {
    let mut env = DeterministicEnv::new(1);
    let container = frame(&mut env, opts("frame", 0.0, 0.0, 300.0, 300.0));
    let member = |env: &mut DeterministicEnv, id: &str, x: f64| {
        rect(
            env,
            ElementOpts {
                group_ids: vec!["g1".into()],
                frame_id: Some("frame".into()),
                ..opts(id, x, x, 50.0, 50.0)
            },
        )
    };
    let rect_a = member(&mut env, "a", 20.0);
    let rect_b = member(&mut env, "b", 100.0);
    let mut elements = vec![rect_a, rect_b, container];

    let from = center(get(&elements, "b"));
    let exited = drag(
        &mut elements,
        &["b"],
        Some("g1"),
        from,
        [150.0, 150.0],
        &mut env,
    );

    assert_eq!(frame_id(&elements, "a"), Some("frame"));
    assert_eq!(frame_id(&elements, "b"), Some("frame"));
    assert_eq!(group_ids(&elements, "a"), ["g1"]);
    assert_eq!(group_ids(&elements, "b"), ["g1"]);
    assert!(!exited);
}

/// it("should remove a group member from its group when dragging it into a
/// different frame while editing group")
#[test]
fn edited_group_member_dragged_into_another_frame_leaves_the_group() {
    let mut env = DeterministicEnv::new(1);
    let frame1 = frame(&mut env, opts("frame1", 0.0, 0.0, 200.0, 200.0));
    let frame2 = frame(&mut env, opts("frame2", 300.0, 0.0, 200.0, 200.0));
    let member = |env: &mut DeterministicEnv, id: &str, x: f64| {
        rect(
            env,
            ElementOpts {
                group_ids: vec!["g1".into()],
                frame_id: Some("frame1".into()),
                ..opts(id, x, x, 50.0, 50.0)
            },
        )
    };
    let rect_a = member(&mut env, "a", 20.0);
    let rect_b = member(&mut env, "b", 100.0);
    let mut elements = vec![rect_a, rect_b, frame1, frame2];

    let from = center(get(&elements, "b"));
    let exited = drag(
        &mut elements,
        &["b"],
        Some("g1"),
        from,
        [350.0, 50.0],
        &mut env,
    );

    assert_eq!(frame_id(&elements, "a"), Some("frame1"));
    assert_eq!(frame_id(&elements, "b"), Some("frame2"));
    assert!(group_ids(&elements, "a").is_empty());
    assert!(group_ids(&elements, "b").is_empty());
    assert!(exited);
}

/// it("should remove a group member from its group when dragging it from
/// outside into a frame while editing group")
#[test]
fn edited_group_member_dragged_from_outside_into_a_frame_leaves_the_group() {
    let mut env = DeterministicEnv::new(1);
    let container = frame(&mut env, opts("frame", 300.0, 0.0, 200.0, 200.0));
    let member = |env: &mut DeterministicEnv, id: &str, x: f64| {
        rect(
            env,
            ElementOpts {
                group_ids: vec!["g1".into()],
                ..opts(id, x, x, 50.0, 50.0)
            },
        )
    };
    let rect_a = member(&mut env, "a", 20.0);
    let rect_b = member(&mut env, "b", 100.0);
    let mut elements = vec![rect_a, rect_b, container];

    let from = center(get(&elements, "b"));
    let exited = drag(
        &mut elements,
        &["b"],
        Some("g1"),
        from,
        [350.0, 50.0],
        &mut env,
    );

    assert_eq!(frame_id(&elements, "a"), None);
    assert_eq!(frame_id(&elements, "b"), Some("frame"));
    assert!(group_ids(&elements, "a").is_empty());
    assert!(group_ids(&elements, "b").is_empty());
    assert!(exited);
}

/// Not upstream: a frame child dragged out of every frame leaves its frame,
/// one dropped back in its frame stays.
#[test]
fn child_dragged_out_of_its_frame_leaves_it() {
    let mut env = DeterministicEnv::new(1);
    let child = rect(
        &mut env,
        ElementOpts {
            frame_id: Some("id0".into()),
            ..opts("child", 20.0, 20.0, 30.0, 30.0)
        },
    );
    let mut elements = vec![child, default_frame(&mut env)];

    drag(
        &mut elements,
        &["child"],
        None,
        [35.0, 35.0],
        [60.0, 60.0],
        &mut env,
    );
    assert_eq!(frame_id(&elements, "child"), Some("id0"));

    drag(
        &mut elements,
        &["child"],
        None,
        [60.0, 60.0],
        [460.0, 60.0],
        &mut env,
    );
    assert_eq!(frame_id(&elements, "child"), None);

    let ids: BTreeSet<&str> = elements.iter().map(|e| e.id.as_str()).collect();
    assert_eq!(ids.len(), 2);
}
