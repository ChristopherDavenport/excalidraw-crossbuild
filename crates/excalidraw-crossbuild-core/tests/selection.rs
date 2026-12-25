//! Port of the selection tests of `packages/excalidraw/tests/selection.test.tsx`
//! and `move.test.tsx` that assert on data (selected ids, groups, the edited
//! group). The UI gestures they drive (`mouse.downAt`, `move`, `moveTo`,
//! `up`, `clickAt`, `doubleClickAt`) become the calls the editor makes:
//! [`handle_selection_on_pointer_down`], [`handle_selection_on_pointer_move`],
//! [`handle_selection_on_pointer_up`] and [`handle_double_click_on_group`];
//! `h.app.selection.*` become the [`app_selection`] functions.
//!
//! Not ported:
//! - what isn't modeled: the lasso, the line editor (`selectedLinearElement`),
//!   the link popup, cropping, embeds, text editing, the element link
//!   selector, Escape, hints and cursors, render counts and snapshots;
//! - resizing and the alt-click on a resize handle (the caller handles
//!   transform handles before the selection tool);
//! - "selectedElementIds stability" (object identity);
//! - "should not select rotated text when the selection box only overlaps
//!   its axis-aligned bounds" (`API.createElement` sizes the text 100x100
//!   without measuring it; `new_text_element` measures);
//! - "records the change for undo with captureUpdate" (history is the
//!   caller's).
//!
//! The drags of `move.test.tsx` are checked up to what the selection tool
//! decides: the move is a drag and the selection stays.

use excalidraw_crossbuild_core::actions::app_selection::{self, SelectOptions};
use excalidraw_crossbuild_core::actions::new_element::{
    new_arrow_element, new_element, new_frame_element, new_free_draw_element, new_image_element,
    new_line_element, new_text_element, ArrowOpts, ElementOpts, GenericElementType, ImageOpts,
    TextOpts,
};
use excalidraw_crossbuild_core::actions::selection::{
    get_elements_within_selection, BoxSelectionMode,
};
use excalidraw_crossbuild_core::actions::selection_tool::{
    action_select_all, handle_double_click_on_group, handle_selection_on_pointer_down,
    handle_selection_on_pointer_move, handle_selection_on_pointer_up, SelectionModifiers,
    SelectionPointerDown, SelectionPointerMove,
};
use excalidraw_crossbuild_core::actions::{select_groups_for_selected_elements, ElementsState};
use excalidraw_crossbuild_core::env::DeterministicEnv;
use excalidraw_crossbuild_core::geometry::bounds::get_element_bounds;
use excalidraw_crossbuild_core::geometry::frame::{get_element_line_segments, HitTestContext};
use excalidraw_crossbuild_core::geometry::math::point_rotate_rads;
use excalidraw_crossbuild_core::geometry::type_checks::ElementsMap;
use excalidraw_crossbuild_core::model::{
    roundness_type, BoundElement, BoundElementType, Element, Roundness,
};
use excalidraw_crossbuild_core::text::measurements::TestMeasurer;

const NONE: SelectionModifiers = SelectionModifiers {
    shift: false,
    ctrl_or_cmd: false,
    alt: false,
};
const SHIFT: SelectionModifiers = SelectionModifiers {
    shift: true,
    ..NONE
};
const CTRL: SelectionModifiers = SelectionModifiers {
    ctrl_or_cmd: true,
    ..NONE
};
const ALT: SelectionModifiers = SelectionModifiers { alt: true, ..NONE };

/// The editor: the scene, its selection and the gesture in progress.
struct Editor {
    elements: Vec<Element>,
    state: ElementsState,
    mode: BoxSelectionMode,
    pointer_down: Option<SelectionPointerDown>,
    last: [f64; 2],
    moves: Vec<SelectionPointerMove>,
    /// The selection element's draws.
    env: DeterministicEnv,
}

impl Editor {
    fn new(elements: Vec<Element>) -> Self {
        Self {
            elements,
            state: ElementsState::default(),
            mode: BoxSelectionMode::Contain,
            pointer_down: None,
            last: [0.0, 0.0],
            moves: Vec::new(),
            env: DeterministicEnv::new(1),
        }
    }

    fn overlap(mut self) -> Self {
        self.mode = BoxSelectionMode::Overlap;
        self
    }

    fn ctx() -> HitTestContext {
        HitTestContext::default()
    }

    fn down_at(&mut self, x: f64, y: f64, m: SelectionModifiers) {
        self.last = [x, y];
        self.moves.clear();
        self.pointer_down = Some(handle_selection_on_pointer_down(
            &self.elements,
            &mut self.state,
            [x, y],
            m,
            &Self::ctx(),
            &mut self.env,
        ));
    }

    fn move_to(&mut self, x: f64, y: f64, m: SelectionModifiers) -> SelectionPointerMove {
        self.last = [x, y];
        let pd = self.pointer_down.as_mut().expect("pointer down");
        let outcome = handle_selection_on_pointer_move(
            &self.elements,
            &mut self.state,
            pd,
            [x, y],
            m,
            self.mode,
            &Self::ctx(),
            &mut self.env,
        );
        self.moves.push(outcome);
        outcome
    }

    /// `mouse.move(dx, dy)`: relative to the last position.
    fn move_by(&mut self, dx: f64, dy: f64, m: SelectionModifiers) -> SelectionPointerMove {
        let [x, y] = self.last;
        self.move_to(x + dx, y + dy, m)
    }

    fn up(&mut self, m: SelectionModifiers) -> bool {
        let pd = self.pointer_down.take().expect("pointer down");
        handle_selection_on_pointer_up(&self.elements, &mut self.state, &pd, m, &Self::ctx())
            .capture
    }

    fn click_at(&mut self, x: f64, y: f64, m: SelectionModifiers) -> bool {
        self.down_at(x, y, m);
        self.up(m)
    }

    fn double_click_at(&mut self, x: f64, y: f64, m: SelectionModifiers) -> bool {
        handle_double_click_on_group(&self.elements, &mut self.state, [x, y], m, &Self::ctx())
    }

    /// The `boxSelect` of the tests: down, `move(-1000, -1000)`, `moveTo`, up.
    fn box_select(&mut self, start: [f64; 2], end: [f64; 2], m: SelectionModifiers) {
        self.down_at(start[0], start[1], m);
        self.move_by(-1000.0, -1000.0, m);
        self.move_to(end[0], end[1], m);
        self.up(m);
    }

    /// `API.setSelectedElements(elements)`: the given elements, with their
    /// groups among them.
    fn set_selected(&mut self, ids: &[&str]) {
        let selected: Vec<Element> = self
            .elements
            .iter()
            .filter(|e| ids.contains(&e.id.as_str()))
            .cloned()
            .collect();
        self.state = select_groups_for_selected_elements(
            &ElementsState::with_selected(ids.iter().copied()),
            &selected,
        );
    }

    fn select(&mut self, ids: &[&str], opts: SelectOptions) {
        app_selection::select(&self.elements, &mut self.state, ids, opts);
    }

    fn add(&mut self, ids: &[&str], include_locked: bool) {
        app_selection::add(&self.elements, &mut self.state, ids, include_locked);
    }

    fn remove(&mut self, ids: &[&str]) {
        app_selection::remove(&self.elements, &mut self.state, ids);
    }

    /// `assertSelectedElements(ids)`: the selected (non-deleted) elements.
    #[track_caller]
    fn assert_selected(&self, ids: &[&str]) {
        let mut got: Vec<&str> = self
            .elements
            .iter()
            .filter(|e| !e.is_deleted && self.state.is_selected(&e.id))
            .map(|e| e.id.as_str())
            .collect();
        got.sort_unstable();
        let mut want = ids.to_vec();
        want.sort_unstable();
        assert_eq!(got, want);
    }

    #[track_caller]
    fn assert_groups(&self, groups: &[&str]) {
        let got: Vec<(&str, bool)> = self
            .state
            .selected_group_ids
            .iter()
            .map(|(g, b)| (g.as_str(), *b))
            .collect();
        let want: Vec<(&str, bool)> = groups.iter().map(|g| (*g, true)).collect();
        assert_eq!(got, want);
    }

    fn get(&self, id: &str) -> &Element {
        self.elements.iter().find(|e| e.id == id).unwrap()
    }
}

/// `API.createElement` options: `y = x`, `width = 100`, `height = width`.
fn opts(id: &str, x: f64, y: f64, width: f64, height: f64) -> ElementOpts {
    ElementOpts {
        id: Some(id.to_owned()),
        ..ElementOpts::rect(x, y, width, height)
    }
}

fn filled(o: ElementOpts) -> ElementOpts {
    ElementOpts {
        background_color: "red".into(),
        ..o
    }
}

fn grouped(o: ElementOpts, groups: &[&str]) -> ElementOpts {
    ElementOpts {
        group_ids: groups.iter().map(|g| (*g).to_owned()).collect(),
        ..o
    }
}

fn rotated(o: ElementOpts, angle: f64) -> ElementOpts {
    ElementOpts { angle, ..o }
}

fn in_frame(o: ElementOpts, frame_id: &str) -> ElementOpts {
    ElementOpts {
        frame_id: Some(frame_id.to_owned()),
        ..o
    }
}

fn shape(env: &mut DeterministicEnv, kind: GenericElementType, o: ElementOpts) -> Element {
    new_element(kind, &o, env)
}

fn rect(env: &mut DeterministicEnv, o: ElementOpts) -> Element {
    shape(env, GenericElementType::Rectangle, o)
}

fn frame(env: &mut DeterministicEnv, o: ElementOpts) -> Element {
    new_frame_element(&o, None, env)
}

fn env() -> DeterministicEnv {
    DeterministicEnv::new(7)
}

// ---------------------------------------------------------------------------
// describe("box-selection")
// ---------------------------------------------------------------------------

/// it("should allow adding to selection via box-select when holding shift")
#[test]
fn box_select_adds_with_shift() {
    let mut env = env();
    let rect1 = rect(&mut env, filled(opts("rect1", 0.0, 0.0, 50.0, 50.0)));
    let rect2 = rect(&mut env, opts("rect2", 100.0, 0.0, 50.0, 50.0));
    let mut ed = Editor::new(vec![rect1, rect2]);

    ed.box_select([175.0, -20.0], [85.0, 70.0], NONE);
    ed.assert_selected(&["rect2"]);

    ed.box_select([75.0, -20.0], [-15.0, 70.0], SHIFT);
    ed.assert_selected(&["rect2", "rect1"]);
}

/// it("should (de)select element when box-selecting over and out while not holding shift")
#[test]
fn box_select_over_and_out() {
    let mut env = env();
    let rect1 = rect(&mut env, filled(opts("rect1", 0.0, 0.0, 50.0, 50.0)));
    let mut ed = Editor::new(vec![rect1]);

    ed.down_at(75.0, -20.0, NONE);
    ed.move_by(-1000.0, -1000.0, NONE);
    ed.move_to(-15.0, 70.0, NONE);
    ed.assert_selected(&["rect1"]);

    ed.move_to(100.0, -100.0, NONE);
    ed.assert_selected(&[]);

    ed.up(NONE);
    ed.assert_selected(&[]);
    assert!(ed
        .moves
        .iter()
        .all(|m| *m == SelectionPointerMove::BoxSelection));
}

/// it("should not select an element when the selection box only partially overlaps it")
#[test]
fn box_select_contain_needs_whole_element() {
    let mut env = env();
    let rect1 = rect(&mut env, filled(opts("rect1", 0.0, 0.0, 50.0, 50.0)));
    let mut ed = Editor::new(vec![rect1]);
    ed.box_select([25.0, -20.0], [75.0, 70.0], NONE);
    ed.assert_selected(&[]);
}

// ---------------------------------------------------------------------------
// describe("alt-click cycling")
// ---------------------------------------------------------------------------

/// `createStack`: bottom to top, all three overlapping at (50, 50).
fn create_stack(bottom_groups: &[&str], middle_groups: &[&str]) -> Editor {
    let mut env = env();
    let elements = [
        ("bottom", bottom_groups),
        ("middle", middle_groups),
        ("top", &[][..]),
    ]
    .iter()
    .enumerate()
    .map(|(index, (name, groups))| {
        let at = index as f64 * 10.0;
        rect(
            &mut env,
            grouped(filled(opts(name, at, at, 100.0, 100.0)), groups),
        )
    })
    .collect();
    Editor::new(elements)
}

/// it("selects the element below the selected one, wrapping around to the topmost")
#[test]
fn alt_click_cycles_down_and_wraps() {
    let mut ed = create_stack(&[], &[]);

    ed.click_at(50.0, 50.0, NONE);
    ed.assert_selected(&["top"]);

    ed.click_at(50.0, 50.0, ALT);
    ed.assert_selected(&["middle"]);
    ed.click_at(50.0, 50.0, ALT);
    ed.assert_selected(&["bottom"]);
    ed.click_at(50.0, 50.0, ALT);
    ed.assert_selected(&["top"]);
}

/// it("cycles through the edited group's elements only")
#[test]
fn alt_click_cycles_within_the_edited_group() {
    let mut ed = create_stack(&["group"], &["group"]);

    // deep select the middle one where the top one isn't
    ed.click_at(15.0, 15.0, CTRL);
    ed.assert_selected(&["middle"]);
    assert_eq!(ed.state.editing_group_id.as_deref(), Some("group"));

    ed.click_at(50.0, 50.0, ALT);
    ed.assert_selected(&["bottom"]);
    ed.click_at(50.0, 50.0, ALT);
    ed.assert_selected(&["middle"]);
    assert_eq!(ed.state.editing_group_id.as_deref(), Some("group"));
}

/// it("sets up the line editor of an arrow it selects"), the selection part
#[test]
fn alt_click_cycles_to_an_arrow_and_back() {
    let mut env = env();
    let rectangle = rect(&mut env, filled(opts("rectangle", 0.0, 0.0, 100.0, 100.0)));
    let arrow = new_arrow_element(
        &opts("arrow", 20.0, 50.0, 60.0, 0.0),
        &ArrowOpts {
            points: vec![[0.0, 0.0], [60.0, 0.0]],
            ..Default::default()
        },
        &mut env,
    );
    let mut ed = Editor::new(vec![rectangle, arrow]);

    // (off the arrow's midpoint knob)
    ed.click_at(35.0, 50.0, NONE);
    ed.assert_selected(&["arrow"]);

    ed.click_at(35.0, 50.0, ALT);
    ed.assert_selected(&["rectangle"]);
    ed.click_at(35.0, 50.0, ALT);
    ed.assert_selected(&["arrow"]);
}

/// it("alt+double-click doesn't create or edit text")
#[test]
fn alt_double_click_does_nothing() {
    let mut ed = create_stack(&[], &[]);
    ed.click_at(50.0, 50.0, NONE);
    let before = ed.state.clone();
    assert!(!ed.double_click_at(50.0, 50.0, ALT));
    assert_eq!(ed.state, before);
}

/// it("alt-drag duplicates only past the drag threshold"): a move within
/// the threshold is no drag, so the pointer up cycles; past it, the move
/// drags (the caller duplicates).
#[test]
fn alt_drag_only_past_the_drag_threshold() {
    let mut ed = create_stack(&[], &[]);
    ed.click_at(50.0, 50.0, NONE);
    ed.assert_selected(&["top"]);

    ed.down_at(50.0, 50.0, ALT);
    assert_eq!(ed.move_to(55.0, 55.0, ALT), SelectionPointerMove::None);
    ed.up(ALT);
    ed.assert_selected(&["middle"]);

    ed.down_at(50.0, 50.0, ALT);
    assert_eq!(ed.move_to(55.0, 55.0, ALT), SelectionPointerMove::None);
    assert_eq!(
        ed.move_to(70.0, 70.0, ALT),
        SelectionPointerMove::DragSelection
    );
    // a drag, not a click: the selection doesn't cycle
    ed.up(ALT);
    ed.assert_selected(&["middle"]);
}

// ---------------------------------------------------------------------------
// describe("box-selection overlap mode")
// ---------------------------------------------------------------------------

/// `boxSelectTopLeftAabbCorner`
fn box_select_top_left_aabb_corner(ed: &mut Editor, id: &str) {
    let [x1, y1, _, _] =
        get_element_bounds(ed.get(id), ElementsMap::non_deleted(&ed.elements), false);
    ed.box_select([x1 + 2.0, y1 + 2.0], [x1 + 12.0, y1 + 12.0], NONE);
}

/// `boxSelectTopRightAabbCorner`
fn box_select_top_right_aabb_corner(ed: &mut Editor, id: &str) {
    let [_, y1, x2, _] =
        get_element_bounds(ed.get(id), ElementsMap::non_deleted(&ed.elements), false);
    ed.box_select([x2 - 12.0, y1 + 2.0], [x2 - 2.0, y1 + 12.0], NONE);
}

/// `boxSelectTopLeftRotatedLocalBoundsCorner`
fn box_select_top_left_rotated_local_bounds_corner(ed: &mut Editor, id: &str) {
    let element = ed.get(id);
    let [x1, y1, x2, y2] =
        get_element_bounds(element, ElementsMap::non_deleted(&ed.elements), true);
    let center = [(x1 + x2) / 2.0, (y1 + y2) / 2.0];
    let [cx, cy] = point_rotate_rads([x1, y1], center, element.angle);
    ed.box_select([cx - 4.0, cy - 4.0], [cx + 4.0, cy + 4.0], NONE);
}

/// it("should select an element when the selection box partially overlaps it")
#[test]
fn overlap_selects_partially_overlapped() {
    let mut env = env();
    let rect1 = rect(&mut env, filled(opts("rect1", 0.0, 0.0, 50.0, 50.0)));
    let mut ed = Editor::new(vec![rect1]).overlap();
    ed.box_select([25.0, -20.0], [75.0, 70.0], NONE);
    ed.assert_selected(&["rect1"]);
}

/// it("should select the whole group when overlapping one group member")
#[test]
fn overlap_selects_the_whole_group() {
    let mut env = env();
    let rect1 = rect(
        &mut env,
        grouped(opts("rect1", 0.0, 0.0, 50.0, 50.0), &["A"]),
    );
    let rect2 = rect(
        &mut env,
        grouped(opts("rect2", 100.0, 0.0, 50.0, 50.0), &["A"]),
    );
    let mut ed = Editor::new(vec![rect1, rect2]).overlap();
    ed.box_select([25.0, -20.0], [75.0, 70.0], NONE);
    ed.assert_selected(&["rect1", "rect2"]);
    ed.assert_groups(&["A"]);
}

/// it("should return all group elements when overlapping one group member")
#[test]
fn within_selection_returns_all_group_elements() {
    let mut env = env();
    let elements = vec![
        rect(
            &mut env,
            grouped(opts("rect1", 0.0, 0.0, 50.0, 50.0), &["A"]),
        ),
        rect(
            &mut env,
            grouped(opts("rect2", 100.0, 0.0, 50.0, 50.0), &["A"]),
        ),
        rect(&mut env, opts("rect3", 200.0, 0.0, 50.0, 50.0)),
    ];
    // the selection rectangle at (125, -10), 10x70
    let within = get_elements_within_selection(
        &elements,
        [125.0, -10.0, 135.0, 60.0],
        ElementsMap::new(&elements),
        false,
        BoxSelectionMode::Overlap,
    );
    let ids: Vec<&str> = within.iter().map(|&i| elements[i].id.as_str()).collect();
    assert_eq!(ids, ["rect1", "rect2"]);
}

/// it("should retain nested and interleaved group element order")
#[test]
fn within_selection_keeps_nested_and_interleaved_group_order() {
    let mut env = env();
    let elements = vec![
        rect(
            &mut env,
            grouped(
                opts("outerNested1", 0.0, 0.0, 50.0, 50.0),
                &["inner", "outer"],
            ),
        ),
        rect(
            &mut env,
            grouped(opts("other1", 70.0, 0.0, 50.0, 50.0), &["other"]),
        ),
        rect(
            &mut env,
            grouped(opts("outerOnly", 140.0, 0.0, 50.0, 50.0), &["outer"]),
        ),
        rect(
            &mut env,
            grouped(opts("other2", 210.0, 0.0, 50.0, 50.0), &["other"]),
        ),
        rect(
            &mut env,
            grouped(
                opts("outerNested2", 280.0, 0.0, 50.0, 50.0),
                &["inner", "outer"],
            ),
        ),
    ];
    let within = get_elements_within_selection(
        &elements,
        [295.0, -10.0, 305.0, 60.0],
        ElementsMap::new(&elements),
        false,
        BoxSelectionMode::Overlap,
    );
    let ids: Vec<&str> = within.iter().map(|&i| elements[i].id.as_str()).collect();
    assert_eq!(ids, ["outerNested1", "outerOnly", "outerNested2"]);
}

/// it("should not select a transparent rectangle when the selection box stays inside it")
/// it("should select a transparent rectangle when the selection box crosses its outline")
#[test]
fn overlap_transparent_rectangle_needs_its_outline() {
    let mut env = env();
    let rect1 = rect(&mut env, opts("rect1", 0.0, 0.0, 100.0, 100.0));
    let mut ed = Editor::new(vec![rect1]).overlap();
    ed.box_select([25.0, 25.0], [75.0, 75.0], NONE);
    ed.assert_selected(&[]);
    ed.box_select([25.0, 25.0], [125.0, 75.0], NONE);
    ed.assert_selected(&["rect1"]);
}

/// it("should not select a rotated transparent rectangle when the selection box stays inside it")
#[test]
fn overlap_rotated_transparent_rectangle_inside() {
    let mut env = env();
    let rect1 = rect(
        &mut env,
        rotated(
            opts("rect1", 0.0, 0.0, 100.0, 100.0),
            std::f64::consts::FRAC_PI_4,
        ),
    );
    let mut ed = Editor::new(vec![rect1]).overlap();
    ed.box_select([40.0, 40.0], [60.0, 60.0], NONE);
    ed.assert_selected(&[]);
}

/// it("should select a rotated rounded rectangle when the selection box contains its outline but not its bounds")
#[test]
fn overlap_rotated_rounded_rectangle_outline_contained() {
    let mut env = env();
    let rect1 = rect(
        &mut env,
        ElementOpts {
            roundness: Some(Roundness {
                kind: roundness_type::ADAPTIVE_RADIUS,
                value: None,
            }),
            roughness: 0.0,
            ..rotated(
                opts("rect", 0.0, 0.0, 100.0, 180.0),
                std::f64::consts::PI / 6.0,
            )
        },
    );
    let mut ed = Editor::new(vec![rect1]).overlap();
    let map = ElementsMap::non_deleted(&ed.elements);
    let [bx1, by1, bx2, by2] = get_element_bounds(ed.get("rect"), map, false);
    let points: Vec<[f64; 2]> = get_element_line_segments(ed.get("rect"), map)
        .into_iter()
        .flatten()
        .collect();
    let ox1 = points.iter().map(|p| p[0]).fold(f64::INFINITY, f64::min);
    let oy1 = points.iter().map(|p| p[1]).fold(f64::INFINITY, f64::min);
    let ox2 = points
        .iter()
        .map(|p| p[0])
        .fold(f64::NEG_INFINITY, f64::max);
    let oy2 = points
        .iter()
        .map(|p| p[1])
        .fold(f64::NEG_INFINITY, f64::max);
    assert!(ox1 > bx1 - 1.0);
    assert!(oy1 > by1 - 1.0);
    assert!(ox2 < bx2 + 1.0);
    assert!(oy2 < by2 + 1.0);

    ed.box_select(
        [ox1 - (ox1 - bx1) / 2.0, oy1 - (oy1 - by1) / 2.0],
        [ox2 + (bx2 - ox2) / 2.0, oy2 + (by2 - oy2) / 2.0],
        NONE,
    );
    ed.assert_selected(&["rect"]);
}

/// it("should not select a filled rotated rectangle when the selection box only overlaps its axis-aligned bounds")
/// it("should not select a filled ellipse when the selection box only overlaps its bounds corner")
/// it("should not select a filled diamond when the selection box only overlaps its bounds corner")
#[test]
fn overlap_filled_shapes_not_by_their_bounds_corners() {
    let mut env = env();
    let rect1 = rect(
        &mut env,
        rotated(
            filled(opts("rect", 0.0, 0.0, 100.0, 100.0)),
            std::f64::consts::FRAC_PI_4,
        ),
    );
    let mut ed = Editor::new(vec![rect1]).overlap();
    box_select_top_left_aabb_corner(&mut ed, "rect");
    ed.assert_selected(&[]);

    for kind in [GenericElementType::Ellipse, GenericElementType::Diamond] {
        let element = shape(
            &mut env,
            kind,
            filled(opts("shape", 0.0, 0.0, 100.0, 100.0)),
        );
        let mut ed = Editor::new(vec![element]).overlap();
        box_select_top_right_aabb_corner(&mut ed, "shape");
        ed.assert_selected(&[]);
    }
}

/// it("should not select a filled rotated ellipse when the selection box only overlaps its axis-aligned bounds")
/// it("should not select a filled rotated diamond when the selection box only overlaps its rotated local bounds")
#[test]
fn overlap_rotated_filled_shapes_not_by_their_local_bounds_corner() {
    let mut env = env();
    for kind in [GenericElementType::Ellipse, GenericElementType::Diamond] {
        let element = shape(
            &mut env,
            kind,
            rotated(
                filled(opts("shape", 0.0, 0.0, 100.0, 100.0)),
                std::f64::consts::FRAC_PI_4,
            ),
        );
        let mut ed = Editor::new(vec![element]).overlap();
        box_select_top_left_rotated_local_bounds_corner(&mut ed, "shape");
        ed.assert_selected(&[]);
    }
}

/// it("should not select rotated image when the selection box only overlaps its axis-aligned bounds")
#[test]
fn overlap_rotated_image_not_by_its_aabb() {
    let mut env = env();
    let image = new_image_element(
        &rotated(
            opts("image", 0.0, 0.0, 100.0, 100.0),
            std::f64::consts::FRAC_PI_4,
        ),
        &ImageOpts {
            file_id: Some("file_A".into()),
            ..Default::default()
        },
        &mut env,
    );
    let mut ed = Editor::new(vec![image]).overlap();
    ed.box_select([-18.0, -18.0], [-8.0, -8.0], NONE);
    ed.assert_selected(&[]);
}

/// it("should deselect a selected rotated rectangle when clicking in the empty corner of its axis-aligned bounds")
#[test]
fn click_in_the_empty_aabb_corner_of_a_rotated_selection_deselects() {
    let mut env = env();
    let rect1 = rect(
        &mut env,
        rotated(
            filled(opts("rect", 0.0, 0.0, 100.0, 100.0)),
            std::f64::consts::FRAC_PI_4,
        ),
    );
    let mut ed = Editor::new(vec![rect1]).overlap();
    ed.click_at(50.0, 50.0, NONE);
    ed.assert_selected(&["rect"]);

    let [x1, y1, _, _] = get_element_bounds(
        ed.get("rect"),
        ElementsMap::non_deleted(&ed.elements),
        false,
    );
    ed.click_at(x1 + 2.0, y1 + 2.0, NONE);
    ed.assert_selected(&[]);
}

/// it("should not select a line when the selection box only overlaps its bounds")
#[test]
fn overlap_line_not_by_its_bounds() {
    let mut env = env();
    let line = new_line_element(
        &opts("line", 0.0, 0.0, 100.0, 100.0),
        vec![[0.0, 0.0], [100.0, 100.0]],
        false,
        &mut env,
    );
    let mut ed = Editor::new(vec![line]).overlap();
    ed.box_select([20.0, 50.0], [30.0, 60.0], NONE);
    ed.assert_selected(&[]);
}

/// it("should not click-select rotated freedraw in the corner of its axis-aligned bounds")
#[test]
fn click_misses_rotated_freedraw_in_its_aabb_corner() {
    let mut env = env();
    let freedraw = new_free_draw_element(
        &rotated(
            opts("freedraw", 0.0, 0.0, 100.0, 100.0),
            std::f64::consts::FRAC_PI_4,
        ),
        vec![
            [0.0, 0.0],
            [100.0, 0.0],
            [100.0, 100.0],
            [0.0, 100.0],
            [0.0, 0.0],
        ],
        Vec::new(),
        true,
        None,
        &mut env,
    );
    let mut ed = Editor::new(vec![freedraw]).overlap();
    let [x1, y1, _, _] = get_element_bounds(
        ed.get("freedraw"),
        ElementsMap::non_deleted(&ed.elements),
        false,
    );
    ed.click_at(x1 + 2.0, y1 + 2.0, NONE);
    ed.assert_selected(&[]);
}

/// it.each(["variable", "constant"])("should select and drag a filled %s
/// freedraw loop from its interior"), the selection part: a click inside
/// selects it, and pressing there again drags it.
#[test]
fn filled_freedraw_loop_selected_and_dragged_from_inside() {
    let mut env = env();
    let freedraw = new_free_draw_element(
        &ElementOpts {
            background_color: "#ffc9c9".into(),
            ..opts("freedraw", 100.0, 100.0, 200.0, 100.0)
        },
        vec![
            [0.0, 0.0],
            [200.0, 0.0],
            [200.0, 100.0],
            [0.0, 100.0],
            [0.0, 0.0],
        ],
        Vec::new(),
        true,
        None,
        &mut env,
    );
    let mut ed = Editor::new(vec![freedraw]).overlap();
    ed.click_at(203.0, 152.0, NONE);
    ed.assert_selected(&["freedraw"]);

    ed.down_at(203.0, 152.0, NONE);
    assert_eq!(
        ed.move_to(233.0, 172.0, NONE),
        SelectionPointerMove::DragSelection
    );
    ed.up(NONE);
    ed.assert_selected(&["freedraw"]);
}

/// it("should not select a freedraw when the selection box only overlaps its bounds")
#[test]
fn overlap_freedraw_not_by_its_bounds() {
    let mut env = env();
    let freedraw = new_free_draw_element(
        &opts("freedraw", 0.0, 0.0, 100.0, 100.0),
        vec![[0.0, 0.0], [50.0, 50.0], [100.0, 100.0]],
        Vec::new(),
        true,
        None,
        &mut env,
    );
    let mut ed = Editor::new(vec![freedraw]).overlap();
    ed.box_select([20.0, 50.0], [30.0, 60.0], NONE);
    ed.assert_selected(&[]);
}

/// it("should not select a transparent framed element when the selection box stays inside its clipped bounds")
/// it("should not select a framed element when selection only overlaps its clipped-out outline")
#[test]
fn overlap_framed_elements_clipped() {
    let mut env = env();
    let frame1 = frame(&mut env, opts("frame", 0.0, 0.0, 100.0, 100.0));
    let rect1 = rect(
        &mut env,
        in_frame(opts("rect1", 50.0, 10.0, 100.0, 80.0), "frame"),
    );
    let mut ed = Editor::new(vec![frame1, rect1]).overlap();
    ed.box_select([60.0, 20.0], [90.0, 60.0], NONE);
    ed.assert_selected(&[]);

    let frame2 = frame(&mut env, opts("frame", 100.0, 100.0, 100.0, 100.0));
    let rect2 = rect(
        &mut env,
        filled(in_frame(opts("rect1", 50.0, 50.0, 200.0, 200.0), "frame")),
    );
    let mut ed = Editor::new(vec![frame2, rect2]).overlap();
    ed.box_select([40.0, 170.0], [70.0, 220.0], NONE);
    ed.assert_selected(&[]);
}

// ---------------------------------------------------------------------------
// describe("inner box-selection")
// ---------------------------------------------------------------------------

fn nested(env: &mut DeterministicEnv, groups: &[&str]) -> Editor {
    let rect1 = rect(env, filled(opts("rect1", 0.0, 0.0, 300.0, 300.0)));
    let rect2 = rect(env, grouped(opts("rect2", 50.0, 50.0, 50.0, 50.0), groups));
    let rect3 = rect(
        env,
        grouped(opts("rect3", 150.0, 150.0, 50.0, 50.0), groups),
    );
    Editor::new(vec![rect1, rect2, rect3])
}

/// it("selecting elements visually nested inside another")
#[test]
fn inner_box_selection() {
    let mut env = env();
    let mut ed = nested(&mut env, &[]);
    ed.box_select([40.0, 40.0], [290.0, 290.0], CTRL);
    ed.assert_selected(&["rect2", "rect3"]);
}

/// it("selecting grouped elements visually nested inside another")
#[test]
fn inner_box_selection_of_a_group() {
    let mut env = env();
    let mut ed = nested(&mut env, &["A"]);
    ed.box_select([40.0, 40.0], [110.0, 110.0], CTRL);
    ed.assert_selected(&["rect1"]);
    ed.assert_groups(&[]);

    ed.box_select([40.0, 40.0], [210.0, 210.0], CTRL);
    ed.assert_selected(&["rect2", "rect3"]);
    ed.assert_groups(&["A"]);
}

/// it("does not select a nested outer group until all members are contained")
#[test]
fn inner_box_selection_of_nested_groups() {
    let mut env = env();
    let inner1 = rect(
        &mut env,
        grouped(
            opts("innerRect1", 50.0, 50.0, 50.0, 50.0),
            &["inner", "outer"],
        ),
    );
    let inner2 = rect(
        &mut env,
        grouped(
            opts("innerRect2", 120.0, 50.0, 50.0, 50.0),
            &["inner", "outer"],
        ),
    );
    let outer = rect(
        &mut env,
        grouped(opts("outerRect", 190.0, 50.0, 50.0, 50.0), &["outer"]),
    );
    let mut ed = Editor::new(vec![inner1, inner2, outer]);

    ed.box_select([0.0, 0.0], [180.0, 110.0], CTRL);
    ed.assert_selected(&[]);
    ed.assert_groups(&[]);

    ed.box_select([0.0, 0.0], [250.0, 110.0], CTRL);
    ed.assert_selected(&["innerRect1", "innerRect2", "outerRect"]);
    ed.assert_groups(&["outer"]);
}

/// it("ignores grouped bound text when checking box-selection containment")
#[test]
fn inner_box_selection_ignores_grouped_bound_text() {
    let mut env = env();
    let container = rect(
        &mut env,
        ElementOpts {
            bound_elements: Some(vec![BoundElement {
                id: "bound-text".into(),
                kind: BoundElementType::Text,
            }]),
            ..grouped(opts("container", 50.0, 50.0, 50.0, 50.0), &["A"])
        },
    );
    let bound_text = new_text_element(
        &grouped(opts("bound-text", 50.0, 50.0, 50.0, 20.0), &["A"]),
        &TextOpts {
            text: "text".into(),
            container_id: Some("container".into()),
            ..Default::default()
        },
        &TestMeasurer::new(),
        &mut env,
    );
    let rect1 = rect(
        &mut env,
        grouped(opts("rect", 150.0, 150.0, 50.0, 50.0), &["A"]),
    );
    let mut ed = Editor::new(vec![container, bound_text, rect1]);

    ed.box_select([40.0, 40.0], [210.0, 210.0], CTRL);
    assert!(ed.state.is_selected("container"));
    assert!(ed.state.is_selected("rect"));
    ed.assert_groups(&["A"]);
}

/// it("selecting & deselecting grouped elements visually nested inside another")
#[test]
fn inner_box_selection_over_and_out() {
    let mut env = env();
    let mut ed = nested(&mut env, &["A"]);

    ed.down_at(30.0, 30.0, CTRL);
    ed.move_by(-1000.0, -1000.0, CTRL);
    ed.move_to(210.0, 210.0, CTRL);
    ed.assert_selected(&["rect2", "rect3"]);
    ed.assert_groups(&["A"]);

    ed.move_to(40.0, 40.0, CTRL);
    ed.assert_selected(&["rect1"]);
    ed.assert_groups(&[]);
    ed.up(CTRL);
}

// ---------------------------------------------------------------------------
// describe("app.selection")
// ---------------------------------------------------------------------------

/// `createFrame(groupIds)`: a 200x200 frame with a child at (10, 10).
fn create_frame(env: &mut DeterministicEnv, groups: &[&str]) -> (Element, Element) {
    let frame = frame(env, grouped(opts("frame", 0.0, 0.0, 200.0, 200.0), groups));
    let child = rect(
        env,
        in_frame(opts("child", 10.0, 10.0, 100.0, 100.0), "frame"),
    );
    (frame, child)
}

/// it("add() of a frame deselects its children")
#[test]
fn add_frame_deselects_its_children() {
    let mut env = env();
    let (frame, child) = create_frame(&mut env, &[]);
    let other = rect(&mut env, opts("other", 300.0, 300.0, 100.0, 100.0));
    let mut ed = Editor::new(vec![child, frame, other]);
    ed.set_selected(&["child", "other"]);
    ed.add(&["frame"], false);
    ed.assert_selected(&["other", "frame"]);
}

/// it("add() doesn't add a child of a selected frame")
#[test]
fn add_skips_a_child_of_a_selected_frame() {
    let mut env = env();
    let (frame, child) = create_frame(&mut env, &[]);
    let mut ed = Editor::new(vec![child, frame]);
    ed.set_selected(&["frame"]);
    ed.add(&["child"], false);
    ed.assert_selected(&["frame"]);
}

/// it("add() of an element grouped with a frame deselects that frame's children")
#[test]
fn add_grouped_with_a_frame_deselects_its_children() {
    let mut env = env();
    let (frame, child) = create_frame(&mut env, &["group"]);
    let grouped_rect = rect(
        &mut env,
        grouped(opts("grouped", 300.0, 300.0, 100.0, 100.0), &["group"]),
    );
    let mut ed = Editor::new(vec![child, frame, grouped_rect]);
    ed.set_selected(&["child"]);
    ed.add(&["grouped"], false);
    ed.assert_selected(&["frame", "grouped"]);

    // the child added along with it, too
    app_selection::clear(&mut ed.state);
    ed.add(&["child", "grouped"], false);
    ed.assert_selected(&["frame", "grouped"]);
    ed.select(&["child", "grouped"], SelectOptions::default());
    ed.assert_selected(&["frame", "grouped"]);
}

/// it("takes elements or ids, one or many, skipping missing ones")
#[test]
fn takes_ids_skipping_missing_ones() {
    let mut env = env();
    let elements = [("a", 0.0), ("b", 100.0), ("c", 200.0)]
        .iter()
        .map(|(id, x)| rect(&mut env, opts(id, *x, *x, 100.0, 100.0)))
        .collect();
    let mut ed = Editor::new(elements);
    ed.select(&["a", "missing", "b", "a"], SelectOptions::default());
    ed.assert_selected(&["a", "b"]);
    ed.add(&["c"], false);
    ed.assert_selected(&["a", "b", "c"]);
    ed.remove(&["a", "b"]);
    ed.assert_selected(&["c"]);
}

/// it("add() of a frame along with its child selects the frame, in either order")
#[test]
fn add_frame_with_its_child_selects_the_frame() {
    let mut env = env();
    let (frame, child) = create_frame(&mut env, &[]);
    let mut ed = Editor::new(vec![child, frame]);
    ed.add(&["child", "frame"], false);
    ed.assert_selected(&["frame"]);
    app_selection::clear(&mut ed.state);
    ed.add(&["frame", "child"], false);
    ed.assert_selected(&["frame"]);
}

/// it("remove() of an element selected via its group keeps the other selected groups")
#[test]
fn remove_via_group_keeps_the_other_groups() {
    let mut env = env();
    let elements = [("a1", "a"), ("a2", "a"), ("b1", "b"), ("b2", "b")]
        .iter()
        .enumerate()
        .map(|(index, (id, group))| {
            let x = index as f64 * 100.0;
            rect(&mut env, grouped(opts(id, x, x, 100.0, 100.0), &[group]))
        })
        .collect();
    let mut ed = Editor::new(elements);
    ed.set_selected(&["a1", "a2", "b1", "b2"]);
    ed.remove(&["a1"]);
    ed.assert_selected(&["b1", "b2"]);
    ed.assert_groups(&["b"]);
}

/// it("skips locked elements, unless includeLocked")
#[test]
fn skips_locked_unless_include_locked() {
    let mut env = env();
    let locked = rect(
        &mut env,
        ElementOpts {
            locked: true,
            ..opts("locked", 0.0, 0.0, 100.0, 100.0)
        },
    );
    let other = rect(&mut env, opts("other", 300.0, 300.0, 100.0, 100.0));
    let mut ed = Editor::new(vec![locked, other]);
    ed.select(&["locked", "other"], SelectOptions::default());
    ed.assert_selected(&["other"]);
    ed.add(&["locked"], true);
    ed.assert_selected(&["locked", "other"]);
}

/// it("deep-selects the elements themselves, editing their shared group")
#[test]
fn deep_select_edits_the_shared_group() {
    let mut env = env();
    let mut elements: Vec<Element> = [("a", 0.0), ("b", 100.0), ("c", 200.0)]
        .iter()
        .map(|(id, x)| {
            rect(
                &mut env,
                grouped(opts(id, *x, *x, 100.0, 100.0), &["group"]),
            )
        })
        .collect();
    let mut ed = Editor::new(elements.clone());
    let deep = SelectOptions {
        deep: true,
        include_locked: false,
    };
    ed.select(&["a", "b"], deep);
    ed.assert_selected(&["a", "b"]);
    assert_eq!(ed.state.editing_group_id.as_deref(), Some("group"));

    // not sharing a group: none of their groups
    for (id, x) in [("d", 0.0), ("e", 100.0)] {
        elements.push(rect(
            &mut env,
            grouped(opts(id, x, 200.0, 100.0, 100.0), &["other"]),
        ));
    }
    ed.elements = elements;
    ed.select(&["a", "d"], deep);
    ed.assert_selected(&["a", "d"]);
    assert_eq!(ed.state.editing_group_id, None);
}

// ---------------------------------------------------------------------------
// describe("deselecting"): the selection and double clicks of "esc unwinds
// nested group editing before deselecting" (Escape is not ported)
// ---------------------------------------------------------------------------

#[test]
fn double_click_enters_nested_groups() {
    let mut env = env();
    let rect_a = rect(
        &mut env,
        grouped(opts("rectA", 0.0, 0.0, 100.0, 100.0), &["inner", "outer"]),
    );
    let rect_b = rect(
        &mut env,
        grouped(opts("rectB", 100.0, 0.0, 100.0, 100.0), &["outer"]),
    );
    let rect_c = rect(
        &mut env,
        grouped(opts("rectC", 200.0, 0.0, 100.0, 100.0), &["inner", "outer"]),
    );
    let mut ed = Editor::new(vec![rect_a, rect_b, rect_c]);

    // mouse.select(rectA): clear, then shift-click its top edge
    app_selection::clear(&mut ed.state);
    ed.click_at(50.0, 0.0, SHIFT);
    ed.assert_selected(&["rectA", "rectB", "rectC"]);
    assert_eq!(ed.state.editing_group_id, None);

    assert!(ed.double_click_at(50.0, 0.0, NONE));
    ed.assert_selected(&["rectA", "rectC"]);
    assert_eq!(ed.state.editing_group_id.as_deref(), Some("outer"));

    assert!(ed.double_click_at(50.0, 0.0, NONE));
    ed.assert_selected(&["rectA"]);
    assert_eq!(ed.state.editing_group_id.as_deref(), Some("inner"));

    // no selected group to enter
    assert!(!ed.double_click_at(50.0, 0.0, NONE));
    assert_eq!(ed.state.editing_group_id.as_deref(), Some("inner"));
}

// ---------------------------------------------------------------------------
// move.test.tsx: what the selection tool decides for a drag
// ---------------------------------------------------------------------------

/// describe("move element") it("rectangle"): a press on the selected
/// rectangle's edge then a move drags it; the selection stays and the
/// gesture is an undo step.
#[test]
fn press_on_the_selection_drags_it() {
    let mut env = env();
    let rectangle = rect(&mut env, opts("rect", 30.0, 20.0, 30.0, 50.0));
    let mut ed = Editor::new(vec![rectangle]);
    ed.set_selected(&["rect"]);

    ed.down_at(50.0, 20.0, NONE);
    assert_eq!(
        ed.move_to(20.0, 40.0, NONE),
        SelectionPointerMove::DragSelection
    );
    assert!(ed.up(NONE));
    ed.assert_selected(&["rect"]);
}

/// it("shift-drag moves along one axis only"): with Shift, a press on the
/// selection still drags it (Shift locks the axis), and the pointer up
/// doesn't deselect it.
#[test]
fn shift_press_on_the_selection_drags_it() {
    let mut env = env();
    let rectangle = rect(&mut env, filled(opts("rect", 0.0, 0.0, 100.0, 100.0)));
    let mut ed = Editor::new(vec![rectangle]);
    ed.set_selected(&["rect"]);

    ed.down_at(50.0, 50.0, SHIFT);
    assert_eq!(
        ed.move_to(90.0, 60.0, SHIFT),
        SelectionPointerMove::DragSelection
    );
    ed.up(SHIFT);
    ed.assert_selected(&["rect"]);
}

/// describe("duplicate element on move when ALT is clicked"): an alt-move
/// past the threshold drags (the caller duplicates).
#[test]
fn alt_move_on_the_selection_drags_it() {
    let mut env = env();
    let rectangle = rect(&mut env, opts("rect", 30.0, 20.0, 30.0, 50.0));
    let mut ed = Editor::new(vec![rectangle]);
    ed.set_selected(&["rect"]);

    ed.down_at(50.0, 20.0, NONE);
    assert_eq!(
        ed.move_to(20.0, 40.0, ALT),
        SelectionPointerMove::DragSelection
    );
    assert_eq!(
        ed.move_to(10.0, 60.0, NONE),
        SelectionPointerMove::DragSelection
    );
    ed.up(NONE);
    ed.assert_selected(&["rect"]);
}

// ---------------------------------------------------------------------------
// beyond upstream's tests
// ---------------------------------------------------------------------------

/// `actionSelectAll`: everything but bound text and locked elements, with
/// the groups, leaving the edited group.
#[test]
fn select_all_skips_bound_text_and_locked_elements() {
    let mut env = env();
    let container = rect(
        &mut env,
        ElementOpts {
            bound_elements: Some(vec![BoundElement {
                id: "text".into(),
                kind: BoundElementType::Text,
            }]),
            ..opts("container", 0.0, 0.0, 100.0, 100.0)
        },
    );
    let text = new_text_element(
        &opts("text", 0.0, 0.0, 50.0, 20.0),
        &TextOpts {
            text: "text".into(),
            container_id: Some("container".into()),
            ..Default::default()
        },
        &TestMeasurer::new(),
        &mut env,
    );
    let member1 = rect(
        &mut env,
        grouped(opts("member1", 200.0, 0.0, 100.0, 100.0), &["g"]),
    );
    let member2 = rect(
        &mut env,
        grouped(opts("member2", 300.0, 0.0, 100.0, 100.0), &["g"]),
    );
    let locked = rect(
        &mut env,
        ElementOpts {
            locked: true,
            ..opts("locked", 400.0, 0.0, 100.0, 100.0)
        },
    );
    let mut ed = Editor::new(vec![container, text, member1, member2, locked]);
    ed.state.editing_group_id = Some("g".into());
    ed.state = action_select_all(&ed.elements);
    ed.assert_selected(&["container", "member1", "member2"]);
    ed.assert_groups(&["g"]);
    assert_eq!(ed.state.editing_group_id, None);
}

/// A click inside the common bounding box of a multi-selection, on empty
/// canvas, keeps the selection on pointer down (it could be a drag) and
/// clears it on pointer up.
#[test]
fn click_in_the_common_bounding_box_clears_on_pointer_up() {
    let mut env = env();
    let a = rect(&mut env, filled(opts("a", 0.0, 0.0, 50.0, 50.0)));
    let b = rect(&mut env, filled(opts("b", 100.0, 100.0, 50.0, 50.0)));
    let mut ed = Editor::new(vec![a, b]);
    ed.set_selected(&["a", "b"]);

    ed.down_at(75.0, 75.0, NONE);
    let pd = ed.pointer_down.as_ref().unwrap();
    assert!(pd.has_hit_common_bounding_box_of_selected_elements);
    assert_eq!(pd.hit_element, None);
    ed.assert_selected(&["a", "b"]);
    assert!(ed.up(NONE));
    ed.assert_selected(&[]);
}
