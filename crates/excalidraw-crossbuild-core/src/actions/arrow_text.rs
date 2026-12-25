//! Dragging an arrow's label along the arrow with the selection tool.
//!
//! Ported from `AppArrowText` (`excalidraw/components/App.arrowText.ts`):
//! [`is_bound_text_grabbable`] and [`maybe_drag_label`], with the parts of
//! `LinearElementEditor` (`element/src/linearElementEditor.ts`) they rely on:
//! the label grab of `handlePointerDown` ([`get_bound_text_grab_offset`]) and
//! `handleBoundTextDragging` ([`handle_bound_text_dragging`]).
//!
//! The drag persists the label's place as the text element's `labelPosition`
//! (the path parameter, 0–1, of its center along the arrow), with its `x`/`y`
//! moved there. The arrow itself is not changed.
//!
//! Not ported here: the text-tool half of `AppArrowText`
//! (`getBindableEndpointAtPosition`, `getTextBinding`, `bindText`,
//! `maybeDragNewText`), which binds new texts to arrow endpoints.
//!
//! The gesture, as the editor runs it (`App.tsx` at the pinned commit):
//! - hover: `handleCanvasPointerMove` sets the grab cursor when
//!   [`is_bound_text_grabbable`] (App.tsx:7426), after the point handles and
//!   the segment midpoint knob, which keep precedence;
//! - pointer down: `AppSelectionTool` (App.selectionTool.ts:181) stores
//!   `LinearElementEditor.handlePointerDown`'s `hitBoundText` in
//!   `pointerDownState.hit.arrowLabel`; the editor's `pointerOffset` is the
//!   grab offset ([`get_bound_text_grab_offset`]);
//! - pointer move: [`maybe_drag_label`] (App.tsx:9138), before
//!   `shouldAddMidpoint`;
//! - pointer up: `actionFinalize` gets `hitBoundText:
//!   pointerDownState.hit.arrowLabel` (App.tsx:9614, 9672) so a label drag
//!   doesn't rebind the arrow's endpoints.

use crate::env::Env;
use crate::geometry::collision::hit_element_bound_text;
use crate::geometry::drag_elements::DRAGGING_THRESHOLD;
use crate::geometry::frame::{get_elements_at_position, hit_element, HitTestContext};
use crate::geometry::linear_element_editor::{
    get_bound_text_element_position, get_path_parameter_at_point, get_point_at_path_parameter,
    LinearElementEditor,
};
use crate::geometry::math::{point_distance, Point};
use crate::geometry::type_checks::{get_bound_text_element, is_arrow_element, ElementsMap};
use crate::model::{Element, Field};
use crate::mutate::mutate_element;

/// `AppArrowText.isBoundTextGrabbable(element, x, y)`: whether a grab at the
/// point would pick up the arrow's label: the pointer is over the label, and
/// no element stacked above the arrow is hit there instead.
pub fn is_bound_text_grabbable(
    elements: &[Element],
    element: &Element,
    x: f64,
    y: f64,
    ctx: &HitTestContext,
) -> bool {
    let elements_map = ElementsMap::non_deleted(elements);
    if !is_arrow_element(element) || !hit_element_bound_text([x, y], element, elements_map) {
        return false;
    }

    let hit_elements = get_elements_at_position(elements, x, y, false, false, ctx);
    let Some(arrow_index) = hit_elements
        .iter()
        .position(|&i| elements[i].id == element.id)
    else {
        return false;
    };
    // `this.app.hitElement(x, y, el, false)`: without the bounding box of
    // selected elements, which is what an empty selection gives
    let no_bounding_box = HitTestContext {
        selected_element_ids: Default::default(),
        ..ctx.clone()
    };
    !hit_elements[arrow_index + 1..]
        .iter()
        .any(|&i| hit_element(x, y, &elements[i], elements_map, &no_bounding_box))
}

/// The label grab of `LinearElementEditor.handlePointerDown`
/// (`boundTextGrabOffset`): when the pointer goes down on the label of the
/// editor's arrow, the offset from the label's center to the pointer, which
/// becomes the editor's `pointerOffset`. `None` when the label isn't grabbed.
///
/// `clicked_point_is_handle` (`isPointHandle(element,
/// pointIndexUnderCursor)`) and `hit_segment_midpoint`
/// (`getSegmentMidpointHitCoords` found one) keep precedence over the label.
/// When it returns an offset, the caller sets `hitBoundText`, treats the click
/// as no point click (`clickedPointIndex = -1`), hits the arrow, and uses the
/// offset as `pointerOffset`.
pub fn get_bound_text_grab_offset(
    elements: &[Element],
    editor: &LinearElementEditor,
    scene_pointer: Point,
    clicked_point_is_handle: bool,
    hit_segment_midpoint: bool,
    ctx: &HitTestContext,
) -> Option<Point> {
    let elements_map = ElementsMap::non_deleted(elements);
    let element = elements_map.get(&editor.element_id)?;
    let bound_text_element = get_bound_text_element(element, elements_map)?;
    if clicked_point_is_handle
        || hit_segment_midpoint
        || !is_arrow_element(element)
        || !is_bound_text_grabbable(elements, element, scene_pointer[0], scene_pointer[1], ctx)
    {
        return None;
    }
    let [text_x, text_y] =
        get_bound_text_element_position(element, bound_text_element, elements_map);
    Some([
        scene_pointer[0] - (text_x + bound_text_element.width / 2.0),
        scene_pointer[1] - (text_y + bound_text_element.height / 2.0),
    ])
}

/// `LinearElementEditor.handleBoundTextDragging(linearElementEditor, scene,
/// pointerX, pointerY)`: moves the arrow's label to the path point closest to
/// the pointer (less the grab offset), setting its `labelPosition`. Returns
/// the editor marked as dragging, or `None` when nothing moved (no arrow, no
/// label, or a degenerate path).
pub fn handle_bound_text_dragging(
    elements: &mut [Element],
    editor: &LinearElementEditor,
    pointer_x: f64,
    pointer_y: f64,
    env: &mut dyn Env,
) -> Option<LinearElementEditor> {
    let elements_map = ElementsMap::non_deleted(elements);
    let element = elements_map.get(&editor.element_id)?;
    let bound_text_element = get_bound_text_element(element, elements_map)?;
    if !is_arrow_element(element) {
        return None;
    }
    let pointer_global_point = [
        pointer_x - editor.pointer_offset[0],
        pointer_y - editor.pointer_offset[1],
    ];
    let label_position = get_path_parameter_at_point(element, pointer_global_point, elements_map)?;
    let path_point = get_point_at_path_parameter(element, label_position, elements_map)?;
    let x = path_point[0] - bound_text_element.width / 2.0;
    let y = path_point[1] - bound_text_element.height / 2.0;
    let text_index = elements_map.index_of(&bound_text_element.id)?;

    mutate_element(&mut elements[text_index], env, |t| {
        if let Some(text) = t.text_mut() {
            text.label_position = Field::Set(label_position);
        }
        t.x = x;
        t.y = y;
    });

    Some(LinearElementEditor {
        is_dragging: true,
        ..editor.clone()
    })
}

/// What [`maybe_drag_label`] did with a pointer move.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LabelDrag {
    /// The move belongs to the label drag (the gesture started on the
    /// label): the caller stops handling it, and shows the grabbing cursor.
    pub owned: bool,
    /// The next `selectedLinearElement` when the label moved
    /// (`pointerDownState.drag.hasOccurred` becomes true).
    pub editor: Option<LinearElementEditor>,
}

/// `AppArrowText.maybeDragLabel(linearElementEditor, pointerDownState,
/// pointerCoords)`: the pointer-move half of dragging a label along its
/// arrow. Owns the move whenever the gesture started on the label
/// (`hit_arrow_label`, `pointerDownState.hit.arrowLabel`), dragging only once
/// the pointer is [`DRAGGING_THRESHOLD`] (screen px) from `origin`, or the
/// label already moves.
pub fn maybe_drag_label(
    elements: &mut [Element],
    editor: &LinearElementEditor,
    hit_arrow_label: bool,
    origin: Point,
    pointer: Point,
    zoom: f64,
    env: &mut dyn Env,
) -> LabelDrag {
    if !hit_arrow_label {
        return LabelDrag::default();
    }
    let mut ret = LabelDrag {
        owned: true,
        editor: None,
    };
    if editor.is_dragging || point_distance(origin, pointer) >= DRAGGING_THRESHOLD / zoom {
        ret.editor = handle_bound_text_dragging(elements, editor, pointer[0], pointer[1], env);
    }
    ret
}

#[cfg(test)]
mod tests {
    //! Ported from `linearElementEditor.test.tsx` ("dragging the label along
    //! the arrow"), at the level of these functions: the hover, click and
    //! drag plumbing of the app is not involved.

    use super::*;
    use crate::actions::new_element::new_element_from_json;
    use crate::env::DeterministicEnv;
    use crate::text::TestMeasurer;
    use serde_json::{json, Value};

    fn element(v: Value) -> Element {
        Element::from_json(v).unwrap()
    }

    // p1 = (20, 20), p2 = (60, 20)
    fn arrow() -> Element {
        element(json!({
            "id": "arrow", "type": "arrow", "x": 20, "y": 20, "width": 40, "height": 0,
            "points": [[0, 0], [40, 0]],
            "boundElements": [{"type": "text", "id": "label"}],
        }))
    }

    /// A tall label, so its lower half is beyond the arrow's hit threshold.
    fn tall_label() -> Element {
        element(json!({
            "id": "label", "type": "text", "x": 25, "y": -10, "width": 30, "height": 60,
            "text": "label", "originalText": "label", "containerId": "arrow",
            "labelPosition": 0.5,
        }))
    }

    /// Covers the label and the arrow's segment midpoint handle.
    fn occluder() -> Element {
        let Value::Object(opts) = json!({
            "id": "rect", "x": 30, "y": 5, "width": 30, "height": 50,
            "backgroundColor": "#ff0000", "fillStyle": "solid",
        }) else {
            unreachable!()
        };
        let mut env = DeterministicEnv::new(1);
        new_element_from_json("rectangle", &opts, &TestMeasurer::default(), &mut env).unwrap()
    }

    fn ctx() -> HitTestContext {
        HitTestContext {
            selected_element_ids: ["arrow".to_string()].into(),
            ..Default::default()
        }
    }

    const LABEL_ONLY_POINT: Point = [40.0, 45.0];

    /// Pointer down at `from`, one move to `to`; returns whether the label
    /// was grabbed.
    fn drag_label(elements: &mut [Element], from: Point, to: Point) -> bool {
        let mut env = DeterministicEnv::new(1);
        let arrow_index = elements.iter().position(|e| e.id == "arrow").unwrap();
        let mut editor = LinearElementEditor::new(&elements[arrow_index], false);
        let offset = get_bound_text_grab_offset(elements, &editor, from, false, false, &ctx());
        let hit_arrow_label = offset.is_some();
        editor.pointer_offset = offset.unwrap_or([0.0, 0.0]);
        let ret = maybe_drag_label(elements, &editor, hit_arrow_label, from, to, 1.0, &mut env);
        assert_eq!(ret.owned, hit_arrow_label);
        hit_arrow_label
    }

    fn label_position(elements: &[Element]) -> Option<f64> {
        let label = elements.iter().find(|e| e.id == "label").unwrap();
        label.text().unwrap().label_position.as_option().copied()
    }

    #[test]
    fn grabs_the_label_when_the_covering_element_is_below_the_arrow() {
        let mut elements = vec![occluder(), arrow(), tall_label()];
        assert!(drag_label(&mut elements, LABEL_ONLY_POINT, [50.0, 45.0]));
        assert!((label_position(&elements).unwrap() - 0.75).abs() < 1e-9);
        let label = &elements[2];
        assert_eq!((label.x, label.y), (35.0, -10.0));
        assert_eq!(label.version, tall_label().version + 1);
    }

    #[test]
    fn does_not_grab_the_label_when_it_is_covered_by_an_element_above_the_arrow() {
        let mut elements = vec![arrow(), tall_label(), occluder()];
        let hits = get_elements_at_position(&elements, 40.0, 45.0, false, false, &ctx());
        let m = ElementsMap::non_deleted(&elements);
        eprintln!(
            "hits {hits:?} rect {} {:?}",
            hit_element(40.0, 45.0, &elements[2], m, &HitTestContext::default()),
            elements[2].to_json()
        );
        assert!(!drag_label(&mut elements, LABEL_ONLY_POINT, [50.0, 45.0]));
        assert_eq!(label_position(&elements), Some(0.5));
        assert_eq!(elements[1].version, tall_label().version);
    }

    #[test]
    fn gives_point_handles_and_the_segment_midpoint_precedence() {
        let elements = vec![arrow(), tall_label()];
        let editor = LinearElementEditor::new(&elements[0], false);
        let p = LABEL_ONLY_POINT;
        assert!(get_bound_text_grab_offset(&elements, &editor, p, false, false, &ctx()).is_some());
        assert!(get_bound_text_grab_offset(&elements, &editor, p, true, false, &ctx()).is_none());
        assert!(get_bound_text_grab_offset(&elements, &editor, p, false, true, &ctx()).is_none());
    }

    #[test]
    fn drags_only_past_the_threshold() {
        let mut elements = vec![arrow(), tall_label()];
        let mut env = DeterministicEnv::new(1);
        let mut editor = LinearElementEditor::new(&elements[0], false);
        editor.pointer_offset = [0.0, 25.0];
        let ret = maybe_drag_label(
            &mut elements,
            &editor,
            true,
            LABEL_ONLY_POINT,
            [45.0, 45.0],
            1.0,
            &mut env,
        );
        assert!(ret.owned && ret.editor.is_none());
        assert_eq!(label_position(&elements), Some(0.5));

        // already dragging: any move counts
        editor.is_dragging = true;
        let ret = maybe_drag_label(
            &mut elements,
            &editor,
            true,
            LABEL_ONLY_POINT,
            [45.0, 45.0],
            1.0,
            &mut env,
        );
        assert!(ret.editor.unwrap().is_dragging);
        assert!((label_position(&elements).unwrap() - 0.625).abs() < 1e-9);
    }

    #[test]
    fn not_owned_without_a_label_hit() {
        let mut elements = vec![arrow(), tall_label()];
        let mut env = DeterministicEnv::new(1);
        let editor = LinearElementEditor::new(&elements[0], false);
        let ret = maybe_drag_label(
            &mut elements,
            &editor,
            false,
            [0.0, 0.0],
            [100.0, 0.0],
            1.0,
            &mut env,
        );
        assert_eq!(ret, LabelDrag::default());
    }
}
